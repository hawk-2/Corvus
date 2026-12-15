//! Blackbaud school sign-in and the saved Corvus session file.
//!
//! The interactive flow is the same one Bromine uses:
//!
//! ```text
//!   1. POST sts.sky/azureadb2c/v2/state          -> state (+ AuthSvc.AzureSignInState cookie)
//!   2. browser: id.blackbaud.com/.../authorize   -> Google -> sts.sky/azureadb2c/v2/callback/bbid
//!   3. capture.user.js POSTs that callback URL to 127.0.0.1:8420
//!   4. redeem the callback (state + code) for sts-sso credentials
//!   5. POST sts-sso/oauth2/token                 -> LMS bearer token
//!   6. GET  LMS/api/bbid/login                   -> `t` session cookie
//! ```
//!
//! The `t` cookie is what [`BlackbaudClient::school_session`](crate::blackbaud::client::BlackbaudClient::school_session)
//! needs. [`interactive_login`] writes it, together with the renewable sts-sso credentials and the
//! school instance, to `~/.corvus/session.json` (0600). Corvus reads `CORVUS_HUNTER_SESSION` first,
//! then that file.

use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::{
    Client, Response,
    header::{HeaderMap, SET_COOKIE},
};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use url::Url;

pub const CAPTURE_PORT: u16 = 8420;
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const DEFAULT_INSTANCE: &str = "hunterschools";
pub const DEFAULT_EMAIL_DOMAIN: &str = "hunterschools.org";
const ENV_ID: &str = "p-9A4jO0o5LESTJyyg7MVsCA";
const B2C_CLIENT_ID: &str = "886aaf26-fc86-43b6-a838-fdc1eef0c3f9";
const B2C_POLICY: &str = "B2C_1A_OIDC";
const CALLBACK_PATH: &str = "/azureadb2c/v2/callback/bbid";

/// A Blackbaud K-12 instance: the `myschoolapp.com` subdomain plus the school's email domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct School {
    pub instance: String,
    pub email_domain: String,
}

impl Default for School {
    fn default() -> Self {
        Self {
            instance: DEFAULT_INSTANCE.into(),
            email_domain: DEFAULT_EMAIL_DOMAIN.into(),
        }
    }
}

impl School {
    pub fn new(instance: &str, email_domain: &str) -> Result<Self> {
        let instance = instance.trim().to_ascii_lowercase();
        if instance.is_empty()
            || !instance
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            || instance.starts_with('-')
            || instance.ends_with('-')
        {
            bail!("invalid Blackbaud instance {instance:?}; use the part before .myschoolapp.com");
        }
        Ok(Self {
            instance,
            email_domain: normalize_domain(email_domain)?,
        })
    }

    pub fn lms_url(&self) -> String {
        format!("https://{}.myschoolapp.com", self.instance)
    }

    /// The school recorded in a saved session, when the file has both fields.
    pub fn from_session(session: &SavedSession) -> Option<Result<Self>> {
        match (&session.instance, &session.email_domain) {
            (Some(instance), Some(email_domain)) => Some(Self::new(instance, email_domain)),
            _ => None,
        }
    }
}

fn normalize_domain(input: &str) -> Result<String> {
    let domain = input.trim().trim_start_matches('@').to_ascii_lowercase();
    if domain.is_empty()
        || domain.len() > 253
        || domain.starts_with('.')
        || domain.ends_with('.')
        || !domain.contains('.')
        || !domain
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
    {
        bail!("invalid school email domain {input:?}");
    }
    Ok(domain)
}

/// The sts-sso cookies that let a later sign-in mint another `t` without the browser.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub auth_svc_token: String,
    pub user_data_session_id: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credentials(<redacted>)")
    }
}

impl Credentials {
    fn bag(&self) -> CookieBag {
        let mut bag = CookieBag::new();
        bag.set("AuthSvcToken", &self.auth_svc_token);
        bag.set("userDataSessionID", &self.user_data_session_id);
        bag
    }

    fn from_bag(bag: &CookieBag) -> Result<Self> {
        let get = |name: &str| {
            bag.get(name)
                .map(str::to_owned)
                .ok_or_else(|| anyhow!("sign-in response did not set the {name:?} cookie"))
        };
        Ok(Self {
            auth_svc_token: get("AuthSvcToken")?,
            user_data_session_id: get("userDataSessionID")?,
        })
    }
}

/// The generated file. Credentials and the session cookie are live secrets.
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedSession {
    pub username: String,
    pub tt: String,
    pub credentials: Credentials,
    /// The `myschoolapp.com` instance this session belongs to. Older files omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// The school email domain used for sign-in. Older files omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_domain: Option<String>,
}

impl std::fmt::Debug for SavedSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedSession")
            .field("username", &self.username)
            .field("tt", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl SavedSession {
    pub fn load(path: &Path) -> Result<Option<Self>> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("invalid session file {}", path.display()))
                .map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => {
                Err(error).with_context(|| format!("cannot read session file {}", path.display()))
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let directory = path.parent().unwrap_or_else(|| Path::new("."));
        let created = !directory.exists();
        fs::create_dir_all(directory)
            .with_context(|| format!("cannot create {}", directory.display()))?;
        #[cfg(unix)]
        if created {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))
                .with_context(|| format!("cannot restrict {}", directory.display()))?;
        }

        let temporary = path.with_extension("tmp");
        write_private(&temporary, &serde_json::to_vec(self)?)
            .with_context(|| format!("cannot write {}", temporary.display()))?;
        fs::rename(&temporary, path)
            .with_context(|| format!("cannot replace {}", path.display()))?;
        Ok(())
    }
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::write(path, bytes)
}

/// `$CORVUS_SESSION_FILE`, else `~/.corvus/session.json`.
pub fn session_path() -> Result<PathBuf> {
    if let Some(path) = env::var_os("CORVUS_SESSION_FILE").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .ok_or_else(|| anyhow!("cannot find the home directory for the session file"))?;
    Ok(PathBuf::from(home).join(".corvus").join("session.json"))
}

/// The session Corvus should use, plus the school recorded with it.
pub struct SessionAccess {
    pub credential: SecretString,
    pub school: Option<School>,
}

/// Resolve the saved session file, if there is one.
pub fn saved_session() -> Result<Option<SavedSession>> {
    SavedSession::load(&session_path()?)
}

/// `CORVUS_HUNTER_SESSION` when set, else the saved file (including its school).
pub fn session_access() -> Result<SessionAccess> {
    if let Ok(explicit) = env::var("CORVUS_HUNTER_SESSION")
        && !explicit.is_empty()
    {
        return Ok(SessionAccess {
            credential: SecretString::from(explicit),
            school: None,
        });
    }

    let path = session_path()?;
    let saved = SavedSession::load(&path)?.ok_or_else(|| {
        anyhow!(
            "Corvus requires CORVUS_HUNTER_SESSION or a saved session file at {}. \
             Run `cargo run --locked --bin corvus-login` first.",
            path.display()
        )
    })?;
    if saved.tt.is_empty() {
        bail!(
            "the session file {} has an empty `tt` cookie",
            path.display()
        );
    }
    let school = School::from_session(&saved).transpose()?;
    Ok(SessionAccess {
        credential: SecretString::from(saved.tt),
        school,
    })
}

/// The session credential alone, for callers that do not need the school.
pub fn session_credential() -> Result<SecretString> {
    Ok(session_access()?.credential)
}

/// Parse the B2C callback URL captured by `capture.user.js`.
pub fn parse_callback(url: &str) -> Result<(String, String)> {
    let parsed = Url::parse(url).map_err(|error| anyhow!("not a URL: {error}"))?;
    if parsed.path().trim_end_matches('/') != CALLBACK_PATH {
        bail!("not a B2C callback URL: {}", parsed.path());
    }
    let find = |key: &str| {
        parsed
            .query_pairs()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    };
    match (find("state"), find("code")) {
        (Some(state), Some(code)) => Ok((state, code)),
        (None, _) => bail!("callback URL is missing \"state\""),
        (_, None) => bail!("callback URL is missing \"code\""),
    }
}

/// Split `student` or `student@school.org` into the sign-in username and optional domain.
pub fn split_username(input: &str) -> Result<(String, Option<String>)> {
    let input = input.trim();
    let (username, domain) = match input.split_once('@') {
        Some((username, domain)) => (username.trim(), Some(normalize_domain(domain)?)),
        None => (input, None),
    };
    if username.is_empty() || username.contains('@') || username.chars().any(char::is_whitespace) {
        bail!("enter your school username, or a full school email address");
    }
    Ok((username.to_owned(), domain))
}

/// Accept the part before `@` as the school username, as Bromine does.
pub fn normalize_username(input: &str) -> Result<String> {
    Ok(split_username(input)?.0)
}

/// Bind the userscript's callback port before the browser can navigate.
pub async fn capture_listener() -> Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", CAPTURE_PORT))
        .await
        .with_context(|| {
            format!(
                "cannot listen on 127.0.0.1:{CAPTURE_PORT}; is another sign-in already waiting?"
            )
        })
}

/// Run the browser sign-in, wait for the userscript, and save the session.
pub async fn interactive_login(
    username: &str,
    school: &School,
    path: &Path,
    timeout: Duration,
    announce: impl FnOnce(&str),
) -> Result<SavedSession> {
    let username = normalize_username(username)?;
    let listener = capture_listener().await?;
    let endpoints = Endpoints::for_school(school);
    let (attempt, url) = LoginAttempt::start(&endpoints, &username, &school.email_domain).await?;
    announce(&url);
    let callback = wait_for_callback(listener, timeout).await?;
    let credentials = attempt.finish(&callback).await?;
    let (tt, credentials) = mint_tt(&endpoints, &credentials).await?;
    let session = SavedSession {
        username,
        tt,
        credentials,
        instance: Some(school.instance.clone()),
        email_domain: Some(school.email_domain.clone()),
    };
    session.save(path)?;
    Ok(session)
}

/// Open a URL with the desktop's opener without letting it write over the terminal.
pub fn open_in_browser(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", ""]);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");

    command
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

#[derive(Clone)]
pub(crate) struct Endpoints {
    pub(crate) sts: String,
    pub(crate) sts_sso: String,
    pub(crate) lms: String,
    pub(crate) b2c_authorize: String,
}

impl Endpoints {
    pub(crate) fn for_school(school: &School) -> Self {
        Self {
            sts: "https://sts.sky.blackbaud.com".into(),
            sts_sso: "https://sts-sso.myschoolapp.com".into(),
            lms: school.lms_url(),
            b2c_authorize:
                "https://id.blackbaud.com/bbid.onmicrosoft.com/B2C_1A_OIDC/oauth2/v2.0/authorize"
                    .into(),
        }
    }

    fn landing_url(&self) -> String {
        format!("{}/app?svcId=edu&envId={ENV_ID}&bb_id=1#login", self.lms)
    }
}

pub(crate) struct LoginAttempt {
    endpoints: Endpoints,
    http: Client,
    state: String,
    cookies: CookieBag,
}

impl LoginAttempt {
    /// What a later request needs to pick this attempt back up: the B2C state and its cookies.
    pub(crate) fn snapshot(&self) -> (String, std::collections::BTreeMap<String, String>) {
        (self.state.clone(), self.cookies.0.clone())
    }

    /// Rebuild an attempt from a snapshot, so the server needn't remember it between requests.
    pub(crate) fn resume(
        endpoints: &Endpoints,
        state: String,
        cookies: std::collections::BTreeMap<String, String>,
    ) -> Result<Self> {
        Ok(Self {
            endpoints: endpoints.clone(),
            http: http_client()?,
            state,
            cookies: CookieBag(cookies),
        })
    }

    pub(crate) async fn start(
        endpoints: &Endpoints,
        username: &str,
        email_domain: &str,
    ) -> Result<(Self, String)> {
        let http = http_client()?;
        let login_hint = format!("{username}@{email_domain}");
        let landing = endpoints.landing_url();
        let response = http
            .post(format!("{}/azureadb2c/v2/state", endpoints.sts))
            .query(&[
                ("login_hint", login_hint.as_str()),
                ("redirectUrl", landing.as_str()),
                ("bbcid", "spa-signin"),
            ])
            .header("origin", "https://app.blackbaud.com")
            .json(&json!({
                "embedded": false,
                "policy": B2C_POLICY,
                "redirect_url": landing,
                "custom_branding_present": true,
            }))
            .send()
            .await?;
        let response = expect(response, "azureadb2c/v2/state", &[200]).await?;
        let mut cookies = CookieBag::new();
        cookies.absorb(response.headers());
        let body: Value = response
            .json()
            .await
            .context("azureadb2c/v2/state returned invalid JSON")?;
        let state = json_field(&body, "state", "azureadb2c/v2/state")?;

        let mut url =
            Url::parse(&endpoints.b2c_authorize).map_err(|error| anyhow!(error.to_string()))?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("response_mode", "query")
            .append_pair("scope", "openid")
            .append_pair("client_id", B2C_CLIENT_ID)
            .append_pair("redirect_uri", &format!("{}{CALLBACK_PATH}", endpoints.sts))
            .append_pair("state", &state)
            .append_pair("login_hint", &login_hint)
            .append_pair("domain_hint", &email_domain.replace('.', "-"));

        Ok((
            Self {
                endpoints: endpoints.clone(),
                http,
                state,
                cookies,
            },
            url.into(),
        ))
    }

    pub(crate) async fn finish(mut self, callback_url: &str) -> Result<Credentials> {
        let (state, code) = parse_callback(callback_url)?;
        if state != self.state {
            bail!("callback state does not match this login attempt");
        }
        let origin = "https://app.blackbaud.com";

        let response = self
            .http
            .get(format!("{}{CALLBACK_PATH}", self.endpoints.sts))
            .query(&[("state", state.as_str()), ("code", code.as_str())])
            .header("cookie", self.cookies.header())
            .send()
            .await?;
        let response = expect(response, "azureadb2c/v2/callback", &[302]).await?;
        self.cookies.absorb(response.headers());

        let csrf = csrf(&self.http, &self.endpoints.sts, &self.cookies, origin).await?;
        let response = self
            .http
            .post(format!("{}/oauth2/token", self.endpoints.sts))
            .header("content-type", "application/json")
            .header("x-csrf", csrf)
            .header("origin", origin)
            .header("cookie", self.cookies.header())
            .send()
            .await?;
        let access_token = json_field(
            &expect(response, "sts oauth2/token", &[200])
                .await?
                .json::<Value>()
                .await?,
            "access_token",
            "sts oauth2/token",
        )?;

        let landing = self.endpoints.landing_url();
        let response = self
            .http
            .post(format!("{}/cookie", self.endpoints.sts_sso))
            .header("origin", origin)
            .header("referer", format!("{origin}/"))
            .form(&[
                ("redirectUrl", landing.as_str()),
                ("accessToken", access_token.as_str()),
                ("stsDestinationUrl", self.endpoints.sts_sso.as_str()),
            ])
            .send()
            .await?;
        let response = expect(response, "sts-sso/cookie", &[302]).await?;
        let mut sso = CookieBag::new();
        sso.absorb(response.headers());
        Credentials::from_bag(&sso)
    }
}

async fn csrf(http: &Client, base: &str, cookies: &CookieBag, origin: &str) -> Result<String> {
    let response = http
        .post(format!("{base}/session/csrf"))
        .header("content-type", "application/json")
        .header("x-csrf", "token_needed")
        .header("origin", origin)
        .header("cookie", cookies.header())
        .send()
        .await?;
    let body = expect(response, "session/csrf", &[200])
        .await?
        .json::<Value>()
        .await?;
    json_field(&body, "csrf_token", "session/csrf")
}

/// Turn the sts-sso credentials into the LMS `t` cookie.
pub(crate) async fn mint_tt(
    endpoints: &Endpoints,
    credentials: &Credentials,
) -> Result<(String, Credentials)> {
    let http = http_client()?;
    let sso = credentials.bag();
    let origin = endpoints.lms.as_str();

    let response = http
        .post(format!("{}/oauth2/token", endpoints.sts_sso))
        .header("cookie", sso.header())
        .header("x-csrf", "token_needed")
        .header("origin", origin)
        .json(&json!({
            "environment_id": ENV_ID,
            "permission_scope": "bem-legacy",
            "svc_id": "edu",
        }))
        .send()
        .await?;
    if matches!(response.status().as_u16(), 400 | 401 | 403) {
        bail!("the Blackbaud session expired; sign in again");
    }
    let bearer = json_field(
        &expect(response, "sts-sso oauth2/token", &[200])
            .await?
            .json::<Value>()
            .await?,
        "access_token",
        "sts-sso oauth2/token",
    )?;

    let response = http
        .get(format!("{}/api/bbid/login", endpoints.lms))
        .query(&[("loginTypeId", "1")])
        .header("cookie", sso.header())
        .bearer_auth(bearer)
        .header("x-requested-with", "XMLHttpRequest")
        .send()
        .await?;
    let response = expect(response, "api/bbid/login", &[200]).await?;
    let mut login = CookieBag::new();
    login.absorb(response.headers());
    let body: Value = response
        .json()
        .await
        .context("api/bbid/login returned invalid JSON")?;
    if body.get("LoginSuccessful").and_then(Value::as_bool) != Some(true) {
        bail!("the Blackbaud LMS rejected the bearer token; sign in again");
    }
    let tt = login
        .get("t")
        .ok_or_else(|| anyhow!("api/bbid/login did not set the `t` cookie"))?
        .to_owned();

    // Best effort: keep the sts-sso session alive, but never lose the `t` we already have.
    let renewed = renew_session(&http, endpoints, &sso).await;
    Ok((tt, renewed.unwrap_or_else(|_| credentials.clone())))
}

async fn renew_session(
    http: &Client,
    endpoints: &Endpoints,
    sso: &CookieBag,
) -> Result<Credentials> {
    let origin = endpoints.lms.as_str();
    let csrf = csrf(http, &endpoints.sts_sso, sso, origin).await?;
    let response = http
        .post(format!("{}/session/renew", endpoints.sts_sso))
        .header("content-type", "application/json")
        .header("cookie", sso.header())
        .header("x-csrf", csrf)
        .header("origin", origin)
        .send()
        .await?;
    let response = expect(response, "session/renew", &[200]).await?;
    let mut bag = sso.clone();
    bag.absorb(response.headers());
    Credentials::from_bag(&bag)
}

fn http_client() -> Result<Client> {
    Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .context("cannot build the HTTP client")
}

async fn expect(response: Response, what: &str, ok: &[u16]) -> Result<Response> {
    let status = response.status().as_u16();
    if ok.contains(&status) {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    bail!(
        "{what}: unexpected HTTP {status}: {}",
        body.chars().take(200).collect::<String>()
    )
}

fn json_field(body: &Value, key: &str, what: &str) -> Result<String> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("{what}: response has no {key:?}"))
}

async fn wait_for_callback(listener: TcpListener, timeout: Duration) -> Result<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            bail!(
                "no callback received within {}s; is capture.user.js installed?",
                timeout.as_secs()
            );
        }
        match tokio::time::timeout(remaining, listener.accept()).await {
            Err(_) => {
                bail!(
                    "no callback received within {}s; is capture.user.js installed?",
                    timeout.as_secs()
                )
            }
            Ok(Err(error)) => return Err(error).context("cannot accept the browser callback"),
            Ok(Ok((mut stream, _))) => {
                let body = read_post_body(&mut stream).await;
                let _ = stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .await;
                if let Some(body) = body
                    && parse_callback(&body).is_ok()
                {
                    return Ok(body);
                }
            }
        }
    }
}

async fn read_post_body(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break index + 4;
        }
        let read = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut chunk))
            .await
            .ok()?
            .ok()?;
        if read == 0 || buffer.len() > 64 * 1024 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).to_ascii_lowercase();
    let length: usize = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let length = length.min(64 * 1024);
    while buffer.len() < header_end + length {
        let read = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut chunk))
            .await
            .ok()?
            .ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    String::from_utf8(buffer[header_end..].to_vec())
        .ok()
        .map(|body| body.trim().to_owned())
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct CookieBag(std::collections::BTreeMap<String, String>);

impl CookieBag {
    fn new() -> Self {
        Self::default()
    }

    fn set(&mut self, name: &str, value: &str) {
        self.0.insert(name.to_owned(), value.to_owned());
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// Track every `Set-Cookie` by name. Empty values delete the cookie.
    fn absorb(&mut self, headers: &HeaderMap) {
        for line in headers
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
        {
            let pair = line.split(';').next().unwrap_or_default();
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            if name.is_empty() {
                continue;
            }
            if value.is_empty() {
                self.0.remove(name);
            } else {
                self.0.insert(name.to_owned(), value.to_owned());
            }
        }
    }

    /// Keep server values exactly as sent; they must be echoed back unchanged.
    fn header(&self) -> String {
        self.0
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{HeaderMap, HeaderValue};
    use std::sync::atomic::{AtomicU64, Ordering};
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_string_contains, header, header_regex, method, path},
    };

    fn headers(lines: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for line in lines {
            headers.append(SET_COOKIE, HeaderValue::from_str(line).unwrap());
        }
        headers
    }

    fn temporary_path() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir()
            .join(format!(
                "corvus-session-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
            .join("session.json")
    }

    #[test]
    fn callbacks_are_checked_for_path_state_and_code() {
        let base = "https://sts.sky.blackbaud.com";
        assert_eq!(
            parse_callback(&format!("{base}{CALLBACK_PATH}?state=S&code=C")).unwrap(),
            ("S".into(), "C".into())
        );
        assert_eq!(
            parse_callback(&format!("{base}{CALLBACK_PATH}/?state=S&code=C%2B1")).unwrap(),
            ("S".into(), "C+1".into())
        );
        assert!(parse_callback(&format!("{base}/elsewhere?state=S&code=C")).is_err());
        assert!(parse_callback(&format!("{base}{CALLBACK_PATH}?state=S")).is_err());
        assert!(parse_callback("not a url").is_err());
    }

    #[tokio::test]
    async fn the_login_flow_mints_the_t_cookie_and_keeps_the_two_auth_tokens_apart() {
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
                    .append_header(
                        "set-cookie",
                        "AuthSvcToken=blackbaud%2Bside; domain=blackbaud.com; path=/",
                    )
                    .append_header(
                        "set-cookie",
                        "userDataSessionID=B1; domain=blackbaud.com; path=/",
                    ),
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
            .and(header_regex("cookie", "AuthSvcToken=blackbaud%2Bside"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"access_token":"AT"}"#))
            .mount(&sts)
            .await;
        Mock::given(method("POST"))
            .and(path("/cookie"))
            .and(body_string_contains("accessToken=AT"))
            .respond_with(
                ResponseTemplate::new(302)
                    .append_header(
                        "set-cookie",
                        "userDataSessionID=U1%7Cx; domain=myschoolapp.com; path=/",
                    )
                    .append_header(
                        "set-cookie",
                        "AuthSvcToken=sso%2Bside; domain=myschoolapp.com; path=/",
                    ),
            )
            .mount(&sso)
            .await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token"))
            .and(header("x-csrf", "token_needed"))
            .and(header_regex("cookie", "AuthSvcToken=sso%2Bside"))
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
        let (attempt, url) = LoginAttempt::start(&endpoints, "student", "hunterschools.org")
            .await
            .unwrap();
        assert!(url.contains("state=ST"));
        assert!(url.contains("login_hint=student%40hunterschools.org"));
        assert!(url.contains("domain_hint=hunterschools-org"));
        let credentials = attempt
            .finish(&format!("{}{CALLBACK_PATH}?state=ST&code=CODE", sts.uri()))
            .await
            .unwrap();
        assert_eq!(
            credentials,
            Credentials {
                auth_svc_token: "sso%2Bside".into(),
                user_data_session_id: "U1%7Cx".into(),
            }
        );

        let (tt, rotated) = mint_tt(&endpoints, &credentials).await.unwrap();
        assert_eq!(tt, "TT123");
        assert_eq!(rotated.auth_svc_token, "rotated");
        assert_eq!(rotated.user_data_session_id, "U1%7Cx");
    }

    #[test]
    fn usernames_accept_an_email_or_the_school_username() {
        assert_eq!(normalize_username(" student ").unwrap(), "student");
        assert_eq!(
            normalize_username("student@hunterschools.org").unwrap(),
            "student"
        );
        assert_eq!(
            split_username("Student@StLukes.org").unwrap(),
            ("Student".into(), Some("stlukes.org".into()))
        );
        assert_eq!(split_username("student").unwrap(), ("student".into(), None));
        assert!(normalize_username("stu dent@hunterschools.org").is_err());
        assert!(normalize_username("student@not a domain").is_err());
        assert!(normalize_username("student@").is_err());
        assert!(normalize_username("").is_err());
    }

    #[test]
    fn schools_accept_any_myschoolapp_instance() {
        let school = School::new("St-Lukes", "StLukes.org").unwrap();
        assert_eq!(school.instance, "st-lukes");
        assert_eq!(school.email_domain, "stlukes.org");
        assert_eq!(school.lms_url(), "https://st-lukes.myschoolapp.com");
        assert_eq!(
            Endpoints::for_school(&school).lms,
            "https://st-lukes.myschoolapp.com"
        );

        assert!(School::new("", "stlukes.org").is_err());
        assert!(School::new("st lukes", "stlukes.org").is_err());
        assert!(School::new("https://stlukes.myschoolapp.com", "stlukes.org").is_err());
        assert!(School::new("stlukes", "not a domain").is_err());
    }

    #[test]
    fn sessions_without_instance_fields_still_load() {
        let path = temporary_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"username":"student","tt":"TT","credentials":{"auth_svc_token":"A","user_data_session_id":"U"}}"#,
        )
        .unwrap();
        let saved = SavedSession::load(&path).unwrap().unwrap();
        assert_eq!(saved.instance, None);
        assert_eq!(saved.email_domain, None);
        assert!(School::from_session(&saved).is_none());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn cookie_values_are_kept_verbatim_and_the_two_auth_tokens_stay_apart() {
        let mut bag = CookieBag::new();
        bag.absorb(&headers(&[
            "AuthSvcToken=blackbaud%2Bside; domain=blackbaud.com; path=/",
            "userDataSessionID=B1; domain=blackbaud.com; path=/",
        ]));
        bag.absorb(&headers(&[
            "AuthSvcToken=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/",
            "AuthSvcToken=sso%2Bside; domain=myschoolapp.com; path=/",
            "userDataSessionID=U1%7Cx; domain=myschoolapp.com; path=/",
        ]));
        assert_eq!(bag.get("AuthSvcToken"), Some("sso%2Bside"));
        assert_eq!(
            bag.header(),
            "AuthSvcToken=sso%2Bside; userDataSessionID=U1%7Cx"
        );
        assert_eq!(
            Credentials::from_bag(&bag).unwrap(),
            Credentials {
                auth_svc_token: "sso%2Bside".into(),
                user_data_session_id: "U1%7Cx".into(),
            }
        );
    }

    #[test]
    fn the_session_round_trips_with_private_permissions_and_redacts_secrets() {
        let path = temporary_path();
        let session = SavedSession {
            username: "student".into(),
            tt: "TT-SECRET".into(),
            credentials: Credentials {
                auth_svc_token: "A%2B".into(),
                user_data_session_id: "U%7C1".into(),
            },
            instance: Some("st-lukes".into()),
            email_domain: Some("stlukes.org".into()),
        };
        assert!(SavedSession::load(&path).unwrap().is_none());
        session.save(&path).unwrap();
        let loaded = SavedSession::load(&path).unwrap().unwrap();
        assert_eq!(
            (&loaded.username, &loaded.tt),
            (&session.username, &session.tt)
        );
        assert_eq!(loaded.credentials, session.credentials);
        assert_eq!(
            School::from_session(&loaded).unwrap().unwrap(),
            School::new("st-lukes", "stlukes.org").unwrap()
        );

        let shown = format!("{loaded:?} {:?}", loaded.credentials);
        assert!(
            !shown.contains("TT-SECRET") && !shown.contains("A%2B"),
            "{shown}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(path.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }

        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn corrupt_session_files_are_reported_with_their_path() {
        let path = temporary_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not json").unwrap();
        let error = SavedSession::load(&path).unwrap_err();
        assert!(
            error.to_string().contains(&path.display().to_string()),
            "{error}"
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
