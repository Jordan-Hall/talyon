//! A channel's pinned "how to take the trade" post, read into rules.
//!
//! Channels pin a post that says how their calls are meant to be taken: how
//! many entries, the stop and target in pips, when to go to breakeven, the
//! size to use while learning. This
//! reads such a post into the same partial overlay a trader's own rules use
//! (`SourceRules`), plus what the overlay has no field for (markets, a
//! default stop and target, lot and risk advice), and keeps a plain line for
//! each rule it read so the owner can see what it understood.
//!
//! What it never does, by construction:
//! - switch a channel or topic on, or choose Auto: nothing here has a mode;
//! - apply a channel's lot or risk advice: those are shown, never used;
//! - read a number the sentence does not hold: every value is taken from the
//!   words beside it, and the tests check each number appears in the post.
//!
//! A sentence that looks like a rule but matched nothing is returned in
//! `unread`, so a gap is visible instead of silently ignored.

use serde::{Deserialize, Serialize};

use super::parse::lexicon::SYMBOLS;
use super::source_rules::{BreakevenRule, ExitRule, LayerRule, Partial, Runner, SourceRules};

/// What the pinned posts say, read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PinnedRead {
    /// One short line for a card.
    pub summary: String,
    /// One plain sentence per rule read, in the order the post gives them.
    pub lines: Vec<String>,
    /// Sentences that look like rules but were not understood.
    pub unread: Vec<String>,
    /// The markets the post names, as the desk spells them.
    pub symbols: Vec<String>,
    /// The market for a call that names none, when the post names exactly one.
    pub default_symbol: Option<String>,
    /// The overlay laid under a member's own trader settings. Only the fields
    /// the post states are set.
    pub rules: SourceRules,
    /// A stop for calls that give none ("100 pip stop loss").
    pub stop_pips: Option<f64>,
    /// Targets for calls that give none ("100 pip take profit").
    pub target_pips: Vec<f64>,
    /// Lot advice. Shown only: never applied to a member's account.
    pub lot_size: Option<f64>,
    /// Risk advice in per cent. Shown only.
    pub risk_pct: Option<f64>,
}

impl PinnedRead {
    /// True when nothing in the posts was read as a rule.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// Read every pinned post of a channel, its own first. A later post does not
/// overwrite a value an earlier one set: a topic's own pin wins over the
/// group's.
pub fn read(posts: &[&str]) -> PinnedRead {
    let mut r = PinnedRead::default();
    for post in posts {
        let symbols = symbols_in(&post.to_lowercase());
        for s in symbols {
            if !r.symbols.contains(&s) {
                r.symbols.push(s);
            }
        }
        for sentence in sentences(post) {
            read_sentence(&sentence, &mut r);
        }
    }
    if !r.symbols.is_empty() {
        let markets = r
            .symbols
            .iter()
            .map(|s| market_name(s))
            .collect::<Vec<_>>()
            .join(", ");
        r.lines.insert(0, format!("Trades {markets}"));
    }
    if r.symbols.len() == 1 {
        r.default_symbol = r.symbols.first().cloned();
    }
    r.summary = summary(&r);
    r
}

fn market_name(symbol: &str) -> String {
    match symbol {
        "XAUUSD" => "gold".into(),
        "XAGUSD" => "silver".into(),
        "BTCUSD" => "Bitcoin".into(),
        "ETHUSD" => "Ethereum".into(),
        "NAS100" => "Nasdaq".into(),
        "GER40" => "DAX".into(),
        "SP500" => "S&P 500".into(),
        "USOIL" => "oil".into(),
        other => other.into(),
    }
}

/// The pill text: the few rules a member most needs before a trade.
fn summary(r: &PinnedRead) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(stop) = r.stop_pips {
        parts.push(format!("{}-pip stop", num(stop)));
    }
    if let Some(t) = r.target_pips.first() {
        parts.push(format!("{}-pip target", num(*t)));
    }
    if r.rules.layer_only_when_told {
        parts.push("layers only when told".into());
    } else if let Some(l) = r.rules.layers {
        parts.push(if l.count == 1 {
            "one entry".into()
        } else {
            format!("{} entries", l.count)
        });
    }
    if r.rules.breakeven.is_some_and(|b| b.at_tp1) {
        parts.push("breakeven at TP1".into());
    } else if let Some(p) = r.rules.breakeven.and_then(|b| b.at_pips) {
        parts.push(format!("breakeven at +{} pips", num(p)));
    }
    if r.rules
        .exit
        .as_ref()
        .is_some_and(|e| !e.partials.is_empty())
    {
        parts.push("partials at targets".into());
    }
    if parts.is_empty() {
        if let Some(first) = r.lines.first() {
            return first.clone();
        }
    }
    let mut s = parts.join(", ");
    if let Some(c) = s.get(0..1) {
        s = c.to_uppercase() + &s[1..];
    }
    s
}

/// Lines of the post, split again at sentence ends, bullets and emoji gone.
fn sentences(post: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in post.lines() {
        for part in line.split(". ") {
            let clean: String = part
                .chars()
                .filter(|c| c.is_ascii() || *c == '£' || *c == '–' || *c == '—')
                .collect();
            let clean = clean.replace(['–', '—'], "-");
            let clean = clean
                .trim_matches(|c: char| {
                    c.is_whitespace() || matches!(c, '*' | '-' | '|' | '.' | ':')
                })
                .trim()
                .to_string();
            if clean.len() >= 3 {
                out.push(clean);
            }
        }
    }
    out
}

/// Words and numbers of a sentence, lower case. "2-3" stays one token.
fn tokens(s: &str) -> Vec<String> {
    let mut lower = s.to_lowercase();
    for (from, to) in [
        ("break even", "breakeven"),
        ("break-even", "breakeven"),
        ("stop loss", "sl"),
        ("stoploss", "sl"),
        ("take profit", "tp"),
        ("take-profit", "tp"),
        ("stop-loss", "sl"),
    ] {
        lower = lower.replace(from, to);
    }
    lower
        .split(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '(' | ')' | '|' | ';' | '!' | '?' | ':')
        })
        .map(|t| {
            t.trim_matches(|c: char| matches!(c, '.' | '\'' | '"'))
                .to_string()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

fn number(t: &str) -> Option<f64> {
    let t = t.trim_start_matches(['+', '$', '£']).trim_end_matches('%');
    t.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

/// "2-3" or "2" as a range.
fn range(t: &str) -> Option<(usize, usize)> {
    if let Some((a, b)) = t.split_once('-') {
        let (a, b) = (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?);
        return (a >= 1 && b >= a && b <= 20).then_some((a, b));
    }
    let n = t.parse::<usize>().ok()?;
    (1..=20).contains(&n).then_some((n, n))
}

fn num(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

fn is_pips(t: &str) -> bool {
    matches!(t, "pip" | "pips" | "pipz")
}

/// Words that name what an "N pips" figure is.
const PIP_LABELS: &[&str] = &["sl", "stop", "tp", "target", "targets", "tp1", "tp2", "tp3"];

/// The label written before "N pips" ("sl 100 pips", "stop loss of 100
/// pips", "sl will be 50 pips"): up to two small words may sit between.
fn label_before(tok: &[String], i: usize) -> Option<&str> {
    const FILLER: &[&str] = &[
        "of", "is", "will", "be", "at", "=", "around", "about", "max", "maximum", "always",
        "usually",
    ];
    let mut j = i.checked_sub(2)?;
    for _ in 0..3 {
        let t = tok[j].as_str();
        if PIP_LABELS.contains(&t) {
            return Some(t);
        }
        if !FILLER.contains(&t) || j == 0 {
            return None;
        }
        j -= 1;
    }
    None
}

/// Where "N pips" sits next to one of `words`: "100 pip stop loss", "stop
/// loss of 100 pips", "sl 100 pips". A sentence keeps one order, set by its
/// first labelled figure, so in "SL 30 pips TP 60 pips" the 30 belongs to the
/// stop (not to the TP after it), and in "100 pip SL | 100 pip TP" the second
/// 100 belongs to the TP (not to the SL before it).
fn pips_near(tok: &[String], words: &[&str]) -> Option<f64> {
    let figures: Vec<(usize, f64)> = tok
        .iter()
        .enumerate()
        .filter(|(i, t)| *i > 0 && is_pips(t))
        .filter_map(|(i, _)| number(&tok[i - 1]).map(|v| (i, v)))
        .collect();
    let after = |i: usize| {
        tok.get(i + 1)
            .map(String::as_str)
            .filter(|a| PIP_LABELS.contains(a))
    };
    let label_first = figures.iter().find_map(|&(i, _)| {
        if label_before(tok, i).is_some() {
            Some(true)
        } else if after(i).is_some() {
            Some(false)
        } else {
            None
        }
    })?;
    figures.iter().find_map(|&(i, v)| {
        let label = if label_first {
            label_before(tok, i)
        } else {
            after(i)
        };
        label.filter(|l| words.contains(l)).map(|_| v)
    })
}

/// Where a sentence speaks of breakeven: "breakeven", or "BE" used as one
/// ("move sl to be once tp1 hits", "BE at 30 pips"), never the verb ("will be").
fn breakeven_at(tok: &[String]) -> Option<usize> {
    tok.iter().enumerate().find_map(|(i, t)| {
        if t == "breakeven" || t == "b/e" {
            return Some(i);
        }
        if t != "be" {
            return None;
        }
        let prev = if i > 0 { tok[i - 1].as_str() } else { "" };
        let next = tok.get(i + 1).map(String::as_str).unwrap_or("");
        let prev_ok = matches!(
            prev,
            "" | "to" | "sl" | "stop" | "move" | "set" | "at" | "@"
        );
        let next_ok = matches!(
            next,
            "" | "at" | "once" | "when" | "after" | "@" | "on" | "if"
        );
        (prev_ok && next_ok).then_some(i)
    })
}

/// "no layering", "don't layer", "do not layer": a no that is about layering.
fn says_no_layering(tok: &[String]) -> bool {
    tok.iter().enumerate().any(|(i, t)| {
        if !matches!(t.as_str(), "layering" | "layers" | "layer") {
            return false;
        }
        let prev = if i > 0 { tok[i - 1].as_str() } else { "" };
        let prev2 = if i > 1 { tok[i - 2].as_str() } else { "" };
        matches!(prev, "no" | "dont" | "don't" | "never" | "without")
            || (prev == "not" && matches!(prev2, "do" | "will" | "must" | "should"))
    })
}

fn has(tok: &[String], word: &str) -> bool {
    tok.iter().any(|t| t == word)
}

fn has_any(tok: &[String], words: &[&str]) -> bool {
    tok.iter().any(|t| words.contains(&t.as_str()))
}

const RULE_WORDS: &[&str] = &[
    "lot",
    "lots",
    "risk",
    "layer",
    "layers",
    "layering",
    "entry",
    "entries",
    "tp",
    "tp1",
    "tp2",
    "sl",
    "breakeven",
    "partial",
    "partials",
    "runner",
    "pips",
    "pip",
    "limit",
    "limits",
    "trail",
    "trailing",
];

fn read_sentence(sentence: &str, r: &mut PinnedRead) {
    let tok = tokens(sentence);
    let before = r.lines.len();
    let gold = r.symbols.is_empty() || r.symbols.iter().any(|s| s == "XAUUSD");
    let dollars = |pips: f64| {
        if gold {
            format!(" (${:.2} per 0.01 lot on gold)", pips * 0.10)
        } else {
            String::new()
        }
    };

    // Stop and target in pips.
    if r.stop_pips.is_none() {
        if let Some(v) = pips_near(&tok, &["sl", "stop"]) {
            r.stop_pips = Some(v);
            r.lines.push(format!("Stop {} pips{}", num(v), dollars(v)));
        }
    }
    if r.target_pips.is_empty() {
        if let Some(v) = pips_near(&tok, &["tp", "target", "targets"]) {
            r.target_pips.push(v);
            r.lines
                .push(format!("Target {} pips{}", num(v), dollars(v)));
        }
    }

    // Entries and layers.
    if r.rules.layers.is_none() && !r.rules.layer_only_when_told {
        if says_no_layering(&tok) {
            r.rules.layers = Some(LayerRule {
                count: 1,
                spacing_pips: 0.0,
            });
            r.lines.push("One entry, no layering".into());
        } else if let Some((lo, hi, i)) = tok.iter().enumerate().find_map(|(i, t)| {
            let next = tok.get(i + 1).map(String::as_str).unwrap_or("");
            let next2 = tok.get(i + 2).map(String::as_str).unwrap_or("");
            let counts = matches!(next, "entries" | "layers" | "entry" | "layer")
                && (next != "entry" || matches!(next2, "layers" | "layer" | "entries"));
            if counts {
                range(t).map(|(a, b)| (a, b, i))
            } else {
                None
            }
        }) {
            let spacing = tok[i..].iter().position(|t| t == "every").and_then(|j| {
                let k = i + j;
                tok.get(k + 2)
                    .filter(|t| is_pips(t))
                    .and_then(|_| number(&tok[k + 1]))
            });
            if lo == 1 && hi > 1 {
                r.rules.layer_only_when_told = true;
                r.lines.push(format!(
                    "One entry; up to {hi} when the channel says to layer"
                ));
            } else {
                r.rules.layers = Some(LayerRule {
                    count: lo,
                    spacing_pips: spacing.unwrap_or(0.0),
                });
                let shown = if lo == hi {
                    format!("{lo}")
                } else {
                    format!("{lo}-{hi}")
                };
                let gap = spacing
                    .map(|g| format!(", {} pips apart", num(g)))
                    .unwrap_or_default();
                r.lines.push(if lo == 1 {
                    "One entry".into()
                } else {
                    format!("{shown} entries{gap}")
                });
            }
        } else if has(&tok, "layer") && has(&tok, "only") && has_any(&tok, &["when", "if"]) {
            r.rules.layer_only_when_told = true;
            r.lines
                .push("One entry; a layer only when the channel says".into());
        }
    }

    // Breakeven.
    if let Some(k) = breakeven_at(&tok).filter(|_| r.rules.breakeven.is_none()) {
        let at_tp1 = has_any(&tok, &["tp1", "tp"]) && !tok.iter().any(|t| t == "tp2" || t == "tp3");
        // The pips after the breakeven word: in "100 pip SL, BE at 30 pips" that is 30.
        let at_pips = tok
            .iter()
            .enumerate()
            .skip(k + 1)
            .find_map(|(i, t)| (is_pips(t) && i > 0).then(|| number(&tok[i - 1])).flatten());
        if at_tp1 || at_pips.is_some() {
            r.rules.breakeven = Some(BreakevenRule { at_tp1, at_pips });
            r.lines.push(match (at_tp1, at_pips) {
                (true, Some(p)) => format!("Stop to breakeven at TP1 or +{} pips", num(p)),
                (true, None) => "Stop to breakeven once TP1 hits".into(),
                (false, Some(p)) => format!("Stop to breakeven at +{} pips", num(p)),
                (false, None) => unreachable!(),
            });
        }
    }

    // Partials: "close 50% at TP1".
    let mut partials: Vec<Partial> = Vec::new();
    for (i, t) in tok.iter().enumerate() {
        if !t.ends_with('%') {
            continue;
        }
        let Some(pct) = number(t).filter(|p| *p > 0.0 && *p <= 100.0) else {
            continue;
        };
        let target = tok[i + 1..].iter().take(3).find_map(|w| {
            w.strip_prefix("tp")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|n| (1..=10).contains(n))
        });
        if let Some(target) = target {
            partials.push(Partial {
                target,
                close_pct: pct,
            });
        }
    }
    if !partials.is_empty() {
        let exit = r.rules.exit.get_or_insert_with(ExitRule::default);
        if exit.partials.is_empty() {
            for p in &partials {
                r.lines
                    .push(format!("Close {}% at TP{}", num(p.close_pct), p.target));
            }
            exit.partials = partials;
        }
    } else if has_any(&tok, &["partial", "partials"]) && has_any(&tok, &["each", "every"]) {
        r.lines.push("Take some profit at each target".into());
    }

    // Runner.
    if has(&tok, "runner") && r.rules.exit.as_ref().and_then(|e| e.runner).is_none() {
        r.rules.exit.get_or_insert_with(ExitRule::default).runner = Some(Runner::LastTarget);
        r.lines.push("Keep a runner for the last target".into());
    }

    // Pending orders that stay.
    if r.rules.pending_ttl_minutes.is_none()
        && has_any(&tok, &["leave", "keep"])
        && has_any(&tok, &["limits", "limit", "pending", "orders"])
        && has_any(&tok, &["place", "open"])
    {
        r.rules.pending_ttl_minutes = Some(1440);
        r.lines
            .push("Leave the limit orders in place (up to a day)".into());
    }

    // Lots and risk: shown, never applied.
    if r.lot_size.is_none() {
        if let Some(v) = tok.iter().enumerate().find_map(|(i, t)| {
            let next = tok.get(i + 1).map(String::as_str).unwrap_or("");
            (matches!(next, "lot" | "lots") && t.contains('.'))
                .then(|| number(t))
                .flatten()
        }) {
            r.lot_size = Some(v);
            r.lines.push(format!(
                "Suggested size {v} lots (not applied: your own size is used)"
            ));
        }
    }
    if r.risk_pct.is_none() && has(&tok, "risk") {
        if let Some(v) = tok
            .iter()
            .find(|t| t.ends_with('%'))
            .and_then(|t| number(t))
            .filter(|v| *v > 0.0 && *v <= 10.0)
        {
            r.risk_pct = Some(v);
            r.lines.push(format!(
                "Suggested risk {}% a trade (not applied: your own risk is used)",
                num(v)
            ));
        }
    }

    // Risk-to-reward.
    if let Some(rr) = ratio(sentence) {
        if !r.lines.iter().any(|l| l.contains("risk to reward")) {
            r.lines.push(format!("Aims for {rr} risk to reward"));
        }
    }

    if r.lines.len() == before
        && has_any(&tok, RULE_WORDS)
        && !r.unread.contains(&sentence.to_string())
    {
        r.unread.push(sentence.to_string());
    }
}

/// "1:1" or "1:2.5" in a sentence: a risk-to-reward ratio starting at 1.
fn ratio(sentence: &str) -> Option<String> {
    sentence
        .split(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.'))
        .map(|w| w.trim_matches('.'))
        .find(|w| {
            w.strip_prefix("1:")
                .is_some_and(|b| b.parse::<f64>().is_ok_and(|v| v > 0.0))
        })
        .map(str::to_string)
}

/// Every market a post names, whole words only.
fn symbols_in(lower: &str) -> Vec<String> {
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '/'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut out: Vec<String> = Vec::new();
    for (alias, sym) in SYMBOLS {
        if words.contains(alias) && !out.iter().any(|s| s == sym) {
            out.push((*sym).to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every number in the lines appears in the post (or is a dollar figure
    /// worked out from one).
    fn numbers_in_post(post: &str, r: &PinnedRead) {
        for line in &r.lines {
            let line = line.split(" ($").next().unwrap();
            for t in line.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
                let t = t.trim_matches('.');
                if t.is_empty() || t == "1" && line.contains("TP1") {
                    continue;
                }
                assert!(post.contains(t), "{t} in {line:?} is not in the post");
            }
        }
    }

    #[test]
    fn fixed_pips_pin_reads_stop_target_and_markets() {
        let post = "How this room trades\n\nEvery call has a 100 pip stop loss and a 100 pip take profit.\nRisk to reward 1:1\nCalls can come at any hour.";
        let r = read(&[post]);
        assert_eq!(r.stop_pips, Some(100.0));
        assert_eq!(r.target_pips, vec![100.0]);
        assert!(
            r.lines
                .iter()
                .any(|l| l == "Stop 100 pips ($10.00 per 0.01 lot on gold)"),
            "{:?}",
            r.lines
        );
        assert!(r.lines.iter().any(|l| l.contains("1:1")));
        assert_eq!(r.summary, "100-pip stop, 100-pip target");
        numbers_in_post(post, &r);
    }

    #[test]
    fn layered_management_pin_reads_layers_and_limits() {
        let post = "Managing a call\n- Use 2-3 entry layers.\n- Leave pending limits open until you hear otherwise.\n- Let a runner go for the last target.";
        let r = read(&[post]);
        assert_eq!(
            r.rules.layers,
            Some(LayerRule {
                count: 2,
                spacing_pips: 0.0
            })
        );
        assert_eq!(r.rules.pending_ttl_minutes, Some(1440));
        assert_eq!(
            r.rules.exit.as_ref().and_then(|e| e.runner),
            Some(Runner::LastTarget)
        );
        assert!(
            r.lines.contains(&"2-3 entries".to_string()),
            "{:?}",
            r.lines
        );
        numbers_in_post(post, &r);
    }

    #[test]
    fn one_to_three_entries_means_layer_only_when_told() {
        let r = read(&["- 1-3 entries\n- Look after the trade\n- Take partials at every target"]);
        assert!(r.rules.layer_only_when_told);
        assert!(r.rules.layers.is_none());
        assert!(
            r.lines
                .iter()
                .any(|l| l == "Take some profit at each target")
        );
    }

    #[test]
    fn learning_rules_show_lots_but_never_apply_them() {
        let post = "New members: no layering at first.\nStick to 0.01 lot until the platform feels familiar.";
        let r = read(&[post]);
        assert_eq!(
            r.rules.layers,
            Some(LayerRule {
                count: 1,
                spacing_pips: 0.0
            })
        );
        assert_eq!(r.lot_size, Some(0.01));
        // The overlay has no size field at all: lot advice cannot reach a trade.
        let json = serde_json::to_value(&r.rules).unwrap();
        assert!(json.get("lots").is_none() && json.get("risk_pct").is_none());
        numbers_in_post(post, &r);
    }

    #[test]
    fn breakeven_partials_and_risk() {
        let post = "When TP1 hits, move your stop loss to break even.\nClose 50% at TP1 and 25% at TP2.\nRisk 1% on each trade.";
        let r = read(&[post]);
        assert_eq!(
            r.rules.breakeven,
            Some(BreakevenRule {
                at_tp1: true,
                at_pips: None
            })
        );
        let parts = &r.rules.exit.as_ref().unwrap().partials;
        assert_eq!(
            parts,
            &vec![
                Partial {
                    target: 1,
                    close_pct: 50.0
                },
                Partial {
                    target: 2,
                    close_pct: 25.0
                }
            ]
        );
        assert_eq!(r.risk_pct, Some(1.0));
        assert!(r.summary.starts_with("Breakeven at TP1"), "{}", r.summary);
        numbers_in_post(post, &r);
    }

    #[test]
    fn layers_with_spacing_and_breakeven_in_pips() {
        let post = "Layer the zone 4-5 entries every 10 pips. Breakeven at 30 pips.";
        let r = read(&[post]);
        assert_eq!(
            r.rules.layers,
            Some(LayerRule {
                count: 4,
                spacing_pips: 10.0
            })
        );
        assert_eq!(
            r.rules.breakeven,
            Some(BreakevenRule {
                at_tp1: false,
                at_pips: Some(30.0)
            })
        );
        numbers_in_post(post, &r);
    }

    #[test]
    fn markets_are_whole_words_and_one_market_is_the_default() {
        let r = read(&["Markets covered: gold (XAUUSD), FX, NASDAQ and GER30."]);
        assert_eq!(r.symbols, vec!["XAUUSD", "NAS100", "GER40"]);
        assert_eq!(r.default_symbol, None);
        assert_eq!(r.lines[0], "Trades gold, Nasdaq, DAX");
        let one = read(&["Signals on EURUSD only. 30 pip stop loss."]);
        assert_eq!(one.default_symbol.as_deref(), Some("EURUSD"));
        // Not gold: no dollar conversion is guessed.
        assert!(
            one.lines.contains(&"Stop 30 pips".to_string()),
            "{:?}",
            one.lines
        );
        // "goldman" is not gold.
        assert!(read(&["goldman sachs says"]).symbols.is_empty());
    }

    #[test]
    fn topic_pin_wins_over_group_pin() {
        let r = read(&["50 pip stop loss", "100 pip stop loss"]);
        assert_eq!(r.stop_pips, Some(50.0));
    }

    #[test]
    fn rule_like_sentences_not_understood_are_listed() {
        let r = read(&["Always trail your stop behind structure.\nWelcome everyone!"]);
        assert!(r.is_empty());
        assert_eq!(
            r.unread,
            vec!["Always trail your stop behind structure".to_string()]
        );
    }

    #[test]
    fn each_figure_belongs_to_its_own_label() {
        for post in [
            "SL 30 pips TP 60 pips",
            "SL: 30 pips | TP: 60 pips",
            "Stop loss of 30 pips, take profit of 60 pips",
        ] {
            let r = read(&[post]);
            assert_eq!(
                (r.stop_pips, r.target_pips.clone()),
                (Some(30.0), vec![60.0]),
                "{post}"
            );
        }
        let r = read(&["TP 60 pips SL 30 pips"]);
        assert_eq!((r.stop_pips, r.target_pips), (Some(30.0), vec![60.0]));
        let r = read(&["30 pip SL, 60 pip TP"]);
        assert_eq!((r.stop_pips, r.target_pips), (Some(30.0), vec![60.0]));
    }

    #[test]
    fn the_verb_be_is_not_breakeven() {
        let r = read(&["Stop loss will be 50 pips"]);
        assert_eq!(r.stop_pips, Some(50.0));
        assert!(r.rules.breakeven.is_none(), "{:?}", r.lines);
        let r = read(&["Signals will be posted with SL and TP"]);
        assert!(
            r.rules.breakeven.is_none() && r.summary.is_empty(),
            "{:?}",
            r.summary
        );
        let r = read(&["100 pip SL, BE at 30 pips"]);
        assert_eq!(
            r.rules.breakeven,
            Some(BreakevenRule {
                at_tp1: false,
                at_pips: Some(30.0)
            })
        );
        let r = read(&["Move SL to BE at 30 pips"]);
        assert_eq!(
            (
                r.stop_pips,
                r.rules.breakeven.as_ref().and_then(|b| b.at_pips)
            ),
            (None, Some(30.0))
        );
        let r = read(&["Move SL to BE once TP1 hits"]);
        assert_eq!(
            r.rules.breakeven,
            Some(BreakevenRule {
                at_tp1: true,
                at_pips: None
            })
        );
    }

    #[test]
    fn a_no_elsewhere_is_not_no_layering() {
        let r = read(&["No need to wait, layer at 2863 and 2858"]);
        assert!(r.rules.layers.is_none());
        assert_eq!(
            read(&["Do not layer this one"]).rules.layers,
            Some(LayerRule {
                count: 1,
                spacing_pips: 0.0
            })
        );
    }

    #[test]
    fn a_post_with_no_rules_reads_empty() {
        let r = read(&["Good morning traders, big week ahead!"]);
        assert!(r.is_empty() && r.unread.is_empty() && r.summary.is_empty());
    }
}
