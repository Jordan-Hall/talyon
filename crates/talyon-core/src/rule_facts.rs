//! The facts a rule is read with, worked out from an account and a few counts.
//! Pure, so the engine and the browser measure an order the same way: the
//! engine keeps the counts in its ledger, the browser reads them from the
//! broker's own deal history.
use crate::{
    model::{AccountSnapshot, BrokerCommand, Position, Side},
    rulebook::{self, Facts, Metric, Rule},
};
use serde::{Deserialize, Serialize};

/// What has happened to the account so far. Starts of 0 mean "not known", which reads as no change.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Counts {
    /// Equity when the UTC day, and the week from Monday, were first seen.
    pub day_start: f64,
    pub week_start: f64,
    /// The highest equity seen.
    pub peak: f64,
    /// Entries placed by hand today, on every market and on this one.
    pub trades_day: u32,
    pub trades_day_symbol: u32,
    pub losses_day: u32,
    pub loss_streak: u32,
    pub win_streak: u32,
    pub last_loss_ms: Option<i64>,
    pub last_loss_symbol_ms: Option<i64>,
}

/// The clock and the account as every rule reads them.
pub fn account_facts(
    snap: &AccountSnapshot,
    own: bool,
    symbol: &str,
    now: i64,
    c: &Counts,
) -> Facts {
    let pct = |from: f64| {
        if from > 0.0 {
            (snap.equity - from) / from * 100.0
        } else {
            0.0
        }
    };
    let since = |at: Option<i64>| at.map(|ms| (now - ms) as f64 / 60_000.0);
    let day = now.div_euclid(86_400_000);
    Facts {
        own,
        symbol: symbol.to_string(),
        open_trades: snap.positions.len() as u32,
        open_trades_symbol: snap.positions.iter().filter(|p| p.symbol == symbol).count() as u32,
        day_pnl_pct: pct(c.day_start),
        week_pnl_pct: pct(c.week_start),
        drawdown_pct: if c.peak > 0.0 {
            (c.peak - snap.equity) / c.peak * 100.0
        } else {
            0.0
        },
        trades_day: c.trades_day,
        trades_day_symbol: c.trades_day_symbol,
        losses_day: c.losses_day,
        loss_streak: c.loss_streak,
        win_streak: c.win_streak,
        minutes_since_loss: since(c.last_loss_ms),
        minutes_since_loss_symbol: since(c.last_loss_symbol_ms),
        // Thursday 1 Jan 1970 is weekday 4.
        weekday: ((day + 3).rem_euclid(7) + 1) as u8,
        minute_of_day_utc: ((now.div_euclid(60_000)).rem_euclid(1440)) as u32,
        day_utc: day,
        ..Facts::default()
    }
}

/// The parts of a new order the rules read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderShape<'a> {
    pub symbol: &'a str,
    pub buy: bool,
    pub lots: f64,
    /// Where it fills: the price now for a market order, its own price for a waiting one.
    pub entry: f64,
    pub sl: f64,
    pub tp: f64,
}

/// `None` for a command that does not open a trade.
pub fn order_shape<'a>(cmd: &'a BrokerCommand, snap: &AccountSnapshot) -> Option<OrderShape<'a>> {
    match cmd {
        BrokerCommand::Market {
            symbol,
            side,
            volume,
            sl,
            tp,
            ..
        } => {
            let buy = *side == Side::Buy;
            Some(OrderShape {
                symbol,
                buy,
                lots: *volume,
                entry: snap
                    .quotes
                    .get(symbol)
                    .map_or(0.0, |q| if buy { q.ask } else { q.bid }),
                sl: *sl,
                tp: *tp,
            })
        }
        BrokerCommand::Pending {
            symbol,
            kind,
            volume,
            price,
            sl,
            tp,
            ..
        } => Some(OrderShape {
            symbol,
            buy: kind.side() == Side::Buy,
            lots: *volume,
            entry: *price,
            sl: *sl,
            tp: *tp,
        }),
        _ => None,
    }
}

/// `facts` with everything about this order filled in. `risk` is what it loses at its stop, in
/// money; `reserved` what every open trade and order already risks.
pub fn with_order(
    mut facts: Facts,
    snap: &AccountSnapshot,
    order: OrderShape,
    risk: f64,
    unprotected: bool,
    reserved: f64,
) -> Facts {
    let OrderShape {
        symbol,
        buy,
        lots,
        entry,
        sl,
        tp,
    } = order;
    facts.buy = buy;
    facts.lots = lots;
    facts.has_stop = sl > 0.0;
    let measured = sl > 0.0 && !unprotected && snap.equity > 0.0;
    facts.risk_pct = measured.then(|| risk / snap.equity * 100.0);
    facts.open_risk_pct = if snap.equity > 0.0 {
        (reserved + if measured { risk } else { 0.0 }) / snap.equity * 100.0
    } else {
        0.0
    };
    facts.reward_risk = (entry > 0.0 && sl > 0.0 && tp > 0.0 && (entry - sl).abs() > 0.0)
        .then(|| (tp - entry).abs() / (entry - sl).abs());
    let pip = snap.specs.get(symbol).map(|s| s.pip_size()).unwrap_or(0.0);
    facts.spread_pips = snap
        .quotes
        .get(symbol)
        .filter(|q| pip > 0.0 && q.ask >= q.bid && q.bid > 0.0)
        .map(|q| (q.ask - q.bid) / pip);
    facts.adding_to_loser = snap
        .positions
        .iter()
        .any(|p| p.symbol == symbol && (p.side == Side::Buy) == buy && p.profit < 0.0);
    facts
}

/// `facts` with a change of stop on an open position filled in.
pub fn with_stop_change(mut facts: Facts, p: &Position, new_sl: f64) -> Facts {
    facts.buy = p.side == Side::Buy;
    facts.stop_removed = p.sl > 0.0 && new_sl <= 0.0;
    facts.stop_further = p.sl > 0.0
        && new_sl > 0.0
        && if facts.buy {
            new_sl < p.sl - 1e-9
        } else {
            new_sl > p.sl + 1e-9
        };
    facts
}

/// What one open trade or waiting order loses at its stop, in money. Nothing once the stop is
/// past the entry; the whole account when it has no stop, because its loss is not known.
pub fn exposure(
    snap: &AccountSnapshot,
    symbol: &str,
    side: Side,
    entry: f64,
    stop: f64,
    volume: f64,
) -> f64 {
    if stop > 0.0 && (entry - stop) * side.sign() <= 0.0 {
        return 0.0;
    }
    snap.specs
        .get(symbol)
        .and_then(|s| crate::execution::loss_to_stop(s, entry, stop, volume).ok())
        .unwrap_or(snap.equity.max(0.0))
}

/// One line of the ticket's rule status.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleLine {
    pub rule_id: String,
    pub text: String,
    pub status: String,
    pub blocking: bool,
}

/// Short words for a rule that applies and is not broken.
pub fn status_words(r: &Rule, f: &Facts) -> String {
    use Metric::*;
    let n = rulebook::num;
    let v = r.limit.value;
    let Some(m) = rulebook::measure(r, f) else {
        return match r.limit.metric {
            RiskPct => "measured once the trade has a stop".into(),
            _ => "checked when you place it".into(),
        };
    };
    let left = |used: f64| (v - used).max(0.0);
    match r.limit.metric {
        TradesDay => format!("{} of {} left today", n(left(m - 1.0)), n(v)),
        TradesDaySymbol => format!("{} of {} left today on this market", n(left(m - 1.0)), n(v)),
        OpenTrades => format!("{} of {} open slots free", n(left(m - 1.0)), n(v)),
        OpenTradesSymbol => format!(
            "{} of {} open slots free on this market",
            n(left(m - 1.0)),
            n(v)
        ),
        RiskPct => format!("{:.1}% of {}%", m, n(v)),
        OpenRiskPct => format!("{:.1}% of {}% open risk", m, n(v)),
        Lots => format!("{} of {} lots", n(m), n(v)),
        LossesDay => format!("{} of {} losses today", n(m), n(v)),
        LossStreak | WinStreak => format!("{} of {} in a row", n(m), n(v)),
        DayPnlPct => format!("day at {:.1}%, line at {}%", m, n(v)),
        WeekPnlPct => format!("week at {:.1}%, line at {}%", m, n(v)),
        DrawdownPct => format!("{:.1}% below peak, limit {}%", m, n(v)),
        MinutesSinceLoss | MinutesSinceLossSymbol => {
            format!("{:.0} min since your last loss, wait {}", m, n(v))
        }
        RewardRisk => format!("target {:.2} times the risk, you ask {}", m, n(v)),
        SpreadPips => format!("spread {:.1} of {} pips", m, n(v)),
        MinutesToNews => format!("red-folder news {:.0} min away, you wait {}", m, n(v)),
        MinutesToAllNews => format!("scheduled news {:.0} min away, you wait {}", m, n(v)),
        SessionOpenWait => format!("{:.0} min since session open, you wait {}", m, n(v)),
        _ => "within your rule".into(),
    }
}

/// The exponential average of `closes` at its last one.
pub fn ema(closes: &[f64], period: usize) -> Option<f64> {
    if period == 0 || closes.len() < period {
        return None;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut e = closes[..period].iter().sum::<f64>() / period as f64;
    for c in &closes[period..] {
        e = c * k + e * (1.0 - k);
    }
    e.is_finite().then_some(e)
}

/// The trend a chart's closes show: up when the 20 average is above the 50. `None` with too
/// few candles to say.
pub fn trend_up(closes: &[f64]) -> Option<bool> {
    if closes.len() < 60 {
        return None;
    }
    Some(ema(closes, 20)? > ema(closes, 50)?)
}
