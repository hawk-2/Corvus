use std::time::Duration;

use reqwest::{
    Client, StatusCode,
    header::{AUTHORIZATION, HeaderMap, HeaderValue},
};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::{Error, Result};

#[derive(Clone)]
pub struct BlackbaudClient {
    http: Client,
    base_url: Url,
}

impl BlackbaudClient {
    pub fn new(base_url: Url, access_token: SecretString) -> Result<Self> {
        if base_url.scheme() != "https" {
            return Err(Error::Configuration("HTTPS required".into()));
        }

        let mut headers = HeaderMap::new();

        let mut authorization =
            HeaderValue::from_str(&format!("Bearer {}", access_token.expose_secret()))
                .map_err(|_| Error::Configuration("Invalid authorization token".into()))?;

        authorization.set_sensitive(true);
        headers.insert(AUTHORIZATION, authorization);

        let http = Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("Corvus/", env!("CARGO_PKG_VERSION")))
            .build()?;

        Ok(Self { http, base_url })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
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

        let response = self.http.get(url).query(query).send().await?;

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

        response
            .json::<T>()
            .await
            .map_err(|_| Error::InvalidResponse("Unable to decode upstream JSON".into()))
    }
}
