//! Pure native chart studies. No engine, broker, clock or network dependency.
//! NaN denotes warm-up; MACD returns contiguous line, signal and histogram arrays.
pub const MAX_POINTS: usize = 100_000;

pub fn compute(values: &[f64], kind: i32, period: usize) -> Result<Vec<f64>, &'static str> {
    if values.len() > MAX_POINTS
        || !(1..=500).contains(&period)
        || values.iter().any(|v| !v.is_finite() || v.abs() > 1e100)
    {
        return Err(
            "invalid study input: finite prices, at most 100000 points, period 1..500 required",
        );
    }
    match kind {
        0 => Ok(ema(values, period)),
        1 => Ok(sma(values, period)),
        2 => {
            let means = sma(values, period);
            let mut out = vec![f64::NAN; values.len()];
            for i in period - 1..values.len() {
                out[i] = (values[i + 1 - period..=i]
                    .iter()
                    .map(|v| (v - means[i]).powi(2))
                    .sum::<f64>()
                    / period as f64)
                    .sqrt();
            }
            Ok(out)
        }
        3 => Ok(rsi(values, period)),
        4 => Ok(macd(values)),
        _ => Err("unknown chart study"),
    }
}

fn sma(values: &[f64], period: usize) -> Vec<f64> {
    talyon_studies::trend::sma(values, period)
}

fn ema(values: &[f64], period: usize) -> Vec<f64> {
    talyon_studies::trend::ema(values, period)
}

pub fn rsi(values: &[f64], period: usize) -> Vec<f64> {
    talyon_studies::momentum::rsi(values, period)
}

fn macd(values: &[f64]) -> Vec<f64> {
    let m = talyon_studies::momentum::macd(values, 12, 26, 9);
    [m.line, m.signal, m.hist].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn averages_and_population_deviation_have_exact_warmup() {
        let input = [1., 2., 3., 4., 5.];
        for kind in [0, 1] {
            let result = compute(&input, kind, 3).unwrap();
            assert!(result[..2].iter().all(|v| v.is_nan()));
            assert_eq!(&result[2..], &[2., 3., 4.]);
        }
        let sd = compute(&input, 2, 3).unwrap();
        assert!((sd[4] - (2.0f64 / 3.0).sqrt()).abs() < 1e-12);
    }
    #[test]
    fn rsi_handles_flat_rising_and_falling_series() {
        for (values, expected) in [
            (vec![10.; 20], 50.),
            ((0..20).map(|v| v as f64).collect(), 100.),
            ((0..20).map(|v| (20 - v) as f64).collect(), 0.),
        ] {
            let result = compute(&values, 3, 14).unwrap();
            assert!(result[..14].iter().all(|v| v.is_nan()));
            assert_eq!(result[14], expected);
            assert_eq!(result[19], expected);
        }
    }
    #[test]
    fn macd_signal_starts_on_the_ninth_valid_line_value() {
        let values: Vec<_> = (0..34).map(|v| v as f64).collect();
        let result = compute(&values, 4, 14).unwrap();
        assert_eq!(result.len(), 102);
        assert!(result[..25].iter().all(|v| v.is_nan()));
        assert!(result[34..67].iter().all(|v| v.is_nan()));
        assert!((result[67] - 7.).abs() < 1e-10);
        assert!(result[101].abs() < 1e-10);
    }
    #[test]
    fn future_prices_cannot_change_existing_studies() {
        let values: Vec<_> = (0..120)
            .map(|i| 2000. + (i as f64 / 5.).sin() * 20.)
            .collect();
        for kind in 0..=4 {
            let prefix = compute(&values[..80], kind, 14).unwrap();
            let full = compute(&values, kind, 14).unwrap();
            for part in 0..if kind == 4 { 3 } else { 1 } {
                for i in 0..80 {
                    let a = prefix[part * 80 + i];
                    let b = full[part * 120 + i];
                    assert!((a.is_nan() && b.is_nan()) || (a - b).abs() < 1e-10);
                }
            }
        }
    }
    #[test]
    fn rejects_bad_inputs_and_bounds_work() {
        for values in [
            vec![f64::NAN],
            vec![f64::INFINITY],
            vec![1e200],
            vec![1.; MAX_POINTS + 1],
        ] {
            assert!(compute(&values, 0, 14).is_err());
        }
        assert!(compute(&[1.], 0, 0).is_err());
        assert!(compute(&[1.], 0, 501).is_err());
        assert!(compute(&[1.], 99, 14).is_err());
        assert!(compute(&[], 4, 14).unwrap().is_empty());
    }
}
