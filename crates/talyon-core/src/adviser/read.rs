//! Reads the plain facts of a typed or spoken question without a model: a figure with its unit and
//! the words around it. It fills a [`Form`] only when it can tell what is asked and can place every
//! figure. Anything else is left to the model, so a gap here costs time and never a wrong answer.

use super::{Form, Part, numbers_at};

/// One word or figure of the message.
struct Tok {
    /// Lower case, slips put right. Empty for a figure.
    w: String,
    n: Option<f64>,
    money: bool,
    pct: bool,
    /// A sentence ends after it.
    stop: bool,
}

/// Words that matter here, and what speech or a slip of the finger often makes of them.
const HEARD: [(&str, &str); 25] = [
    ("pits", "pips"),
    ("pipes", "pips"),
    ("pip", "pips"),
    ("lot", "lots"),
    ("locks", "lots"),
    ("lock", "lots"),
    ("thread", "spread"),
    ("spreads", "spread"),
    ("spread's", "spread"),
    ("wrist", "risk"),
    ("risking", "risk"),
    ("stocked", "stopped"),
    ("swab", "swap"),
    ("margarine", "margin"),
    ("equality", "equity"),
    ("ballots", "balance"),
    ("ballads", "balance"),
    ("beverage", "leverage"),
    ("coat", "quote"),
    ("petition", "position"),
    ("feet", "feed"),
    ("bounces", "ounces"),
    ("ounce", "ounces"),
    ("cold", "gold"),
    ("sl", "stop"),
];
const KEYS: [&str; 46] = [
    "account",
    "balance",
    "equity",
    "risk",
    "stop",
    "spread",
    "commission",
    "pips",
    "lots",
    "swap",
    "long",
    "short",
    "bought",
    "sold",
    "leverage",
    "ounces",
    "margin",
    "seconds",
    "price",
    "feed",
    "feeds",
    "wednesday",
    "monday",
    "tuesday",
    "thursday",
    "friday",
    "closed",
    "rest",
    "highest",
    "opened",
    "opening",
    "daily",
    "drawdown",
    "trailing",
    "overall",
    "started",
    "start",
    "days",
    "night",
    "nightly",
    "entry",
    "older",
    "funded",
    "biggest",
    "maximum",
    "never",
];

/// Whether two words differ by one slip: a letter missing, doubled, or two swapped.
pub(super) fn slip(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let i = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if a.len() == b.len() {
        i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..]
    } else if a.len() + 1 == b.len() {
        a[i..] == b[i + 1..]
    } else {
        a.len() == b.len() + 1 && a[i + 1..] == b[i..]
    }
}
fn put_right(w: &str) -> String {
    if let Some((_, r)) = HEARD.iter().find(|(h, _)| *h == w) {
        return r.to_string();
    }
    if w.len() >= 4 && !KEYS.contains(&w) {
        if let Some(k) = KEYS.iter().filter(|k| k.len() >= 4).find(|k| slip(w, k)) {
            return k.to_string();
        }
    }
    w.to_string()
}

fn tokens(text: &str) -> Vec<Tok> {
    let c: Vec<char> = text.chars().collect();
    let figures = numbers_at(text);
    let (mut out, mut i, mut f): (Vec<Tok>, usize, usize) = (vec![], 0, 0);
    let word = |w: String| Tok {
        w,
        n: None,
        money: false,
        pct: false,
        stop: false,
    };
    while i < c.len() {
        if f < figures.len() && figures[f].0 == i {
            let (from, to, v) = figures[f];
            let money = c[..from]
                .iter()
                .rev()
                .take_while(|x| matches!(x, '$' | '£' | '€' | '-' | '−'))
                .any(|x| matches!(x, '$' | '£' | '€'))
                || c[from] == '$';
            out.push(Tok {
                n: Some(v),
                money,
                pct: c.get(to) == Some(&'%'),
                ..word(String::new())
            });
            i = to.max(i + 1);
            f += 1;
        } else if c[i].is_alphabetic() {
            let j = (i..c.len())
                .find(|j| {
                    !(c[*j].is_alphabetic()
                        || (c[*j] == '\'' && c.get(j + 1).is_some_and(|x| x.is_alphabetic())))
                })
                .unwrap_or(c.len());
            let w = put_right(&c[i..j].iter().collect::<String>().to_lowercase());
            match (w.as_str(), out.last_mut()) {
                ("percent", Some(t)) if t.n.is_some() => t.pct = true,
                ("dollars" | "dollar" | "bucks", Some(t)) if t.n.is_some() => t.money = true,
                _ => out.push(word(w)),
            }
            i = j;
        } else {
            let next_blank = c.get(i + 1).is_none_or(|x| x.is_whitespace());
            if matches!(c[i], '.' | '?' | '!' | ';' | '\n') && next_blank || c[i] == '\n' {
                if let Some(t) = out.last_mut() {
                    t.stop = true;
                }
            }
            i += 1;
        }
    }
    out
}

/// The words round a figure, as far as the next figure or the end of the sentence.
struct Near<'a> {
    before: Vec<&'a str>,
    after: Vec<&'a str>,
}
fn near(t: &[Tok], i: usize) -> Near<'_> {
    let mut before = vec![];
    for x in t[..i].iter().rev().take(9) {
        if x.stop || x.n.is_some() {
            break;
        }
        before.push(x.w.as_str());
    }
    let mut after = vec![];
    if !t[i].stop {
        for x in t[i + 1..].iter().take(9) {
            if x.n.is_some() {
                break;
            }
            after.push(x.w.as_str());
            if x.stop {
                break;
            }
        }
    }
    Near { before, after }
}
impl Near<'_> {
    /// A word straight after the figure, or one filler away.
    fn unit(&self, w: &str) -> bool {
        self.after.first() == Some(&w)
    }
    fn b(&self, w: &[&str]) -> bool {
        self.before.iter().any(|x| w.contains(x))
    }
    fn a(&self, w: &[&str]) -> bool {
        self.after.iter().any(|x| w.contains(x))
    }
    /// How far the nearest of these words is, either side.
    fn gap(&self, w: &[&str]) -> usize {
        let f = |v: &[&str]| v.iter().position(|x| w.contains(x)).unwrap_or(99);
        f(&self.before).min(f(&self.after))
    }
}

fn set(f: &mut Form, k: &str, v: f64) -> Option<()> {
    // Two figures for one fact: not plain.
    f.n.insert(k.into(), Some(v)).is_none().then_some(())
}

/// The form, when every figure has a plain place. `None` leaves the message to the model.
pub fn read_plain(text: &str) -> Option<Form> {
    let t = tokens(text);
    let has = |w: &[&str]| t.iter().any(|x| w.contains(&x.w.as_str()));
    let count = |w: &str| t.iter().filter(|x| x.w == w).count();
    let r = if has(&["swap", "overnight", "nightly"]) {
        swap(&t)
    } else if has(&["leverage"]) && has(&["ounces"]) {
        stop_out(&t)
    } else if count("seconds") > 0 && has(&["feed", "feeds", "sources", "older", "age"]) {
        price_check(&t)
    } else if has(&["funded", "prop", "evaluation"]) && has(&["highest", "best", "high", "top"]) {
        room(&t)
    } else if has(&["rules", "rule", "allowed", "losses", "loss", "trades"])
        && !has(&["funded", "highest", "drawdown"])
    {
        None // each rule needs its limit told from its figure now: the model's work
    } else if has(&["rest", "left"]) && has(&["closed", "took", "out", "off"]) {
        partial(&t)
    } else if has(&["funded", "prop", "evaluation", "drawdown", "highest"]) {
        None
    } else if has(&["lots", "size", "big"]) && has(&["pips"]) {
        size(&t)
    } else {
        None
    }?;
    Some(r)
}

/// Every figure of the message with the words round it. Zero, one, two and three may be just words.
fn each<'a>(
    t: &'a [Tok],
    mut place: impl FnMut(&Tok, f64, Near<'a>, usize) -> Option<bool>,
) -> Option<()> {
    for (i, x) in t.iter().enumerate() {
        if let Some(v) = x.n {
            let placed = place(x, v, near(t, i), i)?;
            if !placed && !(v.fract() == 0.0 && v.abs() <= 3.0 && !x.money && !x.pct) {
                return None;
            }
        }
    }
    Some(())
}

fn size(t: &[Tok]) -> Option<Form> {
    let mut f = Form {
        kind: "size".into(),
        ..Form::default()
    };
    each(t, |x, v, n, _| {
        let k = if x.pct {
            "risk_pct"
        } else if x.money {
            // "$10 a pip", "commission is $5 a lot", "$5,000 in my account"
            let own = |v: &[&str], k: usize| {
                v.iter().take(k).any(|w| {
                    matches!(
                        *w,
                        "account" | "balance" | "equity" | "got" | "have" | "acct"
                    )
                })
            };
            if own(&n.before, 3)
                || n.after
                    .iter()
                    .take(3)
                    .any(|w| matches!(*w, "account" | "acct"))
            {
                "equity"
            } else if n.after.iter().take(3).any(|w| *w == "pips")
                || (n.before.iter().take(5).any(|w| *w == "pips")
                    && !n.before.iter().take(5).any(|w| *w == "commission"))
            {
                "pip_value"
            } else if n.gap(&["commission", "fees", "charges", "takes", "take"]) < 8
                && (n.a(&["lots", "commission"]) || n.b(&["commission"]))
            {
                "commission"
            } else if n.gap(&["account", "balance", "equity", "have"]) < 6 && !n.a(&["lots"]) {
                "equity"
            } else {
                return None;
            }
        } else if n.unit("pips") {
            match (n.gap(&["stop"]), n.gap(&["spread"])) {
                (99, 99) => return None,
                // "add 2 pips of spread to the stop" names both; the nearer one owns it.
                (s, p) if s == p => return None,
                (s, p) => {
                    if s < p {
                        "stop_pips"
                    } else {
                        "spread_pips"
                    }
                }
            }
        } else if n.unit("lots") {
            if n.b(&["never", "biggest", "maximum", "max", "over", "most", "cap"])
                || n.a(&["biggest", "maximum", "max"])
            {
                "max_lots"
            } else {
                return Some(v == 1.0);
            }
        } else {
            return Some(false);
        };
        set(&mut f, k, v).map(|()| true)
    })?;
    // One lot's worth has to be told with "a pip", or the sum cannot be right.
    (f.n.len() >= 3).then_some(f)
}

fn side(t: &[Tok], long: &[&str], short: &[&str]) -> Option<&'static str> {
    let (l, s) = (
        t.iter().any(|x| long.contains(&x.w.as_str())),
        t.iter().any(|x| short.contains(&x.w.as_str())),
    );
    match (l, s) {
        (true, false) => Some("buy"),
        (false, true) => Some("sell"),
        _ => None,
    }
}

fn swap(t: &[Tok]) -> Option<Form> {
    const DAYS: [&str; 5] = ["monday", "tuesday", "wednesday", "thursday", "friday"];
    let mut f = Form {
        kind: "swap".into(),
        ..Form::default()
    };
    let mut lots_at = None;
    // "$-4.20 long and $1.10 short" or "long swap -4.20, short 1.10": one habit for both figures.
    let mut rates: Vec<(f64, Near)> = vec![];
    each(t, |x, v, n, i| {
        if n.unit("lots") && !x.money && !(v == 1.0 && n.b(&["per", "for"])) {
            lots_at = Some(i);
            return set(&mut f, "lots", v).map(|()| true);
        }
        if n.unit("days") {
            return set(&mut f, "days", v).map(|()| true);
        }
        if x.money || v.fract() != 0.0 {
            rates.push((v, n));
            return Some(true);
        }
        Some(false)
    })?;
    let [(a, na), (b, nb)] = &rates[..] else {
        return None;
    };
    let habit = |v: fn(&Near, &[&str]) -> usize| {
        let (al, ash) = (v(na, &["long", "longs"]), v(na, &["short", "shorts"]));
        let (bl, bsh) = (v(nb, &["long", "longs"]), v(nb, &["short", "shorts"]));
        if al < ash && bsh < bl {
            Some((*a, *b))
        } else if ash < al && bl < bsh {
            Some((*b, *a))
        } else {
            None
        }
    };
    let after = |n: &Near, w: &[&str]| n.after.iter().position(|x| w.contains(x)).unwrap_or(99);
    let before = |n: &Near, w: &[&str]| n.before.iter().position(|x| w.contains(x)).unwrap_or(99);
    let (long, short) = match (habit(after), habit(before)) {
        (Some(x), Some(y)) if x != y => return None,
        (Some(x), _) | (None, Some(x)) => x,
        _ => return None,
    };
    set(&mut f, "long_rate", long)?;
    set(&mut f, "short_rate", short)?;
    // The side of the trade stands by its size: "2.8 lots long", "I was short 2.8 lots".
    let i = lots_at?;
    let by = |j: Option<usize>| j.and_then(|j| t.get(j)).map_or("", |x| x.w.as_str());
    let words = [by(Some(i + 2)), by(i.checked_sub(1))];
    f.side = Some(
        if words.contains(&"long") && !words.contains(&"short") {
            "buy"
        } else if words.contains(&"short") && !words.contains(&"long") {
            "sell"
        } else {
            return None;
        }
        .into(),
    );
    // The first day that is not the triple Wednesday or the end of the trade.
    let mut day = None;
    for (j, x) in t
        .iter()
        .enumerate()
        .filter(|(_, x)| DAYS.contains(&x.w.as_str()))
    {
        let b: Vec<&str> = t[..j].iter().rev().take(2).map(|x| x.w.as_str()).collect();
        if b.iter().any(|w| matches!(*w, "from" | "opened" | "since")) {
            if day.replace(x.w.clone()).is_some() {
                return None;
            }
        }
    }
    f.day = Some(day?);
    (f.n.len() == 4).then_some(f)
}

/// Loss room has seven figures that look alike, so each needs its own word close by, and together
/// they have to make sense as one account.
fn room(t: &[Tok]) -> Option<Form> {
    const DAY: [&str; 7] = [
        "opened", "opening", "today", "today's", "day", "daily", "open",
    ];
    const TOP: [&str; 5] = ["highest", "best", "high", "top", "peak"];
    const START: [&str; 7] = [
        "start",
        "started",
        "began",
        "funded",
        "size",
        "evaluation",
        "beginning",
    ];
    let mut f = Form {
        kind: "room".into(),
        ..Form::default()
    };
    each(t, |x, v, n, _| {
        // What stands before a figure names it more often than what follows.
        let near = |w: &[&str]| {
            let b = n
                .before
                .iter()
                .position(|x| w.contains(x))
                .map_or(99, |i| 2 * i);
            b.min(
                n.after
                    .iter()
                    .position(|x| w.contains(x))
                    .map_or(99, |i| 2 * i + 3),
            )
        };
        let pick = |c: &[(&'static str, usize)]| {
            let best = c.iter().min_by_key(|x| x.1)?;
            (best.1 < 12 && c.iter().filter(|x| x.1 == best.1).count() == 1).then_some(best.0)
        };
        let k = if x.pct {
            pick(&[
                ("day_pct", near(&DAY)),
                (
                    "total_pct",
                    near(&[
                        "start",
                        "drawdown",
                        "trailing",
                        "overall",
                        "highest",
                        "beginning",
                    ]),
                ),
            ])?
        } else if x.money {
            if n.a(&["more", "lose"]) && n.b(&["loses", "lose", "trade"])
                || n.b(&["loses"]) && n.b(&["trade"])
            {
                "open_loss"
            } else {
                pick(&[
                    ("equity", near(&["equity"])),
                    ("peak", near(&TOP)),
                    ("day_open", near(&DAY)),
                    ("start", near(&START)),
                ])?
            }
        } else {
            return Some(false);
        };
        set(&mut f, k, v).map(|()| true)
    })?;
    let g = |k: &str| f.n.get(k).copied().flatten();
    let (start, peak, day, now) = (g("start")?, g("peak")?, g("day_open")?, g("equity")?);
    let sane = start % 500.0 == 0.0
        && peak >= start
        && peak >= day
        && peak < start * 1.5
        && day > start * 0.7
        && (now - day).abs() < day * 0.12
        && g("total_pct")? >= g("day_pct")?
        && g("open_loss").unwrap_or(0.0) < start * 0.05;
    sane.then_some(f)
}

fn stop_out(t: &[Tok]) -> Option<Form> {
    let mut f = Form {
        kind: "stop_out".into(),
        ..Form::default()
    };
    let mut plain: Vec<(f64, bool)> = vec![];
    each(t, |x, v, n, i| {
        // "1:30", "one to thirty"
        let ratio = i > 0
            && (t[i - 1].n == Some(1.0) && !t[i - 1].money
                || (i > 1 && t[i - 1].w == "to" && t[i - 2].n == Some(1.0)));
        let k = if ratio && v > 1.0 {
            "leverage"
        } else if x.pct {
            "level_pct"
        } else if n.unit("ounces") {
            "contract"
        } else if n.unit("lots") && v != 1.0 {
            "lots"
        } else if x.money && n.gap(&["balance", "account"]) < 4 {
            "balance"
        } else if v == 1.0 {
            return Some(false);
        } else {
            plain.push((v, n.before.first() == Some(&"at")));
            return Some(true);
        };
        set(&mut f, k, v).map(|()| true)
    })?;
    let [(price, true)] = plain[..] else {
        return None;
    };
    set(&mut f, "price", price)?;
    (f.n.len() == 6).then_some(f)
}

fn price_check(t: &[Tok]) -> Option<Form> {
    let mut f = Form {
        kind: "price_check".into(),
        ..Form::default()
    };
    let mut feeds = vec![];
    each(t, |x, v, n, _| {
        let k = if n.unit("seconds") {
            // "older than 5 seconds" is a limit, "is 5 seconds old" is a fact.
            match (
                n.b(&["than", "max", "most", "under", "maximum", "if"]),
                n.b(&["is", "it's", "its", "was", "age"]) && !n.b(&["max", "if"]),
            ) {
                (true, false) => "max_age",
                (false, true) => "age",
                _ => return None,
            }
        } else if x.pct {
            "max_diff_pct"
        } else if v > 3.0 {
            feeds.push(v);
            return Some(true);
        } else {
            return Some(false);
        };
        set(&mut f, k, v).map(|()| true)
    })?;
    let [a, b] = feeds[..] else { return None };
    if (a - b).abs() > a * 0.1 {
        return None;
    }
    set(&mut f, "feed_a", a)?;
    set(&mut f, "feed_b", b)?;
    (f.n.contains_key("max_age") && f.n.contains_key("max_diff_pct")).then_some(f)
}

fn partial(t: &[Tok]) -> Option<Form> {
    let mut f = Form {
        kind: "partial".into(),
        ..Form::default()
    };
    f.side = Some(side(t, &["long", "bought"], &["short", "sold"])?.into());
    let (mut pct, mut entry) = (None, None);
    each(t, |x, v, n, i| {
        if x.pct {
            return pct.replace(v).is_none().then_some(true);
        }
        if v > 3.0 || v.fract() == 0.0 {
            return Some(false);
        }
        let rest = t[..i]
            .iter()
            .rev()
            .take(5)
            .take_while(|x| x.n.is_none())
            .any(|x| matches!(x.w.as_str(), "rest" | "left"));
        if n.b(&["stop"]) && f.parts.is_empty() && pct.is_none() {
            return set(&mut f, "stop", v).map(|()| true);
        }
        if let Some(p) = pct.take() {
            f.parts.push(Part {
                pct: Some(p),
                price: Some(v),
            });
        } else if rest && !f.parts.is_empty() {
            f.parts.push(Part {
                pct: None,
                price: Some(v),
            });
        } else {
            return entry.replace(v).is_none().then_some(true);
        }
        Some(true)
    })?;
    set(&mut f, "entry", entry?)?;
    let ends = f.parts.last().is_some_and(|p| p.pct.is_none())
        && f.parts.iter().filter(|p| p.pct.is_none()).count() == 1;
    (pct.is_none() && ends && f.n.len() == 2).then_some(f)
}

/// Which way the trade goes, from the person's own words. A word within one slip of long, short,
/// buy or sell counts. When both sides are named ("long swap -4, short 1"), only a word that
/// belongs to the trade decides: by its size, or after "I was", "I went". `None` when it is not
/// plain, and then the person is asked: everything after a wrong side looks right.
pub fn side_said(text: &str) -> Option<&'static str> {
    // Real words one letter away from a side.
    const NOT: [&str; 26] = [
        "well", "tell", "cell", "fell", "bell", "hell", "yell", "hold", "told", "cold", "gold",
        "bold", "fold", "loan", "along", "lung", "song", "shot", "sort", "shirt", "shore", "lots",
        "stop", "solid", "brought", "thought",
    ];
    let which = |w: &str| -> Option<&'static str> {
        const BUY: [&str; 6] = ["long", "longs", "buy", "bought", "buying", "buys"];
        const SELL: [&str; 7] = [
            "short", "shorts", "sell", "sold", "selling", "sells", "shorted",
        ];
        let near = |k: &&str| {
            w == *k || (k.len() >= 4 && w.len() >= 4 && !NOT.contains(&w) && one_off(w, k))
        };
        match (BUY.iter().any(|k| near(&k)), SELL.iter().any(|k| near(&k))) {
            (true, false) => Some("buy"),
            (false, true) => Some("sell"),
            _ => None,
        }
    };
    let t: Vec<Tok> = tokens(text);
    let all: Vec<(usize, &'static str)> = t
        .iter()
        .enumerate()
        // "Sold off 40%" closes a trade; it does not say which way it went.
        .filter(|(i, _)| !t.get(i + 1).is_some_and(|x| x.w == "off" || x.w == "out"))
        .filter_map(|(i, x)| Some((i, which(&x.w)?)))
        .collect();
    let one = |v: &[(usize, &'static str)]| {
        v.first()
            .filter(|f| v.iter().all(|x| x.1 == f.1))
            .map(|f| f.1)
    };
    if let Some(s) = one(&all) {
        return Some(s);
    }
    let word = |i: usize| t.get(i).map_or("", |x| x.w.as_str());
    let size_at =
        |i: usize| t.get(i).is_some_and(|x| x.n.is_some() && !x.money) && word(i + 1) == "lots";
    let own: Vec<(usize, &'static str)> = all
        .into_iter()
        .filter(|(i, _)| {
            let i = *i;
            // "Long swap -4" is a rate, whatever stands before it.
            !matches!(word(i + 1), "swap" | "swaps" | "rate" | "rates")
                && ((i >= 2 && size_at(i - 2))
                    || size_at(i + 1)
                    || (i >= 1
                        && matches!(
                            word(i - 1),
                            "was" | "went" | "am" | "i'm" | "im" | "position" | "in" | "i" | "had"
                        )))
        })
        .collect();
    one(&own)
}

/// One letter wrong, missing, doubled or swapped.
fn one_off(a: &str, b: &str) -> bool {
    slip(a, b)
        || (a.chars().count() == b.chars().count()
            && a.chars().zip(b.chars()).filter(|(x, y)| x != y).count() == 1)
}
