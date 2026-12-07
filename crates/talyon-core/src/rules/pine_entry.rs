//! Live execution of custom Pine Script v4/v5/v6 strategies inside `gd-core`.
//!
//! Runs the user's arbitrary Pine `strategy(...)` through `talyon_pine::latest_signal` on the
//! closed candle history so every safety rail in `gd-core` (Alert vs Auto mode, armed gate,
//! PropGuard, daily loss limits, position sizing, regime auto-pause) applies identically.

use crate::model::{Bar, Side};
use crate::rules::strategy::Signal;
use serde_json::Value;
use std::collections::BTreeMap;

pub const PINE_BARS_NEEDED: usize = 300;
const MAX_SOURCE_BYTES: usize = 128 * 1024;

pub fn validate(source: &str) -> Result<(), String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("pine: script source is empty".into());
    }
    if source.len() > MAX_SOURCE_BYTES {
        return Err(format!("pine: script exceeds {MAX_SOURCE_BYTES} bytes"));
    }
    talyon_pine::check(source).map_err(|e| format!("pine: {e}"))?;
    Ok(())
}

pub fn bars_needed() -> usize {
    PINE_BARS_NEEDED
}

pub fn signal(
    bars: &[Bar],
    source: &str,
    inputs: &BTreeMap<String, Value>,
    symbol: &str,
    tf: &str,
) -> Option<Signal> {
    let last = bars.last()?;
    let pine_bars: Vec<talyon_pine::Bar> = bars
        .iter()
        .map(|b| talyon_pine::Bar {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume as f64,
        })
        .collect();
    let req = talyon_pine::RunRequest {
        source: source.to_owned(),
        inputs: inputs.clone(),
        symbol: symbol.to_owned(),
        tf: tf.to_owned(),
        bars: pine_bars,
    };
    let live = match talyon_pine::latest_signal(&req, &talyon_pine::Limits::default()) {
        Ok(sig) => sig?,
        Err(e) => {
            tracing::warn!("pine strategy evaluation error: {e}");
            return None;
        }
    };
    let side = match live.direction {
        talyon_pine::broker::Direction::Long => Side::Buy,
        talyon_pine::broker::Direction::Short => Side::Sell,
    };
    let stop_anchor = live.stop.unwrap_or_else(|| {
        if side == Side::Buy {
            last.low
        } else {
            last.high
        }
    });
    let reason = if live.comment.is_empty() {
        format!("Pine: {} ({})", live.title, live.entry_id)
    } else {
        format!("Pine: {} — {}", live.title, live.comment)
    };
    Some(Signal {
        side,
        reason,
        stop_anchor,
        target: live.target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::strategy::{Entry, Strategy};

    fn sample_bars() -> Vec<Bar> {
        // Gentle dip followed by sharp breakout on the final closed bar so fast EMA crosses above slow EMA.
        let mut out = Vec::new();
        for i in 0..40 {
            let base = if i < 38 {
                2000.0 - (i as f64) * 0.4
            } else if i == 38 {
                1980.0
            } else {
                2045.0
            };
            out.push(Bar {
                time: 1_700_000_000 + i * 900,
                open: base - 1.0,
                high: base + 3.0,
                low: base - 4.0,
                close: base,
                volume: 100.0,
            });
        }
        out
    }

    const CROSS_PINE: &str = r#"//@version=5
strategy("Live EMA Cross", overlay=true)
fast = ta.ema(close, 3)
slow = ta.ema(close, 10)
if ta.crossover(fast, slow)
    strategy.entry("Long", strategy.long)
    strategy.exit("Long Exit", "Long", stop=close - 15.0, limit=close + 30.0)
"#;

    #[test]
    fn validates_good_and_rejects_broken_pine_strategy() {
        let ok = Strategy {
            id: "pine-1".into(),
            name: "My Pine".into(),
            entry: Entry::Pine {
                source: CROSS_PINE.into(),
                inputs: BTreeMap::new(),
            },
            ..Default::default()
        };
        assert!(ok.validate_plan().is_ok());

        let bad = Strategy {
            id: "pine-bad".into(),
            name: "Broken".into(),
            entry: Entry::Pine {
                source: "//@version=5\nstrategy(\"X\"\n".into(),
                inputs: BTreeMap::new(),
            },
            ..Default::default()
        };
        assert!(bad.validate_plan().is_err());

        let empty = Strategy {
            id: "pine-empty".into(),
            name: "Empty".into(),
            entry: Entry::Pine {
                source: "   ".into(),
                inputs: BTreeMap::new(),
            },
            ..Default::default()
        };
        assert!(empty.validate_plan().is_err());
    }

    #[test]
    fn fires_live_signal_with_exit_stop_and_target_on_trigger_bar() {
        let bars = sample_bars();
        let sig = signal(&bars, CROSS_PINE, &BTreeMap::new(), "XAUUSD", "M15")
            .expect("expected Pine strategy crossover signal on final bar");
        assert_eq!(sig.side, Side::Buy);
        assert!(sig.reason.contains("Live EMA Cross"));
        assert!((sig.stop_anchor - 2030.0).abs() < 1e-6);
        assert_eq!(sig.target, Some(2075.0));

        // On an earlier bar with no crossover, no signal fires.
        assert!(signal(&bars[..30], CROSS_PINE, &BTreeMap::new(), "XAUUSD", "M15").is_none());
    }

    #[test]
    fn round_trips_pine_entry_json() {
        let mut inputs = BTreeMap::new();
        inputs.insert("fastLen".into(), serde_json::json!(9));
        let entry = Entry::Pine {
            source: CROSS_PINE.into(),
            inputs,
        };
        let raw = serde_json::to_string(&entry).unwrap();
        assert!(raw.contains("\"kind\":\"pine\""));
        let back: Entry = serde_json::from_str(&raw).unwrap();
        assert_eq!(entry, back);
    }
}
