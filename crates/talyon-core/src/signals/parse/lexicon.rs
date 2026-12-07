//! The words and numbers every reader shares: sides, symbols, the labels for a
//! stop, a target and an entry, whole-word matching, and reading shorthand
//! prices against the market.

use super::Dialect;
use crate::model::Side;

pub(crate) const SYMBOLS: &[(&str, &str)] = &[
    ("xauusd", "XAUUSD"),
    ("xau/usd", "XAUUSD"),
    ("gold", "XAUUSD"),
    ("btcusd", "BTCUSD"),
    ("btc/usd", "BTCUSD"),
    ("bitcoin", "BTCUSD"),
    ("btc", "BTCUSD"),
    ("us30", "US30"),
    ("nas100", "NAS100"),
    ("nasdaq", "NAS100"),
    ("eurusd", "EURUSD"),
    ("gbpusd", "GBPUSD"),
    ("usdjpy", "USDJPY"),
    ("xagusd", "XAGUSD"),
    ("silver", "XAGUSD"),
    ("ethusd", "ETHUSD"),
    ("ethereum", "ETHUSD"),
    ("audusd", "AUDUSD"),
    ("nzdusd", "NZDUSD"),
    ("usdcad", "USDCAD"),
    ("usdchf", "USDCHF"),
    ("us500", "SP500"),
    ("sp500", "SP500"),
    ("us100", "NAS100"),
    ("ger40", "GER40"),
    ("ger30", "GER40"),
    ("uk100", "UK100"),
    ("usoil", "USOIL"),
];

// A market bias ("bullish cup and handle") is not an order direction.
pub(crate) const BUY: &[&str] = &["buy", "long"];

pub(crate) const SELL: &[&str] = &["sell", "short"];

pub(crate) const STOP_LABELS: &[&str] = &["sl", "stop loss", "stoploss", "s/l", "s.l", "stop"];

pub(crate) const HARD_STOP_LABELS: &[&str] = &["hard stop", "hard sl", "hard-stop"];

/// "Collect" is what several of these channels call a target.
pub(crate) const TARGET_LABELS: &[&str] = &[
    "tp1",
    "tp2",
    "tp3",
    "tp4",
    "tp5",
    "tp",
    "take profit",
    "target",
    "t/p",
    "collect",
];

/// "Relayer" is what they call a layer: a second and third entry behind the
/// first, averaging into the same idea.
pub(crate) const ENTRY_LABELS: &[&str] = &[
    "entry",
    "entries",
    "buy limit",
    "sell limit",
    "buy stop",
    "sell stop",
    "zone",
    "layer",
    "layers",
    "relayer",
    "relayers",
    "re layer",
    "@",
];

/// "720 pips", "+200 pips", "running 60'pips": a result being reported.
pub(crate) fn reports_pips(lower: &str) -> bool {
    lower.match_indices("pip").any(|(i, _)| {
        let before =
            lower[..i].trim_end_matches(|c: char| c == ' ' || c == '\'' || c == '\u{2019}');
        before
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_digit())
    })
}

pub(crate) fn symbol(lower: &str, dialect: &Dialect) -> Option<String> {
    // Longest alias first, so "btcusd" is not read as "btc".
    let mut aliases: Vec<(&str, &str)> = dialect
        .symbols
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    aliases.extend_from_slice(SYMBOLS);
    aliases.sort_by_key(|(a, _)| std::cmp::Reverse(a.len()));
    aliases
        .iter()
        .find(|(a, _)| lower.contains(*a))
        .map(|(_, s)| s.to_string())
}

pub(crate) fn direction(lower: &str, dialect: &Dialect) -> Option<Side> {
    let extra_buy: Vec<&str> = dialect.buy_words.iter().map(String::as_str).collect();
    let extra_sell: Vec<&str> = dialect.sell_words.iter().map(String::as_str).collect();
    let buy_at = [first_word_of(lower, BUY), first_word_of(lower, &extra_buy)]
        .into_iter()
        .flatten()
        .min();
    let sell_at = [
        first_word_of(lower, SELL),
        first_word_of(lower, &extra_sell),
    ]
    .into_iter()
    .flatten()
    .min();
    match (buy_at, sell_at) {
        // Whichever the message says first is the instruction; the other is
        // usually commentary ("the sell off is done, buy now").
        (Some(b), Some(s)) => Some(if b <= s { Side::Buy } else { Side::Sell }),
        (Some(_), None) => Some(Side::Buy),
        (None, Some(_)) => Some(Side::Sell),
        (None, None) => None,
    }
}

pub(crate) fn first_word_of(lower: &str, words: &[&str]) -> Option<usize> {
    words.iter().filter_map(|w| find_word(lower, w)).min()
}

/// `contains` on a whole word only: "buy" must not match inside "buyer", and
/// "tp" must not match inside "tpx".
/// Every whole-word `from` replaced by `to`, for each alias in turn.
pub(crate) fn with_aliases(text: &str, aliases: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (from, to) in aliases {
        let from = from.to_lowercase();
        let mut done = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(at) = find_word(rest, &from) {
            done.push_str(&rest[..at]);
            done.push_str(to);
            rest = &rest[at + from.len()..];
        }
        done.push_str(rest);
        out = done;
    }
    out
}

pub(crate) fn find_word(hay: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let b = hay.as_bytes();
    let n = needle.as_bytes();
    let boundary = |c: u8| !c.is_ascii_alphanumeric();
    let mut from = 0;
    while let Some(rel) = hay[from..].find(needle) {
        let at = from + rel;
        let before_ok = at == 0 || boundary(b[at - 1]);
        let after = at + n.len();
        let after_ok = after >= b.len() || boundary(b[after]);
        if before_ok && after_ok {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// Every price that follows one of these labels, in the order written, with
/// duplicates removed — "tp1 3013 tp2 3023" and "tp 3013, 3023" both give two.
///
/// A label owns the prices up to the end of its line or the next label of any
/// kind, so "sl 2993 tp 3013" does not read 3013 as a second stop.
pub(crate) fn all_labelled(
    lower: &str,
    labels: &[&str],
    dialect: &Dialect,
    reference: f64,
) -> Vec<f64> {
    let mut found: Vec<(usize, f64)> = Vec::new();
    for label in labels {
        let mut from = 0;
        while from < lower.len() {
            let Some(rel) = find_word(&lower[from..], label) else {
                break;
            };
            let start = from + rel;
            let at = start + label.len();
            for w in numbers_until_next_field(&lower[at..]) {
                found.push((at + w.at, complete(w, dialect, reference)));
            }
            // These channels write the price first as often as not: "25
            // relayer", "33 collect", "<price> & <price> layers" - every
            // price on the line in front of the label belongs to it, not just
            // the last one (reading only the last dropped the middle layer).
            for w in numbers_before(&lower[..start]) {
                found.push((w.at, complete(w, dialect, reference)));
            }
            from = at;
        }
    }
    found.sort_by_key(|(at, _)| *at);
    let mut out: Vec<f64> = Vec::new();
    for (_, p) in found {
        // A completed price can still be nothing when there was no reference
        // to read it against, and nothing is not a price.
        if p > 0.0 && !out.iter().any(|q| (q - p).abs() < f64::EPSILON) {
            out.push(p);
        }
    }
    out
}

/// The number immediately in front of a label, on the same line, with nothing
/// but spaces between them — so "sl 07" cannot take the entry off the line
/// above, and "buy 3003 sl" would not either.
pub(crate) fn numbers_before(head: &str) -> Vec<Written> {
    let Some(last) = number_before(head) else {
        return Vec::new();
    };
    let line_start = head.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = head[line_start..].trim_end();
    // Everything on the line ahead of the last number, when it is nothing but
    // prices joined by "&", "and", "," or spaces, is the same list.
    let all: Vec<Written> = numbers(line);
    let Some(mut keep_from) = all.iter().rposition(|w| line_start + w.at == last.at) else {
        return vec![last];
    };
    while keep_from > 0 {
        let prev = all[keep_from - 1];
        let gap_start = prev.at + written_len(&line[prev.at..]);
        let gap = line[gap_start..all[keep_from].at].trim();
        if !(gap.is_empty() || gap == "&" || gap == "and" || gap == "," || gap == "/") {
            break;
        }
        keep_from -= 1;
    }
    all[keep_from..]
        .iter()
        .map(|w| Written {
            at: line_start + w.at,
            ..*w
        })
        .collect()
}

pub(crate) fn number_before(head: &str) -> Option<Written> {
    let line_start = head.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &head[line_start..];
    let trimmed = line.trim_end();
    let last = numbers(trimmed).pop()?;
    // A price already owned by a preceding field is not a reversed label.
    // Without this, "SL 1990 TP 2020" also made 1990 a target, rejecting an
    // otherwise valid market signal (or borrowing an entry as a stop).
    let prefix = &trimmed[..last.at];
    if STOP_LABELS
        .iter()
        .chain(TARGET_LABELS)
        .chain(ENTRY_LABELS)
        .chain(HARD_STOP_LABELS)
        .any(|label| find_word(prefix, label).is_some())
        || first_word_of(prefix, BUY).is_some()
        || first_word_of(prefix, SELL).is_some()
    {
        return None;
    }
    if last.at + written_len(&trimmed[last.at..]) != trimmed.len() {
        return None;
    }
    Some(Written {
        at: line_start + last.at,
        ..last
    })
}

/// Prices from the start of `tail`, stopping at a newline or at the next field
/// label, whichever comes first.
pub(crate) fn numbers_until_next_field(tail: &str) -> Vec<Written> {
    let line_end = tail.find('\n').unwrap_or(tail.len());
    let mut end = line_end;
    for label in STOP_LABELS.iter().chain(TARGET_LABELS).chain(ENTRY_LABELS) {
        if let Some(at) = find_word(&tail[..line_end], label) {
            // A label at position 0 is the rest of the one we just read —
            // "tp" then "1" in "tp1" — not the start of the next field.
            if at > 0 {
                end = end.min(at);
            }
        }
    }
    numbers(&tail[..end])
}

/// A number as written: where it starts, its value, and how many digits it has
/// before the decimal point. The digit count is what makes shorthand readable.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Written {
    pub(crate) at: usize,
    pub(crate) value: f64,
    pub(crate) digits: usize,
}

/// Every number in the text, skipping the ones that are plainly not prices:
/// pip counts, lot sizes, percentages.
pub(crate) fn numbers(text: &str) -> Vec<Written> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            // A trailing dot is punctuation, not a decimal point.
            let raw = text[start..i].trim_end_matches('.');
            let rest = text[i..].trim_start();
            let is_quantity =
                rest.starts_with("pip") || rest.starts_with('%') || rest.starts_with("lot");
            let digits = raw.split('.').next().unwrap_or(raw).len();
            // Zero is kept: "TP3 00" is a shorthand price, and dropping it
            // silently loses the last target of every signal these channels
            // post.
            if let Ok(v) = raw.parse::<f64>() {
                if !is_quantity && (v > 0.0 || digits > 0) {
                    out.push(Written {
                        at: start,
                        value: v,
                        digits,
                    });
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Turn a price as written into a price.
///
/// Half these channels post gold in shorthand: "91 BUY", "SL 83", "TP3 00",
/// where the number is the last two digits of a four-digit price. A human
/// reads it against the price on their screen, so that is what this does —
/// "91" with gold at 2801 is 2804, and "00" is 2813 rather than zero.
///
/// With no reference price there is nothing to read it against, so the number
/// is taken as written. That is the safe direction: a stop at 91 is refused
/// for being on the wrong side of the entry, where a wrong completion would
/// quietly place a real order in the wrong place.
pub(crate) fn complete(written: Written, dialect: &Dialect, reference: f64) -> f64 {
    let price = if dialect.price_shift == 0 {
        written.value
    } else {
        written.value * 10f64.powi(dialect.price_shift)
    };
    // Only shorthand gets completed: something written with as many digits as
    // the reference is already a price.
    if reference <= 0.0 || written.digits >= digits_of(reference) || written.digits > 3 {
        return price;
    }
    let m = 10f64.powi(written.digits as i32);
    let base = (reference / m).round() * m;
    [base + price - m, base + price, base + price + m]
        .into_iter()
        .filter(|p| *p > 0.0)
        .min_by(|a, b| {
            (a - reference)
                .abs()
                .partial_cmp(&(b - reference).abs())
                .unwrap()
        })
        .unwrap_or(price)
}

/// Replace a label and the number after it with spaces, so a later pass over
/// the same text cannot read it again. Positions are preserved, because the
/// order things were written in is how this decides what a label owns.
pub(crate) fn blank_labels(text: &str, labels: &[&str]) -> String {
    let mut out = text.to_string();
    for label in labels {
        while let Some(at) = find_word(&out, label) {
            let after = at + label.len();
            let end = numbers_until_next_field(&out[after..])
                .first()
                .map(|w| after + w.at + written_len(&out[after + w.at..]))
                .unwrap_or(after);
            let blanked: String = out[at..end].chars().map(|_| ' ').collect();
            out.replace_range(at..end, &blanked);
        }
    }
    out
}

pub(crate) fn written_len(from: &str) -> usize {
    from.bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b'.')
        .count()
        .max(1)
}

pub(crate) fn digits_of(price: f64) -> usize {
    let mut n = price.abs().trunc() as u64;
    let mut d = 0;
    while n > 0 {
        n /= 10;
        d += 1;
    }
    d.max(1)
}

/// "SL3043" written without the space, which a whole-word search cannot see:
/// the digit after "sl" is alphanumeric, so the label never matches and the
/// stop is read as a bare number or missed altogether. Only the stop labels
/// are separated -- doing the same to "tp1" would split it into the label "tp"
/// and a target of 1.
pub(crate) fn unglue_stop(lower: &str) -> String {
    let mut out = String::with_capacity(lower.len() + 4);
    let b = lower.as_bytes();
    let mut i = 0;
    'outer: while i < b.len() {
        for label in STOP_LABELS {
            let end = i + label.len();
            if end < b.len()
                && lower[i..].starts_with(*label)
                && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
                && b[end].is_ascii_digit()
            {
                out.push_str(label);
                out.push(' ');
                i = end;
                continue 'outer;
            }
        }
        // Push the whole character: the text is arbitrary UTF-8 and these
        // channels are full of emoji, so stepping a byte at a time would cut
        // one in half and panic on the slice.
        let c = lower[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}
