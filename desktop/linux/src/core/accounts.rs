//! The saved accounts on this computer. An account has no password field on
//! purpose: the password lives only in the desktop's keyring.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::json::{flag, int, num, text};
use super::money;
use super::orders::uuid;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub login: i64,
    pub server: String,
    /// The broker's access points: host:port, or several separated by commas.
    pub address: String,
    /// The connection profile from the hub, as JSON text.
    pub profile: String,
    /// The hub's number for a paper account; 0 for an MT5 account.
    pub paper_id: i64,
    /// Why the broker refused the last login. While it is set, only a password
    /// typed again is tried.
    pub refused: String,
}

impl Account {
    pub fn for_paper(p: &Paper) -> Self {
        Self {
            id: format!("paper-{}", p.id),
            name: p.name.clone(),
            login: p.id,
            server: "Paper".into(),
            paper_id: p.id,
            ..Self::default()
        }
    }

    pub fn paper(&self) -> bool {
        self.paper_id > 0
    }

    /// The folder for this account's data: the same key as on every device.
    pub fn storage_key(&self) -> String {
        let of = if self.paper() {
            format!("PAPER\0{}", self.paper_id)
        } else {
            format!("NATIVE\0{}\0{}", self.server, self.login)
        };
        hex::encode(Sha256::digest(of.as_bytes()))
    }

    fn identity(&self) -> Value {
        serde_json::from_str::<Value>(&self.profile)
            .ok()
            .and_then(|p| p.get("account").cloned())
            .unwrap_or(Value::Null)
    }

    /// The connection itself refuses to trade.
    pub fn view_only(&self) -> bool {
        self.marked_view_only() || (talyon_desktop_ffi::BROKERS_VIEW_ONLY && !self.paper())
    }

    /// Its owner chose view only for it. Only this is ever saved with the account.
    pub fn marked_view_only(&self) -> bool {
        flag(&self.identity(), "read_only")
    }

    /// By what the hub said the account is, else by the broker's server name.
    pub fn real_money(&self) -> bool {
        !self.paper()
            && match text(&self.identity(), "mode").as_str() {
                "" => looks_real(&self.server),
                mode => mode == "real",
            }
    }

    /// In words: never told by colour alone.
    pub fn kind(&self) -> &'static str {
        match () {
            _ if self.paper() => "Paper",
            _ if self.real_money() => "Real money",
            _ => "Demo",
        }
    }

    pub fn place(&self) -> String {
        if self.paper() {
            "paper account".into()
        } else {
            format!("{} on {}", self.login, self.server)
        }
    }

    /// "50123456 on Example-Live 2, real money, view only".
    pub fn by_line(&self) -> String {
        if self.paper() {
            return "Paper account, pretend money".into();
        }
        let kind = if self.real_money() {
            "real money"
        } else {
            "demo"
        };
        format!(
            "{}, {kind}{}",
            self.place(),
            if self.view_only() { ", view only" } else { "" }
        )
    }
}

pub fn looks_real(server: &str) -> bool {
    let s = server.to_lowercase();
    !["demo", "trial", "contest"].iter().any(|w| s.contains(w))
}

/// The accounts, which one is in use, and this install's engine id.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub accounts: Vec<Account>,
    pub active: String,
    pub engine_id: String,
}

pub const NICKNAME_MAX: usize = 30;

impl Book {
    /// A missing or damaged file is an empty book, never a crash.
    pub fn read(s: &str) -> Self {
        let mut b: Book = serde_json::from_str(s).unwrap_or_default();
        b.accounts
            .retain(|a| !a.id.trim().is_empty() && a.login > 0 && !a.server.trim().is_empty());
        if b.current().is_none() {
            b.active.clear();
        }
        if b.engine_id.is_empty() {
            b.engine_id = format!("desktop-{}", uuid().replace('-', ""));
        }
        b
    }

    pub fn current(&self) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == self.active)
    }

    /// The same login and server is the same row, never a second one.
    pub fn upsert(&mut self, account: Account) {
        match self.accounts.iter_mut().find(|a| a.id == account.id) {
            Some(a) => *a = account,
            None => self.accounts.push(account),
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.accounts.retain(|a| a.id != id);
        if self.active == id {
            self.active.clear();
        }
    }

    /// Blank puts back the login and server, so no account is ever unnamed.
    pub fn rename(&mut self, id: &str, typed: &str) {
        if let Some(a) = self.accounts.iter_mut().find(|a| a.id == id) {
            let name: String = typed.trim().chars().take(NICKNAME_MAX).collect();
            a.name = match name.is_empty() {
                false => name,
                true if a.paper() => a.name.clone(),
                true => a.place(),
            };
        }
    }
}

/// One of the member's paper accounts, as the hub lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Paper {
    pub id: i64,
    pub name: String,
    pub currency: String,
    pub balance: f64,
    pub equity: f64,
    pub starting_balance: f64,
    pub leverage: i64,
    /// It broke its own loss limit: the hub takes no orders until it is reset.
    pub stopped: bool,
    pub daily_limit: f64,
    pub max_limit: f64,
    pub target: f64,
}

impl Paper {
    pub fn read(v: &Value) -> Option<Self> {
        (int(v, "id") > 0).then(|| Self {
            id: int(v, "id"),
            name: text(v, "name"),
            currency: text(v, "currency"),
            balance: num(v, "balance"),
            equity: num(v, "equity"),
            starting_balance: num(v, "starting_balance"),
            leverage: int(v, "leverage"),
            stopped: text(v, "status") == "breached",
            daily_limit: num(v, "daily_dd_limit_pct"),
            max_limit: num(v, "max_dd_limit_pct"),
            target: num(v, "profit_target_pct"),
        })
    }

    pub fn detail(&self) -> String {
        format!(
            "Paper · {}{}",
            money::format(self.equity, &self.currency, false),
            if self.stopped {
                " · stopped at its loss limit"
            } else {
                ""
            }
        )
    }
}

pub const CURRENCIES: [&str; 3] = ["GBP", "USD", "EUR"];

/// A new paper account. Its limits are 0, none, until the member sets one.
#[derive(Debug, Clone, PartialEq)]
pub struct NewPaper {
    pub name: String,
    pub currency: String,
    pub balance: f64,
    pub leverage: i64,
    pub daily_limit: f64,
    pub max_limit: f64,
    pub target: f64,
}

impl Default for NewPaper {
    fn default() -> Self {
        Self {
            name: "Paper".into(),
            currency: "GBP".into(),
            balance: 10_000.0,
            leverage: 100,
            daily_limit: 0.0,
            max_limit: 0.0,
            target: 0.0,
        }
    }
}

impl NewPaper {
    pub fn problem(&self) -> Option<&'static str> {
        let pct = |v: f64| (0.0..=100.0).contains(&v);
        match () {
            _ if self.name.trim().is_empty() => Some("Give it a name."),
            _ if self.name.trim().chars().count() > 60 => Some("Use a shorter name."),
            _ if !CURRENCIES.contains(&self.currency.as_str()) => Some("Choose a currency."),
            _ if !(100.0..=10_000_000.0).contains(&self.balance) => {
                Some("Start with between 100 and 10,000,000.")
            }
            _ if !(1..=2000).contains(&self.leverage) => Some("Leverage is between 1 and 2000."),
            _ if !pct(self.daily_limit) || !pct(self.max_limit) || !(self.target >= 0.0) => {
                Some("A limit is between 0 and 100%. 0 means none.")
            }
            _ => None,
        }
    }

    pub fn body(&self) -> Value {
        json!({
            "name": self.name.trim(), "currency": self.currency, "starting_balance": self.balance, "leverage": self.leverage,
            "daily_dd_limit_pct": self.daily_limit, "max_dd_limit_pct": self.max_limit, "profit_target_pct": self.target,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Connected,
    Connecting,
    Down,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub link: Link,
    pub title: String,
    pub detail: String,
    pub armed: bool,
}

impl Status {
    pub fn new(link: Link, title: &str, detail: impl Into<String>) -> Self {
        Self {
            link,
            title: title.into(),
            detail: detail.into(),
            armed: false,
        }
    }

    /// Never colour alone.
    pub fn mark(&self) -> &'static str {
        match self.link {
            Link::Connected => "●",
            Link::Connecting => "◌",
            Link::Down => "✕",
        }
    }
}

/// What the engine says about the account in use, for its status in words.
#[derive(Debug, Clone, Default)]
pub struct Seen<'a> {
    pub snapshot: Option<&'a super::engine_state::Snapshot>,
    pub session_error: Option<&'a str>,
    pub engine_error: Option<&'a str>,
    pub running: bool,
    pub starting: bool,
    pub signed_in: bool,
}

pub fn status(a: &Account, seen: &Seen) -> Status {
    const FIX: &str = "Log in again to re-enter the password, or check the login and server.";
    let trim = |s: &str| s.trim().trim_end_matches('.').to_string();
    if !a.refused.is_empty() && !seen.starting {
        return Status::new(
            Link::Down,
            "Broker login failed",
            format!(
                "{}. It is not tried again until you type the password.",
                trim(&a.refused)
            ),
        );
    }
    if a.paper() && !seen.signed_in {
        return Status::new(
            Link::Down,
            "Signed out",
            "Sign in to use your paper account.",
        );
    }
    let fix = |why: &str| {
        if a.paper() {
            format!("{}.", trim(why))
        } else {
            format!("{}. {FIX}", trim(why))
        }
    };
    match seen.snapshot {
        // Never "Connected", and never another account's balance.
        Some(s) if s.login > 0 && s.login != a.login => Status::new(
            Link::Down,
            "Not on this account",
            format!("This computer is still connected to {}. Log in again to move it to this account. Do not arm until this says Connected.", s.login),
        ),
        Some(s) if s.transport_up => Status {
            armed: s.armed,
            ..Status::new(Link::Connected, "Connected", format!("Balance {}", money::format(s.balance, &s.currency, false)))
        },
        _ if seen.engine_error.is_some_and(|e| !e.is_empty()) => Status::new(Link::Down, "Not connected", fix(seen.engine_error.unwrap_or_default())),
        Some(s) if !s.broker_error.is_empty() => {
            Status::new(Link::Down, if a.paper() { "Not connected" } else { "Broker login failed" }, fix(&s.broker_error))
        }
        _ if seen.session_error.is_some() => Status::new(Link::Down, "Not connected", fix(seen.session_error.unwrap_or_default())),
        _ if a.paper() && (seen.running || seen.starting) => Status::new(Link::Connecting, "Opening your paper account…", ""),
        Some(_) => Status::new(Link::Connecting, "Logging in to the broker…", "This can take up to a minute."),
        None if seen.running || seen.starting => Status::new(Link::Connecting, "Connecting…", "Starting the connection on this computer."),
        None if a.paper() => Status::new(Link::Down, "Not connected", "Open it again to use it."),
        None => Status::new(Link::Down, "Not connected", "Log in to connect this account."),
    }
}

/// What leaving one account for another says first: (warning, the button).
pub fn switch_words(leaving: Option<&str>, to: &str, armed: bool) -> (String, String) {
    let leaving = leaving
        .filter(|l| !l.trim().is_empty())
        .unwrap_or("the account in use");
    if armed {
        (
            format!("{leaving} is armed and trading on its own. Switching disarms it, and {to} starts disarmed until you arm it."),
            format!("Disarm {leaving} and switch"),
        )
    } else {
        (
            format!("This leaves {leaving}. {to} starts disarmed until you arm it."),
            format!("Switch to {to}"),
        )
    }
}

pub fn remove_words(a: &Account) -> String {
    if a.paper() {
        return format!("This deletes the paper account {} and its history, on every device. It cannot be brought back.", a.name);
    }
    format!(
        "This deletes the saved connection to {} from this computer, with its saved password. The broker account, its positions and its orders are not touched. To use it again, add it again.",
        a.place()
    )
}

#[cfg(test)]
mod tests {
    use super::super::engine_state::tests::sample;
    use super::*;

    fn mt5(server: &str) -> Account {
        Account {
            id: "acct-1".into(),
            name: "Main".into(),
            login: 7,
            server: server.into(),
            ..Account::default()
        }
    }

    #[test]
    fn the_same_account_has_the_same_folder_everywhere() {
        let a = mt5("Example-Live");
        assert_eq!(
            a.storage_key(),
            hex::encode(Sha256::digest(b"NATIVE\0Example-Live\x007"))
        );
        let p = Account::for_paper(&Paper {
            id: 5,
            name: "P".into(),
            ..Paper::default()
        });
        assert_eq!(p.storage_key(), hex::encode(Sha256::digest(b"PAPER\x005")));
    }

    #[test]
    fn what_kind_of_money_it_is_is_said_in_words() {
        assert_eq!(mt5("Example-Live").kind(), "Real money");
        assert_eq!(mt5("Example-Demo").kind(), "Demo");
        let mut a = mt5("Example-Live");
        a.profile = r#"{"account":{"mode":"demo","read_only":true}}"#.into();
        assert_eq!(a.by_line(), "7 on Example-Live, demo, view only");
    }

    #[test]
    fn a_book_survives_damage_and_never_holds_a_password() {
        assert!(Book::read("oops").accounts.is_empty());
        let mut b = Book::read("");
        assert!(b.engine_id.starts_with("desktop-"));
        b.upsert(mt5("S"));
        b.active = "acct-1".into();
        b.rename("acct-1", "  a very very very long nickname indeed  ");
        assert_eq!(b.accounts[0].name.chars().count(), 30);
        b.rename("acct-1", " ");
        assert_eq!(b.accounts[0].name, "7 on S");
        let saved = serde_json::to_string(&b).unwrap();
        assert!(!saved.contains("password"));
        assert_eq!(Book::read(&saved), b);
        b.remove("acct-1");
        assert!(b.current().is_none() && b.active.is_empty());
    }

    #[test]
    fn a_new_paper_account_has_no_limits() {
        let p = NewPaper::default();
        assert_eq!(p.problem(), None);
        assert_eq!(p.body()["daily_dd_limit_pct"], 0.0);
        assert!(NewPaper {
            balance: f64::NAN,
            ..p.clone()
        }
        .problem()
        .is_some());
        assert!(NewPaper { target: -1.0, ..p }.problem().is_some());
    }

    #[test]
    fn the_status_never_shows_another_accounts_money() {
        let s = sample();
        let mut a = mt5("S");
        let seen = Seen {
            snapshot: Some(&s),
            signed_in: true,
            running: true,
            ..Seen::default()
        };
        let ok = status(&a, &seen);
        assert_eq!(
            (ok.link, ok.detail.as_str(), ok.armed),
            (Link::Connected, "Balance £1,000.00", true)
        );
        a.login = 8;
        let other = status(&a, &seen);
        assert_eq!((other.link, other.armed), (Link::Down, false));
        assert!(!other.detail.contains('£'));
        a.refused = "login refused: wrong password".into();
        assert_eq!(status(&a, &seen).title, "Broker login failed");
        let p = Account::for_paper(&Paper {
            id: 7,
            ..Paper::default()
        });
        assert_eq!(status(&p, &Seen::default()).title, "Signed out");
    }

    #[test]
    fn leaving_an_armed_account_names_it() {
        assert_eq!(
            switch_words(Some("Main"), "Demo", true).1,
            "Disarm Main and switch"
        );
        assert_eq!(switch_words(None, "Demo", false).1, "Switch to Demo");
    }
}
