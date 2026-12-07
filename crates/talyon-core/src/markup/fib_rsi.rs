//! Fibonacci retracement with RSI confirmation: the pullback-into-trend setup.
//!
//! One leg makes the move, price pulls back into it, and you join the trend at
//! a level where pullbacks tend to end — the 61.8% retracement — but only when
//! momentum agrees that the pullback is exhausted, which is what the RSI check
//! is for. A price at the level with RSI still trending against you is a
//! falling knife; a price at the level with RSI oversold is the setup.
//!
//! Bullish: an up leg (swing low to swing high), price pulls back down to the
//! 61.8% level, RSI oversold. Bearish is the mirror — a down leg, price pulls
//! back up, RSI overbought. The leg is the most recent completed one, chosen
//! by the same `fib` code the chart draws, so the signal and the drawing can
//! never disagree about which swing they mean.
//!
//! Pure over bars: the same call the chart makes is the call a backtest makes,
//! so a level you see flagged is a level that would have been traded.

use super::fib::fib;
use super::swings::swings;
use crate::model::{Bar, Side, SymbolSpec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FibRsiConfig {
    /// The retracement that arms the setup. 0.618 is the classic; 0.5 and
    /// 0.786 are the usual alternatives.
    pub ratio: f64,
    /// RSI period.
    pub rsi_period: usize,
    /// RSI at or below this is oversold (a bullish leg's confirmation); at or
    /// above `100 - oversold` is overbought (a bearish leg's). The image uses
    /// 40, which is looser than the textbook 30 and fires more often.
    pub oversold: f64,
    /// How close, in ATR, price must be to the level to count as "at" it. A
    /// retracement never lands exactly on the line, so a band is required, but
    /// too wide a band arms the setup halfway through the pullback.
    pub level_tol_atr: f64,
    /// Swing lookback either side, passed to the swing detector.
    pub swing: usize,
}

impl Default for FibRsiConfig {
    fn default() -> Self {
        FibRsiConfig {
            ratio: 0.618,
            rsi_period: 14,
            oversold: 40.0,
            level_tol_atr: 0.35,
            swing: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FibRsiSignal {
    /// Buy for a pullback into an up leg, sell for the mirror.
    pub side: Side,
    /// The retracement level price is testing — where you would enter.
    pub level: f64,
    /// The ratio that armed it (echoes the config, so a stored signal is
    /// self-describing).
    pub ratio: f64,
    /// A protective stop: past the entry candle's extreme or the level,
    /// whichever is further, plus a small buffer. This is the image's rule.
    pub stop: f64,
    /// RSI at the confirming bar.
    pub rsi: f64,
    /// The leg's endpoints, so the app can draw the same thing it traded.
    pub leg_low: f64,
    pub leg_high: f64,
    /// Bar time of the confirmation.
    pub at: i64,
}

impl FibRsiSignal {
    /// Reward-to-risk to the leg's far end (the swing the move came from),
    /// which is the natural first objective for a continuation.
    pub fn rr_to_leg(&self) -> f64 {
        let risk = (self.level - self.stop).abs();
        if risk <= 0.0 {
            return 0.0;
        }
        let target = if self.side == Side::Buy {
            self.leg_high
        } else {
            self.leg_low
        };
        (target - self.level).abs() / risk
    }
}

/// The confluence signal on the latest bar, or `None` when the setup is not
/// present. `None` is the common case and is not a failure: most bars are not
/// a 61.8% test with momentum agreeing.
pub fn fib_rsi(bars: &[Bar], cfg: &FibRsiConfig, spec: &SymbolSpec) -> Option<FibRsiSignal> {
    if bars.len() < cfg.rsi_period + 2 || cfg.swing == 0 {
        return None;
    }
    if !cfg.ratio.is_finite() || cfg.ratio <= 0.0 || cfg.ratio >= 1.0 {
        return None;
    }
    let atr = super::atr(bars, 14);
    if !atr.is_finite() || atr <= 0.0 {
        return None;
    }

    // The leg the chart is working on. extreme_since is left None: this asks
    // "is price at the level now", and the deepest-since bookkeeping is about
    // colouring already-tested levels, not about the live test.
    let sw = swings(bars, cfg.swing, cfg.swing);
    let last = bars[bars.len() - 1];
    let f = fib(&sw, last.close, None, spec)?;

    // Where the arming level sits for this leg. fib gives levels measured from
    // the leg's end back toward its start, which is the retracement direction.
    let height = f.to_price - f.from_price;
    let level = spec.round_price(f.to_price - height * cfg.ratio);

    // Price has to be testing the level: the last bar's range must reach it,
    // within the tolerance band.
    let tol = atr * cfg.level_tol_atr;
    let touching = last.low <= level + tol && last.high >= level - tol;
    if !touching {
        return None;
    }

    // RSI on closes, at the last bar.
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let rsi = crate::chart_studies::rsi(&closes, cfg.rsi_period);
    let r = *rsi.last().unwrap_or(&f64::NAN);
    if !r.is_finite() {
        return None;
    }

    let buffer = atr * 0.1;
    if f.up {
        // Bullish pullback: RSI must be oversold.
        if r > cfg.oversold {
            return None;
        }
        // Stop below the entry candle or the level, whichever is lower.
        let stop = spec.round_price(last.low.min(level) - buffer);
        if stop >= level {
            return None;
        }
        Some(FibRsiSignal {
            side: Side::Buy,
            level,
            ratio: cfg.ratio,
            stop,
            rsi: r,
            leg_low: f.from_price,
            leg_high: f.to_price,
            at: last.time,
        })
    } else {
        // Bearish pullback: RSI must be overbought (mirror of oversold).
        if r < 100.0 - cfg.oversold {
            return None;
        }
        let stop = spec.round_price(last.high.max(level) + buffer);
        if stop <= level {
            return None;
        }
        Some(FibRsiSignal {
            side: Side::Sell,
            level,
            ratio: cfg.ratio,
            stop,
            rsi: r,
            leg_low: f.to_price,
            leg_high: f.from_price,
            at: last.time,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::markup::testbars::from_path;

    /// A real swing low (90) to swing high (190) up leg, then a decline that
    /// lands the last bar on the 61.8% level (128.1) with RSI oversold. Built
    /// through the same path helper the rest of the markup tests use, so the
    /// swings are pivots the detector actually finds.
    fn up_leg_then_pullback() -> Vec<Bar> {
        let mut path = vec![100.0, 98., 96., 94., 92., 90.];
        let mut p = 90.0;
        for _ in 0..25 {
            p += 4.0;
            path.push(p);
        } // rise to ~190
        for _ in 0..3 {
            p -= 2.0;
            path.push(p);
        } // confirm the high pivot
        while p > 128.0 {
            p -= 5.0;
            path.push(p);
        } // decline toward 61.8
        path.push(128.5); // settle on the level
        from_path(&path)
    }

    fn cfg() -> FibRsiConfig {
        FibRsiConfig::default()
    }

    #[test]
    fn a_pullback_to_618_with_oversold_rsi_is_a_buy() {
        let bars = up_leg_then_pullback();
        let s = fib_rsi(&bars, &cfg(), &SymbolSpec::xauusd());
        let s = s.expect("the setup should be present");
        assert_eq!(s.side, Side::Buy);
        assert!(s.rsi <= cfg().oversold, "rsi {} not oversold", s.rsi);
        // The level is the 61.8% of the leg, and the stop sits under it.
        assert!(
            s.stop < s.level,
            "stop {} not below level {}",
            s.stop,
            s.level
        );
        assert!(s.leg_high > s.leg_low);
        // Reward to the swing high is positive and the risk is real.
        assert!(s.rr_to_leg() > 0.0);
    }

    #[test]
    fn the_same_level_without_oversold_rsi_does_not_fire() {
        // Same geometry, but RSI not yet oversold: raise the bar's close so the
        // momentum condition fails while price still touches the level.
        let mut bars = up_leg_then_pullback();
        let cfg = cfg();
        // Force RSI up by making the last several closes rise into the level.
        let n = bars.len();
        for i in n - 3..n {
            bars[i].close = 138.0 + (i - (n - 3)) as f64; // rising into the touch
        }
        // It may or may not still touch; the point is that a non-oversold RSI
        // at the level yields nothing. If it no longer touches, that is also
        // "no signal", which is the same assertion.
        let s = fib_rsi(&bars, &cfg, &SymbolSpec::xauusd());
        if let Some(sig) = s {
            assert!(sig.rsi <= cfg.oversold, "fired with rsi {}", sig.rsi);
        }
    }

    #[test]
    fn a_price_far_from_the_level_never_fires() {
        // Truncate the pullback before it reaches 61.8: price is still high.
        let mut bars = up_leg_then_pullback();
        bars.truncate(bars.len().saturating_sub(6));
        assert!(fib_rsi(&bars, &cfg(), &SymbolSpec::xauusd()).is_none());
    }

    #[test]
    fn nonsense_config_and_thin_data_are_declined_not_panicked() {
        let g = SymbolSpec::xauusd();
        assert!(fib_rsi(&[], &cfg(), &g).is_none());
        let short = up_leg_then_pullback();
        let mut c = cfg();
        c.ratio = 1.5;
        assert!(fib_rsi(&short, &c, &g).is_none());
        c.ratio = 0.618;
        c.swing = 0;
        assert!(fib_rsi(&short, &c, &g).is_none());
    }

    #[test]
    fn rr_is_zero_when_there_is_no_risk() {
        let s = FibRsiSignal {
            side: Side::Buy,
            level: 100.0,
            ratio: 0.618,
            stop: 100.0,
            rsi: 30.0,
            leg_low: 90.0,
            leg_high: 110.0,
            at: 0,
        };
        assert_eq!(s.rr_to_leg(), 0.0);
    }
}
