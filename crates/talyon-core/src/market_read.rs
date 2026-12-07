//! The market reader: what the chart is showing now, in plain words. It
//! describes; it never says where price will go. Every line is something
//! measured from the candles: where stops are likely resting above and below,
//! the session range price is inside (or has left), what the last four-hour
//! candle did, a sweep that has just happened, and any shape forming (M, W,
//! head and shoulders).
use crate::markup::Markup;
use crate::model::Bar;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    /// "structure", "liquidity_above", "liquidity_below", "session", "candle", "sweep", "pattern".
    pub kind: &'static str,
    pub text: String,
    /// Prices the line talks about, for the chart to mark.
    pub levels: Vec<f64>,
    /// What traders commonly watch for when the chart shows this. General
    /// education from fixed text, never a call on this market.
    pub watch: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reading {
    pub symbol: String,
    pub timeframe: String,
    pub price: f64,
    pub notes: Vec<Note>,
    pub caution: &'static str,
}

pub const CAUTION: &str = "Educational only. This describes the chart and what traders commonly watch for. It is not financial advice or a signal, and it does not say where price goes next. You decide your own trades.";

/// The general lesson that goes with a note, chosen by what the note says.
fn watch_for(kind: &str, text: &str) -> &'static str {
    match kind {
        "structure" if text.contains("higher highs") => {
            "Traders who follow the trend often look to buy pullbacks while this holds, and step aside if a higher low breaks."
        }
        "structure" if text.contains("lower highs") => {
            "Traders who follow the trend often look to sell rallies while this holds, and step aside if a lower high breaks."
        }
        "structure" => {
            "With no clear direction, many traders wait for a break out of the range, or trade smaller until one side wins."
        }
        "liquidity_above" => {
            "Traders often wait to see what price does at those highs: a push through that closes back below can be a reason to look for sells, a clean close above a reason to look for buys."
        }
        "liquidity_below" => {
            "Traders often wait to see what price does at those lows: a dip through that closes back above can be a reason to look for buys, a clean close below a reason to look for sells."
        }
        "session" if text.contains("inside") => {
            "Many wait for a close outside the range, then for price to come back and hold that edge, before taking a side."
        }
        "session" => {
            "After a break, traders often look for price to come back to the edge it broke and hold it before joining the move."
        }
        "candle" => {
            "One candle is a clue, not a signal: traders look for the next candle to agree before acting on it."
        }
        "sweep" => {
            "After a sweep, traders often look for an entry in the direction price closed back, with the stop beyond the sweep's extreme."
        }
        "pattern" => {
            "Traders usually act only on a close through the middle line or neckline, with the stop beyond the last top or bottom."
        }
        _ => "",
    }
}

fn px(v: f64, digits: u32) -> String {
    format!("{:.*}", digits.min(2) as usize, v)
}

/// Swing highs above the price (or lows below) that no later candle has traded through: where stops rest.
fn resting(bars: &[Bar], m: &Markup, above: bool) -> Vec<f64> {
    let Some(last) = bars.last() else {
        return Vec::new();
    };
    let n = bars.len();
    let mut out: Vec<f64> = m
        .swings
        .iter()
        .filter(|s| s.high == above && s.index < n)
        .filter(|s| {
            if above {
                s.price > last.close
            } else {
                s.price < last.close
            }
        })
        .filter(|s| {
            !bars[s.index + 1..].iter().any(|b| {
                if above {
                    b.high > s.price
                } else {
                    b.low < s.price
                }
            })
        })
        .map(|s| s.price)
        .collect();
    for p in crate::markup::periods::previous_only(&m.periods) {
        let level = if above { p.high } else { p.low };
        let beyond = if above {
            level > last.close
        } else {
            level < last.close
        };
        let recent = &bars[n.saturating_sub(96)..];
        if beyond
            && !recent
                .iter()
                .any(|b| if above { b.high > level } else { b.low < level })
        {
            out.push(level);
        }
    }
    out.sort_by(|a, b| a.total_cmp(b));
    if !above {
        out.reverse();
    }
    out
}

/// The nearest bunch of resting levels: those within `width` of the nearest one.
fn nearest_pool(levels: &[f64], width: f64) -> Option<(f64, f64, usize)> {
    let first = *levels.first()?;
    let pool: Vec<f64> = levels
        .iter()
        .copied()
        .filter(|l| (l - first).abs() <= width)
        .collect();
    let lo = pool.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = pool.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Some((lo, hi, pool.len()))
}

/// A long lower wick closing near the high (hammer), its mirror, or an engulfing candle.
fn candle_words(prev: &Bar, b: &Bar, digits: u32) -> Option<(String, Vec<f64>)> {
    let range = b.high - b.low;
    if !(range > 0.0) {
        return None;
    }
    let body = (b.close - b.open).abs();
    let lower = b.open.min(b.close) - b.low;
    let upper = b.high - b.open.max(b.close);
    if lower >= 2.0 * body && lower >= 0.55 * range && upper <= 0.25 * range {
        return Some((
            format!(
                "dipped to {} and closed back near its high (a hammer): buyers stepped in at the low",
                px(b.low, digits)
            ),
            vec![b.low],
        ));
    }
    if upper >= 2.0 * body && upper >= 0.55 * range && lower <= 0.25 * range {
        return Some((
            format!(
                "pushed up to {} and closed back near its low (a shooting star): sellers stepped in at the high",
                px(b.high, digits)
            ),
            vec![b.high],
        ));
    }
    let prev_body = (prev.close - prev.open).abs();
    if body > prev_body
        && b.close > b.open
        && prev.close < prev.open
        && b.close >= prev.open
        && b.open <= prev.close
    {
        return Some((
            "closed up through the whole of the candle before it (a bullish engulfing)".into(),
            vec![b.low],
        ));
    }
    if body > prev_body
        && b.close < b.open
        && prev.close > prev.open
        && b.close <= prev.open
        && b.open >= prev.close
    {
        return Some((
            "closed down through the whole of the candle before it (a bearish engulfing)".into(),
            vec![b.high],
        ));
    }
    None
}

/// Head and shoulders from the last three swing highs (or its inverse from lows): the middle
/// one furthest out, the two outside within `tolerance` of each other.
fn head_and_shoulders(m: &Markup, bars: &[Bar], tolerance: f64) -> Option<(bool, f64, f64)> {
    for top in [true, false] {
        let s: Vec<_> = m.swings.iter().filter(|s| s.high == top).collect();
        let [.., l, h, r] = s.as_slice() else {
            continue;
        };
        let beyond = |a: f64, b: f64| if top { a > b } else { a < b };
        if !(beyond(h.price, l.price + if top { tolerance } else { -tolerance })
            && beyond(h.price, r.price + if top { tolerance } else { -tolerance }))
        {
            continue;
        }
        if (l.price - r.price).abs() > 2.0 * tolerance {
            continue;
        }
        if r.index >= bars.len() || l.index >= r.index {
            continue;
        }
        let between = &bars[l.index..=r.index];
        let neck = if top {
            between.iter().map(|b| b.low).fold(f64::INFINITY, f64::min)
        } else {
            between
                .iter()
                .map(|b| b.high)
                .fold(f64::NEG_INFINITY, f64::max)
        };
        return Some((top, h.price, neck));
    }
    None
}

/// What `bars` (closed candles of the chart's timeframe) and their markup show now.
/// `h4` is closed four-hour candles of the same market (may be empty).
pub fn read(bars: &[Bar], m: &Markup, h4: &[Bar], digits: u32) -> Reading {
    let mut notes = Vec::new();
    let price = bars.last().map(|b| b.close).unwrap_or(0.0);
    let atr = m.atr;
    if bars.len() >= 30 && atr > 0.0 {
        let last = bars[bars.len() - 1];
        let tf = &m.timeframe;

        // 1. Structure, as the swings read.
        let labels: Vec<&str> = m
            .swings
            .iter()
            .rev()
            .take(4)
            .map(|s| s.label.as_str())
            .filter(|l| !l.is_empty())
            .collect();
        let words = match m.bias.direction.as_str() {
            "bullish" => format!("{tf} is making higher highs and higher lows."),
            "bearish" => format!("{tf} is making lower highs and lower lows."),
            _ => format!(
                "{tf} has no clear direction: highs and lows are mixed ({}).",
                if labels.is_empty() {
                    "too few swings".into()
                } else {
                    labels.join(", ")
                }
            ),
        };
        notes.push(Note {
            kind: "structure",
            text: words,
            levels: Vec::new(),
            watch: "",
        });

        // 2. Where stops are likely resting.
        for above in [true, false] {
            if let Some((lo, hi, count)) = nearest_pool(&resting(bars, m, above), 0.8 * atr) {
                let zone = if hi - lo < 0.05 * atr {
                    px(lo, digits)
                } else {
                    format!("{} to {}", px(lo, digits), px(hi, digits))
                };
                let what = if count > 1 {
                    format!("{count} untouched {}", if above { "highs" } else { "lows" })
                } else {
                    format!("an untouched {}", if above { "high" } else { "low" })
                };
                notes.push(Note { kind: if above { "liquidity_above" } else { "liquidity_below" },
                    text: format!("Stops are likely resting {} at {zone} ({what}). Price often reaches for these before it turns or carries on.", if above { "above" } else { "below" }),
                    levels: vec![lo, hi] , watch: "" });
            }
        }

        // 3. The latest finished session's range, and whether price is inside it.
        if let Some(s) = m.sessions.iter().find(|s| !s.open && s.high > s.low) {
            let (text, levels) = if last.close > s.high {
                (
                    format!(
                        "Price is above the {} range ({} to {}): it broke the top.",
                        s.name,
                        px(s.low, digits),
                        px(s.high, digits)
                    ),
                    vec![s.high],
                )
            } else if last.close < s.low {
                (
                    format!(
                        "Price is below the {} range ({} to {}): it broke the bottom.",
                        s.name,
                        px(s.low, digits),
                        px(s.high, digits)
                    ),
                    vec![s.low],
                )
            } else {
                (
                    format!(
                        "Price is inside the {} range, {} to {}. A close outside either side would show which way this session wants to go.",
                        s.name,
                        px(s.low, digits),
                        px(s.high, digits)
                    ),
                    vec![s.low, s.high],
                )
            };
            notes.push(Note {
                kind: "session",
                text,
                levels,
                watch: "",
            });
        }

        // 4. What the last four-hour candle did.
        if let [.., prev, b] = h4 {
            if let Some((words, levels)) = candle_words(prev, b, digits) {
                notes.push(Note {
                    kind: "candle",
                    text: format!("The last H4 candle {words}."),
                    levels,
                    watch: "",
                });
            }
        }

        // 5. A sweep in the last few candles: through an earlier low or high, then closed back.
        let recent = &bars[bars.len() - 3..];
        for low in [true, false] {
            let swept = m
                .swings
                .iter()
                .rev()
                .filter(|s| s.high != low && s.index + 3 < bars.len())
                .take(4)
                .find(|s| {
                    let through = recent.iter().any(|b| {
                        if low {
                            b.low < s.price
                        } else {
                            b.high > s.price
                        }
                    });
                    let back = if low {
                        last.close > s.price
                    } else {
                        last.close < s.price
                    };
                    let untouched_before = !bars[s.index + 1..bars.len() - 3].iter().any(|b| {
                        if low {
                            b.low < s.price
                        } else {
                            b.high > s.price
                        }
                    });
                    through && back && untouched_before
                });
            if let Some(s) = swept {
                notes.push(Note { kind: "sweep", text: format!("Price just went {} the earlier {} at {} and closed back {}: stops there were taken (a sweep).",
                    if low { "under" } else { "over" }, if low { "low" } else { "high" }, px(s.price, digits), if low { "above it" } else { "below it" }), levels: vec![s.price] , watch: "" });
            }
        }

        // 6. Shapes forming.
        if let Some(s) = crate::rules::double_pattern::seen(bars, 0.3 * atr, atr, 60, 3) {
            let (name, tops, way) = if s.sell {
                ("An M (double top)", "tops", "below")
            } else {
                ("A W (double bottom)", "bottoms", "above")
            };
            let state = if s.broken {
                format!(
                    "Its middle line at {} has already broken.",
                    px(s.line, digits)
                )
            } else {
                format!(
                    "Its middle line is {}: the shape only completes on a close {way} it.",
                    px(s.line, digits)
                )
            };
            notes.push(Note {
                kind: "pattern",
                text: format!(
                    "{name} is on the chart: {tops} at {} and {}. {state}",
                    px(s.first, digits),
                    px(s.second, digits)
                ),
                levels: vec![s.line, s.second],
                watch: "",
            });
        }
        if let Some((top, head, neck)) = head_and_shoulders(m, bars, 0.3 * atr) {
            let done = if top {
                last.close < neck
            } else {
                last.close > neck
            };
            notes.push(Note {
                kind: "pattern",
                text: format!(
                    "{} may be forming: head at {}, neckline near {}. {}",
                    if top {
                        "A head and shoulders"
                    } else {
                        "An inverse head and shoulders"
                    },
                    px(head, digits),
                    px(neck, digits),
                    if done {
                        "Price has closed through the neckline."
                    } else {
                        "Nothing is confirmed until price closes through the neckline."
                    }
                ),
                levels: vec![neck, head],
                watch: "",
            });
        }
    }
    for n in &mut notes {
        n.watch = watch_for(n.kind, &n.text);
    }
    Reading {
        symbol: m.symbol.clone(),
        timeframe: m.timeframe.clone(),
        price,
        notes,
        caution: CAUTION,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::Bias;
    use crate::markup::swings::Swing;

    fn bar(i: usize, o: f64, h: f64, l: f64, c: f64) -> Bar {
        Bar {
            time: i as i64 * 900,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: 1.0,
        }
    }
    fn markup(swings: Vec<Swing>, direction: &str) -> Markup {
        Markup {
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            atr: 5.0,
            swings,
            trend_lines: vec![],
            levels: vec![],
            gaps: vec![],
            structure: vec![],
            fib: None,
            sessions: vec![],
            periods: vec![],
            bias: Bias {
                direction: direction.into(),
                strength: 0.5,
                summary: String::new(),
            },
        }
    }
    fn sw(index: usize, price: f64, high: bool) -> Swing {
        Swing {
            index,
            time: index as i64 * 900,
            price,
            high,
            label: String::new(),
        }
    }

    #[test]
    fn it_says_where_stops_rest_what_the_h4_candle_did_and_never_predicts() {
        // Forty quiet candles around 3886, with untouched highs at 3900, 3904 and 3908 and a low at 3871.
        let mut bars: Vec<Bar> = (0..40)
            .map(|i| bar(i, 3886.0, 3888.0, 3884.0, 3886.5))
            .collect();
        bars[5] = bar(5, 3890.0, 3900.0, 3889.0, 3890.0);
        bars[12] = bar(12, 3890.0, 3904.0, 3889.0, 3890.0);
        bars[20] = bar(20, 3890.0, 3908.0, 3889.0, 3890.0);
        bars[28] = bar(28, 3880.0, 3881.0, 3871.0, 3880.0);
        let m = markup(
            vec![
                sw(5, 3900.0, true),
                sw(12, 3904.0, true),
                sw(20, 3908.0, true),
                sw(28, 3871.0, false),
            ],
            "ranging",
        );
        // H4: a hammer that dipped to 3860.
        let h4 = [
            bar(0, 3890.0, 3892.0, 3880.0, 3882.0),
            bar(1, 3882.0, 3884.0, 3860.0, 3883.5),
        ];
        let r = read(&bars, &m, &h4, 2);
        let text: String = r
            .notes
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        // 3900 and 3904 were traded through by the later, higher highs: only 3908 still has stops above it.
        assert!(
            text.contains("above at 3908.00 (an untouched high)"),
            "{text}"
        );
        assert!(
            text.contains("below at 3871.00 (an untouched low)"),
            "{text}"
        );
        assert!(
            text.contains("The last H4 candle dipped to 3860.00") && text.contains("hammer"),
            "{text}"
        );
        assert!(text.contains("no clear direction"), "{text}");
        for word in ["will ", "going to", "expect", "should rise", "should fall"] {
            assert!(
                !text.to_lowercase().contains(word),
                "predicts: {word} in {text}"
            );
        }
        assert_eq!(r.caution, CAUTION);
        assert!(
            r.caution.starts_with("Educational only") && r.caution.contains("not financial advice")
        );
        assert!(
            r.notes.iter().all(|n| !n.watch.is_empty()),
            "every note says what traders watch for"
        );
    }

    #[test]
    fn a_sweep_of_a_low_that_closes_back_is_named() {
        let mut bars: Vec<Bar> = (0..40)
            .map(|i| bar(i, 3886.0, 3888.0, 3884.0, 3886.5))
            .collect();
        bars[20] = bar(20, 3880.0, 3881.0, 3875.0, 3880.0);
        bars[39] = bar(39, 3880.0, 3887.0, 3873.5, 3886.0);
        let r = read(
            &bars,
            &markup(vec![sw(20, 3875.0, false)], "bearish"),
            &[],
            2,
        );
        assert!(
            r.notes
                .iter()
                .any(|n| n.kind == "sweep" && n.text.contains("under the earlier low at 3875.00")),
            "{:?}",
            r.notes
        );
        assert!(
            read(&bars[..10], &markup(vec![], "ranging"), &[], 2)
                .notes
                .is_empty(),
            "too little history says nothing"
        );
    }
}
