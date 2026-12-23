//! Every money figure the app shows, in the account's own currency. Never
//! assumes dollars, and never tells a result by colour alone.

pub const MINUS: &str = "−";

pub fn sign(currency: &str) -> Option<&'static str> {
    match currency.trim().to_ascii_uppercase().as_str() {
        "GBP" => Some("£"),
        "USD" => Some("$"),
        "EUR" => Some("€"),
        _ => None,
    }
}

/// "1234567.5" as "1,234,567.50".
pub fn grouped(value: f64, decimals: usize) -> String {
    let body = format!("{:.*}", decimals.min(8), value.abs());
    let (whole, rest) = body
        .split_once('.')
        .map_or((body.as_str(), None), |(w, r)| (w, Some(r)));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    match rest {
        Some(r) => format!("{out}.{r}"),
        None => out,
    }
}

/// "£1,234.50", "−£2.13", signed "+£5.00"; "4.10 CHF"; "4.10".
pub fn format(value: f64, currency: &str, signed: bool) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    let body = grouped(value, 2);
    let zero = body.chars().all(|c| matches!(c, '0' | '.' | ','));
    let lead = match () {
        _ if zero => "",
        _ if value < 0.0 => MINUS,
        _ if signed => "+",
        _ => "",
    };
    let ccy = currency.trim().to_ascii_uppercase();
    match sign(&ccy) {
        Some(s) => format!("{lead}{s}{body}"),
        None if ccy.is_empty() => format!("{lead}{body}"),
        None => format!("{lead}{body} {ccy}"),
    }
}

/// "▲ +£24.57", "▼ −£2.13", "£0.00".
pub fn words(value: f64, currency: &str) -> String {
    let text = format(value, currency, true);
    if text.starts_with('+') {
        format!("▲ {text}")
    } else if text.starts_with(MINUS) {
        format!("▼ {text}")
    } else {
        text
    }
}

/// A number as it is typed: no needless zeros.
pub fn plain(v: f64) -> String {
    let s = format!("{v:.8}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.to_string()
    }
}

/// A number as someone types it, with a point or a comma. None when it is not one.
pub fn typed(text: &str) -> Option<f64> {
    let t = text.trim().replace(' ', "").replace(',', ".");
    if t.is_empty()
        || t.matches('.').count() > 1
        || !t.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_has_its_sign_its_currency_and_an_arrow() {
        assert_eq!(format(1234.5, "GBP", false), "£1,234.50");
        assert_eq!(format(-2.13, "gbp", false), "−£2.13");
        assert_eq!(format(5.0, "USD", true), "+$5.00");
        assert_eq!(format(4.1, "CHF", false), "4.10 CHF");
        assert_eq!(format(4.1, "", false), "4.10");
        assert_eq!(format(f64::NAN, "GBP", false), "—");
        assert_eq!(words(24.57, "GBP"), "▲ +£24.57");
        assert_eq!(words(-2.13, "GBP"), "▼ −£2.13");
        assert_eq!(words(-0.001, "GBP"), "£0.00");
        assert_eq!(grouped(1234567.0, 0), "1,234,567");
    }

    #[test]
    fn reads_what_is_typed() {
        assert_eq!(typed("0,5"), Some(0.5));
        assert_eq!(typed(" 4000.25 "), Some(4000.25));
        for bad in ["1.2.3", "-1", "", "."] {
            assert_eq!(typed(bad), None, "{bad}");
        }
        assert_eq!(plain(0.1), "0.1");
        assert_eq!(plain(50.0), "50");
        assert_eq!(plain(0.0), "0");
    }
}
