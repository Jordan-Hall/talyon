//! "Close when the hourly trend turns against the trade": the live desk's
//! `h1_against` exit (harness.env `BTC_EXIT_RULES_h1_breakout_v1=h1_against`).
//!
//! Ported from the desk's live path, not its replay: `management_policy.
//! evaluate_management` with `h1_close_against`, run on every management pass
//! by `managed_engine._manage_positions`. Once the trade has been at least
//! +0.25R (from its initial risk), the newest H1 bar that closed after the
//! fill closing back through the entry closes it.
//!
//! Two details are the desk's and kept on purpose, so the same prices give
//! the same exit (see h1_against_tests.rs and
//! tests/fixtures/h1_against_parity.json, written by scripts/h1_against_parity.py):
//! - the peak is stored in 0.05R steps (the desk persists it that way), while
//!   each pass decides on max(stored peak, R now);
//! - the H1 bar is the newest closed one, whenever the peak arrives: a bar
//!   that closed against the trade before the trade reached +0.25R still
//!   closes it the moment it does.
use crate::model::Side;
use serde::{Deserialize, Serialize};

/// The trade must have been this far in profit, in R, before the exit arms.
pub const ARM_R: f64 = 0.25;
/// The stored peak only moves by more than this (the desk's persistence step).
pub const PEAK_STEP_R: f64 = 0.05;
const H1_SECONDS: i64 = 3_600;

/// One open position the exit watches. Persisted per ticket, so a restart
/// keeps the initial risk and the peak.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    pub ticket: i64,
    pub symbol: String,
    pub side: Side,
    pub entry: f64,
    /// Initial risk in price: |entry - stop| when first seen, before any move.
    pub risk: f64,
    /// Fill time, UTC seconds.
    pub opened: i64,
    /// Highest R stored so far (0.05R steps).
    pub peak_r: f64,
}

/// The desk's `_current_r`: bid for a long, ask for a short, over the initial risk.
pub fn current_r(w: &Watch, bid: f64, ask: f64) -> f64 {
    if !(w.risk > 0.0) {
        return 0.0;
    }
    let price = if w.side == Side::Buy { bid } else { ask };
    let favourable = if w.side == Side::Buy {
        price - w.entry
    } else {
        w.entry - price
    };
    favourable / w.risk
}

/// The newest H1 bar closed by `now` (open-time keyed bars, ascending): its
/// close time and close. Bars still forming are skipped.
pub fn last_closed_h1(h1: &[crate::model::Bar], now: i64) -> Option<(i64, f64)> {
    h1.iter()
        .rev()
        .find(|b| b.time + H1_SECONDS <= now)
        .map(|b| (b.time + H1_SECONDS, b.close))
}

/// One management pass. `last_h1` is the newest closed H1 bar (close time,
/// close). Updates the stored peak and returns true when the trade should
/// close now.
pub fn step(w: &mut Watch, bid: f64, ask: f64, last_h1: Option<(i64, f64)>) -> bool {
    // The desk skips management entirely without a trustworthy initial risk.
    if !(w.risk > 0.0) {
        return false;
    }
    let r = current_r(w, bid, ask);
    let peak = w.peak_r.max(r);
    if peak > w.peak_r + PEAK_STEP_R {
        w.peak_r = peak;
    }
    // `_last_h1_close_r`: only a bar that closed after the fill, with a real close.
    let last_r = last_h1
        .filter(|(closed, close)| *closed > w.opened && *close > 0.0)
        .map(|(_, close)| {
            let favourable = if w.side == Side::Buy {
                close - w.entry
            } else {
                w.entry - close
            };
            favourable / w.risk
        });
    peak >= ARM_R && last_r.is_some_and(|r| r < 0.0)
}

/// A watch for a position seen for the first time: the risk is its stop's
/// distance, when the stop is on the protective side; none otherwise.
pub fn watch(p: &crate::model::Position) -> Option<Watch> {
    let protective = match p.side {
        Side::Buy => p.sl > 0.0 && p.sl < p.price_open,
        Side::Sell => p.sl > p.price_open,
    };
    protective.then(|| Watch {
        ticket: p.ticket,
        symbol: p.symbol.clone(),
        side: p.side,
        entry: p.price_open,
        risk: (p.price_open - p.sl).abs(),
        opened: p.time_open,
        peak_r: 0.0,
    })
}

#[cfg(test)]
#[path = "h1_against_tests.rs"]
mod tests;
