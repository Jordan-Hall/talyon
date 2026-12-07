//! The reader every channel falls back to.

use super::lexicon::*;
use super::{Action, Dialect, Draft, Intent};
#[cfg(test)]
use crate::model::Side;

/// Read a message. `known` is the symbol the channel trades when it does not
/// name one, which many gold-only channels do not.
pub fn parse(text: &str, dialect: &Dialect, known: &str, reference: f64) -> Intent {
    let lower = unglue_stop(&with_aliases(
        &text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'"),
        &dialect.aliases,
    ));
    // A recap can contain SL counts, targets hit and closed trades. None of
    // those lines describes an instruction for the currently open basket.
    let heading = lower.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    // "<price> sell if it gets there" is a limit order at that price, not a
    // condition on the trade: some channels write every resting entry so.
    let heading = [
        "if it gets there",
        "if gets there",
        "if price gets there",
        "if we get there",
        "if it gets up there",
        "if it gets down there",
        "if it gets to it",
    ]
    .iter()
    .fold(heading.to_string(), |h, p| h.replace(p, ""));
    let heading = heading.as_str();
    if [
        "do not buy",
        "do not sell",
        "don't buy",
        "don't sell",
        "avoid buying",
        "avoid selling",
    ]
    .iter()
    .any(|phrase| heading.contains(phrase))
        || (direction(heading, dialect).is_some()
            && ["if", "unless", "might", "could"]
                .iter()
                .any(|word| find_word(heading, word).is_some()))
    {
        return Intent::None;
    }
    // A hedge in the heading -- "potential sell", "wait for a pull back",
    // "monitoring this zone" -- is how these desks phrase a setup they are not
    // yet certain of. On its own that is a watchlist, not a trade. But the same
    // words sit above fully-formed signals: a "potential sell" with an entry,
    // a stop and targets is a real order a trader would place. So the hedge
    // does not discard the message here; it only downgrades a plan-less idea to
    // None at the end, once we know whether a stop or targets were given.
    let soft_hedge = [
        "potential buy",
        "potential sell",
        "monitoring",
        "wait for",
        "waiting for",
        "looking for",
        "keep an eye",
    ]
    .iter()
    .any(|phrase| heading.contains(phrase));
    if ["summary", "results", "recap"]
        .iter()
        .any(|w| find_word(heading, w).is_some())
    {
        return Intent::None;
    }
    if heading.contains("trade management rules")
        || (lower.contains("feel free to sell") && lower.contains("feel free to buy"))
    {
        return Intent::None;
    }
    if ["would have", "typed ", "anyone holding"]
        .iter()
        .any(|phrase| heading.contains(phrase))
    {
        return Intent::None;
    }
    // A message can be pure chatter for the purpose of *opening* a trade and
    // still carry the one fact that matters most: that the trade has hit a
    // target, been stopped, or been closed. Checked before the chatter filter,
    // which lists exactly these words ("target hit", "tp hit") as chatter — so
    // reading them here first is the only way to act on them at all. The action
    // is narrow: cancel our resting layers, never touch a filled leg.
    let management_text = lower
        .lines()
        .filter(|line| {
            let conditional = ["if", "unless", "once", "when", "until", "might", "could"]
                .iter()
                .any(|w| find_word(line, w).is_some());
            let negated = ["don't", "do not", "not yet", "never"]
                .iter()
                .any(|w| line.contains(w));
            // "Collect when happy" is not a condition: the call has paid.
            let paid = line.contains("collect when") && line.contains("happy");
            !negated && (paid || !conditional || closure_stop(line, dialect, reference).is_some())
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut resolution = resolution_actions(&management_text);
    if !resolution.is_empty() {
        // "TP2 hit, bring SL to entry" contains both a report and a new
        // instruction. The report must not swallow the stop amendment.
        for action in manage_actions(&management_text, dialect, reference) {
            if !resolution.contains(&action) {
                resolution.push(action);
            }
        }
        return Intent::Manage(resolution);
    }
    // What this channel says when it is talking rather than trading. Checked
    // before anything else, because a "long target hit" report has a direction
    // and a price in it and would otherwise open a trade.
    if dialect
        .reject_any
        .iter()
        .any(|w| lower.contains(&w.to_lowercase()))
    {
        return Intent::None;
    }
    // Management first: "move sl to be" also contains "sl", and reading it as a
    // new trade would open one.
    let actions = manage_actions(&management_text, dialect, reference);
    if !actions.is_empty() {
        return Intent::Manage(actions);
    }

    let side = direction(&lower, dialect);
    let symbol = symbol(&lower, dialect).unwrap_or_else(|| known.to_string());
    if side.is_none() || symbol.is_empty() {
        return Intent::None;
    }
    // And the shape this channel gives a real order.
    if !dialect.require_any.is_empty()
        && !dialect
            .require_any
            .iter()
            .any(|w| lower.contains(&w.to_lowercase()))
    {
        return Intent::None;
    }

    // The hard stop is read first and its text blanked, so the soft-stop
    // labels cannot pick up the same number — "stop" is a word inside "hard
    // stop", and a basket protected at the catastrophic level is not protected.
    let hard_stop = all_labelled(&lower, HARD_STOP_LABELS, dialect, reference)
        .into_iter()
        .next();
    let lower = blank_labels(&lower, HARD_STOP_LABELS);
    let stop = all_labelled(&lower, STOP_LABELS, dialect, reference)
        .into_iter()
        .next();
    let targets = all_labelled(&lower, TARGET_LABELS, dialect, reference);
    let (entries, entry_is_range) = entries(&lower, dialect, reference);

    // A direction and a symbol with no prices at all is talk, not a signal.
    // That includes a bare "BUY NOW": it is a heads-up, followed within a
    // minute by the full order, as an edit or as a new message. Trading the
    // heads-up at market would open a second basket beside the real one, and
    // lose the zone's layers.
    let levels = stop.is_some() || hard_stop.is_some() || !targets.is_empty();
    // A stop written as a distance ("BUY NOW 50 PIP SL") is a plan too.
    if entries.is_empty() && !levels && stop_distance_pips(&lower).is_none() {
        return Intent::None;
    }
    // A hedged heading with an entry idea but no plan -- no stop, no targets --
    // is a zone to watch, not an order. "Monitoring buy <zone>" stays out; a
    // "potential sell" with an entry, stop and target comes through.
    if soft_hedge && !levels {
        return Intent::None;
    }

    let market = entries.is_empty()
        || find_word(&lower, "now").is_some()
        || find_word(&lower, "market").is_some();
    // Without a stop or a target, a message has to read as one instruction,
    // or it is commentary: a post saying either side can be traded while
    // arguing for one of them, a watchlist with a buy zone and a sell zone, a
    // question or a boast about a move already made. The tick replay found
    // such posts caused most of the losses on this reading.
    if !levels && stop_distance_pips(&lower).is_none() {
        let says_buy = find_word(&lower, "buy").is_some() || find_word(&lower, "long").is_some();
        let says_sell = find_word(&lower, "sell").is_some() || find_word(&lower, "short").is_some();
        let looks_back = lower.contains('?')
            || [
                "did we",
                "did anyone",
                "did anybody",
                "anybody catch",
                "anyone catch",
                "anyone take",
                "anybody take",
                "anyone took",
                "anybody took",
                "who took",
                "glad we",
                "we didn",
                "should of",
                "should have",
            ]
            .iter()
            .any(|p| lower.contains(p));
        if says_buy == says_sell || looks_back || reports_pips(&lower) {
            return Intent::None;
        }
    }

    Intent::Open(Draft {
        symbol,
        side,
        entries,
        entry_is_range,
        market,
        stop,
        hard_stop,
        stop_distance_pips: stop_distance_pips(&lower),
        targets,
        size_multiple: size_multiple(&lower),
        either: None,
        source: None,
    })
}

/// Only explicit standalone layer instructions may inherit a basket's side.
/// An order posted as a replacement for the one before it: "move to",
/// "change to", "if not hit by the end of the candle move to ...".
pub fn is_replacement(text: &str) -> bool {
    let lower = text.to_lowercase();
    let head: String = lower.chars().take(160).collect();
    [
        "move to",
        "moved to",
        "change to",
        "changed to",
        "switch to",
        "instead",
    ]
    .iter()
    .any(|w| head.contains(w))
}

/// A layer added to the open trade: "relayer <prices>", "<price> re", "re
/// layered <price>", or a bare "relayer" / "relayer again", which means add
/// one now at market -- returned as no entries.
pub fn layer_entries(text: &str, dialect: &Dialect, reference: f64) -> Option<(Vec<f64>, bool)> {
    let lower = with_aliases(
        &text
            .trim()
            .to_lowercase()
            .replace(['\u{2019}', '\u{2018}'], "'"),
        &dialect.aliases,
    );
    let heading = lower.lines().next().unwrap_or("").trim();
    const WORDS: [&str; 7] = [
        "relayer",
        "relayers",
        "re layered",
        "re layer",
        "layer",
        "layers",
        "add layer",
    ];
    let word_first = WORDS.iter().any(|w| {
        heading == *w
            || heading
                .strip_prefix(w)
                .is_some_and(|t| t.starts_with(char::is_whitespace))
    });
    // "<price> relayer": the price, then the word, and nothing else on the line.
    let price_first = heading.split_whitespace().count() == 2
        && heading
            .split_whitespace()
            .next()
            .is_some_and(|n| n.parse::<f64>().is_ok())
        && WORDS.iter().any(|w| heading.ends_with(w));
    // "Third layer in": the count, then the word.
    let counted = ["second layer", "third layer", "2nd layer", "3rd layer"]
        .iter()
        .any(|w| heading.starts_with(w));
    if !word_first && !price_first && !counted {
        return None;
    }
    if [
        "if", "unless", "hit", "filled", "cancel", "avoid", "results", "done", "don't", "not",
        "below", "above", "from",
    ]
    .iter()
    .any(|word| find_word(&lower, word).is_some())
    {
        return None;
    }
    if dialect
        .reject_any
        .iter()
        .any(|w| lower.contains(&w.to_lowercase()))
    {
        return None;
    }
    if direction(&lower, dialect).is_some() {
        return None;
    }
    let result = entries(&lower, dialect, reference);
    if !result.0.is_empty() {
        return Some(result);
    }
    // No price at all: "relayer", "relayer again", "relayer now".
    let bare = heading.split_whitespace().all(|w| {
        WORDS.iter().any(|x| x.split(' ').any(|p| p == w))
            || [
                "again", "now", "guys", "in", "second", "third", "2nd", "3rd",
            ]
            .contains(&w)
    });
    bare.then_some((Vec::new(), false))
}

/// The entries: a list, a range, or nothing at all, which means market.
///
/// These channels write the first entry beside the direction and the rest
/// under a label — a price and side, then "relayer <prices>" — so the first has no
/// label of its own and has to be picked up from the line it shares. Miss it
/// and the trade enters only on its averaging layers, which is the wrong trade.
fn entries(lower: &str, dialect: &Dialect, reference: f64) -> (Vec<f64>, bool) {
    let head = direction_line_numbers(lower, dialect, reference);
    let listed = all_labelled(lower, ENTRY_LABELS, dialect, reference);

    let mut out = head;
    for p in listed.iter() {
        if !out.iter().any(|q| (q - p).abs() < f64::EPSILON) {
            out.push(*p);
        }
    }
    if !out.is_empty() {
        // Two prices written as a range are the ends of a zone, which the
        // channel config cuts into layers.
        let range = out.len() == 2 && is_range(lower);
        return (out, range);
    }
    // Neither: some channels put the direction on its own line and the prices
    // on the next. A line of nothing but numbers, before any stop or target,
    // is that.
    bare_price_line(lower, dialect, reference)
}

/// The first line after the direction that is prices and nothing else.
fn bare_price_line(lower: &str, dialect: &Dialect, reference: f64) -> (Vec<f64>, bool) {
    let mut seen_direction = false;
    for line in lower.lines() {
        if !seen_direction {
            seen_direction =
                first_word_of(line, BUY).is_some() || first_word_of(line, SELL).is_some();
            continue;
        }
        let labelled = STOP_LABELS
            .iter()
            .chain(TARGET_LABELS)
            .chain(ENTRY_LABELS)
            .chain(HARD_STOP_LABELS)
            .any(|l| find_word(line, l).is_some());
        if labelled {
            // A stop or a target line means the entry was never written on its
            // own; anything after this belongs to another field.
            break;
        }
        let nums = numbers(line);
        if !nums.is_empty() {
            let prices: Vec<f64> = nums
                .into_iter()
                .map(|w| complete(w, dialect, reference))
                .collect();
            let range = prices.len() == 2 && is_range(line);
            return (prices, range);
        }
    }
    // The other way round: some channels write the zone first and the side
    // underneath it —
    //
    //     3062 - 3069
    //     Sell
    //     SL - 3070
    //
    // Read backwards from the side, the last bare price line above it is the
    // zone. Without this the message still has a side, a stop and a ladder, so
    // it reads as a *market* order and the zone it was waiting for is lost.
    let mut found: (Vec<f64>, bool) = (Vec::new(), false);
    for line in lower.lines() {
        if first_word_of(line, BUY).is_some() || first_word_of(line, SELL).is_some() {
            break;
        }
        let labelled = STOP_LABELS
            .iter()
            .chain(TARGET_LABELS)
            .chain(ENTRY_LABELS)
            .chain(HARD_STOP_LABELS)
            .any(|l| find_word(line, l).is_some());
        if labelled {
            continue;
        }
        let nums = numbers(line);
        if !nums.is_empty() {
            let prices: Vec<f64> = nums
                .into_iter()
                .map(|w| complete(w, dialect, reference))
                .collect();
            let range = prices.len() == 2 && is_range(line);
            found = (prices, range);
        }
    }
    found
}

/// A stop stated as a candle closure rather than a level.
///
/// "SL is 15 min candle closure above 33.5", "SL is candle closure above 33.5
/// on the 15 min candle". The minutes may be written either side of the level,
/// so the timeframe is taken from whichever number is followed by a unit of
/// time and the level from the one that is not.
fn closure_stop(lower: &str, dialect: &Dialect, reference: f64) -> Option<Action> {
    let has_stop = STOP_LABELS.iter().any(|l| find_word(lower, l).is_some());
    if !has_stop || !(lower.contains("clos") && lower.contains("candle")) {
        return None;
    }
    // A message that opens a trade is not an instruction about the last one.
    if direction(lower, dialect).is_some() {
        return None;
    }
    let mut minutes = 15u32;
    let mut level = None;
    for w in numbers(lower) {
        let after = lower[w.at + written_len(&lower[w.at..])..].trim_start();
        if after.starts_with("min") || after.starts_with('m') && !after.starts_with("ma") {
            minutes = w.value as u32;
        } else if after.starts_with("hour") || after.starts_with("h ") {
            minutes = w.value as u32 * 60;
        } else if level.is_none() {
            level = Some(complete(w, dialect, reference));
        }
    }
    let level = level?;
    if level <= 0.0 || minutes == 0 {
        return None;
    }
    Some(Action::StopOnClose { level, minutes })
}

/// A message that is nothing but a stop, arriving after the trade.
///
/// Read only when there is no direction and no target in it: an opening signal
/// states its stop too, and taking that as an instruction would move the stop
/// on the previous trade every time a new one was posted.
fn late_stop(lower: &str, dialect: &Dialect, reference: f64) -> Option<f64> {
    // The channel's own words for a side, not just the obvious ones: a channel
    // that says "accumulate" is opening a trade, and its stop belongs to that
    // trade rather than to the one before it.
    if direction(lower, dialect).is_some() {
        return None;
    }
    if TARGET_LABELS.iter().any(|l| find_word(lower, l).is_some()) {
        return None;
    }
    if !STOP_LABELS.iter().any(|l| find_word(lower, l).is_some()) {
        return None;
    }
    all_labelled(lower, STOP_LABELS, dialect, reference)
        .into_iter()
        .next()
}

/// A stop given as a distance: "100 pip sl", "80pip stop loss".
///
/// Read on its own rather than through `numbers`, which deliberately drops any
/// number trailed by "pip" -- pip counts are how these channels report results
/// ("300pips") and letting them into the price scan would put a result in an
/// order. So the pip count is only a stop when it shares a line with a stop
/// label and nothing else claims it.
fn stop_distance_pips(lower: &str) -> Option<f64> {
    for line in lower.lines() {
        let has_stop = STOP_LABELS.iter().any(|l| find_word(line, l).is_some());
        if !has_stop {
            continue;
        }
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if !b[i].is_ascii_digit() {
                i += 1;
                continue;
            }
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let raw = line[start..i].trim_end_matches('.');
            if line[i..].trim_start().starts_with("pip") {
                if let Ok(v) = raw.parse::<f64>() {
                    if v > 0.0 {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

fn is_range(lower: &str) -> bool {
    lower.contains('-') || lower.contains(" to ") || lower.contains('/')
}

fn direction_line_numbers(lower: &str, dialect: &Dialect, reference: f64) -> Vec<f64> {
    let line = lower
        .lines()
        .find(|l| first_word_of(l, BUY).is_some() || first_word_of(l, SELL).is_some())
        .unwrap_or("");
    // Only the part before any stop or target label on that line.
    let end = STOP_LABELS
        .iter()
        .chain(TARGET_LABELS)
        .filter_map(|l| find_word(line, l))
        .min()
        .unwrap_or(line.len());
    numbers(&line[..end])
        .into_iter()
        .map(|w| complete(w, dialect, reference))
        .collect()
}

fn size_multiple(lower: &str) -> f64 {
    if lower.contains("double") || lower.contains("2x") || lower.contains("x2") {
        2.0
    } else if lower.contains("triple") || lower.contains("3x") {
        3.0
    } else if lower.contains("half size") || lower.contains("0.5x") || lower.contains("small size")
    {
        0.5
    } else {
        1.0
    }
}

fn manage_actions(lower: &str, dialect: &Dialect, reference: f64) -> Vec<Action> {
    let mut out = Vec::new();
    // A stop that is a condition rather than a level, read before anything
    // else: the text contains "sl" and a number, so every rule below would
    // otherwise claim it -- and "15 min" would be read as the stop price.
    if let Some(a) = closure_stop(lower, dialect, reference) {
        out.push(a);
        return out;
    }
    let entry_stop = lower.lines().any(|line| {
        (line.contains("sl to entry") || line.contains("stop to entry"))
            && !["once", "when", "until"]
                .iter()
                .any(|w| find_word(line, w).is_some())
            && !line.contains("don't")
            && !line.contains("do not")
    });
    // "move SL to BE" is a breakeven instruction; the bare word "be" is also
    // ordinary English (as in a disclaimer). Requiring "be" and
    // the stop word to sit on the SAME line keeps the instruction and rejects
    // the prose -- a channel's disclaimer must not turn a fresh entry into a
    // phantom breakeven, which reads the whole order as management and drops it.
    let be_instruction = lower.lines().any(|line| {
        find_word(line, "be").is_some() && (line.contains("sl") || line.contains("stop"))
    });
    let says_be = lower.contains("break even") || lower.contains("breakeven") || lower.contains("break-even")
        || lower.contains("b/e") || entry_stop || be_instruction
        // "Collect when happy or leave to run": the call is paid, and the
        // channel leaves the exit to the trader. Protect it; do not close it.
        || (lower.contains("collect when") && lower.contains("happy"));
    if says_be {
        out.push(Action::Breakeven);
    } else if lower.contains("move sl")
        || lower.contains("change sl")
        || lower.contains("new sl")
        || lower.contains("sl to")
    {
        if let Some(p) = all_labelled(lower, STOP_LABELS, dialect, reference)
            .into_iter()
            .next()
        {
            out.push(Action::SetStop(p));
        }
    } else if let Some(p) = late_stop(lower, dialect, reference) {
        // The stop on its own, after the trade: "SL is at <price>".
        // Several of these channels post the entry first and the stop a minute
        // later, and until this was read the trade ran on a stop we invented.
        out.push(Action::SetStop(p));
    }
    if [
        "taking partials",
        "take partials",
        "take some partials",
        "took partials",
    ]
    .iter()
    .any(|w| lower.contains(w))
        && !lower.contains("did anyone")
        && !lower.contains("how to")
        && !lower.contains('?')
    {
        out.push(Action::PartialClose { fraction: 0.5 });
        if !out.contains(&Action::Breakeven) {
            out.push(Action::Breakeven);
        }
    }
    if (lower.contains("completely risk free")
        || lower.contains("trade risk free")
        || lower.trim_start().starts_with("risk free"))
        && !out.contains(&Action::Breakeven)
    {
        out.push(Action::Breakeven);
    }
    if lower.contains("close half")
        || lower.contains("take half")
        || (lower.contains("50%")
            && ["close", "take", "bank", "secure"]
                .iter()
                .any(|w| find_word(lower, w).is_some()))
    {
        out.push(Action::PartialClose { fraction: 0.5 });
    }
    // Scalp channels say "collect" / "come out" for close-now: "collect in
    // profit", "come out in profit", "out small", "take it in profit".
    // "Collect <price>" is a target,
    // not this, so a price after the word keeps it out of here.
    let collect_now = [
        "collect in profit",
        "come out in profit",
        "come out now",
        "out in profit",
        "out small",
        "take it in profit",
        "take profit now",
        "take the profit",
        "close in profit",
        "get out",
        "everyone out",
        "out of that one",
        "let's collect",
        "lets collect",
        "collect here",
        "collect now",
        "collect it",
        "layers out",
        "all out",
        "we're out",
        "i'm out",
        "im out",
        "out at ",
    ]
    .iter()
    .any(|w| lower.contains(w))
        && !lower.contains("don't")
        && !lower.contains("dont")
        && !lower.contains("if ");
    if lower.contains("close all")
        || lower.contains("close now")
        || lower.contains("exit all")
        || lower.contains("close the trade")
        || collect_now
    {
        out.push(Action::CloseAll);
        // Closing the trade closes the filled legs; the resting ones have to be
        // pulled too, or a cancelled trade quietly fills a layer minutes later.
        out.push(Action::CancelPending);
    }
    // "Hang fire" / "hold off" / "cancel" on its own pulls what has not filled.
    if !out.iter().any(|a| matches!(a, Action::CancelPending))
        && ([
            "hang fire",
            "hold off",
            "cancel it",
            "cancel this",
            "cancel the",
            "cancel pending",
            "cancel order",
            "pull the order",
            "scrap that",
            "scrap this",
        ]
        .iter()
        .any(|w| lower.contains(w))
            || lower.trim_start().starts_with("cancel"))
        && !lower.contains("don't cancel")
        && !lower.contains("if we don")
    {
        out.push(Action::CancelPending);
    }
    // "Collect 54", "Take 27" on its own: where the open trade should be
    // taken off. A message naming a side is a new order, not this.
    if out.is_empty() && direction(lower, dialect).is_none() {
        let heading = lower
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        let price_first = heading.split_whitespace().count() == 2
            && heading
                .split_whitespace()
                .next()
                .is_some_and(|n| n.parse::<f64>().is_ok())
            && (heading.ends_with(" collect") || heading.ends_with(" take"));
        if price_first {
            if let Some(p) = heading
                .split_whitespace()
                .next()
                .and_then(|n| n.parse::<f64>().ok())
            {
                let lvl = all_labelled(&format!("collect {p}"), TARGET_LABELS, dialect, reference);
                if !lvl.is_empty() {
                    out.push(Action::SetTargets(lvl));
                    return out;
                }
            }
        }
        if heading.starts_with("collect") || heading.starts_with("take ") {
            let targets = all_labelled(lower, TARGET_LABELS, dialect, reference);
            if !targets.is_empty() && !lower.contains("pip") {
                out.push(Action::SetTargets(targets));
            }
        }
    }
    // Target/stop-hit claims are read in `resolution_actions`, before the chatter
    // filter, because that is where those words are listed as chatter.
    out
}

/// What a report of a target or stop reached means for the trade's unfilled
/// layers, read from the raw message.
pub fn reported_result(text: &str) -> Vec<Action> {
    resolution_actions(&text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'"))
}

/// A message that reports the trade is over or has reached a target. These read
/// as chatter for opening a trade, but each one means our resting layers should
/// be pulled -- so this is checked before the chatter filter drops them, and it
/// never closes a filled leg, only cancels what never filled.
fn resolution_actions(lower: &str) -> Vec<Action> {
    let mut out = Vec::new();
    let mut resolved = false;
    for n in 1..=6usize {
        // "10 pips off TP2 ✅✅✅", "TP1 missed by 7 pips": it did not print.
        let near = ["off", "from", "short of", "missed"].iter().any(|w| {
            lower.contains(&format!("{w} tp{n}")) || lower.contains(&format!("{w} tp {n}"))
        }) || lower.contains(&format!("tp{n} missed"));
        if near {
            continue;
        }
        // "TP1 ✅", "TP2 ✅✅", "TP1 tickled ✅", "Target 1 ✅": the ticks and
        // words channels use when a target prints.
        if lower.contains(&format!("tp{n} hit"))
            || lower.contains(&format!("tp {n} hit"))
            || lower.contains(&format!("target {n} hit"))
            || lower.contains(&format!("tp{n} done"))
            || lower.contains(&format!("tp{n} ✅"))
            || lower.contains(&format!("tp {n} ✅"))
            || lower.contains(&format!("tp{n} tickled"))
            || lower.contains(&format!("target {n} ✅"))
        {
            out.push(Action::TargetHit(n));
            resolved = true;
        }
    }
    if lower.contains("tp hit")
        || lower.contains("tps hit")
        || lower.contains("target hit")
        || lower.contains("targets hit")
        || lower.contains("all tp")
        || lower.contains("all target")
        || lower.contains("tp reached")
        || lower.contains("target reached")
    {
        resolved = true;
    }
    if lower.contains("sl hit")
        || lower.contains("stop hit")
        || lower.contains("stopped out")
        || lower.contains("stop loss hit")
        || lower.contains("hit sl")
        || lower.contains("hit stop")
        || lower.contains("hit the sl")
        || lower.contains("hit our sl")
        || lower.contains("sl was hit")
    {
        resolved = true;
    }
    // A trade announced as closed (specific phrasings, so "market closed" and a
    // bare "closed" do not count).
    if lower.contains("trade closed")
        || lower.contains("closed the trade")
        || lower.contains("closed in profit")
        || lower.contains("closed out")
        || lower.contains("position closed")
        || lower.contains("all closed")
        || lower.contains("closed here")
        || lower.contains("closed now")
    {
        resolved = true;
    }
    if resolved {
        out.push(Action::CancelPending);
    }
    if entry_missed(lower) {
        out.push(Action::EntryMissed);
    }
    out
}

/// "Missed us", "left without us", "gone without us", "cancel, it's gone": the
/// entry never filled and the move went. Not when the order is kept
/// ("left without us ... if it does come back", "still valid"), not before it
/// has happened ("it might leave without us"), not a target that fell short
/// ("TP1 missed by a few pips", "just missed tp2"), not a condition ("if you
/// missed it"), not an entry that was taken after all ("got in anyway",
/// "within tolerance", "still in"), not a hypothetical ("would have just
/// missed"), not a profit take ("just missed collecting"),
/// and not a long analysis or voice note, where "it's gone" is "it's gone
/// against it".
fn entry_missed(lower: &str) -> bool {
    let about_level = lower.lines().any(|l| {
        (l.contains("missed") || l.contains("without us"))
            && ["tp", "target", " sl", "stop", "collecting"]
                .iter()
                .any(|w| l.contains(w))
    });
    const TAKEN: &[&str] = &[
        "if you missed",
        "got in anyway",
        "i got in",
        "i caught",
        "tolerance",
        "still in",
        "would have",
        "would of",
        "if it hadn't",
    ];
    let still_valid = lower.contains("valid")
        && !["not valid", "no longer valid", "isn't valid", "invalid"]
            .iter()
            .any(|w| lower.contains(w));
    if about_level
        || still_valid
        || TAKEN.iter().any(|w| lower.contains(w))
        || lower.split_whitespace().count() > 40
    {
        return false;
    }
    const MISSED: &[&str] = &[
        "missed us",
        "just missed",
        "missed by",
        "missed it",
        "missed the buy",
        "missed the sell",
        "missed entry",
        "left without us",
        "went without us",
        "gone without us",
        "flew without us",
        "left us",
        "it's gone",
        "its gone",
        "didn't hit our entry",
        "didn't come back",
    ];
    const KEPT: &[&str] = &[
        "if it comes back",
        "if it does come back",
        "if price comes back",
        "still valid",
        "valid if",
        "might leave",
        "may leave",
        "could leave",
        "might go without",
        "may go without",
    ];
    MISSED.iter().any(|p| lower.contains(p)) && !KEPT.iter().any(|p| lower.contains(p))
}

#[cfg(test)]
mod trailing_layers_tests {
    use super::*;
    #[test]
    fn every_price_ahead_of_a_trailing_layers_label_is_a_layer() {
        // "<first> Sell / <second> & <third> layers": reading only the last
        // price would drop the middle layer.
        let text = "97 Sell\n00.5 & 04 layers\nSL 07.5\nTP1 94 TP2 91\nStay within tolerance";
        let d = Dialect::default();
        let Intent::Open(draft) = parse(text, &d, "XAUUSD", 2997.0) else {
            panic!("not an order")
        };
        assert_eq!(draft.entries, vec![2997.0, 3000.5, 3004.0]);
        assert_eq!(draft.stop, Some(3007.5));
        assert_eq!(draft.targets, vec![2994.0, 2991.0]);
        let text = "40 buy here\n36.5 and 33 layers\nSL 29.5\nTP1 43 TP2 46";
        let Intent::Open(draft) = parse(text, &d, "XAUUSD", 3040.0) else {
            panic!("not an order")
        };
        assert_eq!(draft.entries, vec![3040.0, 3036.5, 3033.0]);
    }
}

#[cfg(test)]
mod disclaimer_be_does_not_swallow_an_entry {
    use super::*;

    /// A fresh entry whose disclaimer has the word "be" in ordinary English.
    /// It must not turn the whole order into a phantom breakeven: read as
    /// management with nothing to manage, the trade is silently dropped.
    #[test]
    fn a_full_entry_with_be_in_its_disclaimer_still_opens() {
        let d = Dialect::default();
        let text = "New one\n\n3162 - 3169\n\nSell area\n\nSL - 3170\n\nTP1 - 3160\nTP2 - 3158\nTP3 - 3156\n\nNot advice: only an idea I may be trying myself, your risk is your own";
        let intent = parse(text, &d, "XAUUSD", 3165.0);
        let Intent::Open(draft) = intent else {
            panic!("a real sell entry read as {intent:?}")
        };
        assert_eq!(draft.side, Some(Side::Sell));
        assert_eq!(draft.stop, Some(3170.0));
        assert_eq!(draft.targets, vec![3160.0, 3158.0, 3156.0]);
    }

    /// The genuine instruction — "move SL to BE" on one line — must still be a
    /// breakeven, so tightening the disclaimer rule does not blind the real one.
    #[test]
    fn move_sl_to_be_is_still_a_breakeven() {
        let d = Dialect::default();
        assert!(matches!(parse("move SL to BE", &d, "XAUUSD", 3165.0),
            Intent::Manage(ref a) if a.contains(&Action::Breakeven)));
    }
}

#[cfg(test)]
mod scalp_management_probe {
    use super::*;
    #[test]
    fn what_scalp_management_lines_read_as() {
        let d = Dialect::default();
        assert!(
            matches!(parse("Out small on this one", &d, "XAUUSD", 3009.0), Intent::Manage(ref a) if a.contains(&Action::CloseAll))
        );
        assert!(
            matches!(parse("Please come out in profit, the dollar is moving", &d, "XAUUSD", 3009.0), Intent::Manage(ref a) if a.contains(&Action::CloseAll))
        );
        assert!(
            matches!(parse("Hang fire for now", &d, "XAUUSD", 3009.0), Intent::Manage(ref a) if a.contains(&Action::CancelPending))
        );
        // "Collect <price>" is a target, not a close-now
        assert!(
            !matches!(parse("Collect 75", &d, "XAUUSD", 2973.0), Intent::Manage(ref a) if a.contains(&Action::CloseAll))
        );
        for text in [
            "SL09",
            "SL 44.5",
            "Out small on this one",
            "Collect in profit when you can, the dollar has turned",
            "Hang fire for now",
            "Cancel if it is not hit on this candle",
            "Please come out in profit, the dollar is moving",
            "TP1 done",
            "Some may have caught it near 07.7",
            "Did anyone get that one",
            "Was anyone up on it?",
            "Back now\nIf you took that buy you should be out",
        ] {
            eprintln!(
                "{:60} => {:?}",
                text.replace('\n', " / "),
                parse(text, &d, "XAUUSD", 3009.0)
            );
        }
    }
}
