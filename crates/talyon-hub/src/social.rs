//! Sign in with Google, Facebook or X (`[web.social]`).
//!
//! A provider only ever stands in for the password. It never makes an account
//! and is never matched by email: a member connects it themselves while signed
//! in, and after that the provider's own id for them finds the account. The
//! second factor, a disabled login and a paused brand all still count, because
//! `api::social` ends in the same place a password does.
//!
//! What is waiting between leaving for the provider and coming back lives in
//! memory: ten minutes, used once, and tied to the browser that started it by
//! a cookie. A restart loses it and the member presses the button again.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::{random_token, same, sha256};
use crate::storage::{Connection, OptionalExtension, Result, params, q};
use crate::store::User;

/// `[web.social]`: which providers one site offers.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialConfig {
    /// The one address the buttons show on, e.g. "https://example.com". Each
    /// provider is told to send people back to
    /// `<origin>/v1/auth/social/<provider>/callback`.
    pub origin: String,
    #[serde(default)]
    pub google: Option<App>,
    #[serde(default)]
    pub facebook: Option<App>,
    #[serde(default)]
    pub x: Option<App>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub client_id: String,
    /// File in the secrets directory holding the client secret.
    pub secret_file: String,
}

impl SocialConfig {
    pub fn check(&self, domains: &HashMap<String, String>) -> std::result::Result<(), String> {
        let host = self.origin.strip_prefix("https://").unwrap_or("");
        if !domains.contains_key(host) {
            return Err(
                "web.social.origin must be https:// and a host in web.domains, nothing after it"
                    .into(),
            );
        }
        for app in [&self.google, &self.facebook, &self.x]
            .into_iter()
            .flatten()
        {
            if app.client_id.trim().is_empty() || app.secret_file.trim().is_empty() {
                return Err("web.social: each provider needs client_id and secret_file".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Facebook,
    X,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Google, Self::Facebook, Self::X];

    pub fn id(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Facebook => "facebook",
            Self::X => "x",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Facebook => "Facebook",
            Self::X => "X",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == s)
    }
}

/// Where a provider lives. Only tests point these anywhere else.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub me: String,
}

fn real_endpoints(p: Provider) -> Endpoints {
    let (authorize, token, me) = match p {
        Provider::Google => (
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://oauth2.googleapis.com/token",
            "",
        ),
        Provider::Facebook => (
            "https://www.facebook.com/v27.0/dialog/oauth",
            "https://graph.facebook.com/v27.0/oauth/access_token",
            "https://graph.facebook.com/v27.0/me",
        ),
        Provider::X => (
            "https://x.com/i/oauth2/authorize",
            "https://api.x.com/2/oauth2/token",
            "https://api.x.com/2/users/me",
        ),
    };
    Endpoints {
        authorize: authorize.into(),
        token: token.into(),
        me: me.into(),
    }
}

struct Ready {
    client_id: String,
    secret: String,
    at: Endpoints,
}

/// Why someone went to a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    SignIn,
    /// This member, already signed in and having just given their password.
    Connect(i64),
}

/// Who the provider says they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub provider: Provider,
    /// The provider's own id for them; never an email, which can change hands.
    pub subject: String,
    /// What the member recognises it by: an address, a name or @handle.
    pub label: String,
}

struct Leaving {
    provider: Provider,
    purpose: Purpose,
    /// SHA-256 of the cookie in the browser that started it.
    browser: Vec<u8>,
    verifier: String,
    nonce: String,
    expires_ms: i64,
}

struct Back {
    identity: Identity,
    purpose: Purpose,
    expires_ms: i64,
}

const LEAVING_MS: i64 = 10 * 60_000;
const BACK_MS: i64 = 5 * 60_000;
const MAX_WAITING: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// Unknown, spent or late, or another browser's.
    Expired(Option<Purpose>),
    /// The provider's answer was not one to trust; the reason is for the log.
    Refused(Purpose, String),
}

#[derive(Default)]
pub struct Social {
    origin: String,
    apps: HashMap<Provider, Ready>,
    http: reqwest::Client,
    leaving: Mutex<HashMap<String, Leaving>>,
    back: Mutex<HashMap<Vec<u8>, Back>>,
}

impl Social {
    pub fn from_config(cfg: &crate::config::Config) -> Self {
        let Some(s) = &cfg.web.social else {
            return Self::default();
        };
        let mut apps = Vec::new();
        for (p, app) in [
            (Provider::Google, &s.google),
            (Provider::Facebook, &s.facebook),
            (Provider::X, &s.x),
        ] {
            let Some(app) = app else { continue };
            let secret = std::fs::read_to_string(cfg.secret(&app.secret_file))
                .map(|t| t.trim().to_string())
                .unwrap_or_default();
            if secret.is_empty() {
                tracing::warn!(
                    "sign in with {} is off: {} is missing or empty",
                    p.name(),
                    app.secret_file
                );
                continue;
            }
            apps.push((
                p,
                app.client_id.trim().to_string(),
                secret,
                real_endpoints(p),
            ));
        }
        Self::new(&s.origin, apps)
    }

    pub fn new(origin: &str, apps: Vec<(Provider, String, String, Endpoints)>) -> Self {
        Self {
            origin: origin.to_string(),
            apps: apps
                .into_iter()
                .map(|(p, client_id, secret, at)| {
                    (
                        p,
                        Ready {
                            client_id,
                            secret,
                            at,
                        },
                    )
                })
                .collect(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("http client"),
            ..Self::default()
        }
    }

    /// The providers offered on this host, in the order the buttons go.
    pub fn offered(&self, host: &str) -> Vec<Provider> {
        let ours = reqwest::Url::parse(&self.origin)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string));
        if ours.as_deref() != Some(host) {
            return Vec::new();
        }
        Provider::ALL
            .into_iter()
            .filter(|p| self.apps.contains_key(p))
            .collect()
    }

    pub fn secure(&self) -> bool {
        self.origin.starts_with("https://")
    }

    /// `__Host-` keeps a subdomain from planting one; it needs https.
    pub fn cookie_name(&self) -> &'static str {
        if self.secure() {
            "__Host-gd_social"
        } else {
            "gd_social"
        }
    }

    fn redirect_uri(&self, p: Provider) -> String {
        format!("{}/v1/auth/social/{}/callback", self.origin, p.id())
    }

    /// The provider's page to send them to, and the cookie value that ties
    /// the answer to this browser. None when it is not offered, or too many
    /// are waiting.
    pub fn leave(&self, p: Provider, purpose: Purpose, now_ms: i64) -> Option<(String, String)> {
        let app = self.apps.get(&p)?;
        let (state, nonce, browser) = (random_token(32), random_token(32), random_token(32));
        let verifier = random_token(48);
        let challenge = URL_SAFE_NO_PAD.encode(sha256(verifier.as_bytes()));
        let redirect = self.redirect_uri(p);
        let mut query = vec![
            ("response_type", "code"),
            ("client_id", app.client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("state", state.as_str()),
        ];
        match p {
            Provider::Google => query.extend([
                ("scope", "openid email"),
                ("nonce", nonce.as_str()),
                ("prompt", "select_account"),
            ]),
            Provider::Facebook => query.push(("scope", "public_profile")),
            Provider::X => query.push(("scope", "users.read tweet.read")),
        }
        // Facebook does not document it for this flow.
        if p != Provider::Facebook {
            query.extend([
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
            ]);
        }
        let url = reqwest::Url::parse_with_params(&app.at.authorize, &query).ok()?;
        let mut waiting = self.leaving.lock().unwrap();
        waiting.retain(|_, l| l.expires_ms > now_ms);
        if waiting.len() >= MAX_WAITING {
            return None;
        }
        waiting.insert(
            state,
            Leaving {
                provider: p,
                purpose,
                browser: sha256(browser.as_bytes()),
                verifier,
                nonce,
                expires_ms: now_ms + LEAVING_MS,
            },
        );
        Some((url.into(), browser))
    }

    fn take_leaving(
        &self,
        p: Provider,
        state: &str,
        browser: Option<&str>,
        now_ms: i64,
    ) -> std::result::Result<Leaving, Failure> {
        let found = self.leaving.lock().unwrap().remove(state);
        let l = found.ok_or(Failure::Expired(None))?;
        let ours = browser.is_some_and(|b| same(&sha256(b.as_bytes()), &l.browser));
        if !ours || l.provider != p || l.expires_ms <= now_ms {
            return Err(Failure::Expired(ours.then_some(l.purpose)));
        }
        Ok(l)
    }

    /// They said no at the provider, or it could not go on.
    pub fn cancelled(
        &self,
        p: Provider,
        state: &str,
        browser: Option<&str>,
        now_ms: i64,
    ) -> Option<Purpose> {
        self.take_leaving(p, state, browser, now_ms)
            .ok()
            .map(|l| l.purpose)
    }

    /// The provider sent them back with a code: trade it at once for who they
    /// are, and keep that for the same browser to pick up.
    pub async fn arrive(
        &self,
        p: Provider,
        state: &str,
        code: &str,
        browser: Option<&str>,
        now_ms: i64,
    ) -> std::result::Result<Purpose, Failure> {
        let l = self.take_leaving(p, state, browser, now_ms)?;
        let refused = |why: String| Failure::Refused(l.purpose, why);
        let app = self
            .apps
            .get(&p)
            .ok_or_else(|| refused("not set up".into()))?;
        let (subject, label) = self
            .identify(p, app, code, &l, now_ms)
            .await
            .map_err(refused)?;
        if subject.is_empty() || subject.len() > 255 {
            return Err(refused("no usable id".into()));
        }
        let identity = Identity {
            provider: p,
            subject,
            label: label.chars().take(120).collect(),
        };
        let mut back = self.back.lock().unwrap();
        back.retain(|_, b| b.expires_ms > now_ms);
        back.insert(
            l.browser,
            Back {
                identity,
                purpose: l.purpose,
                expires_ms: now_ms + BACK_MS,
            },
        );
        Ok(l.purpose)
    }

    /// Who came back in this browser, once, and only for what they left for.
    pub fn pick_up(&self, browser: &str, purpose: Purpose, now_ms: i64) -> Option<Identity> {
        let key = sha256(browser.as_bytes());
        let mut back = self.back.lock().unwrap();
        back.get(&key).filter(|b| b.purpose == purpose)?;
        back.remove(&key)
            .filter(|b| b.expires_ms > now_ms)
            .map(|b| b.identity)
    }

    async fn identify(
        &self,
        p: Provider,
        app: &Ready,
        code: &str,
        l: &Leaving,
        now_ms: i64,
    ) -> std::result::Result<(String, String), String> {
        let redirect = self.redirect_uri(p);
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect.as_str()),
        ];
        let mut req = self.http.post(&app.at.token);
        if p != Provider::Facebook {
            form.push(("code_verifier", l.verifier.as_str()));
        }
        if p == Provider::X {
            let basic = STANDARD.encode(format!("{}:{}", app.client_id, app.secret));
            req = req.header("authorization", format!("Basic {basic}"));
        } else {
            form.push(("client_id", app.client_id.as_str()));
            form.push(("client_secret", app.secret.as_str()));
        }
        let got = json_of(req.form(&form), "token").await?;
        if p == Provider::Google {
            return google_identity(text(&got, "id_token")?, &app.client_id, &l.nonce, now_ms);
        }
        let token = text(&got, "access_token")?;
        let mut me = self.http.get(&app.at.me).bearer_auth(token);
        if p == Provider::Facebook {
            let mut mac = Hmac::<sha2::Sha256>::new_from_slice(app.secret.as_bytes())
                .map_err(|_| "bad secret".to_string())?;
            mac.update(token.as_bytes());
            let proof: String = mac
                .finalize()
                .into_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            me = me.query(&[("fields", "id,name"), ("appsecret_proof", proof.as_str())]);
        }
        let got = json_of(me, "profile").await?;
        if p == Provider::X {
            let who = &got["data"];
            return Ok((
                text(who, "id")?.to_string(),
                format!("@{}", text(who, "username")?),
            ));
        }
        Ok((
            text(&got, "id")?.to_string(),
            got["name"].as_str().unwrap_or("").to_string(),
        ))
    }
}

fn text<'a>(v: &'a Value, key: &str) -> std::result::Result<&'a str, String> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("no {key} in the answer"))
}

/// Errors name the step and status only: an answer's body can hold a token.
async fn json_of(req: reqwest::RequestBuilder, step: &str) -> std::result::Result<Value, String> {
    let resp = req
        .send()
        .await
        .map_err(|e| format!("{step}: {}", e.without_url()))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{step}: status {}", status.as_u16()));
    }
    resp.json()
        .await
        .map_err(|_| format!("{step}: not an answer we can read"))
}

/// The claims of an id_token that came straight from Google over TLS, which
/// is what vouches for it; what is left is that it is for us, now, and for
/// this very sign-in.
fn google_identity(
    id_token: &str,
    client_id: &str,
    nonce: &str,
    now_ms: i64,
) -> std::result::Result<(String, String), String> {
    let claims: Value = id_token
        .split('.')
        .nth(1)
        .and_then(|b| URL_SAFE_NO_PAD.decode(b.trim_end_matches('=')).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or("the id_token cannot be read")?;
    if !matches!(
        claims["iss"].as_str(),
        Some("https://accounts.google.com" | "accounts.google.com")
    ) {
        return Err("the id_token has another issuer".into());
    }
    if claims["aud"].as_str() != Some(client_id) {
        return Err("the id_token is for another app".into());
    }
    if claims["exp"].as_i64().unwrap_or(0) * 1000 <= now_ms {
        return Err("the id_token has expired".into());
    }
    if !same(
        claims["nonce"].as_str().unwrap_or("").as_bytes(),
        nonce.as_bytes(),
    ) {
        return Err("the id_token is for another sign-in".into());
    }
    Ok((
        text(&claims, "sub")?.to_string(),
        claims["email"].as_str().unwrap_or("").to_string(),
    ))
}

// ---- what members have connected ---------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Connected {
    pub provider: String,
    pub label: String,
    pub created_ms: i64,
    pub last_used_ms: Option<i64>,
}

pub fn list(c: &Connection, user: i64) -> Result<Vec<Connected>> {
    let mut st = c.prepare(q(
        "SELECT provider, label, created_ms, last_used_ms FROM social_identities WHERE user_id = ?1 ORDER BY provider",
        "SELECT VALUE [provider, label, created_ms, last_used_ms] FROM social_identities WHERE user_id = $p1 ORDER BY provider",
    ))?;
    let rows = st.query_map([user], |r| {
        Ok(Connected {
            provider: r.get(0)?,
            label: r.get(1)?,
            created_ms: r.get(2)?,
            last_used_ms: r.get(3)?,
        })
    })?;
    rows.collect()
}

/// The member who connected this identity.
pub fn owner(c: &Connection, who: &Identity) -> Result<Option<i64>> {
    c.query_row(
        q(
            "SELECT user_id FROM social_identities WHERE provider = ?1 AND subject = ?2",
            "SELECT VALUE [user_id] FROM social_identities WHERE provider = $p1 AND subject = $p2",
        ),
        params![who.provider.id(), who.subject],
        |r| r.get(0),
    )
    .optional()
}

pub fn connect(c: &Connection, user: &User, who: &Identity, now_ms: i64) -> Result<()> {
    c.execute(
        q("INSERT INTO social_identities (user_id, tenant_id, provider, subject, label, created_ms) VALUES (?1,?2,?3,?4,?5,?6)",
          "CREATE social_identities SET user_id = $p1, tenant_id = $p2, provider = $p3, subject = $p4, label = $p5, created_ms = $p6"),
        params![user.id, user.tenant_id, who.provider.id(), who.subject, who.label, now_ms],
    )?;
    Ok(())
}

pub fn used(c: &Connection, who: &Identity, now_ms: i64) -> Result<()> {
    c.execute(
        q("UPDATE social_identities SET last_used_ms = ?1 WHERE provider = ?2 AND subject = ?3",
          "UPDATE social_identities SET last_used_ms = $p1 WHERE provider = $p2 AND subject = $p3"),
        params![now_ms, who.provider.id(), who.subject],
    )?;
    Ok(())
}

pub fn disconnect(c: &Connection, user: i64, p: Provider) -> Result<bool> {
    Ok(c.execute(
        q(
            "DELETE FROM social_identities WHERE user_id = ?1 AND provider = ?2",
            "DELETE social_identities WHERE user_id = $p1 AND provider = $p2 RETURN BEFORE",
        ),
        params![user, p.id()],
    )? > 0)
}

/// After a reset, whoever got in before has no other way back.
pub fn disconnect_all(c: &Connection, user: i64) -> Result<()> {
    c.execute(
        q(
            "DELETE FROM social_identities WHERE user_id = ?1",
            "DELETE social_identities WHERE user_id = $p1 RETURN BEFORE",
        ),
        [user],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn id_token(claims: Value) -> String {
        format!("h.{}.s", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    #[test]
    fn a_google_token_must_be_ours_current_and_for_this_sign_in() {
        let good = json!({"iss": "https://accounts.google.com", "aud": "us", "exp": 100, "nonce": "n", "sub": "7", "email": "a@b.c"});
        let read = |v: &Value| google_identity(&id_token(v.clone()), "us", "n", 50_000);
        assert_eq!(read(&good), Ok(("7".into(), "a@b.c".into())));
        for (key, bad) in [
            ("iss", json!("https://evil.example")),
            ("aud", json!("them")),
            ("aud", json!(["us", "them"])),
            ("exp", json!(50)),
            ("nonce", json!("other")),
            ("nonce", Value::Null),
            ("sub", Value::Null),
        ] {
            let mut v = good.clone();
            v[key] = bad;
            assert!(read(&v).is_err(), "{key}");
        }
        assert!(google_identity("nonsense", "us", "n", 0).is_err());
    }

    #[test]
    fn the_site_must_be_one_of_ours_over_https() {
        let domains = HashMap::from([("a.example".to_string(), "talyon".to_string())]);
        let check = |origin: &str| {
            SocialConfig {
                origin: origin.into(),
                google: None,
                facebook: None,
                x: None,
            }
            .check(&domains)
        };
        assert!(check("https://a.example").is_ok());
        for bad in [
            "http://a.example",
            "https://a.example/",
            "https://b.example",
            "a.example",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
