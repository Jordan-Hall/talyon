//! A small learned model that sharpens the volatility a volatility-targeted
//! entry is sized from.
//!
//! [`entry_guards::realised_vol`] is the plain deviation of the last 100
//! closes. The model reads the same candles - the last few, the last day or
//! so, and the same hours on earlier days - and predicts how far the next 12
//! candles will stray from that figure. It says nothing about direction.
//!
//! Trained and tested by tools/vol_forecast.py: fitted on 2019-2022, better in
//! each unseen year 2023-2026 on every timeframe it ships for. It answers only
//! for the markets it improved there (gold on M5 and M15 is not one, nor is
//! any market it never saw, such as Bitcoin); the rest keep the plain figure.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::entry_guards::realised_vol;
use crate::model::Bar;

/// Candles the model was trained to read; the desk hands a strategy this many.
const WINDOW: usize = 300;
/// A window a few candles short still answers.
const MIN_WINDOW: usize = 280;
/// Candles behind the plain estimate the model corrects.
const ESTIMATE_BARS: usize = 100;
const AHEAD: i64 = 12;
const LAGS: [usize; 4] = [1, 4, 16, 48];
/// The forecast stays within these multiples of the plain estimate.
const RATIO: (f64, f64) = (0.5, 3.0);
const DAY: i64 = 86_400;

#[derive(serde::Deserialize)]
struct Weights {
    weights: [f64; 6],
    markets: Vec<String>,
}

fn weights(symbol: &str, tf_seconds: i64) -> Option<&'static [f64; 6]> {
    static MODEL: OnceLock<HashMap<String, Weights>> = OnceLock::new();
    let model = MODEL.get_or_init(|| {
        serde_json::from_str(include_str!("vol_model.json"))
            .expect("vol_model.json is checked by a test")
    });
    let tf = match tf_seconds {
        300 => "M5",
        900 => "M15",
        1_800 => "M30",
        3_600 => "H1",
        14_400 => "H4",
        _ => return None,
    };
    // Brokers add endings: EURUSD.r, NAS100m.
    let name = crate::market_models::normalize_symbol(symbol);
    let w = model.get(tf)?;
    w.markets
        .iter()
        .any(|m| name.starts_with(m.as_str()))
        .then_some(&w.weights)
}

/// Annualised volatility forecast for the next 12 candles, comparable with
/// [`realised_vol`]. `None` when the model has no say: another timeframe, a
/// market it did not improve, or too few candles.
pub fn forecast_vol(symbol: &str, tf_seconds: i64, bars: &[Bar]) -> Option<f64> {
    let w = weights(symbol, tf_seconds)?;
    let plain = realised_vol(bars, ESTIMATE_BARS)?;
    let vol = plain * ratio(w, tf_seconds, bars)?;
    (vol.is_finite() && vol > 0.0).then_some(vol)
}

/// The next candles' volatility over the plain estimate.
fn ratio(w: &[f64; 6], tf_seconds: i64, bars: &[Bar]) -> Option<f64> {
    let bars = &bars[bars.len().saturating_sub(WINDOW)..];
    if bars.len() < MIN_WINDOW
        || bars
            .iter()
            .any(|b| !(b.low > 0.0 && b.high >= b.low && b.close > 0.0))
    {
        return None;
    }
    let ret = |i: usize| (bars[i].close / bars[i - 1].close).ln();
    // Variance of one candle, from its return and its range.
    let var = |i: usize| {
        let range = (bars[i].high / bars[i].low).ln();
        0.5 * ret(i).powi(2) + 0.5 * range * range / (4.0 * std::f64::consts::LN_2)
    };
    let n = bars.len();
    let rets: Vec<f64> = (n - (ESTIMATE_BARS - 1)..n).map(ret).collect();
    let mean = rets.iter().sum::<f64>() / rets.len() as f64;
    let plain =
        (rets.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (rets.len() - 1) as f64).sqrt();
    if plain.is_nan() || plain <= 0.0 {
        return None;
    }
    let relative = |variance: f64| ((variance.sqrt() + 1e-12) / plain).ln().clamp(-3.0, 3.0);
    let mut x = [0.0; 6];
    for (slot, lag) in x.iter_mut().zip(LAGS) {
        *slot = relative((n - lag..n).map(var).sum::<f64>() / lag as f64);
    }
    // The clock slots the next candles fall in, on earlier days.
    let last = bars[n - 1].time;
    let same_hours: Vec<f64> = (1..n)
        .filter(|&i| {
            let ahead = (bars[i].time - last).rem_euclid(DAY);
            // A candle of a day or longer ahead never is one of the next 12.
            (1..=AHEAD).any(|k| (k * tf_seconds).rem_euclid(DAY) == ahead)
        })
        .map(var)
        .collect();
    if !same_hours.is_empty() {
        x[4] = relative(same_hours.iter().sum::<f64>() / same_hours.len() as f64);
    }
    x[5] = 1.0;
    let ln = x.iter().zip(w).map(|(a, b)| a * b).sum::<f64>();
    ln.is_finite()
        .then(|| ln.clamp(RATIO.0.ln(), RATIO.1.ln()).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Check {
        bars: Vec<(i64, f64, f64, f64)>,
        ratio: f64,
    }

    fn check() -> (Vec<Bar>, f64) {
        let c: Check = serde_json::from_str(include_str!("vol_model_check.json")).unwrap();
        let bars = c
            .bars
            .iter()
            .map(|&(time, high, low, close)| Bar {
                time,
                open: close,
                high,
                low,
                close,
                ..Default::default()
            })
            .collect();
        (bars, c.ratio)
    }

    #[test]
    fn answers_as_the_trainer_does() {
        let (bars, want) = check();
        let got = forecast_vol("EURUSD.r", 1_800, &bars).unwrap()
            / realised_vol(&bars, ESTIMATE_BARS).unwrap();
        assert!((got - want).abs() < 1e-9, "{got} vs {want}");
        // Older history changes nothing: a backtest's long window sizes as live does.
        let mut long = vec![bars[0]; 50];
        long.extend(&bars);
        assert_eq!(
            forecast_vol("EURUSD", 1_800, &long),
            forecast_vol("EURUSD", 1_800, &bars)
        );
    }

    #[test]
    fn has_no_say_where_it_did_not_help() {
        let (bars, _) = check();
        for (symbol, tf) in [
            ("XAUUSD", 300),
            ("GOLD", 900),
            ("GBPJPY", 3_600),
            ("BTCUSD", 1_800),
            ("EURUSD", 60),
        ] {
            assert_eq!(forecast_vol(symbol, tf, &bars), None, "{symbol} {tf}");
        }
        assert!(forecast_vol("XAUUSD", 1_800, &bars).is_some());
        assert!(forecast_vol("US100", 1_800, &bars).is_some());
        assert_eq!(forecast_vol("EURUSD", 1_800, &bars[..200]), None);
        let flat = vec![bars[0]; 300];
        assert_eq!(forecast_vol("EURUSD", 1_800, &flat), None);
    }
}
