//! The accounts of this app: signing in, connecting, the engine of the one in
//! use and what it says, and every request sent to it. Everything about an
//! account is tied to the engine that was running when it was asked, so an
//! answer or an order can never land on another account.

use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use talyon_desktop_ffi::DesktopBrandProfile;

use super::feed::Feed;
use super::host::{Answerer, Host};
use super::http::{self, To};
use super::keyring::Secrets;
use super::{brand, host};
use crate::core::accounts::{
    looks_real, status, Account, Book, Link, NewPaper, Paper, Seen, Status,
};
use crate::core::connection::{host_config, import, new_token, paper_config, Saved, PENDING_RULES};
use crate::core::drawings::Drawing;
use crate::core::engine_state::{parse_tick, Snapshot};
use crate::core::files::write_private;
use crate::core::hub::{
    read_account, read_servers, Auth, Challenge, HubAccount, HubError, Session, SessionStore,
    SignIn, Tokens,
};
use crate::core::json::{flag, int, list, seg, text, words};
use crate::core::markets::{market_key, now_ms, parse_bars, Bar, Quote};
use crate::core::orders::{
    close_all_words, refusal, uuid, Answer, Held, Lookup, OrderDesk, Outcome, State,
};
use crate::core::paper::{accounts as read_papers, plain_book, PaperDesk, ROOT};
use crate::core::secrets::{log_line, Scrubber};
use crate::core::trade_book::{stop_rule_for, stop_rules, StopRule};
use crate::core::{clock, markets, shared_charts};

const MOVED: &str = "The account in use changed. Nothing was sent.";
const LOG_LIMIT: u64 = 1_000_000;

#[derive(Debug, Clone)]
pub enum Event {
    /// The account, its figures, or who is signed in.
    Changed,
    /// Whose prices the charts show changed, so candles are to be read again.
    Prices,
    Price(Quote),
    Tell(String),
}

pub type Listener = Arc<dyn Fn(Event) + Send + Sync>;

/// One run of the engine, for one account.
pub struct Engine {
    pub account: String,
    base: String,
    token: String,
}

impl Engine {
    fn ask(
        &self,
        to: To,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Answer, String> {
        http::ask(
            to,
            method,
            &format!("{}{path}", self.base),
            Some(&self.token),
            body,
        )
    }
}

/// The account in use, connected, as it was a moment ago.
#[derive(Clone)]
pub struct Trading {
    pub account: Account,
    engine: Arc<Engine>,
    pub state: Arc<Snapshot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Armed {
    pub login: i64,
    pub server: String,
    pub device: String,
    pub disarming: bool,
}

impl Armed {
    pub fn words(&self) -> String {
        let place = if self.device.is_empty() {
            "another device"
        } else {
            &self.device
        };
        if self.disarming {
            format!("Waiting for {place} to disarm. If it takes over two minutes, that device is offline or needs the latest app.")
        } else {
            format!("Armed on {place}. Disarming leaves stops at the broker in place.")
        }
    }
}

#[derive(Default)]
struct Inner {
    book: Book,
    running: Option<Arc<Engine>>,
    since: Option<Instant>,
    starting: bool,
    engine_error: String,
    session_error: Option<&'static str>,
    snapshot: Option<Arc<Snapshot>>,
    rules: Vec<StopRule>,
    papers: Vec<Paper>,
    brand_accounts: Vec<HubAccount>,
    armed: Vec<Armed>,
    paper: Option<Arc<PaperDesk>>,
    paper_version: i64,
    /// Pretend money needs no arming, so it is armed for the member once it is up.
    arm_paper: bool,
    watch: Vec<String>,
    shows_broker: bool,
    switches: Option<BTreeSet<String>>,
    may: BTreeSet<String>,
    must_change_password: bool,
    alerts: Vec<Value>,
    alerts_for: i64,
    copied: Copied,
}

/// The shared charts the member copies: whose they are, and each with its
/// version, its market and its drawings.
#[derive(Default)]
struct Copied {
    member: i64,
    read: std::collections::BTreeMap<i64, (i64, String, Vec<Value>)>,
}

pub struct Desk {
    pub brand: DesktopBrandProfile,
    pub base: String,
    pub root: PathBuf,
    pub auth: Arc<Auth>,
    pub orders: OrderDesk,
    pub feed: Arc<Feed>,
    secrets: Arc<dyn Secrets>,
    host: Arc<dyn Host>,
    scrub: Scrubber,
    tell: Listener,
    /// One connection is opened or closed at a time.
    one: Mutex<()>,
    s: Mutex<Inner>,
    wake: (Mutex<bool>, Condvar),
    stop: AtomicBool,
    rules_now: AtomicBool,
}

struct KeptSession(Arc<dyn Secrets>);

impl SessionStore for KeptSession {
    fn load(&self) -> Option<Session> {
        serde_json::from_str(&self.0.get("session")?).ok()
    }
    fn save(&self, s: &Session) {
        if let Ok(v) = serde_json::to_string(s) {
            self.0.set("session", "Talyon sign-in", &v);
        }
    }
    fn clear(&self) {
        self.0.delete("session");
    }
}

fn password_key(id: &str) -> String {
    format!("mt5-password:{id}")
}

impl Desk {
    pub fn new(
        brand: DesktopBrandProfile,
        root: PathBuf,
        secrets: Arc<dyn Secrets>,
        host: Arc<dyn Host>,
        tell: Listener,
    ) -> Arc<Self> {
        let base = brand::hub_url(&brand);
        let at = base.clone();
        let refresh = move |token: &str, attempt: &str| {
            let body = json!({ "refresh_token": token, "attempt_id": attempt });
            http::hub(&at, "POST", "/v1/auth/refresh", None, Some(&body))
                .and_then(|v| Tokens::read(&v))
        };
        let mut book = std::fs::read_to_string(root.join("accounts.json"))
            .map(|s| Book::read(&s))
            .unwrap_or_default();
        if book.engine_id.is_empty() {
            book.engine_id = format!("desktop-{}", uuid().replace('-', ""));
        }
        Arc::new(Self {
            auth: Arc::new(Auth::new(
                Box::new(KeptSession(secrets.clone())),
                Box::new(refresh),
            )),
            orders: OrderDesk::new(root.join("orders")),
            feed: Arc::new(Feed::new(&base)),
            brand,
            base,
            root,
            secrets,
            host,
            scrub: Scrubber::default(),
            tell,
            one: Mutex::new(()),
            s: Mutex::new(Inner {
                book,
                ..Inner::default()
            }),
            wake: Default::default(),
            stop: AtomicBool::new(false),
            rules_now: AtomicBool::new(false),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self) {
        (self.tell)(Event::Changed);
    }

    pub fn tell(&self, words: impl Into<String>) {
        (self.tell)(Event::Tell(self.scrub.clean(&words.into())));
    }

    fn wake(&self) {
        *self.wake.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake.1.notify_all();
    }

    fn log(&self, name: &str, ok: bool, fields: &[(&str, String)], error: &str) {
        let line = log_line(
            &self.scrub,
            &clock::iso(now_ms() / 1000),
            name,
            ok,
            fields,
            error,
        );
        let path = self.root.join("logs").join("connect.log");
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        if old.len() as u64 > LOG_LIMIT {
            let _ = std::fs::rename(&path, path.with_extension("log.1"));
            let _ = write_private(&path, format!("{line}\n").as_bytes());
        } else {
            let _ = write_private(&path, format!("{old}{line}\n").as_bytes());
        }
    }

    // ---- starting and stopping ---------------------------------------------

    /// Follows the prices and the account in use, and opens it if it can.
    pub fn start(self: &Arc<Self>) {
        let (a, b) = (self.clone(), self.clone());
        self.feed
            .start(move |q| a.public_price(q), move |_| b.changed());
        let me = self.clone();
        std::thread::spawn(move || me.follow_account());
        let me = self.clone();
        std::thread::spawn(move || {
            me.read_member();
            me.open_saved();
        });
        let me = self.clone();
        std::thread::spawn(move || {
            for turn in 0u64.. {
                if me.stop.load(Ordering::Relaxed) {
                    return;
                }
                if me.auth.user().is_some() {
                    let _ = me.refresh_alerts();
                    let _ = me.refresh_armed();
                    // Once a minute.
                    if turn % 4 == 0 {
                        let _ = me.refresh_copied();
                    }
                }
                me.nap(15);
            }
        });
        if !self.secrets.lasting() {
            self.tell(super::keyring::NOT_KEPT);
        }
    }

    fn nap(&self, seconds: u64) {
        for _ in 0..seconds * 4 {
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// The app is closing. The engine disarms as it stops.
    pub fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.feed.stop();
        self.wake();
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        self.host.stop();
        self.lock().running = None;
    }

    fn open_saved(self: &Arc<Self>) {
        let Some(a) = self.active() else { return };
        if a.paper() {
            if self.auth.user().is_some() && self.refresh_papers().is_ok() {
                if let Some(p) = self.papers().into_iter().find(|p| p.id == a.paper_id) {
                    let _ = self.open_paper(&p);
                }
            }
            return;
        }
        // Refused once: the same password is never tried again by itself.
        let Some(password) = self
            .secrets
            .get(&password_key(&a.id))
            .filter(|p| !p.is_empty() && a.refused.is_empty())
        else {
            return;
        };
        self.scrub.add(&password);
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let done = self.switch_mt5(&a, &password);
        self.log(
            "mt5.start.saved",
            done.is_ok(),
            &[("login", a.login.to_string())],
            &done.err().unwrap_or_default(),
        );
    }

    // ---- what is known ------------------------------------------------------

    pub fn book(&self) -> Book {
        self.lock().book.clone()
    }
    pub fn active(&self) -> Option<Account> {
        self.lock().book.current().cloned()
    }
    pub fn papers(&self) -> Vec<Paper> {
        self.lock().papers.clone()
    }
    pub fn brand_accounts(&self) -> Vec<HubAccount> {
        self.lock().brand_accounts.clone()
    }
    pub fn armed(&self) -> Vec<Armed> {
        self.lock().armed.clone()
    }
    pub fn switches(&self) -> Option<BTreeSet<String>> {
        self.lock().switches.clone()
    }
    pub fn may(&self) -> BTreeSet<String> {
        self.lock().may.clone()
    }
    pub fn must_change_password(&self) -> bool {
        self.lock().must_change_password
    }
    pub fn alerts(&self) -> Vec<Value> {
        self.lock().alerts.clone()
    }
    pub fn signed_in(&self) -> bool {
        self.auth.user().is_some()
    }
    pub fn keeps_secrets(&self) -> bool {
        self.secrets.lasting()
    }
    pub fn has_password(&self, id: &str) -> bool {
        self.secrets
            .get(&password_key(id))
            .is_some_and(|p| !p.is_empty())
    }

    /// The account in use, when it is this very account that is connected.
    pub fn now(&self) -> Option<Trading> {
        let s = self.lock();
        let account = s.book.current()?.clone();
        let engine = s.running.clone().filter(|e| e.account == account.id)?;
        let state = s.snapshot.clone().filter(|x| x.is_of(account.login))?;
        Some(Trading {
            account,
            engine,
            state,
        })
    }

    pub fn still(&self, on: &Trading) -> bool {
        let s = self.lock();
        s.book.active == on.account.id
            && s.running
                .as_ref()
                .is_some_and(|e| Arc::ptr_eq(e, &on.engine))
    }

    pub fn status(&self) -> Option<Status> {
        let signed_in = self.signed_in();
        let s = self.lock();
        let a = s.book.current()?;
        Some(status(
            a,
            &Seen {
                snapshot: s.snapshot.as_deref(),
                session_error: s.session_error,
                engine_error: Some(s.engine_error.as_str()).filter(|e| !e.is_empty()),
                running: s.running.is_some(),
                starting: s.starting,
                signed_in,
            },
        ))
    }

    /// Whether the charts show the account's own prices.
    pub fn shows_broker(&self) -> bool {
        self.lock().shows_broker
    }

    /// The chart's price: the account's own when it is connected, never the
    /// public one in its place.
    pub fn quote(&self, symbol: &str) -> Option<Quote> {
        if self.shows_broker() {
            self.lock().snapshot.as_ref()?.quote(symbol)
        } else {
            self.feed.quote(symbol)
        }
    }

    pub fn stop_rule(&self, symbol: &str) -> Option<String> {
        stop_rule_for(&self.lock().rules, symbol).map(String::from)
    }

    /// The markets on screen, so the engine fetches their prices.
    pub fn watch(&self, symbols: Vec<String>) {
        let mut s = self.lock();
        if s.watch != symbols {
            s.watch = symbols;
            drop(s);
            self.wake();
        }
    }

    pub fn bars(
        &self,
        symbol: &str,
        tf: &str,
        count: i64,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, String> {
        let engine = {
            let s = self.lock();
            s.running
                .clone()
                .filter(|_| s.shows_broker)
                .map(|e| (e, s.snapshot.as_ref().and_then(|x| x.broker_symbol(symbol))))
        };
        if let Some((engine, name)) = engine {
            let before = before.map(|b| format!("&before={b}")).unwrap_or_default();
            let path = format!(
                "/bars?symbol={}&tf={}&count={}{before}",
                seg(name.as_deref().unwrap_or(symbol)),
                seg(tf),
                count.clamp(1, 5000)
            );
            let a = engine
                .ask(To::Engine, "GET", &path, None)
                .map_err(|_| "The account's candles could not be read.")?;
            return if a.ok() {
                Ok(parse_bars(&a.body))
            } else {
                Err(refusal(&a))
            };
        }
        match before {
            None => self.feed.bars(symbol, tf, count),
            Some(_) => self.hub_bars(symbol, tf, count, before),
        }
    }

    /// Older candles, from the member's own history on the hub.
    pub fn hub_bars(
        &self,
        symbol: &str,
        tf: &str,
        count: i64,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, String> {
        let path = format!("symbol={}&tf={}", seg(symbol), seg(tf));
        let own = format!(
            "/v1/market/bars?{path}&count={}{}",
            count.clamp(1, 1000),
            before.map(|b| format!("&before={b}")).unwrap_or_default()
        );
        match self.hub("GET", &own, None) {
            Ok(v) => Ok(parse_bars(&v.to_string())),
            Err(e) if e.code == 502 => {
                let v = http::hub(
                    &self.base,
                    "GET",
                    &format!("/v1/public/market/bars?{path}&count=500"),
                    None,
                    None,
                )
                .map_err(|_| self.words(&e))?;
                let mut bars = parse_bars(&v.to_string());
                bars.retain(|b| before.is_none_or(|end| b.time < end));
                // An empty answer would read as "there never were any".
                if bars.is_empty() {
                    return Err("Older candles for this market are not available right now. Try again later.".into());
                }
                Ok(bars.split_off(bars.len().saturating_sub(count.max(1) as usize)))
            }
            Err(e) => Err(self.words(&e)),
        }
    }

    // ---- the hub ------------------------------------------------------------

    pub fn hub(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, HubError> {
        self.auth
            .call(|t| http::hub(&self.base, method, path, Some(t), body))
    }

    /// The same, with what went wrong already in words.
    pub fn ask_hub(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        self.hub(method, path, body).map_err(|e| self.words(&e))
    }

    pub fn picture(&self, path: &str) -> Result<Vec<u8>, String> {
        self.auth
            .call(|t| http::bytes(&self.base, path, t, None))
            .map_err(|e| self.words(&e))
    }

    pub fn send_picture(&self, path: &str, bytes: &[u8], kind: &str) -> Result<Value, String> {
        self.auth
            .call(|t| {
                http::send_bytes(
                    &self.base,
                    reqwest::Method::POST,
                    path,
                    t,
                    None,
                    bytes.to_vec(),
                    kind,
                )
            })
            .map_err(|e| self.words(&e))
    }

    /// The member's saved charts, as any of their apps last saved them.
    pub fn workspace(&self) -> Result<(i64, Value), String> {
        let v = self.ask_hub("GET", "/v1/me/chart-workspace", None)?;
        if !v["workspace"].is_object() {
            return Err("The server’s answer had no charts. Try again.".into());
        }
        let saved = &v["workspace"]["workspace"];
        Ok((
            int(&v["workspace"], "version"),
            if saved.is_object() {
                saved.clone()
            } else {
                json!({})
            },
        ))
    }

    /// Makes one change to them, starting again from the newest when another
    /// app saved first.
    pub fn edit_workspace<T>(
        &self,
        change: impl Fn(&mut Value) -> Result<T, String>,
    ) -> Result<T, String> {
        let who = self.auth.user().map(|u| u.id);
        for again in (0..3).rev() {
            let (version, was) = self.workspace()?;
            // Someone else signed in while it was on the way: never write into theirs.
            if self.auth.user().map(|u| u.id) != who {
                return Err("You signed out before it was saved.".into());
            }
            let mut saved = was.clone();
            let done = change(&mut saved)?;
            if saved == was {
                return Ok(done);
            }
            match self.hub(
                "PUT",
                "/v1/me/chart-workspace",
                Some(&json!({ "base_version": version, "workspace": saved })),
            ) {
                Ok(_) => return Ok(done),
                Err(e) if e.code == 409 && again > 0 => {}
                Err(e) => return Err(self.words(&e)),
            }
        }
        Err("Another app kept changing them. Try again.".into())
    }

    /// For staff: the brand's admin, also for another brand than their own.
    pub fn ask_hub_as(
        &self,
        brand: Option<&str>,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        self.auth
            .call(|t| http::hub_as(&self.base, method, path, Some(t), brand, body))
            .map_err(|e| self.words(&e))
    }

    pub fn file_as(&self, brand: Option<&str>, path: &str) -> Result<Vec<u8>, String> {
        self.auth
            .call(|t| http::bytes(&self.base, path, t, brand))
            .map_err(|e| self.words(&e))
    }

    pub fn put_picture_as(
        &self,
        brand: Option<&str>,
        path: &str,
        bytes: &[u8],
        kind: &str,
    ) -> Result<Value, String> {
        self.auth
            .call(|t| {
                http::send_bytes(
                    &self.base,
                    reqwest::Method::PUT,
                    path,
                    t,
                    brand,
                    bytes.to_vec(),
                    kind,
                )
            })
            .map_err(|e| self.words(&e))
    }

    pub fn words(&self, e: &HubError) -> String {
        e.words(&self.brand.name)
    }

    fn public(&self, path: &str, body: Value) -> Result<Value, String> {
        http::hub(&self.base, "POST", path, None, Some(&body)).map_err(|e| self.words(&e))
    }

    fn device() -> &'static str {
        "Linux desktop"
    }

    fn accept(self: &Arc<Self>, t: Tokens) {
        self.auth.accept(t);
        self.member_changed();
    }

    fn member_changed(self: &Arc<Self>) {
        {
            let mut s = self.lock();
            s.switches = None;
            s.may.clear();
            s.must_change_password = false;
            s.papers.clear();
            s.brand_accounts.clear();
            s.armed.clear();
            s.alerts.clear();
            s.alerts_for = 0;
            s.copied = Copied::default();
        }
        self.changed();
        let me = self.clone();
        std::thread::spawn(move || {
            me.read_member();
            let _ = me.refresh_alerts();
            let _ = me.refresh_copied();
        });
    }

    /// The drawings of the shared charts the member copies, brought up to date.
    /// Only a chart that changed is read again; what was read last stays when
    /// the hub does not answer.
    pub fn refresh_copied(&self) -> Result<(), String> {
        let Some(who) = self.auth.user().map(|u| u.id) else {
            return Ok(());
        };
        let all = self.ask_hub("GET", "/v1/charts", None)?;
        let had = {
            let s = self.lock();
            if s.copied.member == who {
                s.copied.read.clone()
            } else {
                Default::default()
            }
        };
        let mut read = std::collections::BTreeMap::new();
        for c in list(&all, "charts")
            .into_iter()
            .filter(|c| flag(c, "copying") && shared_charts::owner(c) != who)
            .take(40)
        {
            let (id, version) = (int(c, "id"), int(c, "version"));
            let kept = had.get(&id).filter(|h| h.0 == version).cloned();
            read.insert(
                id,
                match kept {
                    Some(k) => k,
                    None => {
                        let whole = self.ask_hub("GET", &format!("/v1/charts/{id}"), None)?;
                        (
                            version,
                            market_key(&text(c, "symbol")),
                            list(&whole, "drawings").into_iter().cloned().collect(),
                        )
                    }
                },
            );
        }
        // Someone else signed in while it was on the way.
        if self.auth.user().map(|u| u.id) != Some(who) {
            return Ok(());
        }
        let news = read != had;
        self.lock().copied = Copied { member: who, read };
        if news {
            self.changed();
        }
        Ok(())
    }

    /// Other members' drawings for a chart of this market. They cannot be changed there.
    pub fn copied(&self, market: &str, timeframe: &str) -> Vec<Drawing> {
        self.lock()
            .copied
            .read
            .values()
            .filter(|c| c.1 == market)
            .flat_map(|c| &c.2)
            .filter(|d| shared_charts::on(d, timeframe))
            .filter_map(shared_charts::read)
            .collect()
    }

    /// Changes a shared chart as it was shown. False when it had changed
    /// somewhere else meanwhile: then nothing was sent over that.
    pub fn change_chart(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<bool, String> {
        let done = match self.hub(method, path, body) {
            Ok(_) => true,
            Err(e) if e.code == 409 => false,
            Err(e) => return Err(self.words(&e)),
        };
        let _ = self.refresh_copied();
        Ok(done)
    }

    /// None when signed in; a challenge when the hub wants a code as well.
    pub fn sign_in(
        self: &Arc<Self>,
        email: &str,
        password: &str,
    ) -> Result<Option<Challenge>, String> {
        self.scrub.add(password);
        let v = self.public("/v1/auth/login", json!({ "tenant": brand::tenant(&self.brand), "email": email.trim(), "password": password, "device": Self::device() }))?;
        match SignIn::read(&v).map_err(|e| self.words(&e))? {
            SignIn::Done(t) => {
                self.accept(t);
                Ok(None)
            }
            SignIn::Code(c) => Ok(Some(c)),
        }
    }

    pub fn sign_in_code(
        self: &Arc<Self>,
        c: &Challenge,
        method: &str,
        code: &str,
    ) -> Result<(), String> {
        let v = self.public(
            "/v1/auth/mfa",
            json!({ "mfa_token": c.token, "method": method, "code": code.trim() }),
        )?;
        self.accept(Tokens::read(&v).map_err(|e| self.words(&e))?);
        Ok(())
    }

    pub fn email_code(&self, c: &Challenge) -> Result<(), String> {
        self.public("/v1/auth/mfa/email", json!({ "mfa_token": c.token }))
            .map(|_| ())
    }

    pub fn register(
        self: &Arc<Self>,
        name: &str,
        email: &str,
        password: &str,
    ) -> Result<(), String> {
        self.scrub.add(password);
        let v = self.public(
            "/v1/auth/register",
            json!({ "tenant": brand::tenant(&self.brand), "name": name.trim(), "email": email.trim(), "password": password, "device": Self::device() }),
        )?;
        self.accept(Tokens::read(&v).map_err(|e| self.words(&e))?);
        Ok(())
    }

    pub fn forgot(&self, email: &str) -> Result<(), String> {
        self.public(
            "/v1/auth/forgot",
            json!({ "tenant": brand::tenant(&self.brand), "email": email.trim() }),
        )
        .map(|_| ())
    }

    pub fn reset_password(&self, email: &str, code: &str, password: &str) -> Result<(), String> {
        self.scrub.add(password);
        self.public("/v1/auth/reset", json!({ "tenant": brand::tenant(&self.brand), "email": email.trim(), "code": code.trim(), "password": password })).map(|_| ())
    }

    /// A paper account closes with the sign-in; an MT5 one keeps working.
    pub fn sign_out(self: &Arc<Self>) {
        if self.active().is_some_and(|a| a.paper()) {
            let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
            self.halt();
        }
        let old = self.auth.sign_out();
        self.member_changed();
        if let Some(token) = old {
            let _ = self.public("/v1/auth/logout", json!({ "refresh_token": token }));
        }
    }

    pub fn read_member(self: &Arc<Self>) {
        let Some(who) = self.auth.user() else { return };
        let me = self.hub("GET", "/v1/me", None);
        let may = self.hub("GET", "/v1/me/capabilities", None);
        let _ = self.refresh_papers();
        let accounts = self.hub("GET", "/v1/accounts", None).map(|v| {
            list(&v, "accounts")
                .into_iter()
                .map(read_account)
                .collect::<Vec<_>>()
        });
        if self.auth.user().is_none_or(|u| u.id != who.id) {
            return;
        }
        let mut s = self.lock();
        // Not answered reads as all off: those sections then say they are not open.
        let switches = me
            .as_ref()
            .ok()
            .and_then(|m| m["tenant"]["switches"].as_object().cloned())
            .unwrap_or_default();
        s.switches = Some(
            switches
                .into_iter()
                .filter(|(_, v)| v == &json!(true))
                .map(|(k, _)| k)
                .collect(),
        );
        s.must_change_password = me.is_ok_and(|m| flag(&m["user"], "must_change_password"));
        s.may = may
            .map(|v| words(&v, "capabilities").into_iter().collect())
            .unwrap_or_default();
        if let Ok(a) = accounts {
            s.brand_accounts = a;
        }
        drop(s);
        self.changed();
    }

    pub fn refresh_armed(&self) -> Result<(), String> {
        let v = self.ask_hub("GET", "/v1/me/account-leases", None)?;
        let armed = list(&v, "leases")
            .into_iter()
            .map(|o| Armed {
                login: int(o, "login"),
                server: text(o, "server"),
                device: text(o, "device_name"),
                disarming: flag(o, "disarming"),
            })
            .collect();
        let mut s = self.lock();
        if s.armed != armed {
            s.armed = armed;
            drop(s);
            self.changed();
        }
        Ok(())
    }

    pub fn disarm_elsewhere(&self, a: &Armed) -> Result<(), String> {
        self.ask_hub(
            "POST",
            "/v1/me/account-lease/disarm",
            Some(&json!({ "login": a.login, "server": a.server })),
        )?;
        self.refresh_armed()
    }

    pub fn refresh_alerts(&self) -> Result<(), String> {
        let who = self.auth.user().ok_or("Sign in to use price alerts.")?.id;
        let v = self.ask_hub("GET", "/v1/me/alerts", None)?;
        let new: Vec<Value> = list(&v, "alerts")
            .into_iter()
            .filter(|a| !text(a, "id").is_empty())
            .cloned()
            .collect();
        let mut fired = vec![];
        {
            let mut s = self.lock();
            if s.alerts == new && s.alerts_for == who {
                return Ok(());
            }
            // Only one seen before and gone off since: an old one is not told late.
            if s.alerts_for == who {
                for a in &new {
                    if s.alerts.iter().any(|b| {
                        b["id"] == a["id"] && int(b, "fired_count") < int(a, "fired_count")
                    }) {
                        fired.push(crate::core::alerts::words(a));
                    }
                }
            }
            s.alerts = new;
            s.alerts_for = who;
        }
        for w in fired {
            self.tell(format!("Price alert: {w}"));
        }
        self.changed();
        Ok(())
    }

    pub fn save_alert(&self, id: Option<&str>, draft: &Value) -> Result<(), String> {
        match id {
            None => self.ask_hub("POST", "/v1/me/alerts", Some(draft))?,
            Some(id) => self.ask_hub("PUT", &format!("/v1/me/alerts/{}", seg(id)), Some(draft))?,
        };
        self.refresh_alerts()
    }

    pub fn remove_alert(&self, id: &str) -> Result<(), String> {
        self.ask_hub("DELETE", &format!("/v1/me/alerts/{}", seg(id)), None)?;
        self.refresh_alerts()
    }

    // ---- MT5 accounts -------------------------------------------------------

    /// Servers whose broker or name holds these words, and brokers to start from.
    pub fn find_servers(
        &self,
        query: &str,
    ) -> Result<(Vec<crate::core::hub::Server>, Vec<(String, String)>), String> {
        self.ask_hub(
            "GET",
            &format!("/v1/mt5/servers?q={}", seg(query.trim())),
            None,
        )
        .map(|v| read_servers(&v))
    }

    /// Where the broker's server is, from the hub. It never gets the password.
    fn details(
        &self,
        login: i64,
        server: &str,
        name: &str,
        view_only: bool,
    ) -> Result<Account, String> {
        let brand = &self.brand.name;
        if !self.signed_in() {
            return Err(format!("Sign in to {brand} first: it tells this computer how to reach your broker's server."));
        }
        let have = self.ask_hub("GET", "/v1/accounts", None)?;
        let found = list(&have, "accounts")
            .into_iter()
            .map(read_account)
            .find(|a| a.login == login && a.server.eq_ignore_ascii_case(server));
        let id = match found {
            Some(a) => a.id,
            None => {
                let mode = if looks_real(server) { "real" } else { "demo" };
                let v = self.ask_hub(
                    "POST",
                    "/v1/accounts",
                    Some(&json!({ "login": login, "server": server, "broker": "", "mode": mode })),
                )?;
                read_account(&v["account"]).id
            }
        };
        let bundle = self.hub("GET", &format!("/v1/accounts/{id}/native-profile"), None).map_err(|e| match e.code {
            404 | 422 => format!("{brand} cannot reach {server} yet. Check the server's name is exactly as your broker gave it."),
            _ => self.words(&e),
        })?;
        let mut a = import(&bundle.to_string(), view_only)?;
        if !name.trim().is_empty() {
            a.name = name
                .trim()
                .chars()
                .take(crate::core::accounts::NICKNAME_MAX)
                .collect();
        }
        Ok(a)
    }

    pub fn connect(
        self: &Arc<Self>,
        login: i64,
        server: &str,
        password: &str,
        name: &str,
        view_only: bool,
    ) -> Result<Account, String> {
        self.scrub.add(password);
        let server = server.trim();
        if login <= 0 {
            return Err("Enter your MT5 account number.".into());
        }
        if server.is_empty() {
            return Err("Choose your server.".into());
        }
        if password.is_empty() {
            return Err("Enter your MT5 password.".into());
        }
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let done = self
            .details(login, server, name, view_only && looks_real(server))
            .and_then(|mut a| {
                // The same login and server again is the same row, not a second one.
                if let Some(old) = self.book().accounts.into_iter().find(|o| {
                    !o.paper() && o.login == a.login && o.server.eq_ignore_ascii_case(&a.server)
                }) {
                    a.id = old.id;
                    if name.trim().is_empty() {
                        a.name = old.name;
                    }
                }
                self.switch_mt5(&a, password).map(|()| a)
            });
        let done = done.map_err(|e| self.scrub.clean(&e));
        let error = done.as_ref().err().cloned().unwrap_or_default();
        self.log(
            "mt5.connect",
            done.is_ok(),
            &[("login", login.to_string()), ("server", server.into())],
            &error,
        );
        let me = self.clone();
        std::thread::spawn(move || me.read_member());
        done
    }

    /// Logs in to a saved account. With nothing typed, the saved password is
    /// used, unless the broker refused it.
    pub fn log_in(&self, id: &str, typed: &str) -> Result<Account, String> {
        let a = self
            .book()
            .accounts
            .into_iter()
            .find(|a| a.id == id && !a.paper())
            .ok_or("That account is not on this computer.")?;
        self.scrub.add(typed);
        if typed.is_empty() && !a.refused.is_empty() {
            return Err("Your broker refused the saved password. Type it again.".into());
        }
        let password = if typed.is_empty() {
            self.secrets.get(&password_key(id)).unwrap_or_default()
        } else {
            typed.into()
        };
        self.scrub.add(&password);
        if password.is_empty() {
            return Err("Enter your MT5 password.".into());
        }
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let mut now = a.clone();
        if self.signed_in() || a.profile.trim().is_empty() {
            match self.details(a.login, &a.server, &a.name, a.marked_view_only()) {
                Ok(fresh) => (now.address, now.profile) = (fresh.address, fresh.profile),
                // Details already saved still work when the hub cannot be reached.
                Err(e) if a.profile.trim().is_empty() => return Err(e),
                Err(_) => {}
            }
        }
        let done = self
            .switch_mt5(&now, &password)
            .map_err(|e| self.scrub.clean(&e));
        self.log(
            "mt5.login",
            done.is_ok(),
            &[("login", a.login.to_string())],
            done.as_ref().err().map_or("", |e| e),
        );
        done.map(|()| now)
    }

    fn switch_mt5(&self, a: &Account, password: &str) -> Result<(), String> {
        let a = Account {
            refused: String::new(),
            ..a.clone()
        };
        let (accounts, engine_id) = (
            self.root.join("accounts"),
            self.lock().book.engine_id.clone(),
        );
        let token = new_token();
        // Checked before the account in use is let go of.
        let config = host_config(&a, password, &accounts, &engine_id, &token)?;
        self.switch(&a, token, || {
            self.secrets.set(
                &password_key(&a.id),
                &format!("MT5 password for {}", a.login),
                password,
            );
            self.host.start(&config)
        })
    }

    /// Stops the engine and starts another. The account left is disarmed by
    /// its engine stopping; the new one starts disarmed.
    fn switch(
        &self,
        a: &Account,
        token: String,
        start: impl FnOnce() -> Result<u16, String>,
    ) -> Result<(), String> {
        {
            let mut s = self.lock();
            s.running = None;
            s.snapshot = None;
            s.engine_error.clear();
            s.session_error = None;
            s.rules.clear();
            s.starting = true;
        }
        self.changed();
        self.host.stop();
        let saved = {
            let mut s = self.lock();
            s.book.upsert(a.clone());
            s.book.active = a.id.clone();
            serde_json::to_string_pretty(&s.book)
        };
        let _ = saved.map(|b| write_private(&self.root.join("accounts.json"), b.as_bytes()));
        let started = start();
        let mut s = self.lock();
        s.starting = false;
        let done = match started {
            Ok(port) => {
                s.running = Some(Arc::new(Engine {
                    account: a.id.clone(),
                    base: format!("http://127.0.0.1:{port}"),
                    token,
                }));
                s.since = Some(Instant::now());
                Ok(())
            }
            Err(e) => {
                let e = format!(
                    "The connection on this computer could not start. {}",
                    self.scrub.engine_text(&e)
                );
                s.engine_error = e.clone();
                Err(e)
            }
        };
        drop(s);
        self.changed();
        self.wake();
        done
    }

    /// Stops the engine; the account stays saved.
    fn halt(&self) {
        self.host.stop();
        let mut s = self.lock();
        s.running = None;
        s.snapshot = None;
        s.paper = None;
        s.arm_paper = false;
        s.engine_error.clear();
        drop(s);
        self.changed();
        self.wake();
    }

    fn save_book(&self) {
        let book = serde_json::to_string_pretty(&self.lock().book);
        if let Ok(b) = book {
            let _ = write_private(&self.root.join("accounts.json"), b.as_bytes());
        }
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let paper = self
            .book()
            .accounts
            .iter()
            .find(|a| a.id == id)
            .map_or(0, |a| a.paper_id);
        if paper > 0 {
            // A paper account has one name, on every device.
            if name.trim().is_empty() {
                return Err("Type a name.".into());
            }
            self.ask_hub(
                "PATCH",
                &format!("{ROOT}/{paper}"),
                Some(&json!({ "name": name.trim() })),
            )?;
            let _ = self.refresh_papers();
        }
        self.lock().book.rename(id, name);
        self.save_book();
        self.changed();
        Ok(())
    }

    /// Takes an account off this computer. The broker's is not touched.
    pub fn remove(&self, id: &str) {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        if self.lock().book.active == id {
            self.halt();
        }
        self.secrets.delete(&password_key(id));
        self.lock().book.remove(id);
        self.save_book();
        self.changed();
    }

    fn login_refused(&self, engine: &Arc<Engine>, why: &str) {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        if !self
            .lock()
            .running
            .as_ref()
            .is_some_and(|r| Arc::ptr_eq(r, engine))
        {
            return;
        }
        self.halt();
        let why = self.scrub.clean(why).trim().to_string();
        {
            let mut s = self.lock();
            if let Some(a) = s.book.accounts.iter_mut().find(|a| a.id == engine.account) {
                a.refused = why.clone();
            }
        }
        self.save_book();
        self.log("mt5.refused", false, &[], &why);
        self.changed();
    }

    // ---- paper accounts -----------------------------------------------------

    pub fn refresh_papers(&self) -> Result<(), String> {
        let who = self.auth.user().map(|u| u.id);
        let v = self.ask_hub("GET", ROOT, None)?;
        if self.auth.user().map(|u| u.id) == who {
            self.take_papers(read_papers(&v));
        }
        Ok(())
    }

    fn take_papers(&self, list: Vec<Paper>) {
        // One deleted on another device, or another member's, is not offered here.
        let gone: Vec<String> = self
            .book()
            .accounts
            .iter()
            .filter(|a| a.paper() && !list.iter().any(|p| p.id == a.paper_id))
            .map(|a| a.id.clone())
            .collect();
        let mut s = self.lock();
        let new = s.papers != list;
        s.papers = list;
        drop(s);
        for id in gone {
            self.remove(&id);
        }
        if new {
            self.changed();
        }
    }

    pub fn add_paper(&self, p: &NewPaper) -> Result<Paper, String> {
        if let Some(e) = p.problem() {
            return Err(e.into());
        }
        let had: Vec<i64> = self.papers().iter().map(|p| p.id).collect();
        let list = read_papers(&self.ask_hub("POST", ROOT, Some(&p.body()))?);
        self.take_papers(list.clone());
        list.into_iter()
            .filter(|p| !had.contains(&p.id))
            .max_by_key(|p| p.id)
            .ok_or_else(|| {
                "The account was made, but it is not in the list yet. Look again in a moment."
                    .into()
            })
    }

    /// The balance is sent only when it was changed: it may have moved since.
    pub fn edit_paper(&self, id: i64, p: &NewPaper, balance: bool) -> Result<(), String> {
        if let Some(e) = p.problem() {
            return Err(e.into());
        }
        let mut body = p.body();
        if let Some(o) = body.as_object_mut() {
            o.remove("currency");
            o.remove("starting_balance");
            if balance {
                o.insert("balance".into(), json!(p.balance));
            }
        }
        self.ask_hub("PATCH", &format!("{ROOT}/{id}"), Some(&body))?;
        self.lock().book.rename(&format!("paper-{id}"), &p.name);
        self.save_book();
        self.refresh_papers()
    }

    pub fn reset_paper(&self, id: i64) -> Result<(), String> {
        self.ask_hub("POST", &format!("{ROOT}/{id}/reset"), Some(&json!({})))?;
        self.refresh_papers()
    }

    pub fn delete_paper(&self, id: i64) -> Result<(), String> {
        self.ask_hub("DELETE", &format!("{ROOT}/{id}"), None)?;
        self.refresh_papers()
    }

    pub fn open_paper(self: &Arc<Self>, p: &Paper) -> Result<Account, String> {
        // Its own rules are read first: without them the engine would run with none.
        let v = self.ask_hub("GET", &format!("{ROOT}/{}/config", p.id), None)?;
        let c = &v["config"];
        if !c["settings"].is_object() || !c["rulebook"].is_array() {
            return Err("The account's rules could not be read, so it was not opened.".into());
        }
        let saved = Saved {
            version: int(c, "version"),
            settings: c["settings"].clone(),
            rules: c["rulebook"].clone(),
        };
        let (a, b) = (Arc::downgrade(self), Arc::downgrade(self));
        let desk = Arc::new(PaperDesk::new(
            p.id,
            Box::new(move |m, path, body| {
                a.upgrade()
                    .ok_or_else(HubError::unreadable)?
                    .hub(m, path, body)
            }),
            Box::new(move |s, tf, n, before| {
                b.upgrade()
                    .ok_or("The app is closing.")?
                    .hub_bars(s, tf, n, before)
            }),
        ));
        let first = desk.answer(r#"{"ask":"snapshot"}"#);
        if first.get("ok").is_none() {
            return Err("The account could not be read just now. Try again in a moment.".into());
        }
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let account = Account::for_paper(p);
        let (accounts, engine_id) = (
            self.root.join("accounts"),
            self.lock().book.engine_id.clone(),
        );
        let token = new_token();
        let config = paper_config(
            &account,
            &accounts,
            &engine_id,
            &token,
            &desk.markets(),
            &saved,
        )?;
        let answers = desk.clone();
        let answer: Answerer = Arc::new(move |r: &str| answers.answer(r));
        let done = self.switch(&account, token, || self.host.start_paper(&config, answer));
        if done.is_ok() {
            let mut s = self.lock();
            s.paper = Some(desk);
            s.paper_version = saved.version;
            s.arm_paper = true;
        }
        self.log(
            "paper.open",
            done.is_ok(),
            &[],
            done.as_ref().err().map_or("", |e| e),
        );
        done.map(|()| account)
    }

    /// A paper account trades at the public prices.
    fn public_price(&self, q: Quote) {
        let (paper, public) = {
            let s = self.lock();
            (
                s.paper.clone().filter(|_| {
                    s.running.is_some() && s.book.current().is_some_and(Account::paper)
                }),
                !s.shows_broker,
            )
        };
        if let Some(desk) = paper {
            desk.price(&q);
            host::price(&q);
        }
        if public {
            (self.tell)(Event::Price(q));
        }
    }

    /// Keeps a paper account's settings and rules on the hub, for every device.
    fn share_paper(&self, on: &Trading) -> Result<(), String> {
        let version = self.lock().paper_version;
        let settings = on.engine.ask(To::Engine, "GET", "/settings", None)?;
        let book = on.engine.ask(To::Engine, "GET", "/rulebook", None)?;
        let (mut settings, book) = (settings.json(), plain_book(&book.json()));
        let (Some(o), Some((rules, pending))) = (settings.as_object_mut(), book) else {
            return Err("unreadable".into());
        };
        o.insert(PENDING_RULES.into(), pending);
        let body = json!({ "base_version": version, "settings": settings, "rulebook": rules, "source": "client" });
        match self.hub("PUT", &format!("{ROOT}/{}/config", on.account.paper_id), Some(&body)) {
            Ok(_) => {
                self.lock().paper_version = version + 1;
                Ok(())
            }
            Err(e) if e.code == 409 => Err("Saved here, but another device changed this account too. Open the account again to see its version.".into()),
            Err(_) => Err("Saved on this computer. Your other devices do not have it yet.".into()),
        }
    }

    // ---- asking the engine --------------------------------------------------

    pub fn ask(
        &self,
        on: &Trading,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Answer, String> {
        if !self.still(on) {
            return Err("The account in use changed. Nothing was changed.".into());
        }
        let slow = (path.starts_with("/strategies/") && !path.starts_with("/strategies/alerts"))
            || path.starts_with("/ai/")
            || path.starts_with("/research");
        let a = on
            .engine
            .ask(if slow { To::Slow } else { To::Engine }, method, path, body)?;
        let changes = method != "GET";
        if changes && path.starts_with("/rulebook") {
            self.rules_now.store(true, Ordering::Relaxed);
            self.wake();
        }
        let kept = path == "/settings"
            || path.starts_with("/rulebook/rules")
            || path.starts_with("/rulebook/pending");
        if on.account.paper() && changes && a.ok() && kept {
            if let Err(e) = self.share_paper(on) {
                self.tell(e);
            }
        }
        Ok(a)
    }

    /// The engine's answer as JSON, or why not in words.
    pub fn core(
        &self,
        on: &Trading,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let a = self.ask(on, method, path, body).map_err(|e| {
            if e.starts_with("The account") {
                e
            } else {
                "The connection on this computer did not answer. Try again.".into()
            }
        })?;
        if a.ok() {
            Ok(a.json())
        } else {
            Err(refusal(&a))
        }
    }

    /// Changes part of the settings over the engine's newest copy, so nothing
    /// changed elsewhere meanwhile is put back.
    pub fn change_settings(
        &self,
        on: &Trading,
        change: impl FnOnce(&mut Value),
    ) -> Result<Value, String> {
        let mut s = self.core(on, "GET", "/settings", None)?;
        if !s.is_object() {
            return Err("The settings could not be read, so nothing was changed.".into());
        }
        change(&mut s);
        self.core(on, "PUT", "/settings", Some(&s))
    }

    pub fn arm(&self, on: &Trading) -> Result<(), String> {
        if on.account.view_only() {
            return Err("This account is view only. It cannot trade.".into());
        }
        let done = self.core(
            on,
            "POST",
            "/arm",
            Some(&json!({ "warning_read": true, "real_account": on.account.real_money() })),
        );
        self.log(
            "arm",
            done.is_ok(),
            &[],
            done.as_ref().err().map_or("", |e| e),
        );
        self.look_now();
        done.map(|_| ())
    }

    pub fn disarm(&self, on: &Trading) -> Result<(), String> {
        self.lock().arm_paper = false;
        let done = self.core(on, "POST", "/disarm", Some(&json!({})));
        self.log(
            "disarm",
            done.is_ok(),
            &[],
            done.as_ref().err().map_or("", |e| e),
        );
        self.look_now();
        done.map(|_| ())
    }

    // ---- orders -------------------------------------------------------------

    fn post<'a>(&'a self, on: &'a Trading) -> impl Fn(&str, &Value) -> Result<Answer, String> + 'a {
        move |path, body| {
            if self.still(on) {
                on.engine.ask(To::Engine, "POST", path, Some(body))
            } else {
                Err(MOVED.into())
            }
        }
    }

    /// Sends one request, once. What it answers is what happened; no answer is
    /// never told as done, and is held until the account itself has been read.
    pub fn send(&self, on: &Trading, order: &Held) -> Outcome {
        if order.account != on.account.id || !self.still(on) {
            return Outcome::refused("Not sent. The account in use changed. Look again and place it on the account you want.");
        }
        if on.account.view_only() {
            return Outcome::refused("Not sent. This account is view only.");
        }
        let done = self.orders.send(order, &self.post(on));
        self.log(
            "order",
            done.state == State::Placed,
            &[("outcome", format!("{:?}", done.state))],
            "",
        );
        self.look_now();
        done
    }

    /// Sends a request that was never found again, as the very same one.
    pub fn send_again(&self, on: &Trading) -> Outcome {
        let done = self.orders.again(&on.account.id, &self.post(on));
        self.look_now();
        done
    }

    pub fn waiting(&self) -> Option<Held> {
        self.orders.waiting(&self.active()?.id)
    }

    /// Looks on the account for a request that had no answer. It only reads.
    pub fn check(&self, on: &Trading) -> (Lookup, &'static str) {
        let id = &on.account.id;
        let read = || -> Option<(Snapshot, Value)> {
            let s = on
                .engine
                .ask(To::State, "GET", "/state", None)
                .ok()
                .filter(Answer::ok)?;
            let t = now_ms() / 1000;
            let d = on
                .engine
                .ask(
                    To::Engine,
                    "GET",
                    &format!("/deals?from={}&to={}", t - 3 * 86_400, t + 60),
                    None,
                )
                .ok()
                .filter(Answer::ok)?;
            Some((Snapshot::parse(&s.body)?, d.json()))
        };
        let found = match read().filter(|_| self.still(on)) {
            None => self.orders.look(id, None, &[]),
            Some((s, deals)) => {
                let mut said: Vec<String> = s.trades().map(|t| t.comment.clone()).collect();
                comments(&deals, &mut said);
                self.orders.look(id, Some(&s), &said)
            }
        };
        self.changed();
        found
    }

    /// Closes every trade, cancels every order and disarms. True only when the
    /// account itself then shows nothing open.
    pub fn close_everything(&self, on: &Trading) -> (bool, String) {
        let answer = self.post(on)(
            "/orders/batch",
            &json!({ "kind": "emergency_flatten_and_disarm" }),
        );
        // The engine turns itself back on after its own emergency stop, as it
        // would after a lost connection. Only a disarm by hand is kept.
        let off = self.post(on)("/disarm", &json!({}));
        self.log(
            "close.everything.disarm",
            off.as_ref().is_ok_and(Answer::ok),
            &[],
            "",
        );
        let read = || {
            on.engine
                .ask(To::State, "GET", "/state", None)
                .ok()
                .filter(Answer::ok)
                .and_then(|a| Snapshot::parse(&a.body))
        };
        let mut after = read();
        // The account shows a cancelled order for a moment longer. Never named as open when it is not.
        for _ in 0..6 {
            if after.as_ref().is_some_and(|s| s.trades().next().is_none()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
            after = read().or(after);
        }
        let done = close_all_words(&answer, after.as_ref());
        self.log("close.everything", done.0, &[], "");
        self.look_now();
        done
    }

    /// Reads the account now, so what is on screen is what just happened.
    /// Reads the account again soon, and lets every page look now.
    pub fn look_soon(&self) {
        self.wake();
        self.changed();
    }

    fn look_now(&self) {
        let running = self.lock().running.clone();
        if let Some(e) = running {
            self.read_state(&e);
        }
        self.changed();
    }

    // ---- following the account in use ---------------------------------------

    fn read_state(&self, engine: &Arc<Engine>) -> Option<String> {
        let read = engine
            .ask(To::State, "GET", "/state", None)
            .ok()
            .filter(Answer::ok)
            .and_then(|a| Snapshot::parse(&a.body));
        let mut s = self.lock();
        if !s.running.as_ref().is_some_and(|r| Arc::ptr_eq(r, engine)) {
            return None;
        }
        match read {
            Some(x) => {
                let refused = (!x.transport_up
                    && x.broker_error.to_lowercase().contains("login refused"))
                .then(|| x.broker_error.clone());
                s.snapshot = Some(Arc::new(x));
                s.session_error = None;
                refused
            }
            None => {
                s.snapshot = None;
                // It takes a few seconds to start; only after that is silence a fault.
                let late = s
                    .since
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(10));
                s.session_error =
                    late.then_some("The connection on this computer is not answering");
                None
            }
        }
    }

    fn follow_account(self: Arc<Self>) {
        let mut on: Option<Arc<Engine>> = None;
        let (mut next_rules, mut next_watch) = (Instant::now(), Instant::now());
        let mut watched = vec![];
        let mut source = String::new();
        while !self.stop.load(Ordering::Relaxed) {
            let running = self.lock().running.clone();
            let same = match (&running, &on) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                on = running.clone();
                (next_rules, next_watch) = (Instant::now(), Instant::now());
                if let Some(e) = running.clone() {
                    let me = self.clone();
                    std::thread::spawn(move || me.follow_prices(&e));
                }
            }
            if let Some(e) = &running {
                if let Some(why) = self.read_state(e) {
                    self.login_refused(e, &why);
                }
                let ready = {
                    let s = self.lock();
                    s.arm_paper
                        && s.snapshot.as_ref().is_some_and(|x| {
                            s.book
                                .current()
                                .is_some_and(|a| a.paper() && a.id == e.account && x.is_of(a.login))
                        })
                };
                if ready {
                    self.lock().arm_paper = false;
                    if let Some(on) = self.now() {
                        let _ = self.arm(&on);
                    }
                }
                if self.rules_now.swap(false, Ordering::Relaxed) || Instant::now() >= next_rules {
                    next_rules = Instant::now() + Duration::from_secs(30);
                    // The engine checks every rule itself; this only says so sooner.
                    if let Some(a) = e
                        .ask(To::State, "GET", "/rulebook", None)
                        .ok()
                        .filter(Answer::ok)
                    {
                        self.lock().rules = stop_rules(&a.json());
                    }
                }
                let want = self.lock().watch.clone();
                if !want.is_empty() && (want != watched || Instant::now() >= next_watch) {
                    if e.ask(
                        To::State,
                        "POST",
                        "/watch",
                        Some(&json!({ "symbols": want.iter().take(20).collect::<Vec<_>>() })),
                    )
                    .is_ok()
                    {
                        next_watch = Instant::now() + Duration::from_secs(20);
                        watched = want;
                    }
                }
            }
            let now = {
                let mut s = self.lock();
                let up = s.snapshot.as_ref().is_some_and(|x| {
                    x.transport_up && s.book.current().is_some_and(|a| x.is_of(a.login))
                });
                s.shows_broker = up;
                if up {
                    s.book.active.clone()
                } else {
                    String::new()
                }
            };
            if now != source {
                source = now;
                (self.tell)(Event::Prices);
                self.changed();
            } else if running.is_some() {
                self.changed();
            }
            let (flag, bell) = &self.wake;
            let woken = flag.lock().unwrap_or_else(|e| e.into_inner());
            let (mut woken, _) = bell
                .wait_timeout_while(woken, Duration::from_secs(1), |w| !*w)
                .unwrap_or_else(|e| e.into_inner());
            *woken = false;
        }
    }

    fn follow_prices(&self, engine: &Arc<Engine>) {
        let mine = || {
            !self.stop.load(Ordering::Relaxed)
                && self
                    .lock()
                    .running
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, engine))
        };
        while mine() {
            let _ = http::follow(
                &format!("{}/events", engine.base),
                Some(&engine.token),
                true,
                |name, data| {
                    if let Some(q) = Some(data).filter(|_| name == "tick").and_then(parse_tick) {
                        let shows = {
                            let mut s = self.lock();
                            if !s.running.as_ref().is_some_and(|r| Arc::ptr_eq(r, engine)) {
                                return false;
                            }
                            if let Some(x) = &mut s.snapshot {
                                Arc::make_mut(x).quotes.insert(q.symbol.clone(), q.clone());
                            }
                            s.shows_broker
                        };
                        if shows {
                            (self.tell)(Event::Price(q));
                        }
                    }
                    mine()
                },
            );
            self.nap(2);
        }
    }
}

fn comments(v: &Value, into: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| comments(x, into)),
        Value::Object(o) => {
            for (k, x) in o {
                match x {
                    Value::String(s) if k == "comment" => into.push(s.clone()),
                    _ => comments(x, into),
                }
            }
        }
        _ => {}
    }
}

/// "Gold demo, practice money": where a change goes.
pub fn place(a: &Account) -> String {
    format!(
        "{}, {}",
        a.name,
        if a.paper() {
            "pretend money"
        } else if a.real_money() {
            "real money"
        } else {
            "practice money"
        }
    )
}

/// The chart's name for a broker's market.
pub fn market(symbol: &str) -> String {
    markets::friendly(&markets::plain(symbol))
}

pub fn connected(s: &Option<Status>) -> bool {
    s.as_ref().is_some_and(|s| s.link == Link::Connected)
}
