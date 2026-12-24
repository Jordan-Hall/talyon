//! Ready-made strategies: well-known setups written as engine strategies,
//! each tested on every market we trade. The owner picks one, chooses the
//! market, and uses it as it is or opens it in the builder to change it.
//!
//! `strategy_library.json` holds the strategies; `strategy_library_results.json`
//! holds what each did on each market's history and on each timeframe it
//! offers, written by `gd-library` from the bars in data/ (R after an assumed
//! spread and slippage, the same replay as the in-app test, split into halves
//! so an edge that holds shows in both). Both are compiled in, so a phone
//! shows the results without asking anything.
//!
//! A strategy runs on every timeframe that fits its idea (`timeframes`). On
//! another timeframe than its own the candle counts stay as written (a
//! 20-candle breakout is a 20-candle breakout on any timeframe), a
//! higher-timeframe check moves up with it, and `on_timeframe` may change a
//! setting that only makes sense per timeframe (an opening range's length).

use super::strategy::{Backtest, Strategy};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const LIBRARY: &str = include_str!("strategy_library.json");
const RESULTS: &str = include_str!("strategy_library_results.json");
/// What rows did on the years before their own test began: written by
/// `tools/library_untouched_years.py emit`, apart from the results so that
/// testing the library again does not lose it.
const OLDER: &str = include_str!("strategy_library_older_years.json");

/// The markets every library strategy is tested on: what we trade.
pub const MARKETS: &[(&str, &str)] = &[
    ("XAUUSD", "Gold"),
    ("BTCUSD", "Bitcoin"),
    ("NAS100", "Nasdaq 100"),
    ("GER40", "DAX 40"),
    ("SP500", "S&P 500"),
];

/// The FX majors a strategy marked `fx_majors` is tested on as well, on
/// daily candles (backtest v2, S1 and S2).
pub const FX_MAJORS: &[(&str, &str)] = &[
    ("EURUSD", "EUR/USD"),
    ("GBPUSD", "GBP/USD"),
    ("USDJPY", "USD/JPY"),
    ("AUDUSD", "AUD/USD"),
    ("USDCAD", "USD/CAD"),
    ("NZDUSD", "NZD/USD"),
    ("EURJPY", "EUR/JPY"),
    ("GBPJPY", "GBP/JPY"),
];

/// Every market a library strategy may be tested on: [MARKETS], then [FX_MAJORS].
pub fn all_markets() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    MARKETS.iter().chain(FX_MAJORS.iter())
}

fn is_fx_major(symbol: &str) -> bool {
    FX_MAJORS.iter().any(|(m, _)| *m == symbol)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryStrategy {
    pub id: String,
    pub name: String,
    /// Breakout, Trend, Reversal, Session or Levels.
    pub family: String,
    /// One sentence: what it waits for.
    pub line: String,
    /// Entry, stop and target in a line each.
    pub how: Vec<String>,
    /// Where the idea comes from.
    pub origin: String,
    /// Its own timeframe: the one it was written for, shown first.
    pub timeframe: String,
    /// Every timeframe it may run on, shortest first; empty is `timeframe`
    /// alone (as every older file).
    #[serde(default)]
    pub timeframes: Vec<String>,
    /// The markets it is for (our symbols); empty is every market.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markets: Vec<String>,
    /// Also tested on the FX majors ([FX_MAJORS]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fx_majors: bool,
    /// The verdict over every market in a few words, from the walk-forward
    /// over every row: "No proven edge" where none passed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub verdict: String,
    /// The engine strategy, without id or market (set when it is used).
    pub strategy: Strategy,
    /// Changes to `strategy` on a timeframe, as a JSON merge patch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on_timeframe: BTreeMap<String, serde_json::Value>,
    /// What it did on each market, best first, on the timeframe that did best
    /// there (one row a market, as older apps show it); empty until
    /// `gd-library` has run.
    #[serde(default)]
    pub results: Vec<MarketResult>,
    /// Every market on every timeframe it offers, including "no_history"
    /// where there are no candles to test on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_timeframe: Vec<MarketResult>,
    /// The strategy as it runs on each timeframe it offers (see [variant]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variants: BTreeMap<String, Strategy>,
}

impl LibraryStrategy {
    /// The timeframes it offers, its own included.
    pub fn offered(&self) -> Vec<String> {
        if self.timeframes.is_empty() {
            vec![self.timeframe.clone()]
        } else {
            self.timeframes.clone()
        }
    }
    /// True when it is for `symbol`: in `markets`, or any market but the FX
    /// majors when that is empty; the FX majors too when `fx_majors`.
    pub fn for_market(&self, symbol: &str) -> bool {
        (self.fx_majors && is_fx_major(symbol))
            || if self.markets.is_empty() {
                !is_fx_major(symbol)
            } else {
                self.markets.iter().any(|m| m == symbol)
            }
    }
}

/// One library strategy on one market's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MarketResult {
    pub symbol: String,
    pub label: String,
    pub timeframe: String,
    /// Unix seconds of the first and last candle tested.
    pub from: i64,
    pub to: i64,
    pub trades: usize,
    pub wins: usize,
    pub total_r: f64,
    /// Gross winning R over gross losing R; 0 with no losses or no trades.
    pub profit_factor: f64,
    pub max_drawdown_r: f64,
    pub first_half_trades: usize,
    pub first_half_r: f64,
    pub second_half_trades: usize,
    pub second_half_r: f64,
    /// "holds" (profit in both halves), "mixed" (one half), "loses",
    /// "too_few", or "no_history" (no candles of this market and timeframe).
    pub verdict: String,
    /// The running total of R through the test, at most [CURVE_POINTS] points, starting at 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<f64>,
    /// What the R is after: "spread", "spread and swap" or "spread, swap
    /// and commission". Empty on older results and with no history.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub costs: String,
    /// Swap paid (negative) or earned over the test, in R; already in total_r.
    #[serde(default)]
    pub swap_r: f64,
    /// The walk-forward gate's verdict, where it was run (every row since 23 Nov).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk_forward: Option<super::library_walkforward::WalkForward>,
    /// Held in both halves with enough trades and passed the walk-forward
    /// (see [MarketResult::is_proven]): the only rows the app calls proven.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proven: bool,
    /// R by trading session (UK time, by when each trade opened), on
    /// intraday timeframes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<SessionR>,
    /// The same rules on the years before `from`, which nobody picked them
    /// on; `None` where that was not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older_years: Option<OlderYears>,
}

/// A row's trades on the years before its own test began, at the real bid and
/// ask of the time and the market's default swap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct OlderYears {
    pub strategy: String,
    pub symbol: String,
    pub timeframe: String,
    /// The first and last day of it, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    pub trades: usize,
    pub total_r: f64,
    pub profit_factor: f64,
    /// True when it passed the whole test, drift included.
    pub passed: bool,
    /// Why it did not; empty when it passed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Every row that was run on older years.
pub fn older_years() -> Vec<OlderYears> {
    serde_json::from_str(OLDER)
        .expect("strategy_library_older_years.json parses (checked by a test)")
}

/// One session's closed trades in a result (see `backtest_sessions`:
/// "asia", "london", "new_york", then "overlap", which also counts in the
/// London and New York rows).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SessionR {
    pub key: String,
    /// "London (07:00-16:30)".
    pub label: String,
    pub trades: usize,
    pub total_r: f64,
}

/// How many points of the running total a result keeps: enough for a line on a phone.
pub const CURVE_POINTS: usize = 40;

/// [curve] thinned to at most [CURVE_POINTS] points, always keeping the start (0) and the last.
pub fn thin_curve(curve: &[f64]) -> Vec<f64> {
    if curve.is_empty() {
        return Vec::new();
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let n = curve.len();
    let keep = CURVE_POINTS - 1;
    let mut out = vec![0.0];
    if n <= keep {
        out.extend(curve.iter().map(|v| round(*v)));
        return out;
    }
    for i in 1..=keep {
        out.push(round(curve[(i * n).div_ceil(keep) - 1]));
    }
    out
}

/// Fewest closed trades before a result says anything.
pub const MIN_TRADES: usize = 20;
/// See [MarketResult::is_offered].
pub const OFFER_PROFIT_FACTOR: f64 = 1.15;
pub const OFFER_HOLDOUT_TRADES: usize = 5;

impl MarketResult {
    pub fn from_backtest(b: &Backtest, label: &str) -> Self {
        // A half that rounds to 0.0R made nothing: it does not count as held.
        let (first, second) = (
            (b.first_half_r * 10.0).round() / 10.0,
            (b.second_half_r * 10.0).round() / 10.0,
        );
        let verdict = if b.trades < MIN_TRADES {
            "too_few"
        } else if first > 0.0 && second > 0.0 {
            "holds"
        } else if b.total_r > 0.0 || b.first_half_r > 0.0 || b.second_half_r > 0.0 {
            "mixed"
        } else {
            "loses"
        };
        let pf = if b.gross_loss_r > 0.0 {
            b.gross_win_r / b.gross_loss_r
        } else {
            0.0
        };
        let round = |v: f64| (v * 100.0).round() / 100.0;
        Self {
            symbol: b.symbol.clone(),
            label: label.into(),
            timeframe: b.timeframe.clone(),
            from: b.from,
            to: b.to,
            trades: b.trades,
            wins: b.wins,
            total_r: round(b.total_r),
            profit_factor: round(pf),
            max_drawdown_r: round(b.max_drawdown_r),
            first_half_trades: b.first_half_trades,
            first_half_r: round(b.first_half_r),
            second_half_trades: b.second_half_trades,
            second_half_r: round(b.second_half_r),
            verdict: verdict.into(),
            curve: thin_curve(&b.curve),
            costs: costs_line(b),
            swap_r: round(b.swap_r),
            walk_forward: None,
            proven: false,
            older_years: None,
            sessions: if b.timeframe == "D1" {
                Vec::new()
            } else {
                b.by_session
                    .sessions
                    .iter()
                    .map(|s| SessionR {
                        key: s.key.clone(),
                        label: s.label.clone(),
                        trades: s.trades,
                        total_r: round(s.total_r),
                    })
                    .collect()
            },
        }
    }
    /// Held in both halves with [MIN_TRADES]+ trades, and passed the
    /// walk-forward gate (holdout profit factor, decay, deflated Sharpe over
    /// every row tried, Monte Carlo ruin).
    pub fn is_proven(&self) -> bool {
        self.verdict == "holds"
            && self.trades >= MIN_TRADES
            && self.walk_forward.as_ref().is_some_and(|w| w.passed)
    }
    /// A market and timeframe with no candles to test on: nothing to say.
    /// Worth offering: profit in both halves over [MIN_TRADES]+ trades, a
    /// profit factor of [OFFER_PROFIT_FACTOR] after costs, and profit in both
    /// the training span and the last 30% held out, and no loss over the
    /// older years where those were run on [MIN_TRADES]+ trades. It is a
    /// floor, not proof: only [MarketResult::is_proven] counts every row tried.
    pub fn is_offered(&self) -> bool {
        self.verdict == "holds"
            && self.trades >= MIN_TRADES
            && self.profit_factor >= OFFER_PROFIT_FACTOR
            && self.walk_forward.as_ref().is_some_and(|w| {
                w.training_r > 0.0 && w.holdout_r > 0.0 && w.holdout_trades >= OFFER_HOLDOUT_TRADES
            })
            && !self
                .older_years
                .as_ref()
                .is_some_and(|o| o.trades >= MIN_TRADES && o.total_r <= 0.0)
    }

    pub fn no_history(symbol: &str, label: &str, timeframe: &str) -> Self {
        Self {
            symbol: symbol.into(),
            label: label.into(),
            timeframe: timeframe.into(),
            verdict: NO_HISTORY.into(),
            ..Default::default()
        }
    }
    fn rank(&self) -> u8 {
        match self.verdict.as_str() {
            "holds" => 4,
            "mixed" => 3,
            "loses" => 2,
            "too_few" => 1,
            _ => 0,
        }
    }
}

/// What a replay's R is after, in a few words.
fn costs_line(b: &Backtest) -> String {
    match &b.costs {
        None => "spread".into(),
        Some(c) if c.commission_per_lot_side > 0.0 => "spread, swap and commission".into(),
        Some(_) => "spread and swap".into(),
    }
}

/// The verdict of a market and timeframe with no candles.
pub const NO_HISTORY: &str = "no_history";

/// The best of `rows` (one market's timeframes): held before mixed before
/// lost before too few, then the most R. `None` when none was tested.
pub fn best_row(rows: &[MarketResult]) -> Option<MarketResult> {
    rows.iter()
        .filter(|r| r.verdict != NO_HISTORY)
        .max_by(|a, b| {
            a.rank()
                .cmp(&b.rank())
                .then(a.total_r.total_cmp(&b.total_r))
        })
        .cloned()
}

/// Timeframes from shortest to longest, for ordering.
fn tf_order(tf: &str) -> usize {
    ["M1", "M5", "M15", "M30", "H1", "H4", "D1"]
        .iter()
        .position(|t| *t == tf)
        .unwrap_or(99)
}

/// The timeframe a higher-timeframe check reads when the strategy runs on `tf`.
pub fn higher_timeframe(tf: &str) -> Option<&'static str> {
    Some(match tf {
        "M1" => "M15",
        "M5" => "M30",
        "M15" => "H1",
        "M30" => "H4",
        "H1" => "H4",
        "H4" => "D1",
        _ => return None,
    })
}

fn merge(into: &mut serde_json::Value, patch: &serde_json::Value) {
    match (into, patch) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            for (k, v) in b {
                if v.is_null() {
                    a.remove(k);
                } else {
                    merge(a.entry(k.clone()).or_insert(serde_json::Value::Null), v);
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

/// `s` as it runs on `tf`: its `on_timeframe` changes, the timeframe set and
/// a higher-timeframe check moved above it. `None` when `tf` is not offered.
pub fn variant(s: &LibraryStrategy, tf: &str) -> Option<Strategy> {
    if !s.offered().iter().any(|t| t == tf) {
        return None;
    }
    let mut v = serde_json::to_value(&s.strategy).ok()?;
    if let Some(patch) = s.on_timeframe.get(tf) {
        merge(&mut v, patch);
    }
    v["timeframe"] = serde_json::Value::String(tf.into());
    if let Some(list) = v.get_mut("confirmations").and_then(|c| c.as_array_mut()) {
        for c in list.iter_mut().filter(|c| c["kind"] == "htf_bias") {
            c["timeframe"] = serde_json::Value::String(higher_timeframe(tf)?.into());
        }
    }
    serde_json::from_value(v).ok()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Results {
    #[serde(default)]
    pub generated: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub results: std::collections::BTreeMap<String, Vec<MarketResult>>,
    /// Each strategy's verdict over every market, where one is set (see
    /// [LibraryStrategy::verdict]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verdicts: BTreeMap<String, String>,
    /// Per market, the UK hours its intraday library strategies made money
    /// in and the sessions where they lost, as a line of data for the UI.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub best_hours: BTreeMap<String, String>,
}

/// The strategies as written, without results.
pub fn strategies() -> Vec<LibraryStrategy> {
    serde_json::from_str(LIBRARY).expect("strategy_library.json parses (checked by a test)")
}

pub fn results() -> Results {
    serde_json::from_str(RESULTS).unwrap_or_default()
}

/// Every strategy in the file with its results, those no longer offered
/// included: `by_timeframe` every market and timeframe, `results` each
/// market's best timeframe (best market first), and the strategy as it runs
/// on each timeframe.
pub fn tested() -> Vec<LibraryStrategy> {
    let r = results();
    let older = older_years();
    strategies()
        .into_iter()
        .map(|mut s| {
            let offered = s.offered();
            let mut rows: Vec<MarketResult> = r
                .results
                .get(&s.id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|m| offered.contains(&m.timeframe) && s.for_market(&m.symbol))
                .collect();
            for m in &mut rows {
                m.older_years = older
                    .iter()
                    .find(|o| {
                        o.strategy == s.id && o.symbol == m.symbol && o.timeframe == m.timeframe
                    })
                    .cloned();
            }
            // A market and timeframe the results never reached reads as no history.
            for (sym, label) in all_markets().filter(|(m, _)| s.for_market(m)) {
                for tf in &offered {
                    if !rows.iter().any(|m| m.symbol == *sym && m.timeframe == *tf) {
                        rows.push(MarketResult::no_history(sym, label, tf));
                    }
                }
            }
            let market_order = |sym: &str| all_markets().position(|(m, _)| *m == sym).unwrap_or(99);
            rows.sort_by_key(|m| (market_order(&m.symbol), tf_order(&m.timeframe)));
            let mut best: Vec<MarketResult> = all_markets()
                .filter_map(|(sym, _)| {
                    let mine: Vec<MarketResult> =
                        rows.iter().filter(|m| m.symbol == *sym).cloned().collect();
                    best_row(&mine)
                })
                .collect();
            best.sort_by(|a, b| b.total_r.total_cmp(&a.total_r));
            s.variants = offered
                .iter()
                .filter_map(|tf| Some((tf.clone(), ready(variant(&s, tf)?))))
                .collect();
            s.timeframes = offered;
            if let Some(v) = r.verdicts.get(&s.id) {
                s.verdict = v.clone();
            }
            s.results = best;
            s.by_timeframe = rows;
            s
        })
        .collect()
}

/// What people are offered: the strategies with at least one market and
/// timeframe worth offering ([MarketResult::is_offered]), on those markets
/// and timeframes alone. The rest stay in the file to be tested again; a copy
/// someone already saved is their own strategy and runs as before.
pub fn library() -> Vec<LibraryStrategy> {
    tested()
        .into_iter()
        .filter_map(|mut s| {
            let kept: Vec<MarketResult> = s
                .by_timeframe
                .iter()
                .filter(|r| r.is_offered())
                .cloned()
                .collect();
            if kept.is_empty() {
                return None;
            }
            s.timeframes
                .retain(|tf| kept.iter().any(|r| r.timeframe == *tf));
            if !s.timeframes.contains(&s.timeframe) {
                let best = best_row(&kept)?;
                s.strategy = variant(&s, &best.timeframe)?;
                s.timeframe = best.timeframe;
            }
            s.variants.retain(|tf, _| s.timeframes.contains(tf));
            s.markets = all_markets()
                .filter(|(m, _)| kept.iter().any(|r| r.symbol == *m))
                .map(|(m, _)| m.to_string())
                .collect();
            s.fx_majors = false;
            s.results = all_markets()
                .filter_map(|(sym, _)| {
                    best_row(
                        &kept
                            .iter()
                            .filter(|r| r.symbol == *sym)
                            .cloned()
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            s.results.sort_by(|a, b| b.total_r.total_cmp(&a.total_r));
            s.by_timeframe = kept;
            Some(s)
        })
        .collect()
}

/// Off and on Alert: a ready-made strategy never starts on Auto.
fn ready(mut st: Strategy) -> Strategy {
    st.enabled = false;
    st.alert = true;
    st
}

/// An engine refusal in the owner's words. The builder never lets these
/// happen; this is the last line, so a raw engine message never reaches him.
pub fn plain_problem(why: &str) -> String {
    let w = why.to_ascii_lowercase();
    let table: &[(&str, &str)] = &[
        (
            "target next_level already stops at a level",
            "The target already goes to the next level, so \"Stop short of a level\" is off for it.",
        ),
        (
            "failed break already aims at a level",
            "A failed break already aims inside the range, so \"Stop short of a level\" is off for it.",
        ),
        (
            "failed break can only be the main entry",
            "A failed break can only be the main entry, not an extra trigger.",
        ),
        (
            "failed break: choose",
            "Choose the day, week or month for the failed break.",
        ),
        (
            "deterministic model sets its own stop",
            "This model sets its own stop and target.",
        ),
        (
            "deterministic model can only be the main entry",
            "This model can only be the main entry.",
        ),
        (
            "moving averages cross: each average",
            "Each moving average is 1 to 500 candles.",
        ),
        (
            "moving averages cross: the slow average",
            "The slow average needs more candles than the fast one.",
        ),
        (
            "moving averages cross: choose",
            "Take buys, sells or both on the moving averages cross.",
        ),
        ("also: at most", "Too many extra triggers."),
        ("within_bars", "\"Within\" is too many candles."),
        (
            "confirmations",
            "One of the confirmations cannot run on this timeframe.",
        ),
        (
            "risk_pct",
            "Risk per trade must be more than 0% and at most 100%.",
        ),
        (
            "session minutes",
            "The trading hours must fall within a day.",
        ),
        (
            "stop:",
            "The stop's settings are outside what the engine allows.",
        ),
        (
            "target:",
            "The target's settings are outside what the engine allows.",
        ),
        (
            "exits: trail behind",
            "Stop behind recent candles: 2 to 250 candles.",
        ),
        (
            "exits: the average to close past",
            "Close past an average: 2 to 250 candles.",
        ),
        (
            "exits: close after",
            "Close after a number of candles: 1 to 250 candles.",
        ),
        (
            "higher timeframe filter",
            "The bigger-trend filter looks back too far. Use a shorter slow average.",
        ),
        (
            "reads more than",
            "These settings look back over too many candles. Use fewer.",
        ),
        (
            "invalid research setup parameters",
            "One of the entry's settings is outside what the engine allows.",
        ),
        (
            "lookback",
            "One of the entry's settings is outside what the engine allows.",
        ),
    ];
    for (k, words) in table {
        if w.contains(k) {
            return (*words).into();
        }
    }
    "This mix of settings cannot run. Change the last thing you set.".into()
}

/// True for a market that trades at weekends.
pub fn trades_weekends(symbol: &str) -> bool {
    let s = symbol.to_ascii_uppercase();
    ["BTC", "ETH", "LTC", "XRP", "SOL"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// Library strategy `id` on its own timeframe, ready to save for `symbol`
/// (see [strategy_on]).
pub fn strategy_for(id: &str, symbol: &str, new_id: &str) -> Option<Strategy> {
    let s = strategies().into_iter().find(|s| s.id == id)?;
    strategy_on(id, symbol, &s.timeframe, new_id)
}

/// Library strategy `id` on `timeframe`, ready to save for `symbol`: its own
/// id, off and on Alert (never Auto), the market set, and every day for
/// crypto (weekdays otherwise). `None` for a timeframe it does not offer.
pub fn strategy_on(id: &str, symbol: &str, timeframe: &str, new_id: &str) -> Option<Strategy> {
    let s = strategies().into_iter().find(|s| s.id == id)?;
    let mut st = ready(variant(&s, timeframe)?);
    st.id = new_id.into();
    st.symbols = vec![symbol.into()];
    st.session.days = if trades_weekends(symbol) {
        [true; 7]
    } else {
        [true, true, true, true, true, false, false]
    };
    Some(st)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_curve_is_thinned_to_a_phone_line_keeping_its_start_and_end() {
        assert!(super::thin_curve(&[]).is_empty());
        assert_eq!(
            super::thin_curve(&[1.0, -0.5, 2.25]),
            vec![0.0, 1.0, -0.5, 2.25]
        );
        let long: Vec<f64> = (1..=500).map(|i| i as f64).collect();
        let thin = super::thin_curve(&long);
        assert_eq!(thin.len(), super::CURVE_POINTS);
        assert_eq!((thin[0], *thin.last().unwrap()), (0.0, 500.0));
    }

    use super::*;

    #[test]
    fn every_library_strategy_is_one_the_engine_accepts_on_every_timeframe_and_market() {
        let lib = strategies();
        assert!(lib.len() >= 8);
        let mut ids = std::collections::HashSet::new();
        for s in &lib {
            assert!(ids.insert(s.id.clone()), "duplicate id {}", s.id);
            assert!(s.id.starts_with("lib_"));
            assert_eq!(s.timeframe, s.strategy.timeframe, "{}", s.id);
            assert_eq!(s.how.len(), 3, "{}: entry, stop and target", s.id);
            let offered = s.offered();
            assert!(
                offered.contains(&s.timeframe),
                "{}: offers its own timeframe",
                s.id
            );
            assert!(
                offered
                    .windows(2)
                    .all(|w| tf_order(&w[0]) < tf_order(&w[1])),
                "{}: shortest first, once each",
                s.id
            );
            for k in s.on_timeframe.keys() {
                assert!(
                    offered.contains(k),
                    "{}: a change for {k}, which it does not offer",
                    s.id
                );
            }
            for m in &s.markets {
                assert!(all_markets().any(|(x, _)| x == m), "{}: {m}", s.id);
            }
            assert!(
                !s.fx_majors || offered.contains(&"D1".to_string()),
                "{}: the FX majors are tested on D1",
                s.id
            );
            for tf in &offered {
                assert!(
                    crate::candles::Timeframe::parse(tf).is_some(),
                    "{}: {tf}",
                    s.id
                );
                for (m, _) in all_markets().filter(|(m, _)| s.for_market(m)) {
                    let st = strategy_on(&s.id, m, tf, "s1")
                        .unwrap_or_else(|| panic!("{} on {tf}", s.id));
                    st.validate_plan()
                        .unwrap_or_else(|e| panic!("{} on {tf}: {e}", s.id));
                    assert_eq!(st.timeframe, *tf);
                    assert!(
                        !st.enabled && st.alert,
                        "{}: off, and on Alert when turned on",
                        s.id
                    );
                    assert!(
                        st.bars_needed() < 5_000,
                        "{} on {tf}: needs {} candles, more than a replay reads",
                        s.id,
                        st.bars_needed()
                    );
                }
            }
        }
    }

    #[test]
    fn on_another_timeframe_the_higher_check_moves_up_and_the_counts_stay() {
        let htf = |st: &Strategy| {
            st.confirmations
                .iter()
                .find_map(|c| match c {
                    crate::rules::confirm::Confirmation::HtfBias { timeframe } => {
                        Some(timeframe.clone())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let h1 = strategy_on("lib_bos_with_trend", "XAUUSD", "H1", "a").unwrap();
        let m15 = strategy_on("lib_bos_with_trend", "XAUUSD", "M15", "a").unwrap();
        assert_eq!((htf(&h1).as_str(), htf(&m15).as_str()), ("H4", "H1"));
        assert_eq!(
            strategy_on("lib_bos_with_trend", "XAUUSD", "H4", "a")
                .map(|s| htf(&s))
                .as_deref(),
            Some("D1")
        );
        let d1 = strategy_on("lib_turtle_breakout", "XAUUSD", "D1", "a").unwrap();
        assert_eq!(
            serde_json::to_value(&d1.entry).unwrap()["model"]["lookback"],
            20,
            "a 20-candle breakout on any timeframe"
        );
        assert!(
            strategy_on("lib_turtle_breakout", "XAUUSD", "M1", "a").is_none(),
            "not offered"
        );
        // a per-timeframe change: the opening range is 15 minutes on M5
        let orb = strategies()
            .into_iter()
            .find(|s| s.id == "lib_orb_us")
            .unwrap();
        let m5 = serde_json::to_value(variant(&orb, "M5").unwrap().entry).unwrap();
        let m15 = serde_json::to_value(variant(&orb, "M15").unwrap().entry).unwrap();
        assert_eq!(
            (
                m5["model"]["session_range_minutes"].as_u64(),
                m15["model"]["session_range_minutes"].as_u64()
            ),
            (Some(15), Some(30))
        );
        assert_eq!(
            m5["model"]["session_zone"], "new_york",
            "the patch keeps the rest of the model"
        );
    }

    #[test]
    fn the_new_systems_are_there_and_read_back_as_saved() {
        let lib = strategies();
        for (id, tfs) in [
            ("lib_turtle_system2", &["D1"][..]),
            ("lib_golden_cross", &["H4", "D1"]),
            ("lib_connors_rsi2", &["H4", "D1"]),
            ("lib_bollinger_squeeze", &["M15", "M30", "H1", "H4", "D1"]),
            ("lib_orb_us", &["M5", "M15"]),
            ("lib_orb_dax", &["M5", "M15"]),
            ("lib_inside_bar", &["H4", "D1"]),
            ("lib_ema_9_21", &["M5", "M15", "M30", "H1"]),
        ] {
            let s = lib
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{id}"));
            assert_eq!(
                s.offered(),
                tfs.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                "{id}"
            );
            for tf in tfs {
                let st = strategy_on(id, "NAS100", tf, "a").unwrap();
                let again: Strategy =
                    serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
                assert_eq!(again, st, "{id} on {tf}");
            }
        }
        assert_eq!(
            lib.iter().find(|s| s.id == "lib_orb_dax").unwrap().markets,
            vec!["GER40".to_string()]
        );
        let turtle = strategy_for("lib_turtle_system2", "XAUUSD", "a").unwrap();
        assert_eq!(
            turtle.exits.as_ref().map(|e| e.trail_bars),
            Some(20),
            "the 20-day exit"
        );
        let connors = strategy_for("lib_connors_rsi2", "XAUUSD", "a").unwrap();
        assert_eq!(
            connors.exits.as_ref().map(|e| e.close_past_average),
            Some(5),
            "out above the 5 average"
        );
    }

    /// The entry models the phone's builder writes for the named systems
    /// (android StrategyBuilder `entryOf`: the engine's defaults left out),
    /// at the library's settings and at the far ends of each setting the
    /// builder lets you step to. Every one is accepted on every timeframe its
    /// system offers; one step past a limit is refused, in plain words.
    #[test]
    fn the_builders_named_systems_are_accepted_at_every_setting_it_offers() {
        use serde_json::json;
        let on = |id: &str, tf: &str, model: serde_json::Value| -> Result<(), String> {
            let mut st = strategy_on(id, "NAS100", tf, "b").unwrap();
            let mut entry = serde_json::to_value(&st.entry).unwrap();
            entry["model"] = model;
            st.entry = serde_json::from_value(entry).map_err(|e| e.to_string())?;
            // The engine checks the main entry's model with the settings
            // (CoreSettings::validate), the rest of the plan here.
            if let crate::rules::strategy::Entry::Research { model } = &st.entry {
                model.validate()?;
            }
            st.validate_plan()
        };
        let cases: [(&str, Vec<serde_json::Value>); 5] = [
            (
                "lib_connors_rsi2",
                vec![
                    json!({"setup": "rsi_pullback", "slow": 200}),
                    json!({"setup": "rsi_pullback", "slow": 13, "rsi_period": 50, "rsi_level": 49.0}),
                    json!({"setup": "rsi_pullback", "slow": 250, "rsi_level": 1.0}),
                ],
            ),
            (
                "lib_bollinger_squeeze",
                vec![
                    json!({"setup": "bollinger_squeeze", "lookback": 20}),
                    json!({"setup": "bollinger_squeeze", "lookback": 200, "band_sd": 0.5, "squeeze_bars": 98}),
                    json!({"setup": "bollinger_squeeze", "lookback": 48, "band_sd": 4.0, "squeeze_bars": 250}),
                    json!({"setup": "bollinger_squeeze", "lookback": 3, "squeeze_bars": 10}),
                ],
            ),
            (
                "lib_inside_bar",
                vec![
                    json!({"setup": "inside_bar_breakout", "fast": 20, "slow": 50}),
                    json!({"setup": "inside_bar_breakout", "fast": 30, "slow": 120}),
                    json!({"setup": "inside_bar_breakout", "fast": 2, "slow": 3}),
                    json!({"setup": "inside_bar_breakout", "fast": 100, "slow": 250}),
                ],
            ),
            (
                "lib_orb_us",
                vec![
                    json!({"setup": "session_breakout", "session_start_utc": 570, "session_range_minutes": 30, "session_zone": "new_york"}),
                    json!({"setup": "session_breakout", "session_start_utc": 570, "session_range_minutes": 15, "session_zone": "new_york"}),
                    json!({"setup": "session_breakout", "session_start_utc": 1425, "session_range_minutes": 15}),
                    json!({"setup": "session_breakout", "session_start_utc": 0, "session_range_minutes": 240, "session_zone": "london"}),
                ],
            ),
            (
                "lib_orb_dax",
                vec![
                    json!({"setup": "session_breakout", "session_start_utc": 480, "session_range_minutes": 30, "session_zone": "london"}),
                    json!({"setup": "session_breakout", "session_start_utc": 480, "session_range_minutes": 15, "session_zone": "london"}),
                ],
            ),
        ];
        for (id, models) in &cases {
            let s = strategies().into_iter().find(|s| s.id == *id).unwrap();
            for tf in s.offered() {
                for m in models {
                    on(id, &tf, m.clone()).unwrap_or_else(|e| panic!("{id} on {tf} with {m}: {e}"));
                }
            }
        }
        // The library's own models are the builder's: nothing left out or added.
        for (id, tf, model) in [
            (
                "lib_connors_rsi2",
                "D1",
                json!({"setup": "rsi_pullback", "slow": 200}),
            ),
            (
                "lib_inside_bar",
                "H4",
                json!({"setup": "inside_bar_breakout", "fast": 30, "slow": 120}),
            ),
            (
                "lib_orb_us",
                "M5",
                json!({"setup": "session_breakout", "session_start_utc": 570, "session_range_minutes": 15, "session_zone": "new_york"}),
            ),
        ] {
            let st = strategy_on(id, "NAS100", tf, "b").unwrap();
            let saved = serde_json::to_value(&st.entry).unwrap()["model"].clone();
            for (k, v) in model.as_object().unwrap() {
                assert_eq!(&saved[k], v, "{id} on {tf}: {k}");
            }
        }
        // One step past what the builder offers is refused, and the words are plain.
        for (id, tf, model) in [
            (
                "lib_connors_rsi2",
                "D1",
                json!({"setup": "rsi_pullback", "slow": 12}),
            ),
            (
                "lib_connors_rsi2",
                "D1",
                json!({"setup": "rsi_pullback", "slow": 200, "rsi_level": 50.0}),
            ),
            (
                "lib_bollinger_squeeze",
                "H1",
                json!({"setup": "bollinger_squeeze", "lookback": 200, "squeeze_bars": 99}),
            ),
            (
                "lib_inside_bar",
                "D1",
                json!({"setup": "inside_bar_breakout", "fast": 50, "slow": 50}),
            ),
            (
                "lib_orb_us",
                "M15",
                json!({"setup": "session_breakout", "session_start_utc": 1425, "session_range_minutes": 30}),
            ),
        ] {
            let why =
                on(id, tf, model.clone()).expect_err(&format!("{id} with {model} is refused"));
            let words = plain_problem(&why);
            assert_ne!(
                words, "This mix of settings cannot run. Change the last thing you set.",
                "{id}: {why}"
            );
            assert!(!words.contains('_'), "{id}: {words}");
        }
    }

    #[test]
    fn results_parse_and_name_only_library_strategies_their_markets_and_timeframes() {
        let r = results();
        let lib = strategies();
        for (id, res) in &r.results {
            let s = lib
                .iter()
                .find(|s| &s.id == id)
                .unwrap_or_else(|| panic!("results for unknown {id}"));
            for m in res {
                assert!(
                    all_markets().any(|(x, _)| *x == m.symbol),
                    "{id}: {}",
                    m.symbol
                );
                // A row for a market taken off its allow-list stays as a record; tested() leaves it out.
                assert!(
                    s.offered().contains(&m.timeframe),
                    "{id}: {} is not offered",
                    m.timeframe
                );
                if m.verdict == NO_HISTORY {
                    assert_eq!(
                        (m.trades, m.total_r, m.from),
                        (0, 0.0, 0),
                        "{id}: no candles, no numbers"
                    );
                }
            }
        }
        for s in tested() {
            let mut seen = std::collections::HashSet::new();
            for m in &s.results {
                assert!(seen.insert(m.symbol.clone()), "{}: one row a market", s.id);
                assert_ne!(m.verdict, NO_HISTORY);
            }
            assert_eq!(
                s.variants
                    .keys()
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>(),
                s.offered().into_iter().collect()
            );
            assert!(s.variants.values().all(|v| !v.enabled && v.alert));
            // Every market it is for, on every timeframe it offers, once.
            let markets = all_markets().filter(|(m, _)| s.for_market(m)).count();
            assert_eq!(
                s.by_timeframe.len(),
                markets * s.offered().len(),
                "{}",
                s.id
            );
            let cells: std::collections::HashSet<_> = s
                .by_timeframe
                .iter()
                .map(|m| (m.symbol.clone(), m.timeframe.clone()))
                .collect();
            assert_eq!(cells.len(), s.by_timeframe.len(), "{}", s.id);
        }
    }

    #[test]
    fn the_best_row_prefers_a_held_result_and_never_one_without_history() {
        let row = |tf: &str, verdict: &str, r: f64| MarketResult {
            symbol: "XAUUSD".into(),
            timeframe: tf.into(),
            verdict: verdict.into(),
            total_r: r,
            trades: 30,
            ..Default::default()
        };
        let rows = vec![
            row("M5", "mixed", 9.0),
            row("H1", "holds", 3.0),
            row("H4", "holds", 2.0),
            MarketResult::no_history("XAUUSD", "Gold", "D1"),
        ];
        assert_eq!(best_row(&rows).unwrap().timeframe, "H1");
        assert_eq!(best_row(&rows[3..]), None);
        assert_eq!(
            MarketResult::no_history("GER40", "DAX 40", "M5").verdict,
            "no_history"
        );
    }

    #[test]
    fn an_older_library_file_without_timeframes_still_reads() {
        let old = r#"{"id":"lib_x","name":"X","family":"Trend","line":"l","how":["a","b","c"],"origin":"o","timeframe":"H1",
            "strategy":{"name":"X","timeframe":"H1","entry":{"kind":"structure_break","kinds":["bos"]}}}"#;
        let s: LibraryStrategy = serde_json::from_str(old).unwrap();
        assert_eq!(s.offered(), vec!["H1".to_string()]);
        assert!(s.for_market("BTCUSD"));
        assert_eq!(variant(&s, "H1").unwrap().timeframe, "H1");
    }

    #[test]
    fn only_strategies_marked_for_the_fx_majors_are_tested_on_them_and_read_on_alert() {
        let lib = strategies();
        let fx: Vec<&str> = lib
            .iter()
            .filter(|s| s.fx_majors)
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(fx, vec!["lib_turtle_system2", "lib_golden_cross"]);
        let gc = lib.iter().find(|s| s.id == "lib_golden_cross").unwrap();
        assert!(gc.for_market("EURUSD") && gc.for_market("XAUUSD") && gc.for_market("GBPJPY"));
        let other = lib
            .iter()
            .find(|s| !s.fx_majors && s.markets.is_empty())
            .unwrap();
        assert!(!other.for_market("EURUSD") && other.for_market("XAUUSD"));
        let st = strategy_for("lib_golden_cross", "USDJPY", "a").unwrap();
        assert!(!st.enabled && st.alert, "never on Auto");
        assert!(
            !st.session.days[5] && st.session.days[0],
            "FX trades weekdays"
        );
        // Verdicts set by the results reach the strategy.
        for s in tested() {
            if let Some(v) = results().verdicts.get(&s.id) {
                assert_eq!(&s.verdict, v);
            }
        }
    }

    /// Each is offered only where reports/multi-asset/RESULTS.md and
    /// PORTFOLIO.md (3 Dec) found it held up: index dip-buying on SP500 and
    /// NAS100, GER40 only for RSI(2) and three red days; the runner on
    /// USDJPY, gold and Bitcoin, not the JPY crosses (they failed the holdout).
    #[test]
    fn library_entries_are_offered_only_on_the_markets_they_were_proven_on() {
        let lib = strategies();
        let on = |id: &str, m: &str| lib.iter().find(|s| s.id == id).unwrap().for_market(m);
        for id in ["lib_turn_of_month_d1", "lib_ibs_reversion_d1"] {
            assert!(on(id, "SP500") && on(id, "NAS100"), "{id}");
            assert!(
                !on(id, "GER40") && !on(id, "XAUUSD") && !on(id, "EURUSD"),
                "{id}"
            );
        }
        for id in ["lib_connors_rsi2_long_d1", "lib_three_red_days_d1"] {
            assert!(
                on(id, "SP500") && on(id, "NAS100") && on(id, "GER40") && !on(id, "XAUUSD"),
                "{id}"
            );
        }
        for m in ["USDJPY", "XAUUSD", "BTCUSD"] {
            assert!(on("lib_turtle_runner", m), "{m}");
        }
        for m in ["EURJPY", "GBPJPY", "GER40", "SP500", "EURUSD"] {
            assert!(!on("lib_turtle_runner", m), "{m}");
        }
        // Offered is never armed.
        for id in [
            "lib_turtle_runner",
            "lib_turn_of_month_d1",
            "lib_ibs_reversion_d1",
        ] {
            let st = strategy_for(
                id,
                if id == "lib_turtle_runner" {
                    "USDJPY"
                } else {
                    "SP500"
                },
                "a",
            )
            .unwrap();
            assert!(!st.enabled, "{id}");
        }
    }

    #[test]
    fn the_23_nov_candidates_are_there_on_their_timeframes() {
        let lib = strategies();
        for (id, tfs) in [
            ("lib_asian_range_london", &["M5", "M15", "M30", "H1"][..]),
            ("lib_orb_london_metals", &["M5", "M15"]),
            ("lib_orb_ny_metals", &["M5", "M15"]),
            ("lib_rsi2_intraday", &["M15", "M30", "H1"]),
            ("lib_inside_bar_intraday", &["M30", "H1"]),
            ("lib_channel_atr_trail", &["M15", "M30"]),
            ("lib_turtle55_intraday", &["H1", "H4"]),
            ("lib_ema_cross_trend", &["M15", "M30", "H1", "H4"]),
            ("lib_trend_pullback_swing", &["H4", "D1"]),
        ] {
            let s = lib
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{id}"));
            assert_eq!(
                s.offered(),
                tfs.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                "{id}"
            );
            assert!(!s.fx_majors, "{id}: no FX candles to test on");
        }
        // The desk's BTC H1 breakout was replayed with them (23 Nov) but is not a library entry: the
        // app has it as its own preset, and the builder has no template for its fixed model.
        assert!(lib.iter().all(|s| s.id != "lib_h1_breakout_btc"));
        // The M5 opening range is 15 minutes, the rest of the model kept.
        let ny = lib.iter().find(|s| s.id == "lib_orb_ny_metals").unwrap();
        let m5 = serde_json::to_value(variant(ny, "M5").unwrap().entry).unwrap();
        assert_eq!(
            (
                m5["model"]["session_range_minutes"].as_u64(),
                m5["model"]["session_zone"].as_str()
            ),
            (Some(15), Some("new_york"))
        );
    }

    #[test]
    fn a_row_that_lost_on_older_years_is_not_offered() {
        let mut r = MarketResult {
            verdict: "holds".into(),
            trades: 100,
            profit_factor: 1.5,
            walk_forward: Some(super::super::library_walkforward::WalkForward {
                training_r: 5.0,
                holdout_r: 5.0,
                holdout_trades: 30,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(r.is_offered(), "not run on older years: as before");
        let older = |trades, total_r| {
            Some(OlderYears {
                trades,
                total_r,
                ..Default::default()
            })
        };
        r.older_years = older(300, -4.8);
        assert!(!r.is_offered());
        r.older_years = older(300, 30.9);
        assert!(r.is_offered(), "thin is not a loss");
        r.older_years = older(MIN_TRADES - 1, -4.8);
        assert!(r.is_offered(), "too few to say");
        // Every row names one in the results file. Some are on markets the
        // strategy no longer lists, so they need not be in `tested`.
        let r = results();
        for o in older_years() {
            assert!(
                r.results.get(&o.strategy).is_some_and(|rows| rows
                    .iter()
                    .any(|m| m.symbol == o.symbol && m.timeframe == o.timeframe)),
                "{} {} {} matches no row",
                o.strategy,
                o.symbol,
                o.timeframe
            );
        }
        // And they reach the rows people see.
        let joined: Vec<MarketResult> = tested()
            .into_iter()
            .flat_map(|s| s.by_timeframe)
            .filter(|m| m.older_years.is_some())
            .collect();
        assert!(!joined.is_empty());
        let dropped: Vec<&MarketResult> = joined
            .iter()
            .filter(|m| {
                let mut before = (*m).clone();
                before.older_years = None;
                before.is_offered() && !m.is_offered()
            })
            .collect();
        assert!(
            !dropped.is_empty(),
            "the check drops rows that were offered"
        );
        println!(
            "{} of {} rows run on older years are no longer offered",
            dropped.len(),
            joined.len()
        );
        for s in library() {
            assert!(s.by_timeframe.iter().all(|m| {
                m.older_years
                    .as_ref()
                    .is_none_or(|o| o.trades < MIN_TRADES || o.total_r > 0.0)
            }));
        }
    }

    #[test]
    fn a_row_is_proven_only_when_it_held_both_halves_and_passed_the_walk_forward() {
        use super::super::library_walkforward::WalkForward;
        let mut r = MarketResult {
            verdict: "holds".into(),
            trades: 40,
            ..Default::default()
        };
        assert!(!r.is_proven(), "no walk-forward, not proven");
        r.walk_forward = Some(WalkForward {
            passed: false,
            ..Default::default()
        });
        assert!(!r.is_proven());
        r.walk_forward = Some(WalkForward {
            passed: true,
            ..Default::default()
        });
        assert!(r.is_proven());
        r.verdict = "mixed".into();
        assert!(
            !r.is_proven(),
            "a gate pass with a losing half is not proven"
        );
        r.verdict = "holds".into();
        r.trades = 19;
        assert!(!r.is_proven(), "too few trades");
        // Every proven row in the compiled results meets the same test.
        for rows in results().results.values() {
            for m in rows {
                assert_eq!(m.proven, m.is_proven(), "{} {}", m.symbol, m.timeframe);
            }
        }
    }

    #[test]
    fn only_what_held_up_is_offered_and_every_offer_can_be_saved() {
        let all = tested();
        let lib = library();
        assert!(!lib.is_empty() && lib.len() < all.len());
        for s in &lib {
            assert!(
                s.by_timeframe.iter().all(MarketResult::is_offered),
                "{}",
                s.id
            );
            assert!(
                s.timeframes.contains(&s.timeframe) && s.strategy.timeframe == s.timeframe,
                "{}",
                s.id
            );
            assert_eq!(
                s.variants
                    .keys()
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>(),
                s.offered().into_iter().collect()
            );
            assert_eq!(s.results.len(), s.markets.len(), "{}", s.id);
            for r in &s.by_timeframe {
                assert!(s.for_market(&r.symbol));
                let st = strategy_on(&s.id, &r.symbol, &r.timeframe, "a").unwrap();
                st.validate_plan()
                    .unwrap_or_else(|e| panic!("{} on {} {}: {e}", s.id, r.symbol, r.timeframe));
            }
        }
        for s in all.iter().filter(|s| !lib.iter().any(|l| l.id == s.id)) {
            assert!(
                !s.by_timeframe.iter().any(MarketResult::is_offered),
                "{} was dropped with a good row",
                s.id
            );
            assert!(
                strategy_for(&s.id, "BTCUSD", "a").is_some(),
                "{}: still runs",
                s.id
            );
        }
    }

    #[test]
    fn crypto_trades_every_day_and_the_rest_weekdays() {
        assert_eq!(
            strategy_for("lib_turtle_breakout", "BTCUSD", "a")
                .unwrap()
                .session
                .days,
            [true; 7]
        );
        assert!(
            !strategy_for("lib_turtle_breakout", "XAUUSD", "a")
                .unwrap()
                .session
                .days[5]
        );
    }

    #[test]
    fn a_verdict_needs_enough_trades_and_both_halves() {
        let mut b = Backtest {
            trades: 30,
            first_half_r: 2.0,
            second_half_r: 1.0,
            total_r: 3.0,
            gross_win_r: 9.0,
            gross_loss_r: 6.0,
            ..Default::default()
        };
        assert_eq!(MarketResult::from_backtest(&b, "Gold").verdict, "holds");
        assert_eq!(MarketResult::from_backtest(&b, "Gold").profit_factor, 1.5);
        b.second_half_r = -1.0;
        b.total_r = 1.0;
        assert_eq!(MarketResult::from_backtest(&b, "Gold").verdict, "mixed");
        b.first_half_r = -1.0;
        b.total_r = -2.0;
        assert_eq!(MarketResult::from_backtest(&b, "Gold").verdict, "loses");
        b.trades = 5;
        assert_eq!(MarketResult::from_backtest(&b, "Gold").verdict, "too_few");
    }

    #[test]
    fn a_result_says_which_costs_its_r_is_after() {
        let mut b = Backtest {
            trades: 30,
            swap_r: -1.234,
            ..Default::default()
        };
        assert_eq!(MarketResult::from_backtest(&b, "Gold").costs, "spread");
        b.costs = Some(super::super::backtest_costs::Costs::default());
        let r = MarketResult::from_backtest(&b, "Gold");
        assert_eq!((r.costs.as_str(), r.swap_r), ("spread and swap", -1.23));
        b.costs = Some(super::super::backtest_costs::Costs {
            commission_per_lot_side: 3.5,
            ..Default::default()
        });
        assert_eq!(
            MarketResult::from_backtest(&b, "Gold").costs,
            "spread, swap and commission"
        );
        assert_eq!(MarketResult::no_history("XAUUSD", "Gold", "M5").costs, "");
    }
}
