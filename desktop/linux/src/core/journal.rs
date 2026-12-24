//! The words and figures of the journal.

pub const RESULTS: [(&str, &str); 5] = [
    ("", "Read it from the profit"),
    ("win", "✓ Win"),
    ("loss", "✕ Loss"),
    ("breakeven", "– Breakeven"),
    ("open", "○ Open"),
];

pub fn result(key: &str) -> &'static str {
    if key.is_empty() {
        "No result yet"
    } else {
        RESULTS
            .iter()
            .find(|r| r.0 == key)
            .map_or("No result yet", |r| r.1)
    }
}

pub fn side(s: &str) -> &'static str {
    if s.eq_ignore_ascii_case("sell") {
        "▼ Sell"
    } else {
        "▲ Buy"
    }
}

pub fn rate(r: Option<f64>) -> String {
    r.map_or("—".into(), |r| format!("{:.0}%", r * 100.0))
}

/// A number that may be below zero; empty is none.
pub fn figure(s: &str) -> Result<Option<f64>, ()> {
    let t = s.trim().replace(',', "").replace('−', "-");
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(Some)
        .ok_or(())
}

/// "London, A+" as separate words, each once.
pub fn tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
            out.push(t.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_and_tags_as_typed() {
        assert_eq!(
            (figure("−1,200.5"), figure(" "), figure("x")),
            (Ok(Some(-1200.5)), Ok(None), Err(()))
        );
        assert_eq!(tags("London, A+,, london"), ["London", "A+"]);
        assert_eq!(
            (result("win"), side("SELL"), rate(Some(0.5))),
            ("✓ Win", "▼ Sell", "50%".into())
        );
    }
}
