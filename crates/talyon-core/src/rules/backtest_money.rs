//! A backtest in money: the closed trades replayed on a starting balance at
//! the strategy's risk %, lots rounded down to the lot step, with or without
//! compounding. From that: the equity and drawdown curves, Sharpe, Sortino,
//! Calmar, SQN and the monthly returns. The R replay decides every trade;
//! this only sizes them, so it never changes which trades there were.

use crate::model::SymbolSpec;
use serde::{Deserialize, Serialize};

/// One closed trade as the money pass needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedTrade {
    /// When it filled and closed (UTC seconds).
    pub entered: i64,
    pub exited: i64,
    /// R after costs, on the planned risk.
    pub r: f64,
    /// The planned risk, entry to initial stop, in price.
    pub risk: f64,
    /// The risk % this trade is sized at; 0 uses the pass's own (a group's
    /// parts may each risk their own).
    pub risk_pct: f64,
}

/// One month's result: "2026-01", the money made and the return on the
/// balance the month began with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MonthReturn {
    pub month: String,
    pub profit: f64,
    pub return_pct: f64,
    pub trades: usize,
}

/// One point of the curves: after the trade that closed at `time`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EquityPoint {
    pub time: i64,
    pub balance: f64,
    /// Below the highest balance so far, in percent (0 at a new high).
    pub drawdown_pct: f64,
}

/// The money results. Ratios are 0 when there are too few trades to say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MoneyResult {
    pub start_balance: f64,
    pub end_balance: f64,
    pub risk_pct: f64,
    pub compounding: bool,
    pub net_profit: f64,
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    pub max_drawdown_money: f64,
    /// The longest time below a high, in days: from the high to getting back
    /// to it, or to the last trade when it never did.
    pub max_drawdown_days: f64,
    /// Money per sized trade, on average.
    pub expectancy: f64,
    /// The most losing trades in a row (by R, every closed trade).
    pub longest_losing_streak: usize,
    /// Per-trade return over its spread, scaled to a year by the trades per
    /// year of the test. Sortino counts only the losing spread.
    pub sharpe: f64,
    pub sortino: f64,
    /// Calendar-day return Sharpe and Sortino across the active test span,
    /// annualised by sqrt(252) (Backtest v2 B6).
    #[serde(default)]
    pub daily_sharpe: f64,
    #[serde(default)]
    pub daily_sortino: f64,
    /// The yearly growth rate over the largest drawdown.
    pub calmar: f64,
    /// System quality number: average R over its spread, times the square
    /// root of the trades (at most 100).
    pub sqn: f64,
    /// Trades sized, and those the balance could not size even at the
    /// minimum lot within the risk (left out of the money results).
    pub trades_sized: usize,
    pub trades_too_small: usize,
    /// Trades left out because no real quote-to-account rate was held at
    /// their entry or exit (only with a conversion, see [`money_with`]).
    pub trades_no_rate: usize,
    /// The currency every money figure here is in: the account's when the
    /// market's terms came from the connected account (its tick value is
    /// already converted), "USD" when the engine fell back to its own preset.
    /// Empty in results saved before it was recorded.
    pub currency: String,
    pub equity: Vec<EquityPoint>,
    pub monthly: Vec<MonthReturn>,
    /// Each closed trade's lots and money, in order (0 lots: too small);
    /// copied onto the trades of the result's sample, not sent twice.
    #[serde(skip)]
    pub trade_lots: Vec<f64>,
    #[serde(skip)]
    pub trade_profit: Vec<f64>,
}

/// How the money pass sizes trades: the balance it starts from (0 means
/// 10,000) and whether each trade risks the balance at its entry
/// (compounding) or the starting balance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MoneySettings {
    pub start_balance: f64,
    pub compounding: bool,
}

/// The currency a backtest's money is in: the account's when the market's
/// spec came from the connected account, else "USD", the currency of the
/// engine's presets (`SymbolSpec::preset`).
pub fn money_currency(account_currency: Option<&str>, spec_from_account: bool) -> String {
    match account_currency.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) if spec_from_account => c.to_ascii_uppercase(),
        _ => "USD".into(),
    }
}

/// The lots for `budget` of risk on a trade risking `risk` in price: rounded
/// down to the lot step, at most the maximum, `None` below the minimum.
pub fn lots_for(budget: f64, risk: f64, spec: &SymbolSpec) -> Option<f64> {
    let per_lot = risk * super::backtest_costs::money_per_price(spec);
    if !(per_lot > 0.0) || !(budget > 0.0) {
        return None;
    }
    let step = if spec.volume_step > 0.0 {
        spec.volume_step
    } else {
        0.01
    };
    let raw = budget / per_lot;
    let lots = ((raw / step) + 1e-9).floor() * step;
    let lots = if spec.volume_max > 0.0 {
        lots.min(spec.volume_max)
    } else {
        lots
    };
    let min = if spec.volume_min > 0.0 {
        spec.volume_min
    } else {
        step
    };
    if lots + 1e-12 < min {
        None
    } else {
        Some((lots / step).round() * step)
    }
}

fn month_of(utc: i64) -> String {
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = utc.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}")
}

fn mean_sd(xs: &[f64]) -> (f64, f64) {
    if xs.is_empty() {
        return (0.0, 0.0);
    }
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    if xs.len() < 2 {
        return (mean, 0.0);
    }
    let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, var.sqrt())
}

/// Replay `trades` (in closing order) on `start` at `risk_pct` of the
/// balance: the starting balance each time, or the balance at entry with
/// `compounding`.
pub fn money(
    trades: &[ClosedTrade],
    spec: &SymbolSpec,
    risk_pct: f64,
    start: f64,
    compounding: bool,
) -> MoneyResult {
    money_with(trades, spec, risk_pct, start, compounding, &|_| Some(1.0))
}

/// [`money`] for a market whose `spec` values money in its quote currency
/// (JPY for USDJPY): `to_account(utc)` is the real rate that turns one unit
/// of quote currency into the account currency at that time. Lots are sized
/// at the rate at entry and the result is valued at the rate at exit. A
/// trade with no rate at either time is left out and counted in
/// `trades_no_rate`; no rate is ever assumed.
pub fn money_with(
    trades: &[ClosedTrade],
    spec: &SymbolSpec,
    risk_pct: f64,
    start: f64,
    compounding: bool,
    to_account: &dyn Fn(i64) -> Option<f64>,
) -> MoneyResult {
    let mut out = MoneyResult {
        start_balance: start,
        end_balance: start,
        risk_pct,
        compounding,
        ..Default::default()
    };
    let mut balance = start;
    let mut peak = start;
    let mut peak_time = trades.first().map_or(0, |t| t.entered);
    let mut streak = 0usize;
    let mut below = false;
    let mut returns = Vec::new();
    let mut rs = Vec::new();
    let mut daily_pnl: std::collections::BTreeMap<i64, (f64, f64)> =
        std::collections::BTreeMap::new();
    for t in trades {
        streak = if t.r < 0.0 { streak + 1 } else { 0 };
        out.longest_losing_streak = out.longest_losing_streak.max(streak);
        let base = if compounding { balance } else { start };
        let pct = if t.risk_pct > 0.0 {
            t.risk_pct
        } else {
            risk_pct
        };
        let rates = to_account(t.entered)
            .zip(to_account(t.exited))
            .filter(|(a, b)| *a > 0.0 && *b > 0.0 && a.is_finite() && b.is_finite());
        let Some((rate_in, rate_out)) = rates else {
            out.trades_no_rate += 1;
            out.trade_lots.push(0.0);
            out.trade_profit.push(0.0);
            continue;
        };
        // The budget in quote currency at the entry's rate.
        let lots = lots_for(base * pct / 100.0 / rate_in, t.risk, spec);
        let Some(lots) = lots else {
            out.trades_too_small += 1;
            out.trade_lots.push(0.0);
            out.trade_profit.push(0.0);
            continue;
        };
        let profit = t.r * lots * t.risk * super::backtest_costs::money_per_price(spec) * rate_out;
        if balance > 0.0 {
            returns.push(profit / balance);
        }
        let exit_day = t.exited.div_euclid(86_400);
        daily_pnl
            .entry(exit_day)
            .and_modify(|e| e.1 += profit)
            .or_insert((balance, profit));
        rs.push(t.r);
        let month = month_of(t.exited);
        match out.monthly.last_mut() {
            Some(m) if m.month == month => {
                m.profit += profit;
                m.trades += 1;
            }
            _ => out.monthly.push(MonthReturn {
                month,
                profit,
                return_pct: balance,
                trades: 1,
            }),
        }
        balance += profit;
        // Below the high until a close gets back to it (that close counts).
        if balance < peak || below {
            out.max_drawdown_days = out
                .max_drawdown_days
                .max((t.exited - peak_time) as f64 / 86_400.0);
        }
        below = balance < peak;
        if balance >= peak {
            peak = balance;
            peak_time = t.exited;
        }
        let dd_money = peak - balance;
        let dd_pct = if peak > 0.0 {
            dd_money / peak * 100.0
        } else {
            0.0
        };
        out.max_drawdown_money = out.max_drawdown_money.max(dd_money);
        out.max_drawdown_pct = out.max_drawdown_pct.max(dd_pct);
        out.equity.push(EquityPoint {
            time: t.exited,
            balance,
            drawdown_pct: dd_pct,
        });
        out.trade_lots.push(lots);
        out.trade_profit.push(profit);
        out.trades_sized += 1;
    }
    // return_pct held the month's opening balance until now
    for m in &mut out.monthly {
        m.return_pct = if m.return_pct > 0.0 {
            m.profit / m.return_pct * 100.0
        } else {
            0.0
        };
    }
    out.end_balance = balance;
    out.net_profit = balance - start;
    out.return_pct = if start > 0.0 {
        out.net_profit / start * 100.0
    } else {
        0.0
    };
    if out.trades_sized > 0 {
        out.expectancy = out.net_profit / out.trades_sized as f64;
    }
    let span_years = match (trades.first(), trades.last()) {
        (Some(a), Some(b)) if b.exited > a.entered => {
            (b.exited - a.entered) as f64 / (365.25 * 86_400.0)
        }
        _ => 0.0,
    };
    if returns.len() >= 2 && span_years > 0.0 {
        let per_year = (returns.len() as f64 / span_years).sqrt();
        let (mean, sd) = mean_sd(&returns);
        if sd > 0.0 {
            out.sharpe = mean / sd * per_year;
        }
        let downside = (returns.iter().map(|r| r.min(0.0).powi(2)).sum::<f64>()
            / (returns.len() as f64 - 1.0))
            .sqrt();
        if downside > 0.0 {
            out.sortino = mean / downside * per_year;
        }
        if start > 0.0 && balance > 0.0 && out.max_drawdown_pct > 0.0 {
            let cagr = ((balance / start).powf(1.0 / span_years) - 1.0) * 100.0;
            out.calmar = cagr / out.max_drawdown_pct;
        }
    }
    if let (Some((&first_day, _)), Some((&last_day, _))) =
        (daily_pnl.first_key_value(), daily_pnl.last_key_value())
    {
        if last_day > first_day {
            let has_weekend = daily_pnl.keys().any(|&d| (d + 3).rem_euclid(7) >= 5);
            let mut daily_returns = Vec::new();
            for day in first_day..=last_day {
                let weekday = (day + 3).rem_euclid(7);
                if !has_weekend && weekday >= 5 {
                    continue;
                }
                let ret = match daily_pnl.get(&day) {
                    Some(&(open_bal, pnl)) if open_bal > 0.0 => pnl / open_bal,
                    _ => 0.0,
                };
                daily_returns.push(ret);
            }
            if daily_returns.len() >= 2 {
                let ann = if has_weekend {
                    365.0_f64.sqrt()
                } else {
                    252.0_f64.sqrt()
                };
                let (d_mean, d_sd) = mean_sd(&daily_returns);
                if d_sd > 0.0 {
                    out.daily_sharpe = d_mean / d_sd * ann;
                }
                let d_down = (daily_returns
                    .iter()
                    .map(|r| r.min(0.0).powi(2))
                    .sum::<f64>()
                    / (daily_returns.len() as f64 - 1.0))
                    .sqrt();
                if d_down > 0.0 {
                    out.daily_sortino = d_mean / d_down * ann;
                }
            }
        }
    }
    if rs.len() >= 2 {
        let (mean, sd) = mean_sd(&rs);
        if sd > 0.0 {
            out.sqn = mean / sd * (rs.len().min(100) as f64).sqrt();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gold() -> SymbolSpec {
        SymbolSpec::xauusd()
    }

    #[test]
    fn money_is_in_the_account_currency_only_when_the_spec_came_from_the_account() {
        assert_eq!(money_currency(Some("GBP"), true), "GBP");
        assert_eq!(money_currency(Some("eur"), true), "EUR");
        // The preset's tick value is in dollars, whatever the account holds.
        assert_eq!(money_currency(Some("GBP"), false), "USD");
        assert_eq!(money_currency(None, false), "USD");
        assert_eq!(money_currency(Some(" "), true), "USD");
    }
    fn trade(day: i64, r: f64) -> ClosedTrade {
        ClosedTrade {
            entered: day * 86_400,
            exited: day * 86_400 + 3600,
            r,
            risk: 10.0,
            risk_pct: 0.0,
        }
    }

    fn usdjpy_in_yen() -> SymbolSpec {
        // Money in the quote currency: 0.001 a tick on 100,000 is 100 yen.
        SymbolSpec {
            symbol: "USDJPY".into(),
            digits: 3,
            point: 0.001,
            tick_size: 0.001,
            tick_value: 100.0,
            contract_size: 100_000.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            reference_price: 150.0,
            ..Default::default()
        }
    }

    #[test]
    fn a_unit_rate_changes_nothing() {
        let g = gold();
        let trades = [trade(20_454, 2.0), trade(20_455, -1.0), trade(20_485, 1.0)];
        assert_eq!(
            money(&trades, &g, 1.0, 10_000.0, true),
            money_with(&trades, &g, 1.0, 10_000.0, true, &|_| Some(1.0))
        );
    }

    #[test]
    fn yen_money_is_converted_once_at_the_real_rate() {
        let s = usdjpy_in_yen();
        // A 0.5-yen stop risks 50,000 yen a lot. 100 USD at 1/150 is 15,000 yen: 0.30 lots.
        let t = ClosedTrade {
            entered: 1_000,
            exited: 2_000,
            r: 2.0,
            risk: 0.5,
            risk_pct: 0.0,
        };
        let m = money_with(&[t], &s, 1.0, 10_000.0, false, &|_| Some(1.0 / 150.0));
        assert_eq!(m.trade_lots, vec![0.3]);
        // +2R is 30,000 yen, 200 USD.
        assert!((m.net_profit - 200.0).abs() < 1e-6, "{}", m.net_profit);
        // Unconverted, 100 "dollars" read as 100 yen cannot buy the minimum lot.
        assert_eq!(money(&[t], &s, 1.0, 10_000.0, false).trades_too_small, 1);
    }

    #[test]
    fn a_trade_with_no_rate_is_left_out_never_guessed() {
        let s = usdjpy_in_yen();
        let a = ClosedTrade {
            entered: 1_000,
            exited: 2_000,
            r: 1.0,
            risk: 0.5,
            risk_pct: 0.0,
        };
        let b = ClosedTrade {
            entered: 5_000,
            exited: 6_000,
            r: 1.0,
            risk: 0.5,
            risk_pct: 0.0,
        };
        let m = money_with(&[a, b], &s, 1.0, 10_000.0, false, &|t| {
            (t < 4_000).then_some(1.0 / 150.0)
        });
        assert_eq!((m.trades_sized, m.trades_no_rate), (1, 1));
        assert_eq!(m.trade_lots, vec![0.3, 0.0]);
        assert!((m.net_profit - 100.0).abs() < 1e-6);
    }

    #[test]
    fn lots_round_down_to_the_step_and_refuse_below_the_minimum() {
        let g = gold();
        // 1% of 10,000 is 100; a 10-dollar stop risks 1,000 a lot: 0.10 lots
        assert_eq!(lots_for(100.0, 10.0, &g), Some(0.1));
        // 104 still buys 0.10, never 0.104
        assert_eq!(lots_for(104.0, 10.0, &g), Some(0.1));
        // 5 cannot buy the 0.01 minimum (10)
        assert_eq!(lots_for(5.0, 10.0, &g), None);
    }

    #[test]
    fn fixed_and_compounding_balances_follow_the_r() {
        let g = gold();
        let trades = [trade(20_454, 2.0), trade(20_455, -1.0), trade(20_485, 1.0)];
        let fixed = money(&trades, &g, 1.0, 10_000.0, false);
        // 100 at risk each time: +200, -100, +100
        assert!(
            (fixed.end_balance - 10_200.0).abs() < 1e-6,
            "{}",
            fixed.end_balance
        );
        assert_eq!(fixed.trade_lots, vec![0.1, 0.1, 0.1]);
        assert!((fixed.max_drawdown_money - 100.0).abs() < 1e-6);
        assert!((fixed.max_drawdown_pct - 100.0 / 10_200.0 * 100.0).abs() < 1e-9);
        // January +100 on 10,000; February +100 on 10,100
        assert_eq!(
            fixed
                .monthly
                .iter()
                .map(|m| m.month.as_str())
                .collect::<Vec<_>>(),
            vec!["2026-01", "2026-02"]
        );
        assert!((fixed.monthly[0].return_pct - 1.0).abs() < 1e-9);
        assert!((fixed.monthly[1].return_pct - 100.0 / 10_100.0 * 100.0).abs() < 1e-9);
        let grown = money(&trades, &g, 1.0, 10_000.0, true);
        // after +200 the balance is 10,200: 1% is 102, still 0.10 lots at the 0.01 step
        assert_eq!(grown.trade_lots[1], 0.1);
        assert!(fixed.sqn > 0.0 && fixed.sharpe > 0.0 && fixed.calmar > 0.0);
        assert_eq!(fixed.equity.len(), 3);
        assert_eq!(fixed.equity[1].time, trades[1].exited);
        // below the high from the first close until the third, 31 days later
        assert!(
            (fixed.max_drawdown_days - 31.0).abs() < 1e-9,
            "{}",
            fixed.max_drawdown_days
        );
        assert_eq!(fixed.longest_losing_streak, 1);
        assert!((fixed.expectancy - 200.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_balance_too_small_for_the_minimum_lot_sizes_nothing() {
        let r = money(&[trade(20_454, 1.0)], &gold(), 0.5, 1_000.0, false);
        assert_eq!((r.trades_sized, r.trades_too_small), (0, 1));
        assert_eq!(r.end_balance, 1_000.0);
    }
}
