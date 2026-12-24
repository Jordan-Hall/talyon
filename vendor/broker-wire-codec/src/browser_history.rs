//! Bounded M1 history reads, with exact broker times and volume counters.
use crate::{ProtocolError, Result, bars::Bar};
use serde::Serialize;
use std::collections::BTreeMap;

pub(crate) fn valid_symbol(symbol: &str) -> Result<()> {
    if symbol.is_empty()
        || symbol.encode_utf16().count() > 32
        || symbol.chars().any(char::is_control)
    {
        return Err(ProtocolError::new("native history symbol invalid"));
    }
    Ok(())
}

#[derive(Serialize)]
struct Candle {
    server_seconds: String,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    tick_volume: String,
    real_volume: String,
    spread: i32,
}

#[derive(Serialize)]
struct History<'a> {
    schema_version: u8,
    source: &'static str,
    symbol: &'a str,
    timeframe: &'static str,
    closure: &'static str,
    freshness: &'static str,
    candles: Vec<Candle>,
}

fn project(symbol: &str, bars: impl IntoIterator<Item = Bar>) -> Result<String> {
    let candles = bars
        .into_iter()
        .map(|bar| {
            if [bar.open, bar.high, bar.low, bar.close]
                .iter()
                .any(|value| !value.is_finite())
                || bar.low > bar.open.min(bar.close)
                || bar.high < bar.open.max(bar.close)
            {
                return Err(ProtocolError::new("native candle prices invalid"));
            }
            Ok(Candle {
                server_seconds: bar.time.to_string(),
                open: bar.open,
                high: bar.high,
                low: bar.low,
                close: bar.close,
                tick_volume: bar.tick_volume.to_string(),
                real_volume: bar.real_volume.to_string(),
                spread: bar.spread,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    serde_json::to_string(&History {
        schema_version: 1,
        source: "native-history",
        symbol,
        timeframe: "M1",
        closure: "not-established",
        freshness: "not-established",
        candles,
    })
    .map_err(|_| ProtocolError::new("native history serialization failed"))
}

/// A history response is not evidence that its last candle has closed, or that
/// server timestamps are UTC. The original request symbol is checked separately.
pub fn history_json(body: &[u8], symbol: &str) -> Result<String> {
    valid_symbol(symbol)?;
    if body.len() > 4 * 1024 * 1024 {
        return Err(ProtocolError::new("native history packet exceeds 4 MiB"));
    }
    let groups = crate::bars::decode_bar_history_bounded(body, 50_000)?;
    let mut bars = BTreeMap::new();
    for group in groups {
        if group.symbol != symbol {
            return Err(ProtocolError::new(
                "native history response symbol mismatch",
            ));
        }
        for bar in group.bars {
            bars.insert(bar.time, bar);
        }
    }
    project(symbol, bars.into_values())
}

/// `(utc seconds, open, high, low, close, ticks)`.
type Framed = (i64, f64, f64, f64, f64, f64);

/// Minutes, oldest first, joined into candles of `frame` seconds on the broker's clock.
fn framed(
    minutes: impl IntoIterator<Item = Bar>,
    frame: i64,
    offset_seconds: i64,
) -> Result<Vec<Framed>> {
    let mut bars: Vec<Framed> = Vec::new();
    for m in minutes {
        if ![m.open, m.high, m.low, m.close]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(ProtocolError::new("native candle prices invalid"));
        }
        let start = m.time.div_euclid(frame) * frame - offset_seconds;
        let high = m.high.max(m.open).max(m.close);
        let low = m.low.min(m.open).min(m.close);
        let ticks = m.tick_volume as f64;
        match bars.last_mut().filter(|b| b.0 == start) {
            Some(b) => {
                *b = (
                    start,
                    b.1,
                    b.2.max(high),
                    b.3.min(low),
                    m.close,
                    b.5 + ticks,
                )
            }
            None => bars.push((start, m.open, high, low, m.close, ticks)),
        }
    }
    Ok(bars)
}

/// `{"oldest":server_seconds|null,"bars":[[utc_seconds,open,high,low,close,ticks],...]}`: one
/// history answer built into candles of `frame` seconds, cut on the broker's own clock.
/// `oldest` is where the next, earlier request starts from.
pub fn chart_bars_json(
    body: &[u8],
    symbol: &str,
    frame: i64,
    offset_seconds: i64,
) -> Result<String> {
    valid_symbol(symbol)?;
    if body.len() > 4 * 1024 * 1024 {
        return Err(ProtocolError::new("native history packet exceeds 4 MiB"));
    }
    if !(60..=31 * 86_400).contains(&frame) || offset_seconds.abs() > 50_400 {
        return Err(ProtocolError::new("chart frame is out of range"));
    }
    let mut minutes = BTreeMap::new();
    for group in crate::bars::decode_bar_history_bounded(body, 50_000)? {
        if group.symbol != symbol {
            return Err(ProtocolError::new(
                "native history response symbol mismatch",
            ));
        }
        minutes.extend(group.bars.into_iter().map(|bar| (bar.time, bar)));
    }
    let oldest = minutes.keys().next().copied();
    let bars = framed(minutes.into_values(), frame, offset_seconds)?;
    serde_json::to_string(&serde_json::json!({"oldest": oldest, "bars": bars}))
        .map_err(|_| ProtocolError::new("native history serialization failed"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn broker_times_and_volumes_remain_exact_without_closure_claim() {
        let bar = Bar {
            time: i64::MAX,
            open: -3.0,
            high: -1.0,
            low: -4.0,
            close: -2.0,
            tick_volume: u64::MAX,
            real_volume: u64::MAX,
            spread: -1,
        };
        let value: Value = serde_json::from_str(&project("X", [bar.clone()]).unwrap()).unwrap();
        assert_eq!(value["candles"][0]["server_seconds"], i64::MAX.to_string());
        assert_eq!(value["candles"][0]["tick_volume"], u64::MAX.to_string());
        assert_eq!(value["closure"], "not-established");
        assert_eq!(value["timeframe"], "M1");
        assert!(
            project(
                "X",
                [Bar {
                    high: -5.0,
                    ..bar.clone()
                }]
            )
            .is_err()
        );
        assert!(
            project(
                "X",
                [Bar {
                    close: f64::NAN,
                    ..bar
                }]
            )
            .is_err()
        );
    }

    #[test]
    fn minutes_join_into_candles_on_the_broker_s_clock() {
        let minute = |time, open, close| Bar {
            time,
            open,
            high: open + 1.0,
            low: close - 1.0,
            close,
            tick_volume: 2,
            real_volume: 0,
            spread: 0,
        };
        // Two hours ahead of UTC: the broker's midnight is 22:00.
        let day = 86_400;
        let rows = [
            minute(day - 60, 1.0, 2.0),
            minute(day, 3.0, 4.0),
            minute(day + 60, 5.0, 6.0),
        ];
        let out = framed(rows, day, 7_200).unwrap();
        assert_eq!(out[0], (-7_200, 1.0, 2.0, 1.0, 2.0, 2.0));
        assert_eq!(out[1], (day - 7_200, 3.0, 6.0, 3.0, 6.0, 4.0));
    }

    #[test]
    fn invalid_request_symbols_and_oversized_packets_are_refused() {
        for symbol in ["", "X\0Y", "X\nY", "01234567890123456789012345678901XXX"] {
            assert!(history_json(&[], symbol).is_err());
        }
        assert!(history_json(&vec![0; 4 * 1024 * 1024 + 1], "X").is_err());
    }
}
