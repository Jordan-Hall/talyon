//! Exact decimal text to integer units, and back.
use alloc::string::String;

/// Parse a decimal string ("84824.99", "0.00006000", "5.273e-05") into an
/// integer number of `10^-decimals` units, rounding half away from zero at
/// the last place. `None` for anything that is not a plain finite number or
/// that overflows.
pub fn parse_units(s: &str, decimals: u32) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], s[i + 1..].parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (int_part, frac_part) = match mantissa.find('.') {
        Some(i) => (&mantissa[..i], &mantissa[i + 1..]),
        None => (mantissa, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part
        .bytes()
        .chain(frac_part.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // digits = int_part ++ frac_part, scaled by 10^(exp - frac_len); we want
    // value * 10^decimals.
    let shift = i64::from(decimals) + i64::from(exp) - frac_part.len() as i64;
    let total = int_part.len() + frac_part.len();
    // Digits kept; the rest are below the last place. Negative when even the
    // first digit is further down than the one that decides the rounding.
    let keep = total as i64 + shift.min(0);
    let mut acc: u64 = 0;
    for (i, b) in int_part.bytes().chain(frac_part.bytes()).enumerate() {
        let d = u64::from(b - b'0');
        if (i as i64) < keep {
            acc = acc.checked_mul(10)?.checked_add(d)?;
        } else {
            if i as i64 == keep && d >= 5 {
                acc = acc.checked_add(1)?;
            }
            break;
        }
    }
    if acc != 0 {
        for _ in 0..shift {
            acc = acc.checked_mul(10)?;
        }
    }
    let v = if neg {
        -i128::from(acc)
    } else {
        i128::from(acc)
    };
    i64::try_from(v).ok()
}

/// Format integer units with `decimals` places ("8482499", 2 → "84824.99").
pub fn format_units(v: i64, decimals: u32) -> String {
    use core::fmt::Write;
    let mut out = String::new();
    let neg = v < 0;
    let a = (v as i128).unsigned_abs();
    let p = 10u128.pow(decimals);
    if neg {
        out.push('-');
    }
    let _ = write!(out, "{}", a / p);
    if decimals > 0 {
        let _ = write!(out, ".{:0width$}", a % p, width = decimals as usize);
    }
    out
}

/// `10^n` as i64.
pub const fn pow10(n: u32) -> i64 {
    let mut v = 1i64;
    let mut i = 0;
    while i < n {
        v *= 10;
        i += 1;
    }
    v
}

/// Round `price` down to a multiple of `tick` (floor, also for negatives).
pub fn floor_to(price: i64, tick: i64) -> i64 {
    price.div_euclid(tick) * tick
}
/// Round `price` up to a multiple of `tick`.
pub fn ceil_to(price: i64, tick: i64) -> i64 {
    -((-price).div_euclid(tick) * tick)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_venue_text_exactly() {
        assert_eq!(parse_units("84824.99", 2), Some(8_482_499));
        assert_eq!(parse_units("84825", 2), Some(8_482_500));
        assert_eq!(parse_units("0.00006000", 8), Some(6_000));
        assert_eq!(parse_units("0.0707685", 8), Some(7_076_850));
        assert_eq!(parse_units("5.273e-05", 8), Some(5_273));
        assert_eq!(parse_units("5.1e-05", 8), Some(5_100));
        assert_eq!(parse_units("84822.9", 2), Some(8_482_290));
        assert_eq!(parse_units("84823.06000000", 2), Some(8_482_306));
        assert_eq!(
            parse_units("0.000000005", 8),
            Some(1),
            "half rounds away from zero"
        );
        assert_eq!(parse_units("0.000000004", 8), Some(0));
        assert_eq!(parse_units("5.1e-10", 8), Some(0), "far below one unit");
        assert_eq!(parse_units("8.08809781e-97", 8), Some(0));
        assert_eq!(parse_units("5e-9", 8), Some(1));
        assert_eq!(parse_units("0e2000000000", 8), Some(0));
        assert_eq!(parse_units("1e2147483647", 8), None);
        assert_eq!(parse_units("1e-2147483648", 8), Some(0));
        assert_eq!(parse_units("-9223372036854775808", 0), Some(i64::MIN));
        assert_eq!(parse_units("9223372036854775808", 0), None);
        assert_eq!(parse_units("-1.5", 1), Some(-15));
        assert_eq!(parse_units("1e3", 0), Some(1000));
        assert_eq!(parse_units("abc", 2), None);
        assert_eq!(parse_units("", 2), None);
        assert_eq!(parse_units(".", 2), None);
        assert_eq!(parse_units("99999999999999999999", 2), None);
    }
    #[test]
    fn formats_and_rounds() {
        assert_eq!(format_units(8_482_499, 2), "84824.99");
        assert_eq!(format_units(-5, 2), "-0.05");
        assert_eq!(format_units(7, 0), "7");
        assert_eq!(floor_to(1234, 100), 1200);
        assert_eq!(ceil_to(1234, 100), 1300);
        assert_eq!(ceil_to(1200, 100), 1200);
        assert_eq!(floor_to(-1, 100), -100);
    }
}
