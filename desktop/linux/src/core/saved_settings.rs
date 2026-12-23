//! Trade management: the settings the engine keeps for an account, with their
//! wording and what is wrong with a value. Nothing is on until turned on.

use serde_json::{json, Value};

use super::json::{at, flag, num, put, text};

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Amount {
        min: f64,
        max: f64,
        above: bool,
        whole: bool,
        missing: Option<f64>,
    },
    Toggle {
        missing: bool,
    },
    /// On when it has a number.
    Optional,
    Choice(&'static [(&'static str, &'static str)]),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub path: String,
    pub label: &'static str,
    pub kind: Kind,
}

pub struct Section {
    pub title: &'static str,
    pub words: &'static str,
    pub settings: Vec<Setting>,
}

pub const LAYER_MODE: &str = "default_rules.layering.mode";
const UNITS: &[(&str, &str)] = &[("pips", "Pips"), ("cash", "Account currency")];
const WAYS: &[(&str, &str)] = &[
    ("pips", "On pullbacks, evenly spaced"),
    ("levels", "On pullbacks, at support and resistance"),
    ("with_trade", "With the trade, while it is winning"),
];
const AFTER: &[(&str, &str)] = &[
    ("stop", "Stop for today"),
    ("reduce", "Trade smaller"),
    ("continue", "Carry on"),
];

fn amount(path: &str, label: &'static str, max: f64) -> Setting {
    Setting {
        path: path.into(),
        label,
        kind: Kind::Amount {
            min: 0.0,
            max,
            above: false,
            whole: false,
            missing: None,
        },
    }
}

fn missing(mut s: Setting, usual: f64) -> Setting {
    if let Kind::Amount { missing, .. } = &mut s.kind {
        *missing = Some(usual);
    }
    s
}

fn toggle(path: &str, label: &'static str) -> Setting {
    Setting {
        path: path.into(),
        label,
        kind: Kind::Toggle { missing: false },
    }
}

fn choice(
    path: &str,
    label: &'static str,
    all: &'static [(&'static str, &'static str)],
) -> Setting {
    Setting {
        path: path.into(),
        label,
        kind: Kind::Choice(all),
    }
}

pub fn number(all: &Value, s: &Setting) -> Option<f64> {
    let usual = if let Kind::Amount { missing, .. } = s.kind {
        missing
    } else {
        None
    };
    at(all, &s.path).and_then(Value::as_f64).or(usual)
}

pub fn on(all: &Value, s: &Setting) -> bool {
    let v = at(all, &s.path);
    match s.kind {
        Kind::Optional => v.is_some_and(Value::is_number),
        Kind::Toggle { missing } => v.and_then(Value::as_bool).unwrap_or(missing),
        _ => false,
    }
}

pub fn chosen(all: &Value, s: &Setting) -> String {
    let Kind::Choice(list) = s.kind else {
        return String::new();
    };
    let path = if s.path == LAYER_MODE {
        format!("{LAYER_MODE}.mode")
    } else {
        s.path.clone()
    };
    let v = at(all, &path).and_then(Value::as_str).unwrap_or_default();
    list.iter().find(|c| c.0 == v).unwrap_or(&list[0]).0.into()
}

/// The value a choice writes. A way of layering is a whole part of its own.
pub fn choice_value(s: &Setting, key: &str) -> Value {
    match (s.path == LAYER_MODE, key) {
        (false, _) => json!(key),
        (_, "with_trade") => {
            json!({ "mode": "with_trade", "step_r": 1, "max_adds": 2, "require_protected": true })
        }
        (_, "levels") => json!({ "mode": "levels", "min_gap_pips": 10 }),
        _ => json!({ "mode": "pips", "spacing_pips": 20 }),
    }
}

/// Whether changing it changes which other settings there are.
pub fn reshapes(s: &Setting) -> bool {
    s.path == LAYER_MODE || s.kind == Kind::Optional
}

pub fn sections(all: &Value) -> Vec<Section> {
    let inf = f64::INFINITY;
    let mode = |k: &str| format!("{LAYER_MODE}.{k}");
    let way = choice(LAYER_MODE, "How it adds", WAYS);
    let kind = chosen(all, &way);
    let mut layering = vec![toggle("default_rules.layering.enabled", "Layering on"), way];
    if kind == "with_trade" {
        layering.push(Setting {
            path: mode("step_r"),
            label: "Add every (R)",
            kind: Kind::Amount {
                min: 0.0,
                max: 20.0,
                above: true,
                whole: false,
                missing: Some(1.0),
            },
        });
        layering.push(Setting {
            path: mode("max_adds"),
            label: "Most adds",
            kind: Kind::Amount {
                min: 1.0,
                max: 10.0,
                above: false,
                whole: true,
                missing: Some(2.0),
            },
        });
        let keep = Setting {
            path: mode("lock_r"),
            label: "Lock profit on every add",
            kind: Kind::Optional,
        };
        let locked = on(all, &keep);
        layering.push(keep);
        layering.push(if locked {
            amount(&mode("lock_r"), "Keep at least (R, 0 = break-even)", 10.0)
        } else {
            Setting {
                path: mode("require_protected"),
                label: "Only after break-even",
                kind: Kind::Toggle { missing: true },
            }
        });
    } else {
        layering.push(if kind == "levels" {
            missing(
                amount(
                    &mode("min_gap_pips"),
                    "Least gap between layers (pips)",
                    inf,
                ),
                10.0,
            )
        } else {
            missing(amount(&mode("spacing_pips"), "Spacing (pips)", inf), 20.0)
        });
        layering.push(Setting {
            path: "default_rules.layering.count".into(),
            label: "Most layers",
            kind: Kind::Amount {
                min: 0.0,
                max: inf,
                above: false,
                whole: true,
                missing: None,
            },
        });
    }
    vec![
        Section {
            title: "Account limits",
            words: "How much this account may risk at once, and when signals stop for the day. 0 means off.",
            settings: vec![
                amount("account_risk_cap_pct", "Risk cap %", 100.0),
                amount("signal_daily_loss_pct", "Daily loss stop %", 100.0),
                missing(amount("currency_exposure_cap_pct", "Risk on one currency %", 100.0), 0.0),
                missing(amount("account_max_leverage", "Largest total position (times equity)", 500.0), 0.0),
                toggle("allow_hedging", "Allow a buy and a sell of one market at once"),
            ],
        },
        Section {
            title: "Strategy checks",
            words: "Compares each automatic strategy’s live trades with its backtest. When live results fall well below it, the strategy switches to Alert and says why.",
            settings: vec![toggle("drift_monitor.enabled", "Pause strategies that drift from their backtest")],
        },
        Section {
            title: "Auto breakeven",
            words: "Moves the stop to entry, plus the lock, once a trade is this far ahead. Applies to every market without its own rule.",
            settings: vec![
                toggle("default_rules.breakeven.enabled", "Auto breakeven on"),
                amount("default_rules.breakeven.trigger.value", "Move stop to entry after", inf),
                choice("default_rules.breakeven.trigger.unit", "Measured in", UNITS),
                amount("default_rules.breakeven.lock_pips", "Lock in (pips beyond entry)", inf),
            ],
        },
        Section {
            title: "Trailing stop",
            words: "Once started, the stop follows price at this distance, in steps. It only ever tightens.",
            settings: vec![
                toggle("default_rules.trailing.enabled", "Trailing stop on"),
                amount("default_rules.trailing.activate_after.value", "Start trailing after", inf),
                choice("default_rules.trailing.activate_after.unit", "Measured in", UNITS),
                amount("default_rules.trailing.distance_pips", "Distance behind price (pips)", inf),
                amount("default_rules.trailing.step_pips", "Step (pips)", inf),
            ],
        },
        Section {
            title: "Layering",
            words: "Adds more trades to a position, one of two ways. Adding on pullbacks averages into a trade that is going against you. Applies to every market without its own rule.",
            settings: layering,
        },
        Section {
            title: "Close all when in profit",
            words: "Closes every open trade once together they are up this much, after swap and commission. 0 means not used; with both set, whichever comes first.",
            settings: vec![
                toggle("close_in_profit.enabled", "Close all once in profit"),
                missing(amount("close_in_profit.target_cash", "Target (account currency)", inf), 0.0),
                missing(amount("close_in_profit.target_pct", "Target (% of equity)", 100.0), 0.0),
            ],
        },
        Section {
            title: "Daily target",
            words: "Bank the day once it is up this much. It counts open profit, and once reached it holds for the rest of the broker day.",
            settings: vec![
                toggle("daily_target.enabled", "Daily target on"),
                amount("daily_target.target_pct", "Daily target %", 100.0),
                choice("daily_target.mode", "Once the target is reached", AFTER),
                amount("daily_target.reduced_risk_pct", "Risk per automatic trade after the target %", 100.0),
                amount("daily_target.trail_pct", "Trail behind price (% of price)", 50.0),
                amount("daily_target.step_pct", "Step (% of price)", 50.0),
                toggle("daily_target.lock_target", "Lock in the target"),
            ],
        },
    ]
}

/// The changes made on this screen, put over the engine's newest copy when
/// they are saved, so nothing changed elsewhere meanwhile is put back.
#[derive(Debug, Clone, Default)]
pub struct Edits(Vec<(String, Value)>);

impl Edits {
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn set(&mut self, path: &str, v: Value) {
        // A later edit of a whole part replaces the edits inside it.
        let inside = format!("{path}.");
        self.0.retain(|(p, _)| p != path && !p.starts_with(&inside));
        self.0.push((path.into(), v));
    }

    pub fn over(&self, stored: &Value) -> Value {
        let mut made = stored.clone();
        for (path, v) in &self.0 {
            put(&mut made, path, v.clone());
        }
        // An older file without a way of layering is evenly spaced; the engine needs it named.
        let inside = format!("{LAYER_MODE}.");
        if self.0.iter().any(|(p, _)| p.starts_with(&inside))
            && at(&made, LAYER_MODE).is_some_and(|m| text(m, "mode").is_empty())
        {
            put(&mut made, &format!("{LAYER_MODE}.mode"), json!("pips"));
        }
        made
    }

    pub fn problem(&self, all: &Value) -> Option<String> {
        for section in sections(all) {
            for s in &section.settings {
                let Kind::Amount {
                    min,
                    max,
                    above,
                    whole,
                    ..
                } = s.kind
                else {
                    continue;
                };
                let label = format!("{}, {}", section.title, s.label);
                let Some(n) = number(all, s) else {
                    if self.0.iter().any(|(p, _)| *p == s.path) {
                        return Some(format!("{label}: enter a number."));
                    }
                    continue;
                };
                if n < min || n > max || (above && n <= min) {
                    let low = if above {
                        format!("above {min}")
                    } else {
                        format!("from {min}")
                    };
                    let high = if max.is_finite() {
                        format!(" to {max}")
                    } else {
                        String::new()
                    };
                    return Some(format!("{label}: enter a number {low}{high}."));
                }
                if whole && n.fract() != 0.0 {
                    return Some(format!("{label}: enter a whole number."));
                }
            }
        }
        let n = |p: &str| at(all, p).and_then(Value::as_f64).unwrap_or(0.0);
        let is = |p: &str| at(all, p).and_then(Value::as_bool).unwrap_or(false);
        if is("default_rules.trailing.enabled") && n("default_rules.trailing.distance_pips") <= 0.0
        {
            return Some("Trailing distance must be above zero when trailing is on.".into());
        }
        if is("default_rules.layering.enabled") {
            let mode = at(all, LAYER_MODE).cloned().unwrap_or_default();
            if text(&mode, "mode") == "pips" && num(&mode, "spacing_pips") <= 0.0 {
                return Some("Evenly spaced pullbacks need a spacing above 0 pips.".into());
            }
            if at(all, "default_rules.layering.count")
                .is_some_and(|v| v.as_f64().unwrap_or(0.0) < 1.0)
            {
                return Some("Allow at least 1 layer when layering is on.".into());
            }
        }
        if flag(&all["daily_target"], "enabled")
            && (n("daily_target.target_pct") <= 0.0 || n("daily_target.trail_pct") <= 0.0)
        {
            return Some(
                "Daily target and its trailing distance must be above zero when the target is on."
                    .into(),
            );
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_go_over_the_newest_copy() {
        let mut e = Edits::default();
        e.set("default_rules.trailing.enabled", json!(true));
        let next = e.over(&json!({"mode": "changed elsewhere", "default_rules": {"trailing": {"enabled": false, "distance_pips": 5}}}));
        assert_eq!(next["mode"], "changed elsewhere");
        assert_eq!(
            next["default_rules"]["trailing"],
            json!({"enabled": true, "distance_pips": 5})
        );
        assert_eq!(e.problem(&next), None);
        assert!(e
            .problem(&e.over(&json!({})))
            .unwrap()
            .contains("Trailing distance"));
    }

    #[test]
    fn layering_has_the_settings_of_its_way() {
        let mut e = Edits::default();
        let labels = |v: &Value| {
            sections(v)[4]
                .settings
                .iter()
                .map(|s| s.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&json!({}))[2], "Spacing (pips)");
        e.set(&format!("{LAYER_MODE}.spacing_pips"), json!(9));
        assert_eq!(
            at(&e.over(&json!({})), LAYER_MODE).unwrap(),
            &json!({"spacing_pips": 9, "mode": "pips"})
        );
        let way = &sections(&json!({}))[4].settings[1];
        e.set(LAYER_MODE, choice_value(way, "with_trade"));
        let v = e.over(&json!({}));
        assert_eq!(
            labels(&v),
            [
                "Layering on",
                "How it adds",
                "Add every (R)",
                "Most adds",
                "Lock profit on every add",
                "Only after break-even"
            ]
        );
        e.set(&format!("{LAYER_MODE}.max_adds"), json!(1.5));
        assert!(e
            .problem(&e.over(&json!({})))
            .unwrap()
            .contains("whole number"));
        e.set(&format!("{LAYER_MODE}.lock_r"), json!(0));
        assert_eq!(
            labels(&e.over(&json!({})))[5],
            "Keep at least (R, 0 = break-even)"
        );
    }

    #[test]
    fn nothing_is_on_by_itself() {
        for s in sections(&json!({})) {
            assert!(s
                .settings
                .iter()
                .filter(|x| x.kind == Kind::Toggle { missing: false })
                .all(|x| !on(&json!({}), x)));
        }
    }
}
