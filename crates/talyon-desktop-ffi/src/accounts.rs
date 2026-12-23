//! MT5 accounts on Mac and Linux: sign in to the brand, find the broker, pick
//! its server, log in. The Mac app calls [`gd_accounts_call`], the Linux app
//! [`call`]; both send one JSON request and get one JSON answer.
//!
//! The rules are those of the Windows app (desktop/windows/Core):
//! - The MT5 password goes to the system's password store and to the engine in
//!   memory. It is never sent to the brand's server, written to a file or shown.
//! - Broker accounts are view only here. The connection is marked read only, the
//!   library refuses to arm it, and the engine's local address and token never
//!   leave this module, so no screen can send it an order.
//!
//! Every call may wait on the network: make it on a plain background thread,
//! never on the screen's thread or inside an async runtime.

mod bundle;
mod hub;
mod store;
#[cfg(test)]
mod tests;

use bundle::Account;
use hub::{Http, Hub, HubAccount, Member, SignIn, SignedIn, WebHttp};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use store::Secrets;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the system has no random numbers");
    hex::encode(buf)
}

/// The engine inside this app: one at a time.
trait Engine: Send + Sync {
    fn start(&self, config: &str) -> Result<u16, String>;
    fn stop(&self);
}

struct InProcess;

impl Engine for InProcess {
    fn start(&self, config: &str) -> Result<u16, String> {
        crate::start_host_json(config)
    }
    fn stop(&self) {
        crate::stop_host();
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedHub {
    url: String,
    tenant: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedMember {
    id: i64,
    email: String,
    name: String,
}

/// accounts.json: no password and no token.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    accounts: Vec<Account>,
    active_id: String,
    engine_id: String,
    member: Option<SavedMember>,
    /// Only in a build with no brand: the server typed in.
    hub: Option<SavedHub>,
}

impl Book {
    fn active(&self) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == self.active_id)
    }
}

/// The engine that runs now, and for whom. The address stays in this module.
#[derive(Clone)]
struct Running {
    /// None: the example chart.
    account_id: Option<String>,
    login: i64,
    port: u16,
    token: String,
}

#[derive(Default)]
struct State {
    book: Book,
    running: Option<Running>,
    error: Option<String>,
    starting: bool,
    registered: Vec<HubAccount>,
    code: Option<(String, Vec<String>)>,
}

struct Desk {
    root: PathBuf,
    brand: String,
    fixed_hub: Option<SavedHub>,
    web: Arc<dyn Http>,
    local: Box<dyn Http>,
    secrets: Arc<Secrets>,
    engine: Box<dyn Engine>,
    hub: Mutex<Option<Arc<Hub>>>,
    /// Held for the whole of a connect, switch or remove: one at a time.
    one: Mutex<()>,
    state: Mutex<State>,
    hidden: Mutex<Vec<String>>,
}

const FIX: &str = "Log in again to re-enter the password, or check the login and server.";

impl Desk {
    fn new(
        root: PathBuf,
        brand: &str,
        fixed_hub: Option<SavedHub>,
        web: Arc<dyn Http>,
        local: Box<dyn Http>,
        secrets: Secrets,
        engine: Box<dyn Engine>,
    ) -> Self {
        let mut book: Book = std::fs::read_to_string(root.join("accounts.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if book.engine_id.is_empty() {
            book.engine_id = format!("desktop-{}", random_hex(16));
        }
        let desk = Self {
            root,
            brand: brand.into(),
            fixed_hub,
            web,
            local,
            secrets: Arc::new(secrets),
            engine,
            hub: Mutex::default(),
            one: Mutex::default(),
            state: Mutex::new(State {
                book,
                ..State::default()
            }),
            hidden: Mutex::default(),
        };
        desk.open_hub();
        desk
    }

    fn open_hub(&self) {
        let (saved, member) = {
            let state = lock(&self.state);
            (state.book.hub.clone(), state.book.member.clone())
        };
        *lock(&self.hub) = self.fixed_hub.clone().or(saved).map(|h| {
            let member = member.map(|m| Member {
                id: m.id,
                email: m.email,
                name: m.name,
            });
            Arc::new(Hub::new(
                &h.url,
                &h.tenant,
                Arc::clone(&self.web),
                Arc::clone(&self.secrets),
                member,
            ))
        });
    }

    fn hub(&self) -> Result<Arc<Hub>, String> {
        lock(&self.hub)
            .clone()
            .ok_or_else(|| "Enter the address of your Talyon server first.".into())
    }

    fn save_book(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&lock(&self.state).book)
            .map_err(|e| format!("cannot save the accounts: {e}"))?;
        store::private_dir(&self.root)?;
        store::private_write(&self.root.join("accounts.json"), &text)
    }

    fn hide(&self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        let quoted = Value::from(secret).to_string();
        let mut hidden = lock(&self.hidden);
        for form in [&quoted[1..quoted.len() - 1], secret] {
            if !hidden.iter().any(|h| h == form) {
                hidden.push(form.into());
            }
        }
        // Longest first, so a longer form is never left half replaced.
        hidden.sort_by_key(|h| std::cmp::Reverse(h.len()));
    }

    fn clean(&self, text: &str) -> String {
        lock(&self.hidden)
            .iter()
            .fold(text.to_owned(), |t, s| t.replace(s.as_str(), "[hidden]"))
    }

    /// What the engine said, safe to show. Words about a password are not repeated.
    fn engine_words(&self, text: &str) -> String {
        let text = self.clean(text);
        let text = text.trim();
        if text.is_empty() {
            "Try again.".into()
        } else if text.to_lowercase().contains("password") || text.contains("[hidden]") {
            "The engine refused its settings.".into()
        } else {
            let short: String = text.chars().take(300).collect();
            format!("{}.", short.trim_end_matches('.'))
        }
    }

    // ---- signing in -----------------------------------------------------------

    fn set_hub(&self, url: &str, tenant: &str) -> Result<(), String> {
        if self.fixed_hub.is_some() {
            return Err("This app already has its server.".into());
        }
        let url = url.trim().trim_end_matches('/');
        let url = if url.contains("://") {
            url.to_owned()
        } else {
            format!("https://{url}")
        };
        let parsed = reqwest::Url::parse(&url)
            .map_err(|_| "Enter the server's address, like https://api.example.com.".to_owned())?;
        let here = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1"));
        // Your sign-in password goes there, so never in the clear.
        if parsed.scheme() != "https" && !here {
            return Err("The server's address must start with https://.".into());
        }
        if tenant.trim().is_empty() {
            return Err("Enter the brand's name on that server.".into());
        }
        if let Ok(old) = self.hub() {
            old.sign_out();
        }
        {
            let mut state = lock(&self.state);
            state.book.hub = Some(SavedHub {
                url,
                tenant: tenant.trim().into(),
            });
            state.book.member = None;
            state.registered.clear();
            state.code = None;
        }
        self.save_book()?;
        self.open_hub();
        Ok(())
    }

    fn sign_in(&self, email: &str, password: &str) -> Result<(), String> {
        self.hide(password);
        let hub = self.hub()?;
        match hub
            .sign_in(email, password)
            .map_err(|e| e.words(&self.brand))?
        {
            SignIn::Done => self.signed_in(&hub),
            SignIn::Code { token, methods } => {
                lock(&self.state).code = Some((token, methods));
                Ok(())
            }
        }
    }

    fn pending_code(&self) -> Result<String, String> {
        lock(&self.state)
            .code
            .as_ref()
            .map(|(token, _)| token.clone())
            .ok_or_else(|| "Sign in again to get a new code.".into())
    }

    fn answer(&self, method: &str, code: &str) -> Result<(), String> {
        let hub = self.hub()?;
        hub.answer(&self.pending_code()?, method, code)
            .map_err(|e| e.words(&self.brand))?;
        self.signed_in(&hub)
    }

    fn signed_in(&self, hub: &Hub) -> Result<(), String> {
        {
            let mut state = lock(&self.state);
            state.code = None;
            state.registered.clear();
            state.book.member = hub.member().map(|m| SavedMember {
                id: m.id,
                email: m.email,
                name: m.name,
            });
        }
        self.save_book()?;
        self.load_registered();
        Ok(())
    }

    fn sign_out(&self) -> Result<(), String> {
        self.hub()?.sign_out();
        {
            let mut state = lock(&self.state);
            state.book.member = None;
            state.registered.clear();
            state.code = None;
        }
        self.save_book()
    }

    /// The accounts the brand knows for this member. Kept as they were when it
    /// cannot be reached.
    fn load_registered(&self) {
        let Ok(hub) = self.hub() else { return };
        if hub.member().is_none() {
            return;
        }
        if let Ok(list) = hub.accounts() {
            lock(&self.state).registered = list;
        }
    }

    // ---- connecting -----------------------------------------------------------

    /// The connection details for an account, registered with the brand first
    /// if it is not there yet. The password is not a parameter: it cannot be sent.
    fn details(
        &self,
        login: i64,
        server: &str,
        broker: &str,
        id: String,
        name: &str,
    ) -> Result<Account, String> {
        let brand = &self.brand;
        let hub = self.hub()?;
        if hub.member().is_none() {
            return Err(format!(
                "Sign in to {brand} first. Your {brand} account tells this computer how to reach your broker's server. \
                 Your MT5 password is not part of that: it stays on this computer."
            ));
        }
        let mode = if bundle::looks_real(server) {
            "real"
        } else {
            "demo"
        };
        let known = hub.accounts().map_err(|e| e.words(brand))?;
        let known = match known
            .iter()
            .find(|a| a.login == login && a.server.eq_ignore_ascii_case(server))
        {
            Some(a) => a.clone(),
            None => {
                let made = hub
                    .add_account(login, server, broker, mode)
                    .map_err(|e| e.words(brand))?;
                lock(&self.state).registered.push(made.clone());
                made
            }
        };
        let unavailable = |why: &str| {
            format!(
                "{brand} cannot connect to {server} yet. {why} Try again later, or ask {brand} to add {server}."
            )
        };
        let bundle = hub.native_profile(known.id).map_err(|e| {
            if e.code == 404 {
                format!("No MT5 server called {server} was found; pick it from the broker's list.")
            } else {
                unavailable(&e.words(brand))
            }
        })?;
        let account =
            bundle::import(&bundle, id, name).map_err(|e| unavailable(&format!("{e}.")))?;
        if !account.is(login, server) {
            return Err(unavailable("Its answer was for another account."));
        }
        Ok(account)
    }

    fn connect(
        &self,
        login: i64,
        server: &str,
        broker: &str,
        password: &str,
        name: &str,
    ) -> Result<(), String> {
        self.hide(password);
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
        let _one = lock(&self.one);
        // The same login and server again is the same row, not a second one.
        let saved = lock(&self.state)
            .book
            .accounts
            .iter()
            .find(|a| a.is(login, server))
            .cloned();
        let id = saved
            .as_ref()
            .map_or_else(|| format!("acct-{}", random_hex(16)), |a| a.id.clone());
        let name = match &saved {
            Some(a) if name.trim().is_empty() => a.name.clone(),
            _ => name.into(),
        };
        let account = self.details(login, server, broker, id, &name)?;
        self.switch_to(account, password)
    }

    /// Logs a saved account in again, or switches to it: with the password
    /// typed, or the saved one when that is blank.
    fn log_in(&self, id: &str, typed: &str) -> Result<(), String> {
        self.hide(typed);
        let _one = lock(&self.one);
        let account = self.saved(id)?;
        let password = if typed.is_empty() {
            self.saved_password(id)?.ok_or("Enter your MT5 password.")?
        } else {
            typed.into()
        };
        let signed_in = self.hub().is_ok_and(|h| h.member().is_some());
        let account = if signed_in {
            // Details already saved still work when the brand cannot be reached.
            self.details(
                account.login,
                &account.server,
                "",
                account.id.clone(),
                &account.name,
            )
            .unwrap_or(account)
        } else {
            account
        };
        self.switch_to(account, &password)
    }

    fn saved(&self, id: &str) -> Result<Account, String> {
        lock(&self.state)
            .book
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| "That account is not on this computer.".into())
    }

    fn saved_password(&self, id: &str) -> Result<Option<String>, String> {
        let password = self.secrets.get(&secret_key(id)).map_err(|_| {
            "This computer's password store is locked. Unlock it, or type the MT5 password."
                .to_owned()
        })?;
        let password = password.filter(|p| !p.is_empty());
        self.hide(password.as_deref().unwrap_or(""));
        Ok(password)
    }

    /// Makes `account` the one in use. The engine for the one being left stops
    /// first. The account is saved before the engine starts, so a start that
    /// fails does not lose what was typed.
    fn switch_to(&self, account: Account, password: &str) -> Result<(), String> {
        bundle::check(&account)?;
        self.begin();
        let result = self.start_account(account, password);
        self.finish(result)
    }

    fn begin(&self) {
        let mut state = lock(&self.state);
        state.running = None;
        state.error = None;
        state.starting = true;
    }

    fn finish(&self, result: Result<Running, String>) -> Result<(), String> {
        let mut state = lock(&self.state);
        state.starting = false;
        match result {
            Ok(running) => {
                state.running = Some(running);
                Ok(())
            }
            Err(e) => {
                state.error = Some(e.clone());
                Err(e)
            }
        }
    }

    fn start_account(&self, account: Account, password: &str) -> Result<Running, String> {
        // First, because starting while one runs would hand back that one.
        self.engine.stop();
        self.secrets.set(&secret_key(&account.id), password);
        let engine_id = {
            let book = &mut lock(&self.state).book;
            book.active_id = account.id.clone();
            match book.accounts.iter_mut().find(|a| a.id == account.id) {
                Some(saved) => *saved = account.clone(),
                None => book.accounts.push(account.clone()),
            }
            book.engine_id.clone()
        };
        self.save_book()?;
        let token = random_hex(32);
        let config = bundle::engine_config(
            &account,
            password,
            &self.root.join("accounts"),
            &engine_id,
            &token,
        )?;
        let port = self.start_engine(&config)?;
        Ok(Running {
            account_id: Some(account.id),
            login: account.login,
            port,
            token,
        })
    }

    fn start_engine(&self, config: &str) -> Result<u16, String> {
        self.engine.start(config).map_err(|e| {
            format!(
                "The connection on this computer could not start. {}",
                self.engine_words(&e)
            )
        })
    }

    /// With no account: an engine that serves a made-up chart and nothing else.
    fn start_example(&self) -> Result<(), String> {
        self.begin();
        self.engine.stop();
        let dir = self.root.join("example");
        let token = random_hex(32);
        let result = store::private_dir(&dir)
            .and_then(|()| self.start_engine(&crate::demo_config(&dir, &token)))
            .map(|port| Running {
                account_id: None,
                login: 0,
                port,
                token,
            });
        self.finish(result)
    }

    /// When the app opens: the account in use if its password is saved, or the
    /// example chart when there is none. A login that fails stays shown as
    /// failed: made-up prices never stand in for it.
    fn start(&self) -> Result<(), String> {
        let _one = lock(&self.one);
        let active = {
            let state = lock(&self.state);
            if state.running.is_some() {
                return Ok(());
            }
            state.book.active().cloned()
        };
        let Some(account) = active else {
            return self.start_example();
        };
        match self.saved_password(&account.id) {
            Ok(Some(password)) => self.switch_to(account, &password),
            Ok(None) => Ok(()),
            Err(e) => {
                lock(&self.state).error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Back to the example chart. The account and its password stay saved.
    fn disconnect(&self) -> Result<(), String> {
        let _one = lock(&self.one);
        lock(&self.state).book.active_id.clear();
        self.save_book()?;
        self.start_example()
    }

    /// Deletes the saved connection and password from this computer. Nothing is
    /// sent to the broker: the account, its positions and orders are untouched.
    fn remove(&self, id: &str) -> Result<(), String> {
        let _one = lock(&self.one);
        let account = self.saved(id)?;
        let was_active = {
            let mut state = lock(&self.state);
            let active = state.book.active_id == id;
            state.book.accounts.retain(|a| a.id != id);
            if active {
                state.book.active_id.clear();
                state.running = None;
            }
            active
        };
        if was_active {
            self.engine.stop();
        }
        self.secrets.delete(&secret_key(id));
        let dir = self.root.join("accounts").join(account.storage_key());
        let _ = std::fs::remove_file(dir.join("native-profile.json"));
        self.save_book()?;
        if was_active {
            self.start_example()?;
        }
        Ok(())
    }

    fn stop(&self) {
        let _one = lock(&self.one);
        self.engine.stop();
        lock(&self.state).running = None;
    }

    // ---- reading the engine ---------------------------------------------------

    fn local(
        &self,
        running: &Running,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let url = format!("http://127.0.0.1:{}{path}", running.port);
        let quiet = "The connection on this computer is not answering";
        let (code, text) = self
            .local
            .send(
                method,
                &url,
                body.map(|b| b.to_string()),
                Some(&running.token),
            )
            .map_err(|()| quiet.to_owned())?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&code) {
            return Ok(v);
        }
        let why = v["detail"].as_str().or(v["error"].as_str());
        Err(self.clean(why.unwrap_or(quiet)))
    }

    /// The account in use, its money and open trades, and `symbol`'s price.
    fn live(&self, symbol: &str) -> Value {
        let (running, starting, error) = {
            let s = lock(&self.state);
            (s.running.clone(), s.starting, s.error.clone())
        };
        let status = |link: &str, title: &str, detail: String| json!({"link": link, "title": title, "detail": detail});
        let down = |title: &str, why: &str| {
            status(
                "down",
                title,
                format!("{}. {FIX}", why.trim_end_matches('.')),
            )
        };
        let Some(running) = running else {
            let status = if starting {
                status(
                    "connecting",
                    "Connecting…",
                    "Starting the connection on this computer.".into(),
                )
            } else if let Some(e) = &error {
                down("Not connected", e)
            } else {
                status(
                    "down",
                    "Not connected",
                    "Log in to connect this account.".into(),
                )
            };
            return json!({"status": status});
        };
        if running.account_id.is_none() {
            return json!({"status": status("example", "No account connected",
                "The chart shows made-up example prices. Add an MT5 account to see your own.".into())});
        }
        if !symbol.is_empty() {
            let _ = self.local(
                &running,
                "POST",
                "/watch",
                Some(json!({"symbols": [symbol]})),
            );
        }
        let v = match self.local(&running, "GET", "/state", None) {
            Ok(v) => v,
            Err(e) => {
                return json!({"status": down("Not connected", &e)});
            }
        };
        let login = v["login"].as_i64().unwrap_or(0);
        let up = v["engine"]["transport_up"].as_bool() == Some(true);
        // Never another account's figures under this account's name.
        if login > 0 && login != running.login {
            return json!({
                "status": status("down", "Not on this account",
                    format!("This computer is still connected to {login}. Log in again to move it to this account.")),
            });
        }
        let currency = v["currency"].as_str().unwrap_or("");
        let cash = |key: &str| money(v[key].as_f64().unwrap_or(0.0), currency);
        let broker_error = v["engine"]["broker_error"]
            .as_str()
            .filter(|e| !e.trim().is_empty());
        let status = if up {
            status(
                "connected",
                "Connected",
                format!("Balance {}", cash("balance")),
            )
        } else if let Some(e) = broker_error {
            down("Broker login failed", &self.clean(e))
        } else {
            status(
                "connecting",
                "Logging in to the broker…",
                "This can take up to a minute.".into(),
            )
        };
        if !up {
            return json!({"status": status});
        }
        let positions: Vec<Value> = v["positions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                let profit = p["profit"].as_f64().unwrap_or(0.0)
                    + p["swap"].as_f64().unwrap_or(0.0)
                    + p["commission"].as_f64().unwrap_or(0.0);
                json!({
                    "ticket": p["ticket"], "symbol": p["symbol"], "side": p["side"],
                    "volume": p["volume"], "price_open": p["price_open"],
                    "sl": p["sl"], "tp": p["tp"],
                    "profit": profit, "profit_words": money(profit, currency),
                })
            })
            .collect();
        let quote = v["quotes"].as_object().and_then(|quotes| {
            quotes
                .iter()
                .find(|(name, _)| same_market(name, symbol))
                .map(|(_, q)| json!({"bid": q["bid"], "ask": q["ask"]}))
        });
        json!({
            "status": status,
            "balance": cash("balance"), "equity": cash("equity"), "free_margin": cash("margin_free"),
            "positions": positions, "quote": quote,
        })
    }

    fn bars(&self, symbol: &str, timeframe: &str, count: i64) -> Result<Value, String> {
        let running = lock(&self.state)
            .running
            .clone()
            .ok_or("No account is connected.")?;
        let count = count.clamp(1, 5000).to_string();
        let url = reqwest::Url::parse_with_params(
            "http://x/bars",
            [("symbol", symbol), ("tf", timeframe), ("count", &count)],
        )
        .map_err(|e| e.to_string())?;
        self.local(
            &running,
            "GET",
            &format!("/bars?{}", url.query().unwrap_or("")),
            None,
        )
    }

    // ---- the screen -----------------------------------------------------------

    fn view(&self) -> Value {
        let hub = lock(&self.hub).clone();
        let who = hub.as_ref().map_or(SignedIn::No, |h| h.signed_in());
        let state = lock(&self.state);
        let real = |mode: &str| !matches!(mode, "demo" | "contest");
        let kind = |real: bool| if real { "real money" } else { "demo" };
        let accounts: Vec<Value> = state
            .book
            .accounts
            .iter()
            .map(|a| {
                json!({
                    "id": a.id, "name": a.name, "login": a.login, "server": a.server,
                    "real": a.real_money(), "active": a.id == state.book.active_id,
                    "detail": format!("{} on {}, {}, view only", a.login, a.server, kind(a.real_money())),
                })
            })
            .collect();
        // Known to the brand, not on this computer yet: only the password is missing.
        let registered: Vec<Value> = state
            .registered
            .iter()
            .filter(|r| r.login > 0 && !r.server.trim().is_empty())
            .filter(|r| !state.book.accounts.iter().any(|a| a.is(r.login, &r.server)))
            .map(|r| {
                json!({
                    "login": r.login, "server": r.server, "broker": r.broker,
                    "detail": format!("{} on {}, {}", r.login, r.server, kind(real(&r.mode))),
                })
            })
            .collect();
        let member = match &who {
            SignedIn::Yes(m) => json!({"email": m.email, "name": m.name}),
            _ => Value::Null,
        };
        let ended = match &who {
            SignedIn::Ended(why) => Some(why.clone()),
            _ => None,
        };
        let note = self.secrets.problem().map(|_| {
            "This computer's password store could not be used, so passwords are kept only until you close the app."
        });
        json!({
            "brand": self.brand,
            "needs_server": hub.is_none(),
            "own_server": self.fixed_hub.is_none(),
            "member": member,
            "ended": ended,
            "code_methods": state.code.as_ref().map(|(_, m)| m),
            "accounts": accounts,
            "registered": registered,
            "connected": state.book.active().is_some(),
            "note": note,
        })
    }

    fn call(&self, request: &Value) -> Value {
        let text = |key: &str| request[key].as_str().unwrap_or("");
        let nothing = |r: Result<(), String>| r.map(|()| Value::Null);
        let result = match text("op") {
            "state" => Ok(Value::Null),
            "start" => {
                let started = self.start();
                self.load_registered();
                nothing(started)
            }
            "set_hub" => nothing(self.set_hub(text("url"), text("tenant"))),
            "sign_in" => nothing(self.sign_in(text("email"), text("password"))),
            "cancel_code" => {
                lock(&self.state).code = None;
                Ok(Value::Null)
            }
            "email_code" => self
                .hub()
                .and_then(|h| {
                    h.email_code(&self.pending_code()?)
                        .map_err(|e| e.words(&self.brand))
                })
                .map(|()| Value::Null),
            "answer" => nothing(self.answer(text("method"), text("code"))),
            "sign_out" => nothing(self.sign_out()),
            "search" => self
                .hub()
                .and_then(|h| h.search(text("q")).map_err(|e| e.words(&self.brand))),
            "connect" => nothing(self.connect(
                request["login"].as_i64().unwrap_or(0),
                text("server"),
                text("broker"),
                text("password"),
                text("name"),
            )),
            "log_in" => nothing(self.log_in(text("id"), text("password"))),
            "disconnect" => nothing(self.disconnect()),
            "remove" => nothing(self.remove(text("id"))),
            "stop" => {
                self.stop();
                Ok(Value::Null)
            }
            "live" => Ok(self.live(text("symbol"))),
            "bars" => self.bars(
                text("symbol"),
                text("timeframe"),
                request["count"].as_i64().unwrap_or(300),
            ),
            other => Err(format!("unknown request: {other}")),
        };
        // Read after the work: the answer shows what it changed.
        match result {
            Ok(v) => json!({"ok": true, "result": v, "state": self.view()}),
            Err(e) => json!({"ok": false, "error": self.clean(&e), "state": self.view()}),
        }
    }
}

fn secret_key(account_id: &str) -> String {
    format!("mt5.{account_id}")
}

/// The broker's name for a market is the chart's, sometimes with a suffix
/// ("XAUUSD+", "XAUUSD.r").
fn same_market(broker: &str, chart: &str) -> bool {
    !chart.is_empty()
        && broker
            .get(..chart.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(chart))
        && !broker[chart.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// "£1,234.50", "−£2.13", "4.10 CHF", or "4.10" when the currency is not known.
fn money(value: f64, currency: &str) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    let fixed = format!("{:.2}", value.abs());
    let (whole, part) = fixed.split_once('.').unwrap_or((&fixed, "00"));
    let mut body = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            body.push(',');
        }
        body.push(c);
    }
    let minus = if value < 0.0 && fixed != "0.00" {
        "−"
    } else {
        ""
    };
    let currency = currency.trim().to_ascii_uppercase();
    match currency.as_str() {
        "GBP" => format!("{minus}£{body}.{part}"),
        "USD" => format!("{minus}${body}.{part}"),
        "EUR" => format!("{minus}€{body}.{part}"),
        "" => format!("{minus}{body}.{part}"),
        _ => format!("{minus}{body}.{part} {currency}"),
    }
}

/// Where this brand keeps its accounts on this computer.
fn data_root(brand_id: &str) -> PathBuf {
    let set = |name: &str| std::env::var_os(name).filter(|v| Path::new(v).is_absolute());
    let home = || PathBuf::from(set("HOME").unwrap_or_else(|| std::env::temp_dir().into()));
    let base = if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else if cfg!(windows) {
        set("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from)
    } else {
        set("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from)
    };
    base.join(format!("{brand_id}-desktop"))
}

static DESK: LazyLock<Desk> = LazyLock::new(|| {
    let brand = crate::active_brand_profile();
    let fixed = (!brand.hub_url.trim().is_empty()).then(|| SavedHub {
        url: brand.hub_url.clone(),
        tenant: if brand.hub_tenant.trim().is_empty() {
            brand.id.clone()
        } else {
            brand.hub_tenant.clone()
        },
    });
    Desk::new(
        data_root(&brand.id),
        &brand.name,
        fixed,
        Arc::new(WebHttp::new()),
        Box::new(WebHttp::local()),
        Secrets::new(store::system_store(&format!("{}.accounts", brand.app_id))),
        Box::new(InProcess),
    )
});

/// One request, one answer: `{"ok", "error"?, "result"?, "state"}`.
pub fn call(request: &Value) -> Value {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| DESK.call(request)))
        .unwrap_or_else(|_| json!({"ok": false, "error": "Something went wrong. Try again."}))
}
