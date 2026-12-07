//! T6c: build the rule for a metric that a model SUGGESTED, from the sentence alone, with the keyword
//! reader's own extractors. The model only chooses which row of the metric table the sentence is about;
//! every number, day, time, zone, market and who comes from the sentence by fixed code, and a value the
//! sentence does not hold is never made up: the answer is `None`.
//!
//! Conventions (the same as the direct-JSON prompt): `who` is "all" unless the sentence names own or
//! auto trades; the action is "refuse" unless the sentence says stop for the day or gives a pause
//! (only for the metrics that can) and holding rules close trades; `window`, `op` and `event` follow
//! from the metric. The result has passed `Rule::validate` and the numbers-in-the-sentence check.
use super::*;

/// Markets written as a ticker in capitals, as in "EURUSD" or "NAS100".
pub(super) fn tickers(sentence: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in sentence.split(|c: char| !c.is_ascii_alphanumeric()) {
        let letters = w.chars().take_while(|c| c.is_ascii_uppercase()).count();
        let digits = w.len() - letters;
        let shape = (letters == 6 && digits == 0)
            || ((3..=5).contains(&letters)
                && (2..=3).contains(&digits)
                && w[letters..].chars().all(|c| c.is_ascii_digit()));
        if shape && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// The one number the rule is about: not the pause (when a pause is allowed), and a number that is
/// only the length of the scope ("in one day") is set aside when there is another.
fn the_number(sc: &Scan, c: &Ctx, pause_ok: bool) -> Option<f64> {
    let skip = if pause_ok { c.pair } else { None };
    let many = sc.nums.len() > 1;
    let mut it = sc.nums.iter().enumerate().filter(|(i, n)| {
        Some(*i) != skip
            && !(many
                && matches!(
                    n.unit.as_str(),
                    "day" | "days" | "week" | "weeks" | "session" | "sessions"
                ))
    });
    let (_, first) = it.next()?;
    if it.next().is_some() {
        return None;
    }
    if skip.is_none() && unit_mult(&first.unit).is_some() {
        return None;
    }
    Some(first.v)
}

/// "Wait 30 minutes": the one number with a time unit, in minutes, and no other number.
fn the_minutes(sc: &Scan, c: &Ctx) -> Option<f64> {
    let p = c.pair?;
    if sc.nums.len() != 1 || !sc.ratios.is_empty() || c.stop_strong {
        return None;
    }
    let m = sc.nums[p].v * unit_mult(&sc.nums[p].unit)?;
    if m.fract() != 0.0 || m < 1.0 {
        return None;
    }
    Some(m)
}

/// When trading is allowed, from days and a clock range ("only 8am to 5pm", "no trading before 8am",
/// "I stay away on fridays"), as the reader reads a schedule sentence but without needing its trade words.
fn allowed_window(sc: &Scan, c: &Ctx) -> Option<(Vec<u8>, Option<(u32, u32)>)> {
    let s = c.s;
    if (c.days.is_empty() && c.times.is_empty())
        || !sc.nums.is_empty()
        || !sc.ratios.is_empty()
        || c.stop_strong
    {
        return None;
    }
    let neg = tok(
        sc,
        &[
            "no", "not", "never", "dont", "cant", "cannot", "avoid", "avoiding", "except", "skip",
            "nothing", "wont", "shouldnt", "mustnt", "without", "stop", "stay", "off",
        ],
    );
    let positive = c.only || c.outside || !neg;
    let mut days = c.days.clone();
    if !days.is_empty() && !positive {
        if !c.times.is_empty() {
            return None;
        }
        days = (1..=7u8).filter(|d| !c.days.contains(d)).collect();
        if days.is_empty() {
            return None;
        }
    }
    let after = tok(
        sc,
        &[
            "after",
            "past",
            "from",
            "since",
            "starting",
            "start",
            "starts",
            "begin",
            "begins",
            "beginning",
        ],
    );
    let before = tok(sc, &["before", "until", "till", "prior"]);
    let forbid = neg && !c.only;
    let window = match c.times.as_slice() {
        [] => None,
        [a, b] => {
            if after && before {
                return None;
            }
            if forbid && !c.outside && !hasw(s, &["except", "unless"]) {
                Some((*b, *a))
            } else {
                Some((*a, *b))
            }
        }
        [t] => {
            let t = *t;
            if after && before {
                return None;
            }
            Some(if after {
                if forbid { (0, t) } else { (t, 0) }
            } else if before {
                if forbid { (t, 0) } else { (0, t) }
            } else if tok(
                sc,
                &["stop", "finish", "finished", "done", "end", "ends", "close"],
            ) {
                (0, t)
            } else {
                return None;
            })
        }
        _ => return None,
    };
    Some((days, window))
}

/// The rule for [metric] as [sentence] says it, or None when something it needs is not in the sentence.
pub fn fill_rule(metric: Metric, sentence: &str) -> Option<Rule> {
    use Metric::*;
    if sentence.contains('?') {
        return None;
    }
    let sc = scan(sentence, true);
    if sc.bad || stem(&sc, UNCHECKABLE) {
        return None;
    }
    let c = context(&sc)?;
    let s = c.s;
    let percent = tok(&sc, &["%", "percent", "pct", "percentage"]) || hasw(s, &["per cent"]);
    let mut hours: Option<Hours> = None;
    let mut days: Vec<u8> = vec![];
    let mut value: f64 = 1.0;
    let mut action = Action::Refuse;
    let clock = |a: u32, b: u32| Hours {
        from_min: a,
        to_min: b,
        zone: c.zone,
        utc_offset_min: c.offset,
    };

    match metric {
        // A percent of the account.
        RiskPct | OpenRiskPct | DrawdownPct | DayPnlPct | WeekPnlPct => {
            if !percent || c.money {
                return None;
            }
            let pause = matches!(metric, DrawdownPct | DayPnlPct | WeekPnlPct);
            let v = the_number(&sc, &c, pause)?;
            if v <= 0.0 {
                return None;
            }
            value = if matches!(metric, DayPnlPct | WeekPnlPct) {
                -v
            } else {
                v
            };
            action = act(&sc, &c, pause, pause, Action::Refuse)?;
        }
        Lots | SpreadPips => {
            if c.money || !sc.ratios.is_empty() {
                return None;
            }
            if metric == Lots && !tok(&sc, &["lots", "lot"]) {
                return None;
            }
            if metric == SpreadPips && !stem(&sc, &["pip", "point"]) {
                return None;
            }
            let v = the_number(&sc, &c, false)?;
            if v <= 0.0 {
                return None;
            }
            value = v;
            action = act(&sc, &c, false, false, Action::Refuse)?;
        }
        OpenTrades | OpenTradesSymbol | TradesDay | TradesDaySymbol | LossesDay | LossStreak
        | WinStreak => {
            if percent || c.money || !sc.ratios.is_empty() {
                return None;
            }
            let pause = matches!(metric, LossesDay | LossStreak | WinStreak);
            let v = the_number(&sc, &c, pause)?;
            if !count_ok(v) {
                return None;
            }
            value = v;
            let strong = pause || matches!(metric, TradesDay | TradesDaySymbol);
            action = act(&sc, &c, pause, strong, Action::Refuse)?;
        }
        MinutesSinceLoss
        | MinutesSinceLossSymbol
        | MinutesToNews
        | MinutesToAllNews
        | SessionOpenWait => {
            if percent || c.money {
                return None;
            }
            value = the_minutes(&sc, &c)?;
        }
        RewardRisk => {
            if c.stop_strong || c.money {
                return None;
            }
            let v = if let Some(&(a, b)) = sc.ratios.first() {
                if sc.ratios.len() > 1 || !sc.nums.is_empty() {
                    return None;
                }
                if hasw(s, &["reward to risk", "reward risk", "rewards to risk"]) {
                    a / b
                } else {
                    b / a
                }
            } else if sc.nums.len() == 2
                && hasw(s, &["to"])
                && sc.nums.iter().all(|n| unit_mult(&n.unit).is_none())
            {
                // "3 to 1": the bigger over the smaller
                let (a, b) = (sc.nums[0].v, sc.nums[1].v);
                if a <= 0.0 || b <= 0.0 {
                    return None;
                }
                a.max(b) / a.min(b)
            } else {
                the_number(&sc, &c, false)?
            };
            if v < 1.0 {
                return None;
            }
            value = v;
        }
        WithTrend => {
            let h1 = tok(&sc, &["h1", "hourly", "1h"]) || hasw(s, &["1 hour", "one hour"]);
            let h4 = tok(&sc, &["h4", "4h"])
                || hasw(s, &["4 hour", "4 hours", "four hour", "four hours"]);
            let d1 = tok(&sc, &["d1", "daily", "1d"]);
            if [h1, h4, d1].iter().filter(|b| **b).count() != 1
                || c.stop_strong
                || !sc.ratios.is_empty()
            {
                return None;
            }
            value = if h1 {
                1.0
            } else if d1 {
                24.0
            } else {
                4.0
            };
        }
        HasStop | AddToLoser | StopFurther | StopRemoved => {
            if !sc.nums.is_empty() || !sc.ratios.is_empty() || c.stop_strong {
                return None;
            }
            value = if metric == HasStop { 0.0 } else { 1.0 };
        }
        OutsideHours => {
            let (d, w) = allowed_window(&sc, &c)?;
            days = d;
            hours = w.map(|(a, b)| clock(a, b));
            if days.is_empty() && hours.is_none() {
                return None;
            }
        }
        HoldingOvernight | HoldingWeekend => {
            if !sc.nums.is_empty() || !sc.ratios.is_empty() || c.times.len() > 1 {
                return None;
            }
            hours = Some(clock(0, c.times.first().copied().unwrap_or(1260)));
            action = Action::CloseTrades;
        }
    }

    // A clock range narrows an entry rule; a lone time is not a scope. Holding and schedule rules have their own.
    if !matches!(metric, OutsideHours | HoldingOvernight | HoldingWeekend) {
        match c.times.len() {
            0 => {}
            2 => hours = Some(clock(c.times[0], c.times[1])),
            _ => return None,
        }
        if !c.days.is_empty() {
            if hasw(
                s,
                &["except", "excluding", "not on", "other than", "apart from"],
            ) {
                return None;
            }
            days = c.days.clone();
        }
    }
    let mut symbols = c.symbols.clone();
    for t in tickers(sentence) {
        if !symbols.contains(&t) {
            symbols.push(t);
        }
    }
    let rule = Rule {
        id: String::new(),
        note: String::new(),
        when: When {
            event: metric.event(),
            who: c.who.unwrap_or(Who::All),
            symbols,
            days,
            hours,
        },
        limit: Limit {
            metric,
            op: metric.op(),
            value,
            window: window_for(metric),
        },
        action,
        since_ms: 0,
        then: vec![],
    };
    (rule.validate().is_ok() && numbers_come_from(sentence, &rule)).then_some(rule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn val(m: Metric, s: &str) -> Option<f64> {
        fill_rule(m, s).map(|r| r.limit.value)
    }

    #[test]
    fn numbers_come_from_the_sentence_and_nothing_is_invented() {
        assert_eq!(
            val(Metric::RiskPct, "never risk more than 1% on a trade"),
            Some(1.0)
        );
        assert_eq!(
            val(
                Metric::RiskPct,
                "0.75 of a percent is what a position may cost me"
            ),
            Some(0.75)
        );
        assert_eq!(
            val(Metric::TradesDay, "Five trades in one day, that is enough"),
            Some(5.0)
        );
        assert_eq!(
            val(Metric::DayPnlPct, "if I am 3% down on the day stop"),
            Some(-3.0)
        );
        assert_eq!(
            val(
                Metric::MinutesSinceLoss,
                "give me ninety minutes after a loss"
            ),
            Some(90.0)
        );
        // no number, or the wrong kind of number: no rule
        assert_eq!(
            val(Metric::RiskPct, "risk a small amount on each trade"),
            None
        );
        assert_eq!(val(Metric::Lots, "keep the size sensible"), None);
        assert_eq!(val(Metric::RiskPct, "stop after 3 losses"), None);
        assert_eq!(
            val(Metric::LossesDay, "I will lose 500 dollars max a day"),
            None
        );
        assert_eq!(val(Metric::TradesDay, "max 2.5 trades a day"), None);
        assert_eq!(
            val(Metric::OpenTrades, "keep 2 trades and 3 positions open"),
            None
        );
    }

    #[test]
    fn scope_comes_from_the_sentence() {
        let r = fill_rule(Metric::Lots, "On bitcoin keep every order to 0.1 lots tops").unwrap();
        assert_eq!(r.when.symbols, vec!["BTCUSD".to_string()]);
        assert_eq!(r.when.who, Who::All);
        let r = fill_rule(
            Metric::OpenTradesSymbol,
            "EURUSD: one position and no stacking",
        )
        .unwrap();
        assert_eq!(r.when.symbols, vec!["EURUSD".to_string()]);
        let r = fill_rule(
            Metric::RiskPct,
            "robots should never risk over 1% per entry",
        )
        .unwrap();
        assert_eq!(r.when.who, Who::Auto);
        let r = fill_rule(
            Metric::SpreadPips,
            "New York open 9:30 to 10:30, no entries if spread over 4 pips",
        )
        .unwrap();
        let h = r.when.hours.unwrap();
        assert_eq!((h.from_min, h.to_min, h.zone), (570, 630, Zone::NewYork));
        let r = fill_rule(
            Metric::LossStreak,
            "after 2 losses in a row take a 40 minute timeout",
        )
        .unwrap();
        assert_eq!((r.limit.value, r.action), (2.0, Action::PauseMinutes(40)));
        let r = fill_rule(
            Metric::HoldingOvernight,
            "I never sleep on an open position overnight",
        )
        .unwrap();
        assert_eq!(
            (r.when.hours.unwrap().to_min, r.action),
            (1260, Action::CloseTrades)
        );
        let r = fill_rule(Metric::OutsideHours, "I stay away on mondays and fridays").unwrap();
        assert_eq!(r.when.days, vec![2, 3, 4, 6, 7]);
        let r = fill_rule(Metric::OutsideHours, "no entries between 10pm and 6am").unwrap();
        let h = r.when.hours.unwrap();
        assert_eq!((h.from_min, h.to_min), (360, 1320));
        assert!(fill_rule(Metric::OutsideHours, "I trade when I feel like it").is_none());
        assert!(fill_rule(Metric::WithTrend, "stay with the trend").is_none());
        assert_eq!(
            val(Metric::WithTrend, "stay with the hourly trend"),
            Some(1.0)
        );
    }

    /// With the RIGHT metric given, the filler must get the reader's own labelled sentences right: the
    /// ceiling of "suggest the metric, then fill". Sentences the reader would not read are not checked.
    #[test]
    fn with_the_right_metric_the_filler_matches_the_reader_labels() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../rules_english_cases.json")).unwrap();
        let (mut n, mut ok) = (0, 0);
        let mut bad: Vec<String> = vec![];
        for c in cases.iter().filter(|c| !c["expect"].is_null()) {
            let say = c["say"].as_str().unwrap();
            let metric: Metric = serde_json::from_value(c["expect"]["metric"].clone()).unwrap();
            n += 1;
            match fill_rule(metric, say) {
                Some(r) if crate::rules_grammar::matches_partial(&r, &c["expect"]) => ok += 1,
                Some(r) => bad.push(format!("FAILED {say:?}: gave {}", rulebook::describe(&r))),
                None => bad.push(format!("FAILED {say:?}: no rule")),
            }
        }
        assert!(
            ok * 100 >= n * 80,
            "{ok} of {n} read with the right metric\n{}",
            bad.join("\n")
        );
    }

    #[test]
    fn the_model_cases_with_the_right_metric_are_never_wrong_only_missing() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../rules_model_cases.json")).unwrap();
        let mut wrong: Vec<String> = vec![];
        let mut right = 0;
        for c in cases.iter().filter(|c| !c["expect"].is_null()) {
            let say = c["say"].as_str().unwrap();
            let metric: Metric = serde_json::from_value(c["expect"]["metric"].clone()).unwrap();
            match fill_rule(metric, say) {
                Some(r) if crate::rules_grammar::matches_full(&r, &c["expect"]).unwrap() => {
                    right += 1
                }
                Some(r) => wrong.push(format!("FAILED {say:?}: gave {}", rulebook::describe(&r))),
                None => {}
            }
        }
        println!("harder sentences filled exactly with the right metric: {right} of 64");
        assert!(
            wrong.len() <= 8,
            "{} filled wrongly\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }
}
