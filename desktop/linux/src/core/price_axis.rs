//! The price axis rule every Talyon chart follows. The tests pin the same
//! numbers as the Android, web and Windows charts: change them together.

#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub value: f64,
    pub text: String,
}

/// A label every line and a half of text.
pub const LINE_HEIGHT: f64 = 1.5;

/// A round step that divides a range into about this many gaps, rounded up.
pub fn nice_step(range: f64, lines: usize) -> f64 {
    if !(range > 0.0) {
        return 1.0;
    }
    let raw = range / lines.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let norm = raw / mag;
    const LADDER: [f64; 10] = [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    LADDER.into_iter().find(|n| norm <= *n).unwrap_or(10.0) * mag
}

/// Decimals a step needs: 0.01 wants 2, 50 wants 0, 1.5 wants 1.
pub fn decimals_for(step: f64) -> usize {
    let (mut decimals, mut v) = (0, step);
    while decimals < 6 && (v - v.round()).abs() > 1e-9 {
        v *= 10.0;
        decimals += 1;
    }
    decimals
}

pub fn ticks(min: f64, max: f64, most: usize, digits: usize) -> Vec<Tick> {
    if !min.is_finite() || !max.is_finite() || !(max > min) || most < 1 {
        return Vec::new();
    }
    let step = nice_step(max - min, most);
    let decimals = digits.max(decimals_for(step));
    // A hair of tolerance for a tick that lands on the end but for float error.
    let top = max + step * 1e-6;
    let mut out = Vec::new();
    let mut p = (min / step).ceil() * step;
    while p <= top && out.len() < most * 3 {
        let value = (p / step).round() * step;
        out.push(Tick {
            value,
            text: format_price(value, decimals),
        });
        p += step;
    }
    out
}

/// How many labels a plot of this height has room for: 3 to 24.
pub fn wanted_labels(plot: f64, line: f64) -> usize {
    let fit = if line > 0.0 && plot.is_finite() {
        (plot / line) as usize
    } else {
        0
    };
    fit.clamp(3, 24)
}

/// A price with exactly the market's digits.
pub fn format_price(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    let text = format!("{:.*}", digits.min(12), value);
    if text.starts_with('-') && text.chars().all(|c| matches!(c, '-' | '0' | '.')) {
        return text[1..].to_string();
    }
    text
}

/// The most decimals any of these prices arrive with, at most 5.
pub fn fallback_digits(prices: &[f64]) -> usize {
    prices
        .iter()
        .filter(|p| p.is_finite())
        .map(|p| {
            (0..=8)
                .find(|d| format!("{:.*}", *d, p).parse::<f64>() == Ok(*p))
                .unwrap_or(5)
        })
        .max()
        .map_or(2, |d| d.min(5))
}

/// Two decimals for big prices, three for middling, five for small.
pub fn digits_by_size(price: f64) -> usize {
    match price.abs() {
        p if p >= 1000.0 => 2,
        p if p >= 10.0 => 3,
        _ => 5,
    }
}

/// The digits for a market with no broker terms: those its prices arrive with,
/// but never more than a price of that size uses (the feed sends float dust).
pub fn feed_digits(prices: &[f64]) -> usize {
    let seen = fallback_digits(prices);
    match prices.iter().rev().find(|p| p.is_finite() && **p > 0.0) {
        Some(p) => seen.min(digits_by_size(*p)),
        None => seen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(min: f64, max: f64, most: usize, digits: usize) -> Vec<String> {
        ticks(min, max, most, digits)
            .into_iter()
            .map(|t| t.text)
            .collect()
    }

    #[test]
    fn steps_are_the_same_as_on_the_phone() {
        for (range, lines, want) in [
            (6.0, 6, 1.0),
            (3.0, 6, 0.5),
            (100.0, 6, 20.0),
            (3000.0, 6, 500.0),
            (3250.0, 12, 300.0),
        ] {
            assert!((nice_step(range, lines) - want).abs() < 1e-9, "{range}");
        }
        assert_eq!(nice_step(0.0, 6), 1.0);
        assert_eq!(nice_step(-5.0, 6), 1.0);
        assert!(nice_step(100.0, 0) > 0.0);
        for (step, want) in [(5.0, 0), (1.5, 1), (2.5, 1), (0.25, 2), (0.005, 3)] {
            assert_eq!(decimals_for(step), want);
        }
    }

    #[test]
    fn labels_sit_on_round_steps_with_the_markets_digits() {
        assert_eq!(texts(4210.0, 4310.0, 10, 2).len(), 11);
        assert_eq!(texts(4210.0, 4310.0, 10, 2)[1], "4220.00");
        assert_eq!(
            texts(4290.0, 4300.0, 6, 2),
            ["4290.00", "4292.00", "4294.00", "4296.00", "4298.00", "4300.00"]
        );
        assert_eq!(
            texts(1.2, 1.21, 6, 5),
            ["1.20000", "1.20200", "1.20400", "1.20600", "1.20800", "1.21000"]
        );
        assert_eq!(
            texts(0.0, 1.0, 12, 1),
            ["0.0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1.0"]
        );
        for (a, b, n) in [
            (100.0, 100.0, 8),
            (100.0, 50.0, 8),
            (0.0, 100.0, 0),
            (f64::NAN, 100.0, 8),
        ] {
            assert!(ticks(a, b, n, 2).is_empty());
        }
    }

    #[test]
    fn one_label_per_line_and_a_half() {
        for (plot, line, want) in [
            (496.0, 15.75, 24),
            (300.0, 15.75, 19),
            (100.0, 15.75, 6),
            (30.0, 15.75, 3),
            (0.0, 15.75, 3),
            (300.0, 0.0, 3),
        ] {
            assert_eq!(wanted_labels(plot, line), want);
        }
    }

    #[test]
    fn digits_are_read_from_the_prices() {
        assert_eq!(format_price(4293.0, 2), "4293.00");
        assert_eq!(format_price(f64::NAN, 2), "—");
        assert_eq!(fallback_digits(&[3644.96, 3651.33, 3643.2]), 2);
        assert_eq!(fallback_digits(&[1.09384, 1.0938]), 5);
        assert_eq!(fallback_digits(&[208.90449999999998]), 5);
        assert_eq!(fallback_digits(&[]), 2);
        assert_eq!(feed_digits(&[26757.19922, 26166.86914]), 2);
        assert_eq!(feed_digits(&[50773.9, 50775.5]), 1);
        assert_eq!(feed_digits(&[159.475, 159.4825]), 3);
        assert_eq!(feed_digits(&[]), 2);
    }
}
