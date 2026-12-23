//! One of the trader's non-negotiables while it is being written: what it
//! watches, what happens, and what follows. The engine checks and keeps them.

use serde_json::{json, Value};

use super::json::{int, list, num_opt, text, words};
use super::money::{plain, typed};

pub struct Kind {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    op: &'static str,
    window: &'static str,
    pub unit: Option<&'static str>,
    most: f64,
    pub quick: &'static [f64],
    event: &'static str,
    loss: bool,
    pub chain: bool,
    flag: i64,
}

const SIZE: &str = "Risk and size";
const TIMING: &str = "Trades and timing";
const RESULTS: &str = "Results and losses";
const MARKET: &str = "Market conditions";
const STOPS: &str = "Stops";
const HOLDING: &str = "Holding";
const PCT: Option<&str> = Some("% of the account");
const TRADES: Option<&str> = Some("trades");
const MINUTES: Option<&str> = Some("minutes");
const AROUND: Option<&str> = Some("minutes either side");

const fn kind(
    key: &'static str,
    label: &'static str,
    group: &'static str,
    op: &'static str,
    window: &'static str,
    unit: Option<&'static str>,
    most: f64,
    quick: &'static [f64],
) -> Kind {
    Kind {
        key,
        label,
        group,
        op,
        window,
        unit,
        most,
        quick,
        event: "entry",
        loss: false,
        chain: false,
        flag: 1,
    }
}

pub static KINDS: [Kind; 28] = [
    kind(
        "risk_pct",
        "Most to risk on one trade",
        SIZE,
        "max",
        "trade",
        PCT,
        20.0,
        &[0.25, 0.5, 1.0, 2.0],
    ),
    kind(
        "open_risk_pct",
        "Most all open trades risk together",
        SIZE,
        "max",
        "now",
        PCT,
        100.0,
        &[1.0, 2.0, 3.0, 5.0],
    ),
    kind(
        "lots",
        "Largest trade size",
        SIZE,
        "max",
        "trade",
        Some("lots"),
        100.0,
        &[0.05, 0.1, 0.5, 1.0],
    ),
    kind(
        "reward_risk",
        "Least reward for the risk taken",
        SIZE,
        "min",
        "trade",
        Some("times the risk"),
        10.0,
        &[1.0, 1.5, 2.0, 3.0],
    ),
    kind(
        "open_trades",
        "Most trades open at once",
        TIMING,
        "max",
        "now",
        TRADES,
        100.0,
        &[1.0, 2.0, 3.0, 5.0],
    ),
    kind(
        "open_trades_symbol",
        "Most trades open on one market",
        TIMING,
        "max",
        "now",
        TRADES,
        100.0,
        &[1.0, 2.0, 3.0],
    ),
    kind(
        "trades_day",
        "Most trades in a day",
        TIMING,
        "max",
        "day",
        TRADES,
        100.0,
        &[3.0, 5.0, 8.0, 10.0],
    ),
    kind(
        "trades_day_symbol",
        "Most trades in a day on one market",
        TIMING,
        "max",
        "day",
        TRADES,
        100.0,
        &[2.0, 3.0, 5.0],
    ),
    kind(
        "minutes_since_loss",
        "Wait after a losing trade",
        TIMING,
        "min",
        "now",
        MINUTES,
        1440.0,
        &[15.0, 30.0, 60.0, 180.0],
    ),
    kind(
        "minutes_since_loss_symbol",
        "Wait after a losing trade on that market",
        TIMING,
        "min",
        "now",
        MINUTES,
        1440.0,
        &[15.0, 30.0, 60.0, 180.0],
    ),
    kind(
        "session_open_wait",
        "Wait after a session opens",
        TIMING,
        "min",
        "now",
        MINUTES,
        180.0,
        &[15.0, 30.0, 45.0, 60.0],
    ),
    kind(
        "outside_hours",
        "Only trade on the days and hours below",
        TIMING,
        "is",
        "now",
        None,
        0.0,
        &[],
    ),
    kind(
        "add_to_loser",
        "Never add to a losing trade",
        TIMING,
        "is",
        "trade",
        None,
        0.0,
        &[],
    ),
    Kind {
        chain: true,
        ..kind(
            "losses_day",
            "After this many losses in a day",
            RESULTS,
            "max",
            "day",
            Some("losses"),
            100.0,
            &[2.0, 3.0, 4.0],
        )
    },
    Kind {
        chain: true,
        ..kind(
            "loss_streak",
            "After this many losses in a row",
            RESULTS,
            "max",
            "day",
            Some("losses"),
            100.0,
            &[2.0, 3.0, 4.0],
        )
    },
    kind(
        "win_streak",
        "After this many wins in a row",
        RESULTS,
        "max",
        "day",
        Some("wins"),
        100.0,
        &[3.0, 5.0],
    ),
    Kind {
        chain: true,
        loss: true,
        ..kind(
            "day_pnl_pct",
            "Once the day is down by",
            RESULTS,
            "min",
            "day",
            PCT,
            100.0,
            &[1.0, 2.0, 3.0, 5.0],
        )
    },
    Kind {
        chain: true,
        loss: true,
        ..kind(
            "week_pnl_pct",
            "Once the week is down by",
            RESULTS,
            "min",
            "week",
            PCT,
            100.0,
            &[3.0, 5.0, 8.0, 10.0],
        )
    },
    Kind {
        chain: true,
        ..kind(
            "drawdown_pct",
            "Once the account is this far below its peak",
            RESULTS,
            "max",
            "peak",
            PCT,
            100.0,
            &[5.0, 8.0, 10.0],
        )
    },
    kind(
        "spread_pips",
        "No entries when the spread is over",
        MARKET,
        "max",
        "now",
        Some("pips"),
        1000.0,
        &[3.0, 5.0, 8.0],
    ),
    kind(
        "minutes_to_news",
        "No entries near high-impact (red) news",
        MARKET,
        "min",
        "now",
        AROUND,
        1440.0,
        &[15.0, 30.0, 60.0],
    ),
    kind(
        "minutes_to_all_news",
        "No entries near any scheduled news",
        MARKET,
        "min",
        "now",
        AROUND,
        1440.0,
        &[10.0, 15.0, 30.0],
    ),
    kind(
        "with_trend",
        "Only trade with the trend on a chart",
        MARKET,
        "is",
        "now",
        Some("hour chart: 1, 4 or 24"),
        24.0,
        &[1.0, 4.0, 24.0],
    ),
    Kind {
        flag: 0,
        ..kind(
            "has_stop",
            "Every trade must carry a stop",
            STOPS,
            "is",
            "trade",
            None,
            0.0,
            &[],
        )
    },
    Kind {
        event: "stop_change",
        ..kind(
            "stop_further",
            "Never move a stop further away",
            STOPS,
            "is",
            "trade",
            None,
            0.0,
            &[],
        )
    },
    Kind {
        event: "stop_change",
        ..kind(
            "stop_removed",
            "Never remove a stop",
            STOPS,
            "is",
            "trade",
            None,
            0.0,
            &[],
        )
    },
    Kind {
        event: "holding",
        ..kind(
            "holding_overnight",
            "Do not hold trades overnight",
            HOLDING,
            "is",
            "now",
            None,
            0.0,
            &[],
        )
    },
    Kind {
        event: "holding",
        ..kind(
            "holding_weekend",
            "Do not hold trades over the weekend",
            HOLDING,
            "is",
            "now",
            None,
            0.0,
            &[],
        )
    },
];

pub const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const ZONES: [(&str, &str); 3] = [
    ("london", "London"),
    ("new_york", "New York"),
    ("fixed", "UTC"),
];
pub const WHO: [(&str, &str); 3] = [
    ("all", "All trades"),
    ("own", "Only ones placed by hand"),
    ("auto", "Only automatic ones"),
];
const MOST_LINKS: usize = 5;

pub fn does_words(key: &str) -> &'static str {
    match key {
        "stop_for_day" => "Stop for the day",
        "pause_minutes" => "Pause",
        "close_trades" => "Close trades",
        _ => "Refuse the order",
    }
}

pub fn trigger_words(key: &str) -> &'static str {
    match key {
        "losses" => "More losses",
        "down" => "The day is down by",
        _ => "Straight after",
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Step {
    /// "losses", "down" or "at_once".
    pub on: String,
    pub value: String,
    pub does: String,
    pub minutes: String,
    pub same_day: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub kind: &'static str,
    pub value: String,
    pub markets: String,
    /// 1 is Monday.
    pub days: Vec<i64>,
    pub from: String,
    pub to: String,
    pub zone: String,
    pub who: String,
    pub does: String,
    pub minutes: String,
    pub steps: Vec<Step>,
    /// The rule this edits: what the form does not show is kept from it.
    pub base: Option<Value>,
}

fn find(key: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.key == key)
}

fn minutes_of(clock: &str) -> Option<i64> {
    let (h, m) = clock.trim().split_once(':')?;
    let digits = |s: &str, l: std::ops::RangeInclusive<usize>| {
        (l.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<i64>().ok())
            .flatten()
    };
    let (h, m) = (digits(h, 1..=2)?, digits(m, 2..=2)?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn clock_of(m: i64) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn markets_of(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
        .map(str::to_uppercase)
        .collect()
}

fn whole(s: &str, most: f64) -> bool {
    typed(s).is_some_and(|n| n.fract() == 0.0 && (1.0..=most).contains(&n))
}

impl Draft {
    pub fn new(key: &str) -> Self {
        let kind = find(key).unwrap_or(&KINDS[0]).key;
        let overnight = kind == "holding_overnight";
        Self {
            kind,
            value: String::new(),
            markets: String::new(),
            days: vec![],
            from: if overnight {
                "00:00".into()
            } else {
                String::new()
            },
            to: if overnight {
                "21:00".into()
            } else {
                String::new()
            },
            zone: "london".into(),
            who: "all".into(),
            does: Self::does_for(kind)[0].into(),
            minutes: "30".into(),
            steps: vec![],
            base: None,
        }
    }

    pub fn info(&self) -> &'static Kind {
        find(self.kind).unwrap_or(&KINDS[0])
    }

    pub fn does_for(key: &str) -> &'static [&'static str] {
        if find(key).is_some_and(|k| k.event == "holding") {
            &["close_trades"]
        } else {
            &["refuse", "stop_for_day", "pause_minutes"]
        }
    }

    pub fn with_kind(&self, key: &str) -> Self {
        let new = Self::new(key);
        let can = Self::does_for(new.kind);
        let mut next = Self {
            kind: new.kind,
            value: String::new(),
            ..self.clone()
        };
        if !can.contains(&next.does.as_str()) {
            next.does = can[0].into();
        }
        if !next.info().chain {
            next.steps.clear();
        }
        if new.kind == "holding_overnight" {
            (next.from, next.to) = (new.from, new.to);
        }
        next
    }

    pub fn triggers_after(above: &str) -> &'static [&'static str] {
        match above {
            "close_trades" => &[],
            "stop_for_day" => &["at_once"],
            _ => &["losses", "down", "at_once"],
        }
    }

    pub fn does_after(above: &str, on: &str) -> &'static [&'static str] {
        if on == "at_once" || above == "stop_for_day" {
            &["close_trades"]
        } else {
            &["pause_minutes", "stop_for_day", "close_trades"]
        }
    }

    pub fn above(&self, step: usize) -> &str {
        if step == 0 {
            &self.does
        } else {
            &self.steps[step - 1].does
        }
    }

    pub fn can_add_step(&self) -> bool {
        self.info().chain
            && self.steps.len() + 1 < MOST_LINKS
            && !Self::triggers_after(self.above(self.steps.len())).is_empty()
    }

    pub fn add_step(&mut self) {
        let above = self.above(self.steps.len()).to_string();
        let Some(on) = Self::triggers_after(&above).first() else {
            return;
        };
        let can = Self::does_after(&above, on);
        let does = if can.contains(&"stop_for_day") {
            "stop_for_day"
        } else {
            can[0]
        };
        let value = if *on == "at_once" {
            String::new()
        } else {
            "1".into()
        };
        self.steps.push(Step {
            on: (*on).into(),
            value,
            does: does.into(),
            minutes: "30".into(),
            same_day: true,
        });
    }

    pub fn problem(&self) -> Option<String> {
        let k = self.info();
        let v = typed(&self.value);
        if k.unit.is_some() {
            let Some(v) = v.filter(|v| *v > 0.0) else {
                return Some("Type a number above 0.".into());
            };
            if v > k.most || (k.key == "session_open_wait" && v < 1.0) {
                return Some(format!("Type a number up to {}.", plain(k.most)));
            }
            if k.key == "with_trend" && ![1.0, 4.0, 24.0].contains(&v) {
                return Some("The trend chart must be 1, 4 or 24 hours.".into());
            }
        }
        if markets_of(&self.markets).len() > 10 {
            return Some("A rule can name at most 10 markets.".into());
        }
        let hours = !self.from.is_empty() || !self.to.is_empty();
        if hours {
            match (minutes_of(&self.from), minutes_of(&self.to)) {
                (Some(a), Some(b)) if a == b => {
                    return Some("The hours must start and end at different times.".into())
                }
                (Some(_), Some(_)) => {}
                _ => return Some("Set both a from and a to time.".into()),
            }
        }
        if k.key == "outside_hours" && self.days.is_empty() && !hours {
            return Some("Pick the days or the hours you may trade.".into());
        }
        if k.key == "holding_overnight" && !hours {
            return Some("Set the hours trades may be held, such as 00:00 to 21:00.".into());
        }
        if self.does == "pause_minutes" && !whole(&self.minutes, 1440.0) {
            return Some("A pause is 1 to 1,440 minutes.".into());
        }
        let mut deepest = v.filter(|_| k.key == "day_pnl_pct");
        for (i, s) in self.steps.iter().enumerate() {
            let n = format!("Step {}: ", i + 2);
            let above = self.above(i);
            if !Self::triggers_after(above).contains(&s.on.as_str())
                || !Self::does_after(above, &s.on).contains(&s.does.as_str())
            {
                return Some(format!("{n}this cannot come after the step above."));
            }
            if s.on == "losses" && !whole(&s.value, 10.0) {
                return Some(format!("{n}type how many more losses, from 1 to 10."));
            }
            if s.on == "down" {
                let Some(v) = typed(&s.value).filter(|v| *v > 0.0 && *v <= 100.0) else {
                    return Some(format!("{n}type how far down the day is, in %."));
                };
                if let Some(d) = deepest.filter(|d| v <= *d) {
                    return Some(format!(
                        "{n}the day must be down more than {}% for this step to happen.",
                        plain(d)
                    ));
                }
                deepest = Some(v);
            }
            if s.does == "pause_minutes" && !whole(&s.minutes, 1440.0) {
                return Some(format!("{n}a pause is 1 to 1,440 minutes."));
            }
        }
        None
    }

    pub fn to_rule(&self) -> Value {
        let k = self.info();
        let action = |does: &str, minutes: &str| {
            if does == "pause_minutes" {
                json!({ "pause_minutes": typed(minutes).unwrap_or(0.0) as i64 })
            } else {
                json!(does)
            }
        };
        let mut rule = self
            .base
            .clone()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let (old_limit, old_hours) = (rule["limit"].clone(), rule["when"]["hours"].clone());
        if let Some(o) = rule.as_object_mut() {
            o.remove("then");
        }
        let mut days = self.days.clone();
        days.sort_unstable();
        let mut when = json!({ "event": k.event, "who": self.who, "symbols": markets_of(&self.markets), "days": days });
        if !self.from.is_empty() {
            let offset = match self.zone.as_str() {
                "fixed" => int(&old_hours, "utc_offset_min"),
                "london" => 0,
                _ => -300,
            };
            when["hours"] = json!({ "from_min": minutes_of(&self.from), "to_min": minutes_of(&self.to), "zone": self.zone, "utc_offset_min": offset });
        }
        rule["when"] = when;
        let value = if k.unit.is_some() {
            typed(&self.value).unwrap_or(0.0)
        } else {
            k.flag as f64
        };
        let window = Some(text(&old_limit, "window"))
            .filter(|w| !w.is_empty() && text(&old_limit, "metric") == k.key)
            .unwrap_or_else(|| k.window.into());
        rule["limit"] = json!({ "metric": k.key, "op": k.op, "value": if k.loss { -value } else { value }, "window": window });
        rule["action"] = action(&self.does, &self.minutes);
        if !self.steps.is_empty() {
            rule["then"] = self
                .steps
                .iter()
                .map(|s| {
                    let mut o = json!({ "same_day": s.on == "losses" && s.same_day, "action": action(&s.does, &s.minutes) });
                    let v = typed(&s.value).unwrap_or(0.0);
                    match s.on.as_str() {
                        "losses" => o["after"] = json!({ "metric": "losses_day", "op": "max", "value": v, "window": "day" }),
                        "down" => o["after"] = json!({ "metric": "day_pnl_pct", "op": "min", "value": -v, "window": "day" }),
                        _ => {}
                    }
                    o
                })
                .collect();
        }
        rule
    }

    /// None for a rule this form cannot show whole: saving it would change it.
    pub fn from_rule(rule: &Value) -> Option<Self> {
        let does = |v: &Value| -> Option<(String, String)> {
            if let Some(m) = num_opt(v, "pause_minutes") {
                return Some(("pause_minutes".into(), plain(m)));
            }
            let s = v.as_str()?;
            ["refuse", "stop_for_day", "close_trades"]
                .contains(&s)
                .then(|| (s.into(), "30".into()))
        };
        let (limit, when) = (&rule["limit"], &rule["when"]);
        let k = find(&text(limit, "metric"))?;
        let value = num_opt(limit, "value")?;
        let (what, minutes) = does(&rule["action"])?;
        let mut steps = vec![];
        for s in list(rule, "then") {
            let (does, minutes) = does(&s["action"])?;
            let after = &s["after"];
            let on = match text(after, "metric").as_str() {
                "losses_day" => "losses",
                "day_pnl_pct" => "down",
                "" if !after.is_object() => "at_once",
                _ => return None,
            };
            let value = if on == "at_once" {
                String::new()
            } else {
                plain(num_opt(after, "value").unwrap_or(0.0).abs())
            };
            steps.push(Step {
                on: on.into(),
                value,
                does,
                minutes,
                same_day: s["same_day"] == json!(true),
            });
        }
        let hours = Some(&when["hours"]).filter(|h| h.is_object());
        let zone = hours.map_or("london".into(), |h| {
            Some(text(h, "zone"))
                .filter(|z| !z.is_empty())
                .unwrap_or_else(|| "fixed".into())
        });
        if !ZONES.iter().any(|z| z.0 == zone) {
            return None;
        }
        let who = text(when, "who");
        Some(Self {
            kind: k.key,
            value: if k.unit.is_some() {
                plain(value.abs())
            } else {
                String::new()
            },
            markets: words(when, "symbols").join(", "),
            days: when["days"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .collect(),
            from: hours
                .map(|h| clock_of(int(h, "from_min")))
                .unwrap_or_default(),
            to: hours
                .map(|h| clock_of(int(h, "to_min")))
                .unwrap_or_default(),
            zone,
            who: if who.is_empty() { "all".into() } else { who },
            does: what,
            minutes,
            steps,
            base: Some(rule.clone()),
        })
    }

    pub fn words(&self) -> Vec<String> {
        let k = self.info();
        let doing = |does: &str, minutes: &str| match does {
            "refuse" => "the order is refused".to_string(),
            "stop_for_day" => "no more trading today".into(),
            "close_trades" => "trades are closed".into(),
            _ => format!(
                "pause for {} minutes",
                if minutes.is_empty() { "…" } else { minutes }
            ),
        };
        let mut extra = vec![];
        if !self.from.is_empty() && !self.to.is_empty() {
            extra.push(format!(
                "{} to {} {}",
                self.from,
                self.to,
                ZONES
                    .iter()
                    .find(|z| z.0 == self.zone)
                    .map_or("UTC", |z| z.1)
            ));
        }
        if !self.days.is_empty() {
            let mut d = self.days.clone();
            d.sort_unstable();
            extra.push(
                d.iter()
                    .filter_map(|d| DAYS.get(*d as usize - 1))
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        let value = if self.value.trim().is_empty() {
            "…"
        } else {
            self.value.trim()
        };
        let main = match (k.key, k.unit) {
            ("with_trend", _) => format!(
                "Only trade with the {} trend",
                if value == "24" {
                    "daily".into()
                } else {
                    format!("{value}-hour")
                }
            ),
            ("outside_hours", _) => "Only trade on set days and hours".into(),
            (_, Some(u)) => format!(
                "{}: {value}{}{u}",
                k.label,
                if u.starts_with('%') { "" } else { " " }
            ),
            _ => k.label.into(),
        };
        let m = markets_of(&self.markets);
        let mut out = vec![format!(
            "{main}{}{}{}: {}",
            if extra.is_empty() {
                String::new()
            } else {
                format!(" ({})", extra.join("; "))
            },
            if m.is_empty() {
                String::new()
            } else {
                format!(" on {}", m.join(", "))
            },
            match self.who.as_str() {
                "own" => ", your own trades only",
                "auto" => ", automatic trades only",
                _ => "",
            },
            doing(&self.does, &self.minutes)
        )];
        for s in &self.steps {
            let v = if s.value.is_empty() { "…" } else { &s.value };
            let on = match s.on.as_str() {
                "at_once" => "Straight after".into(),
                "down" => format!("The day is down by {v}%"),
                _ => format!(
                    "{v} more {}{}",
                    if v == "1" { "loss" } else { "losses" },
                    if s.same_day { " today" } else { "" }
                ),
            };
            out.push(format!("{on}: {}", doing(&s.does, &s.minutes)));
        }
        out
    }
}

/// Whether two rules say the same, whatever their ids.
pub fn same(a: &Value, b: &Value) -> bool {
    let bare = |r: &Value| Draft::from_rule(r).map(|d| Draft { base: None, ..d }.to_rule());
    bare(a).is_some() && bare(a) == bare(b)
}

pub struct Pack {
    pub name: &'static str,
    pub about: &'static str,
    pub rules: Vec<Draft>,
}

pub fn packs() -> Vec<Pack> {
    let with = |k: &str, v: &str| Draft {
        value: v.into(),
        ..Draft::new(k)
    };
    let pause = |k: &str, v: &str, steps: Vec<Step>| Draft {
        does: "pause_minutes".into(),
        minutes: "60".into(),
        steps,
        ..with(k, v)
    };
    let step = |on: &str, v: &str, does: &str, same_day: bool| Step {
        on: on.into(),
        value: v.into(),
        does: does.into(),
        minutes: "30".into(),
        same_day,
    };
    vec![
        Pack { name: "Red-folder news shield", about: "No entries for 30 minutes either side of high-impact news.", rules: vec![with("minutes_to_news", "30")] },
        Pack { name: "All-news shield", about: "No entries for 15 minutes either side of any scheduled news.", rules: vec![with("minutes_to_all_news", "15")] },
        Pack {
            name: "Skip session-open noise",
            about: "Wait 15 minutes after each session opens, and trade only in London and New York hours.",
            rules: vec![with("session_open_wait", "15"), Draft { days: vec![1, 2, 3, 4, 5], from: "08:00".into(), to: "17:00".into(), ..Draft::new("outside_hours") }],
        },
        Pack {
            name: "3-step loss chain",
            about: "2 losses in a row pauses you for an hour. One more stops the day and closes what is open.",
            rules: vec![pause("loss_streak", "2", vec![step("losses", "1", "stop_for_day", true), step("at_once", "", "close_trades", false)])],
        },
        Pack { name: "Daily drawdown ladder", about: "Down 2% pauses you for an hour. Down 3% stops the day.", rules: vec![pause("day_pnl_pct", "2", vec![step("down", "3", "stop_for_day", false)])] },
        Pack {
            name: "Core capital protection",
            about: "Every trade carries a stop, stops never widen, never add to a loser, 1% at most on a trade.",
            rules: vec![Draft::new("has_stop"), Draft::new("stop_further"), Draft::new("add_to_loser"), with("risk_pct", "1")],
        },
        Pack {
            name: "No overnight or weekend risk",
            about: "Trades are closed by 21:00 London, and before the weekend.",
            rules: vec![Draft::new("holding_overnight"), Draft { from: "00:00".into(), to: "20:30".into(), ..Draft::new("holding_weekend") }],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pack_can_be_saved_and_read_back() {
        for p in packs() {
            for r in p.rules {
                assert_eq!(r.problem(), None, "{}", p.name);
                let rule = r.to_rule();
                assert_eq!(
                    Draft {
                        base: None,
                        ..Draft::from_rule(&rule).unwrap()
                    },
                    r
                );
                assert!(same(&rule, &{
                    let mut other = rule.clone();
                    other["id"] = json!("x");
                    other
                }));
            }
        }
    }

    #[test]
    fn a_loss_is_kept_below_zero_and_said_above() {
        let d = Draft {
            value: "2".into(),
            ..Draft::new("day_pnl_pct")
        };
        assert_eq!(d.to_rule()["limit"]["value"], -2.0);
        assert_eq!(
            d.words(),
            ["Once the day is down by: 2% of the account: the order is refused"]
        );
        // The pages show the engine's own words, so these only have to say the same thing.
        assert_eq!(Draft::from_rule(&d.to_rule()).unwrap().value, "2");
    }

    #[test]
    fn what_is_wrong_is_said() {
        assert!(Draft::new("risk_pct")
            .problem()
            .unwrap()
            .contains("above 0"));
        assert!(Draft {
            value: "30".into(),
            ..Draft::new("risk_pct")
        }
        .problem()
        .unwrap()
        .contains("up to 20"));
        assert!(Draft::new("outside_hours")
            .problem()
            .unwrap()
            .contains("Pick the days"));
        assert!(Draft {
            value: "1".into(),
            from: "08:00".into(),
            ..Draft::new("risk_pct")
        }
        .problem()
        .unwrap()
        .contains("both a from"));
        let mut d = Draft {
            value: "3".into(),
            ..Draft::new("day_pnl_pct")
        };
        d.steps.push(Step {
            on: "down".into(),
            value: "2".into(),
            does: "stop_for_day".into(),
            minutes: "30".into(),
            same_day: false,
        });
        assert!(d.problem().unwrap().contains("more than 3%"));
    }

    #[test]
    fn changing_what_it_watches_keeps_the_rest() {
        let mut d = Draft {
            value: "2".into(),
            markets: "XAUUSD".into(),
            ..Draft::new("loss_streak")
        };
        d.add_step();
        assert_eq!((d.steps[0].on.as_str(), d.problem()), ("losses", None));
        let n = d.with_kind("holding_overnight");
        assert_eq!(
            (
                n.markets.as_str(),
                n.does.as_str(),
                n.steps.len(),
                n.from.as_str()
            ),
            ("XAUUSD", "close_trades", 0, "00:00")
        );
        // One this form cannot name is left alone.
        assert_eq!(
            Draft::from_rule(&json!({"limit": {"metric": "odd", "value": 1}, "action": "refuse"})),
            None
        );
    }
}
