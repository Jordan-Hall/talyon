//! Follow-up questions for a rule sentence the keyword reader could not read.
//!
//! A pure, deterministic question and answer state machine. The app calls [`rule_step`] with the
//! sentence and everything the user has chosen so far; the answer is the ONE next thing to do:
//! ask which kind of rule it is, ask for a missing number, markets, days and hours, who or what
//! should happen, show the fixed read-back to confirm, or refuse an invalid combination.
//!
//! The rules of the dialogue, the owner's:
//!   * nothing is saved here: `Confirm` only carries the rule and its read-back, and the user's tap
//!     on "Add this rule" is what saves it;
//!   * AI never decides: the USER picks the metric (a fixed list, the ones whose words appear in the
//!     sentence first), and the rule is built by the reader's own `fill_rule` plus typed or tapped
//!     answers;
//!   * every number in the rule is in the sentence or in a typed answer (`numbers_come_from`);
//!   * one question at a time, and only for what the sentence did not say and the metric needs.
use crate::rulebook::{self, Action, Hours, Limit, Metric, Rule, When, Who, Zone};
use crate::rules_english::{
    self, ChainRead, fill_rule, numbers_come_from, read_book, read_chain, sentence_scope,
    typed_clock, typed_days, typed_market, typed_number,
};
use serde::{Deserialize, Serialize};

/// The most characters of a sentence the dialogue reads.
const MAX_SENTENCE: usize = 400;

/// What the user has chosen so far. Every field is optional; the dialogue asks for the next missing one.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Answers {
    /// The kind of rule, picked by the user from the list.
    pub metric: Option<Metric>,
    /// The number, as typed: "1.5", "1.5%", "two", "30 minutes", "1:2".
    pub value: Option<String>,
    /// Markets chosen or typed; an empty list is "every market".
    pub symbols: Option<Vec<String>>,
    /// Days chosen, 1 = Monday .. 7 = Sunday; an empty list is "every day".
    pub days: Option<Vec<u8>>,
    /// Days typed ("weekdays", "monday and friday"); read with the reader's own day words.
    pub days_text: Option<String>,
    /// A clock range with its zone, as typed ("8am" to "5pm").
    pub hours: Option<HoursAnswer>,
    pub who: Option<Who>,
    pub action: Option<Action>,
    /// For a rule with steps: "If I lose again" means the same day (true) or any time (false).
    pub same_day: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayOption {
    pub label: String,
    pub same_day: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct HoursAnswer {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub zone: Zone,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindOption {
    pub metric: Metric,
    pub label: String,
    /// "Risk and size", "Trades and timing", "Results and losses", "Market conditions", "Stops", "Holding".
    pub group: String,
    /// True when words of the sentence point at this kind: these come first.
    pub likely: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionOption {
    pub action: Action,
    pub label: String,
}

/// The one next thing the app does.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    AskKind {
        question: String,
        options: Vec<KindOption>,
        other_label: String,
    },
    AskValue {
        question: String,
        unit: String,
        min: f64,
        max: f64,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        choices: Vec<f64>,
    },
    AskMarkets {
        question: String,
        options: Vec<String>,
    },
    AskWhen {
        question: String,
    },
    AskWho {
        question: String,
    },
    AskAction {
        question: String,
        options: Vec<ActionOption>,
    },
    /// A rule with steps said "if I lose again" without saying which day.
    AskSameDay {
        question: String,
        options: Vec<DayOption>,
    },
    Confirm {
        rule: Rule,
        read_back: String,
    },
    Refuse {
        message: String,
    },
}

fn refuse(message: &str) -> Step {
    Step::Refuse {
        message: message.to_string(),
    }
}

// ---------------------------------------------------------------------------
// The list of kinds
// ---------------------------------------------------------------------------

const KINDS: &[(&str, &[(Metric, &str)])] = &[
    (
        "Risk and size",
        &[
            (
                Metric::RiskPct,
                "How much one trade risks (% of the account)",
            ),
            (
                Metric::OpenRiskPct,
                "How much all open trades risk together (%)",
            ),
            (Metric::Lots, "How big a trade can be (lots)"),
            (Metric::RewardRisk, "The least reward for the risk (ratio)"),
        ],
    ),
    (
        "Trades and timing",
        &[
            (Metric::OpenTrades, "How many trades can be open at once"),
            (
                Metric::OpenTradesSymbol,
                "How many trades can be open on one market",
            ),
            (Metric::TradesDay, "How many trades a day"),
            (
                Metric::TradesDaySymbol,
                "How many trades a day on one market",
            ),
            (Metric::MinutesSinceLoss, "Wait after a loss (minutes)"),
            (
                Metric::MinutesSinceLossSymbol,
                "Wait after a loss on that market (minutes)",
            ),
            (Metric::OutsideHours, "When I may trade (days and hours)"),
        ],
    ),
    (
        "Results and losses",
        &[
            (Metric::LossesDay, "Stop after losses in a day"),
            (Metric::LossStreak, "Stop after losses in a row"),
            (Metric::WinStreak, "Stop after wins in a row"),
            (Metric::DayPnlPct, "Stop when I am down on the day (%)"),
            (Metric::WeekPnlPct, "Stop when I am down on the week (%)"),
            (Metric::DrawdownPct, "Stop when I am down from my peak (%)"),
            (Metric::AddToLoser, "Never add to a losing trade"),
        ],
    ),
    (
        "Market conditions",
        &[
            (
                Metric::SpreadPips,
                "No entries when the spread is wide (pips)",
            ),
            (Metric::MinutesToNews, "Stay out around big news (minutes)"),
            (Metric::WithTrend, "Only trade with the trend"),
        ],
    ),
    (
        "Stops",
        &[
            (Metric::HasStop, "Every trade needs a stop"),
            (Metric::StopFurther, "Never move a stop further away"),
            (Metric::StopRemoved, "Never take a stop off"),
        ],
    ),
    (
        "Holding",
        &[
            (Metric::HoldingOvernight, "Close trades before the night"),
            (Metric::HoldingWeekend, "Close trades before the weekend"),
        ],
    ),
];

/// Words of a sentence that point at kinds, a fixed table: a hint for the order of the list, never a choice.
const HINTS: &[(&[&str], &[Metric])] = &[
    (
        &["risk", "stake", "on the line", "cost me"],
        &[Metric::RiskPct, Metric::OpenRiskPct],
    ),
    (&["lot", "size", "volume", "big"], &[Metric::Lots]),
    (
        &[
            "open at",
            "at once",
            "same time",
            "running",
            "working",
            "live",
            "positions",
            "deals",
        ],
        &[Metric::OpenTrades, Metric::OpenTradesSymbol],
    ),
    (
        &["trades", "attempt", "entries", "a day", "per day", "daily"],
        &[Metric::TradesDay, Metric::TradesDaySymbol],
    ),
    (
        &[
            "loss",
            "lose",
            "losing",
            "lost",
            "stop out",
            "stopped out",
            "red",
            "hit",
        ],
        &[
            Metric::LossesDay,
            Metric::LossStreak,
            Metric::DayPnlPct,
            Metric::MinutesSinceLoss,
        ],
    ),
    (
        &["down", "lower", "worse", "minus"],
        &[Metric::DayPnlPct, Metric::WeekPnlPct, Metric::DrawdownPct],
    ),
    (
        &[
            "row",
            "streak",
            "straight",
            "back to back",
            "succession",
            "one after",
        ],
        &[Metric::LossStreak, Metric::WinStreak],
    ),
    (&["win", "won", "winner"], &[Metric::WinStreak]),
    (&["week"], &[Metric::WeekPnlPct]),
    (
        &[
            "drawdown",
            "high-water",
            "high water",
            "peak",
            "record equity",
        ],
        &[Metric::DrawdownPct],
    ),
    (
        &[
            "minute", "wait", "break", "cool", "pause", "calm", "breather",
        ],
        &[Metric::MinutesSinceLoss, Metric::MinutesSinceLossSymbol],
    ),
    (
        &["reward", "payout", "paying", "r:r", "target"],
        &[Metric::RewardRisk],
    ),
    (
        &["stop", "protect", "naked"],
        &[Metric::HasStop, Metric::StopFurther, Metric::StopRemoved],
    ),
    (&["spread", "bid", "ask", "pip"], &[Metric::SpreadPips]),
    (
        &["news", "release", "calendar", "announcement"],
        &[Metric::MinutesToNews],
    ),
    (&["trend", "direction"], &[Metric::WithTrend]),
    (
        &["add to", "pile", "average", "underwater", "doubling"],
        &[Metric::AddToLoser],
    ),
    (
        &[
            "hours",
            "between",
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "window",
            "session",
            "only trade",
            "o'clock",
            "am ",
            "pm ",
        ],
        &[Metric::OutsideHours],
    ),
    (
        &["overnight", "sleep", "night", "flat", "hold"],
        &[Metric::HoldingOvernight],
    ),
    (&["weekend"], &[Metric::HoldingWeekend]),
];

/// The kinds the words of `sentence` point at, in table order, each once.
fn hinted(sentence: &str) -> Vec<Metric> {
    let s = format!(" {} ", sentence.to_lowercase());
    let mut out: Vec<Metric> = Vec::new();
    for (words, metrics) in HINTS {
        if words.iter().any(|w| s.contains(*w)) {
            for m in *metrics {
                if !out.contains(m) {
                    out.push(*m);
                }
            }
        }
    }
    out
}

fn ask_kind(sentence: &str) -> Step {
    let likely = hinted(sentence);
    let mut options: Vec<KindOption> = Vec::new();
    for m in &likely {
        if let Some((group, label)) = KINDS
            .iter()
            .find_map(|(g, items)| items.iter().find(|(x, _)| x == m).map(|(_, l)| (*g, *l)))
        {
            options.push(KindOption {
                metric: *m,
                label: label.to_string(),
                group: group.to_string(),
                likely: true,
            });
        }
    }
    for (group, items) in KINDS {
        for (m, label) in *items {
            if !likely.contains(m) {
                options.push(KindOption {
                    metric: *m,
                    label: label.to_string(),
                    group: group.to_string(),
                    likely: false,
                });
            }
        }
    }
    Step::AskKind {
        question: "I could not tell what this rule is about. Which one is it?".into(),
        options,
        other_label: "Something else".into(),
    }
}

// ---------------------------------------------------------------------------
// What each kind needs
// ---------------------------------------------------------------------------

/// The fixed value of a metric with no number to give (the 0/1 flags).
fn fixed_value(m: Metric) -> Option<f64> {
    use Metric::*;
    match m {
        HasStop => Some(0.0),
        AddToLoser | StopFurther | StopRemoved | OutsideHours | HoldingOvernight
        | HoldingWeekend => Some(1.0),
        _ => None,
    }
}

/// (a pause is possible, "stop for the day" is possible): the metrics that can do more than refuse.
fn action_caps(m: Metric) -> (bool, bool) {
    use Metric::*;
    match m {
        DrawdownPct | DayPnlPct | WeekPnlPct | LossesDay | LossStreak | WinStreak => (true, true),
        TradesDay | TradesDaySymbol => (false, true),
        _ => (false, false),
    }
}

fn is_holding(m: Metric) -> bool {
    matches!(m, Metric::HoldingOvernight | Metric::HoldingWeekend)
}
fn is_minutes(m: Metric) -> bool {
    use Metric::*;
    matches!(m, MinutesSinceLoss | MinutesSinceLossSymbol | MinutesToNews)
}
fn is_count(m: Metric) -> bool {
    use Metric::*;
    matches!(
        m,
        OpenTrades
            | OpenTradesSymbol
            | TradesDay
            | TradesDaySymbol
            | LossesDay
            | LossStreak
            | WinStreak
    )
}

/// The smallest and largest number a user may type for `m` (the size of a limit, so "3" for a 3% loss).
fn bounds(m: Metric) -> (f64, f64) {
    use Metric::*;
    match m {
        RiskPct => (0.01, 20.0),
        OpenRiskPct | DrawdownPct | DayPnlPct | WeekPnlPct => (0.01, 100.0),
        Lots => (0.01, 100.0),
        OpenTrades | OpenTradesSymbol | TradesDay | TradesDaySymbol | LossesDay | LossStreak
        | WinStreak => (1.0, 100.0),
        MinutesSinceLoss | MinutesSinceLossSymbol | MinutesToNews => (1.0, 1440.0),
        RewardRisk => (1.0, 10.0),
        SpreadPips => (0.1, 1000.0),
        WithTrend => (1.0, 24.0),
        _ => (0.0, 1.0),
    }
}

fn value_question(m: Metric) -> &'static str {
    use Metric::*;
    match m {
        RiskPct => "How many percent of the account may one trade risk?",
        OpenRiskPct => "How many percent of the account may all open trades risk together?",
        Lots => "How many lots at most?",
        OpenTrades => "How many trades at most open at once?",
        OpenTradesSymbol => "How many trades at most open on one market?",
        TradesDay => "How many trades at most in a day?",
        TradesDaySymbol => "How many trades at most in a day on one market?",
        LossesDay => "After how many losses in a day?",
        LossStreak => "After how many losses in a row?",
        WinStreak => "After how many wins in a row?",
        DayPnlPct => "How many percent down on the day?",
        WeekPnlPct => "How many percent down on the week?",
        DrawdownPct => "How many percent down from the peak?",
        MinutesSinceLoss => "How many minutes to wait after a loss?",
        MinutesSinceLossSymbol => "How many minutes to wait after a loss on that market?",
        RewardRisk => "What is the least reward for each 1 of risk? For example 2.",
        SpreadPips => "How wide a spread, in pips, is too wide?",
        MinutesToNews => "How many minutes either side of big news?",
        WithTrend => "Which chart's trend, in hours? 1, 4 or 24.",
        _ => "What number?",
    }
}

fn ask_value(m: Metric, problem: Option<String>) -> Step {
    let (min, max) = bounds(m);
    let base = value_question(m);
    let question = match problem {
        Some(p) => format!("{p} {base}"),
        None => base.to_string(),
    };
    let choices = if m == Metric::WithTrend {
        vec![1.0, 4.0, 24.0]
    } else {
        Vec::new()
    };
    Step::AskValue {
        question,
        unit: m.unit().to_string(),
        min,
        max,
        choices,
    }
}

/// The number typed for `m`, as the rule's value, or why it cannot be.
fn typed_value(m: Metric, text: &str) -> Result<f64, String> {
    let v = typed_number(text, is_minutes(m))
        .ok_or_else(|| "Type just one number, like 1.5.".to_string())?;
    let v = if matches!(m, Metric::DayPnlPct | Metric::WeekPnlPct) {
        v.abs()
    } else {
        v
    };
    let (lo, hi) = bounds(m);
    if !v.is_finite() || v < lo || v > hi {
        return Err(format!(
            "That must be between {} and {} ({}).",
            trim(lo),
            trim(hi),
            m.unit()
        ));
    }
    if (is_count(m) || is_minutes(m)) && v.fract() != 0.0 {
        return Err("That must be a whole number.".to_string());
    }
    if m == Metric::WithTrend && ![1.0, 4.0, 24.0].contains(&v) {
        return Err("Pick 1, 4 or 24 hours.".to_string());
    }
    Ok(if matches!(m, Metric::DayPnlPct | Metric::WeekPnlPct) {
        -v
    } else {
        v
    })
}

fn trim(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn ask_action(m: Metric) -> Step {
    let (pause, _) = action_caps(m);
    let mut options = vec![
        ActionOption {
            action: Action::Refuse,
            label: "Refuse new trades".into(),
        },
        ActionOption {
            action: Action::StopForDay,
            label: "Stop me for the day".into(),
        },
    ];
    if pause {
        for mins in [30u32, 60] {
            options.push(ActionOption {
                action: Action::PauseMinutes(mins),
                label: format!("Pause for {} minutes", mins),
            });
        }
    }
    Step::AskAction {
        question: "What should happen then?".into(),
        options,
    }
}

const MARKET_CHOICES: [&str; 7] = [
    "XAUUSD", "BTCUSD", "EURUSD", "GBPUSD", "NAS100", "SP500", "GER40",
];

fn ask_markets() -> Step {
    Step::AskMarkets {
        question: "Which markets is this rule for?".into(),
        options: MARKET_CHOICES.iter().map(|s| s.to_string()).collect(),
    }
}

fn ask_when(problem: Option<&str>) -> Step {
    let base = "When does it apply: always, on certain days, or between certain hours?";
    Step::AskWhen {
        question: match problem {
            Some(p) => format!("{p} {base}"),
            None => base.to_string(),
        },
    }
}

fn ask_same_day() -> Step {
    Step::AskSameDay {
        question: "If I lose again: the same day, or any time?".into(),
        options: vec![
            DayOption {
                label: "Same day".into(),
                same_day: true,
            },
            DayOption {
                label: "Any time".into(),
                same_day: false,
            },
        ],
    }
}

fn ask_who() -> Step {
    Step::AskWho { question: "Whose trades is it for: all of them, only the ones I place by hand, or only signals and strategies?".into() }
}

// ---------------------------------------------------------------------------
// The dialogue
// ---------------------------------------------------------------------------

/// The one next step for `sentence` given the user's `answers`. Pure: nothing is saved, nothing is sent.
pub fn rule_step(sentence: &str, answers: &Answers) -> Step {
    let sentence: String = sentence.trim().chars().take(MAX_SENTENCE).collect();
    if sentence.is_empty() {
        return refuse("Write the rule in a sentence first, or use the form.");
    }
    // A rule with steps: the only open question is which day "again" means.
    if answers.metric.is_none() {
        if let ChainRead::Chain(mut d) = read_chain(&sentence) {
            if d.needs_day() {
                let Some(same) = answers.same_day else {
                    return ask_same_day();
                };
                d.settle(same);
            }
            if let Err(e) = d.rule.validate() {
                return Step::Refuse { message: e };
            }
            if !numbers_come_from(&sentence, &d.rule) {
                return ask_kind(&sentence);
            }
            let read_back = rulebook::describe(&d.rule);
            return Step::Confirm {
                rule: d.rule,
                read_back,
            };
        }
    }
    let Some(metric) = answers.metric else {
        // A sentence the reader reads whole needs no questions.
        let book = read_book(&sentence);
        if book.rules.len() == 1 && book.unread.is_empty() {
            let r = &book.rules[0];
            return Step::Confirm {
                rule: r.rule.clone(),
                read_back: r.text.clone(),
            };
        }
        return ask_kind(&sentence);
    };
    with_metric(&sentence, metric, answers)
}

/// Why an action the user chose cannot go with this kind of rule, if it cannot.
fn action_problem(m: Metric, a: Action) -> Option<&'static str> {
    let (pause, day) = action_caps(m);
    match a {
        Action::CloseTrades if !is_holding(m) => Some(
            "Closing trades only works on rules about holding trades, such as overnight or weekend. Pick another action.",
        ),
        Action::CloseTrades => None,
        _ if is_holding(m) => Some("A holding rule closes the trades. Nothing else can happen."),
        Action::Refuse => None,
        Action::StopForDay if day => None,
        Action::StopForDay => {
            Some("This kind of rule cannot stop you for the day. It can only refuse the trade.")
        }
        Action::PauseMinutes(n) if pause && (1..=1440).contains(&n) => None,
        Action::PauseMinutes(_) => {
            Some("This kind of rule cannot pause you. It can only refuse the trade.")
        }
    }
}

fn with_metric(sentence: &str, metric: Metric, a: &Answers) -> Step {
    if let Some(act) = a.action {
        if let Some(why) = action_problem(metric, act) {
            return refuse(why);
        }
    }
    let base = fill_rule(metric, sentence);
    let sc = sentence_scope(sentence);
    let mut said = sentence.to_string();

    // 1. The number.
    let value = if let Some(v) = fixed_value(metric) {
        v
    } else if let Some(t) = &a.value {
        match typed_value(metric, t) {
            Ok(v) => {
                said.push(' ');
                said.push_str(t);
                v
            }
            Err(p) => return ask_value(metric, Some(p)),
        }
    } else if let Some(r) = &base {
        r.limit.value
    } else {
        return ask_value(metric, None);
    };

    // 2. When the rule only applies between hours or on days, in the cases that need it first.
    let event = metric.event();
    let needs_when = metric == Metric::OutsideHours;
    let mut days: Vec<u8> = Vec::new();
    let mut hours: Option<Hours> = None;
    let mut when_done = false;
    let typed_days_given = a.days.is_some() || a.days_text.is_some();
    if typed_days_given || a.hours.is_some() {
        if let Some(d) = &a.days {
            days = d.clone();
        }
        if let Some(t) = &a.days_text {
            days = typed_days(t);
            said.push(' ');
            said.push_str(t);
        }
        if days.iter().any(|d| !(1..=7).contains(d)) {
            return ask_when(Some("Days run from Monday to Sunday."));
        }
        days.sort_unstable();
        days.dedup();
        if let Some(h) = &a.hours {
            let (Some(from), Some(to)) = (typed_clock(&h.from), typed_clock(&h.to)) else {
                return ask_when(Some(
                    "I could not read those times. Type them like 8am and 5pm.",
                ));
            };
            if from == to {
                return ask_when(Some("The hours must start and end at different times."));
            }
            said.push_str(&format!(" {} {}", h.from, h.to));
            hours = Some(Hours {
                from_min: from,
                to_min: to,
                zone: h.zone,
                utc_offset_min: if h.zone == Zone::NewYork { -300 } else { 0 },
            });
        }
        if needs_when && days.is_empty() && hours.is_none() {
            return ask_when(Some("This rule needs days or hours."));
        }
        when_done = true;
    }

    // A schedule is nothing without its days and hours: ask them before anything else.
    if needs_when && !when_done && base.is_none() {
        return ask_when(None);
    }

    // 3. What happens.
    let (pause_ok, strong_ok) = action_caps(metric);
    let action = if is_holding(metric) {
        Action::CloseTrades
    } else if let Some(x) = a.action {
        if let Action::PauseMinutes(n) = x {
            said.push_str(&format!(" {n} minutes"));
        }
        x
    } else if let Some(r) = &base {
        r.action
    } else if !pause_ok && !strong_ok {
        Action::Refuse
    } else if let (Some(m), true) = (sc.pause, pause_ok) {
        Action::PauseMinutes(m)
    } else if sc.stop_day && strong_ok {
        Action::StopForDay
    } else {
        return ask_action(metric);
    };

    // 4. Markets.
    let symbols: Vec<String> = if let Some(list) = &a.symbols {
        let mut out: Vec<String> = Vec::new();
        for t in list {
            match typed_market(t) {
                Some(s) => {
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
                None => return ask_markets_again(),
            }
        }
        out
    } else if let Some(r) = &base {
        r.when.symbols.clone()
    } else if !sc.symbols.is_empty() {
        sc.symbols.clone()
    } else {
        return ask_markets();
    };

    // 5. Days and hours for the cases not asked first.
    if !when_done {
        if is_holding(metric) {
            when_done = true;
        } else if let Some(r) = &base {
            days = r.when.days.clone();
            hours = r.when.hours;
            when_done = true;
        } else if event != rulebook::Event::Entry {
            when_done = true;
        } else if !needs_when && sc.times.len() != 1 && (!sc.days.is_empty() || sc.times.len() == 2)
        {
            days = sc.days.clone();
            if sc.times.len() == 2 {
                hours = Some(Hours {
                    from_min: sc.times[0],
                    to_min: sc.times[1],
                    zone: sc.zone,
                    utc_offset_min: sc.offset,
                });
            }
            when_done = true;
        }
    }
    if is_holding(metric) {
        let to = sc.times.first().copied().unwrap_or(1260);
        hours = Some(Hours {
            from_min: 0,
            to_min: to,
            zone: sc.zone,
            utc_offset_min: sc.offset,
        });
    }
    if !when_done {
        return ask_when(None);
    }

    // 6. Who.
    let who = if let Some(w) = a.who {
        w
    } else if let Some(r) = &base {
        r.when.who
    } else if let Some(w) = sc.who {
        w
    } else {
        return ask_who();
    };

    let rule = Rule {
        id: String::new(),
        note: sentence.chars().take(200).collect(),
        when: When {
            event,
            who,
            symbols,
            days,
            hours,
        },
        limit: Limit {
            metric,
            op: metric.op(),
            value,
            window: rules_english::window_for(metric),
        },
        action,
        since_ms: 0,
        then: vec![],
    };
    if let Err(e) = rule.validate() {
        return Step::Refuse { message: e };
    }
    if !numbers_come_from(&said, &rule) {
        return refuse(
            "A number in this rule is not one you wrote. Type it again, or use the form.",
        );
    }
    let read_back = rulebook::describe(&rule);
    Step::Confirm { rule, read_back }
}

fn ask_markets_again() -> Step {
    Step::AskMarkets {
        question: "I could not read that market. Pick one, or type a ticker like EURUSD.".into(),
        options: MARKET_CHOICES.iter().map(|s| s.to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn answers(v: Value) -> Answers {
        serde_json::from_value(v).expect("answers")
    }

    /// Runs the dialogue to its end: `answers` given up front, then every question answered from `expect`
    /// the way a user who knows what they mean would. Returns the confirmed rule, or the step it stopped at.
    fn run(say: &str, mut a: Answers, expect: &Value) -> Result<Rule, Step> {
        for _ in 0..12 {
            match rule_step(say, &a) {
                Step::Confirm { rule, read_back } => {
                    assert_eq!(
                        read_back,
                        rulebook::describe(&rule),
                        "the read-back is describe(rule)"
                    );
                    assert!(rule.validate().is_ok());
                    return Ok(rule);
                }
                Step::AskKind { options, .. } => {
                    let m: Metric = serde_json::from_value(expect["metric"].clone()).unwrap();
                    assert!(
                        options.iter().any(|o| o.metric == m),
                        "every kind is on the list"
                    );
                    a.metric = Some(m);
                }
                Step::AskValue { .. } => {
                    let v = expect["value"].as_f64().unwrap();
                    a.value = Some(format!("{}", v.abs()));
                }
                Step::AskMarkets { .. } => {
                    a.symbols = Some(
                        expect
                            .get("symbols")
                            .map(|s| serde_json::from_value(s.clone()).unwrap())
                            .unwrap_or_default(),
                    );
                }
                Step::AskWhen { .. } => {
                    a.days = Some(
                        expect
                            .get("days")
                            .map(|s| serde_json::from_value(s.clone()).unwrap())
                            .unwrap_or_default(),
                    );
                    if expect.get("from_min").is_some() {
                        let clock = |m: u64| format!("{}:{:02}", m / 60, m % 60);
                        let zone: Zone = expect
                            .get("zone")
                            .map(|z| serde_json::from_value(z.clone()).unwrap())
                            .unwrap_or(Zone::Fixed);
                        a.hours = Some(HoursAnswer {
                            from: clock(expect["from_min"].as_u64().unwrap()),
                            to: clock(expect["to_min"].as_u64().unwrap()),
                            zone,
                        });
                    }
                }
                Step::AskWho { .. } => {
                    a.who = Some(
                        expect
                            .get("who")
                            .map(|w| serde_json::from_value(w.clone()).unwrap())
                            .unwrap_or(Who::All),
                    )
                }
                Step::AskAction { .. } => {
                    let want: Action = expect
                        .get("action")
                        .map(|x| serde_json::from_value(x.clone()).unwrap())
                        .unwrap_or(Action::Refuse);
                    a.action = Some(want);
                }
                Step::AskSameDay { .. } => a.same_day = Some(true),
                s @ Step::Refuse { .. } => return Err(s),
            }
        }
        panic!("the dialogue did not end for {say:?}");
    }

    fn check(say: &str, a: Value, expect: Value) {
        let got =
            run(say, answers(a), &expect).unwrap_or_else(|s| panic!("{say:?} stopped at {s:?}"));
        assert!(
            crate::rules_grammar::matches_full(&got, &expect).unwrap(),
            "{say:?}: wanted {expect}, got {}",
            rulebook::describe(&got)
        );
    }

    #[test]
    fn dialogues_reach_the_labelled_rule() {
        let table: Vec<(&str, Value, Value)> = vec![
            // The sentence is read whole: no questions.
            (
                "never risk more than 1% a trade",
                json!({}),
                json!({"metric": "risk_pct", "value": 1}),
            ),
            (
                "max 3 trades a day",
                json!({}),
                json!({"metric": "trades_day", "value": 3, "who": "own"}),
            ),
            // Metric chosen, value typed.
            (
                "don't risk too much on each trade",
                json!({"metric": "risk_pct", "value": "1"}),
                json!({"metric": "risk_pct", "value": 1}),
            ),
            (
                "keep my risk small",
                json!({"metric": "risk_pct", "value": "0.5%"}),
                json!({"metric": "risk_pct", "value": 0.5}),
            ),
            (
                "be careful with size",
                json!({"metric": "lots", "value": "0.02"}),
                json!({"metric": "lots", "value": 0.02}),
            ),
            (
                "one at a time on each market",
                json!({"metric": "open_trades_symbol", "value": "one"}),
                json!({"metric": "open_trades_symbol", "value": 1}),
            ),
            (
                "not too many open",
                json!({"metric": "open_trades", "value": "3"}),
                json!({"metric": "open_trades", "value": 3}),
            ),
            (
                "limit my daily attempts",
                json!({"metric": "trades_day", "value": "4"}),
                json!({"metric": "trades_day", "value": 4}),
            ),
            (
                "I give myself time after a hit",
                json!({"metric": "minutes_since_loss", "value": "20 minutes"}),
                json!({"metric": "minutes_since_loss", "value": 20}),
            ),
            (
                "cool off after a loss",
                json!({"metric": "minutes_since_loss", "value": "an hour"}),
                json!({"metric": "minutes_since_loss", "value": 60}),
            ),
            (
                "give gold a rest after it hurts me",
                json!({"metric": "minutes_since_loss_symbol", "value": "15", "symbols": ["XAUUSD"]}),
                json!({"metric": "minutes_since_loss_symbol", "value": 15, "symbols": ["XAUUSD"]}),
            ),
            (
                "I want a good payout",
                json!({"metric": "reward_risk", "value": "2.5"}),
                json!({"metric": "reward_risk", "value": 2.5}),
            ),
            (
                "I want a good payout, always",
                json!({"metric": "reward_risk", "value": "1:2"}),
                json!({"metric": "reward_risk", "value": 2}),
            ),
            (
                "avoid wide spreads",
                json!({"metric": "spread_pips", "value": "30"}),
                json!({"metric": "spread_pips", "value": 30}),
            ),
            (
                "stay out around news",
                json!({"metric": "minutes_to_news", "value": "20"}),
                json!({"metric": "minutes_to_news", "value": 20}),
            ),
            (
                "trade with the bigger picture",
                json!({"metric": "with_trend", "value": "4"}),
                json!({"metric": "with_trend", "value": 4}),
            ),
            // Action asked: stop for the day, a pause, refuse.
            (
                "when I lose a few, I am done",
                json!({"metric": "losses_day", "value": "3", "action": "stop_for_day"}),
                json!({"metric": "losses_day", "value": 3, "action": "stop_for_day"}),
            ),
            (
                "after some losses in a row",
                json!({"metric": "loss_streak", "value": "2", "action": {"pause_minutes": 60}}),
                json!({"metric": "loss_streak", "value": 2, "action": {"pause_minutes": 60}}),
            ),
            (
                "after some losses in a row, nothing more",
                json!({"metric": "loss_streak", "value": "4", "action": "refuse"}),
                json!({"metric": "loss_streak", "value": 4}),
            ),
            (
                "if I am down on the day",
                json!({"metric": "day_pnl_pct", "value": "3", "action": "stop_for_day"}),
                json!({"metric": "day_pnl_pct", "value": -3, "action": "stop_for_day"}),
            ),
            (
                "if I am down on the day, enough",
                json!({"metric": "day_pnl_pct", "value": "-2.5", "action": "refuse"}),
                json!({"metric": "day_pnl_pct", "value": -2.5}),
            ),
            (
                "if the week goes badly",
                json!({"metric": "week_pnl_pct", "value": "5", "action": "refuse"}),
                json!({"metric": "week_pnl_pct", "value": -5}),
            ),
            (
                "when I fall from my best",
                json!({"metric": "drawdown_pct", "value": "10", "action": {"pause_minutes": 30}}),
                json!({"metric": "drawdown_pct", "value": 10, "action": {"pause_minutes": 30}}),
            ),
            (
                "some wins in a row",
                json!({"metric": "win_streak", "value": "5", "action": "stop_for_day"}),
                json!({"metric": "win_streak", "value": 5, "action": "stop_for_day"}),
            ),
            // The action is in the sentence: not asked.
            (
                "after losses in a row, take a 40 minute timeout",
                json!({"metric": "loss_streak", "value": "2"}),
                json!({"metric": "loss_streak", "value": 2, "action": {"pause_minutes": 40}}),
            ),
            (
                "after losses in a day I stop for the day",
                json!({"metric": "losses_day", "value": "4"}),
                json!({"metric": "losses_day", "value": 4, "action": "stop_for_day"}),
            ),
            // Markets, who, days and hours from the answers.
            (
                "never too big",
                json!({"metric": "lots", "value": "0.1", "symbols": ["gold", "bitcoin"]}),
                json!({"metric": "lots", "value": 0.1, "symbols": ["XAUUSD", "BTCUSD"]}),
            ),
            (
                "never too big on the robots",
                json!({"metric": "lots", "value": "0.05"}),
                json!({"metric": "lots", "value": 0.05, "who": "auto"}),
            ),
            (
                "small risk on my own trades",
                json!({"metric": "risk_pct", "value": "1"}),
                json!({"metric": "risk_pct", "value": 1, "who": "own"}),
            ),
            (
                "small risk on fridays",
                json!({"metric": "risk_pct", "value": "0.5", "days": [5]}),
                json!({"metric": "risk_pct", "value": 0.5, "days": [5]}),
            ),
            (
                "small risk early in the week",
                json!({"metric": "risk_pct", "value": "1", "days_text": "monday to wednesday"}),
                json!({"metric": "risk_pct", "value": 1, "days": [1, 2, 3]}),
            ),
            (
                "small risk at the open",
                json!({"metric": "risk_pct", "value": "0.5", "hours": {"from": "9:30", "to": "10:30", "zone": "new_york"}}),
                json!({"metric": "risk_pct", "value": 0.5, "from_min": 570, "to_min": 630, "zone": "new_york"}),
            ),
            (
                "small size in the afternoon",
                json!({"metric": "lots", "value": "0.1", "hours": {"from": "1pm", "to": "4pm", "zone": "london"}}),
                json!({"metric": "lots", "value": 0.1, "from_min": 780, "to_min": 960, "zone": "london"}),
            ),
            // Schedule rules are asked for their days and hours.
            (
                "I should keep regular hours",
                json!({"metric": "outside_hours", "hours": {"from": "8am", "to": "5pm"}}),
                json!({"metric": "outside_hours", "value": 1, "from_min": 480, "to_min": 1020}),
            ),
            (
                "not on certain days",
                json!({"metric": "outside_hours", "days_text": "weekdays"}),
                json!({"metric": "outside_hours", "value": 1, "days": [1, 2, 3, 4, 5]}),
            ),
            // Flags, stops and holding need no number.
            (
                "every trade must be protected",
                json!({"metric": "has_stop"}),
                json!({"metric": "has_stop", "value": 0}),
            ),
            (
                "never loosen what protects me",
                json!({"metric": "stop_further"}),
                json!({"metric": "stop_further", "value": 1}),
            ),
            (
                "never go home with trades",
                json!({"metric": "holding_overnight"}),
                json!({"metric": "holding_overnight", "value": 1, "from_min": 0, "to_min": 1260, "action": "close_trades"}),
            ),
            (
                "close it all before the break, by 4pm",
                json!({"metric": "holding_weekend"}),
                json!({"metric": "holding_weekend", "value": 1, "from_min": 0, "to_min": 960, "action": "close_trades"}),
            ),
            (
                "don't make a bad position worse",
                json!({"metric": "add_to_loser"}),
                json!({"metric": "add_to_loser", "value": 1}),
            ),
        ];
        assert!(table.len() >= 30, "{} dialogues", table.len());
        for (say, a, expect) in table {
            check(say, a, expect);
        }
    }

    #[test]
    fn the_hard_sentences_reach_their_label_when_the_user_picks_the_metric() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("rules_model_cases.json")).unwrap();
        let (mut n, mut ok) = (0, 0);
        let mut bad: Vec<String> = vec![];
        for c in cases.iter().filter(|c| !c["expect"].is_null()) {
            let say = c["say"].as_str().unwrap();
            let expect = &c["expect"];
            n += 1;
            // The user picks the metric; everything else is the sentence, then answers from the label.
            let a = Answers {
                metric: serde_json::from_value(expect["metric"].clone()).unwrap(),
                ..Answers::default()
            };
            match run(say, a, expect) {
                Ok(r) if crate::rules_grammar::matches_full(&r, expect).unwrap() => ok += 1,
                Ok(r) => bad.push(format!("WRONG {say:?}: gave {}", rulebook::describe(&r))),
                Err(s) => bad.push(format!("STOPPED {say:?}: {s:?}")),
            }
        }
        println!("hard sentences ended on the labelled rule: {ok} of {n}");
        assert!(ok * 100 >= n * 80, "{ok} of {n}\n{}", bad.join("\n"));
    }

    #[test]
    fn an_unread_sentence_asks_the_kind_with_likely_ones_first() {
        let Step::AskKind {
            options,
            other_label,
            ..
        } = rule_step("I want to keep my losses small", &Answers::default())
        else {
            panic!("should ask the kind")
        };
        assert_eq!(options.len(), 26, "every kind is offered");
        assert_eq!(other_label, "Something else");
        assert!(options[0].likely);
        let first_unlikely = options.iter().position(|o| !o.likely).unwrap();
        assert!(
            options[..first_unlikely].iter().all(|o| o.likely)
                && options[first_unlikely..].iter().all(|o| !o.likely)
        );
        let likely: Vec<Metric> = options
            .iter()
            .filter(|o| o.likely)
            .map(|o| o.metric)
            .collect();
        assert!(likely.contains(&Metric::LossesDay) && likely.contains(&Metric::DayPnlPct));
        let groups: std::collections::BTreeSet<&str> =
            options.iter().map(|o| o.group.as_str()).collect();
        assert_eq!(groups.len(), 6);
        // Hints are a table, so the same words always give the same order.
        assert_eq!(
            rule_step("I want to keep my losses small", &Answers::default()),
            rule_step("I want to keep my losses small", &Answers::default())
        );
        let Step::AskKind { options, .. } = rule_step(
            "be careful around the news and the spread",
            &Answers::default(),
        ) else {
            panic!()
        };
        let likely: Vec<Metric> = options
            .iter()
            .filter(|o| o.likely)
            .map(|o| o.metric)
            .collect();
        assert!(likely.contains(&Metric::MinutesToNews) && likely.contains(&Metric::SpreadPips));
    }

    #[test]
    fn a_missing_number_is_asked_then_checked() {
        let a = Answers {
            metric: Some(Metric::RiskPct),
            ..Answers::default()
        };
        let Step::AskValue { unit, min, max, .. } = rule_step("don't risk too much", &a) else {
            panic!("should ask the value")
        };
        assert_eq!((unit.as_str(), min, max), ("%", 0.01, 20.0));
        // Out of range, not a number, two numbers, or not whole: asked again with the reason, never guessed.
        for bad in ["50", "lots", "1 or 2", "0"] {
            let a = Answers {
                metric: Some(Metric::RiskPct),
                value: Some(bad.into()),
                ..Answers::default()
            };
            assert!(
                matches!(rule_step("don't risk too much", &a), Step::AskValue { .. }),
                "{bad:?}"
            );
        }
        let a = Answers {
            metric: Some(Metric::TradesDay),
            value: Some("2.5".into()),
            ..Answers::default()
        };
        assert!(matches!(
            rule_step("not many trades", &a),
            Step::AskValue { .. }
        ));
        let a = Answers {
            metric: Some(Metric::WithTrend),
            value: Some("3".into()),
            ..Answers::default()
        };
        let Step::AskValue { choices, .. } = rule_step("with the trend", &a) else {
            panic!()
        };
        assert_eq!(choices, vec![1.0, 4.0, 24.0]);
    }

    #[test]
    fn one_question_at_a_time_in_a_fixed_order() {
        let say = "after some losses in a row";
        let mut a = Answers {
            metric: Some(Metric::LossStreak),
            ..Answers::default()
        };
        let mut seen: Vec<&str> = vec![];
        for _ in 0..8 {
            match rule_step(say, &a) {
                Step::AskValue { .. } => {
                    seen.push("value");
                    a.value = Some("3".into());
                }
                Step::AskAction { .. } => {
                    seen.push("action");
                    a.action = Some(Action::StopForDay);
                }
                Step::AskMarkets { .. } => {
                    seen.push("markets");
                    a.symbols = Some(vec![]);
                }
                Step::AskWhen { .. } => {
                    seen.push("when");
                    a.days = Some(vec![]);
                }
                Step::AskWho { .. } => {
                    seen.push("who");
                    a.who = Some(Who::Own);
                }
                Step::Confirm { rule, .. } => {
                    assert_eq!(
                        (rule.limit.value, rule.action, rule.when.who),
                        (3.0, Action::StopForDay, Who::Own)
                    );
                    assert_eq!(seen, vec!["value", "action", "markets", "when", "who"]);
                    return;
                }
                other => panic!("{other:?}"),
            }
        }
        panic!("no end");
    }

    #[test]
    fn invalid_combinations_are_refused_with_a_plain_message() {
        // Closing trades on a rule that is not about holding.
        let a = Answers {
            metric: Some(Metric::RiskPct),
            value: Some("1".into()),
            action: Some(Action::CloseTrades),
            ..Answers::default()
        };
        let Step::Refuse { message } = rule_step("risk 1%", &a) else {
            panic!("should refuse")
        };
        assert!(message.contains("holding"), "{message}");
        // A pause on a rule that cannot pause, stop for the day on one that cannot.
        let a = Answers {
            metric: Some(Metric::Lots),
            value: Some("1".into()),
            action: Some(Action::PauseMinutes(30)),
            ..Answers::default()
        };
        assert!(matches!(rule_step("size", &a), Step::Refuse { .. }));
        let a = Answers {
            metric: Some(Metric::OpenTrades),
            value: Some("1".into()),
            action: Some(Action::StopForDay),
            ..Answers::default()
        };
        assert!(matches!(rule_step("size", &a), Step::Refuse { .. }));
        // A holding rule can only close.
        let a = Answers {
            metric: Some(Metric::HoldingOvernight),
            action: Some(Action::Refuse),
            ..Answers::default()
        };
        assert!(matches!(rule_step("no nights", &a), Step::Refuse { .. }));
        // An empty sentence.
        assert!(matches!(
            rule_step("   ", &Answers::default()),
            Step::Refuse { .. }
        ));
        // A schedule with neither days nor hours is asked again.
        let a = Answers {
            metric: Some(Metric::OutsideHours),
            days: Some(vec![]),
            ..Answers::default()
        };
        assert!(matches!(rule_step("my hours", &a), Step::AskWhen { .. }));
        // Hours that start and end together, or that cannot be read.
        let a = Answers {
            metric: Some(Metric::OutsideHours),
            hours: Some(HoursAnswer {
                from: "8am".into(),
                to: "8am".into(),
                zone: Zone::Fixed,
            }),
            ..Answers::default()
        };
        assert!(matches!(rule_step("my hours", &a), Step::AskWhen { .. }));
        let a = Answers {
            metric: Some(Metric::OutsideHours),
            hours: Some(HoursAnswer {
                from: "soon".into(),
                to: "later".into(),
                zone: Zone::Fixed,
            }),
            ..Answers::default()
        };
        assert!(matches!(rule_step("my hours", &a), Step::AskWhen { .. }));
    }

    #[test]
    fn every_number_in_a_confirmed_rule_is_typed_or_in_the_sentence() {
        // The number check holds on every confirmed rule: here a rule whose sentence has a number, and one typed.
        let a = Answers {
            metric: Some(Metric::RiskPct),
            value: Some("1".into()),
            ..Answers::default()
        };
        let Step::AskMarkets { .. } = rule_step("don't risk too much", &a) else {
            panic!()
        };
        let a = Answers {
            metric: Some(Metric::RiskPct),
            value: Some("1".into()),
            symbols: Some(vec![]),
            days: Some(vec![]),
            who: Some(Who::All),
            ..Answers::default()
        };
        let Step::Confirm { rule, .. } = rule_step("don't risk too much", &a) else {
            panic!()
        };
        assert!(numbers_come_from("don't risk too much 1", &rule));
        assert!(!numbers_come_from("don't risk too much", &rule));
        // A sentence with its own number is never changed by a typed one that disagrees: the typed one is the user's.
        let a = Answers {
            metric: Some(Metric::RiskPct),
            value: Some("2".into()),
            symbols: Some(vec![]),
            days: Some(vec![]),
            who: Some(Who::All),
            ..Answers::default()
        };
        let Step::Confirm { rule, .. } = rule_step("risk 1% a trade", &a) else {
            panic!()
        };
        assert_eq!(rule.limit.value, 2.0);
    }

    #[test]
    fn the_step_serialises_for_the_app() {
        let v = serde_json::to_value(rule_step("hello there", &Answers::default())).unwrap();
        assert_eq!(v["step"], "ask_kind");
        assert_eq!(v["options"][0]["metric"].is_string(), true);
        let a = Answers {
            metric: Some(Metric::Lots),
            ..Answers::default()
        };
        let v = serde_json::to_value(rule_step("size", &a)).unwrap();
        assert_eq!(
            (v["step"].as_str(), v["unit"].as_str()),
            (Some("ask_value"), Some("lots"))
        );
        let v = serde_json::to_value(rule_step(
            "never risk more than 1% a trade",
            &Answers::default(),
        ))
        .unwrap();
        assert_eq!(v["step"], "confirm");
        assert_eq!(v["rule"]["limit"]["metric"], "risk_pct");
        assert!(v["read_back"].as_str().unwrap().contains("1%"));
        let a: Answers =
            serde_json::from_str(r#"{"metric":"lots","value":"1","action":{"pause_minutes":5}}"#)
                .unwrap();
        assert_eq!(a.action, Some(Action::PauseMinutes(5)));
    }

    const CHAIN: &str = "After 2 losses in a row pause for 30 minutes, and if I lose again stop for the day, then close what is open.";

    #[test]
    fn a_rule_with_steps_asks_which_day_again_means() {
        let v = serde_json::to_value(rule_step(CHAIN, &Answers::default())).unwrap();
        assert_eq!(v["step"], "ask_same_day");
        assert_eq!(v["question"], "If I lose again: the same day, or any time?");
        assert_eq!(
            v["options"][0],
            json!({"label": "Same day", "same_day": true})
        );
        assert_eq!(
            v["options"][1],
            json!({"label": "Any time", "same_day": false})
        );
        for (same, want) in [(true, " today:"), (false, "1 more loss:")] {
            let a = Answers {
                same_day: Some(same),
                ..Answers::default()
            };
            let Step::Confirm { rule, read_back } = rule_step(CHAIN, &a) else {
                panic!("{same}")
            };
            assert_eq!(rule.then.len(), 2);
            assert_eq!(rule.then[0].same_day, same);
            assert!(read_back.contains(want), "{read_back}");
            assert!(read_back.ends_with("Then: close all trades"), "{read_back}");
        }
        // A chain that says the day needs no question.
        let said = CHAIN.replace("lose again", "lose again the same day");
        assert!(matches!(
            rule_step(&said, &Answers::default()),
            Step::Confirm { .. }
        ));
        let a: Answers = serde_json::from_str(r#"{"same_day":true}"#).unwrap();
        assert_eq!(a.same_day, Some(true));
    }

    #[test]
    fn a_chain_with_a_step_that_can_never_happen_is_refused_plainly() {
        let s = "after 2 losses in a row stop for the day and if i lose again today pause for 30 minutes";
        let Step::Refuse { message } = rule_step(s, &Answers::default()) else {
            panic!()
        };
        assert!(
            message.contains("trading has already stopped for the day"),
            "{message}"
        );
    }
}
