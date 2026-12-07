//! Carry: the broker's swap, recorded day by day from the live symbol spec,
//! and a backtest that charges only those recorded figures. Swap history is
//! not something a broker hands out, so the backtest refuses any range the
//! recorder did not see; it never falls back to a default or typical swap.

use crate::model::{Bar, Side, SymbolSpec};
use crate::research::setups::{Model, Setup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The ledger key the recorder keeps its figures under.
pub const SWAP_HISTORY_KEY: &str = "swap_history";
/// Days kept per symbol (about three years).
const KEEP_DAYS: usize = 1100;

/// One day's swap for one symbol, in account money per lot per night.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SwapDay {
    pub long: f64,
    pub short: f64,
    /// Weekday (0 Sunday .. 6 Saturday) that charges three nights.
    #[serde(default)]
    pub triple_day: Option<u8>,
}

/// Recorded swaps: symbol -> UTC day (days since 1970) -> figures.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SwapHistory(pub BTreeMap<String, BTreeMap<i64, SwapDay>>);

impl SwapHistory {
    /// Records `spec`'s live swap for the UTC day of `utc_s`. Returns whether
    /// anything new was written (once per symbol per day; unknown swap never).
    pub fn record(&mut self, spec: &SymbolSpec, utc_s: i64) -> bool {
        let (Some(long), Some(short)) = (
            spec.swap_per_lot_night(Side::Buy),
            spec.swap_per_lot_night(Side::Sell),
        ) else {
            return false;
        };
        let day = utc_s.div_euclid(86_400);
        let days = self.0.entry(spec.symbol.clone()).or_default();
        if days.contains_key(&day) {
            return false;
        }
        days.insert(
            day,
            SwapDay {
                long,
                short,
                triple_day: spec.swap.and_then(|s| s.triple_day),
            },
        );
        while days.len() > KEEP_DAYS {
            let first = *days.keys().next().unwrap();
            days.remove(&first);
        }
        true
    }

    fn day(&self, symbol: &str, day: i64) -> Option<&SwapDay> {
        self.0.get(symbol)?.get(&day)
    }

    /// Swap money one lot earned or paid holding `side` from `open_s` to
    /// `close_s` (UTC seconds), one charge per UTC midnight crossed, three on
    /// the triple day. Err names the first night with no recorded figure.
    pub fn held(&self, symbol: &str, side: Side, open_s: i64, close_s: i64) -> Result<f64, String> {
        let mut money = 0.0;
        for day in open_s.div_euclid(86_400)..close_s.div_euclid(86_400) {
            let weekday = (day + 4).rem_euclid(7) as u8; // 1970-01-01 was a Thursday
            if weekday == 0 || weekday == 6 {
                continue;
            } // weekend nights charge nothing: the triple night pays for them
            let d = self
                .day(symbol, day)
                .ok_or_else(|| format!("no recorded swap for {symbol} on {}", date(day)))?;
            let nights = if d.triple_day == Some(weekday) {
                3.0
            } else {
                1.0
            };
            money += nights * if side == Side::Buy { d.long } else { d.short };
        }
        Ok(money)
    }
}

fn date(day: i64) -> String {
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// One carry trade of one lot.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CarryTrade {
    pub side: Side,
    pub open_s: i64,
    pub close_s: i64,
    /// Price result in account money (per lot, at the spec's tick value).
    pub price_money: f64,
    /// Recorded swap earned (+) or paid (-).
    pub swap_money: f64,
}

/// Replays the carry setup on `bars` for `spec.symbol`: a cross enters at the
/// next candle's open, the opposite cross closes, and a side the recorded
/// swap does not pay on the entry day is skipped, as the live desk does. Any
/// candle outside the recorded swap days refuses the whole run.
pub fn backtest(
    bars: &[Bar],
    model: &Model,
    spec: &SymbolSpec,
    history: &SwapHistory,
) -> Result<Vec<CarryTrade>, String> {
    if model.setup != Setup::Carry {
        return Err("this backtest runs the carry setup only".into());
    }
    model.validate()?;
    if !(spec.tick_size > 0.0) || !spec.tick_value.is_finite() {
        return Err("the symbol's tick size or value is unknown".into());
    }
    let (first, last) = match (bars.first(), bars.last()) {
        (Some(a), Some(b)) => (a.time, b.time),
        _ => return Err("no candles".into()),
    };
    for day in first.div_euclid(86_400)..=last.div_euclid(86_400) {
        let weekday = (day + 4).rem_euclid(7);
        if (1..=5).contains(&weekday) && history.day(&spec.symbol, day).is_none() {
            return Err(format!(
                "no recorded swap for {} on {}: carry is only tested on days the broker's swap was recorded",
                spec.symbol,
                date(day)
            ));
        }
    }
    let need = model.bars_needed();
    let per_price = spec.tick_value / spec.tick_size;
    let mut out = Vec::new();
    let mut open: Option<(Side, i64, f64)> = None;
    for i in need..bars.len() {
        let Some(sig) = model.evaluate(&bars[..i]) else {
            continue;
        };
        let at = bars[i];
        if let Some((side, t, price)) = open {
            if sig.side == side {
                continue;
            }
            let sign = if side == Side::Buy { 1.0 } else { -1.0 };
            out.push(CarryTrade {
                side,
                open_s: t,
                close_s: at.time,
                price_money: sign * (at.open - price) * per_price,
                swap_money: history.held(&spec.symbol, side, t, at.time)?,
            });
            open = None;
        }
        let pays = history
            .day(&spec.symbol, at.time.div_euclid(86_400))
            .is_some_and(|d| {
                if sig.side == Side::Buy {
                    d.long > 0.0
                } else {
                    d.short > 0.0
                }
            });
        if pays {
            open = Some((sig.side, at.time, at.open));
        }
    }
    if let (Some((side, t, price)), Some(end)) = (open, bars.last()) {
        // Still open at the end: marked at the last close.
        let sign = if side == Side::Buy { 1.0 } else { -1.0 };
        out.push(CarryTrade {
            side,
            open_s: t,
            close_s: end.time,
            price_money: sign * (end.close - price) * per_price,
            swap_money: history.held(&spec.symbol, side, t, end.time)?,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SwapTerms;

    fn spec(long: f64, short: f64) -> SymbolSpec {
        SymbolSpec {
            symbol: "AUDJPY".into(),
            digits: 3,
            point: 0.001,
            tick_size: 0.001,
            tick_value: 0.0065,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100_000.0,
            swap: Some(SwapTerms {
                long_points: long,
                short_points: short,
                triple_day: Some(3),
            }),
            ..Default::default()
        }
    }
    const MON: i64 = 4 * 86_400 + 86_400 * 7 * 2800; // a Monday, in 2023

    fn bars(days: usize) -> Vec<Bar> {
        // Down for a while, then up: one cross up near the end.
        (0..days)
            .map(|i| {
                let p = if i < days - 15 {
                    100.0 - i as f64 * 0.05
                } else {
                    100.0 - (days - 15) as f64 * 0.05 + (i - (days - 15)) as f64 * 0.8
                };
                Bar {
                    time: MON + i as i64 * 86_400,
                    open: p,
                    high: p + 0.2,
                    low: p - 0.2,
                    close: p,
                    volume: 1.0,
                }
            })
            .collect()
    }
    fn model() -> Model {
        Model {
            setup: Setup::Carry,
            fast: 5,
            slow: 20,
            ..Default::default()
        }
    }

    #[test]
    fn swap_is_money_only_when_the_broker_quoted_it() {
        let s = spec(25.0, -40.0);
        assert!((s.swap_per_lot_night(Side::Buy).unwrap() - 25.0 * 0.0065).abs() < 1e-12);
        assert!(s.swap_per_lot_night(Side::Sell).unwrap() < 0.0);
        let unknown = SymbolSpec { swap: None, ..s };
        assert_eq!(unknown.swap_per_lot_night(Side::Buy), None);
        assert!(
            !SwapHistory::default().record(&unknown, MON),
            "an unknown swap is never recorded"
        );
    }

    #[test]
    fn the_recorder_keeps_one_figure_per_day_and_counts_the_triple_night() {
        let mut h = SwapHistory::default();
        assert!(
            h.record(&spec(10.0, -20.0), MON + 100) && !h.record(&spec(99.0, -20.0), MON + 200)
        );
        for d in 1..3 {
            assert!(h.record(&spec(10.0, -20.0), MON + d * 86_400));
        }
        // Monday to Thursday morning: Mon, Tue, Wed nights; Wednesday (3) is triple.
        let money = h
            .held("AUDJPY", Side::Buy, MON + 3600, MON + 3 * 86_400 + 3600)
            .unwrap();
        assert!((money - 5.0 * 10.0 * 0.0065).abs() < 1e-9, "{money}");
        assert!(
            h.held("AUDJPY", Side::Buy, MON, MON + 5 * 86_400)
                .unwrap_err()
                .contains("no recorded swap")
        );
    }

    #[test]
    fn the_backtest_refuses_without_recorded_swaps() {
        let b = bars(80);
        assert!(
            backtest(&b, &model(), &spec(25.0, -40.0), &SwapHistory::default())
                .unwrap_err()
                .contains("no recorded swap")
        );
    }

    #[test]
    fn the_backtest_refuses_partial_coverage() {
        let b = bars(80);
        let mut h = SwapHistory::default();
        for bar in &b[10..] {
            h.record(&spec(25.0, -40.0), bar.time);
        }
        assert!(
            backtest(&b, &model(), &spec(25.0, -40.0), &h)
                .unwrap_err()
                .contains("no recorded swap")
        );
    }

    #[test]
    fn the_backtest_runs_on_full_coverage_and_takes_only_the_paid_side() {
        let b = bars(80);
        let mut h = SwapHistory::default();
        for bar in &b {
            h.record(&spec(25.0, -40.0), bar.time);
        }
        let trades = backtest(&b, &model(), &spec(25.0, -40.0), &h).unwrap();
        assert!(!trades.is_empty());
        assert!(
            trades.iter().all(|t| t.side == Side::Buy),
            "the short side pays swap here, so it is never taken"
        );
        let mut h2 = SwapHistory::default();
        for bar in &b {
            h2.record(&spec(-25.0, -40.0), bar.time);
        }
        assert!(
            backtest(&b, &model(), &spec(-25.0, -40.0), &h2)
                .unwrap()
                .is_empty(),
            "neither side pays: no trade"
        );
    }
}
