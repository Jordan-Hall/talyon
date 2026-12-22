//! The brand's server over HTTPS: signing in, and the calls that connect an MT5
//! account. The same rules as the Windows app (HubAuth.cs, HubClient.cs) and the
//! Android app. Nothing here can carry an MT5 password.

use super::store::Secrets;
use super::{lock, now_ms, random_hex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// A refusal or failure. Code 0: the server was not reached.
#[derive(Clone, PartialEq, Debug)]
pub struct HubError {
    pub code: u16,
    pub message: String,
}

impl HubError {
    pub fn new(code: u16, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    fn signed_out(reason: &str) -> Self {
        Self::new(401, reason)
    }

    /// What failed and what to do, for the screen.
    pub fn words(&self, brand: &str) -> String {
        if self.code == 0 {
            return format!("Cannot reach {brand}. Check your connection and try again.");
        }
        if self.message == "password_change_required" {
            return format!(
                "Choose your own password first: sign in to {brand} on the web or the phone app."
            );
        }
        let mut chars = self.message.chars();
        let text: String = chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect())
            .unwrap_or_default();
        let text = text.trim_end_matches('.');
        if self.code == 403 {
            format!("Not allowed: {text}.")
        } else {
            format!("{text}.")
        }
    }
}

/// One HTTP request. `Err` means no answer came back.
pub trait Http: Send + Sync {
    fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<String>,
        token: Option<&str>,
    ) -> Result<(u16, String), ()>;
}

/// `None` when the system could not set one up: every request then fails as
/// unreachable.
pub struct WebHttp(Option<reqwest::blocking::Client>);

impl WebHttp {
    fn with(builder: reqwest::blocking::ClientBuilder) -> Self {
        Self(
            builder
                .timeout(std::time::Duration::from_secs(30))
                .user_agent("KedgeDesktop/1.0")
                .build()
                .ok(),
        )
    }

    pub fn new() -> Self {
        Self::with(reqwest::blocking::Client::builder())
    }

    /// For this computer's own engine: never through a proxy.
    pub fn local() -> Self {
        Self::with(reqwest::blocking::Client::builder().no_proxy())
    }
}

impl Http for WebHttp {
    fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<String>,
        token: Option<&str>,
    ) -> Result<(u16, String), ()> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| ())?;
        let mut request = self.0.as_ref().ok_or(())?.request(method, url);
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body);
        }
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request.send().map_err(|_| ())?;
        let status = response.status().as_u16();
        Ok((status, response.text().map_err(|_| ())?))
    }
}

/// The server's own "error" sentence, or plain words for the status.
fn error_text(body: &str, code: u16) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        let text = |key: &str| v[key].as_str().filter(|s| !s.trim().is_empty());
        if let Some(error) = text("error") {
            if code == 400 && error == "invalid" {
                if let Some(detail) = text("detail") {
                    return detail.into();
                }
            }
            return error.into();
        }
    }
    match code {
        401 => "sign in again".into(),
        403 => "not allowed".into(),
        404 => "not found".into(),
        429 => "too many attempts; wait and try again".into(),
        500..=599 => "the server had a problem".into(),
        _ => format!("request failed ({code})"),
    }
}

/// What survives a restart: the refresh token and whose it is. Never the access token.
#[derive(Clone, Serialize, Deserialize)]
struct Session {
    refresh_token: String,
    refresh_until_ms: i64,
    user_id: i64,
    email: String,
    name: String,
    /// The key of a refresh under way, so an answer lost on the way back is
    /// asked for again as the same attempt and not taken for a stolen token.
    #[serde(default)]
    attempt_id: String,
}

#[derive(Default)]
struct Auth {
    session: Option<Session>,
    loaded: bool,
    tenant_id: Option<String>,
    access: Option<String>,
    access_until_ms: i64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Member {
    pub id: i64,
    pub email: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum SignedIn {
    No,
    /// The server ended the session, and why.
    Ended(String),
    Yes(Member),
}

pub enum SignIn {
    Done,
    /// The password was right and a code is owed.
    Code {
        token: String,
        methods: Vec<String>,
    },
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct HubAccount {
    pub id: i64,
    pub login: i64,
    pub server: String,
    #[serde(default)]
    pub broker: String,
    #[serde(default = "real")]
    pub mode: String,
}

fn real() -> String {
    "real".into()
}

const SESSION: &str = "session";
/// Refresh this long before the access token expires.
const MARGIN_MS: i64 = 60_000;

/// The one holder of the session.
///
/// A refresh token works once, and showing a spent one ends the whole session.
/// So one refresh runs at a time (the lock is held across it) and callers that
/// waited use its result.
pub struct Hub {
    base: String,
    tenant: String,
    http: Arc<dyn Http>,
    secrets: Arc<Secrets>,
    auth: Mutex<Auth>,
    /// The same state for the screen, never held across a request.
    view: Mutex<SignedIn>,
}

impl Hub {
    /// `remembered`: whom a file on this computer says is signed in. The
    /// password store itself is opened only when the session is needed.
    pub fn new(
        base: &str,
        tenant: &str,
        http: Arc<dyn Http>,
        secrets: Arc<Secrets>,
        remembered: Option<Member>,
    ) -> Self {
        Self {
            base: base.trim().trim_end_matches('/').into(),
            tenant: tenant.trim().into(),
            http,
            secrets,
            auth: Mutex::default(),
            view: Mutex::new(remembered.map_or(SignedIn::No, SignedIn::Yes)),
        }
    }

    pub fn signed_in(&self) -> SignedIn {
        lock(&self.view).clone()
    }

    pub fn member(&self) -> Option<Member> {
        match self.signed_in() {
            SignedIn::Yes(m) => Some(m),
            _ => None,
        }
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        token: Option<&str>,
    ) -> Result<Value, HubError> {
        let (code, text) = self
            .http
            .send(method, &format!("{}{path}", self.base), body, token)
            .map_err(|()| HubError::new(0, "could not reach the server"))?;
        if !(200..300).contains(&code) {
            return Err(HubError::new(code, error_text(&text, code)));
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text)
            .map_err(|_| HubError::new(0, "the server's answer could not be read"))
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, HubError> {
        self.call("POST", path, Some(body.to_string()), None)
    }

    pub fn sign_in(&self, email: &str, password: &str) -> Result<SignIn, HubError> {
        let device = if cfg!(target_os = "macos") {
            "Mac desktop"
        } else {
            "Linux desktop"
        };
        let v = self.post(
            "/v1/auth/login",
            json!({"tenant": self.tenant, "email": email.trim(), "password": password, "device": device}),
        )?;
        if v["mfa_required"].as_bool() == Some(true) {
            let token = v["mfa_token"].as_str().filter(|t| !t.is_empty());
            let methods = v["methods"].as_array().map_or_else(Vec::new, |m| {
                m.iter()
                    .filter_map(|x| x.as_str().map(Into::into))
                    .collect()
            });
            return token
                .map(|t| SignIn::Code {
                    token: t.into(),
                    methods,
                })
                .ok_or_else(|| HubError::new(0, "the server's answer was not a sign-in"));
        }
        self.accept(&v)?;
        Ok(SignIn::Done)
    }

    /// The second step: `method` is "totp", "email" or "recovery".
    pub fn answer(&self, token: &str, method: &str, code: &str) -> Result<(), HubError> {
        let v = self.post(
            "/v1/auth/mfa",
            json!({"mfa_token": token, "method": method, "code": code.trim()}),
        )?;
        self.accept(&v)
    }

    pub fn email_code(&self, token: &str) -> Result<(), HubError> {
        self.post("/v1/auth/mfa/email", json!({"mfa_token": token}))
            .map(|_| ())
    }

    fn accept(&self, tokens: &Value) -> Result<(), HubError> {
        self.install(&mut lock(&self.auth), tokens)
    }

    /// Keeps the refresh token first: the one before it is already spent.
    fn install(&self, auth: &mut Auth, v: &Value) -> Result<(), HubError> {
        let bad = || HubError::new(0, "the server's answer was not a sign-in");
        let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let access = text(&v["access_token"]).ok_or_else(bad)?;
        let refresh_token = text(&v["refresh_token"]).ok_or_else(bad)?;
        let access_for = v["access_expires_in"].as_i64().ok_or_else(bad)?;
        let refresh_for = v["refresh_expires_in"].as_i64().ok_or_else(bad)?;
        let user = &v["user"];
        let session = Session {
            refresh_token,
            refresh_until_ms: now_ms() + refresh_for.saturating_mul(1000),
            user_id: user["id"].as_i64().ok_or_else(bad)?,
            email: text(&user["email"]).unwrap_or_default(),
            name: text(&user["name"]).unwrap_or_default(),
            attempt_id: String::new(),
        };
        self.keep(&session);
        *lock(&self.view) = SignedIn::Yes(Member {
            id: session.user_id,
            email: session.email.clone(),
            name: session.name.clone(),
        });
        *auth = Auth {
            session: Some(session),
            loaded: true,
            tenant_id: text(&user["tenant_id"]),
            access: Some(access),
            access_until_ms: now_ms() + access_for.saturating_mul(1000),
        };
        Ok(())
    }

    fn keep(&self, session: &Session) {
        if let Ok(text) = serde_json::to_string(session) {
            self.secrets.set(SESSION, &text);
        }
    }

    fn end(&self, auth: &mut Auth, view: SignedIn) {
        self.secrets.delete(SESSION);
        *auth = Auth {
            loaded: true,
            ..Auth::default()
        };
        *lock(&self.view) = view;
    }

    fn ended(&self, auth: &mut Auth, reason: &str) -> HubError {
        self.end(auth, SignedIn::Ended(reason.into()));
        HubError::signed_out(reason)
    }

    /// Forgets the session here at once, then tells the server.
    pub fn sign_out(&self) {
        let spent = {
            let mut auth = lock(&self.auth);
            let _ = self.load(&mut auth);
            let token = auth.session.as_ref().map(|s| s.refresh_token.clone());
            self.end(&mut auth, SignedIn::No);
            token
        };
        if let Some(token) = spent {
            let _ = self.post("/v1/auth/logout", json!({"refresh_token": token}));
        }
    }

    fn load(&self, auth: &mut Auth) -> Result<(), HubError> {
        if auth.loaded {
            return Ok(());
        }
        // A store that is locked or refused is not a sign-out: try again next time.
        let text = self.secrets.get(SESSION).map_err(|_| {
            HubError::new(
                401,
                "this computer's password store is locked; unlock it, or sign in again",
            )
        })?;
        auth.loaded = true;
        auth.session = text.and_then(|t| serde_json::from_str(&t).ok());
        if auth.session.is_none() {
            *lock(&self.view) = SignedIn::No;
        }
        Ok(())
    }

    /// A current access token. `refused` is one the server has just turned
    /// down: refresh, unless another caller already replaced it.
    fn access(&self, refused: Option<&str>) -> Result<String, HubError> {
        let mut auth = lock(&self.auth);
        self.load(&mut auth)?;
        if let Some(access) = &auth.access {
            if now_ms() < auth.access_until_ms - MARGIN_MS && Some(access.as_str()) != refused {
                return Ok(access.clone());
            }
        }
        let Some(mut session) = auth.session.clone() else {
            return Err(HubError::signed_out("sign in to use your account"));
        };
        if session.refresh_until_ms <= now_ms() {
            return Err(self.ended(&mut auth, "Your session has expired. Sign in again."));
        }
        if session.attempt_id.is_empty() {
            session.attempt_id = random_hex(16);
            self.keep(&session);
            auth.session = Some(session.clone());
        }
        let answer = self.post(
            "/v1/auth/refresh",
            json!({"refresh_token": session.refresh_token, "attempt_id": session.attempt_id}),
        );
        let tokens = match answer {
            Err(e) if e.code == 401 => {
                return Err(self.ended(&mut auth, "Your session ended. Sign in again."))
            }
            other => other?,
        };
        let same_tenant = auth.tenant_id.is_none()
            || auth.tenant_id.as_deref() == tokens["user"]["tenant_id"].as_str();
        if tokens["user"]["id"].as_i64() != Some(session.user_id) || !same_tenant {
            return Err(self.ended(&mut auth, "The member account changed. Sign in again."));
        }
        self.install(&mut auth, &tokens)?;
        auth.access
            .clone()
            .ok_or_else(|| HubError::signed_out("sign in again"))
    }

    /// A signed-in call. A 401 refreshes once and repeats it.
    fn authed(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, HubError> {
        let who = self
            .member()
            .ok_or_else(|| HubError::signed_out("sign in to use your account"))?
            .id;
        let body = body.map(|b| b.to_string());
        let token = self.access(None)?;
        let mut answer = self.call(method, path, body.clone(), Some(&token));
        if matches!(&answer, Err(e) if e.code == 401) {
            let token = self.access(Some(&token))?;
            answer = self.call(method, path, body, Some(&token));
        }
        // An answer for a member who has since signed out is not for this screen.
        if self.member().map(|m| m.id) != Some(who) {
            return Err(HubError::signed_out("the session changed; try again"));
        }
        answer
    }

    pub fn accounts(&self) -> Result<Vec<HubAccount>, HubError> {
        let v = self.authed("GET", "/v1/accounts", None)?;
        serde_json::from_value(v["accounts"].clone())
            .map_err(|_| HubError::new(0, "the server's answer had no accounts"))
    }

    /// Login, server, broker and mode: exactly these four.
    pub fn add_account(
        &self,
        login: i64,
        server: &str,
        broker: &str,
        mode: &str,
    ) -> Result<HubAccount, HubError> {
        let v = self.authed(
            "POST",
            "/v1/accounts",
            Some(json!({"login": login, "server": server, "broker": broker, "mode": mode})),
        )?;
        serde_json::from_value(v["account"].clone())
            .map_err(|_| HubError::new(0, "the server's answer had no account"))
    }

    pub fn native_profile(&self, account_id: i64) -> Result<Value, HubError> {
        self.authed(
            "GET",
            &format!("/v1/accounts/{account_id}/native-profile"),
            None,
        )
    }

    /// MT5 servers by broker or server name, best match first. Blank: only the
    /// brokers to offer first.
    pub fn search(&self, query: &str) -> Result<Value, HubError> {
        let url = reqwest::Url::parse_with_params("http://x/v1/mt5/servers", [("q", query.trim())])
            .map_err(|_| HubError::new(400, "that search could not be sent"))?;
        let v = self.authed(
            "GET",
            &format!("/v1/mt5/servers?{}", url.query().unwrap_or("q=")),
            None,
        )?;
        let servers = v["servers"]
            .as_array()
            .ok_or_else(|| HubError::new(0, "the server's answer had no broker servers"))?;
        let servers: Vec<Value> = servers
            .iter()
            .filter(|s| s["name"].as_str().is_some_and(|n| !n.is_empty()))
            .map(|s| {
                json!({
                    "name": s["name"],
                    "company": s["company"].as_str().unwrap_or(""),
                    "demo": s["mode"].as_str() == Some("demo"),
                    "reachable": s["addresses"].as_array().is_some_and(|a| !a.is_empty()),
                })
            })
            .collect();
        let suggested: Vec<Value> = v["suggested"].as_array().map_or_else(Vec::new, |s| {
            s.iter()
                .map(|b| json!({"name": b["name"].as_str().unwrap_or(""), "query": b["query"].as_str().unwrap_or("")}))
                .collect()
        });
        Ok(json!({
            "servers": servers,
            "suggested": suggested,
            "truncated": v["truncated"].as_bool() == Some(true),
        }))
    }
}
