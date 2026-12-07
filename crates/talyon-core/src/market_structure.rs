//! Market structure, candle by candle, with no look-ahead.
//!
//! Every event carries `known_at`: the index of the first candle whose close
//! makes it known. A swing at candle `p` needs `right` later candles to
//! confirm it, so it is known at `p + right`, not at `p`. A break of structure
//! is known on the candle that closes through the swing. Nothing here reads a
//! candle after `known_at`, which the truncation tests prove: the events of
//! `compute(&bars[..k])` are exactly the events of `compute(&bars)` with
//! `known_at < k`. A replay can therefore compute once over the whole window
//! and reveal each event when the replay cursor reaches its `known_at`.
//!
//! Rules:
//! - Swing high at `p`: its high is above each of the `left` highs before it
//!   (strictly) and not below any of the `right` highs after it. Of two equal
//!   highs the earlier one is the swing. Swing lows mirror this.
//! - A break happens when a candle closes beyond the latest confirmed swing
//!   that has not been broken yet. Each swing breaks at most once.
//! - The first break, and any break in the direction of the current trend, is
//!   a break of structure (BOS). A break against the trend is a change of
//!   character (CHoCH). Either sets the trend to the break's direction.
//! - Order block: on a bullish break, the last bearish candle (close below
//!   open) after the broken swing and before the breaking candle; bearish
//!   breaks mirror this. Known on the breaking candle.
//!
//! No engine, broker, clock or network dependency.
use serde::{Deserialize, Serialize};

pub const MAX_BARS: usize = 5_000;
pub const MAX_PIVOT: usize = 20;
const MAX_INPUT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Candle {
    /// Open time, unix seconds UTC.
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Candles before a pivot that it must exceed.
    pub left: usize,
    /// Candles after a pivot needed to confirm it.
    pub right: usize,
    pub order_blocks: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            left: 2,
            right: 2,
            order_blocks: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    SwingHigh,
    SwingLow,
    Bos,
    Choch,
    OrderBlock,
}

impl Kind {
    /// Stable numeric code for packed hosts.
    pub fn code(self) -> u8 {
        match self {
            Kind::SwingHigh => 0,
            Kind::SwingLow => 1,
            Kind::Bos => 2,
            Kind::Choch => 3,
            Kind::OrderBlock => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Bullish,
    Bearish,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub kind: Kind,
    pub direction: Direction,
    /// The candle the mark is drawn from: the pivot, the broken swing, or the
    /// order-block candle.
    pub index: usize,
    pub time: i64,
    /// The first candle whose close makes this event known.
    pub known_at: usize,
    pub known_time: i64,
    /// Swing price, broken level, or the order block's top.
    pub price: f64,
    /// The order block's bottom; equal to `price` for every other kind.
    pub bottom: f64,
}

#[derive(Clone, Copy)]
struct Swing {
    index: usize,
    price: f64,
    broken: bool,
}

pub fn validate(bars: &[Candle], cfg: &Config) -> Result<(), &'static str> {
    if bars.len() > MAX_BARS {
        return Err("too many candles: at most 5000");
    }
    if !(1..=MAX_PIVOT).contains(&cfg.left) || !(1..=MAX_PIVOT).contains(&cfg.right) {
        return Err("pivot lengths must be 1..20");
    }
    let bad = |b: &Candle| {
        b.time < 0
            || b.time > 253_402_300_799
            || [b.open, b.high, b.low, b.close]
                .iter()
                .any(|n| !n.is_finite() || n.abs() > 1e12)
            || b.low > b.high
            || b.open < b.low
            || b.open > b.high
            || b.close < b.low
            || b.close > b.high
    };
    if bars.iter().any(bad) {
        return Err("candles must be finite with low <= open, close <= high");
    }
    if bars.windows(2).any(|w| w[0].time >= w[1].time) {
        return Err("candle times must strictly increase");
    }
    Ok(())
}

pub fn compute(bars: &[Candle], cfg: &Config) -> Result<Vec<Event>, &'static str> {
    validate(bars, cfg)?;
    let mut events = Vec::new();
    let mut last_high: Option<Swing> = None;
    let mut last_low: Option<Swing> = None;
    let mut trend: Option<Direction> = None;
    let event = |kind, direction, index: usize, known_at: usize, price, bottom| Event {
        kind,
        direction,
        index,
        time: bars[index].time,
        known_at,
        known_time: bars[known_at].time,
        price,
        bottom,
    };
    for i in 0..bars.len() {
        // Breaks first, against swings confirmed on earlier candles only.
        for bullish in [true, false] {
            let slot = if bullish {
                &mut last_high
            } else {
                &mut last_low
            };
            let Some(swing) = slot.as_mut() else { continue };
            let close = bars[i].close;
            if swing.broken
                || (bullish && close <= swing.price)
                || (!bullish && close >= swing.price)
            {
                continue;
            }
            swing.broken = true;
            let swing = *swing;
            let direction = if bullish {
                Direction::Bullish
            } else {
                Direction::Bearish
            };
            let kind = match trend {
                Some(t) if t != direction => Kind::Choch,
                _ => Kind::Bos,
            };
            trend = Some(direction);
            events.push(event(
                kind,
                direction,
                swing.index,
                i,
                swing.price,
                swing.price,
            ));
            if cfg.order_blocks {
                let opposite = (swing.index..i).rev().find(|&j| {
                    let b = &bars[j];
                    if bullish {
                        b.close < b.open
                    } else {
                        b.close > b.open
                    }
                });
                if let Some(j) = opposite {
                    events.push(event(
                        Kind::OrderBlock,
                        direction,
                        j,
                        i,
                        bars[j].high,
                        bars[j].low,
                    ));
                }
            }
        }
        // Then the pivot that candle `i` confirms, if any.
        let Some(p) = i.checked_sub(cfg.right) else {
            continue;
        };
        if p < cfg.left {
            continue;
        }
        let high = bars[p].high;
        if bars[p - cfg.left..p].iter().all(|b| b.high < high)
            && bars[p + 1..=i].iter().all(|b| b.high <= high)
        {
            events.push(event(Kind::SwingHigh, Direction::Bearish, p, i, high, high));
            last_high = Some(Swing {
                index: p,
                price: high,
                broken: false,
            });
        }
        let low = bars[p].low;
        if bars[p - cfg.left..p].iter().all(|b| b.low > low)
            && bars[p + 1..=i].iter().all(|b| b.low >= low)
        {
            events.push(event(Kind::SwingLow, Direction::Bullish, p, i, low, low));
            last_low = Some(Swing {
                index: p,
                price: low,
                broken: false,
            });
        }
    }
    Ok(events)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    bars: Vec<RequestBar>,
    #[serde(default)]
    config: Option<Config>,
}

/// Bars as hosts send them; volume is accepted and ignored.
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
    Success { ok: bool, events: Vec<Event> },
    Failure { ok: bool, error: &'static str },
}

/// JSON in, JSON out: `{"bars":[{time,open,high,low,close}...],"config":{left,right,order_blocks}}`
/// returns `{"ok":true,"events":[...]}` or `{"ok":false,"error":"..."}`.
/// Shared by the browser WASM build and the Android JNI host.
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
                compute(&bars, &request.config.unwrap_or_default())
                    .map_err(|_| "invalid_structure_input")
            })
    };
    let response = match result {
        Ok(events) => Response::Success { ok: true, events },
        Err(error) => Response::Failure { ok: false, error },
    };
    serde_json::to_string(&response).expect("finite market structure response")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars_from(closes: &[f64]) -> Vec<Candle> {
        // Each candle opens at the previous close; wicks reach 0.25 past the body.
        let mut out = Vec::new();
        let mut open = closes.first().copied().unwrap_or(0.0);
        for (i, &close) in closes.iter().enumerate() {
            out.push(Candle {
                time: 1_700_000_000 + i as i64 * 60,
                open,
                close,
                high: open.max(close) + 0.25,
                low: open.min(close) - 0.25,
            });
            open = close;
        }
        out
    }

    /// Deterministic walk with trends, ranges and spikes.
    fn walk(n: usize, seed: u64) -> Vec<Candle> {
        let mut state = seed;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 10_000) as f64 / 10_000.0
        };
        let mut price = 2000.0;
        let mut out = Vec::new();
        for i in 0..n {
            let drift = if (i / 40) % 2 == 0 { 0.6 } else { -0.6 };
            let open = price;
            let close = (open + drift + (next() - 0.5) * 8.0).max(1.0);
            let high = open.max(close) + next() * 3.0;
            let low = (open.min(close) - next() * 3.0).max(0.5);
            out.push(Candle {
                time: 1_700_000_000 + i as i64 * 300,
                open,
                high,
                low,
                close,
            });
            price = close;
        }
        out
    }

    fn configs() -> Vec<Config> {
        let mut out = Vec::new();
        for left in [1, 2, 3, 5] {
            for right in [1, 2, 4] {
                for order_blocks in [true, false] {
                    out.push(Config {
                        left,
                        right,
                        order_blocks,
                    });
                }
            }
        }
        out
    }

    #[test]
    fn truncated_history_yields_exactly_the_events_known_by_then() {
        let series = [
            walk(400, 7),
            walk(300, 99),
            bars_from(&[5.0; 30]),
            bars_from(&(0..60).map(|i| i as f64).collect::<Vec<_>>()),
            bars_from(&(0..60).map(|i| 100.0 - i as f64).collect::<Vec<_>>()),
            bars_from(&[
                1.0, 3.0, 2.0, 3.0, 1.0, 3.0, 2.0, 3.0, 1.0, 4.0, 0.5, 4.0, 0.5,
            ]),
        ];
        for bars in &series {
            for cfg in configs() {
                let full = compute(bars, &cfg).unwrap();
                for k in 0..=bars.len() {
                    let prefix = compute(&bars[..k], &cfg).unwrap();
                    let known: Vec<_> = full.iter().copied().filter(|e| e.known_at < k).collect();
                    assert_eq!(prefix, known, "k={k} cfg={cfg:?}");
                }
            }
        }
    }

    #[test]
    fn rewriting_the_future_never_changes_what_is_already_known() {
        let bars = walk(300, 42);
        let cfg = Config::default();
        let full = compute(&bars, &cfg).unwrap();
        for k in [10, 57, 150, 299] {
            let mut altered = bars.clone();
            let other = walk(300, 1234);
            for j in k..altered.len() {
                // Same times, entirely different prices after k.
                altered[j] = Candle {
                    time: bars[j].time,
                    ..other[j]
                };
            }
            let changed = compute(&altered, &cfg).unwrap();
            let before = |events: &[Event]| {
                events
                    .iter()
                    .copied()
                    .filter(|e| e.known_at < k)
                    .collect::<Vec<_>>()
            };
            assert_eq!(before(&full), before(&changed), "k={k}");
        }
    }

    #[test]
    fn every_event_is_known_no_earlier_than_its_anchor_and_swings_wait_for_confirmation() {
        let bars = walk(500, 5);
        for cfg in configs() {
            for e in compute(&bars, &cfg).unwrap() {
                assert!(e.known_at >= e.index);
                assert_eq!(e.time, bars[e.index].time);
                assert_eq!(e.known_time, bars[e.known_at].time);
                match e.kind {
                    Kind::SwingHigh | Kind::SwingLow => assert_eq!(e.known_at, e.index + cfg.right),
                    Kind::Bos | Kind::Choch => {
                        let close = bars[e.known_at].close;
                        if e.direction == Direction::Bullish {
                            assert!(close > e.price)
                        } else {
                            assert!(close < e.price)
                        }
                        assert!(
                            e.known_at > e.index + cfg.right,
                            "a swing breaks only after it is confirmed"
                        );
                    }
                    Kind::OrderBlock => assert!(e.index < e.known_at && e.price >= e.bottom),
                }
            }
        }
    }

    #[test]
    fn up_then_down_reads_swings_bos_and_choch() {
        // Up leg with a pullback, a higher high (BOS up), then a collapse (CHoCH down).
        let closes = [
            10.0, 11.0, 12.0, 13.0, 12.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 15.0, 14.0, 13.0,
            12.0, 11.0, 10.0, 9.0,
        ];
        let bars = bars_from(&closes);
        let events = compute(
            &bars,
            &Config {
                left: 2,
                right: 2,
                order_blocks: true,
            },
        )
        .unwrap();
        let kinds: Vec<_> = events
            .iter()
            .map(|e| (e.kind, e.direction, e.index, e.known_at))
            .collect();
        // Swing high at candle 3 (13.25), confirmed at 5.
        assert!(kinds.contains(&(Kind::SwingHigh, Direction::Bearish, 3, 5)));
        // Swing low at candle 5 (10.75), confirmed at 7.
        assert!(kinds.contains(&(Kind::SwingLow, Direction::Bullish, 5, 7)));
        // Candle 8 closes 14 > 13.25: first break, so BOS up, from swing 3.
        assert!(kinds.contains(&(Kind::Bos, Direction::Bullish, 3, 8)));
        // Last bearish candle between swing 3 and the break is candle 5.
        let ob = events
            .iter()
            .find(|e| e.kind == Kind::OrderBlock && e.known_at == 8)
            .unwrap();
        assert_eq!(
            (ob.index, ob.direction, ob.price, ob.bottom),
            (5, Direction::Bullish, 12.25, 10.75)
        );
        // Down: candle 15 closes 11 < 10.75? No; candle 16 closes 10 < 10.75: CHoCH down.
        assert!(kinds.contains(&(Kind::Choch, Direction::Bearish, 5, 16)));
        // Each swing breaks once.
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e.kind, Kind::Bos | Kind::Choch) && e.index == 5)
                .count(),
            1
        );
    }

    #[test]
    fn equal_highs_mark_only_the_first_and_flat_markets_mark_nothing() {
        let mut bars = bars_from(&[1.0, 2.0, 3.0, 2.0, 3.0, 2.0, 1.0, 1.0]);
        bars[2].high = 3.5;
        bars[3].high = 3.5;
        let highs: Vec<_> = compute(
            &bars,
            &Config {
                left: 1,
                right: 1,
                order_blocks: false,
            },
        )
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == Kind::SwingHigh)
        .map(|e| e.index)
        .collect();
        assert_eq!(highs, vec![2]);
        let flat = bars_from(&[5.0; 20]);
        assert!(compute(&flat, &Config::default()).unwrap().is_empty());
        assert!(compute(&[], &Config::default()).unwrap().is_empty());
    }

    #[test]
    fn rejects_bad_input() {
        let good = bars_from(&[1.0, 2.0, 3.0]);
        let cfg = Config::default();
        let mut nan = good.clone();
        nan[1].close = f64::NAN;
        let mut inverted = good.clone();
        inverted[1].low = inverted[1].high + 1.0;
        let mut unordered = good.clone();
        unordered[2].time = unordered[1].time;
        for bars in [nan, inverted, unordered] {
            assert!(compute(&bars, &cfg).is_err());
        }
        assert!(compute(&good, &Config { left: 0, ..cfg }).is_err());
        assert!(compute(&good, &Config { right: 21, ..cfg }).is_err());
        assert!(compute(&vec![good[0]; MAX_BARS + 1], &cfg).is_err());
    }

    #[test]
    fn json_round_trip_matches_native_and_refuses_bad_requests() {
        let bars = walk(120, 3);
        let input = serde_json::json!({"bars": bars.iter().map(|b| serde_json::json!({
            "time": b.time, "open": b.open, "high": b.high, "low": b.low, "close": b.close, "volume": 12.0})).collect::<Vec<_>>(),
            "config": {"left": 2, "right": 3, "order_blocks": true}});
        let raw = evaluate_json(&input.to_string());
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["ok"], true);
        let events: Vec<Event> = serde_json::from_value(value["events"].clone()).unwrap();
        // serde_json's float text can differ from the f64 in the last bit.
        let native = compute(
            &bars,
            &Config {
                left: 2,
                right: 3,
                order_blocks: true,
            },
        )
        .unwrap();
        assert_eq!(events.len(), native.len());
        for (a, b) in events.iter().zip(&native) {
            assert_eq!(
                (
                    a.kind,
                    a.direction,
                    a.index,
                    a.time,
                    a.known_at,
                    a.known_time
                ),
                (
                    b.kind,
                    b.direction,
                    b.index,
                    b.time,
                    b.known_at,
                    b.known_time
                )
            );
            assert!((a.price - b.price).abs() < 1e-9 && (a.bottom - b.bottom).abs() < 1e-9);
        }
        assert!(
            raw.contains("\"kind\":\"swing_high\"") && raw.contains("\"direction\":\"bearish\"")
        );
        for bad in [
            r#"{"bars":[],"extra":1}"#,
            r#"{"bars":[{"time":1,"open":1,"high":0,"low":1,"close":1}]}"#,
            r#"{"bars":[],"config":{"left":0,"right":2,"order_blocks":true}}"#,
            "nope",
        ] {
            assert!(evaluate_json(bad).starts_with(r#"{"ok":false"#), "{bad}");
        }
        assert_eq!(
            evaluate_json(r#"{"bars":[]}"#),
            r#"{"ok":true,"events":[]}"#
        );
        assert!(evaluate_json(&" ".repeat(MAX_INPUT_BYTES + 1)).contains("input_too_large"));
    }
}
