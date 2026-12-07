//! The desk's H1 momentum breakout (`h1_breakout_v1` in src/harness/h1_breakout.py),
//! run natively on closed candles so a phone trades it from its own feed.
//!
//! Rule, exactly as the Python desk: the last closed H1 bar closes above the
//! high (long) or below the low (short) of the `lookback` H1 bars before it;
//! the H4 trend agrees (or, with the filter relaxed, is not against it); the
//! stop is `stop_atr` H1 ATRs (simple mean of the last 14 true ranges), never
//! nearer than `min_stop`; the target is `tp_r` (on the strategy) times that.
//! The H4 trend is the desk's `analyse_frame`: EMA20 of the last 80 H4 closes
//! against EMA50 of the last 120, separated by more than
//! max(0.08 ATR, 0.005% of price), with the close on the right side of EMA20.
//!
//! Every float step mirrors the Python order of operations, so the same bars
//! give the same decision and the same distances (see h1_breakout_tests.rs and
//! tests/fixtures/h1_breakout_parity.json).
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

/// Strategy ids of the built-in presets; the broker comment is `st:<id>`.
/// The gold id must not contain the BTC id: daily results are matched by
/// substring of the tag.
pub const BTC_ID: &str = "h1_breakout";
pub const GOLD_ID: &str = "gold_breakout_h1";

const H4_SECONDS: i64 = 14_400;
const H1_SECONDS: i64 = 3_600;
/// The desk's frames need 55 bars before it reads a trend at all.
pub const MIN_FRAME_BARS: usize = 55;
/// H1 bars to load so the resampled H4 series has the 120 closes EMA50 reads.
pub const H1_BARS_NEEDED: usize = 4 * 122 + 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum H4Filter {
    /// Only with the H4 trend (Python `require_h4_trend=True`).
    #[default]
    With,
    /// Either way unless the H4 trends against it (`require_h4_trend=False`).
    NotAgainst,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub lookback: usize,
    pub stop_atr: f64,
    pub h4: H4Filter,
    /// Skip when |close - close 5 bars back| / ATR exceeds this; 0 = off.
    pub max_mom_atr: f64,
    /// Skip when the signal bar's body / ATR exceeds this; 0 = off.
    pub max_bar_atr: f64,
    /// Smallest stop distance in price (the desk's `*_MIN_SL_USD`).
    pub min_stop: f64,
    /// Skip when spread / stop distance exceeds this (`MAX_SPREAD_RISK_FRACTION`); 0 = off.
    pub max_spread_fraction: f64,
    /// The market trades every hour (BTC): a missing hour in the recent
    /// stored bars is a hole in this phone's history (it slept), not the
    /// market's, so the engine re-reads them from the broker before deciding.
    pub continuous: bool,
}
impl Default for Model {
    /// The rule as written in h1_breakout.py's defaults.
    fn default() -> Self {
        Self {
            lookback: 12,
            stop_atr: 1.5,
            h4: H4Filter::With,
            max_mom_atr: 0.0,
            max_bar_atr: 0.0,
            min_stop: 0.0,
            max_spread_fraction: 0.10,
            continuous: false,
        }
    }
}
impl Model {
    /// BTCUSD as the desk runs it (harness.env STRATEGY_ID_BTCUSD=h1_breakout_v1):
    /// BTC_BREAKOUT_H4_FILTER=false, BTC_BREAKOUT_MAX_MOM_ATR=3.0, BTC_MIN_SL_USD=65.
    pub fn btc() -> Self {
        Self {
            h4: H4Filter::NotAgainst,
            max_mom_atr: 3.0,
            min_stop: 65.0,
            continuous: true,
            ..Self::default()
        }
    }
    /// XAUUSD as the desk configures it: XAU_BREAKOUT_STOP_ATR=1.0, filter on, XAU_MIN_SL_USD=3.5.
    pub fn gold() -> Self {
        Self {
            stop_atr: 1.0,
            min_stop: 3.5,
            ..Self::default()
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let finite = [
            self.stop_atr,
            self.max_mom_atr,
            self.max_bar_atr,
            self.min_stop,
            self.max_spread_fraction,
        ];
        if !(2..=200).contains(&self.lookback)
            || finite.iter().any(|v| !v.is_finite() || *v < 0.0)
            || self.stop_atr <= 0.0
        {
            return Err(
                "h1_breakout: lookback 2-200, stop_atr > 0, other limits finite and >= 0".into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    Bull,
    Bear,
    Flat,
}

/// One breakout on the last closed H1 bar, before any quote is applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Breakout {
    pub side: Side,
    /// Open time of the signal bar (UTC seconds).
    pub time: i64,
    pub close: f64,
    pub atr: f64,
    pub range_high: f64,
    pub range_low: f64,
    pub stop_distance: f64,
    pub h4: Trend,
}
impl Breakout {
    pub fn reason(&self) -> String {
        format!(
            "h1_breakout {} close={:.2} range=({:.2},{:.2}) atr={:.2} h4={:?}",
            if self.side == Side::Buy {
                "long"
            } else {
                "short"
            },
            self.close,
            self.range_low,
            self.range_high,
            self.atr,
            self.h4
        )
    }
}

/// Where the trade goes once the quote is known: the desk enters at the ask
/// (long) or bid (short) and measures stop and target from that price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Levels {
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
}
pub fn levels(b: &Breakout, bid: f64, ask: f64, tp_r: f64) -> Levels {
    let entry = if b.side == Side::Buy { ask } else { bid };
    if b.side == Side::Buy {
        Levels {
            entry,
            stop: entry - b.stop_distance,
            target: entry + tp_r * b.stop_distance,
        }
    } else {
        Levels {
            entry,
            stop: entry + b.stop_distance,
            target: entry - tp_r * b.stop_distance,
        }
    }
}
/// The desk's spread veto: spread / stop distance above the limit is skipped.
pub fn spread_ok(m: &Model, b: &Breakout, spread: f64) -> bool {
    m.max_spread_fraction <= 0.0 || !(spread / b.stop_distance > m.max_spread_fraction)
}

fn true_ranges(bars: &[Bar]) -> Vec<f64> {
    let mut out = Vec::with_capacity(bars.len());
    if let Some(first) = bars.first() {
        out.push(first.high - first.low);
    }
    for w in bars.windows(2) {
        let (p, c) = (&w[0], &w[1]);
        out.push(
            (c.high - c.low)
                .max((c.high - p.close).abs())
                .max((c.low - p.close).abs()),
        );
    }
    out
}
/// Python `_atr`: the plain mean of the last 14 true ranges.
pub fn atr(bars: &[Bar]) -> f64 {
    let tr = true_ranges(bars);
    let window = &tr[tr.len().saturating_sub(14)..];
    if window.is_empty() {
        return 0.0;
    }
    window.iter().fold(0.0, |a, b| a + b) / window.len() as f64
}
fn ema(values: &[f64], period: f64) -> f64 {
    let Some(first) = values.first() else {
        return 0.0;
    };
    let alpha = 2.0 / (period + 1.0);
    values[1..]
        .iter()
        .fold(*first, |v, c| alpha * c + (1.0 - alpha) * v)
}
/// Python `analyse_frame(...).trend` on closed H4 bars; `None` under 55 bars
/// (the desk then has no market context and takes nothing).
pub fn h4_trend(h4: &[Bar]) -> Option<Trend> {
    if h4.len() < MIN_FRAME_BARS {
        return None;
    }
    let closes: Vec<f64> = h4.iter().map(|b| b.close).collect();
    let fast = ema(&closes[closes.len().saturating_sub(80)..], 20.0);
    let slow = ema(&closes[closes.len().saturating_sub(120)..], 50.0);
    let atr = atr(h4);
    let close = *closes.last()?;
    let minimum = (atr * 0.08).max(close * 0.00005);
    let separation = fast - slow;
    Some(if separation > minimum && close >= fast {
        Trend::Bull
    } else if separation < -minimum && close <= fast {
        Trend::Bear
    } else {
        Trend::Flat
    })
}

/// H4 bars from H1 bars, bucketed on the broker's clock (MT5 starts H4 bars
/// at server midnight), keeping only buckets that closed by `closed_by`.
pub fn resample_h4(h1: &[Bar], server_offset: i64, closed_by: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    let mut bucket = i64::MIN;
    for b in h1 {
        let key = (b.time + server_offset).div_euclid(H4_SECONDS) * H4_SECONDS - server_offset;
        if key == bucket {
            let last = out.last_mut().unwrap();
            last.high = last.high.max(b.high);
            last.low = last.low.min(b.low);
            last.close = b.close;
            last.volume += b.volume;
        } else {
            bucket = key;
            out.push(Bar { time: key, ..*b });
        }
    }
    out.retain(|b| b.time + H4_SECONDS <= closed_by);
    out
}

/// Decide on the last bar of `h1` (closed, ascending, open-time keyed) given
/// the closed H4 bars at that moment.
pub fn evaluate(m: &Model, h1: &[Bar], h4: &[Bar]) -> Option<Breakout> {
    if m.validate().is_err() || h1.len() < m.lookback + 1 || h1.len() < MIN_FRAME_BARS {
        return None;
    }
    let h4 = h4_trend(h4)?;
    let atr = atr(h1);
    if !(atr > 0.0) {
        return None;
    }
    let last = h1.last()?;
    let window = &h1[h1.len() - 1 - m.lookback..h1.len() - 1];
    let range_high = window
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let range_low = window.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let (long_ok, short_ok) = match m.h4 {
        H4Filter::With => (h4 == Trend::Bull, h4 == Trend::Bear),
        H4Filter::NotAgainst => (h4 != Trend::Bear, h4 != Trend::Bull),
    };
    let side = if last.close > range_high && long_ok {
        Side::Buy
    } else if last.close < range_low && short_ok {
        Side::Sell
    } else {
        return None;
    };
    if m.max_mom_atr > 0.0
        && h1.len() >= 6
        && (last.close - h1[h1.len() - 6].close).abs() / atr > m.max_mom_atr
    {
        return None;
    }
    if m.max_bar_atr > 0.0 && (last.close - last.open).abs() / atr > m.max_bar_atr {
        return None;
    }
    let stop_distance = (atr * m.stop_atr).max(m.min_stop);
    Some(Breakout {
        side,
        time: last.time,
        close: last.close,
        atr,
        range_high,
        range_low,
        stop_distance,
        h4,
    })
}

/// Bars the decision reads closely: the range, the bar before it and the ATR's 14 true ranges.
pub const RECENT_BARS: usize = 16;
/// A missing hour among the last `RECENT_BARS` H1 bars (ascending, open-time keyed).
pub fn recent_gap(h1: &[Bar]) -> bool {
    h1[h1.len().saturating_sub(RECENT_BARS)..]
        .windows(2)
        .any(|w| w[1].time - w[0].time > H1_SECONDS)
}

/// Live/backtest entry: `h1` ends with the just-closed bar; H4 comes from the
/// same H1 history on the broker's clock.
pub fn evaluate_h1(m: &Model, h1: &[Bar], server_offset: i64) -> Option<Breakout> {
    let last = h1.last()?;
    let h4 = resample_h4(h1, server_offset, last.time + H1_SECONDS);
    evaluate(m, h1, &h4)
}

/// A preset, off: the owner switches it on.
pub fn preset(id: &str, symbol: &str) -> Option<super::strategy::Strategy> {
    use super::strategy::{Entry, Session, StopMode, Strategy};
    let (name, model) = match id {
        BTC_ID => ("BTC H1 breakout", Model::btc()),
        GOLD_ID => (
            "Gold H1 breakout (no proven edge in testing)",
            Model::gold(),
        ),
        _ => return None,
    };
    Some(Strategy {
        id: id.into(),
        name: name.into(),
        enabled: false,
        symbols: vec![symbol.into()],
        timeframe: "H1".into(),
        entry: Entry::H1Breakout { model },
        with_bias_only: false,
        risk_pct: 1.0,
        stop: StopMode::Atr { multiple: 1.5 },
        tp_r: 3.0,
        session: Session {
            start_minute: 0,
            end_minute: 0,
            days: [true; 7],
            uk_hours: None,
        },
        max_positions: 1,
        cooldown_bars: 0,
        daily_loss_stop: 0.0,
        evidence: None,
        exit_h1_against: None,
        alert: false,
        exits: None,
        confirmations: Vec::new(),
        also: Vec::new(),
        combine: super::strategy::Combine::All,
        within_bars: 0,
        target: None,
        management: super::strategy::Management::Own,
        split_from: String::new(),
        auto_pause_losses: 0,
        auto_pause_drawdown_r: 0.0,
        min_atr_percentile: 0.0,
        max_atr_percentile: 0.0,
        drawdown_throttle_r: 0.0,
        drawdown_throttle_mult: 0.0,
        pause_on_news: false,
        reversal_guard: None,
        ..Default::default()
    })
}

#[cfg(test)]
#[path = "h1_breakout_tests.rs"]
mod tests;
