//! Sends one order or change at a time for an account. It is saved first and
//! let go of only once there is a real answer. The same id is used every time
//! it is asked about, and the engine never places one id twice.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;

use super::engine_state::{Snapshot, Trade};
use super::json::{capital, text};
use super::order_draft::Draft;

/// What the engine answered. No answer at all is an `Err`, never one of these.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

impl Answer {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Placed,
    Refused,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub state: State,
    pub words: String,
}

impl Outcome {
    fn new(state: State, words: impl Into<String>) -> Self {
        Self {
            state,
            words: words.into(),
        }
    }

    pub fn refused(words: impl Into<String>) -> Self {
        Self::new(State::Refused, words)
    }

    fn no_answer() -> Self {
        Self::new(
            State::Unknown,
            "No answer yet. It may have gone through. Check before you send another.",
        )
    }
}

pub const CHANGE: &str = "/execution/trade-action";
const ENDPOINTS: [&str; 3] = ["/mutate", "/one-click", CHANGE];

/// A request that has been, or is about to be, sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// The app's own id for the account it is for. It is never sent for another.
    pub account: String,
    pub endpoint: String,
    pub id: String,
    pub body: Value,
    /// What it asks for, in words, to show again after a restart.
    pub about: String,
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).expect("the system's random source works");
    hex::encode(b)
}

/// A random UUID, version 4.
pub fn uuid() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("the system's random source works");
    b[6] = b[6] & 0x0F | 0x40;
    b[8] = b[8] & 0x3F | 0x80;
    let h = hex::encode(b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

impl Held {
    pub fn order(account: &str, draft: &Draft, about: &str) -> Self {
        let id = format!("desktop:{}", random_hex(16));
        Self {
            account: account.into(),
            endpoint: draft.endpoint().into(),
            body: json!({ "client_mutation_id": id, "command": draft.command() }),
            id,
            about: about.into(),
        }
    }

    /// A change to one trade. The engine takes one only under an id of this form.
    pub fn change(account: &str, s: &Snapshot, t: &Trade, operation: Value, about: &str) -> Self {
        let id = format!("mobile:{}", uuid());
        Self {
            account: account.into(),
            endpoint: CHANGE.into(),
            body: json!({
                "mutation_id": id,
                "account": { "login": s.login, "server": s.server, "currency": s.currency },
                "ticket": t.ticket,
                "expected": t.expected(),
                "operation": operation,
            }),
            id,
            about: about.into(),
        }
    }

    /// The engine puts this in the order's comment at the broker, so it can be found again.
    pub fn tag(&self) -> String {
        short_hash(&self.id)
    }

    pub fn to_json(&self) -> String {
        json!({ "account": self.account, "endpoint": self.endpoint, "id": self.id, "body": self.body, "about": self.about }).to_string()
    }

    pub fn from_json(s: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(s).ok()?;
        let held = Self {
            account: text(&v, "account"),
            endpoint: text(&v, "endpoint"),
            id: text(&v, "id"),
            body: v.get("body").filter(|b| b.is_object())?.clone(),
            about: text(&v, "about"),
        };
        (!held.account.is_empty()
            && !held.id.is_empty()
            && ENDPOINTS.contains(&held.endpoint.as_str()))
        .then_some(held)
    }
}

pub fn short_hash(s: &str) -> String {
    let h = s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{:08x}", (h >> 32) as u32 ^ h as u32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Settled,
    NotFound,
    CannotTell,
}

/// One unanswered request per account, in a folder of its own.
pub struct OrderDesk {
    folder: PathBuf,
    one: Mutex<()>,
}

type Post<'a> = &'a dyn Fn(&str, &Value) -> Result<Answer, String>;

impl OrderDesk {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            one: Mutex::new(()),
        }
    }

    fn path(&self, account: &str) -> PathBuf {
        self.folder.join(format!(
            "{}.json",
            &hex::encode(Sha256::digest(account.as_bytes()))[..32]
        ))
    }

    pub fn waiting(&self, account: &str) -> Option<Held> {
        let held = Held::from_json(&std::fs::read_to_string(self.path(account)).ok()?)?;
        (held.account == account).then_some(held)
    }

    fn keep(&self, order: &Held) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        super::files::write_private(&self.path(&order.account), order.to_json().as_bytes())
    }

    /// The person looked and says it is settled.
    pub fn let_go(&self, account: &str) {
        // One that stays is looked at again next time: a check then settles it.
        let _ = std::fs::remove_file(self.path(account));
    }

    /// Sends it, once. Refuses to start while an earlier one is unanswered.
    pub fn send(&self, order: &Held, post: Post) -> Outcome {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        if self
            .waiting(&order.account)
            .is_some_and(|earlier| earlier.id != order.id)
        {
            return Outcome::refused(
                "Not sent. An earlier request has no answer yet. Check it first.",
            );
        }
        if self.keep(order).is_err() {
            return Outcome::refused("Not sent. This computer could not save the request first. Check there is space on the disk.");
        }
        self.ask(order, post, false)
    }

    /// Sends the very same request again. The engine replays its answer if it had one.
    pub fn again(&self, account: &str, post: Post) -> Outcome {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        match self.waiting(account) {
            Some(order) => self.ask(&order, post, true),
            None => Outcome::refused("There is nothing waiting for an answer."),
        }
    }

    /// What became of an unanswered request, from the account as it is now.
    /// `comments` is every comment on its trades, orders and recent deals.
    pub fn look(
        &self,
        account: &str,
        now: Option<&Snapshot>,
        comments: &[String],
    ) -> (Lookup, &'static str) {
        let Some(order) = self.waiting(account) else {
            return (Lookup::Settled, "There is nothing waiting for an answer.");
        };
        let Some(now) = now.filter(|s| s.transport_up) else {
            return (
                Lookup::CannotTell,
                "The account cannot be read now. Check again once it is connected.",
            );
        };
        if now.uncertain.contains(&order.id) {
            return (Lookup::CannotTell, "The account has not confirmed it yet. Do not place it again. This can take up to ten minutes.");
        }
        let tag = order.tag();
        if comments.iter().any(|c| c.contains(&tag)) {
            self.let_go(account);
            return (
                Lookup::Settled,
                "The order is on your account. It was placed.",
            );
        }
        (
            Lookup::NotFound,
            if order.endpoint == CHANGE {
                "Look at the trade below. If it has not changed, send the same change again, or let it go."
            } else {
                "It is not on your account. You can send the same order again, or let it go. It can never be placed twice."
            },
        )
    }

    fn ask(&self, order: &Held, post: Post, again: bool) -> Outcome {
        let Ok(answer) = post(&order.endpoint, &order.body) else {
            return Outcome::no_answer();
        };
        let body = answer.json();
        let change = order.endpoint == CHANGE;
        if let Some(yes) = body
            .get("ok")
            .and_then(Value::as_bool)
            .filter(|_| answer.ok())
        {
            self.let_go(&order.account);
            if yes {
                return Outcome::new(
                    State::Placed,
                    if change {
                        "The change is confirmed."
                    } else {
                        "The order is confirmed."
                    },
                );
            }
            let why = text(&body, "error");
            // The engine looked for ten minutes and settled it as never placed.
            if why.starts_with("not at the broker:") {
                return Outcome::refused(if change {
                    "That change was never made. Make it again if you still want it."
                } else {
                    "That order was never placed. Place a new one if you still want it."
                });
            }
            return Outcome::refused(format!(
                "Refused: {}",
                if why.is_empty() {
                    "no reason was given"
                } else {
                    &why
                }
            ));
        }
        let code = text(&body, "error");
        // Trading being on is checked before the id is looked up, so on a second ask these say nothing about the first.
        if again && matches!(code.as_str(), "not_armed" | "lease_held_by") {
            return Outcome::new(
                State::Unknown,
                format!(
                    "{} Then try again: this request still has no answer.",
                    refusal_words(&code, "")
                ),
            );
        }
        if !definite(answer.status, &code) {
            return Outcome::no_answer();
        }
        self.let_go(&order.account);
        Outcome::refused(format!(
            "Not placed. {}",
            refusal_words(&code, &text(&body, "detail"))
        ))
    }
}

/// Answers that mean nothing was sent to the broker. Everything else may have been.
pub fn definite(status: u16, code: &str) -> bool {
    match status {
        400 => code == "invalid",
        422 => code == "review_required",
        409 => matches!(
            code,
            "not_armed" | "lease_held_by" | "stale_state" | "stale_quote" | "risk_cap_exceeded"
        ),
        _ => false,
    }
}

/// The engine's refusals in plain words.
pub fn refusal_words(code: &str, detail: &str) -> String {
    match code {
        "find_only" => "Broker accounts are view only in this version.".into(),
        "not_armed" => "This account is disarmed. Arm it first.".into(),
        "lease_held_by" => "Another device is in charge of this account.".into(),
        "stale_state" => {
            "Your account’s details are out of date. Wait a moment and try again.".into()
        }
        "stale_quote" => "The price is out of date, or this market is closed.".into(),
        "risk_cap_exceeded" if detail.is_empty() => {
            "This would put more at risk than your limit allows.".into()
        }
        "review_required" => review_words(&bare(detail)),
        // It names what is still open: every word of it matters.
        "close_incomplete" => detail.to_string(),
        _ => sentence(&bare(if detail.is_empty() { code } else { detail })),
    }
}

/// Takes off what the engine puts before its own reason.
fn bare(s: &str) -> String {
    let mut s = s.trim();
    for start in ["invalid:", "non-negotiable:"] {
        if s.get(..start.len())
            .is_some_and(|b| b.eq_ignore_ascii_case(start))
        {
            s = s[start.len()..].trim();
        }
    }
    // "hedging_not_allowed: a sell is open": the words say it without the code.
    if let Some((code, rest)) = s.split_once(": ") {
        if code.contains('_') && !code.contains(' ') {
            s = rest;
        }
    }
    s.replace("in Settings, Risk and safety", "in Rules, Trade management")
        .trim()
        .to_string()
}

fn sentence(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return "It gave no reason.".into();
    }
    let s = if s.contains(' ') {
        s.to_string()
    } else {
        s.replace('_', " ")
    };
    format!("{}.", capital(s.trim_end_matches('.')))
}

fn review_words(why: &str) -> String {
    match why {
        "" | "trade_changed_refresh_and_review" => {
            "The trade has changed since you looked. Look at it again."
        }
        "account_changed_refresh_required" => {
            "The account has changed since you looked. Look at it again."
        }
        "position_already_closed" => "That trade is already closed.",
        "pending_order_missing_or_already_filled" => {
            "That order is no longer waiting. It was filled or cancelled."
        }
        "stop_already_at_or_beyond_breakeven" => "The stop is already at breakeven or better.",
        "partial_must_leave_a_broker_valid_remainder" => {
            "What is left would be too small for this account. Close less, or all of it."
        }
        "protection_on_wrong_side_or_too_close" => {
            "The stop or target is on the wrong side of the price, or too close to it."
        }
        "pending_entry_on_wrong_side_or_too_close" => {
            "That price is on the wrong side of the price now, or too close to it."
        }
        "pending_stop_on_wrong_side_or_too_close" => {
            "The stop is on the wrong side of the order’s price, or too close to it."
        }
        "pending_target_on_wrong_side_or_too_close" => {
            "The target is on the wrong side of the order’s price, or too close to it."
        }
        "protection_inside_broker_freeze_distance"
        | "pending_order_inside_broker_freeze_distance" => {
            "The price is too close for a change to be allowed now."
        }
        "strategy_owns_position_management" => "A strategy looks after this trade.",
        "no_quote" | "invalid_quote" => "There is no price for this market right now.",
        _ => return sentence(why),
    }
    .into()
}

/// A refusal of anything that is not an order, in words to show.
pub fn refusal(a: &Answer) -> String {
    let body = a.json();
    let code = text(&body, "error");
    let detail = Some(text(&body, "detail"))
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| text(&body, "message"));
    if code.is_empty() && detail.is_empty() {
        return format!("The engine said no ({}).", a.status);
    }
    let words = refusal_words(&code, &detail);
    const LINE: &str = "Transport unavailable: ";
    match words.strip_prefix(LINE) {
        Some(rest) if !rest.is_empty() => capital(rest),
        _ => words,
    }
}

/// What "Close everything" came to. The engine's answer is checked against the
/// account as it is afterwards: a lost answer may still have closed it, and a
/// good one proves nothing if trades are still there.
pub fn close_all_words(
    answer: &Result<Answer, String>,
    after: Option<&Snapshot>,
) -> (bool, String) {
    let left = after.map(|s| (s.positions.len(), s.orders.len()));
    let still = |open: usize, waiting: usize| {
        let n =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        format!(
            "{} and {} are still there.",
            n(open, "open trade", "open trades"),
            n(waiting, "waiting order", "waiting orders")
        )
    };
    let said = match answer {
        Ok(a) if a.ok() => String::new(),
        Ok(a) => refusal(a),
        Err(_) => "The engine did not answer.".into(),
    };
    match (left, said.is_empty()) {
        (Some((0, 0)), _) => {
            let armed = after.is_some_and(|s| s.armed);
            (
                true,
                format!(
                    "Everything is closed. {}",
                    if armed {
                        "The account is still armed."
                    } else {
                        "The account is disarmed."
                    }
                ),
            )
        }
        (Some((open, waiting)), true) => (
            false,
            format!("Not everything closed. {}", still(open, waiting)),
        ),
        // The engine's own words name what is left, and start the same way.
        (Some((open, waiting)), false) if said.starts_with("Not everything") => {
            (false, format!("{said}\n{}", still(open, waiting)))
        }
        (Some((open, waiting)), false) => (
            false,
            format!("Not everything closed. {said}\n{}", still(open, waiting)),
        ),
        (None, _) => {
            let words = "The account could not be read, so it is not known whether everything closed. Look at your trades now.";
            (false, format!("{words} {said}").trim().to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::engine_state::tests::sample;
    use super::super::files::tests::temp;
    use super::super::markets::Quote;
    use super::*;

    fn draft() -> Draft {
        Draft::new(
            "XAUUSD",
            true,
            None,
            &Quote::new("XAUUSD", 4000.0, 4000.2),
            0.1,
            2,
        )
    }

    fn says(status: u16, body: Value) -> impl Fn(&str, &Value) -> Result<Answer, String> {
        move |_, _| {
            Ok(Answer {
                status,
                body: body.to_string(),
            })
        }
    }

    #[test]
    fn a_yes_is_placed_and_a_no_is_refused() {
        let desk = OrderDesk::new(temp("orders-yes"));
        let o = Held::order("a", &draft(), "▲ Buy");
        let yes = desk.send(&o, &says(200, json!({"ok": true})));
        assert_eq!(yes, Outcome::new(State::Placed, "The order is confirmed."));
        assert!(desk.waiting("a").is_none());
        let no = desk.send(&o, &says(200, json!({"ok": false, "error": "no money"})));
        assert_eq!(no, Outcome::refused("Refused: no money"));
        let off = desk.send(&o, &says(409, json!({"error": "not_armed"})));
        assert_eq!(
            off,
            Outcome::refused("Not placed. This account is disarmed. Arm it first.")
        );
        assert!(desk.waiting("a").is_none());
    }

    #[test]
    fn no_answer_is_never_success_and_blocks_the_next_one() {
        let folder = temp("orders-lost");
        let desk = OrderDesk::new(folder.clone());
        let o = Held::order("a", &draft(), "▲ Buy");
        let lost = |_: &str, _: &Value| Err::<Answer, String>("timed out".into());
        assert_eq!(desk.send(&o, &lost).state, State::Unknown);
        for (status, body) in [
            (500, json!({"error": "x"})),
            (409, json!({"error": "odd"})),
            (200, json!({})),
            (504, json!(null)),
        ] {
            assert_eq!(desk.again("a", &says(status, body)).state, State::Unknown);
        }
        // It survives a restart, and nothing else is sent for the account.
        let desk = OrderDesk::new(folder);
        assert_eq!(desk.waiting("a").unwrap(), o);
        let next = desk.send(&Held::order("a", &draft(), ""), &|_, _| panic!("sent"));
        assert_eq!(
            next,
            Outcome::refused("Not sent. An earlier request has no answer yet. Check it first.")
        );
        // Another account is not held up by it.
        assert_eq!(
            desk.send(
                &Held::order("b", &draft(), ""),
                &says(200, json!({"ok": true}))
            )
            .state,
            State::Placed
        );
        // Asked again, the same id goes out.
        let again = desk.again("a", &|_, body: &Value| {
            assert_eq!(body["client_mutation_id"], json!(o.id));
            Ok(Answer {
                status: 200,
                body: r#"{"ok":true}"#.into(),
            })
        });
        assert_eq!(again.state, State::Placed);
    }

    #[test]
    fn disarmed_on_a_second_ask_says_nothing_about_the_first() {
        let desk = OrderDesk::new(temp("orders-again"));
        let o = Held::order("a", &draft(), "");
        desk.send(&o, &|_, _| Err("lost".into()));
        assert_eq!(
            desk.again("a", &says(409, json!({"error": "not_armed"})))
                .state,
            State::Unknown
        );
        assert!(desk.waiting("a").is_some());
    }

    #[test]
    fn a_look_finds_the_order_by_its_tag() {
        let desk = OrderDesk::new(temp("orders-look"));
        let o = Held::order("a", &draft(), "");
        desk.send(&o, &|_, _| Err("lost".into()));
        let mut s = sample();
        assert_eq!(desk.look("a", None, &[]).0, Lookup::CannotTell);
        assert_eq!(desk.look("a", Some(&s), &[]).0, Lookup::NotFound);
        s.uncertain = vec![o.id.clone()];
        assert_eq!(
            desk.look("a", Some(&s), &[format!("chart {}", o.tag())]).0,
            Lookup::CannotTell
        );
        s.uncertain.clear();
        assert_eq!(
            desk.look("a", Some(&s), &[format!("chart {}", o.tag())]).0,
            Lookup::Settled
        );
        assert!(desk.waiting("a").is_none());
        assert_eq!(short_hash(""), "4fd0bfc1");
    }

    #[test]
    fn an_order_that_cannot_be_saved_is_not_sent() {
        let file = temp("orders-file").join("not-a-folder");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "x").unwrap();
        let desk = OrderDesk::new(file);
        let o = desk.send(&Held::order("a", &draft(), ""), &|_, _| panic!("sent"));
        assert!(o
            .words
            .starts_with("Not sent. This computer could not save"));
    }

    #[test]
    fn a_change_carries_the_trade_as_it_was_looked_at() {
        let s = sample();
        let c = Held::change("a", &s, &s.positions[0], s.positions[0].close(), "");
        assert_eq!(c.body["expected"]["volume"], 0.1);
        assert_eq!(c.body["ticket"], 1);
        assert_eq!(c.body["mutation_id"], json!(c.id));
        assert!(c.id.starts_with("mobile:") && c.id.len() == 43);
        assert_eq!(Held::from_json(&c.to_json()), Some(c));
        assert_eq!(
            Held::from_json(r#"{"account":"a","endpoint":"/settings","id":"x","body":{}}"#),
            None
        );
    }

    #[test]
    fn refusals_are_plain_words() {
        assert_eq!(
            refusal_words(
                "invalid",
                "invalid: hedging_not_allowed: a sell on XAUUSD is open"
            ),
            "A sell on XAUUSD is open."
        );
        assert_eq!(
            refusal_words("review_required", "position_already_closed"),
            "That trade is already closed."
        );
        assert_eq!(refusal_words("some_code", ""), "Some code.");
        let a = Answer {
            status: 409,
            body: json!({"error": "x", "detail": "transport unavailable: broker is offline"})
                .to_string(),
        };
        assert_eq!(refusal(&a), "Broker is offline.");
        assert_eq!(
            refusal(&Answer {
                status: 500,
                body: "oops".into()
            }),
            "The engine said no (500)."
        );
    }

    #[test]
    fn what_did_not_close_is_shown_in_full() {
        let detail = "closed 1 of 3. Still open: #2 XAUUSD sell 0.20 (market_closed: retry); order #3 EURUSD";
        let a = Ok(Answer {
            status: 409,
            body: json!({"error": "close_incomplete", "detail": detail}).to_string(),
        });
        let (done, words) = close_all_words(&a, Some(&sample()));
        assert!(!done && words.contains(detail), "{words}");
        // A good answer proves nothing while trades are there, and a lost one may have worked.
        assert!(
            !close_all_words(
                &Ok(Answer {
                    status: 200,
                    body: "{}".into()
                }),
                Some(&sample())
            )
            .0
        );
        let mut empty = sample();
        empty.positions.clear();
        empty.orders.clear();
        empty.armed = false;
        assert_eq!(
            close_all_words(&Err("lost".into()), Some(&empty)),
            (
                true,
                "Everything is closed. The account is disarmed.".into()
            )
        );
        assert!(
            !close_all_words(
                &Ok(Answer {
                    status: 200,
                    body: "{}".into()
                }),
                None
            )
            .0
        );
    }
}
