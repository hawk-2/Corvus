use std::{sync::Arc, time::Duration};

use reqwest::{
    Client, Method, StatusCode,
    cookie::Jar,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION},
};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::{Error, Result};

/// The largest attached file that is passed on.
pub(super) const MAX_FILE_BYTES: usize = 12 * 1024 * 1024;

#[derive(Clone)]
pub struct BlackbaudClient {
    http: Client,
    base_url: Url,
    write_lock: Arc<tokio::sync::Mutex<()>>,
}

impl BlackbaudClient {
    pub fn new(base_url: Url, access_token: SecretString) -> Result<Self> {
        if base_url.scheme() != "https"
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(Error::Configuration(
                "Expected a valid HTTPS upstream URL".into(),
            ));
        }

        let mut headers = HeaderMap::new();

        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {}", access_token.expose_secret()))
                .map_err(|_| Error::Configuration("Invalid authorization token".into()))?;

        authorization.set_sensitive(true);
        headers.insert(AUTHORIZATION, authorization);

        Self::with_headers(base_url, headers)
    }

    /// A live session for one Blackbaud instance: the saved `t` cookie plus the school's LMS URL.
    pub fn school_session(base_url: Url, session: SecretString) -> Result<Self> {
        if base_url.scheme() != "https"
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(Error::Configuration(
                "Expected a valid HTTPS upstream URL".into(),
            ));
        }
        let value = session.expose_secret();
        if value.is_empty()
            || !value
                .bytes()
                .all(|b| matches!(b, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e))
        {
            return Err(Error::Configuration(
                "Invalid Blackbaud session credential".into(),
            ));
        }
        let cookies = Arc::new(Jar::default());
        cookies.add_cookie_str(&format!("t={value}; Path=/; Secure; HttpOnly"), &base_url);
        let http = Self::builder().cookie_provider(cookies).build()?;
        Ok(Self {
            http,
            base_url,
            write_lock: Arc::default(),
        })
    }

    pub fn hunter_session(session: SecretString) -> Result<Self> {
        Self::school_session(crate::config::Config::hunter_schools().base_url, session)
    }

    fn builder() -> reqwest::ClientBuilder {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("Corvus/", env!("CARGO_PKG_VERSION")))
    }

    fn with_headers(base_url: Url, headers: HeaderMap) -> Result<Self> {
        let http = Self::builder().default_headers(headers).build()?;
        Ok(Self {
            http,
            base_url,
            write_lock: Arc::default(),
        })
    }

    #[cfg(test)]
    pub(super) fn local_mock(base_url: Url) -> Self {
        Self {
            http: Self::builder()
                .no_proxy()
                .cookie_store(true)
                .build()
                .unwrap(),
            base_url,
            write_lock: Arc::default(),
        }
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let response = self.http.get(self.url(path)?).query(query).send().await?;
        Ok(serde_json::from_slice(
            &Self::response_bytes(response).await?,
        )?)
    }

    /// Downloads a file posted at the school's own address. The school may hand it over to
    /// Blackbaud's file host, which is asked without the student's sign-in.
    pub(super) async fn file(&self, address: &str) -> Result<(Option<String>, Vec<u8>)> {
        let mut url = self
            .base_url
            .join(address)
            .map_err(|_| Error::InvalidRequest("Invalid file address".into()))?;
        let own = url.origin() == self.base_url.origin()
            && url.username().is_empty()
            && url.password().is_none()
            && (url.path().starts_with("/ftpimages/")
                || url
                    .path()
                    .eq_ignore_ascii_case("/podium/UserFiles/Download.aspx"));
        if !own && !Self::file_host(&url) {
            return Err(Error::InvalidRequest("Not a school file address".into()));
        }
        let mut response = if own {
            self.http.get(url.clone()).send().await?
        } else {
            Self::builder().build()?.get(url.clone()).send().await?
        };
        if own && response.status().is_redirection() {
            url = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| url.join(value).ok())
                .filter(Self::file_host)
                .ok_or_else(|| Error::InvalidResponse("The school file moved".into()))?;
            response = Self::builder().build()?.get(url).send().await?;
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_FILE_BYTES as u64)
        {
            return Err(Error::InvalidResponse(
                "The school file is too large".into(),
            ));
        }
        let media_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut response = Self::successful(response)?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > MAX_FILE_BYTES {
                return Err(Error::InvalidResponse(
                    "The school file is too large".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((media_type, bytes))
    }

    fn file_host(url: &Url) -> bool {
        url.scheme() == "https"
            && url.port().is_none()
            && url
                .host_str()
                .is_some_and(|host| host.ends_with(".myschoolcdn.com"))
    }

    pub(super) async fn school_write(
        &self,
        method: Method,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<Vec<u8>> {
        let url = self.url(path)?;
        let _write = self.write_lock.lock().await;
        let token: String = self.get("/api/security/csrftoken", &[]).await?;
        let mut token = HeaderValue::from_str(&token)
            .map_err(|_| Error::InvalidResponse("Invalid write verification token".into()))?;
        token.set_sensitive(true);
        let response = self
            .http
            .request(method, url)
            .header("RequestVerificationToken", token)
            .header("X-Requested-With", "XMLHttpRequest")
            .json(body)
            .send()
            .await?;
        Self::response_bytes(response).await
    }

    fn url(&self, path: &str) -> Result<Url> {
        let url = self
            .base_url
            .join(path)
            .map_err(|_| Error::InvalidRequest("Invalid upstream path".into()))?;

        if url.origin() != self.base_url.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(Error::InvalidRequest(
                "Cross-origin request rejected".into(),
            ));
        }

        Ok(url)
    }

    async fn response_bytes(response: reqwest::Response) -> Result<Vec<u8>> {
        Ok(Self::successful(response)?.bytes().await?.to_vec())
    }

    fn successful(response: reqwest::Response) -> Result<reqwest::Response> {
        match response.status() {
            StatusCode::UNAUTHORIZED => return Err(Error::Unauthenticated),

            StatusCode::FORBIDDEN => return Err(Error::PermissionDenied),

            StatusCode::NOT_FOUND => return Err(Error::NotFound),

            StatusCode::TOO_MANY_REQUESTS => return Err(Error::RateLimited),

            status if status.is_server_error() => return Err(Error::Unavailable),

            status if !status.is_success() => {
                return Err(Error::InvalidResponse(format!("HTTP {}", status.as_u16())));
            }

            _ => {}
        }

        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tonic::{Code, Status};
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    #[tokio::test]
    async fn transport_classifies_http_and_wire_failures() {
        let server = MockServer::start().await;
        // The test transport talks only to the local HTTP mock. The public constructor requires HTTPS.
        let client = BlackbaudClient::local_mock(Url::parse(&server.uri()).unwrap());
        let cases = [
            ("/unauthenticated", 401, Code::Unauthenticated),
            ("/forbidden", 403, Code::PermissionDenied),
            ("/missing", 404, Code::NotFound),
            ("/limited", 429, Code::ResourceExhausted),
            ("/unavailable", 503, Code::Unavailable),
            ("/redirect", 302, Code::DataLoss),
            ("/malformed", 200, Code::DataLoss),
            ("/missing-field", 200, Code::DataLoss),
        ];
        for (route, http, code) in cases {
            let body = if route == "/malformed" { "{" } else { "{}" };
            Mock::given(method("GET"))
                .and(path(route))
                .respond_with(ResponseTemplate::new(http).set_body_string(body))
                .mount(&server)
                .await;
            let error = client
                .get::<crate::blackbaud::models::classroom::AssignmentDetail>(route, &[])
                .await
                .unwrap_err();
            assert_eq!(Status::from(error).code(), code, "{route}");
        }
        Mock::given(method("GET"))
            .and(path("/ok"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"UserInfo": {"UserId": 7}})),
            )
            .mount(&server)
            .await;
        let context = client
            .get::<crate::blackbaud::models::Context>("/ok", &[])
            .await
            .unwrap();
        assert_eq!(context.user_info.unwrap().user_id, Some(7));
        let error = client
            .get::<serde_json::Value>("https://example.invalid/", &[])
            .await
            .unwrap_err();
        assert_eq!(Status::from(error).code(), Code::InvalidArgument);
    }

    #[tokio::test]
    async fn school_writes_echo_verification_cookies_from_token_response() {
        use wiremock::matchers::{header, header_regex};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/security/csrftoken"))
            .respond_with(
                ResponseTemplate::new(200)
                    .append_header(
                        "Set-Cookie",
                        "__RequestVerificationToken_OnSuite=synthetic; Path=/",
                    )
                    .append_header(
                        "Set-Cookie",
                        "__RequestVerificationToken_OnSuite_TokenId=pair; Path=/",
                    )
                    .set_body_json("synthetic pair"),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/assignment2/assignmentstatusupdate"))
            .and(header("RequestVerificationToken", "synthetic pair"))
            .and(header_regex(
                "Cookie",
                "__RequestVerificationToken_OnSuite=synthetic",
            ))
            .and(header_regex(
                "Cookie",
                "__RequestVerificationToken_OnSuite_TokenId=pair",
            ))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        BlackbaudClient::local_mock(server.uri().parse().unwrap())
            .school_write(
                Method::POST,
                "/api/assignment2/assignmentstatusupdate",
                &serde_json::json!({"assignmentIndexId": 501, "assignmentStatus": 0}),
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn transport_maps_disconnected_network_to_unavailable() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let disconnect = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            drop(stream);
        });
        let client = BlackbaudClient {
            http: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(1))
                .build()
                .unwrap(),
            base_url,
            write_lock: Arc::default(),
        };
        let error = client.get::<serde_json::Value>("/", &[]).await.unwrap_err();
        disconnect.await.unwrap();
        assert_eq!(Status::from(error).code(), Code::Unavailable);
    }
}
