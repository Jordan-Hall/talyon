//! The adviser with no language model: figures come from the app or from labelled boxes the trader
//! fills in, code decides, and the answer is a fixed sentence. A typed question only ever opens the
//! boxes; what code read for certain is filled in for the trader to check, and nothing is decided
//! until they send it.

use super::{Decision, Form, Verdict, decide, done, missing, numbers_in, read_plain};
use crate::rulebook::{self, Event, Facts, Metric, Rule};
use serde::Serialize;

/// One labelled box. Every app shows the same ones.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    /// "money" is the account's own currency: the app shows its sign.
    pub unit: &'static str,
    /// Nothing is answered while this one is empty.
    pub needed: bool,
    /// Where an app that knows it takes it from, or "" when only the trader can say.
    pub from_app: &'static str,
}
const fn f(
    key: &'static str,
    label: &'static str,
    unit: &'static str,
    needed: bool,
    from_app: &'static str,
) -> Field {
    Field {
        key,
        label,
        unit,
        needed,
        from_app,
    }
}

pub const SIZE: [Field; 10] = [
    f(
        "equity",
        "Money in the account",
        "money",
        true,
        "account equity",
    ),
    f(
        "risk_pct",
        "Most to risk on this trade",
        "%",
        true,
        "saved risk per trade",
    ),
    f(
        "stop_pips",
        "Distance to the stop",
        "pips",
        true,
        "order ticket",
    ),
    f(
        "pip_value",
        "One lot makes or loses, per pip",
        "money",
        true,
        "broker's terms for the market",
    ),
    f(
        "spread_pips",
        "Spread to count on top",
        "pips",
        false,
        "live quote",
    ),
    f(
        "commission",
        "Commission per lot, in and out",
        "money",
        false,
        "broker's terms",
    ),
    f(
        "rate",
        "Exchange rate to your account money",
        "",
        false,
        "live quote",
    ),
    f("step", "Lot step", "lots", false, "broker's terms"),
    f("min_lots", "Smallest size", "lots", false, "broker's terms"),
    f(
        "max_lots",
        "Your largest size",
        "lots",
        false,
        "saved rules",
    ),
];
pub const ROOM: [Field; 7] = [
    f(
        "start",
        "Starting balance",
        "money",
        true,
        "funded-account settings",
    ),
    f(
        "total_pct",
        "Overall loss limit, of the starting balance",
        "%",
        true,
        "funded-account settings",
    ),
    f(
        "day_pct",
        "Daily loss limit, of today's opening",
        "%",
        true,
        "funded-account settings",
    ),
    f(
        "peak",
        "Highest balance so far",
        "money",
        true,
        "account history",
    ),
    f(
        "day_open",
        "Opened today with",
        "money",
        true,
        "account history",
    ),
    f("equity", "Equity now", "money", true, "account equity"),
    f(
        "open_loss",
        "Open trades can still lose",
        "money",
        false,
        "open trades and their stops",
    ),
];
pub const SWAP: [Field; 4] = [
    f("lots", "Size", "lots", true, "open trade"),
    f(
        "long_rate",
        "Swap for long trades, per lot a night",
        "money",
        true,
        "broker's terms",
    ),
    f(
        "short_rate",
        "Swap for short trades, per lot a night",
        "money",
        true,
        "broker's terms",
    ),
    f("days", "Days held", "days", true, "open trade"),
];
pub const STOP_OUT: [Field; 6] = [
    f("balance", "Balance", "money", true, "account"),
    f("lots", "Size", "lots", true, "open trade or ticket"),
    f("price", "Opening price", "", true, "open trade or ticket"),
    f("contract", "One lot holds", "units", true, "broker's terms"),
    f("leverage", "Leverage, 1 to", "", true, "account"),
    f(
        "level_pct",
        "Broker closes at, of margin",
        "%",
        true,
        "account",
    ),
];
pub const PRICE_CHECK: [Field; 5] = [
    f("age", "Age of the price", "seconds", true, "quote age"),
    f(
        "max_age",
        "Oldest price you allow",
        "seconds",
        true,
        "saved rules",
    ),
    f("feed_a", "Price on one feed", "", false, "live quote"),
    f("feed_b", "Price on the other", "", false, "second feed"),
    f(
        "max_diff_pct",
        "Most they may differ",
        "%",
        false,
        "saved rules",
    ),
];
pub const PARTIAL: [Field; 2] = [
    f("entry", "Entry price", "", true, "closed trade"),
    f("stop", "First stop price", "", true, "closed trade"),
];

/// The boxes for a kind of question. `side`, `day` and `parts` are asked beside them: long or short
/// for "swap" and "partial", the day opened for "swap", each part's share and price for "partial".
/// "rules" has none: it reads the saved rules.
pub fn boxes(kind: &str) -> &'static [Field] {
    match kind {
        "size" => &SIZE,
        "room" => &ROOM,
        "swap" => &SWAP,
        "stop_out" => &STOP_OUT,
        "price_check" => &PRICE_CHECK,
        "partial" => &PARTIAL,
        _ => &[],
    }
}

/// The boxes still to fill before anything is answered.
pub fn empty_boxes(form: &Form) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = boxes(&form.kind)
        .iter()
        .filter(|b| {
            b.needed
                && !form
                    .n
                    .get(b.key)
                    .copied()
                    .flatten()
                    .is_some_and(f64::is_finite)
        })
        .map(|b| b.key)
        .collect();
    let k = form.kind.as_str();
    if matches!(k, "swap" | "partial") && !matches!(form.side.as_deref(), Some("buy" | "sell")) {
        out.push("side");
    }
    if k == "swap" && form.day.as_deref().is_none_or(str::is_empty) {
        out.push("day");
    }
    if k == "partial" && form.parts.is_empty() {
        out.push("parts");
    }
    // Two feeds are compared only together: with one of the three, all three are needed.
    if k == "price_check" {
        let two = ["feed_a", "feed_b", "max_diff_pct"];
        let has = |b: &str| form.n.get(b).copied().flatten().is_some();
        if two.iter().any(|b| has(b)) {
            out.extend(two.into_iter().filter(|b| !has(b)));
        }
    }
    out
}

/// The answer from app figures and boxes. No model, and no guess: an empty needed box is asked for.
pub fn answer_boxes(form: &Form, held: Option<&str>) -> Decision {
    let mut d = in_boxes(form, held);
    // The sums are in the account's own money, whatever it is.
    if let Some(c) = form
        .currency
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != "$" && *c != "USD")
    {
        let sign = if c.chars().all(char::is_alphabetic) {
            format!("{c} ")
        } else {
            c.to_string()
        };
        d.sentence = d.sentence.replace('$', &sign);
    }
    d
}

fn in_boxes(form: &Form, held: Option<&str>) -> Decision {
    let mut form = form.clone();
    form.settle();
    form.unsure.clear();
    form.check.clear();
    let empty = empty_boxes(&form);
    let q = held.map(|h| crate::ask::Question {
        held: Some(h.to_string()),
        ..Default::default()
    });
    let d = decide(&form, q.as_ref().map(|q| (q, [].as_slice())));
    // A price that is already too old is refused whatever else is empty.
    if empty.is_empty() || d.verdict == Verdict::Block {
        return d;
    }
    let named = |k: &str| match k {
        "side" => "whether you are long or short".to_string(),
        "day" => "the day it was opened".into(),
        "parts" => "the size and price of each part you closed".into(),
        _ => boxes(&form.kind)
            .iter()
            .find(|b| b.key == k)
            .map_or(k.to_string(), |b| b.label.to_lowercase()),
    };
    Decision {
        sentence: format!(
            "Fill in {} first.",
            super::list(&empty.iter().map(|k| named(k)).collect::<Vec<_>>())
        ),
        ..missing(d.kind, empty.iter().map(|k| named(k)).collect())
    }
}

/// What a typed or spoken question opens: the boxes of its kind, filled in only when code placed
/// every figure for certain. `None` opens the list of kinds with nothing filled in. It is a draft
/// for the trader to check; it is never decided on by itself.
pub fn prefill(text: &str) -> Option<Form> {
    let mut form = read_plain(text)?;
    form.keep_only_numbers_in(text);
    let sure = form.unsure.is_empty() && form.check.is_empty();
    form.typed = false;
    sure.then_some(form)
}

/// One of their rules stops every new trade now, in its own words.
pub fn blocked_by_rule(why: &str) -> Decision {
    done(
        Verdict::Block,
        "rules",
        &[],
        format!(
            "No, one of your own rules stops it: {}",
            why.trim_start_matches("non-negotiable: ")
        ),
    )
}

/// The person's saved rules against a trade, from the engine's own facts. [`rulebook::check`] lets
/// an unknown figure pass, which is right when an order is about to be checked again. An adviser
/// must not say "allowed" on it: `unknown` names what the app could not read, and a rule that needs
/// it is answered with "I don't know", unless another rule is broken already.
pub fn saved_rules(rules: &[Rule], facts: &Facts, unknown: &[Metric]) -> Decision {
    let here: Vec<&Rule> = rules
        .iter()
        .filter(|r| rulebook::applies(r, Event::Entry, facts))
        .collect();
    // These are None in the facts when they are not known. A loss or news that is None did not happen.
    let not_read = |r: &Rule| {
        unknown.contains(&r.limit.metric)
            || matches!(
                r.limit.metric,
                Metric::SpreadPips | Metric::RiskPct | Metric::RewardRisk | Metric::WithTrend
            ) && rulebook::measure(r, facts).is_none()
    };
    let (lost, known): (Vec<&Rule>, Vec<&Rule>) = here.into_iter().partition(|r| not_read(r));
    let known: Vec<Rule> = known.into_iter().cloned().collect();
    if let Err(no) = rulebook::check(&known, Event::Entry, facts) {
        let why = no
            .message
            .trim_start_matches("non-negotiable: ")
            .to_string();
        let mut d = done(
            Verdict::Block,
            "rules",
            &[],
            format!("No, one of your own rules stops it: {why}"),
        );
        for (i, x) in numbers_in(&why).into_iter().enumerate() {
            d.numbers.insert(format!("said_{i}"), x);
        }
        return d;
    }
    if !lost.is_empty() {
        let what: Vec<String> = lost
            .iter()
            .map(|r| rulebook::describe(r).trim_end_matches('.').to_string())
            .collect();
        return Decision {
            sentence: format!("I can't say yet. I couldn't check: {}.", what.join("; ")),
            ..missing("rules", what)
        };
    }
    if rules.is_empty() {
        return done(
            Verdict::NotCoded,
            "rules",
            &[],
            "You have no saved rules. Add them and I can check a trade against them.".into(),
        );
    }
    done(
        Verdict::Allow,
        "rules",
        &[],
        "This keeps to every rule you saved. Whether it is a good trade is a different question."
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rulebook::{Action, Limit, When, Who, Window};

    fn form(v: serde_json::Value) -> Form {
        serde_json::from_value(v).unwrap()
    }
    #[test]
    fn a_size_over_the_largest_is_refused_and_never_becomes_the_largest() {
        // The stop typed as 0.01 pips in place of 100.
        let d = answer_boxes(
            &form(
                serde_json::json!({ "kind": "size", "currency": "GBP", "n": { "equity": 5000, "risk_pct": 1, "stop_pips": 0.01, "pip_value": 8, "max_lots": 50, "step": 0.01 } }),
            ),
            None,
        );
        assert_eq!((d.verdict, d.numbers["lots"]), (Verdict::Block, 0.0));
        assert!(
            d.sentence
                .contains("the largest size here is 50 lots. No size is given"),
            "{}",
            d.sentence
        );
        // At the largest it is still given.
        let d = answer_boxes(
            &form(
                serde_json::json!({ "kind": "size", "n": { "equity": 5000, "risk_pct": 1, "stop_pips": 10, "pip_value": 5, "max_lots": 1 } }),
            ),
            None,
        );
        assert_eq!((d.verdict, d.numbers["lots"]), (Verdict::Allow, 1.0));
    }

    fn rule(metric: Metric, value: f64) -> Rule {
        Rule {
            id: String::new(),
            note: String::new(),
            when: When {
                event: Event::Entry,
                who: Who::All,
                symbols: vec![],
                days: vec![],
                hours: None,
            },
            limit: Limit {
                metric,
                op: metric.op(),
                value,
                window: Window::Now,
            },
            action: Action::Refuse,
            since_ms: 0,
            then: vec![],
        }
    }

    #[test]
    fn every_needed_box_left_empty_is_asked_for_and_never_answered() {
        let full = [
            serde_json::json!({"kind": "size", "n": {"equity": 5000, "risk_pct": 1, "stop_pips": 20, "pip_value": 10}}),
            serde_json::json!({"kind": "room", "n": {"start": 10000, "total_pct": 10, "day_pct": 5, "peak": 10000, "day_open": 10000, "equity": 10200}}),
            serde_json::json!({"kind": "swap", "side": "buy", "day": "tuesday", "n": {"lots": 2.8, "long_rate": -9.29, "short_rate": -0.9, "days": 6}}),
            serde_json::json!({"kind": "stop_out", "n": {"balance": 5310, "lots": 0.53, "price": 2060, "contract": 100, "leverage": 100, "level_pct": 20}}),
            serde_json::json!({"kind": "price_check", "n": {"age": 2, "max_age": 5, "feed_a": 80, "feed_b": 80.02, "max_diff_pct": 0.1}}),
            serde_json::json!({"kind": "partial", "side": "buy", "parts": [{"pct": 50, "price": 1.3}, {"price": 1.4}], "n": {"entry": 1.2, "stop": 1.1}}),
        ];
        for v in full {
            let whole = form(v.clone());
            assert_eq!(answer_boxes(&whole, None).verdict, Verdict::Allow, "{v}");
            for b in boxes(&whole.kind).iter().filter(|b| b.needed) {
                let mut one = whole.clone();
                one.n.insert(b.key.into(), None);
                let d = answer_boxes(&one, None);
                assert_eq!(
                    d.verdict,
                    Verdict::Missing,
                    "{} without {}",
                    whole.kind,
                    b.key
                );
                assert!(
                    d.numbers.is_empty() && d.sentence.starts_with("Fill in "),
                    "{}",
                    d.sentence
                );
            }
            for k in ["side", "day", "parts"] {
                let mut one = v.clone();
                if one.as_object_mut().unwrap().remove(k).is_some() {
                    assert_eq!(
                        answer_boxes(&form(one), None).verdict,
                        Verdict::Missing,
                        "{} without {k}",
                        whole.kind
                    );
                }
            }
        }
    }

    #[test]
    fn money_is_shown_in_the_accounts_own_currency() {
        let say = |c: serde_json::Value| {
            answer_boxes(&form(serde_json::json!({"kind": "size", "currency": c, "n": {"equity": 5000, "risk_pct": 1, "stop_pips": 20, "pip_value": 10}})), None).sentence
        };
        assert!(say("£".into()).contains("risks £50.00") && !say("£".into()).contains('$'));
        assert!(say("EUR".into()).contains("risks EUR 50.00"));
        assert!(say(serde_json::Value::Null).contains("risks $50.00"));
    }

    #[test]
    fn one_feed_alone_is_not_a_comparison_and_an_old_price_is_refused_at_once() {
        let d = answer_boxes(
            &form(
                serde_json::json!({"kind": "price_check", "n": {"age": 2, "max_age": 5, "feed_a": 80}}),
            ),
            None,
        );
        assert_eq!(d.verdict, Verdict::Missing);
        let d = answer_boxes(
            &form(
                serde_json::json!({"kind": "price_check", "n": {"age": 9, "max_age": 5, "feed_a": 80}}),
            ),
            None,
        );
        assert_eq!(d.verdict, Verdict::Block);
    }

    #[test]
    fn a_reason_to_hold_back_comes_before_a_size() {
        let d = answer_boxes(
            &form(
                serde_json::json!({"kind": "size", "n": {"equity": 5000, "risk_pct": 1, "stop_pips": 20, "pip_value": 10}}),
            ),
            Some("Big news is close."),
        );
        assert_eq!(d.verdict, Verdict::Block);
        assert!(
            d.sentence
                .starts_with("Don't open a trade now. Big news is close.")
        );
    }

    #[test]
    fn boxes_are_filled_in_only_when_code_is_certain() {
        let f = prefill("I've got $5,000 in my account. I risk 1% a trade. Stop is 20 pips. One lot is $10 a pip. How many lots?").unwrap();
        assert_eq!(
            (f.kind.as_str(), f.n["equity"], empty_boxes(&f)),
            ("size", Some(5000.0), vec![])
        );
        for t in [
            "Max 3 trades a day. I've had 2. Can I trade?",
            "on top of that the thread takes two point three pits i keep risk to three percent",
            "how much can I lose today",
            "Stop 20 pips and 2.3 more, 1% risk, $900 account, $10 a pip a lot. Lots?",
        ] {
            assert!(prefill(t).is_none(), "{t}");
        }
    }

    #[test]
    fn a_saved_rule_that_could_not_be_checked_is_never_called_kept() {
        let day = rule(Metric::DayPnlPct, -3.0);
        let spread = rule(Metric::SpreadPips, 2.0);
        let count = rule(Metric::TradesDay, 3.0);
        let known = Facts {
            own: true,
            has_stop: true,
            spread_pips: Some(1.0),
            trades_day: 1,
            day_pnl_pct: -1.0,
            ..Facts::default()
        };
        let all = [day.clone(), spread.clone(), count.clone()];
        assert_eq!(saved_rules(&all, &known, &[]).verdict, Verdict::Allow);
        // The start of the day was never seen: the engine reads that as no loss.
        assert_eq!(
            rulebook::check(
                &all,
                Event::Entry,
                &Facts {
                    day_pnl_pct: 0.0,
                    ..known.clone()
                }
            ),
            Ok(())
        );
        assert_eq!(
            saved_rules(
                &all,
                &Facts {
                    day_pnl_pct: 0.0,
                    ..known.clone()
                },
                &[Metric::DayPnlPct]
            )
            .verdict,
            Verdict::Missing
        );
        assert_eq!(
            saved_rules(
                &all,
                &Facts {
                    spread_pips: None,
                    ..known.clone()
                },
                &[]
            )
            .verdict,
            Verdict::Missing
        );
        // A broken rule stops it even so.
        assert_eq!(
            saved_rules(
                &all,
                &Facts {
                    spread_pips: None,
                    trades_day: 3,
                    ..known.clone()
                },
                &[]
            )
            .verdict,
            Verdict::Block
        );
        assert_eq!(saved_rules(&[], &known, &[]).verdict, Verdict::NotCoded);
    }
}
