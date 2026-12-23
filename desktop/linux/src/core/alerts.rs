//! Price alerts. The hub watches them, so they work with this computer off.

use serde_json::{json, Value};

use super::json::{flag, int, num_opt, text};
use super::markets::{friendly, plain as plain_symbol};
use super::money::{plain, typed};

pub const KINDS: [(&str, &str); 4] = [
    ("cross", "Crosses"),
    ("above", "At or above"),
    ("below", "At or below"),
    ("pct_move", "Moves by %"),
];
pub const DIRECTIONS: [(&str, &str); 3] =
    [("either", "Either way"), ("up", "▲ Up"), ("down", "▼ Down")];
pub const WINDOWS: [(&str, &str); 5] = [
    ("300000", "5 minutes"),
    ("900000", "15 minutes"),
    ("3600000", "1 hour"),
    ("14400000", "4 hours"),
    ("86400000", "1 day"),
];
pub const SOUNDS: [(&str, &str); 4] = [
    ("default", "Default"),
    ("chime", "Chime"),
    ("bell", "Bell"),
    ("silent", "Silent"),
];
pub const SIDES: [(&str, &str); 3] = [
    ("mid", "Middle"),
    ("bid", "Bid (▼ Sell)"),
    ("ask", "Ask (▲ Buy)"),
];

/// The price it waits for, when it waits for one.
pub fn level(a: &Value) -> Option<f64> {
    matches!(
        text(&a["trigger"], "type").as_str(),
        "above" | "below" | "cross"
    )
    .then(|| num_opt(&a["trigger"], "level"))
    .flatten()
}

pub fn live(a: &Value) -> bool {
    matches!(text(a, "status").as_str(), "watching" | "paused")
}

pub fn status(a: &Value) -> String {
    match text(a, "status").as_str() {
        "watching" if flag(a, "flow_paused") => {
            let why = text(a, "flow_note");
            format!(
                "○ {}",
                if why.is_empty() {
                    "Paused: no live order flow".into()
                } else {
                    why
                }
            )
        }
        "watching" => "● Watching".into(),
        "paused" => "○ Paused".into(),
        "fired" => "✓ Went off".into(),
        _ => "– Ended".into(),
    }
}

pub fn words(a: &Value) -> String {
    let t = &a["trigger"];
    let market = friendly(&plain_symbol(&text(a, "symbol")));
    let price = plain(num_opt(t, "level").unwrap_or(0.0));
    let way = match text(t, "direction").as_str() {
        "" | "either" => String::new(),
        d => format!(" {d}"),
    };
    match text(t, "type").as_str() {
        "above" => format!("{market} at or above {price}"),
        "below" => format!("{market} at or below {price}"),
        "cross" => format!("{market} crosses{way} {price}"),
        "pct_move" => {
            let within = text(t, "window_ms");
            let within = WINDOWS.iter().find(|w| w.0 == within).map_or_else(
                || format!("{} minutes", int(t, "window_ms") / 60_000),
                |w| w.1.to_string(),
            );
            format!(
                "{market} moves{way} {}% within {within}",
                plain(num_opt(t, "pct").unwrap_or(0.0))
            )
        }
        _ => format!(
            "{market}: {} in the order flow",
            text(t, "event").replace('_', " ")
        ),
    }
}

/// The alert as it is sent to be saved: without what only the hub writes.
pub fn draft(a: &Value) -> Value {
    let mut d = a.clone();
    if let Some(o) = d.as_object_mut() {
        for key in [
            "status",
            "fired_count",
            "last_fired_ms",
            "version",
            "created_ms",
            "updated_ms",
            "flow_paused",
            "flow_note",
        ] {
            o.remove(key);
        }
        if text(a, "webhook_url").is_empty() {
            o.remove("webhook_url");
        }
    }
    d
}

pub fn moved(a: &Value, to: f64) -> Value {
    let mut d = draft(a);
    if level(a).is_some() {
        d["trigger"]["level"] = json!(to);
    }
    d
}

pub fn paused(a: &Value, paused: bool) -> Value {
    let mut d = draft(a);
    d["paused"] = json!(paused);
    d
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub symbol: String,
    pub kind: String,
    pub level: String,
    pub direction: String,
    pub percent: String,
    pub window: String,
    pub side: String,
    pub every: bool,
    pub pause_minutes: String,
    pub note: String,
    /// In milliseconds since 1970; none is no end.
    pub expires: Option<i64>,
    pub sound: String,
    pub webhook: String,
    base: Value,
}

impl Form {
    pub fn new(symbol: &str, level: Option<f64>) -> Self {
        Self {
            symbol: symbol.into(),
            kind: "cross".into(),
            level: level.map(plain).unwrap_or_default(),
            direction: "either".into(),
            percent: "1".into(),
            window: "3600000".into(),
            side: "mid".into(),
            every: false,
            pause_minutes: "1".into(),
            note: String::new(),
            expires: None,
            sound: "default".into(),
            webhook: String::new(),
            base: json!({ "expires_ms": null, "sound": "default", "paused": false }),
        }
    }

    pub fn of(a: &Value) -> Self {
        let t = &a["trigger"];
        let or = |s: String, usual: &str| if s.is_empty() { usual.to_string() } else { s };
        Self {
            symbol: text(a, "symbol"),
            kind: text(t, "type"),
            level: num_opt(t, "level").map(plain).unwrap_or_default(),
            direction: or(text(t, "direction"), "either"),
            percent: num_opt(t, "pct").map_or("1".into(), plain),
            window: or(text(t, "window_ms"), "3600000"),
            side: or(text(a, "side"), "mid"),
            every: text(a, "repeat") == "every",
            pause_minutes: plain(num_opt(a, "cooldown_ms").unwrap_or(60_000.0) / 60_000.0),
            note: text(a, "note"),
            expires: num_opt(a, "expires_ms").map(|v| v as i64),
            sound: or(text(a, "sound"), "default"),
            webhook: text(a, "webhook_url"),
            base: draft(a),
        }
    }

    pub fn problem(&self) -> Option<&'static str> {
        if self.symbol.trim().is_empty() {
            return Some("Choose a market.");
        }
        match self.kind.as_str() {
            "pct_move" if !typed(&self.percent).is_some_and(|p| p > 0.0 && p <= 100.0) => {
                return Some("Enter a move between 0 and 100%.")
            }
            "above" | "below" | "cross" if !typed(&self.level).is_some_and(|p| p > 0.0) => {
                return Some("Enter the price to watch.")
            }
            _ => {}
        }
        let hook = self.webhook.trim();
        if !hook.is_empty()
            && (!hook.starts_with("https://")
                || hook.len() > 500
                || hook.contains(char::is_whitespace))
        {
            return Some("The web address must start with https://.");
        }
        (self.every && typed(&self.pause_minutes).is_none())
            .then_some("Enter the pause between repeats in minutes.")
    }

    pub fn to_draft(&self) -> Value {
        let mut d = self.base.clone();
        d["symbol"] = json!(self.symbol.trim());
        let level = typed(&self.level).unwrap_or(0.0);
        d["trigger"] = match self.kind.as_str() {
            "cross" => json!({ "type": "cross", "level": level, "direction": self.direction }),
            "pct_move" => {
                json!({ "type": "pct_move", "pct": typed(&self.percent).unwrap_or(0.0), "window_ms": self.window.parse::<i64>().unwrap_or(3_600_000), "direction": self.direction })
            }
            "above" | "below" => json!({ "type": self.kind, "level": level }),
            // A kind this form does not offer is kept as it was.
            _ => self.base["trigger"].clone(),
        };
        d["expires_ms"] = json!(self.expires);
        d["sound"] = json!(self.sound);
        if let Some(o) = d.as_object_mut() {
            o.remove("webhook_url");
        }
        if !self.webhook.trim().is_empty() {
            d["webhook_url"] = json!(self.webhook.trim());
        }
        d["side"] = json!(self.side);
        d["repeat"] = json!(if self.every { "every" } else { "once" });
        d["cooldown_ms"] = json!(if self.every {
            (typed(&self.pause_minutes).unwrap_or(1.0) * 60_000.0).round() as i64
        } else {
            60_000
        });
        d["note"] = json!(self.note.trim().chars().take(1000).collect::<String>());
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_says_what_it_waits_for_and_moves() {
        let mut f = Form::new("XAUUSD", Some(4000.5));
        assert_eq!(f.problem(), None);
        let mut a = f.to_draft();
        assert_eq!(words(&a), "Gold crosses 4000.5");
        a["status"] = json!("watching");
        a["fired_count"] = json!(1);
        assert!(live(&a) && status(&a) == "● Watching");
        let m = moved(&a, 4001.0);
        assert_eq!((level(&m), m.get("status")), (Some(4001.0), None));
        assert_eq!(paused(&a, true)["paused"], true);
        assert_eq!(Form::of(&a).to_draft(), draft(&a));
        f.webhook = "http://a".into();
        assert_eq!(
            f.problem(),
            Some("The web address must start with https://.")
        );
        f.webhook = " https://a.example/x ".into();
        assert_eq!(
            (f.problem(), f.to_draft()["webhook_url"].clone()),
            (None, json!("https://a.example/x"))
        );
        f.level = "x".into();
        assert!(f.problem().is_some());
        f.kind = "pct_move".into();
        assert_eq!(words(&f.to_draft()), "Gold moves 1% within 1 hour");
    }
}
