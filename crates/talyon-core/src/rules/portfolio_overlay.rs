//! One account, many legs: the closed trades of several (strategy, market,
//! timeframe) replays merged in time order and sized off one shared balance.
//!
//! Each leg's own replay decides its trades (entry, exit, R after costs, the
//! planned risk in price). This pass only decides which of them the shared
//! account could take and at what size:
//! - every entry risks `risk_pct` x the leg's weight of the balance at that
//!   moment (closed trades only; open profit is not counted), turned into
//!   lots at the real quote-to-account rate at entry, rounded down to the lot
//!   step; below the minimum lot the trade is left out;
//! - the net currency exposure cap ([`super::currency_exposure::check`]) and
//!   the account leverage cap (open notional over balance) refuse an entry
//!   against the trades the account already holds;
//! - at equal times exits are taken before entries;
//! - the result is valued at the rate at exit. A trade with no rate at entry
//!   or exit is left out and counted; no rate is ever assumed.
//!
//! It never changes a trade, only takes or skips it. The drawdown is on the
//! closed balance (open trades are not marked), so it reads lower than the
//! worst open-trade drawdown.

use crate::model::{Side, SymbolSpec};
use serde::{Deserialize, Serialize};

/// One closed trade of one leg.
#[derive(Debug, Clone, PartialEq)]
pub struct LegTrade {
    pub leg: usize,
    pub side: Side,
    pub entered: i64,
    pub exited: i64,
    /// R after costs, on the planned risk.
    pub r: f64,
    /// The planned risk in price (entry to initial stop).
    pub risk: f64,
    pub entry: f64,
    /// One unit of quote currency in the account currency at entry and exit.
    pub rate_in: Option<f64>,
    pub rate_out: Option<f64>,
}

/// One leg as the account sees it.
#[derive(Debug, Clone)]
pub struct Leg {
    pub name: String,
    pub symbol: String,
    /// Terms in the quote currency (tick value per lot in quote money).
    pub spec: SymbolSpec,
    /// Multiplies the account's risk % (1 = the base risk).
    pub weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub start_balance: f64,
    pub risk_pct: f64,
    pub compounding: bool,
    /// Net currency exposure cap, % of balance; 0 = off.
    pub currency_cap_pct: f64,
    /// Open notional at most this many times the balance; 0 = off.
    pub max_leverage: f64,
    /// Where the holdout starts (UTC seconds): trades closing before it are
    /// training, at or after it holdout.
    pub holdout_from: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LegResult {
    pub name: String,
    pub symbol: String,
    pub weight: f64,
    /// Trades the leg's own replay made.
    pub signals: usize,
    pub taken: usize,
    pub total_r: f64,
    pub money: f64,
    pub training_r: f64,
    pub holdout_r: f64,
    pub refused_exposure: usize,
    pub refused_leverage: usize,
    pub too_small: usize,
    pub no_rate: usize,
}

/// A stretch of the account (all, training or holdout).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Segment {
    pub from: i64,
    pub to: i64,
    pub trades: usize,
    /// R of the trades taken, each scaled by its leg's weight (R at the base risk).
    pub total_r: f64,
    pub start_balance: f64,
    pub end_balance: f64,
    pub net: f64,
    pub return_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub max_drawdown_money: f64,
    /// Daily returns (every calendar day, flat days count), x sqrt(365).
    pub sharpe: f64,
    /// Gross money won over gross money lost; 0 with no loser.
    pub profit_factor: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MonthRow {
    pub month: String,
    pub profit: f64,
    pub return_pct: f64,
    pub trades: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Verdict {
    pub passed: bool,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortfolioResult {
    pub all: Segment,
    pub training: Segment,
    pub holdout: Segment,
    pub legs: Vec<LegResult>,
    pub monthly: Vec<MonthRow>,
    /// Pearson correlation of the legs' monthly R (zero months count).
    pub correlation: Vec<Vec<f64>>,
    pub verdict: Verdict,
    /// Weighted R of each trade taken, in close order, with its close time
    /// (for the walk-forward gate).
    #[serde(skip)]
    pub taken_r: Vec<(i64, f64)>,
}

struct Held {
    leg: usize,
    trade: usize,
    lots: f64,
    risk_cash: f64,
    notional: f64,
}

/// The holdout gate on the account: training and holdout both make money,
/// the holdout's daily Sharpe is at least 0.5, its profit factor at least
/// 1.1, at least 30 holdout trades, and its drawdown no more than 1.5 times
/// the training drawdown (or 5% when training had almost none).
pub fn judge(training: &Segment, holdout: &Segment) -> Verdict {
    let mut reasons = Vec::new();
    if training.net <= 0.0 {
        reasons.push(format!("training lost money ({:.0})", training.net));
    }
    if holdout.net <= 0.0 {
        reasons.push(format!("holdout lost money ({:.0})", holdout.net));
    }
    if holdout.sharpe < 0.5 {
        reasons.push(format!("holdout Sharpe {:.2} is below 0.5", holdout.sharpe));
    }
    if holdout.profit_factor > 0.0 && holdout.profit_factor < 1.1 {
        reasons.push(format!(
            "holdout profit factor {:.2} is below 1.1",
            holdout.profit_factor
        ));
    }
    if holdout.trades < 30 {
        reasons.push(format!("only {} holdout trades, need 30", holdout.trades));
    }
    let dd_limit = (training.max_drawdown_pct * 1.5).max(5.0);
    if holdout.max_drawdown_pct > dd_limit {
        reasons.push(format!(
            "holdout drawdown {:.1}% is above {:.1}%",
            holdout.max_drawdown_pct, dd_limit
        ));
    }
    Verdict {
        passed: reasons.is_empty(),
        reasons,
    }
}

/// Weights that give each leg the same monthly R volatility in training:
/// 1 / (standard deviation of its monthly R before `holdout_from`),
/// scaled so the weights average 1. A leg with too little training history
/// gets 1. Only training months are read, so nothing is seen ahead.
pub fn volatility_weights(trades: &[LegTrade], legs: usize, holdout_from: i64) -> Vec<f64> {
    let training: Vec<&LegTrade> = trades.iter().filter(|t| t.exited < holdout_from).collect();
    let Some(first) = training.iter().map(|t| t.exited).min() else {
        return vec![1.0; legs];
    };
    let months = month_index(holdout_from - 1) - month_index(first) + 1;
    if months < 6 {
        return vec![1.0; legs];
    }
    let mut series = vec![vec![0.0; months as usize]; legs];
    for t in &training {
        series[t.leg][(month_index(t.exited) - month_index(first)) as usize] += t.r;
    }
    let inv: Vec<Option<f64>> = series
        .iter()
        .map(|s| {
            let (_, sd) = mean_sd(s);
            (sd > 1e-9).then(|| 1.0 / sd)
        })
        .collect();
    let known: Vec<f64> = inv.iter().flatten().copied().collect();
    if known.is_empty() {
        return vec![1.0; legs];
    }
    let mean = known.iter().sum::<f64>() / known.len() as f64;
    inv.iter().map(|w| w.map_or(1.0, |w| w / mean)).collect()
}

/// Merges the legs' trades into one account (see the module notes).
pub fn run(legs: &[Leg], trades: &[LegTrade], s: &Settings) -> PortfolioResult {
    let mut order: Vec<usize> = (0..trades.len()).collect();
    order.sort_by_key(|&i| (trades[i].entered, trades[i].leg, i));
    let mut out = PortfolioResult {
        legs: legs
            .iter()
            .map(|l| LegResult {
                name: l.name.clone(),
                symbol: l.symbol.clone(),
                weight: l.weight,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    for t in trades {
        out.legs[t.leg].signals += 1;
    }
    let mut balance = s.start_balance;
    let mut open: Vec<Held> = Vec::new();
    // (close time, profit, weighted R)
    let mut closes: Vec<(i64, f64, f64)> = Vec::new();
    let close_until = |until: i64,
                       open: &mut Vec<Held>,
                       balance: &mut f64,
                       out: &mut PortfolioResult,
                       closes: &mut Vec<(i64, f64, f64)>| {
        open.sort_by_key(|h| (trades[h.trade].exited, h.trade));
        while open
            .first()
            .is_some_and(|h| trades[h.trade].exited <= until)
        {
            let h = open.remove(0);
            let t = &trades[h.trade];
            let leg = &legs[h.leg];
            let profit = t.r
                * h.lots
                * t.risk
                * super::backtest_costs::money_per_price(&leg.spec)
                * t.rate_out.unwrap_or(0.0);
            *balance += profit;
            let wr = t.r * leg.weight;
            let lr = &mut out.legs[h.leg];
            lr.taken += 1;
            lr.total_r += t.r;
            lr.money += profit;
            if t.exited < s.holdout_from {
                lr.training_r += t.r
            } else {
                lr.holdout_r += t.r
            }
            closes.push((t.exited, profit, wr));
        }
    };
    for &i in &order {
        let t = &trades[i];
        close_until(t.entered, &mut open, &mut balance, &mut out, &mut closes);
        let leg = &legs[t.leg];
        let (Some(rate_in), Some(_)) = (
            t.rate_in.filter(|r| *r > 0.0),
            t.rate_out.filter(|r| *r > 0.0),
        ) else {
            out.legs[t.leg].no_rate += 1;
            continue;
        };
        let base = if s.compounding {
            balance
        } else {
            s.start_balance
        };
        let budget = base * s.risk_pct * leg.weight / 100.0;
        let Some(lots) = super::backtest_money::lots_for(budget / rate_in, t.risk, &leg.spec)
        else {
            out.legs[t.leg].too_small += 1;
            continue;
        };
        let mpp = super::backtest_costs::money_per_price(&leg.spec);
        let risk_cash = lots * t.risk * mpp * rate_in;
        let notional = lots * t.entry.abs() * mpp * rate_in;
        let book: Vec<(String, Side, f64)> = open
            .iter()
            .map(|h| {
                (
                    legs[h.leg].symbol.clone(),
                    trades[h.trade].side,
                    h.risk_cash,
                )
            })
            .collect();
        if super::currency_exposure::check(
            &book,
            (&leg.symbol, t.side, risk_cash),
            balance,
            s.currency_cap_pct,
        )
        .is_err()
        {
            out.legs[t.leg].refused_exposure += 1;
            continue;
        }
        if s.max_leverage > 0.0
            && open.iter().map(|h| h.notional).sum::<f64>() + notional
                > s.max_leverage * balance.max(0.0)
        {
            out.legs[t.leg].refused_leverage += 1;
            continue;
        }
        open.push(Held {
            leg: t.leg,
            trade: i,
            lots,
            risk_cash,
            notional,
        });
    }
    close_until(i64::MAX, &mut open, &mut balance, &mut out, &mut closes);

    let first = trades.iter().map(|t| t.entered).min().unwrap_or(0);
    let end = trades.iter().map(|t| t.exited).max().unwrap_or(0) + 1;
    out.all = segment(&closes, s.start_balance, first, end);
    out.training = segment(&closes, s.start_balance, first, s.holdout_from.min(end));
    let holdout_start = out.training.end_balance;
    out.holdout = segment(&closes, holdout_start, s.holdout_from.min(end), end);
    out.monthly = monthly(&closes, s.start_balance);
    out.correlation = correlation(trades, legs.len(), first, end);
    out.verdict = judge(&out.training, &out.holdout);
    out.taken_r = closes.iter().map(|c| (c.0, c.2)).collect();
    out
}

/// Correlation of the legs' monthly R over every trade their own replays
/// made (what the strategies do together, before the account's caps).
fn correlation(trades: &[LegTrade], legs: usize, first: i64, end: i64) -> Vec<Vec<f64>> {
    if trades.is_empty() {
        return vec![vec![0.0; legs]; legs];
    }
    let m0 = month_index(first);
    let months = (month_index(end) - m0 + 1).max(1) as usize;
    let mut series = vec![vec![0.0; months]; legs];
    for t in trades {
        series[t.leg][(month_index(t.exited) - m0) as usize] += t.r;
    }
    (0..legs)
        .map(|a| {
            (0..legs)
                .map(|b| {
                    if a == b {
                        1.0
                    } else {
                        pearson(&series[a], &series[b])
                    }
                })
                .collect()
        })
        .collect()
}

/// The closes falling in `from..to` (by close time) replayed from `start`.
fn segment(closes: &[(i64, f64, f64)], start: f64, from: i64, to: i64) -> Segment {
    let part: Vec<&(i64, f64, f64)> = closes.iter().filter(|c| c.0 >= from && c.0 < to).collect();
    let mut seg = Segment {
        from,
        to,
        start_balance: start,
        end_balance: start,
        ..Default::default()
    };
    let (mut balance, mut peak) = (start, start);
    let (mut won, mut lost) = (0.0, 0.0);
    let mut daily: std::collections::BTreeMap<i64, f64> = Default::default();
    for (time, profit, wr) in &part {
        let day = time.div_euclid(86_400);
        *daily.entry(day).or_default() += profit / balance.max(1e-9);
        balance += profit;
        peak = peak.max(balance);
        seg.max_drawdown_money = seg.max_drawdown_money.max(peak - balance);
        if peak > 0.0 {
            seg.max_drawdown_pct = seg.max_drawdown_pct.max((peak - balance) / peak * 100.0);
        }
        if *profit >= 0.0 {
            won += profit
        } else {
            lost -= profit
        }
        seg.total_r += wr;
        seg.trades += 1;
    }
    seg.end_balance = balance;
    seg.net = balance - start;
    seg.return_pct = if start > 0.0 {
        seg.net / start * 100.0
    } else {
        0.0
    };
    seg.profit_factor = if lost > 0.0 { won / lost } else { 0.0 };
    let years = (to - from) as f64 / (365.25 * 86_400.0);
    if years > 0.0 && start > 0.0 && balance > 0.0 {
        seg.cagr_pct = ((balance / start).powf(1.0 / years) - 1.0) * 100.0;
    }
    let (d0, d1) = (from.div_euclid(86_400), to.div_euclid(86_400));
    if d1 > d0 + 1 {
        let returns: Vec<f64> = (d0..=d1)
            .map(|d| daily.get(&d).copied().unwrap_or(0.0))
            .collect();
        let (mean, sd) = mean_sd(&returns);
        if sd > 0.0 {
            seg.sharpe = mean / sd * 365f64.sqrt();
        }
    }
    seg
}

fn monthly(closes: &[(i64, f64, f64)], start: f64) -> Vec<MonthRow> {
    let mut rows: Vec<MonthRow> = Vec::new();
    let mut balance = start;
    for (time, profit, _) in closes {
        let month = month_name(*time);
        match rows.last_mut() {
            Some(m) if m.month == month => {
                m.profit += profit;
                m.trades += 1;
            }
            // return_pct holds the month's opening balance until the end
            _ => rows.push(MonthRow {
                month,
                profit: *profit,
                return_pct: balance,
                trades: 1,
            }),
        }
        balance += profit;
    }
    for m in &mut rows {
        m.return_pct = if m.return_pct > 0.0 {
            m.profit / m.return_pct * 100.0
        } else {
            0.0
        };
    }
    rows
}

/// Months since 1970-01 of a UTC second.
fn month_index(utc: i64) -> i64 {
    let (y, m) = civil(utc);
    y * 12 + m as i64 - 1 - 1970 * 12
}

fn month_name(utc: i64) -> String {
    let (y, m) = civil(utc);
    format!("{y:04}-{m:02}")
}

/// (year, month) of a UTC second (Howard Hinnant's civil-from-days).
fn civil(utc: i64) -> (i64, u32) {
    let z = utc.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m)
}

fn mean_sd(xs: &[f64]) -> (f64, f64) {
    if xs.len() < 2 {
        return (xs.first().copied().unwrap_or(0.0), 0.0);
    }
    let mean = xs.iter().sum::<f64>() / xs.len() as f64;
    let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (xs.len() as f64 - 1.0);
    (mean, var.sqrt())
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let (ma, sa) = mean_sd(a);
    let (mb, sb) = mean_sd(b);
    if sa <= 0.0 || sb <= 0.0 || a.len() < 2 {
        return 0.0;
    }
    let cov = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x - ma) * (y - mb))
        .sum::<f64>()
        / (a.len() as f64 - 1.0);
    cov / (sa * sb)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn spec(contract: f64) -> SymbolSpec {
        let mut s = SymbolSpec::xauusd();
        (
            s.tick_size,
            s.tick_value,
            s.volume_min,
            s.volume_step,
            s.volume_max,
        ) = (0.01, 0.01 * contract, 0.01, 0.01, 1000.0);
        s
    }
    fn leg(name: &str, symbol: &str) -> Leg {
        Leg {
            name: name.into(),
            symbol: symbol.into(),
            spec: spec(100_000.0),
            weight: 1.0,
        }
    }
    fn tr(leg: usize, side: Side, entered: i64, exited: i64, r: f64) -> LegTrade {
        LegTrade {
            leg,
            side,
            entered,
            exited,
            r,
            risk: 0.01,
            entry: 1.0,
            rate_in: Some(1.0),
            rate_out: Some(1.0),
        }
    }
    fn settings() -> Settings {
        Settings {
            start_balance: 100_000.0,
            risk_pct: 1.0,
            compounding: true,
            currency_cap_pct: 0.0,
            max_leverage: 0.0,
            holdout_from: i64::MAX,
        }
    }

    #[test]
    fn equity_is_shared_and_compounds_across_legs() {
        // Leg 0 wins 1R (+1,000), then leg 1 risks 1% of 101,000.
        let legs = [leg("a", "EURUSD"), leg("b", "AUDUSD")];
        let trades = [
            tr(0, Side::Buy, 0, DAY, 1.0),
            tr(1, Side::Buy, 2 * DAY, 3 * DAY, -1.0),
        ];
        let r = run(&legs, &trades, &settings());
        assert!(
            (r.legs[0].money - 1_000.0).abs() < 1e-6,
            "{}",
            r.legs[0].money
        );
        assert!(
            (r.legs[1].money + 1_010.0).abs() < 1e-6,
            "{}",
            r.legs[1].money
        );
        assert!((r.all.end_balance - 99_990.0).abs() < 1e-6);
        assert_eq!(r.all.trades, 2);
    }

    #[test]
    fn an_exit_at_the_same_time_frees_room_before_the_entry() {
        // Cap 1.5%: two 1% USD shorts would breach it, but the first closes as the second opens.
        let legs = [leg("a", "EURUSD"), leg("b", "GBPUSD")];
        let s = Settings {
            currency_cap_pct: 1.5,
            ..settings()
        };
        let trades = [
            tr(0, Side::Buy, 0, DAY, 1.0),
            tr(1, Side::Buy, DAY, 2 * DAY, 1.0),
        ];
        let r = run(&legs, &trades, &s);
        assert_eq!(r.legs[1].refused_exposure, 0);
        assert_eq!(r.legs[1].taken, 1);
    }

    #[test]
    fn the_currency_cap_refuses_a_second_short_of_the_same_currency() {
        let legs = [leg("a", "EURUSD"), leg("b", "GBPUSD"), leg("c", "USDJPY")];
        let s = Settings {
            currency_cap_pct: 1.5,
            ..settings()
        };
        let trades = [
            tr(0, Side::Buy, 0, 5 * DAY, 1.0),       // short USD 1%
            tr(1, Side::Buy, DAY, 6 * DAY, 1.0),     // short USD again: 2% > 1.5%, refused
            tr(2, Side::Buy, 2 * DAY, 7 * DAY, 1.0), // long USD: brings it back toward zero, taken
        ];
        let r = run(&legs, &trades, &s);
        assert_eq!(
            (r.legs[0].taken, r.legs[1].taken, r.legs[2].taken),
            (1, 0, 1)
        );
        assert_eq!(r.legs[1].refused_exposure, 1);
    }

    #[test]
    fn the_leverage_cap_counts_every_open_leg() {
        // 1% risk on a 0.01 stop at price 1.0 = 1 lot = 100,000 notional = 1x the balance.
        let legs = [leg("a", "EURUSD"), leg("b", "AUDUSD")];
        let s = Settings {
            max_leverage: 1.5,
            ..settings()
        };
        let trades = [
            tr(0, Side::Buy, 0, 5 * DAY, 1.0),
            tr(1, Side::Buy, DAY, 6 * DAY, 1.0),
        ];
        let r = run(&legs, &trades, &s);
        assert_eq!(r.legs[0].taken, 1);
        assert_eq!(r.legs[1].refused_leverage, 1);
    }

    #[test]
    fn quote_money_is_sized_at_the_entry_rate_and_valued_at_the_exit_rate() {
        // USDJPY: risk 1 yen-price on 100,000 units; 1 JPY = 0.01 USD at entry, 0.008 at exit.
        let legs = [Leg {
            name: "jpy".into(),
            symbol: "USDJPY".into(),
            spec: spec(100_000.0),
            weight: 1.0,
        }];
        let t = LegTrade {
            leg: 0,
            side: Side::Buy,
            entered: 0,
            exited: DAY,
            r: 1.0,
            risk: 1.0,
            entry: 150.0,
            rate_in: Some(0.01),
            rate_out: Some(0.008),
        };
        let r = run(&legs, &[t], &settings());
        // Budget 1,000 USD = 100,000 JPY -> 1 lot; 1R = 100,000 JPY = 800 USD at exit.
        assert!(
            (r.legs[0].money - 800.0).abs() < 1e-6,
            "{}",
            r.legs[0].money
        );
        let none = LegTrade {
            leg: 0,
            side: Side::Buy,
            entered: 0,
            exited: DAY,
            r: 1.0,
            risk: 1.0,
            entry: 150.0,
            rate_in: None,
            rate_out: Some(0.008),
        };
        assert_eq!(run(&legs, &[none], &settings()).legs[0].no_rate, 1);
    }

    #[test]
    fn a_trade_below_the_minimum_lot_is_left_out() {
        let mut l = leg("idx", "NAS100");
        l.spec = spec(1.0);
        l.spec.volume_min = 0.1;
        // 1% of 1,000 = 10 USD on a 200-point stop at 1 USD/point = 0.05 lots < 0.1.
        let t = LegTrade {
            leg: 0,
            side: Side::Buy,
            entered: 0,
            exited: DAY,
            r: 1.0,
            risk: 200.0,
            entry: 20_000.0,
            rate_in: Some(1.0),
            rate_out: Some(1.0),
        };
        let r = run(
            &[l],
            &[t],
            &Settings {
                start_balance: 1_000.0,
                ..settings()
            },
        );
        assert_eq!((r.legs[0].too_small, r.legs[0].taken), (1, 0));
    }

    #[test]
    fn the_weight_scales_the_risk() {
        let mut l = leg("a", "EURUSD");
        l.weight = 0.5;
        let r = run(&[l], &[tr(0, Side::Buy, 0, DAY, 1.0)], &settings());
        assert!((r.legs[0].money - 500.0).abs() < 1e-6);
        assert!((r.all.total_r - 0.5).abs() < 1e-9);
    }

    #[test]
    fn training_and_holdout_split_at_the_cut_and_chain_balances() {
        let legs = [leg("a", "EURUSD")];
        let trades: Vec<LegTrade> = (0..10)
            .map(|i| {
                tr(
                    0,
                    Side::Buy,
                    i * 30 * DAY,
                    i * 30 * DAY + DAY,
                    if i % 2 == 0 { 2.0 } else { -1.0 },
                )
            })
            .collect();
        let s = Settings {
            holdout_from: 150 * DAY,
            ..settings()
        };
        let r = run(&legs, &trades, &s);
        assert_eq!(r.training.trades + r.holdout.trades, 10);
        assert_eq!(r.training.trades, 5);
        assert!((r.holdout.start_balance - r.training.end_balance).abs() < 1e-6);
        assert!((r.holdout.end_balance - r.all.end_balance).abs() < 1e-6);
        assert_eq!(r.monthly.iter().map(|m| m.trades).sum::<usize>(), 10);
    }

    #[test]
    fn volatility_weights_use_training_only_and_average_one() {
        // Leg 0 swings 2R a month, leg 1 swings 1R: leg 1 gets twice leg 0's weight.
        let mut trades = Vec::new();
        for m in 0..12 {
            let t = m * 31 * DAY;
            trades.push(tr(
                0,
                Side::Buy,
                t,
                t + DAY,
                if m % 2 == 0 { 2.0 } else { -2.0 },
            ));
            trades.push(tr(
                1,
                Side::Buy,
                t,
                t + DAY,
                if m % 2 == 0 { 1.0 } else { -1.0 },
            ));
        }
        // A wild holdout trade on leg 1 must not change anything.
        trades.push(tr(1, Side::Buy, 400 * DAY, 401 * DAY, 50.0));
        let w = volatility_weights(&trades, 2, 380 * DAY);
        assert!((w[1] / w[0] - 2.0).abs() < 1e-6, "{w:?}");
        assert!(((w[0] + w[1]) / 2.0 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn correlation_reads_monthly_r() {
        let legs = [leg("a", "EURUSD"), leg("b", "AUDUSD"), leg("c", "USDCAD")];
        let mut trades = Vec::new();
        for m in 0..6 {
            let t = m * 31 * DAY;
            let r = if m % 2 == 0 { 1.0 } else { -1.0 };
            trades.push(tr(0, Side::Buy, t, t + DAY, r));
            trades.push(tr(1, Side::Buy, t + 2 * DAY, t + 3 * DAY, r));
            trades.push(tr(2, Side::Buy, t + 4 * DAY, t + 5 * DAY, -r));
        }
        let c = run(&legs, &trades, &settings()).correlation;
        assert!(
            (c[0][1] - 1.0).abs() < 1e-9 && (c[0][2] + 1.0).abs() < 1e-9,
            "{c:?}"
        );
    }

    #[test]
    fn civil_months() {
        assert_eq!(month_name(0), "1970-01");
        assert_eq!(month_name(1_767_225_600), "2026-01"); // 2026-01-01
        assert_eq!(month_index(1_767_225_600) - month_index(1_764_547_200), 1); // from 2025-12-01
    }
}
