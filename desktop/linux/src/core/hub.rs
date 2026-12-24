//! The hub's sign-in and answers, without the network: a call is handed in.

use serde_json::Value;
use std::sync::Mutex;

use super::json::{capital, flag, int, list, text, words};
use super::markets::now_ms;
use super::orders::uuid;

/// The hub's status and its own sentence. Code 0: the hub was not reached.
#[derive(Debug, Clone, PartialEq)]
pub struct HubError {
    pub code: u16,
    pub error: String,
}

impl HubError {
    pub fn new(code: u16, error: impl Into<String>) -> Self {
        Self {
            code,
            error: error.into(),
        }
    }

    pub fn unreadable() -> Self {
        Self::new(0, "the server's answer could not be read")
    }

    /// What failed and what to do, plainly.
    pub fn words(&self, brand: &str) -> String {
        let said = capital(self.error.trim_end_matches('.'));
        match self.code {
            0 if self.error.contains("answer") => format!("{said}. Try again."),
            0 => format!("Cannot reach {brand}. Check your connection and try again."),
            _ if self.error == "password_change_required" => {
                "Choose your own password first: open Settings, then Sign-in and security.".into()
            }
            403 => format!("Not allowed: {said}."),
            _ => format!("{said}."),
        }
    }
}

/// The hub's own sentence, or plain words for the status.
pub fn error_text(body: &str, code: u16) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let (error, detail) = (text(&v, "error"), text(&v, "detail"));
    if code == 400 && error == "invalid" && !detail.trim().is_empty() {
        return detail;
    }
    if !error.trim().is_empty() {
        return error;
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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct User {
    pub id: i64,
    pub tenant: String,
    pub email: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tokens {
    pub access: String,
    pub access_seconds: i64,
    pub refresh: String,
    pub refresh_seconds: i64,
    pub user: User,
}

impl Tokens {
    pub fn read(v: &Value) -> Result<Self, HubError> {
        let u = v.get("user").cloned().unwrap_or(Value::Null);
        let t = Self {
            access: text(v, "access_token"),
            access_seconds: int(v, "access_expires_in"),
            refresh: text(v, "refresh_token"),
            refresh_seconds: int(v, "refresh_expires_in"),
            user: User {
                id: int(&u, "id"),
                tenant: text(&u, "tenant_id"),
                email: text(&u, "email"),
                name: text(&u, "name"),
            },
        };
        if t.access.is_empty() || t.refresh.is_empty() || t.user.id == 0 {
            return Err(HubError::new(0, "the server's answer was not a sign-in"));
        }
        Ok(t)
    }
}

/// A password accepted and a second step owed.
#[derive(Debug, Clone, PartialEq)]
pub struct Challenge {
    pub token: String,
    /// "totp", "email", "recovery".
    pub methods: Vec<String>,
}

pub enum SignIn {
    Done(Tokens),
    Code(Challenge),
}

impl SignIn {
    pub fn read(v: &Value) -> Result<Self, HubError> {
        if !flag(v, "mfa_required") {
            return Tokens::read(v).map(Self::Done);
        }
        let token = text(v, "mfa_token");
        if token.is_empty() {
            return Err(HubError::new(0, "the server's answer was not a sign-in"));
        }
        Ok(Self::Code(Challenge {
            token,
            methods: words(v, "methods"),
        }))
    }
}

/// What survives a restart. Never the access token.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Session {
    pub refresh: String,
    pub refresh_until_ms: i64,
    pub user_id: i64,
    pub email: String,
    pub name: String,
    /// The number of a refresh under way: a lost answer is asked for again as
    /// the same attempt, not as a token used twice, which ends the session.
    pub attempt: String,
}

pub trait SessionStore: Send + Sync {
    fn load(&self) -> Option<Session>;
    /// Durable when it returns: the old token is already spent.
    fn save(&self, s: &Session);
    fn clear(&self);
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum AuthState {
    #[default]
    Out,
    In(User),
    /// The hub ended the session, and why.
    Ended(String),
}

#[derive(Default)]
struct Inner {
    session: Option<Session>,
    tenant: Option<String>,
    access: Option<(String, i64)>,
    state: AuthState,
    generation: u64,
}

type Refresher = Box<dyn Fn(&str, &str) -> Result<Tokens, HubError> + Send + Sync>;

/// The one holder of the session. Refresh tokens work once, so callers that
/// find the access token old at the same moment share one refresh.
pub struct Auth {
    store: Box<dyn SessionStore>,
    refresh: Refresher,
    inner: Mutex<Inner>,
    one: Mutex<()>,
    now: fn() -> i64,
}

const MARGIN_MS: i64 = 60_000;

impl Auth {
    pub fn new(store: Box<dyn SessionStore>, refresh: Refresher) -> Self {
        Self::with_clock(store, refresh, now_ms)
    }

    fn with_clock(store: Box<dyn SessionStore>, refresh: Refresher, now: fn() -> i64) -> Self {
        let session = store.load().filter(|s| !s.refresh.is_empty());
        let state = session.as_ref().map_or(AuthState::Out, |s| {
            AuthState::In(User {
                id: s.user_id,
                email: s.email.clone(),
                name: s.name.clone(),
                tenant: String::new(),
            })
        });
        Self {
            store,
            refresh,
            inner: Mutex::new(Inner {
                session,
                state,
                ..Inner::default()
            }),
            one: Mutex::new(()),
            now,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> AuthState {
        self.lock().state.clone()
    }

    pub fn user(&self) -> Option<User> {
        match self.state() {
            AuthState::In(u) => Some(u),
            _ => None,
        }
    }

    pub fn accept(&self, t: Tokens) {
        let mut i = self.lock();
        i.generation += 1;
        self.install(&mut i, t);
    }

    fn install(&self, i: &mut Inner, t: Tokens) {
        let now = (self.now)();
        let s = Session {
            refresh: t.refresh,
            refresh_until_ms: now + t.refresh_seconds * 1000,
            user_id: t.user.id,
            email: t.user.email.clone(),
            name: t.user.name.clone(),
            attempt: String::new(),
        };
        self.store.save(&s);
        i.session = Some(s);
        i.tenant = Some(t.user.tenant.clone());
        i.access = Some((t.access, now + t.access_seconds * 1000));
        i.state = AuthState::In(t.user);
    }

    fn fresh(&self) -> Option<String> {
        let i = self.lock();
        i.access
            .as_ref()
            .filter(|(_, until)| (self.now)() < until - MARGIN_MS)
            .map(|(a, _)| a.clone())
    }

    /// A current access token. `stale` is one the hub just refused.
    pub fn token(&self, stale: Option<&str>) -> Result<String, HubError> {
        let usable = || self.fresh().filter(|t| Some(t.as_str()) != stale);
        if let Some(t) = usable() {
            return Ok(t);
        }
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = usable() {
            return Ok(t);
        }
        let (session, generation, tenant) = {
            let mut i = self.lock();
            let Some(mut s) = i.session.clone() else {
                i.state = AuthState::Out;
                return Err(HubError::new(401, "Sign in to use your account"));
            };
            if s.refresh_until_ms <= (self.now)() {
                return Err(self.end(&mut i, "Your session has expired. Sign in again."));
            }
            if s.attempt.is_empty() {
                s.attempt = uuid();
                self.store.save(&s);
                i.session = Some(s.clone());
            }
            (s, i.generation, i.tenant.clone())
        };
        let answer = (self.refresh)(&session.refresh, &session.attempt);
        let mut i = self.lock();
        if i.generation != generation {
            return Err(HubError::new(401, "The session changed. Try again."));
        }
        match answer {
            Err(e) if e.code == 401 => Err(self.end(&mut i, "Your session ended. Sign in again.")),
            Err(e) => Err(e),
            Ok(t)
                if t.user.id != session.user_id
                    || tenant.is_some_and(|was| was != t.user.tenant) =>
            {
                Err(self.end(&mut i, "The member account changed. Sign in again."))
            }
            Ok(t) => {
                let access = t.access.clone();
                self.install(&mut i, t);
                Ok(access)
            }
        }
    }

    fn end(&self, i: &mut Inner, why: &str) -> HubError {
        self.forget(i, AuthState::Ended(why.into()));
        HubError::new(401, why)
    }

    fn forget(&self, i: &mut Inner, state: AuthState) {
        self.store.clear();
        *i = Inner {
            generation: i.generation + 1,
            state,
            ..Inner::default()
        };
    }

    /// Forgets the session here, and returns the token to tell the hub about.
    pub fn sign_out(&self) -> Option<String> {
        let mut i = self.lock();
        let token = i.session.take().map(|s| s.refresh);
        self.forget(&mut i, AuthState::Out);
        token
    }

    /// Runs a signed-in call: a 401 refreshes once and repeats it. An answer
    /// for a member who has since signed out is dropped.
    pub fn call<T>(&self, send: impl Fn(&str) -> Result<T, HubError>) -> Result<T, HubError> {
        let member = self
            .user()
            .ok_or_else(|| HubError::new(401, "Sign in to use your account"))?
            .id;
        let same = || match self.user() {
            Some(u) if u.id == member => Ok(()),
            _ => Err(HubError::new(401, "The session changed. Try again.")),
        };
        let token = self.token(None)?;
        same()?;
        let answer = match send(&token) {
            Err(e) if e.code == 401 => {
                same()?;
                let token = self.token(Some(&token))?;
                same()?;
                send(&token)
            }
            other => other,
        };
        same()?;
        answer
    }
}

/// One of the member's MT5 accounts as the hub lists it. Never a password.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HubAccount {
    pub id: i64,
    pub login: i64,
    pub server: String,
    pub mode: String,
}

pub fn read_account(v: &Value) -> HubAccount {
    HubAccount {
        id: int(v, "id"),
        login: int(v, "login"),
        server: text(v, "server"),
        mode: text(v, "mode"),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    /// Exactly as the broker spells it: the login compares it letter for letter.
    pub name: String,
    pub company: String,
    pub demo: bool,
    pub reachable: bool,
}

impl Server {
    pub fn detail(&self) -> String {
        let kind = if !self.reachable {
            "Not reachable"
        } else if self.demo {
            "Demo"
        } else {
            "Real money"
        };
        if self.company.is_empty() {
            kind.into()
        } else {
            format!("{} · {kind}", self.company)
        }
    }
}

/// (servers, brokers to offer first as (name, what to search for))
pub fn read_servers(v: &Value) -> (Vec<Server>, Vec<(String, String)>) {
    let servers = list(v, "servers")
        .into_iter()
        .filter(|s| !text(s, "name").is_empty())
        .map(|s| Server {
            name: text(s, "name"),
            company: text(s, "company"),
            demo: text(s, "mode") == "demo",
            reachable: s
                .get("addresses")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty()),
        })
        .collect();
    (
        servers,
        list(v, "suggested")
            .into_iter()
            .map(|s| (text(s, "name"), text(s, "query")))
            .collect(),
    )
}

pub fn email_problem(v: &str) -> Option<&'static str> {
    let ok = v.trim().split_once('@').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.contains('@')
            && !v.trim().contains(char::is_whitespace)
            && b.rsplit_once('.')
                .is_some_and(|(x, y)| !x.is_empty() && !y.is_empty())
    });
    (!ok).then_some("Enter a full email address, like name@example.com.")
}

pub fn password_problem(v: &str) -> Option<String> {
    let more = 10usize.saturating_sub(v.chars().count());
    (more > 0).then(|| {
        format!(
            "{more} more {} needed.",
            if more == 1 { "character" } else { "characters" }
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[derive(Default, Clone)]
    struct Memory(Arc<Mutex<Option<Session>>>);
    impl SessionStore for Memory {
        fn load(&self) -> Option<Session> {
            self.0.lock().unwrap().clone()
        }
        fn save(&self, s: &Session) {
            *self.0.lock().unwrap() = Some(s.clone());
        }
        fn clear(&self) {
            *self.0.lock().unwrap() = None;
        }
    }

    fn tokens(n: usize, seconds: i64) -> Tokens {
        Tokens {
            access: format!("a{n}"),
            access_seconds: seconds,
            refresh: format!("r{n}"),
            refresh_seconds: 9999,
            user: User {
                id: 1,
                tenant: "t".into(),
                email: "e".into(),
                name: "n".into(),
            },
        }
    }

    #[test]
    fn many_callers_share_one_refresh() {
        let count = Arc::new(AtomicUsize::new(0));
        let n = count.clone();
        let store = Memory::default();
        let auth = Arc::new(Auth::new(
            Box::new(store.clone()),
            Box::new(move |_, _| {
                std::thread::sleep(std::time::Duration::from_millis(30));
                Ok(tokens(n.fetch_add(1, Ordering::SeqCst) + 2, 3600))
            }),
        ));
        auth.accept(tokens(1, 0));
        let all: Vec<_> = (0..6)
            .map(|_| {
                let a = auth.clone();
                std::thread::spawn(move || a.token(None).unwrap())
            })
            .collect();
        for t in all {
            assert_eq!(t.join().unwrap(), "a2");
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(store.load().unwrap().refresh, "r2");
    }

    #[test]
    fn a_lost_refresh_is_asked_again_as_the_same_attempt() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let auth = Auth::new(
            Box::new(Memory::default()),
            Box::new(move |_, attempt| {
                let mut seen = s.lock().unwrap();
                seen.push(attempt.to_string());
                if seen.len() == 1 {
                    Err(HubError::new(0, "lost"))
                } else {
                    Ok(tokens(2, 3600))
                }
            }),
        );
        auth.accept(tokens(1, 0));
        assert_eq!(auth.token(None).unwrap_err().code, 0);
        assert_eq!(auth.token(None).unwrap(), "a2");
        let seen = seen.lock().unwrap();
        assert!(!seen[0].is_empty() && seen[0] == seen[1]);
    }

    #[test]
    fn a_refused_refresh_ends_the_session_and_a_401_is_tried_once_more() {
        let store = Memory::default();
        let auth = Auth::new(
            Box::new(store.clone()),
            Box::new(|_, _| Err(HubError::new(401, "reused"))),
        );
        auth.accept(tokens(1, 3600));
        let e = auth
            .call(|_| Err::<(), _>(HubError::new(401, "x")))
            .unwrap_err();
        assert_eq!(e.error, "Your session ended. Sign in again.");
        assert!(matches!(auth.state(), AuthState::Ended(_)) && store.load().is_none());

        let auth = Auth::new(
            Box::new(Memory::default()),
            Box::new(|_, _| Ok(tokens(2, 3600))),
        );
        auth.accept(tokens(1, 3600));
        let got = auth.call(|t| {
            if t == "a1" {
                Err(HubError::new(401, "old"))
            } else {
                Ok(t.to_string())
            }
        });
        assert_eq!(got.unwrap(), "a2");
        assert_eq!(auth.sign_out().as_deref(), Some("r2"));
        assert_eq!(auth.state(), AuthState::Out);
        assert_eq!(auth.call(|_| Ok(())).unwrap_err().code, 401);
    }

    #[test]
    fn another_members_token_is_never_taken() {
        let auth = Auth::new(
            Box::new(Memory::default()),
            Box::new(|_, _| {
                let mut t = tokens(2, 3600);
                t.user.id = 2;
                Ok(t)
            }),
        );
        auth.accept(tokens(1, 0));
        assert_eq!(
            auth.token(None).unwrap_err().error,
            "The member account changed. Sign in again."
        );
    }

    #[test]
    fn answers_are_read_and_failures_are_words() {
        assert!(
            matches!(SignIn::read(&json!({"mfa_required": true, "mfa_token": "x", "methods": ["totp"]})), Ok(SignIn::Code(c)) if c.methods == ["totp"])
        );
        assert!(SignIn::read(&json!({})).is_err());
        assert_eq!(
            error_text(r#"{"error":"invalid","detail":"too small"}"#, 400),
            "too small"
        );
        assert_eq!(error_text("<html>", 503), "the server had a problem");
        assert_eq!(
            HubError::new(0, "could not reach the server").words("Talyon"),
            "Cannot reach Talyon. Check your connection and try again."
        );
        assert_eq!(
            HubError::new(403, "staff only").words("Talyon"),
            "Not allowed: Staff only."
        );
        assert_eq!(email_problem("a@b.co"), None);
        assert!(email_problem("a@b").is_some() && email_problem("a b@c.d").is_some());
        assert_eq!(
            password_problem("123456789").unwrap(),
            "1 more character needed."
        );
        let (s, b) = read_servers(
            &json!({"servers": [{"name": "X-Demo", "mode": "demo", "addresses": ["a"]}, {}], "suggested": [{"name": "B", "query": "b"}]}),
        );
        assert_eq!((s.len(), s[0].detail().as_str(), b.len()), (1, "Demo", 1));
    }
}
