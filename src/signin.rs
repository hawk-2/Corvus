//! Sign-in for phones: start, finish and renew, without the desktop userscript.
//!
//! The browser flow is the one `corvus-login` runs. A phone opens the URL from [`SignIn::start`]
//! in its own browser, signs in, and lands on Blackbaud's callback page, which shows an error but
//! keeps the single-use `code` in its address. The person pastes that address into the app, and
//! [`SignIn::finish`] redeems it for the LMS session.
//!
//! The service keeps nothing between requests. The login attempt travels to the phone as an
//! encrypted token and comes back with the pasted address. The renewal credentials do the same.
//! The caller must be authenticated before it reaches this service; it is not reachable from the
//! internet on its own.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, anyhow, bail};
use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    ChaCha20Poly1305, Key, KeyInit, Nonce,
    aead::{Aead, AeadCore, OsRng, Payload},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::hunter_login::{
    Credentials, Endpoints, LoginAttempt, School, mint_tt, normalize_username, parse_callback,
};

/// How long a person has to sign in and paste the address back.
const ATTEMPT_TTL_SECS: u64 = 10 * 60;
const NONCE_LEN: usize = 12;
/// The request bodies are a username, a pasted address or an opaque token.
const MAX_BODY_BYTES: usize = 16 * 1024;
const ATTEMPT: &str = "corvus-signin-attempt-v1";
const RENEWAL: &str = "corvus-signin-renewal-v1";

#[derive(Debug, thiserror::Error)]
pub enum SignInError {
    /// The request was wrong or stale, and starting over fixes it.
    #[error("{0}")]
    BadRequest(String),
    /// Blackbaud no longer honours the saved credentials, so the person must sign in again.
    #[error("The Blackbaud sign-in has expired. Sign in again.")]
    Expired,
    /// Blackbaud refused or failed. Nothing from its response is passed on.
    #[error("Blackbaud didn't accept that. Start the sign-in again.")]
    Upstream,
}

pub struct Started {
    pub url: String,
    pub attempt: String,
}

pub struct SignedIn {
    pub session: String,
    pub renewal: String,
    pub instance: String,
}

#[derive(Serialize, Deserialize)]
struct Attempt {
    state: String,
    cookies: BTreeMap<String, String>,
    issued_at: u64,
}

pub struct SignIn {
    school: School,
    endpoints: Endpoints,
    cipher: ChaCha20Poly1305,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl SignIn {
    /// `secret` must be at least 32 characters. It encrypts the tokens handed to phones, so
    /// changing it ends every sign-in in progress and every saved renewal.
    pub fn new(school: School, secret: &str) -> Result<Self> {
        if secret.len() < 32 {
            bail!("the sign-in key must be at least 32 characters");
        }
        let key = Sha256::digest(secret.as_bytes());
        Ok(Self {
            endpoints: Endpoints::for_school(&school),
            school,
            cipher: ChaCha20Poly1305::new(Key::from_slice(&key)),
            clock: Arc::new(unix_now),
        })
    }

    #[cfg(test)]
    fn with_endpoints(mut self, endpoints: Endpoints) -> Self {
        self.endpoints = endpoints;
        self
    }

    #[cfg(test)]
    fn with_clock(mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    fn seal<T: Serialize>(&self, purpose: &str, value: &T) -> Result<String> {
        let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let plain = serde_json::to_vec(value)?;
        let sealed = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: &plain,
                    aad: purpose.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("cannot seal the token"))?;
        let mut bytes = nonce.to_vec();
        bytes.extend(sealed);
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    /// `None` for anything that isn't a token this service made for this purpose.
    fn open<T: DeserializeOwned>(&self, purpose: &str, token: &str) -> Option<T> {
        let bytes = URL_SAFE_NO_PAD.decode(token.trim()).ok()?;
        if bytes.len() <= NONCE_LEN {
            return None;
        }
        let (nonce, sealed) = bytes.split_at(NONCE_LEN);
        let plain = self
            .cipher
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: purpose.as_bytes(),
                },
            )
            .ok()?;
        serde_json::from_slice(&plain).ok()
    }

    pub async fn start(&self, username: &str) -> Result<Started, SignInError> {
        let username = normalize_username(username)
            .map_err(|_| SignInError::BadRequest("Enter your school username.".into()))?;
        let (attempt, url) =
            LoginAttempt::start(&self.endpoints, &username, &self.school.email_domain)
                .await
                .map_err(|_| SignInError::Upstream)?;
        let (state, cookies) = attempt.snapshot();
        let attempt = self
            .seal(
                ATTEMPT,
                &Attempt {
                    state,
                    cookies,
                    issued_at: (self.clock)(),
                },
            )
            .map_err(|_| SignInError::Upstream)?;
        Ok(Started { url, attempt })
    }

    pub async fn finish(&self, attempt: &str, callback: &str) -> Result<SignedIn, SignInError> {
        let stale = || SignInError::BadRequest("That sign-in timed out. Start again.".into());
        let saved: Attempt = self.open(ATTEMPT, attempt).ok_or_else(stale)?;
        if (self.clock)().saturating_sub(saved.issued_at) > ATTEMPT_TTL_SECS {
            return Err(stale());
        }
        // Only the state and code in the pasted address are used, never its host.
        let wrong_address = || {
            SignInError::BadRequest(
                "That isn't the address from the Blackbaud error page. Copy the whole address and try again."
                    .into(),
            )
        };
        let (state, _) = parse_callback(callback.trim()).map_err(|_| wrong_address())?;
        if state != saved.state {
            return Err(wrong_address());
        }
        let resumed = LoginAttempt::resume(&self.endpoints, saved.state, saved.cookies)
            .map_err(|_| SignInError::Upstream)?;
        let credentials = resumed
            .finish(callback.trim())
            .await
            .map_err(|_| SignInError::Upstream)?;
        self.mint(&credentials).await
    }

    pub async fn renew(&self, renewal: &str) -> Result<SignedIn, SignInError> {
        let credentials: Credentials = self
            .open(RENEWAL, renewal)
            .ok_or_else(|| SignInError::BadRequest("That renewal token isn't valid.".into()))?;
        self.mint(&credentials).await
    }

    async fn mint(&self, credentials: &Credentials) -> Result<SignedIn, SignInError> {
        let (session, renewed) = mint_tt(&self.endpoints, credentials)
            .await
            .map_err(|error| {
                if error.to_string().contains("sign in again") {
                    SignInError::Expired
                } else {
                    SignInError::Upstream
                }
            })?;
        let renewal = self
            .seal(RENEWAL, &renewed)
            .map_err(|_| SignInError::Upstream)?;
        Ok(SignedIn {
            session,
            renewal,
            instance: self.school.instance.clone(),
        })
    }
}

#[derive(Deserialize)]
struct StartBody {
    username: String,
}

#[derive(Deserialize)]
struct FinishBody {
    attempt: String,
    callback: String,
}

#[derive(Deserialize)]
struct RenewBody {
    renewal: String,
}

fn body<T: DeserializeOwned>(bytes: &Bytes) -> Result<T, SignInError> {
    serde_json::from_slice(bytes)
        .map_err(|_| SignInError::BadRequest("The request wasn't in the expected form.".into()))
}

fn json(value: serde_json::Value) -> Response {
    (
        StatusCode::OK,
        [
            ("content-type", "application/json"),
            ("cache-control", "no-store"),
        ],
        value.to_string(),
    )
        .into_response()
}

impl IntoResponse for SignInError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Expired => StatusCode::UNAUTHORIZED,
            Self::Upstream => StatusCode::BAD_GATEWAY,
        };
        // Fixed messages only: nothing the caller sent or Blackbaud returned is echoed.
        (
            status,
            [
                ("content-type", "application/json"),
                ("cache-control", "no-store"),
            ],
            serde_json::json!({ "error": self.to_string() }).to_string(),
        )
            .into_response()
    }
}

async fn start(State(service): State<Arc<SignIn>>, bytes: Bytes) -> Result<Response, SignInError> {
    let request: StartBody = body(&bytes)?;
    let started = service.start(&request.username).await?;
    Ok(json(
        serde_json::json!({ "url": started.url, "attempt": started.attempt }),
    ))
}

async fn finish(State(service): State<Arc<SignIn>>, bytes: Bytes) -> Result<Response, SignInError> {
    let request: FinishBody = body(&bytes)?;
    let done = service.finish(&request.attempt, &request.callback).await?;
    Ok(signed_in(done))
}

async fn renew(State(service): State<Arc<SignIn>>, bytes: Bytes) -> Result<Response, SignInError> {
    let request: RenewBody = body(&bytes)?;
    Ok(signed_in(service.renew(&request.renewal).await?))
}

fn signed_in(done: SignedIn) -> Response {
    json(serde_json::json!({
        "session": done.session,
        "renewal": done.renewal,
        "instance": done.instance,
    }))
}

/// `POST /signin/start`, `/signin/finish` and `/signin/renew`, JSON in and out.
pub fn router(service: Arc<SignIn>) -> Router {
    Router::new()
        .route("/signin/start", post(start))
        .route("/signin/finish", post(finish))
        .route("/signin/renew", post(renew))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(service)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use std::sync::atomic::{AtomicU64, Ordering};
    use tower::ServiceExt;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_string_contains, header, header_regex, method, path},
    };

    const SECRET: &str = "0123456789abcdef0123456789abcdef";
    const CALLBACK_PATH: &str = "/azureadb2c/v2/callback/bbid";

    struct Mocks {
        sts: MockServer,
        sso: MockServer,
        endpoints: Endpoints,
        _lms: MockServer,
    }

    /// Blackbaud stand-ins for the whole flow: sign-in state, callback, token, cookie, renew, LMS.
    async fn blackbaud() -> Mocks {
        let sts = MockServer::start().await;
        let sso = MockServer::start().await;
        let lms = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/azureadb2c/v2/state"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("set-cookie", "AuthSvc.AzureSignInState=abc; Path=/; Secure")
                    .set_body_string(r#"{"state":"ST"}"#),
            )
            .mount(&sts)
            .await;
        Mock::given(method("GET"))
            .and(path(CALLBACK_PATH))
            .and(header_regex("cookie", "AuthSvc.AzureSignInState=abc"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", "https://app.blackbaud.com/signin/")
                    .append_header("set-cookie", "AuthSvcToken=blackbaud%2Bside; path=/")
                    .append_header("set-cookie", "userDataSessionID=B1; path=/"),
            )
            .mount(&sts)
            .await;
        Mock::given(method("POST"))
            .and(path("/session/csrf"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"csrf_token":"C1"}"#))
            .mount(&sts)
            .await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .and(header("x-csrf", "C1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"access_token":"AT"}"#))
            .mount(&sts)
            .await;
        Mock::given(method("POST"))
            .and(path("/cookie"))
            .and(body_string_contains("accessToken=AT"))
            .respond_with(
                ResponseTemplate::new(302)
                    .append_header("set-cookie", "userDataSessionID=U1%7Cx; path=/")
                    .append_header("set-cookie", "AuthSvcToken=sso%2Bside; path=/"),
            )
            .mount(&sso)
            .await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .and(header("x-csrf", "token_needed"))
            .and(header_regex("cookie", "AuthSvcToken=(sso%2Bside|rotated)"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"access_token":"BEARER"}"#),
            )
            .mount(&sso)
            .await;
        Mock::given(method("POST"))
            .and(path("/session/csrf"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"csrf_token":"C2"}"#))
            .mount(&sso)
            .await;
        Mock::given(method("POST"))
            .and(path("/session/renew"))
            .and(header("x-csrf", "C2"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("set-cookie", "AuthSvcToken=rotated; path=/"),
            )
            .mount(&sso)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/bbid/login"))
            .and(header("authorization", "Bearer BEARER"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("set-cookie", "t=TT123; path=/; secure; httponly")
                    .set_body_string(r#"{"LoginSuccessful":true}"#),
            )
            .mount(&lms)
            .await;

        let endpoints = Endpoints {
            sts: sts.uri(),
            sts_sso: sso.uri(),
            lms: lms.uri(),
            b2c_authorize: "https://id.blackbaud.com/authorize".into(),
        };
        Mocks {
            sts,
            sso,
            endpoints,
            _lms: lms,
        }
    }

    fn school() -> School {
        School::new("hunterschools", "hunterschools.org").unwrap()
    }

    async fn service() -> (SignIn, Mocks) {
        let mocks = blackbaud().await;
        let service = SignIn::new(school(), SECRET)
            .unwrap()
            .with_endpoints(mocks.endpoints.clone());
        (service, mocks)
    }

    fn callback(mocks: &Mocks) -> String {
        format!("{}{CALLBACK_PATH}?state=ST&code=CODE", mocks.sts.uri())
    }

    #[test]
    fn short_keys_are_refused() {
        assert!(SignIn::new(school(), "too short").is_err());
    }

    #[test]
    fn tokens_open_only_with_the_same_key_and_purpose_and_resist_tampering() {
        let a = SignIn::new(school(), SECRET).unwrap();
        let b = SignIn::new(school(), "ffffffffffffffffffffffffffffffff").unwrap();
        let token = a.seal(ATTEMPT, &vec!["x".to_string()]).unwrap();

        assert_eq!(
            a.open::<Vec<String>>(ATTEMPT, &token),
            Some(vec!["x".to_string()])
        );
        assert_eq!(b.open::<Vec<String>>(ATTEMPT, &token), None, "another key");
        assert_eq!(
            a.open::<Vec<String>>(RENEWAL, &token),
            None,
            "another purpose"
        );
        let mut bytes = URL_SAFE_NO_PAD.decode(&token).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(
            a.open::<Vec<String>>(ATTEMPT, &URL_SAFE_NO_PAD.encode(bytes)),
            None,
            "tampered"
        );
        assert_eq!(a.open::<Vec<String>>(ATTEMPT, "not a token"), None);
        assert_eq!(a.open::<Vec<String>>(ATTEMPT, ""), None);
    }

    #[tokio::test]
    async fn start_returns_the_sign_in_address_and_an_opaque_attempt() {
        let (service, _mocks) = service().await;
        let started = service.start("student@hunterschools.org").await.unwrap();

        assert!(started.url.contains("state=ST"));
        assert!(
            started
                .url
                .contains("login_hint=student%40hunterschools.org")
        );
        let raw = URL_SAFE_NO_PAD.decode(&started.attempt).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(
            !text.contains("abc") && !text.contains("ST"),
            "the attempt must be sealed"
        );
    }

    #[tokio::test]
    async fn start_rejects_a_bad_username_before_calling_blackbaud() {
        let (service, _mocks) = service().await;
        for bad in ["", "two words", "a@b@c"] {
            assert!(
                matches!(service.start(bad).await, Err(SignInError::BadRequest(_))),
                "{bad:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_whole_flow_signs_in_and_renews_without_the_server_remembering_anything() {
        let (service, mocks) = service().await;
        let started = service.start("student").await.unwrap();
        let done = service
            .finish(&started.attempt, &callback(&mocks))
            .await
            .unwrap();

        assert_eq!(done.session, "TT123");
        assert_eq!(done.instance, "hunterschools");

        // A fresh service with the same key (a restart, or another machine) can renew.
        let again = SignIn::new(school(), SECRET)
            .unwrap()
            .with_endpoints(mocks.endpoints.clone());
        let renewed = again.renew(&done.renewal).await.unwrap();
        assert_eq!(renewed.session, "TT123");
        assert_ne!(
            renewed.renewal, done.renewal,
            "each renewal is sealed with a new nonce"
        );
    }

    #[tokio::test]
    async fn finish_refuses_foreign_addresses_wrong_state_and_old_attempts() {
        let (service, mocks) = service().await;
        let started = service.start("student").await.unwrap();

        for wrong in [
            "https://example.com/somewhere?state=ST&code=C".to_string(),
            format!("{}{CALLBACK_PATH}?state=OTHER&code=C", mocks.sts.uri()),
            format!("{}{CALLBACK_PATH}?state=ST", mocks.sts.uri()),
            "not a url".to_string(),
        ] {
            assert!(
                matches!(
                    service.finish(&started.attempt, &wrong).await,
                    Err(SignInError::BadRequest(_))
                ),
                "{wrong}"
            );
        }
        assert!(matches!(
            service.finish("garbage", &callback(&mocks)).await,
            Err(SignInError::BadRequest(_))
        ));

        let issued = AtomicU64::new(1_000);
        let late = Arc::new(issued);
        let clock = Arc::clone(&late);
        let timed = SignIn::new(school(), SECRET)
            .unwrap()
            .with_endpoints(mocks.endpoints.clone())
            .with_clock(move || clock.load(Ordering::SeqCst));
        let started = timed.start("student").await.unwrap();
        late.store(1_000 + ATTEMPT_TTL_SECS + 1, Ordering::SeqCst);
        assert!(matches!(
            timed.finish(&started.attempt, &callback(&mocks)).await,
            Err(SignInError::BadRequest(_))
        ));
    }

    #[tokio::test]
    async fn a_code_blackbaud_refuses_is_an_upstream_failure_not_a_bad_address() {
        let (service, mocks) = service().await;
        let started = service.start("student").await.unwrap();
        // The mock for the callback is already mounted, so point finish at a server that refuses.
        let refusing = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(CALLBACK_PATH))
            .respond_with(ResponseTemplate::new(400).set_body_string("code already used"))
            .mount(&refusing)
            .await;
        let mut endpoints = mocks.endpoints.clone();
        endpoints.sts = refusing.uri();
        let refused = SignIn::new(school(), SECRET)
            .unwrap()
            .with_endpoints(endpoints);
        let error = refused
            .finish(&started.attempt, &callback(&mocks))
            .await
            .err()
            .expect("the redeem must fail");
        assert!(matches!(error, SignInError::Upstream), "{error:?}");
        assert!(!error.to_string().contains("already used"));
    }

    #[tokio::test]
    async fn an_attempt_cannot_be_used_as_a_renewal_or_the_reverse() {
        let (service, mocks) = service().await;
        let started = service.start("student").await.unwrap();
        assert!(matches!(
            service.renew(&started.attempt).await,
            Err(SignInError::BadRequest(_))
        ));
        let done = service
            .finish(&started.attempt, &callback(&mocks))
            .await
            .unwrap();
        assert!(matches!(
            service.finish(&done.renewal, &callback(&mocks)).await,
            Err(SignInError::BadRequest(_))
        ));
    }

    #[tokio::test]
    async fn renew_reports_expiry_when_blackbaud_refuses_the_saved_credentials() {
        let sso = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&sso)
            .await;
        let endpoints = Endpoints {
            sts: "http://127.0.0.1:9".into(),
            sts_sso: sso.uri(),
            lms: "http://127.0.0.1:9".into(),
            b2c_authorize: "https://id.blackbaud.com/authorize".into(),
        };
        let service = SignIn::new(school(), SECRET)
            .unwrap()
            .with_endpoints(endpoints);
        let renewal = service
            .seal(
                RENEWAL,
                &Credentials {
                    auth_svc_token: "A".into(),
                    user_data_session_id: "U".into(),
                },
            )
            .unwrap();
        assert!(matches!(
            service.renew(&renewal).await,
            Err(SignInError::Expired)
        ));
    }

    async fn call(
        service: Arc<SignIn>,
        uri: &str,
        method: &str,
        text: &str,
    ) -> (StatusCode, String) {
        let response = router(service)
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(text.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn the_http_routes_return_json_with_fixed_error_messages() {
        let (service, mocks) = service().await;
        let service = Arc::new(service);

        let (status, text) = call(
            service.clone(),
            "/signin/start",
            "POST",
            r#"{"username":"student"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let started: serde_json::Value = serde_json::from_str(&text).unwrap();
        let attempt = started["attempt"].as_str().unwrap();

        let finish_body = serde_json::json!({ "attempt": attempt, "callback": callback(&mocks) });
        let (status, text) = call(
            service.clone(),
            "/signin/finish",
            "POST",
            &finish_body.to_string(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let signed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(signed["session"], "TT123");
        assert_eq!(signed["instance"], "hunterschools");

        let renew_body = serde_json::json!({ "renewal": signed["renewal"] });
        let (status, text) = call(
            service.clone(),
            "/signin/renew",
            "POST",
            &renew_body.to_string(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text}");

        // A bad callback is a 400 that doesn't repeat what was sent.
        let secret_code = "SUPERSECRETCODE";
        let bad = serde_json::json!({
            "attempt": attempt,
            "callback": format!("{}{CALLBACK_PATH}?state=WRONG&code={secret_code}", mocks.sts.uri()),
        });
        let (status, text) =
            call(service.clone(), "/signin/finish", "POST", &bad.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            !text.contains(secret_code) && !text.contains("WRONG"),
            "{text}"
        );

        let (status, _) = call(service.clone(), "/signin/start", "POST", "{nope").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call(service.clone(), "/signin/start", "POST", r#"{"user":"x"}"#).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call(service.clone(), "/signin/elsewhere", "POST", "{}").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(service.clone(), "/signin/start", "GET", "").await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        let huge = format!(r#"{{"username":"{}"}}"#, "a".repeat(MAX_BODY_BYTES + 1));
        let (status, _) = call(service, "/signin/start", "POST", &huge).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

        let _ = &mocks.sso;
    }
}
