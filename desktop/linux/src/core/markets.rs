//! Prices, candles and the plain names of markets.

use serde_json::Value;
use std::collections::BTreeMap;

use super::json::{int, num_opt, rows, text};
use super::price_axis::format_price;

/// One candle. `time` is when it opened, in unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quote {
    pub symbol: String,
    pub bid: f64,
    pub ask: f64,
    pub updated_ms: i64,
}

impl Quote {
    pub fn new(symbol: &str, bid: f64, ask: f64) -> Self {
        Self {
            symbol: symbol.into(),
            bid,
            ask,
            updated_ms: now_ms(),
        }
    }

    pub fn mid(&self) -> f64 {
        (self.bid + self.ask) / 2.0
    }

    /// How long a public price counts as live, as on the hub.
    pub fn is_live(&self, now: i64) -> bool {
        now - self.updated_ms <= 5 * 60_000
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn price(row: &Value, key: &str) -> Option<f64> {
    num_opt(row, key).filter(|v| *v > 0.0)
}

/// Candles, oldest first, one per open time (the later copy wins).
pub fn parse_bars(body: &str) -> Vec<Bar> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut by_time = BTreeMap::new();
    for row in rows(root.get("bars").unwrap_or(&root)) {
        let Some(time) = row.get("time").and_then(Value::as_i64) else {
            continue;
        };
        let (Some(open), Some(high), Some(low), Some(close)) = (
            price(row, "open"),
            price(row, "high"),
            price(row, "low"),
            price(row, "close"),
        ) else {
            continue;
        };
        by_time.insert(
            time,
            Bar {
                time,
                open,
                high,
                low,
                close,
                volume: price(row, "volume").unwrap_or(0.0),
            },
        );
    }
    by_time.into_values().collect()
}

/// A price that cannot say when it was made cannot be shown as current.
fn read_quote(row: &Value) -> Option<Quote> {
    let symbol = text(row, "symbol").trim().to_ascii_uppercase();
    let at = int(row, "updated_ms");
    (!symbol.is_empty() && at > 0).then_some(())?;
    Some(Quote {
        symbol,
        bid: price(row, "bid")?,
        ask: price(row, "ask")?,
        updated_ms: at,
    })
}

pub fn parse_quotes(body: &str) -> Vec<Quote> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("symbols")
                .map(|s| rows(s).into_iter().filter_map(read_quote).collect())
        })
        .unwrap_or_default()
}

pub fn parse_tick(body: &str) -> Option<Quote> {
    serde_json::from_str::<Value>(body)
        .ok()
        .as_ref()
        .and_then(read_quote)
}

/// Turns the lines of a server-sent event stream into (name, data).
#[derive(Default)]
pub struct SseReader {
    name: String,
    data: Vec<String>,
}

impl SseReader {
    pub fn push(&mut self, line: &str) -> Option<(String, String)> {
        if line.is_empty() {
            let name = std::mem::take(&mut self.name);
            let data = std::mem::take(&mut self.data);
            return (!data.is_empty()).then(|| {
                (
                    if name.is_empty() {
                        "message".into()
                    } else {
                        name
                    },
                    data.join("\n"),
                )
            });
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.name = value.into(),
            "data" => self.data.push(value.into()),
            _ => {}
        }
        None
    }
}

pub const TIMEFRAMES: [&str; 7] = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];

pub fn seconds(timeframe: &str) -> i64 {
    match timeframe.trim().to_ascii_uppercase().as_str() {
        "M1" => 60,
        "M5" => 300,
        "M30" => 1800,
        "H1" => 3600,
        "H4" => 14_400,
        "D1" => 86_400,
        _ => 900,
    }
}

/// "15 minutes", "4 hours", "1 day".
pub fn spoken(timeframe: &str) -> String {
    let s = seconds(timeframe);
    let (n, unit) = match s {
        s if s >= 86_400 => (s / 86_400, "day"),
        s if s >= 3600 => (s / 3600, "hour"),
        s => (s / 60, "minute"),
    };
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// One live price: it moves the last candle, or opens the next one.
pub fn apply_tick(bars: &mut Vec<Bar>, tf: i64, price: f64, time_ms: i64) {
    let Some(last) = bars.last_mut() else { return };
    if tf <= 0 || !price.is_finite() || price <= 0.0 {
        return;
    }
    let bucket = time_ms / 1000 / tf * tf;
    if bucket > last.time {
        bars.push(Bar {
            time: bucket,
            open: price,
            high: price,
            low: price,
            close: price,
            volume: 0.0,
        });
        return;
    }
    last.high = last.high.max(price);
    last.low = last.low.min(price);
    last.close = price;
}

/// "XAUUSD" for "XAUUSD+": the market without the broker's suffix.
pub fn plain(broker_symbol: &str) -> String {
    let s = broker_symbol.trim();
    let end = s.find(|c: char| !c.is_alphanumeric()).unwrap_or(s.len());
    (if end == 0 { s } else { &s[..end] }).to_ascii_uppercase()
}

/// The market a drawing belongs to, as every app writes it. A name too short
/// without what follows it keeps the whole.
pub fn market_key(symbol: &str) -> String {
    let s = symbol.trim().to_uppercase();
    let plain: String = s.chars().take_while(char::is_ascii_alphanumeric).collect();
    if plain.len() >= 3 {
        plain
    } else {
        s
    }
}

/// The broker's name is the chart's name, sometimes with a suffix: "XAUUSD+", "XAUUSD.r".
pub fn same_market(broker: &str, chart: &str) -> bool {
    let (b, c) = (broker.trim(), chart.trim());
    !c.is_empty()
        && b.get(..c.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(c))
        && !b[c.len()..].starts_with(|x: char| x.is_alphanumeric())
}

/// "Gold" for XAUUSD, "EUR/USD" for a pair, the symbol itself when unknown.
pub fn friendly(symbol: &str) -> String {
    let s = plain(symbol);
    match s.as_str() {
        "XAUUSD" | "GOLD" => "Gold".into(),
        "XAGUSD" => "Silver".into(),
        "BTCUSD" => "Bitcoin".into(),
        "ETHUSD" => "Ethereum".into(),
        "US30" => "Dow Jones 30".into(),
        "NAS100" => "Nasdaq 100".into(),
        "SPX500" | "SP500" => "S&P 500".into(),
        "GER40" => "Germany 40".into(),
        "USOIL" => "US crude oil".into(),
        "DXY" => "Dollar index".into(),
        _ if s.len() == 6 && s.chars().all(|c| c.is_ascii_alphabetic()) => {
            format!("{}/{}", &s[..3], &s[3..])
        }
        _ => s,
    }
}

pub fn with_symbol(symbol: &str) -> String {
    let (s, name) = (symbol.trim().to_ascii_uppercase(), friendly(symbol));
    if name == s {
        s
    } else {
        format!("{name} · {s}")
    }
}

pub const KINDS: [&str; 7] = [
    "All", "Open", "Metals", "Forex", "Indices", "Crypto", "Energy",
];

pub fn kind(symbol: &str) -> &'static str {
    const MONEY: [&str; 20] = [
        "USD", "EUR", "GBP", "JPY", "CHF", "AUD", "NZD", "CAD", "SEK", "NOK", "SGD", "HKD", "MXN",
        "ZAR", "PLN", "TRY", "CNH", "DKK", "HUF", "CZK",
    ];
    let s = plain(symbol);
    let starts = |names: &[&str]| names.iter().any(|n| s.starts_with(n));
    if starts(&["XAU", "XAG", "XPT", "XPD", "GOLD", "SILVER"]) {
        "Metals"
    } else if starts(&[
        "USOIL", "UKOIL", "WTI", "XTI", "BRENT", "XBR", "NGAS", "XNG", "NATGAS",
    ]) {
        "Energy"
    } else if starts(&["BTC", "ETH", "SOL", "XRP", "LTC", "ADA", "DOGE", "BNB"]) {
        "Crypto"
    } else if starts(&[
        "NAS100", "USTEC", "US100", "US30", "US500", "SPX", "SP500", "GER", "DE40", "DE30",
        "UK100", "DXY", "USDX", "JP225", "FRA40", "EU50", "AUS200", "HK50", "US2000",
    ]) {
        "Indices"
    } else if s.is_ascii() && s.len() >= 6 && MONEY.contains(&&s[..3]) && MONEY.contains(&&s[3..6])
    {
        "Forex"
    } else {
        "Other"
    }
}

/// In pips where the word is used, else as a price.
pub fn spread(symbol: &str, q: &Quote, digits: usize) -> String {
    if !(q.bid > 0.0) || q.ask < q.bid {
        return "—".into();
    }
    if kind(symbol) == "Forex" {
        let pip = if plain(symbol).contains("JPY") {
            0.01
        } else {
            0.0001
        };
        return format!("{:.1} pips", (q.ask - q.bid) / pip);
    }
    format_price(q.ask - q.bid, digits)
}

pub const USUAL: [&str; 12] = [
    "EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF", "NZDUSD", "SP500", "NAS100",
    "GER40", "BTCUSD", "ETHUSD",
];
pub const MOST_MARKETS: usize = 60;

/// The member's list, with every market that has a trade or an order added.
pub fn with_traded<'a>(list: &[String], traded: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut all = list.to_vec();
    for s in traded {
        let p = plain(s);
        if !all
            .iter()
            .any(|a| same_market(&p, a) || a.eq_ignore_ascii_case(&p))
        {
            all.push(p);
        }
    }
    all
}

/// Puts a market on the list or takes it off. The last one stays.
pub fn toggled(list: &[String], symbol: &str) -> Vec<String> {
    let mut all = list.to_vec();
    if !all.iter().any(|s| s == symbol) {
        all.push(symbol.into());
        all.truncate(MOST_MARKETS);
    } else if all.len() > 1 {
        all.retain(|s| s != symbol);
    }
    all
}

/// By symbol, name or kind; what starts with the words comes first.
pub fn find(all: &[String], query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<String> = all
        .iter()
        .filter(|s| {
            q.is_empty()
                || [
                    s.to_lowercase(),
                    friendly(&plain(s)).to_lowercase(),
                    kind(s).to_lowercase(),
                ]
                .iter()
                .any(|w| w.contains(&q))
        })
        .cloned()
        .collect();
    out.sort_by_key(|s| (!s.to_lowercase().starts_with(&q), s.clone()));
    out.dedup();
    out.truncate(80);
    out
}

/// A bar as the engine and its studies take it.
pub fn bar_json(b: &Bar) -> Value {
    serde_json::json!({ "time": b.time, "open": b.open, "high": b.high, "low": b.low, "close": b.close, "volume": b.volume })
}

/// The previous day's high and low, and whether today has already passed them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayLevels {
    pub high: f64,
    pub low: f64,
    pub high_taken: bool,
    pub low_taken: bool,
}

/// From day candles, the last of them today's.
pub fn day_levels(days: &[Bar]) -> Option<DayLevels> {
    let [.., before, today] = days else {
        return None;
    };
    Some(DayLevels {
        high: before.high,
        low: before.low,
        high_taken: today.high > before.high,
        low_taken: today.low < before.low,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_keeps_one_and_what_is_traded() {
        let l = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            with_traded(&l(&["EURUSD"]), ["EURUSD+", "NAS100"].into_iter()),
            l(&["EURUSD", "NAS100"])
        );
        assert_eq!(toggled(&l(&["EURUSD"]), "EURUSD"), l(&["EURUSD"]));
        assert_eq!(toggled(&l(&["EURUSD", "GBPUSD"]), "EURUSD"), l(&["GBPUSD"]));
        assert_eq!(
            find(&l(&["GBPUSD", "XAUUSD", "EURUSD", "USDJPY"]), "usd"),
            l(&["USDJPY", "EURUSD", "GBPUSD", "XAUUSD"])
        );
        assert_eq!(find(&l(&["GBPUSD", "XAUUSD"]), "gold"), l(&["XAUUSD"]));
    }

    #[test]
    fn bars_are_sorted_and_bad_ones_are_left_out() {
        let bars = parse_bars(
            r#"{"bars":[{"time":120,"open":1,"high":2,"low":1,"close":2},{"time":60,"open":1,"high":2,"low":1,"close":1.5,"volume":7},{"time":180,"open":0,"high":2,"low":1,"close":2},{"time":"x"}]}"#,
        );
        assert_eq!(bars.iter().map(|b| b.time).collect::<Vec<_>>(), [60, 120]);
        assert_eq!(bars[0].volume, 7.0);
        assert!(parse_bars("oops").is_empty());
    }

    #[test]
    fn a_price_without_a_time_is_not_a_price() {
        assert!(parse_tick(r#"{"symbol":"xauusd","bid":1,"ask":2}"#).is_none());
        assert_eq!(
            parse_tick(r#"{"symbol":"xauusd","bid":1,"ask":2,"updated_ms":5}"#)
                .unwrap()
                .symbol,
            "XAUUSD"
        );
        assert_eq!(
            parse_quotes(r#"{"symbols":[{"symbol":"A","bid":1,"ask":2,"updated_ms":5},{}]}"#).len(),
            1
        );
    }

    #[test]
    fn events_are_read_whole() {
        let mut r = SseReader::default();
        for line in [": keep-alive", "event: tick", "data: a", "data: b"] {
            assert!(r.push(line).is_none());
        }
        assert_eq!(r.push(""), Some(("tick".into(), "a\nb".into())));
        assert_eq!(r.push(""), None);
    }

    #[test]
    fn a_live_price_moves_or_opens_a_candle() {
        let mut bars = vec![Bar {
            time: 900,
            open: 1.0,
            high: 2.0,
            low: 1.0,
            close: 1.5,
            volume: 0.0,
        }];
        apply_tick(&mut bars, 900, 3.0, 1_000_000);
        assert_eq!((bars.len(), bars[0].high, bars[0].close), (1, 3.0, 3.0));
        apply_tick(&mut bars, 900, 2.0, 1_800_000);
        assert_eq!((bars.len(), bars[1].time, bars[1].open), (2, 1800, 2.0));
        apply_tick(&mut bars, 900, f64::NAN, 1_800_000);
        assert_eq!(bars.len(), 2);
    }

    #[test]
    fn a_brokers_suffix_is_the_same_market_and_a_longer_name_is_not() {
        assert!(same_market("XAUUSD+", "xauusd") && same_market("XAUUSD.r", "XAUUSD"));
        assert!(!same_market("US500", "US5") && !same_market("EURUSD", ""));
        assert_eq!(plain("XAUUSD+"), "XAUUSD");
        assert_eq!(friendly("EURUSD.r"), "EUR/USD");
        assert_eq!(with_symbol("XAUUSD"), "Gold · XAUUSD");
        assert_eq!(
            (
                kind("USDJPY"),
                kind("NAS100"),
                kind("XAUUSD+"),
                kind("AAPL")
            ),
            ("Forex", "Indices", "Metals", "Other")
        );
        assert_eq!(
            spread("EURUSD", &Quote::new("EURUSD", 1.1, 1.1002), 5),
            "2.0 pips"
        );
    }
}
