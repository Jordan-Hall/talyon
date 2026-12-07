//! A GBNF grammar (llama.cpp's grammar format) for exactly one `Rulebook` rule, built from the
//! schema's own serde names. A model run with this grammar can only write JSON that serde reads as a
//! `Rule` (without `id`, `note` and `since_ms`, which the app fills in). The grammar does not make a
//! rule valid: every output still goes through `Rule::validate`, the numbers check and `describe`.
//!
//! `gbnf()` is the strict grammar: a rule and nothing else. `gbnf_or_none()` also allows the word
//! `null`, so a sentence that holds no rule has an answer other than a made-up one.
use crate::rulebook::{Action, Event, Metric, Op, Who, Window, Zone};

fn name<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|j| j.as_str().map(str::to_string))
        .expect("a unit variant serialises to its name")
}

/// Every metric, in schema order. The test lists them again with a `match` that has no wildcard, so
/// a new metric cannot be added without this list (and the grammar) being updated.
pub const METRICS: [Metric; 28] = {
    use Metric::*;
    [
        RiskPct,
        OpenRiskPct,
        Lots,
        OpenTrades,
        OpenTradesSymbol,
        TradesDay,
        TradesDaySymbol,
        LossesDay,
        LossStreak,
        WinStreak,
        DayPnlPct,
        WeekPnlPct,
        DrawdownPct,
        MinutesSinceLoss,
        MinutesSinceLossSymbol,
        RewardRisk,
        HasStop,
        SpreadPips,
        MinutesToNews,
        MinutesToAllNews,
        SessionOpenWait,
        WithTrend,
        AddToLoser,
        OutsideHours,
        StopFurther,
        StopRemoved,
        HoldingOvernight,
        HoldingWeekend,
    ]
};

/// `"a" | "b"` for a set of names, each as a GBNF string literal holding a JSON string.
fn choice(names: &[String]) -> String {
    names
        .iter()
        .map(|n| lit(&format!("\"{n}\"")))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// A GBNF string literal for `text`.
fn lit(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The grammar for one rule object.
pub fn gbnf() -> String {
    build(false)
}

/// The same, or the word `null` for "no rule here".
pub fn gbnf_or_none() -> String {
    build(true)
}

fn build(allow_none: bool) -> String {
    let events = choice(&[Event::Entry, Event::StopChange, Event::Holding].map(name));
    let whos = choice(&[Who::Own, Who::Auto, Who::All].map(name));
    let zones = choice(&[Zone::Fixed, Zone::London, Zone::NewYork].map(name));
    let ops = choice(&[Op::Max, Op::Min, Op::Is].map(name));
    let windows = choice(
        &[
            Window::Trade,
            Window::Day,
            Window::Week,
            Window::Peak,
            Window::Now,
        ]
        .map(name),
    );
    let metrics = choice(&METRICS.map(name));
    let simple_actions =
        choice(&[Action::Refuse, Action::StopForDay, Action::CloseTrades].map(name));
    let pause_key = lit("\"pause_minutes\"");
    let root = if allow_none {
        "root ::= \"null\" | rule"
    } else {
        "root ::= rule"
    };
    let k = |s: &str| lit(&format!("\"{s}\""));
    format!(
        r#"{root}
rule ::= "{{" {when_k} ":" when "," {limit_k} ":" limit "," {action_k} ":" action "}}"
when ::= "{{" {event_k} ":" event "," {who_k} ":" who "," {symbols_k} ":" symbols "," {days_k} ":" days "," {hours_k} ":" ("null" | hours) "}}"
hours ::= "{{" {from_k} ":" uint "," {to_k} ":" uint "," {offset_k} ":" int "," {zone_k} ":" zone "}}"
limit ::= "{{" {metric_k} ":" metric "," {op_k} ":" op "," {value_k} ":" number "," {window_k} ":" window "}}"
action ::= simple-action | "{{" {pause_key} ":" uint "}}"
event ::= {events}
who ::= {whos}
zone ::= {zones}
op ::= {ops}
window ::= {windows}
metric ::= {metrics}
simple-action ::= {simple_actions}
symbols ::= "[]" | "[" symbol ("," symbol){{0,9}} "]"
symbol ::= "\"" [A-Za-z0-9]{{1,12}} "\""
days ::= "[]" | "[" day ("," day){{0,6}} "]"
day ::= [1-7]
uint ::= [0-9] [0-9]? [0-9]? [0-9]?
int ::= "-"? uint
number ::= "-"? [0-9] [0-9]? [0-9]? ("." [0-9] [0-9]? [0-9]?)?
"#,
        when_k = k("when"),
        limit_k = k("limit"),
        action_k = k("action"),
        event_k = k("event"),
        who_k = k("who"),
        symbols_k = k("symbols"),
        days_k = k("days"),
        hours_k = k("hours"),
        from_k = k("from_min"),
        to_k = k("to_min"),
        offset_k = k("utc_offset_min"),
        zone_k = k("zone"),
        metric_k = k("metric"),
        op_k = k("op"),
        value_k = k("value"),
        window_k = k("window"),
    )
}

fn metric_names() -> String {
    METRICS
        .map(name)
        .iter()
        .map(|n| lit(n))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// T6c: the model only picks the row of the metric table a sentence is about. Exactly one metric's serde
/// name (plain text, no JSON) or `none`.
pub fn metric_grammar() -> String {
    format!(
        "root ::= metric | \"none\"\nmetric ::= {}\n",
        metric_names()
    )
}

/// The same for a ranked "Did you mean A, B or C?" list: three metric names separated by commas, best first,
/// or `none` alone.
pub fn metric_grammar_ranked() -> String {
    format!(
        "root ::= \"none\" | metric \",\" metric \",\" metric\nmetric ::= {}\n",
        metric_names()
    )
}

// ---- Labels: how a labelled case (`"expect"` in the cases files) is turned into a rule and compared ----

use crate::rulebook::{Hours, Limit, Rule, When};
use serde_json::Value;

/// The rule a full label stands for. Absent keys mean the plain default: who "all", no markets, every
/// day, no hours, action "refuse". `window`, `op` and `event` follow from the metric.
pub fn label_rule(expect: &Value) -> Result<Rule, String> {
    let metric: Metric =
        serde_json::from_value(expect["metric"].clone()).map_err(|e| format!("metric: {e}"))?;
    let value = expect["value"].as_f64().ok_or("no value")?;
    let who: Who = match expect.get("who") {
        Some(w) => serde_json::from_value(w.clone()).map_err(|e| format!("who: {e}"))?,
        None => Who::All,
    };
    let symbols: Vec<String> = match expect.get("symbols") {
        Some(s) => serde_json::from_value(s.clone()).map_err(|e| format!("symbols: {e}"))?,
        None => vec![],
    };
    let days: Vec<u8> = match expect.get("days") {
        Some(s) => serde_json::from_value(s.clone()).map_err(|e| format!("days: {e}"))?,
        None => vec![],
    };
    let zone: Zone = match expect.get("zone") {
        Some(z) => serde_json::from_value(z.clone()).map_err(|e| format!("zone: {e}"))?,
        None => Zone::Fixed,
    };
    let hours = if expect.get("from_min").is_some() || expect.get("to_min").is_some() {
        Some(Hours {
            from_min: expect.get("from_min").and_then(Value::as_u64).unwrap_or(0) as u32,
            to_min: expect.get("to_min").and_then(Value::as_u64).unwrap_or(0) as u32,
            utc_offset_min: expect
                .get("utc_offset_min")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32,
            zone,
        })
    } else {
        None
    };
    let action: Action = match expect.get("action") {
        Some(a) => serde_json::from_value(a.clone()).map_err(|e| format!("action: {e}"))?,
        None => Action::Refuse,
    };
    Ok(Rule {
        id: String::new(),
        note: String::new(),
        when: When {
            event: metric.event(),
            who,
            symbols,
            days,
            hours,
        },
        limit: Limit {
            metric,
            op: metric.op(),
            value,
            window: crate::rules_english::window_for(metric),
        },
        action,
        since_ms: 0,
        then: vec![],
    })
}

/// A rule reduced to what it means: no id, note or time of change; markets upper-case; days sorted; the
/// window the metric always has; and the fixed offset only where the zone is fixed (London and New York
/// follow their own clocks).
pub fn canonical(rule: &Rule) -> Rule {
    let mut r = rule.clone();
    r.id.clear();
    r.note.clear();
    r.since_ms = 0;
    r.when.symbols = r
        .when
        .symbols
        .iter()
        .map(|s| s.trim().to_ascii_uppercase())
        .collect();
    r.when.days.sort_unstable();
    r.when.days.dedup();
    r.limit.window = crate::rules_english::window_for(r.limit.metric);
    if let Some(h) = r.when.hours.as_mut() {
        if h.zone != Zone::Fixed {
            h.utc_offset_min = 0;
        }
    }
    r
}

/// Whether [rule] is exactly the rule a full label (`label_rule`) stands for.
pub fn matches_full(rule: &Rule, expect: &Value) -> Result<bool, String> {
    Ok(canonical(rule) == canonical(&label_rule(expect)?))
}

/// Whether [rule] agrees with every key a partial label gives (the older cases file labels only what the
/// sentence says: metric and value always, the rest when present).
pub fn matches_partial(rule: &Rule, e: &Value) -> bool {
    let rule = canonical(rule);
    let is = |key: &str, got: Value| e.get(key).map_or(true, |w| *w == got);
    let h = rule.when.hours;
    is("metric", serde_json::to_value(rule.limit.metric).unwrap())
        && e["value"]
            .as_f64()
            .map_or(false, |w| (rule.limit.value - w).abs() < 1e-9)
        && is("who", serde_json::to_value(rule.when.who).unwrap())
        && is("symbols", serde_json::to_value(&rule.when.symbols).unwrap())
        && is("days", serde_json::to_value(&rule.when.days).unwrap())
        && is("action", serde_json::to_value(rule.action).unwrap())
        && e.get("from_min")
            .map_or(true, |w| h.map(|h| h.from_min as i64) == w.as_i64())
        && e.get("to_min")
            .map_or(true, |w| h.map(|h| h.to_min as i64) == w.as_i64())
        && e.get("zone").map_or(true, |w| {
            h.map(|h| serde_json::to_value(h.zone).unwrap()).as_ref() == Some(w)
        })
        && e.get("utc_offset_min").map_or(true, |w| {
            h.map_or(false, |h| {
                h.zone != Zone::Fixed || Some(h.utc_offset_min as i64) == w.as_i64()
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No wildcard: adding a metric stops this compiling until `METRICS` has it too.
    fn is_listed(m: Metric) -> bool {
        use Metric::*;
        match m {
            RiskPct
            | OpenRiskPct
            | Lots
            | OpenTrades
            | OpenTradesSymbol
            | TradesDay
            | TradesDaySymbol
            | LossesDay
            | LossStreak
            | WinStreak
            | DayPnlPct
            | WeekPnlPct
            | DrawdownPct
            | MinutesSinceLoss
            | MinutesSinceLossSymbol
            | RewardRisk
            | HasStop
            | SpreadPips
            | MinutesToNews
            | MinutesToAllNews
            | SessionOpenWait
            | WithTrend
            | AddToLoser
            | OutsideHours
            | StopFurther
            | StopRemoved
            | HoldingOvernight
            | HoldingWeekend => METRICS.contains(&m),
        }
    }

    #[test]
    fn the_grammar_names_every_metric_and_every_enum_value() {
        let g = gbnf();
        for m in METRICS {
            assert!(is_listed(m));
            assert!(
                g.contains(&format!("\\\"{}\\\"", name(m))),
                "metric {m:?} is not in the grammar"
            );
        }
        let mut names: Vec<String> = vec![];
        names.extend([Event::Entry, Event::StopChange, Event::Holding].map(name));
        names.extend([Who::Own, Who::Auto, Who::All].map(name));
        names.extend([Zone::Fixed, Zone::London, Zone::NewYork].map(name));
        names.extend([Op::Max, Op::Min, Op::Is].map(name));
        names.extend(
            [
                Window::Trade,
                Window::Day,
                Window::Week,
                Window::Peak,
                Window::Now,
            ]
            .map(name),
        );
        names.extend([Action::Refuse, Action::StopForDay, Action::CloseTrades].map(name));
        for n in names {
            assert!(
                g.contains(&format!("\\\"{n}\\\"")),
                "{n} is not in the grammar"
            );
        }
        assert!(!gbnf().contains("\"null\" | rule"));
        assert!(gbnf_or_none().contains("root ::= \"null\" | rule"));
    }

    #[test]
    fn the_metric_grammars_name_every_metric_and_none() {
        for g in [metric_grammar(), metric_grammar_ranked()] {
            assert!(g.contains("\"none\""));
            for m in METRICS {
                assert!(g.contains(&format!("\"{}\"", name(m))), "{m:?} missing");
            }
        }
        assert!(metric_grammar().starts_with("root ::= metric | \"none\""));
        assert!(metric_grammar_ranked().contains("metric \",\" metric \",\" metric"));
    }

    /// Every key and every name a real rule uses must be a literal of the grammar, so the grammar
    /// cannot drift from the serde schema. (Not a full parser: the shapes are checked by reading.)
    fn tokens_of(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    out.push(k.clone());
                    tokens_of(x, out);
                }
            }
            Value::Array(a) => {
                for x in a {
                    tokens_of(x, out);
                }
            }
            Value::String(s) => out.push(s.clone()),
            _ => {}
        }
    }

    #[test]
    fn real_rules_use_only_grammar_tokens() {
        let g = gbnf();
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("rules_english_cases.json")).unwrap();
        let mut checked = 0;
        for case in cases.iter().filter(|c| !c["expect"].is_null()) {
            let say = case["say"].as_str().unwrap();
            let got = crate::rules_english::read_book(say);
            let Some(r) = got.rules.first() else { continue };
            let mut rule: Rule = r.rule.clone();
            rule.id.clear();
            rule.note.clear();
            rule.since_ms = 0;
            let mut json = serde_json::to_value(&rule).unwrap();
            let obj = json.as_object_mut().unwrap();
            for k in ["id", "note", "since_ms"] {
                obj.remove(k);
            }
            let mut toks = vec![];
            tokens_of(&json, &mut toks);
            for t in toks {
                if t.chars().all(|c| c.is_ascii_alphanumeric())
                    && t.chars().any(|c| c.is_ascii_uppercase())
                {
                    continue;
                } // a market name
                assert!(
                    g.contains(&format!("\\\"{t}\\\"")),
                    "{t:?} (from {say:?}) is not a grammar literal"
                );
            }
            // The rule round-trips from exactly the JSON the grammar describes.
            let back: Rule = serde_json::from_value(json).unwrap();
            assert_eq!(back, rule);
            checked += 1;
        }
        assert!(checked > 100, "only {checked} rules checked");
    }

    /// The 80 harder sentences: the keyword reader must leave every one unread, every label must be a
    /// rule that passes the checks (or "none"), and the labels must be well formed.
    #[test]
    fn the_model_cases_are_unread_by_the_reader_and_labelled_with_valid_rules() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("rules_model_cases.json"))
            .expect("the cases file is JSON");
        assert_eq!(cases.len(), 80);
        let nones = cases.iter().filter(|c| c["expect"].is_null()).count();
        assert!((14..=18).contains(&nones), "{nones} none cases");
        let mut seen = std::collections::HashSet::new();
        let mut bad: Vec<String> = vec![];
        for c in &cases {
            let say = c["say"].as_str().expect("every case has a say");
            if !seen.insert(say.to_string()) {
                bad.push(format!("{say:?}: listed twice"));
            }
            let got = crate::rules_english::read_book(say);
            if !got.rules.is_empty() {
                bad.push(format!(
                    "{say:?}: the reader READS it as {:?}",
                    got.rules.iter().map(|r| &r.text).collect::<Vec<_>>()
                ));
            }
            if c["expect"].is_null() {
                continue;
            }
            match label_rule(&c["expect"]) {
                Err(e) => bad.push(format!("{say:?}: bad label: {e}")),
                Ok(rule) => {
                    if let Err(e) = rule.validate() {
                        bad.push(format!("{say:?}: label fails validate: {e}"));
                    }
                    if !crate::rules_english::numbers_come_from(say, &rule) {
                        bad.push(format!(
                            "{say:?}: label has a number that is not in the sentence"
                        ));
                    }
                }
            }
        }
        // Every line says FAILED so test_on_server.sh's output filter keeps it.
        let lines: Vec<String> = bad.iter().map(|b| format!("FAILED {b}")).collect();
        assert!(
            bad.is_empty(),
            "{} problems:\n{}",
            bad.len(),
            lines.join("\n")
        );
    }

    #[test]
    fn the_reader_labels_match_what_the_reader_reads_under_the_partial_rule() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("rules_english_cases.json")).unwrap();
        for c in cases.iter().filter(|c| !c["expect"].is_null()) {
            let say = c["say"].as_str().unwrap();
            let r = &crate::rules_english::read_book(say).rules[0].rule;
            assert!(matches_partial(r, &c["expect"]), "{say:?}");
        }
    }
}
