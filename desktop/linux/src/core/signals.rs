//! A channel's calls in plain English.

use serde_json::{json, Value};

use super::json::{flag, flag_or, int, list, num, num_opt, text};
use super::markets::friendly;
use super::money::plain;

fn numbers(v: &Value, key: &str) -> Vec<f64> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .collect()
}

fn all(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

pub fn kind(s: &Value) -> &'static str {
    match (text(s, "kind").as_str(), text(&s["call"], "side").as_str()) {
        ("call", "sell") => "▼ Sell",
        ("call", "buy") => "▲ Buy",
        ("call", _) => "New trade",
        ("cancel", _) => "Cancel",
        ("status", _) => "Status",
        _ => "Update",
    }
}

fn call(c: &Value) -> Vec<String> {
    let entries = numbers(c, "entries");
    let entry = if flag(c, "market") || entries.is_empty() {
        "now, at the market price".into()
    } else if flag(c, "entry_is_range") && entries.len() >= 2 {
        let (low, high) = entries
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), e| (l.min(*e), h.max(*e)));
        format!("between {} and {}", plain(low), plain(high))
    } else {
        format!(
            "at {}",
            all(&entries.iter().map(|e| plain(*e)).collect::<Vec<_>>())
        )
    };
    let market = friendly(&text(c, "symbol"));
    let mut said = vec![match text(c, "side").as_str() {
        "buy" => format!("Buy {market} {entry}."),
        "sell" => format!("Sell {market} {entry}."),
        _ => format!("A trade in {market} {entry}. The channel did not say buy or sell."),
    }];
    said.push(
        match (num_opt(c, "stop"), num_opt(c, "stop_distance_pips")) {
            (Some(s), _) => format!("Stop {}.", plain(s)),
            (_, Some(p)) => format!("Stop {} pips from the entry.", plain(p)),
            _ => "No stop given.".into(),
        },
    );
    if let Some(h) = num_opt(c, "hard_stop") {
        said.push(format!("Emergency stop {}.", plain(h)));
    }
    let targets: Vec<String> = numbers(c, "targets").into_iter().map(plain).collect();
    said.push(if targets.is_empty() {
        "No target given.".into()
    } else {
        format!(
            "Target{} {}.",
            if targets.len() > 1 { "s" } else { "" },
            all(&targets)
        )
    });
    let size = num_opt(c, "size_multiple").unwrap_or(1.0);
    if size > 0.0 && (size - 1.0).abs() > 1e-9 {
        said.push(if size == 0.5 {
            "Use half your usual size.".into()
        } else {
            format!("Use {} times your usual size.", plain(size))
        });
    }
    said
}

fn action(a: &Value) -> String {
    let n = |k: &str| plain(num(a, k));
    match text(a, "type").as_str() {
        "set_stop" => format!("Move the stop to {}.", n("price")),
        "stop_pips" => format!("Put the stop {} pips from the entry.", n("pips")),
        "stop_to_target" => format!("Move the stop to target {}.", n("target")),
        "breakeven" => "Move the stop to the entry price (breakeven).".into(),
        "close_at" => format!("Close the trade at {:02}:{:02} UK time.", int(a, "hour"), int(a, "minute")),
        "trail" => format!("Trail the stop {} pips behind the price.", n("pips")),
        "set_targets" => {
            let t: Vec<String> = numbers(a, "targets").into_iter().map(plain).collect();
            format!("Change the target{} to {}.", if t.len() > 1 { "s" } else { "" }, all(&t))
        }
        "partial_close" => format!("Close {}% of the trade.", (num(a, "fraction") * 100.0).round()),
        "close_all" => "Close the whole trade now.".into(),
        "cancel" | "cancel_pending" => "Cancel any orders that have not filled.".into(),
        "cancel_at_candle_close" => format!("Cancel any orders that have not filled when the current {}-minute candle closes.", n("minutes")),
        "entry_missed" => "The entry was missed. Orders that have not filled are cancelled; anything that filled keeps running.".into(),
        "target_hit" => format!("Target {} was hit.", n("target")),
        "stop_on_close" => format!("The stop only counts if a {}-minute candle closes beyond {}.", n("minutes"), n("level")),
        _ => "Another update from the channel. Read their message below.".into(),
    }
}

pub fn lines(s: &Value) -> Vec<String> {
    let actions: Vec<String> = list(s, "actions").into_iter().map(action).collect();
    let or = |usual: &str| {
        if actions.is_empty() {
            vec![usual.to_string()]
        } else {
            actions.clone()
        }
    };
    match text(s, "kind").as_str() {
        "call" if s["call"].is_object() => {
            let mut said = call(&s["call"]);
            if flag(s, "repeat") {
                said.push("Same levels as the channel’s last call.".into());
            }
            said
        }
        "call" => vec!["A new trade. Read the channel’s message below.".into()],
        "management" => or("An update to a trade. Read the channel’s message below."),
        "cancel" => or("Cancel any orders that have not filled."),
        "status" => vec!["A status update from the trading desk.".into()],
        _ => vec!["An update from the channel. Read their message below.".into()],
    }
}

pub const MODES: [(&str, &str); 3] = [("off", "Off"), ("notify", "Ask me"), ("auto", "Auto")];

fn channel(settings: &mut Value, id: i64) -> Option<&mut Value> {
    settings
        .get_mut("signal_channels")?
        .as_array_mut()?
        .iter_mut()
        .find(|c| int(c, "id") == id)
}

pub fn set_mode(settings: &mut Value, id: i64, mode: &str) -> bool {
    channel(settings, id)
        .map(|c| c["mode"] = json!(mode))
        .is_some()
}

/// Saves the trading rules of one channel over the newest settings. Its mode
/// is left as it is there: it may have been turned off meanwhile.
pub fn save_channel(settings: &mut Value, edited: &Value) -> bool {
    let Some(c) = channel(settings, int(edited, "id")) else {
        return false;
    };
    let mode = c["mode"].clone();
    *c = edited.clone();
    c["mode"] = mode;
    true
}

/// The brand's setup over the member's own. Its mode is kept; a new one starts off.
pub fn use_setup(settings: &mut Value, brand: &Value) {
    let id = int(brand, "id");
    let has = channel(settings, id).map(|c| c.clone());
    let mut next = has.clone().unwrap_or_else(|| json!({}));
    for (k, v) in brand["setup"].as_object().into_iter().flatten() {
        next[k] = v.clone();
    }
    next["id"] = json!(id);
    next["name"] = json!(text(brand, "name"));
    next["mode"] = has.as_ref().map_or(json!("off"), |c| c["mode"].clone());
    match channel(settings, id) {
        Some(c) => *c = next,
        None => match settings
            .get_mut("signal_channels")
            .and_then(Value::as_array_mut)
        {
            Some(l) => l.push(next),
            None => settings["signal_channels"] = json!([next]),
        },
    }
}

pub fn channel_problem(c: &Value) -> Option<&'static str> {
    let plan = list(c, "take_profit_plan");
    if plan.iter().any(|p| int(p, "target") < 1) {
        return Some("Each target step needs a target number from 1.");
    }
    if plan
        .iter()
        .any(|p| !(0.0..=100.0).contains(&num(p, "close_pct")))
        || plan.iter().map(|p| num(p, "close_pct")).sum::<f64>() > 100.0
    {
        return Some("The target steps can close 100% of the trade at most, all together.");
    }
    (num_opt(c, "max_layers").is_some_and(|n| n < 1.0)).then_some("Allow at least 1 layer.")
}

pub fn accepts_layers(c: &Value) -> bool {
    flag_or(c, "accept_relayers", true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brands_setup_never_turns_a_channel_on() {
        let mut s = json!({ "signal_channels": [{ "id": 1, "name": "Old", "mode": "auto", "own": 5, "max_layers": 1 }] });
        use_setup(
            &mut s,
            &json!({ "id": 1, "name": "Pulse", "setup": { "max_layers": 4, "mode": "off" } }),
        );
        assert_eq!(
            s["signal_channels"][0],
            json!({ "id": 1, "name": "Pulse", "mode": "auto", "own": 5, "max_layers": 4 })
        );
        use_setup(
            &mut s,
            &json!({ "id": 2, "name": "New", "setup": { "mode": "auto" } }),
        );
        assert_eq!(
            (
                s["signal_channels"][1]["mode"].clone(),
                s["signal_channels"].as_array().unwrap().len()
            ),
            (json!("off"), 2)
        );
        let mut none = json!({});
        use_setup(&mut none, &json!({ "id": 2, "name": "New", "setup": {} }));
        assert_eq!(none["signal_channels"][0]["id"], 2);
    }

    #[test]
    fn a_call_reads_as_english() {
        let s = json!({"kind": "call", "call": {"symbol": "XAUUSD", "side": "buy", "entries": [4000, 4010], "entry_is_range": true, "stop": 3990, "targets": [4020, 4030]}});
        assert_eq!(kind(&s), "▲ Buy");
        assert_eq!(
            lines(&s),
            [
                "Buy Gold between 4000 and 4010.",
                "Stop 3990.",
                "Targets 4020 and 4030."
            ]
        );
        let none =
            json!({"kind": "call", "call": {"symbol": "XAUUSD", "side": "sell", "market": true}});
        assert_eq!(
            lines(&none)[1..],
            ["No stop given.".to_string(), "No target given.".into()]
        );
        assert_eq!(
            lines(
                &json!({"kind": "management", "actions": [{"type": "partial_close", "fraction": 0.5}]})
            ),
            ["Close 50% of the trade."]
        );
    }

    #[test]
    fn saving_rules_never_turns_a_channel_back_on() {
        let mut s = json!({"signal_channels": [{"id": 4, "mode": "auto", "x": 1}]});
        let mut c = s["signal_channels"][0].clone();
        c["x"] = json!(2);
        assert!(set_mode(&mut s, 4, "off") && save_channel(&mut s, &c));
        assert_eq!(
            s["signal_channels"][0],
            json!({"id": 4, "mode": "off", "x": 2})
        );
        assert!(!set_mode(&mut s, 5, "auto"));
        assert!(channel_problem(&json!({"take_profit_plan": [{"target": 1, "close_pct": 60}, {"target": 2, "close_pct": 60}]})).is_some());
    }
}
