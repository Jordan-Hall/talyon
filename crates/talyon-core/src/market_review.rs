//! The few marks that explain one trade, for the trade review's replay.
//!
//! The full market structure (`market_structure`) marks every swing, break
//! and order block in the window: dozens of labels. A review needs only what
//! justified the trade and what changed while it was open:
//!
//! - Setup (known on or before the entry candle), at most five:
//!   the latest break (BOS or CHoCH) in the trade's direction, and the latest
//!   one against it if that is newer; the latest liquidity sweep on the far
//!   side (below for a buy, above for a sell) within [`SWEEP_LOOKBACK`]
//!   candles; the nearest untaken liquidity pool (equal highs or lows); the
//!   nearest resistance above and support below the entry.
//! - In the trade (known after the entry candle, up to the exit), at most
//!   [`MAX_TRADE_ITEMS`], the earliest first: every new BOS or CHoCH, a setup
//!   pool being swept, and a setup level closed through (it flips: broken
//!   resistance becomes support).
//!
//! Each item carries `known_at`, the candle whose close makes it known, so a
//! replay reveals it then and never earlier, and `until`, the candle that
//! took or broke it, if any. Words come from here so both apps say the same.
//!
//! No look-ahead: every item with `known_at < k` is the same when computed
//! over `bars[..k]`, except that an `until` at or after `k` is not yet known.
//! The truncation test proves it.
use serde::{Deserialize, Serialize};

use crate::market_structure::{self, Candle, Config, Direction, Event, Kind};

/// How far back before the entry a sweep still counts as the setup's.
pub const SWEEP_LOOKBACK: usize = 24;
/// The most marks the trade itself adds.
pub const MAX_TRADE_ITEMS: usize = 4;
/// The most setup marks.
pub const MAX_SETUP_ITEMS: usize = 5;
const ATR_LENGTH: usize = 14;
/// Two swings within this many ATRs are "equal": a liquidity pool.
const EQUAL_ATR: f64 = 0.2;
/// Levels further than this many ATRs from the entry are not "nearest".
const REACH_ATR: f64 = 10.0;
const MAX_INPUT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trade {
    pub buy: bool,
    /// The candle the trade was entered on.
    pub entry_index: usize,
    /// The candle it closed on; the last candle when absent.
    #[serde(default)]
    pub exit_index: Option<usize>,
    pub entry: f64,
    /// Price decimals for the words; 2 when absent.
    #[serde(default)]
    pub digits: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusKind {
    Liquidity,
    Sweep,
    Support,
    Resistance,
    Bos,
    Choch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub kind: FocusKind,
    /// A break's direction. For a level: bearish when it is made of highs
    /// (overhead), bullish when made of lows.
    pub direction: Direction,
    /// The candle the mark is drawn from.
    pub index: usize,
    /// The first candle whose close makes it known.
    pub known_at: usize,
    /// The candle that took or broke it, once known.
    pub until: Option<usize>,
    pub price: f64,
    /// Known on or before the entry candle: part of why the trade was taken.
    pub setup: bool,
    /// On the chart: "Liquidity", "CHoCH ▲", "Support".
    pub label: String,
    /// The line shown when it appears: "CHoCH ▲ — buyers took control".
    pub caption: String,
}

/// "85,300", "2,650.45", "1.08420": thousands grouped, a whole number without decimals.
pub fn price_text(value: f64, digits: u32) -> String {
    let digits = digits.min(8) as usize;
    let raw = format!("{:.*}", digits, value.abs());
    let (whole, fraction) = raw
        .split_once('.')
        .map_or((raw.as_str(), ""), |(w, f)| (w, f));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let sign = if value < 0.0 && raw.chars().any(|c| c != '0' && c != '.') {
        "−"
    } else {
        ""
    };
    if fraction.chars().all(|c| c == '0') {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{fraction}")
    }
}

/// Average true range over the [`ATR_LENGTH`] candles ending at `i`.
fn atr(bars: &[Candle], i: usize) -> f64 {
    let from = i.saturating_sub(ATR_LENGTH - 1);
    let sum: f64 = (from..=i)
        .map(|j| {
            let b = &bars[j];
            let range = b.high - b.low;
            if j == 0 {
                range
            } else {
                range
                    .max((b.high - bars[j - 1].close).abs())
                    .max((b.low - bars[j - 1].close).abs())
            }
        })
        .sum();
    sum / (i - from + 1) as f64
}

#[derive(Clone, Copy)]
struct Swing {
    index: usize,
    known_at: usize,
    price: f64,
    high: bool,
}

fn arrow(d: Direction) -> &'static str {
    if d == Direction::Bullish {
        "▲"
    } else {
        "▼"
    }
}

fn structure_item(e: &Event, setup: bool) -> Focus {
    let bull = e.direction == Direction::Bullish;
    let (kind, name, caption) = if e.kind == Kind::Choch {
        (
            FocusKind::Choch,
            "CHoCH",
            if bull {
                "buyers took control"
            } else {
                "sellers took control"
            },
        )
    } else {
        (
            FocusKind::Bos,
            "BOS",
            if bull {
                "buyers broke the last high"
            } else {
                "sellers broke the last low"
            },
        )
    };
    let label = format!("{name} {}", arrow(e.direction));
    Focus {
        kind,
        direction: e.direction,
        index: e.index,
        known_at: e.known_at,
        until: None,
        price: e.price,
        setup,
        caption: format!("{label} — {caption}"),
        label,
    }
}

/// First candle in `from..to` that `taken` says crosses `price`.
fn first(
    bars: &[Candle],
    from: usize,
    to: usize,
    taken: impl Fn(&Candle) -> bool,
) -> Option<usize> {
    (from..to.min(bars.len())).find(|&j| taken(&bars[j]))
}

/// A level made of highs is taken when a high goes above it; of lows, below.
fn wick_through(s: &Swing, b: &Candle) -> bool {
    if s.high {
        b.high > s.price
    } else {
        b.low < s.price
    }
}
fn close_through(high: bool, price: f64, b: &Candle) -> bool {
    if high {
        b.close > price
    } else {
        b.close < price
    }
}

pub fn validate(bars: &[Candle], trade: &Trade) -> Result<(), &'static str> {
    if trade.entry_index >= bars.len() {
        return Err("the entry candle is not in the window");
    }
    if let Some(x) = trade.exit_index {
        if x < trade.entry_index || x >= bars.len() {
            return Err("the exit candle must be on or after the entry");
        }
    }
    if !trade.entry.is_finite() || trade.entry <= 0.0 {
        return Err("the entry price must be above zero");
    }
    if trade.digits.is_some_and(|d| d > 8) {
        return Err("digits must be 0..8");
    }
    Ok(())
}

/// The review's marks for one trade, from the window's structure `events`
/// (as `market_structure::compute` returned them for the same `bars`).
pub fn focus(bars: &[Candle], events: &[Event], trade: &Trade) -> Result<Vec<Focus>, &'static str> {
    validate(bars, trade)?;
    let e = trade.entry_index;
    let end = trade.exit_index.unwrap_or(bars.len() - 1);
    let digits = trade.digits.unwrap_or(2);
    let p = |v: f64| price_text(v, digits);
    let dir = if trade.buy {
        Direction::Bullish
    } else {
        Direction::Bearish
    };
    let reach = atr(bars, e) * REACH_ATR;
    let swings: Vec<Swing> = events
        .iter()
        .filter_map(|ev| match ev.kind {
            Kind::SwingHigh => Some(Swing {
                index: ev.index,
                known_at: ev.known_at,
                price: ev.price,
                high: true,
            }),
            Kind::SwingLow => Some(Swing {
                index: ev.index,
                known_at: ev.known_at,
                price: ev.price,
                high: false,
            }),
            _ => None,
        })
        .collect();
    // Untaken at candle `at` (inclusive): no close through it since the swing.
    let unbroken = |s: &Swing, at: usize| {
        first(bars, s.index + 1, at + 1, |b| {
            close_through(s.high, s.price, b)
        })
        .is_none()
    };

    // ---- setup -----------------------------------------------------------------------
    let breaks: Vec<&Event> = events
        .iter()
        .filter(|ev| matches!(ev.kind, Kind::Bos | Kind::Choch) && ev.known_at <= e)
        .collect();
    let with = breaks
        .iter()
        .rev()
        .find(|ev| ev.direction == dir)
        .map(|ev| structure_item(ev, true));
    let against = breaks
        .last()
        .filter(|ev| ev.direction != dir && with.as_ref().is_none_or(|w| ev.known_at > w.known_at))
        .map(|ev| structure_item(ev, true));

    // A sweep: a candle's wick through a swing nothing had touched since it
    // formed, closing back inside. Far side only: below a buy, above a sell.
    let sweep = (e.saturating_sub(SWEEP_LOOKBACK)..=e)
        .rev()
        .find_map(|j| {
            let b = &bars[j];
            swings
                .iter()
                .filter(|s| {
                    s.high != trade.buy
                        && s.known_at < j
                        && first(bars, s.index + 1, j, |c| wick_through(s, c)).is_none()
                        && wick_through(s, b)
                        && !close_through(s.high, s.price, b)
                })
                .max_by(|a, z| {
                    if a.high {
                        a.price.total_cmp(&z.price)
                    } else {
                        z.price.total_cmp(&a.price)
                    }
                })
                .map(|s| (j, *s))
        })
        .map(|(j, s)| Focus {
            kind: FocusKind::Sweep,
            direction: if s.high {
                Direction::Bearish
            } else {
                Direction::Bullish
            },
            index: s.index,
            known_at: j,
            until: None,
            price: s.price,
            setup: true,
            label: "Swept".into(),
            caption: format!(
                "Liquidity swept {} {}",
                if s.high { "above" } else { "below" },
                p(s.price)
            ),
        });

    // Pools: a swing level matched by a later swing within a fifth of an ATR,
    // the first still untouched when the second confirms.
    let mut pools: Vec<(Swing, usize)> = Vec::new();
    for (bi, b) in swings.iter().enumerate() {
        let tol = atr(bars, b.known_at) * EQUAL_ATR;
        let matched = swings[..bi]
            .iter()
            .rev()
            .filter(|a| a.high == b.high)
            .find(|a| {
                let level = if a.high {
                    a.price.max(b.price)
                } else {
                    a.price.min(b.price)
                };
                (a.price - b.price).abs() <= tol
                    && first(bars, a.index + 1, b.index, |c| {
                        if a.high {
                            c.high > level
                        } else {
                            c.low < level
                        }
                    })
                    .is_none()
            });
        if let Some(a) = matched {
            let level = if a.high {
                a.price.max(b.price)
            } else {
                a.price.min(b.price)
            };
            pools.push((
                Swing {
                    index: a.index,
                    known_at: b.known_at,
                    price: level,
                    high: a.high,
                },
                b.index,
            ));
        }
    }
    let pool = pools
        .iter()
        .filter(|(s, _)| {
            s.known_at <= e
                && first(bars, s.known_at + 1, e + 1, |c| wick_through(s, c)).is_none()
                && (s.price - trade.entry).abs() <= reach
        })
        .min_by(|(a, _), (z, _)| {
            (a.price - trade.entry)
                .abs()
                .total_cmp(&(z.price - trade.entry).abs())
        })
        .map(|(s, _)| *s);
    let pool_item = pool.map(|s| Focus {
        kind: FocusKind::Liquidity,
        direction: if s.high {
            Direction::Bearish
        } else {
            Direction::Bullish
        },
        index: s.index,
        known_at: s.known_at,
        until: first(bars, e + 1, bars.len(), |c| wick_through(&s, c)),
        price: s.price,
        setup: true,
        label: "Liquidity".into(),
        caption: format!(
            "Equal {} at {} — liquidity {}",
            if s.high { "highs" } else { "lows" },
            p(s.price),
            if s.high { "above" } else { "below" }
        ),
    });

    // Nearest resistance above and support below: untaken swing levels, not
    // the pool or the swept level again.
    let tol = atr(bars, e) * EQUAL_ATR;
    let marked: Vec<(bool, f64)> = pool
        .iter()
        .map(|q| (q.high, q.price))
        .chain(
            sweep
                .iter()
                .map(|f| (f.direction == Direction::Bearish, f.price)),
        )
        .collect();
    let level = |high: bool| {
        swings
            .iter()
            .filter(|s| {
                s.high == high
                    && s.known_at <= e
                    && unbroken(s, e)
                    && (if high {
                        s.price > trade.entry
                    } else {
                        s.price < trade.entry
                    })
                    && (s.price - trade.entry).abs() <= reach
                    && marked
                        .iter()
                        .all(|&(h, p)| h != high || (p - s.price).abs() > tol)
            })
            .min_by(|a, z| {
                (a.price - trade.entry)
                    .abs()
                    .total_cmp(&(z.price - trade.entry).abs())
            })
            .copied()
    };
    let level_item = |s: Swing| {
        let name = if s.high { "Resistance" } else { "Support" };
        Focus {
            kind: if s.high {
                FocusKind::Resistance
            } else {
                FocusKind::Support
            },
            direction: if s.high {
                Direction::Bearish
            } else {
                Direction::Bullish
            },
            index: s.index,
            known_at: s.known_at,
            until: first(bars, e + 1, bars.len(), |c| {
                close_through(s.high, s.price, c)
            }),
            price: s.price,
            setup: true,
            label: name.into(),
            caption: format!("{name} at {}", p(s.price)),
        }
    };
    let mut levels: Vec<Swing> = [level(true), level(false)].into_iter().flatten().collect();
    levels.sort_by(|a, z| {
        (a.price - trade.entry)
            .abs()
            .total_cmp(&(z.price - trade.entry).abs())
    });

    let mut setup: Vec<Focus> = [with, sweep, pool_item.clone()]
        .into_iter()
        .flatten()
        .collect();
    setup.extend(levels.first().map(|s| level_item(*s)));
    setup.extend(against);
    setup.extend(levels.get(1).map(|s| level_item(*s)));
    setup.truncate(MAX_SETUP_ITEMS);

    // ---- in the trade ----------------------------------------------------------------
    let mut during: Vec<Focus> = events
        .iter()
        .filter(|ev| {
            matches!(ev.kind, Kind::Bos | Kind::Choch) && ev.known_at > e && ev.known_at <= end
        })
        .map(|ev| structure_item(ev, false))
        .collect();
    if let Some(item) = pool_item.as_ref() {
        if let Some(j) = item.until.filter(|&j| j <= end) {
            let high = item.direction == Direction::Bearish;
            let back = !close_through(high, item.price, &bars[j]);
            let side = if high { "above" } else { "below" };
            during.push(Focus {
                kind: FocusKind::Sweep,
                direction: item.direction,
                index: item.index,
                known_at: j,
                until: None,
                price: item.price,
                setup: false,
                label: if back { "Swept" } else { "Taken" }.into(),
                caption: format!(
                    "Liquidity {} {side} {}",
                    if back { "swept" } else { "taken" },
                    p(item.price)
                ),
            });
        }
    }
    for item in setup
        .iter()
        .filter(|f| matches!(f.kind, FocusKind::Support | FocusKind::Resistance))
    {
        let Some(j) = item.until.filter(|&j| j <= end) else {
            continue;
        };
        let was_high = item.kind == FocusKind::Resistance;
        let (old, new) = if was_high {
            ("Resistance", "support")
        } else {
            ("Support", "resistance")
        };
        during.push(Focus {
            kind: if was_high {
                FocusKind::Support
            } else {
                FocusKind::Resistance
            },
            direction: if was_high {
                Direction::Bullish
            } else {
                Direction::Bearish
            },
            index: j,
            known_at: j,
            until: first(bars, j + 1, bars.len(), |c| {
                close_through(!was_high, item.price, c)
            }),
            price: item.price,
            setup: false,
            label: format!("Now {new}"),
            caption: format!("{old} {} broken — now {new}", p(item.price)),
        });
    }
    during.sort_by_key(|f| f.known_at);
    during.truncate(MAX_TRADE_ITEMS);

    let mut out = setup;
    out.extend(during);
    out.sort_by_key(|f| f.known_at);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    bars: Vec<RequestBar>,
    #[serde(default)]
    config: Option<Config>,
    trade: Trade,
}

#[derive(Deserialize)]
struct RequestBar {
    time: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Response {
    Success {
        ok: bool,
        events: Vec<Event>,
        focus: Vec<Focus>,
    },
    Failure {
        ok: bool,
        error: &'static str,
    },
}

/// JSON in, JSON out: `{"bars":[...],"config":{...},"trade":{buy,entry_index,exit_index,entry,digits}}`
/// returns `{"ok":true,"events":[...],"focus":[...]}` (the events exactly as
/// `market_structure::evaluate_json` gives them) or `{"ok":false,"error":"..."}`.
pub fn evaluate_json(input: &str) -> String {
    let result = if input.len() > MAX_INPUT_BYTES {
        Err("input_too_large")
    } else {
        serde_json::from_str::<Request>(input)
            .map_err(|_| "invalid_request")
            .and_then(|request| {
                let bars: Vec<Candle> = request
                    .bars
                    .into_iter()
                    .map(|b| Candle {
                        time: b.time,
                        open: b.open,
                        high: b.high,
                        low: b.low,
                        close: b.close,
                    })
                    .collect();
                let events = market_structure::compute(&bars, &request.config.unwrap_or_default())
                    .map_err(|_| "invalid_structure_input")?;
                let focus = focus(&bars, &events, &request.trade).map_err(|_| "invalid_trade")?;
                Ok((events, focus))
            })
    };
    let response = match result {
        Ok((events, focus)) => Response::Success {
            ok: true,
            events,
            focus,
        },
        Err(error) => Response::Failure { ok: false, error },
    };
    serde_json::to_string(&response).expect("finite review response")
}

#[cfg(test)]
#[path = "market_review_tests.rs"]
mod tests;
