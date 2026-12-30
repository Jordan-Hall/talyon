//! Answers to a trader's questions, the same in every app and on the hub. It describes the
//! chart across multiple timeframes, marks key levels, gives probabilistic Buy & Sell setup
//! estimates with stop/target R:R, works out trade risk, and explains concepts.

use crate::model::Bar;
use crate::price_range::{self, PriceRange};
use serde::{Deserialize, Serialize};

const SIZE_NOTE: &str = "If your own limit is lower, use that.";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Question {
    pub prompt: String,
    pub symbol: String,
    pub timeframe: String,
    /// Money in the account, when it is known.
    pub equity: Option<f64>,
    /// The share of it to risk on one trade, in percent.
    pub risk_pct: Option<f64>,
    /// Why no trade should be opened now, whatever the question: old prices, news, a limit.
    pub held: Option<String>,
    /// What the news calendar says for this market, when it was read.
    pub news: Option<String>,
    /// The open trades on the account. None when this app cannot see them.
    pub trades: Option<Vec<OpenTrade>>,
    /// The money sign for their profit, "$" when it is not given.
    pub currency: Option<String>,
    /// The person's own limits, when they have been told to this app.
    pub limits: Option<Limits>,
    /// The time now, in seconds. Without it nothing can be said about how old the prices are.
    pub now: Option<i64>,
    /// How long ago the last price came, in seconds. A 4-hour or daily candle still being drawn
    /// can hide a feed that stopped. Left out, the newest candle's finish is used.
    pub price_age_secs: Option<f64>,
    /// The person's own clock, in minutes from UTC.
    pub utc_offset_mins: Option<i64>,
    /// Where price is likely to end up ([`crate::price_range`]), from the person's own broker's candles.
    pub ranges: Vec<PriceRange>,
    /// The times there is no range for, and why.
    pub missing: Vec<NoRange>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NoRange {
    pub hours: i64,
    pub why: String,
}

/// An open trade, by the names the engine uses. Other fields are ignored.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct OpenTrade {
    pub symbol: String,
    /// "buy" or "sell".
    pub side: String,
    pub price_open: f64,
    /// 0 for none.
    pub sl: f64,
    pub tp: f64,
    pub profit: f64,
    pub swap: f64,
    pub commission: f64,
}

impl OpenTrade {
    /// What closing now would come to.
    fn net(&self) -> f64 {
        self.profit + self.swap + self.commission
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub max_losses_in_a_row: u32,
    pub losses_in_a_row: u32,
    pub max_daily_loss_pct: f64,
    pub daily_loss_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub id: &'static str,
    pub price: f64,
    pub label: String,
    pub color: &'static str,
    pub dashed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TfSnapshot {
    pub timeframe: &'static str,
    /// "up", "down", or "flat".
    pub bias: &'static str,
    pub ema: f64,
    pub rsi: f64,
    pub high: f64,
    pub low: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SideEstimate {
    /// "BUY" or "SELL".
    pub side: &'static str,
    pub entry: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
    pub rr: f64,
    pub aligned: bool,
    /// "with_trend", "counter_trend", or "breakout".
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MtfEstimate {
    pub timeframes: Vec<TfSnapshot>,
    /// "BUY", "SELL", or "MIXED".
    pub bias: &'static str,
    pub aligned_count: usize,
    pub total_timeframes: usize,
    pub buy: SideEstimate,
    pub sell: SideEstimate,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reply {
    /// The kind of question, by the names every app uses. "unclear" when nothing was asked
    /// or it was not understood, "info" for general help.
    pub intent: &'static str,
    /// What the answer is about, more closely.
    pub topic: &'static str,
    pub answer: String,
    /// How old the prices are, "about 12 hours ago". None when they are live.
    pub as_of: Option<String>,
    /// Levels to draw, when the question asks for them.
    pub lines: Vec<Line>,
    /// Multi-timeframe Buy & Sell setup estimates when chart history is available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate: Option<MtfEstimate>,
}

/// Prices that are not live.
struct Old {
    ago: String,
    closed: bool,
    note: String,
}

const WEEK: i64 = 7 * 86_400;

/// When the weekend's break began, if this market is on it. Times are UTC and leave out the
/// hour that moves with the clocks. A market with a candle from this weekend is trading.
fn weekend_break(symbol: &str, now: i64, newest: i64) -> Option<i64> {
    let s = symbol.to_uppercase();
    let all_week = [
        "BTC", "ETH", "SOL", "XRP", "LTC", "BCH", "BNB", "ADA", "DOGE", "DOT", "LINK", "AVAX",
        "TRX", "XLM", "SHIB", "UNI", "ATOM", "NEAR", "SUI", "TON", "PEPE",
    ]
    .iter()
    .any(|c| s.starts_with(c))
        || s.contains("USDT")
        || s.contains("USDC");
    // 1 January 1970 was a Thursday; count from the Monday before.
    let into_week = (now + 3 * 86_400).rem_euclid(WEEK);
    let (friday, sunday) = (4 * 86_400 + 22 * 3_600, 6 * 86_400 + 21 * 3_600);
    let began = now - into_week + friday;
    (!all_week && (friday..sunday).contains(&into_week) && newest < began).then_some(began)
}

fn ago(secs: i64) -> String {
    let (n, unit) = match secs {
        ..5_400 => (((secs + 30) / 60).max(1), "minute"),
        5_400..129_600 => ((secs + 1_800) / 3_600, "hour"),
        _ => ((secs + 43_200) / 86_400, "day"),
    };
    format!("about {n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

fn old(q: &Question, bars: &[Bar]) -> Option<Old> {
    let (now, newest) = (q.now?, bars.last()?.time);
    let shut = weekend_break(&q.symbol, now, newest);
    let end = newest + seconds(&q.timeframe);
    let candle = now - shut.map_or(end, |s| end.min(s));
    let quote = q
        .price_age_secs
        .filter(|a| a.is_finite() && *a >= 0.0)
        .map(|a| a as i64);
    // The answers quote the candles, so a fresh quote does not make a finished one new.
    let age = candle.max(quote.unwrap_or(0));
    if shut.is_none() && quote.is_none_or(|a| a <= 60) && candle <= 300 {
        return None;
    }
    let ago = ago(age.max(0));
    let note = if shut.is_some() {
        format!("The market is closed, so this is as of {ago}.")
    } else if age <= 600 {
        format!("The newest price is from {ago}, so this is not live.")
    } else {
        format!("The newest price is from {ago}: the market is closed or its prices have stopped.")
    };
    Some(Old {
        ago,
        closed: shut.is_some(),
        note,
    })
}

struct Chart {
    price: f64,
    average: f64,
    average_before: f64,
    usual: f64,
    high: f64,
    low: f64,
    high_60: f64,
    low_60: f64,
    /// Where the last 20 candles began.
    from: f64,
}

fn chart(bars: &[Bar]) -> Option<Chart> {
    let bars = &bars[bars.len().saturating_sub(60)..];
    let sane = |b: &Bar| {
        [b.open, b.high, b.low, b.close]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
            && b.high >= b.low
    };
    if bars.len() < 25 || !bars.iter().all(sane) {
        return None;
    }
    let mut averages = Vec::with_capacity(bars.len());
    let mut ema = bars[0].close;
    for b in bars {
        ema += (b.close - ema) * 2.0 / 21.0;
        averages.push(ema);
    }
    let n = bars.len();
    let usual = bars[n - 14..]
        .iter()
        .zip(&bars[n - 15..])
        .map(|(b, before)| {
            (b.high - b.low)
                .max((b.high - before.close).abs())
                .max((b.low - before.close).abs())
        })
        .sum::<f64>()
        / 14.0;
    let high = |b: &[Bar]| b.iter().map(|b| b.high).fold(f64::MIN, f64::max);
    let low = |b: &[Bar]| b.iter().map(|b| b.low).fold(f64::MAX, f64::min);
    (usual > 0.0).then(|| Chart {
        price: bars[n - 1].close,
        average: averages[n - 1],
        average_before: averages[n - 6],
        usual,
        high: high(&bars[n - 20..]),
        low: low(&bars[n - 20..]),
        high_60: high(bars),
        low_60: low(bars),
        from: bars[n - 20].open,
    })
}

pub fn price(v: f64) -> String {
    if v >= 1_000.0 {
        // 90,000.50, as the apps write it.
        let whole = format!("{v:.2}");
        let (left, right) = whole.split_at(whole.len() - 3);
        let mut out = String::new();
        for (i, c) in left.chars().enumerate() {
            if i > 0 && (left.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        return out + right;
    }
    let places = places(v);
    format!("{v:.places$}")
}

/// 10,000: money without its pence.
fn whole(v: f64) -> String {
    let v = v.round();
    if v < 1_000.0 {
        return format!("{v:.0}");
    }
    price(v).trim_end_matches(".00").into()
}

/// The decimals a price is written with.
fn places(v: f64) -> usize {
    if v >= 1_000.0 {
        2
    } else if v >= 20.0 {
        3
    } else if v >= 0.01 {
        5
    } else {
        // A coin at 0.00001234 keeps four figures.
        (3.0 - v.max(1e-12).log10().floor()).clamp(5.0, 15.0) as usize
    }
}

/// A distance, with the decimals of the price it is measured at.
fn distance(v: f64, at: f64) -> String {
    if v >= 1_000.0 {
        return price(v);
    }
    let places = places(at);
    format!("{v:.places$}")
}

fn candles(tf: &str) -> &'static str {
    match tf {
        "M1" => "1-minute",
        "M5" => "5-minute",
        "M30" => "30-minute",
        "H1" => "hourly",
        "H4" => "4-hour",
        "D1" => "daily",
        "W1" => "weekly",
        "MN1" => "monthly",
        _ => "15-minute",
    }
}

fn seconds(tf: &str) -> i64 {
    match tf {
        "M1" => 60,
        "M5" => 300,
        "M30" => 1_800,
        "H1" => 3_600,
        "H4" => 14_400,
        "D1" => 86_400,
        "W1" => WEEK,
        "MN1" => 31 * 86_400,
        _ => 900,
    }
}

/// Base, mid, and higher timeframe ladder resampled causally from the chart's own candles.
fn mtf_ladder(tf: &str) -> [(&'static str, i64); 3] {
    match tf {
        "M1" => [("M1", 60), ("M5", 300), ("M15", 900)],
        "M5" => [("M5", 300), ("M15", 900), ("H1", 3_600)],
        "M30" => [("M30", 1_800), ("H1", 3_600), ("H4", 14_400)],
        "H1" => [("H1", 3_600), ("H4", 14_400), ("D1", 86_400)],
        "H4" => [("H4", 14_400), ("D1", 86_400), ("W1", WEEK)],
        "D1" => [("D1", 86_400), ("W1", WEEK), ("MN1", 30 * 86_400)],
        "W1" => [("W1", WEEK), ("MN1", 30 * 86_400), ("MN1", 30 * 86_400)],
        "MN1" => [
            ("MN1", 30 * 86_400),
            ("MN1", 30 * 86_400),
            ("MN1", 30 * 86_400),
        ],
        _ => [("M15", 900), ("H1", 3_600), ("H4", 14_400)],
    }
}

fn bar_sane(b: &Bar) -> bool {
    [b.open, b.high, b.low, b.close]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
        && b.high >= b.low
}

/// Strictly causal OHLCV resampling into higher-timeframe buckets using only past/current bars.
fn resample_bars(bars: &[Bar], bucket_secs: i64) -> Vec<Bar> {
    if bucket_secs <= 0 {
        return Vec::new();
    }
    let mut out: Vec<Bar> = Vec::new();
    let mut last_bucket: Option<i64> = None;
    for b in bars.iter().filter(|b| bar_sane(b)) {
        let bucket = b.time.div_euclid(bucket_secs);
        if last_bucket == Some(bucket) {
            if let Some(cur) = out.last_mut() {
                cur.high = cur.high.max(b.high);
                cur.low = cur.low.min(b.low);
                cur.close = b.close;
                cur.volume += b.volume.max(0.0);
            }
        } else {
            last_bucket = Some(bucket);
            out.push(Bar {
                time: bucket * bucket_secs,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume.max(0.0),
            });
        }
    }
    out
}

fn snapshot_tf(timeframe: &'static str, bars: &[Bar]) -> Option<TfSnapshot> {
    let n = bars.len();
    if n < 3 {
        return None;
    }
    let period = n.min(20).max(3);
    let alpha = 2.0 / (period as f64 + 1.0);
    let mut emas = Vec::with_capacity(n);
    let mut ema = bars[0].close;
    for b in bars {
        ema += (b.close - ema) * alpha;
        emas.push(ema);
    }
    let atr_len = (n - 1).min(14);
    let atr = bars[n - atr_len..]
        .iter()
        .zip(&bars[n - atr_len - 1..])
        .map(|(b, prev)| {
            (b.high - b.low)
                .max((b.high - prev.close).abs())
                .max((b.low - prev.close).abs())
        })
        .sum::<f64>()
        / (atr_len as f64);
    if !atr.is_finite() || atr <= 0.0 {
        return None;
    }
    let (mut gains, mut losses) = (0.0_f64, 0.0_f64);
    for w in bars[n - atr_len - 1..].windows(2) {
        let d = w[1].close - w[0].close;
        if d > 0.0 {
            gains += d;
        } else {
            losses -= d;
        }
    }
    let rsi = if gains + losses <= 1e-12 {
        50.0
    } else {
        100.0 * gains / (gains + losses)
    };
    let last_close = bars[n - 1].close;
    let last_ema = emas[n - 1];
    let back = (n - 1).min(5);
    let slope = last_ema - emas[n - 1 - back];
    let win = &bars[n.saturating_sub(20)..];
    let high = win.iter().map(|b| b.high).fold(f64::MIN, f64::max);
    let low = win.iter().map(|b| b.low).fold(f64::MAX, f64::min);
    let bias = if n >= 5 {
        if last_close > last_ema && (slope > atr * 0.08 || rsi >= 54.0) {
            "up"
        } else if last_close < last_ema && (slope < -atr * 0.08 || rsi <= 46.0) {
            "down"
        } else {
            "flat"
        }
    } else {
        let net = last_close - bars[0].open;
        if net > atr * 0.35 && last_close >= last_ema {
            "up"
        } else if net < -atr * 0.35 && last_close <= last_ema {
            "down"
        } else {
            "flat"
        }
    };
    Some(TfSnapshot {
        timeframe,
        bias,
        ema: last_ema,
        rsi: (rsi * 10.0).round() / 10.0,
        high,
        low,
    })
}

fn build_mtf_estimate(bars: &[Bar], tf: &str, c: &Chart) -> MtfEstimate {
    let ladder = mtf_ladder(tf);
    let base_secs = ladder[0].1;
    let mut timeframes: Vec<TfSnapshot> = Vec::with_capacity(3);
    for (idx, (label, secs)) in ladder.into_iter().enumerate() {
        if idx > 0 && timeframes.iter().any(|t| t.timeframe == label) {
            continue;
        }
        let snap = if secs == base_secs {
            snapshot_tf(label, bars)
        } else {
            let resampled = resample_bars(bars, secs);
            snapshot_tf(label, &resampled)
        };
        if let Some(s) = snap {
            timeframes.push(s);
        }
    }
    let total = timeframes.len().max(1);
    let up_n = timeframes.iter().filter(|t| t.bias == "up").count();
    let down_n = timeframes.iter().filter(|t| t.bias == "down").count();
    let (bias, aligned_count) = if up_n > down_n && up_n * 2 >= total {
        ("BUY", up_n)
    } else if down_n > up_n && down_n * 2 >= total {
        ("SELL", down_n)
    } else {
        ("MIXED", up_n.max(down_n))
    };

    let p = c.price;
    let atr = c.usual;
    let stop_dist = (atr * 1.35).max(p * 1e-5);
    let htf_high = timeframes.last().map_or(c.high_60, |t| t.high.max(c.high));
    let htf_low = timeframes.last().map_or(c.low_60, |t| t.low.min(c.low));

    let (buy_entry, buy_kind, buy_aligned) = match bias {
        "BUY" => {
            let e = if p - c.average > atr * 0.5 {
                c.average.max(p - atr * 0.45)
            } else {
                p
            };
            (e, "with_trend", true)
        }
        "SELL" => {
            let e = if p - c.low <= atr * 0.75 {
                c.low.min(p)
            } else {
                c.average.max(p + atr * 0.35)
            };
            (e, "counter_trend", false)
        }
        _ => {
            let e = (c.low + (c.high - c.low) * 0.25).clamp(c.low, p);
            (e, "breakout", false)
        }
    };
    let buy_sl = (buy_entry - stop_dist).max(buy_entry * 0.01);
    let buy_risk = (buy_entry - buy_sl).max(buy_entry * 1e-6);
    let raw_buy_tp = buy_entry + buy_risk * 1.8;
    let buy_tp = if htf_high > buy_entry + buy_risk * 1.6 && htf_high <= buy_entry + buy_risk * 2.4
    {
        htf_high
    } else {
        raw_buy_tp
    };
    let buy_rr = ((buy_tp - buy_entry) / buy_risk * 10.0).round() / 10.0;

    let (sell_entry, sell_kind, sell_aligned) = match bias {
        "SELL" => {
            let e = if c.average - p > atr * 0.5 {
                c.average.min(p + atr * 0.45)
            } else {
                p
            };
            (e, "with_trend", true)
        }
        "BUY" => {
            let e = if c.high - p <= atr * 0.75 {
                c.high.max(p)
            } else {
                c.average.min(p - atr * 0.35)
            };
            (e, "counter_trend", false)
        }
        _ => {
            let e = (c.high - (c.high - c.low) * 0.25).clamp(p, c.high);
            (e, "breakout", false)
        }
    };
    let sell_sl = sell_entry + stop_dist;
    let sell_risk = (sell_sl - sell_entry).max(sell_entry * 1e-6);
    let raw_sell_tp = (sell_entry - sell_risk * 1.8).max(sell_entry * 0.01);
    let sell_tp =
        if htf_low < sell_entry - sell_risk * 1.6 && htf_low >= sell_entry - sell_risk * 2.4 {
            htf_low
        } else {
            raw_sell_tp
        };
    let sell_rr = ((sell_entry - sell_tp) / sell_risk * 10.0).round() / 10.0;

    MtfEstimate {
        timeframes,
        bias,
        aligned_count,
        total_timeframes: total,
        buy: SideEstimate {
            side: "BUY",
            entry: buy_entry,
            stop_loss: buy_sl,
            take_profit: buy_tp,
            rr: buy_rr,
            aligned: buy_aligned,
            kind: buy_kind,
        },
        sell: SideEstimate {
            side: "SELL",
            entry: sell_entry,
            stop_loss: sell_sl,
            take_profit: sell_tp,
            rr: sell_rr,
            aligned: sell_aligned,
            kind: sell_kind,
        },
    }
}

impl MtfEstimate {
    fn tf_tag(&self) -> String {
        let names = self
            .timeframes
            .iter()
            .map(|t| t.timeframe)
            .collect::<Vec<_>>()
            .join("/");
        let dirs = self
            .timeframes
            .iter()
            .map(|t| t.bias)
            .collect::<Vec<_>>()
            .join("/");
        let align = match self.bias {
            "BUY" => format!("Buy {}/{}", self.aligned_count, self.total_timeframes),
            "SELL" => format!("Sell {}/{}", self.aligned_count, self.total_timeframes),
            _ => "mixed".into(),
        };
        format!("MTF ({names}: {dirs}, {align})")
    }

    fn summary_text(&self, symbol: &str, spot: f64, plan_mode: bool) -> String {
        let tag = self.tf_tag();
        let buy_lbl = if plan_mode {
            if self.buy.kind == "counter_trend" {
                "Buy zone (counter)"
            } else {
                "Buy zone"
            }
        } else if self.buy.kind == "counter_trend" {
            "Buy est (counter)"
        } else {
            "Buy est"
        };
        let sell_lbl = if plan_mode {
            if self.sell.kind == "counter_trend" {
                "Sell zone (counter)"
            } else {
                "Sell zone"
            }
        } else if self.sell.kind == "counter_trend" {
            "Sell est (counter)"
        } else {
            "Sell est"
        };
        if plan_mode {
            format!(
                "{tag} for {symbol} at {}. {buy_lbl}: {}, SL {}, TP {} ({:.1}R). {sell_lbl}: {}, SL {}, TP {} ({:.1}R). Estimate only; verify stops.",
                price(spot),
                price(self.buy.entry),
                price(self.buy.stop_loss),
                price(self.buy.take_profit),
                self.buy.rr,
                price(self.sell.entry),
                price(self.sell.stop_loss),
                price(self.sell.take_profit),
                self.sell.rr,
            )
        } else {
            format!(
                "{symbol} {} — {tag}. {buy_lbl}: {}, SL {}, TP {} ({:.1}R). {sell_lbl}: {}, SL {}, TP {} ({:.1}R). Estimate only, not advice.",
                price(spot),
                price(self.buy.entry),
                price(self.buy.stop_loss),
                price(self.buy.take_profit),
                self.buy.rr,
                price(self.sell.entry),
                price(self.sell.stop_loss),
                price(self.sell.take_profit),
                self.sell.rr,
            )
        }
    }

    fn lines(&self, average: f64) -> Vec<Line> {
        let line = |id, at: f64, name: &str, color, dashed| Line {
            id,
            price: at,
            label: format!("{name} {}", price(at)),
            color,
            dashed,
        };
        vec![
            line("ai-buy-entry", self.buy.entry, "Buy est", "#3FBF7F", false),
            line(
                "ai-buy-tp",
                self.buy.take_profit,
                &format!("Buy TP ({:.1}R)", self.buy.rr),
                "#3FBF7F",
                true,
            ),
            line(
                "ai-sell-entry",
                self.sell.entry,
                "Sell est",
                "#EC635E",
                false,
            ),
            line(
                "ai-sell-tp",
                self.sell.take_profit,
                &format!("Sell TP ({:.1}R)", self.sell.rr),
                "#EC635E",
                true,
            ),
            line("ai-ema20", average, "20-candle average", "#D9A441", true),
        ]
    }
}

impl Chart {
    fn picture(&self, symbol: &str, tf: &str, live: bool) -> String {
        let place = (self.price - self.low) / (self.high - self.low).max(1e-12);
        let place = if place > 0.67 {
            "near the top"
        } else if place < 0.33 {
            "near the bottom"
        } else {
            "in the middle"
        };
        let is = if live { "is" } else { "was" };
        format!(
            "{symbol} {is} at {}, {} its 20-candle average of {}. Its last 20 {} candles ran from {} to {}, and it {is} {place} of that.",
            price(self.price),
            if self.price >= self.average {
                "above"
            } else {
                "below"
            },
            price(self.average),
            candles(tf),
            price(self.low),
            price(self.high),
        )
    }

    /// "moving up": where it has been.
    fn direction(&self) -> &'static str {
        let rise = self.average - self.average_before;
        if rise > self.usual * 0.25 && self.price > self.average {
            "moving up"
        } else if rise < -self.usual * 0.25 && self.price < self.average {
            "moving down"
        } else {
            "moving sideways"
        }
    }

    fn levels(&self) -> String {
        let far = |edge: f64, near: f64| (edge - near).abs() > self.usual * 0.25;
        let above = if far(self.high_60, self.high) {
            format!("{}, then {}", price(self.high), price(self.high_60))
        } else {
            price(self.high)
        };
        let below = if far(self.low_60, self.low) {
            format!("{}, then {}", price(self.low), price(self.low_60))
        } else {
            price(self.low)
        };
        format!("Above: {above}. Below: {below}. Those are recent highs and lows.")
    }

    fn lines(&self) -> Vec<Line> {
        let line = |id, at: f64, name: &str, color, dashed| Line {
            id,
            price: at,
            label: format!("{name} {}", price(at)),
            color,
            dashed,
        };
        let mut all = vec![
            line("ai-res-1", self.high, "20-candle high", "#EC635E", false),
            line(
                "ai-ema20",
                self.average,
                "20-candle average",
                "#D9A441",
                true,
            ),
            line("ai-sup-1", self.low, "20-candle low", "#3FBF7F", false),
        ];
        if (self.high_60 - self.high).abs() > self.usual * 0.25 {
            all.push(line(
                "ai-res-2",
                self.high_60,
                "60-candle high",
                "#EC635E",
                true,
            ));
        }
        if (self.low_60 - self.low).abs() > self.usual * 0.25 {
            all.push(line(
                "ai-sup-2",
                self.low_60,
                "60-candle low",
                "#3FBF7F",
                true,
            ));
        }
        all
    }
}

/// What a 1.0 move is worth on one lot at most brokers, in dollars. None where it depends on
/// another price.
fn usual_contract(symbol: &str) -> Option<f64> {
    match symbol {
        "XAUUSD" => Some(100.0),
        "XAGUSD" => Some(5_000.0),
        "BTCUSD" | "ETHUSD" => Some(1.0),
        "EURUSD" | "GBPUSD" | "AUDUSD" | "NZDUSD" => Some(100_000.0),
        _ => None,
    }
}

const EDGE: &str =
    "The edge of that range is not a safe place for a stop: price often reaches it and comes back.";
const SHOCK: &str = "On the first day of a shock it can go much further.";

fn range_for(q: &Question, hours: i64) -> Option<&PriceRange> {
    q.ranges
        .iter()
        .find(|r| r.hours == hours && same_market(&r.symbol, &q.symbol))
}

fn hours_from_now(hours: i64) -> String {
    if hours == 1 {
        "the next hour".into()
    } else {
        format!("the next {hours} hours")
    }
}

/// "How far could gold move today?"
fn how_far(q: &Question, p: &str, c: Option<&Chart>) -> String {
    let asked = if has(
        p,
        &[
            "4 hours",
            "four hours",
            "few hours",
            "this afternoon",
            "this morning",
            "this evening",
        ],
    ) {
        4
    } else if has(p, &["hour", "1 hour", "one hour", "soon"]) {
        1
    } else {
        24
    };
    let Some(r) = range_for(q, asked) else {
        let why = q
            .missing
            .iter()
            .find(|m| m.hours == asked)
            .map_or(price_range::NOT_HERE, |m| m.why.as_str());
        let usual = c.map_or_else(String::new, |c| {
            format!(" A usual {} candle on {} moves about {}. That says nothing about how far it can go.", candles(&q.timeframe), q.symbol, distance(c.usual, c.price))
        });
        return format!("{why}{usual}");
    };
    format!(
        "Over {} the market is open, {} is likely to end within {} of {}, about half the time, and within {} nineteen times in twenty. It can go further on the way. {SHOCK}",
        hours_from_now(asked),
        q.symbol,
        distance(r.half_50, r.price),
        price(r.price),
        distance(r.half_95, r.price)
    )
}

/// How far away the stop is: as the question says it, or that of the open trade here.
fn stop_of(q: &Question, c: Option<&Chart>) -> Option<f64> {
    if let Some(said) = said_distance(&q.prompt, &q.symbol) {
        return Some(said);
    }
    let t = q
        .trades
        .as_ref()?
        .iter()
        .find(|t| same_market(&t.symbol, &q.symbol) && t.sl > 0.0)?;
    Some((c?.price - t.sl).abs()).filter(|d| *d > 0.0)
}

/// "a stop 10 away", "a 25 pip stop". None for a price, a share or a time.
fn said_distance(prompt: &str, symbol: &str) -> Option<f64> {
    let p = prompt.to_lowercase();
    if !p.contains("stop") {
        return None;
    }
    let all: Vec<&str> = p.split_whitespace().collect();
    let pip = match price_range::kind(symbol) {
        Some("fx") if symbol.to_uppercase().contains("JPY") => 0.01,
        Some("fx") => 0.0001,
        Some("metal") if symbol.to_uppercase().starts_with("XAU") => 0.1,
        _ => {
            return all
                .iter()
                .enumerate()
                .find_map(|(i, w)| plain(w, all.get(i + 1), None));
        }
    };
    all.iter()
        .enumerate()
        .find_map(|(i, w)| plain(w, all.get(i + 1), Some(pip)))
}

fn plain(word: &str, next: Option<&&str>, pip: Option<f64>) -> Option<f64> {
    let digits = word
        .trim_start_matches(['$', '£', '€'])
        .trim_end_matches(['?', ',', '.', '!']);
    let (number, joined) = digits.split_at(
        digits
            .find(|c: char| c.is_alphabetic())
            .unwrap_or(digits.len()),
    );
    let v: f64 = number
        .replace(',', "")
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v > 0.0)?;
    let unit = if joined.is_empty() {
        next.copied()
            .unwrap_or_default()
            .trim_end_matches(['?', ',', '.'])
    } else {
        joined
    };
    match unit {
        "pip" | "pips" => pip.map(|one| v * one),
        "away" | "point" | "points" | "dollar" | "dollars" | "stop" => Some(v),
        _ => None,
    }
}

/// "Is my stop too close?" in facts. The person decides.
fn my_stop(q: &Question, c: Option<&Chart>) -> String {
    let Some(stop) = stop_of(q, c) else {
        return "I can't see a stop on this market. Ask with how far away it is, like “is a stop 10 away too close”.".into();
    };
    let Some(c) = c else {
        return format!(
            "I don't have enough {} price history for {} to compare it with.",
            candles(&q.timeframe),
            q.symbol
        );
    };
    let near = range_for(q, 1).or_else(|| range_for(q, 4));
    let (Some(near), Some(day)) = (near, range_for(q, 24)) else {
        return format!(
            "Your stop is {} away. A usual {} candle on {} moves about {}, so that is {:.1} usual candles. Whether that is enough is for your plan to say. {SHOCK}",
            distance(stop, c.price),
            candles(&q.timeframe),
            q.symbol,
            distance(c.usual, c.price),
            stop / c.usual
        );
    };
    let where_ = if stop < near.half_50 {
        "inside both"
    } else if stop < day.half_50 {
        "between the two"
    } else {
        "outside both"
    };
    format!(
        "Your stop is {} away. After {} price usually ends within {} of here, and after 24 hours within {}, so it is {where_}. {} {SHOCK} Your plan decides.",
        distance(stop, c.price),
        price_range::hours_words(near.hours),
        distance(near.half_50, near.price),
        distance(day.half_50, day.price),
        EDGE.replace("that range", "a range")
    )
}

fn for_scale(q: &Question) -> String {
    range_for(q, 4)
        .or_else(|| range_for(q, 24))
        .map_or_else(String::new, |r| {
            format!(
                " For scale, after {} price usually ends within {} of here.",
                price_range::hours_words(r.hours),
                distance(r.half_50, r.price)
            )
        })
}

/// Money in the account's own currency: $2.50, or 2.50 GBP.
fn in_words(q: &Question, v: f64, round: bool) -> String {
    let v = if round { whole(v) } else { format!("{v:.2}") };
    match q
        .currency
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != "USD")
    {
        None => format!("${v}"),
        Some(c) if c.chars().all(char::is_alphabetic) => format!("{v} {c}"),
        Some(sign) => format!("{sign}{v}"),
    }
}

fn size(q: &Question, c: Option<&Chart>) -> String {
    let pct = q.risk_pct.filter(|p| p.is_finite() && *p > 0.0);
    let equity = q.equity.filter(|e| e.is_finite() && *e > 0.0);
    let ticket =
        "On the order ticket, choose Risk %, type yours and add your stop: it works out the lots.";
    // A share or an account nobody gave would be a size nobody chose.
    let (Some(pct), Some(equity)) = (pct, equity) else {
        let missing = match (pct, equity) {
            (None, Some(e)) => format!("I don't know how much you risk on one trade. Each 1% of your {} account is {}.", in_words(q, e, true), in_words(q, e / 100.0, false)),
            (Some(p), None) => format!("I can't see your account from here. At {p:.2}%, the risk is your account divided by {:.0}.", 100.0 / p),
            _ => "I don't know how much you risk on one trade, and I can't see your account from here.".into(),
        };
        return format!("{missing} {ticket}{}", for_scale(q));
    };
    let risk = equity * pct / 100.0;
    let start = format!(
        "Risk at most {} on one trade: that is {pct:.2}% of your {} account.",
        in_words(q, risk, false),
        in_words(q, equity, true)
    );
    // Only the person's own stop: one we made up would be a stop we chose.
    // One lot's worth is known in dollars only, so it is compared with a dollar account only.
    let contract = usual_contract(&q.symbol).filter(|_| {
        q.currency
            .as_deref()
            .is_none_or(|c| matches!(c.trim(), "" | "$" | "USD"))
    });
    let fits = match (stop_of(q, c), contract) {
        (Some(stop), Some(contract)) => {
            let away = distance(stop, c.map_or(stop, |c| c.price));
            if risk / (stop * contract) >= 0.01 {
                format!("With your stop {away} away, about {:.2} lots fits at most brokers.", (risk / (stop * contract) * 100.0).floor() / 100.0)
            } else {
                format!("With your stop {away} away, even 0.01 lots risks ${:.2} at most brokers, so this trade is too big for the account.", stop * contract * 0.01)
            }
        }
        (Some(_), None) => "Lots are that money divided by your stop distance and by what one lot gains when price moves by 1.".into(),
        (None, _) => "Lots are that money divided by your stop distance and by what one lot gains when price moves by 1. Tell me the distance, like “what size with a stop 10 away”.".into(),
    };
    let scale = for_scale(q);
    format!("{start} {fits}{scale} {SIZE_NOTE}")
}

/// Whether it is the hour when currency spreads often jump, and what to say about it. None where that does not happen.
fn roll(q: &Question) -> Option<(bool, String)> {
    crate::stop_warning::roll_words(&q.symbol, q.now?, q.utc_offset_mins)
}

fn wide_spread(q: &Question) -> String {
    let usual = "Spreads widen when few people are trading: around big news, and when a market opens or shuts.";
    match roll(q) {
        Some((true, words)) => {
            format!("{words} That is now. A close stop can be hit by the spread alone.")
        }
        Some((false, words)) => format!("{usual} {words} I can't see from here which it is."),
        None => format!("{usual} I can't see from here which it is."),
    }
}

/// Never yes: only what is known to make a time worse.
fn good_time(q: &Question) -> String {
    let news = q
        .news
        .as_deref()
        .unwrap_or("I haven't checked the news calendar here, so look at it first.");
    let start =
        "I can't say that a time is good: none of our models has proven that it makes money.";
    match roll(q) {
        Some((true, words)) => format!("{start} One thing against it: {words} That is now. {news}"),
        Some((false, words)) => format!("{start} One time to know: {words} {news}"),
        None => format!("{start} {news}"),
    }
}

/// Whether two names are the same market: brokers add endings, as in XAUUSD.r.
fn same_market(a: &str, b: &str) -> bool {
    let plain = |s: &str| {
        s.to_uppercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && !b.is_empty() && (a.starts_with(&b) || b.starts_with(&a))
}

/// The person's own trade on this market, in facts. What to do with it stays theirs.
fn my_trade(q: &Question, c: Option<&Chart>, old: Option<&Old>, deciding: bool) -> String {
    let Some(trades) = q.trades.as_ref() else {
        return "I can't see your trades from here. They are on the Trades tab, with what each one makes or loses at its stop and target.".into();
    };
    let here: Vec<&OpenTrade> = trades
        .iter()
        .filter(|t| same_market(&t.symbol, &q.symbol))
        .collect();
    let Some(t) = here.first() else {
        return match trades.len() {
            0 => "You have no open trades.".into(),
            n => format!(
                "You have no open trade on {}. You have {n} on other markets: open one of those charts and ask again.",
                q.symbol
            ),
        };
    };
    let money = |v: f64| {
        let sign = q
            .currency
            .as_deref()
            .filter(|c| !c.is_empty())
            .unwrap_or("$");
        // -$0.38, or -0.38 USD.
        if sign.chars().all(char::is_alphabetic) {
            format!("{v:.2} {sign}")
        } else {
            format!("{}{sign}{:.2}", if v < 0.0 { "-" } else { "" }, v.abs())
        }
    };
    let buy = !t.side.eq_ignore_ascii_case("sell");
    let way = if buy { 1.0 } else { -1.0 };
    let name = if buy { "buy" } else { "sell" };
    let is = if old.is_some() { "was" } else { "is" };
    let mut a = old.map_or_else(String::new, |o| format!("{} ", o.note));
    a.push_str(&if here.len() > 1 {
        format!(
            "You have {} trades on {}, together {}. The first is a {name} from {}, {} {}.",
            here.len(),
            q.symbol,
            money(here.iter().map(|t| t.net()).sum()),
            price(t.price_open),
            if old.is_some() { "then" } else { "now" },
            money(t.net())
        )
    } else {
        format!(
            "Your {name} on {} from {} {is} at {}.",
            q.symbol,
            price(t.price_open),
            money(t.net())
        )
    });
    let now = c.map(|c| c.price);
    let risk = (t.price_open - t.sl) * way;
    if t.sl <= 0.0 {
        a.push_str(" It has no stop, so I can't say how much is at risk.");
    } else if risk > 0.0 {
        if let Some(now) = now {
            let r = (now - t.price_open) * way / risk;
            let so_far = if r.abs() < 0.05 {
                format!("Price {is} about where you opened it.")
            } else {
                format!(
                    "That {is} {} {:.1} times what it risked.",
                    if r < 0.0 { "down" } else { "up" },
                    r.abs()
                )
            };
            a.push_str(&format!(
                " {so_far} The stop {is} {} away.",
                distance((now - t.sl).abs(), now)
            ));
        }
    } else {
        a.push_str(" Its stop is past your entry, so it should close with a gain there.");
    }
    if let (Some(now), true) = (now, t.tp > 0.0) {
        a.push_str(&format!(
            " The target {is} {} away.",
            distance((t.tp - now).abs(), now)
        ));
    }
    if deciding {
        if old.is_some_and(|o| o.closed) {
            a.push_str(" You can't close it until the market opens.");
        }
        a.push_str(" I don't know your own rules or why you opened it, so go by your plan. If the reason is gone, closing is fair. The decision is yours.");
    }
    a
}

/// How many losses the question itself says, "three in a row".
fn said_losses(p: &str) -> u32 {
    const NUMBERS: [&str; 11] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    p.split_whitespace()
        .find_map(|w| {
            NUMBERS
                .iter()
                .position(|n| *n == w)
                .map(|n| n as u32)
                .or_else(|| w.parse().ok().filter(|n| *n <= 50))
        })
        .unwrap_or(0)
}

/// After a losing run: the person's own limits first, then what helps.
fn after_losses(q: &Question, p: &str) -> String {
    let limits = q.limits.clone().unwrap_or_default();
    let (most, run) = (
        limits.max_losses_in_a_row,
        limits.losses_in_a_row.max(said_losses(p)),
    );
    let day = limits.max_daily_loss_pct > 0.0 && limits.daily_loss_pct >= limits.max_daily_loss_pct;
    let first = if day {
        format!(
            "Start with your own limits: you have lost {:.1}% today and your limit is {:.1}%. Stop for today.",
            limits.daily_loss_pct, limits.max_daily_loss_pct
        )
    } else if most > 0 && run >= most {
        format!(
            "Start with your own limits: {most} losses in a row is where you said you would stop. Stop for today."
        )
    } else if most > 0 {
        format!(
            "Start with your own limits: you stop at {most} losses in a row, and this is {run}."
        )
    } else if limits.max_daily_loss_pct > 0.0 {
        format!(
            "Start with your own limits: you stop when a day is {:.1}% down, and today is {:.1}% down.",
            limits.max_daily_loss_pct,
            limits.daily_loss_pct.max(0.0)
        )
    } else {
        "Start with your own limits: if you set a number of losses or a daily loss, and you have reached it, stop for today.".into()
    };
    format!(
        "{first} Don't try to win it back with a bigger trade. Take a break, then check whether you followed your plan. If you did, runs like this happen. If you didn't, that is what to fix."
    )
}

/// Speech gets common words wrong. Only whole phrases that make no sense in a trading
/// question are put right.
const MISHEARD: [(&str, &str); 34] = [
    ("how fur", "how far"),
    ("how for could", "how far could"),
    ("how far good", "how far could"),
    ("could cold move", "could gold move"),
    ("stop to close", "stop too close"),
    ("stop two close", "stop too close"),
    ("stop too clothes", "stop too close"),
    ("stop to tight", "stop too tight"),
    ("stops too close", "stop too close"),
    ("away to close", "away too close"),
    ("sport and resistance", "support and resistance"),
    ("sports and resistance", "support and resistance"),
    ("support in resistance", "support and resistance"),
    ("support an resistance", "support and resistance"),
    ("support and resistant", "support and resistance"),
    ("support and residents", "support and resistance"),
    ("stop lost", "stop loss"),
    ("stop los", "stop loss"),
    ("stop laws", "stop loss"),
    ("lock size", "lot size"),
    ("lots eyes", "lot size"),
    ("lot sighs", "lot size"),
    ("lot sides", "lot size"),
    ("what sighs", "what size"),
    ("should i by", "should i buy"),
    ("should i bye", "should i buy"),
    ("should i cell", "should i sell"),
    ("should i sail", "should i sell"),
    ("the trent", "the trend"),
    ("the trends", "the trend"),
    ("the prize", "the price"),
    ("the prices", "the price"),
    ("clothes my", "close my"),
    ("i closed my trade", "i close my trade"),
];

fn put_right(p: String) -> String {
    MISHEARD.iter().fold(p, |p, (heard, meant)| {
        p.replace(&format!(" {heard} "), &format!(" {meant} "))
    })
}

/// The words of the question, each with a space on both sides.
fn words(text: &str) -> String {
    let clean: String = text
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '&' || c == '/' {
                c
            } else if c == '\'' || c == '’' {
                '\u{0}'
            } else {
                ' '
            }
        })
        .filter(|c| *c != '\u{0}')
        .collect();
    format!(
        " {} ",
        clean.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

const MEANINGS: [(&[&str], &str); 17] = [
    (
        &["stop loss", "stop losses"],
        "A stop loss closes your trade at a price you choose, so one bad trade costs an amount you accepted. In a fast market it can fill at a worse price than you set.",
    ),
    (
        &["take profit"],
        "A take profit closes your trade when price reaches your target. It means you don't have to watch, and it also caps what the trade can make.",
    ),
    (
        &["spread", "spreads"],
        "The spread is the gap between the buying and selling price. You pay it on every trade, so it matters most on short trades with close stops, and it widens around news and late at night.",
    ),
    (
        &["leverage"],
        "Leverage lets a small deposit hold a large position. It does not change what a price move is worth on a given size, but it lets you take a size that is too big. Choose the size from your stop, not from the leverage.",
    ),
    (
        &["margin", "margin call"],
        "Margin is the part of your money the broker sets aside while a trade is open. If losses eat into it, the broker can close your trades for you: that is a margin call.",
    ),
    (
        &["lot", "lots"],
        "A lot is the unit you trade in. One lot is usually 100,000 of a currency or 100 ounces of gold. Most brokers let you trade 0.01 of one.",
    ),
    (
        &["pip", "pips"],
        "A pip is a small standard step in a currency's price: 0.0001 for most pairs and 0.01 for yen pairs. Brokers often quote one digit more, called a point.",
    ),
    (
        &["support", "resistance", "support and resistance"],
        "Support is a price where falls have stopped before, and resistance is one where rises have stopped. They are places to watch, not walls: price goes through them often.",
    ),
    (
        &["atr"],
        "ATR is how far a candle usually moves, averaged over the last 14. It helps you put a stop outside normal movement.",
    ),
    (
        &["ema", "moving average"],
        "A moving average is the average price of the last few candles. It shows which way price has been going. It always lags, so it says nothing certain about what comes next.",
    ),
    (
        &["risk reward", "risk to reward", "r r", "rr"],
        "Risk to reward compares what you could lose with what you could make. At 1 to 2 you can be wrong more often than right and still come out ahead, but only if the target is really reached often enough.",
    ),
    (
        &["drawdown"],
        "Drawdown is how far an account has fallen from its highest point. The deeper it is, the harder the way back: a 50% fall needs a 100% gain.",
    ),
    (
        &["breakout", "break out"],
        "A breakout is price leaving a range it had stayed in. Many fail and come straight back, so traders often wait for a candle to close outside first.",
    ),
    (
        &["scalping", "scalp"],
        "Scalping is taking very short trades for small moves. The spread takes a large share of each one, which makes it one of the hardest ways to come out ahead.",
    ),
    (
        &["swing trading"],
        "Swing trading holds a trade for days. The spread matters less, but you pay overnight fees and can wake up to a gap.",
    ),
    (
        &["hedge", "hedging"],
        "Hedging is holding a second trade that gains when the first loses. It freezes the result while you pay the spread twice, so closing the trade is usually simpler.",
    ),
    (
        &["slippage"],
        "Slippage is getting a different price from the one you asked for, mostly in fast markets or around news.",
    ),
];

const TOPIC_HELP: &str = "I can describe a market, mark its levels, work out a trade size from your stop, explain a term, or help after a losing run. Try \"What is gold doing?\", \"Mark support and resistance\" or \"What size fits a $500 account?\"";

fn has(p: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| p.contains(&format!(" {k} ")))
}

const NEWS_WORDS: [&str; 24] = [
    "fed",
    "cpi",
    "eps",
    "fomc",
    "guidance",
    "tariff",
    "tariffs",
    "yield",
    "yields",
    "inflation",
    "rate",
    "rates",
    "cfo",
    "earnings",
    "gdp",
    "payroll",
    "payrolls",
    "nfp",
    "sec",
    "news",
    "calendar",
    "event",
    "events",
    "release",
];

/// The same questions get the same names on every app (Android: `classifyPromptIntent`).
/// Whole words only: "plot" is not "lot", and "market" is not "mark".
fn intent(p: &str) -> &'static str {
    let has_trade_word = has(
        p,
        &[
            "trade",
            "trading",
            "buy",
            "sell",
            "long",
            "short",
            "chart",
            "market",
            "markets",
            "trend",
            "trending",
            "price",
            "setup",
            "setups",
            "signal",
            "signals",
            "entry",
            "entries",
            "stop",
            "target",
            "level",
            "levels",
            "support",
            "resistance",
            "lot",
            "lots",
            "size",
            "risk",
            "timeframe",
            "timeframes",
            "mtf",
            "estimate",
            "estimates",
            "suggest",
            "suggestion",
            "suggestions",
            "open",
            "plan",
            "bias",
            "breakout",
            "scalp",
        ],
    );
    if p.trim().is_empty()
        || (!has_trade_word
            && has(
                p,
                &[
                    "how are you",
                    "who are you",
                    "are you ok",
                    "are you okay",
                    "are you there",
                    "are you",
                ],
            ))
    {
        return "unclear";
    }
    if has(p, &["clear", "remove", "delete", "erase", "hide", "wipe"])
        && has(
            p,
            &[
                "line",
                "lines",
                "drawing",
                "drawings",
                "level",
                "levels",
                "zone",
                "zones",
                "ai",
                "clear chart",
                "clear the chart",
                "clear my chart",
            ],
        )
    {
        return "clear_drawings";
    }
    if has(
        p,
        &[
            "support",
            "supports",
            "resistance",
            "resistances",
            "s&r",
            "s/r",
            "supply",
            "demand",
            "fvg",
            "fvgs",
            "key zone",
            "key zones",
            "key level",
            "key levels",
            "swing high",
            "swing highs",
            "swing low",
            "swing lows",
        ],
    ) {
        return "support_resistance";
    }
    // "Mark the levels" is not about an entry.
    if has(p, &["draw", "mark", "plot", "show"])
        && has(p, &["level", "levels", "zones", "highs and lows"])
        && !has(
            p,
            &[
                "entry",
                "stop loss",
                "take profit",
                "sl",
                "tp",
                "trade",
                "buy",
                "sell",
            ],
        )
    {
        return "support_resistance";
    }
    if has(p, &["draw", "mark", "plot", "put a line", "add a line"]) {
        return "draw_entry";
    }
    if has(p, &["price", "quote", "how much is"])
        && !has(p, &["why", "will", "go", "going", "target"])
        && (has(
            p,
            &[
                "what",
                "whats",
                "current",
                "now",
                "latest",
                "tell",
                "how much is",
            ],
        ) || p.split_whitespace().count() <= 3)
    {
        return "price";
    }
    if has(
        p,
        &[
            "lot",
            "lots",
            "size",
            "sizing",
            "margin",
            "leverage",
            "how much",
            "risk per trade",
            "tilt",
        ],
    ) {
        return "sizing_risk";
    }
    if has(
        p,
        &[
            "my trade",
            "my trades",
            "my position",
            "my positions",
            "my order",
            "my orders",
            "my profit",
            "my loss",
            "my account",
            "my balance",
            "open trades",
            "open positions",
        ],
    ) {
        return "my_trades";
    }
    if has(
        p,
        &[
            "go into",
            "go in",
            "get in",
            "where should i enter",
            "where to enter",
            "where do i enter",
            "entry",
            "entries",
            "trigger",
            "triggers",
            "stop loss",
            "take profit",
            "sl",
            "tp",
            "trade plan",
            "level",
            "levels",
        ],
    ) {
        return "draw_entry";
    }
    if let Some((_, after)) = p.split_once(" where ") {
        if after
            .split(' ')
            .any(|w| matches!(w, "enter" | "buy" | "sell" | "trade"))
        {
            return "draw_entry";
        }
    }
    if has(
        p,
        &[
            "trend",
            "trending",
            "bullish",
            "bearish",
            "momentum",
            "direction",
            "up or down",
            "going up",
            "going down",
            "ranging",
            "sideways",
        ],
    ) {
        return "trend";
    }
    if has(
        p,
        &[
            "why",
            "wait",
            "signal",
            "signals",
            "buy",
            "sell",
            "long",
            "short",
            "bias",
            "market",
            "markets",
            "looking",
            "look",
            "looks",
            "outlook",
            "setup",
            "setups",
            "trade",
            "trading",
            "think",
            "thinking",
            "view",
            "analysis",
            "analyse",
            "analyze",
            "chart",
            "breakout",
            "break",
            "forecast",
            "predict",
            "move",
            "moving",
            "happening",
            "going on",
            "doing",
            "heading",
            "should i",
            "how is",
            "hows",
            "what about",
            "price",
            "up",
            "down",
            "scalp",
            "estimate",
            "estimates",
            "suggest",
            "suggestion",
            "suggestions",
            "next trade",
            "market open",
            "mtf",
            "timeframe",
            "timeframes",
            "multi timeframe",
            "multiple timeframe",
            "multiple timeframes",
        ],
    ) || has(p, &NEWS_WORDS)
    {
        return "why_signal";
    }
    // Never a guess: stray words from a microphone used to come back as a trade call.
    "unclear"
}

/// General help that needs no market, or an answer closer to what was asked.
fn topic(p: &str, intent: &'static str) -> &'static str {
    if intent == "clear_drawings" || p.trim().is_empty() {
        return intent;
    }
    if has(
        p,
        &[
            "what is a",
            "what is an",
            "what is",
            "whats",
            "whats a",
            "what does",
            "what are",
            "explain",
            "meaning",
            "mean",
        ],
    ) && MEANINGS.iter().any(|(keys, _)| has(p, keys))
        && !has(p, &["my", "on this", "here", "now"])
    {
        return "meaning";
    }
    if has(
        p,
        &[
            "revenge",
            "tilt",
            "i lost",
            "ive lost",
            "losing",
            "losing streak",
            "losses in a row",
            "in a row",
            "win it back",
            "make it back",
            "blew",
        ],
    ) {
        return "losses";
    }
    if has(p, &["spread", "spreads"])
        && has(
            p,
            &[
                "why", "wide", "wider", "widen", "widened", "widening", "so big", "so high",
                "huge", "jump", "jumped",
            ],
        )
    {
        return "spread";
    }
    if has(
        p,
        &[
            "good time",
            "bad time",
            "best time",
            "right time",
            "when should i trade",
            "when to trade",
        ],
    ) {
        return "timing";
    }
    if has(p, &["stop", "stops", "stop loss", "sl"])
        && has(
            p,
            &[
                "too close",
                "too tight",
                "too near",
                "too far",
                "too wide",
                "close enough",
                "far enough",
                "wide enough",
                "tight",
                "safe",
            ],
        )
    {
        return "my_stop";
    }
    if has(
        p,
        &[
            "how far",
            "how much could",
            "how much can",
            "how much will",
            "how much might",
            "how big",
            "expected",
            "likely",
            "range",
            "how volatile",
        ],
    ) && has(
        p,
        &[
            "move", "moves", "moved", "go", "travel", "swing", "drop", "fall", "rise", "climb",
            "range", "volatile",
        ],
    ) && !has(p, &["stop", "stops", "my trade", "draw", "mark", "plot"])
    {
        return "range";
    }
    if has(
        p,
        &[
            "model",
            "models",
            "strategy",
            "strategies",
            "win rate",
            "accurate",
            "accuracy",
            "track record",
            "trust you",
            "proven",
            "performing",
        ],
    ) && !has(
        p,
        &[
            "my strategy",
            "a strategy",
            "teach",
            "code",
            "pine",
            "write",
            "test",
        ],
    ) {
        return "models";
    }
    if has(
        p,
        &[
            "teach",
            "pine",
            "a strategy",
            "my strategy",
            "backtest",
            "learn to",
            "how do i trade",
            "how to trade",
        ],
    ) {
        return "learn";
    }
    if has(
        p,
        &[
            "close",
            "hold",
            "exit",
            "move my stop",
            "breakeven",
            "get out",
        ],
    ) && has(
        p,
        &[
            "my trade",
            "my trades",
            "my position",
            "my positions",
            "it",
            "should i",
            "move my stop",
        ],
    ) {
        return "open_trade";
    }
    if matches!(intent, "unclear" | "why_signal") && has(p, &["risk"]) {
        return "sizing_risk";
    }
    if matches!(intent, "unclear" | "why_signal" | "draw_entry")
        && has(
            p,
            &[
                "stop",
                "stops",
                "stop loss",
                "sl",
                "tp",
                "take profit",
                "target",
                "targets",
            ],
        )
        && !has(
            p,
            &[
                "entry",
                "entries",
                "buy",
                "sell",
                "setup",
                "estimate",
                "plan",
                "next trade",
            ],
        )
    {
        return "stop";
    }
    if intent == "why_signal" && has(p, &NEWS_WORDS) {
        return "news";
    }
    if intent == "draw_entry"
        || (intent == "why_signal"
            && has(
                p,
                &[
                    "buy",
                    "sell",
                    "long",
                    "short",
                    "trade",
                    "scalp",
                    "setup",
                    "setups",
                    "signal",
                    "signals",
                    "wait",
                    "bias",
                    "estimate",
                    "estimates",
                    "suggest",
                    "suggestion",
                    "suggestions",
                    "next trade",
                    "market open",
                    "mtf",
                    "timeframe",
                    "timeframes",
                    "multi timeframe",
                    "multiple timeframe",
                    "multiple timeframes",
                    "idea",
                    "ideas",
                    "plan",
                ],
            ))
    {
        return "direction";
    }
    intent
}

/// What the Android app calls it too, for the answers it gives itself.
fn unclear(prompt: &str) -> String {
    let said = prompt.trim();
    let start = if said.is_empty() {
        "I didn't hear a question.".to_string()
    } else {
        format!(
            "I can't answer “{}”.",
            said.chars().take(80).collect::<String>()
        )
    };
    format!(
        "{start} Try “what's the trend”, “what's the price”, “mark support and resistance” or “what size should I trade”."
    )
}

pub fn answer(q: &Question, bars: &[Bar]) -> Reply {
    let (kept, out) = price_range::in_step(q.ranges.clone());
    let mut q = q.clone();
    q.ranges = kept;
    q.missing
        .extend(out.into_iter().map(|(hours, why)| NoRange { hours, why }));
    let q = &q;
    let p = put_right(words(&q.prompt));
    let intent = intent(&p);
    let topic = topic(&p, intent);
    let topic = if q.symbol.is_empty()
        && matches!(
            topic,
            "why_signal"
                | "direction"
                | "support_resistance"
                | "stop"
                | "open_trade"
                | "price"
                | "trend"
                | "range"
                | "my_stop"
        ) {
        "help"
    } else {
        topic
    };
    let intent = match topic {
        "meaning" | "losses" | "models" | "learn" | "help" | "news" | "range" | "my_stop"
        | "spread" | "timing" => "info",
        "open_trade" => "my_trades",
        "stop" => "draw_entry",
        "sizing_risk" => "sizing_risk",
        _ => intent,
    };
    let c = chart(bars);
    let c = c.as_ref();
    let mtf = c.map(|c| build_mtf_estimate(bars, &q.timeframe, c));
    let (sym, tf) = (q.symbol.as_str(), q.timeframe.as_str());
    let none = || {
        format!(
            "I don't have enough {} price history for {sym} to describe it.",
            candles(tf)
        )
    };
    let asks_to_draw = ["draw", "mark", "plot"]
        .iter()
        .any(|k| p.contains(&format!(" {k} ")));
    let asks_estimate_lines = asks_to_draw
        || intent == "draw_entry"
        || has(
            &p,
            &[
                "chart",
                "estimate",
                "estimates",
                "setup",
                "setups",
                "plan",
                "next trade",
                "market open",
                "buy and sell",
            ],
        );

    let old = old(q, bars);
    let old = old.as_ref();
    let live = old.is_none();

    let body = match topic {
        "unclear" => unclear(&q.prompt),
        "clear_drawings" => format!("Cleared all AI lines from your {sym} {tf} chart."),
        "my_trades" => my_trade(q, c, old, false),
        "price" => match c {
            Some(c) => format!("{sym} was {} on the newest {tf} candle.", price(c.price)),
            None => format!("I have no {sym} prices yet."),
        },
        "trend" => match (c, mtf.as_ref()) {
            (Some(c), Some(m)) => {
                let pct = (c.price - c.from) / c.from * 100.0;
                let is = if live { "is" } else { "was" };
                let moved = if (c.price - c.from).abs() < c.usual * 0.5 {
                    format!("{} barely moved", if live { "has" } else { "had" })
                } else if pct > 0.0 {
                    format!("{is} up {pct:.2}%")
                } else {
                    format!("{is} down {:.2}%", -pct)
                };
                format!(
                    "{sym} {moved} over the last 20 {tf} candles. At {} it {is} {} its 20-candle average of {}. {}.",
                    price(c.price),
                    if c.price >= c.average { "above" } else { "below" },
                    price(c.average),
                    m.tf_tag(),
                )
            }
            _ => format!("I don't have enough {sym} candles yet to say."),
        },
        "meaning" => MEANINGS
            .iter()
            // The longest name wins: "stop loss" before "stop".
            .filter_map(|(keys, says)| {
                let k = keys.iter().filter(|k| p.contains(&format!(" {k} "))).map(|k| k.len()).max()?;
                Some((k, *says))
            })
            .max_by_key(|(k, _)| *k)
            .map_or_else(String::new, |(_, says)| says.to_string()),
        "losses" => after_losses(q, &p),
        "models" => "None of our models or rules has proven that it makes money, so none gives buy or sell calls. On ten years of prices at double the usual spread, all seven rules lost and no market model was clearly ahead. The past calls stay on the AI's record. Strategies you choose or write yourself are not affected.".into(),
        "learn" => "Write the idea as exact rules: when to enter, where the stop goes, when to get out. Build it on the Strategies page and test it on prices you didn't use when writing it, at double the usual spread. Don't trust fewer than 50 trades, and try it on a paper account first.".into(),
        "sizing_risk" => size(q, c),
        "open_trade" => my_trade(q, c, old, true),
        "range" => how_far(q, &p, c),
        "my_stop" => my_stop(q, c),
        "stop" => match c {
            Some(c) => format!(
                "Put it where your plan says you are wrong: I don't pick one.{} {}A usual {} candle on {sym} moves about {}. Its 20-candle low is {} and its high is {}.",
                for_scale(q),
                if q.ranges.is_empty() { String::new() } else { format!("{EDGE} {SHOCK} ") },
                candles(tf), distance(c.usual, c.price), price(c.low), price(c.high)
            ),
            None => none(),
        },
        "support_resistance" => c.map_or_else(none, |c| {
            format!("{sym} on {} candles, price {}. {}", candles(tf), price(c.price), c.levels())
        }),
        "news" => format!(
            "{} Around a big release the spread widens and stops can fill far from their price, so many traders stay out until it settles.",
            q.news.as_deref().unwrap_or("I haven't checked the news calendar here, so look at it before you trade."),
        ),
        "spread" => wide_spread(q),
        "timing" => good_time(q),
        "direction" if intent == "draw_entry" => match (c, mtf.as_ref()) {
            (Some(c), Some(m)) => m.summary_text(sym, c.price, true),
            _ => none(),
        },
        "direction" => match (c, mtf.as_ref()) {
            (Some(c), Some(m)) => m.summary_text(sym, c.price, false),
            _ => none(),
        },
        "help" => TOPIC_HELP.into(),
        _ => match (c, mtf.as_ref()) {
            (Some(c), Some(m)) => format!(
                "{} It {} been {}. {}.",
                c.picture(sym, tf, live),
                if live { "has" } else { "had" },
                c.direction(),
                m.tf_tag(),
            ),
            _ => none(),
        },
    };
    let about_now = matches!(
        topic,
        "why_signal"
            | "direction"
            | "support_resistance"
            | "stop"
            | "sizing_risk"
            | "news"
            | "timing"
    );
    // A trade says it for itself, and only when there is one to give figures for.
    let quotes = c.is_some()
        && matches!(
            topic,
            "price"
                | "trend"
                | "why_signal"
                | "direction"
                | "support_resistance"
                | "stop"
                | "sizing_risk"
                | "my_stop"
        );
    let note = old.filter(|_| quotes).map(|o| o.note.as_str());
    // The note says it better than the app's own "the newest candle is old".
    let held = q
        .held
        .as_deref()
        .filter(|h| about_now && !(note.is_some() && h.starts_with("The newest candle is old")));
    let dont = if about_now && (q.held.is_some() || note.is_some()) {
        "Don't open a trade now."
    } else {
        ""
    };
    let answer = [dont, held.unwrap_or(""), note.unwrap_or(""), &body].join(" ");
    let lines = if topic == "support_resistance" {
        c.map_or_else(Vec::new, Chart::lines)
    } else if topic == "direction" && asks_estimate_lines && q.held.is_none() {
        match (c, mtf.as_ref()) {
            (Some(c), Some(m)) => m.lines(c.average),
            _ => Vec::new(),
        }
    } else if topic == "stop" && asks_to_draw && q.held.is_none() {
        c.map_or_else(Vec::new, Chart::lines)
    } else {
        Vec::new()
    };
    Reply {
        intent,
        topic,
        answer: answer.split_whitespace().collect::<Vec<_>>().join(" "),
        as_of: old.filter(|_| c.is_some()).map(|o| o.ago.clone()),
        lines,
        estimate: if matches!(topic, "direction" | "trend" | "why_signal") {
            mtf
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(from: f64, step: f64) -> Vec<Bar> {
        (0..80)
            .map(|i| {
                let c = from + step * f64::from(i);
                let w = from * 0.001;
                Bar {
                    time: 1_760_000_000 + i64::from(i) * 900,
                    open: c - step,
                    high: c + w,
                    low: c - w,
                    close: c,
                    volume: 10.0,
                }
            })
            .collect()
    }

    fn ask(prompt: &str) -> Reply {
        ask_later(prompt, None)
    }

    /// Asked this many hours after the newest candle finished, on a Friday morning.
    fn ask_later(prompt: &str, hours: Option<i64>) -> Reply {
        let q = Question {
            prompt: prompt.into(),
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            equity: Some(500.0),
            risk_pct: Some(0.5),
            now: Some(1_760_000_000 + 80 * 900 + hours.unwrap_or(0) * 3_600),
            trades: hours.map(|_| {
                vec![OpenTrade {
                    symbol: "XAUUSD".into(),
                    side: "buy".into(),
                    price_open: 4_059.0,
                    sl: 4_039.0,
                    tp: 4_099.0,
                    profit: 60.0,
                    ..Default::default()
                }]
            }),
            ..Default::default()
        };
        answer(&q, &bars(4_000.0, 1.0))
    }

    #[derive(Deserialize)]
    struct Listed {
        ask: String,
        intent: String,
        says: String,
        /// How long after the newest candle finished it is asked.
        #[serde(default)]
        hours_old: Option<i64>,
    }

    /// One list for every app: web, Linux, the C door Windows uses and Android read it too.
    #[test]
    fn the_shared_list_of_questions_is_understood_and_short_enough_to_hear() {
        let all: Vec<Listed> = serde_json::from_str(include_str!("ask_questions.json")).unwrap();
        assert!(all.len() >= 40);
        for l in &all {
            let r = ask_later(&l.ask, l.hours_old);
            assert_eq!(r.intent, l.intent, "{:?} was taken as {}", l.ask, r.topic);
            assert!(r.answer.contains(&l.says), "{:?}: {}", l.ask, r.answer);
            // About 25 seconds aloud.
            assert!(
                r.answer.len() <= 400,
                "{:?} is {} long: {}",
                l.ask,
                r.answer.len(),
                r.answer
            );
        }
    }

    #[test]
    fn a_wide_spread_and_a_good_time_use_the_hour_currency_spreads_jump() {
        // Tuesday 31 March 2026, 21:04 UTC: 17:04 in New York and 22:04 in London.
        let at = |prompt: &str, symbol: &str, hours: i64| {
            answer(
                &Question {
                    prompt: prompt.into(),
                    symbol: symbol.into(),
                    timeframe: "M15".into(),
                    now: Some(1_774_991_040 + hours * 3_600),
                    utc_offset_mins: Some(60),
                    ..Default::default()
                },
                &[],
            )
            .answer
        };
        let words = "Around 17:00 New York (22:00 for you), spreads on currencies often jump for about an hour.";
        assert_eq!(
            at("Why is the spread so wide?", "EURUSD", 0),
            format!("{words} That is now. A close stop can be hit by the spread alone.")
        );
        let later = at("Why is the spread so wide?", "EURUSD", 12);
        assert!(
            later.contains(words)
                && !later.contains("That is now")
                && later.contains("I can't see from here which it is.")
        );
        assert!(!at("Why is the spread so wide?", "XAUUSD", 0).contains("New York"));
        assert!(
            at("Is now a good time to trade?", "EURUSD", 0)
                .contains(&format!("One thing against it: {words} That is now."))
        );
        assert!(
            at("Is now a good time to trade?", "EURUSD", 12)
                .contains(&format!("One time to know: {words}"))
        );
        let gold = at("Is now a good time to trade?", "XAUUSD", 0);
        assert!(gold.starts_with("I can't say that a time is good") && !gold.contains("New York"));
        assert!(at("What is a spread?", "EURUSD", 0).starts_with("The spread is the gap"));
    }

    #[test]
    fn different_questions_get_different_answers() {
        let mut seen = std::collections::HashMap::new();
        for q in [
            "Should I buy gold right now?",
            "Where should I enter?",
            "What's the trend?",
            "What's the price?",
            "Where should I put my stop loss?",
            "What lot size fits my account?",
            "Mark support and resistance",
            "I lost three in a row, what now?",
            "Which of your strategies works best?",
            "Should I close my trade?",
            "Is there any news?",
            "How far could gold move today?",
            "Is my stop too close?",
            "What is a spread?",
            "What is leverage?",
            "How's gold doing?",
            "How do I test a strategy properly?",
        ] {
            if let Some(other) = seen.insert(ask(q).answer, q) {
                panic!("{q:?} and {other:?} get the same answer");
            }
        }
    }

    fn holding(trades: Option<serde_json::Value>, prompt: &str) -> String {
        let q = Question {
            prompt: prompt.into(),
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            trades: trades.map(|t| serde_json::from_value(t).unwrap()),
            ..Default::default()
        };
        answer(&q, &bars(4_000.0, 1.0)).answer
    }

    /// The last price is 4,079.
    #[test]
    fn closing_a_trade_is_answered_from_the_trade_itself_and_left_to_its_owner() {
        let close = "Should I close my trade?";
        let one = serde_json::json!([{"symbol": "XAUUSD.r", "side": "buy", "price_open": 4_059.0, "sl": 4_039.0, "tp": 4_099.0, "profit": 60.0, "swap": -1.5, "commission": -0.5, "ticket": 7}]);
        let a = holding(Some(one.clone()), close);
        for part in [
            "Your buy on XAUUSD from 4,059.00 is at $58.00",
            "up 1.0 times what it risked",
            "stop is 40.00 away",
            "target is 20.00 away",
            "I don't know your own rules",
            "The decision is yours",
        ] {
            assert!(a.contains(part), "{part}: {a}");
        }
        assert!(a.len() <= 400, "{}", a.len());
        assert!(!holding(Some(one), "How is my trade doing?").contains("decision"));
        let losing = holding(
            Some(
                serde_json::json!([{"symbol": "XAUUSD", "side": "sell", "price_open": 4_069.0, "sl": 4_089.0, "profit": -10.0}]),
            ),
            close,
        );
        assert!(
            losing.contains("sell on XAUUSD")
                && losing.contains("-$10.00")
                && losing.contains("down 0.5 times")
                && !losing.contains("target"),
            "{losing}"
        );
        let level = holding(
            Some(
                serde_json::json!([{"symbol": "XAUUSD", "side": "buy", "price_open": 4_079.2, "sl": 4_059.0, "profit": -0.38}]),
            ),
            close,
        );
        assert!(
            level.contains("Price is about where you opened it.") && !level.contains("0.0 times"),
            "{level}"
        );
        assert!(holding(Some(serde_json::json!([{"symbol": "XAUUSD", "side": "buy", "price_open": 4_000.0, "sl": 0.0}])), close).contains("has no stop"));
        assert!(holding(Some(serde_json::json!([{"symbol": "XAUUSD", "side": "buy", "price_open": 4_000.0, "sl": 4_010.0}])), close).contains("past your entry"));
        assert!(
            holding(
                Some(serde_json::json!([{"symbol": "EURUSD", "side": "buy"}])),
                close
            )
            .contains("no open trade on XAUUSD. You have 1 on other")
        );
        assert_eq!(
            holding(Some(serde_json::json!([])), close),
            "You have no open trades."
        );
        assert!(holding(None, close).starts_with("I can't see your trades from here"));
    }

    #[test]
    fn a_losing_run_meets_the_persons_own_limits_first() {
        let run = |limits: Option<Limits>, prompt: &str| {
            answer(
                &Question {
                    prompt: prompt.into(),
                    limits,
                    ..Default::default()
                },
                &[],
            )
            .answer
        };
        let three = Limits {
            max_losses_in_a_row: 3,
            ..Default::default()
        };
        let said = "I lost three in a row, what now?";
        assert!(run(Some(three.clone()), said).starts_with("Start with your own limits: 3 losses in a row is where you said you would stop. Stop for today."));
        assert!(
            run(Some(three), "I lost 2 in a row")
                .contains("you stop at 3 losses in a row, and this is 2")
        );
        let day = Limits {
            max_daily_loss_pct: 2.0,
            daily_loss_pct: 2.4,
            ..Default::default()
        };
        assert!(run(Some(day), said).contains("lost 2.4% today and your limit is 2.0%"));
        let part = Limits {
            max_daily_loss_pct: 2.0,
            daily_loss_pct: 1.2,
            ..Default::default()
        };
        assert!(
            run(Some(part), said)
                .contains("you stop when a day is 2.0% down, and today is 1.2% down")
        );
        assert!(run(None, said).contains("if you set a number of losses"));
    }

    /// Silence, a microphone's noise, greetings and other subjects used to come back as
    /// "WAIT, watch a break above".
    #[test]
    fn what_is_not_a_question_about_trading_never_gets_a_market_view() {
        for said in [
            "",
            "   ",
            "you",
            "Thank you.",
            "um",
            "Okay",
            "hmm hm",
            "hello",
            "Hi there",
            "good morning",
            "how are you doing",
            "tell me a joke",
            "what's the weather like",
            "asdf qwer",
            "?!",
            "play some music",
        ] {
            let r = ask(said);
            assert_eq!((r.intent, r.topic), ("unclear", "unclear"), "{said}");
            assert!(
                r.answer.contains("Try “what's the trend”"),
                "{said}: {}",
                r.answer
            );
            assert!(r.lines.is_empty());
            for view in ["XAUUSD", "4,0", "WAIT", "above", "below", "buy or sell"] {
                assert!(!r.answer.contains(view), "{said}: {}", r.answer);
            }
        }
        assert!(ask("").answer.starts_with("I didn't hear a question."));
        assert!(ask("Hello").answer.starts_with("I can't answer “Hello”."));
    }

    /// The same words as the Android app's own list (AiChartLinesTest.kt).
    #[test]
    fn questions_have_the_same_names_as_on_android() {
        for (q, name) in [
            (
                "Can we draw a line where you think I should go into on the trade?",
                "draw_entry",
            ),
            ("Where should I buy gold?", "draw_entry"),
            ("Plot my entry", "draw_entry"),
            ("Is there a clear entry on the chart?", "draw_entry"),
            ("How is the market looking?", "why_signal"),
            ("Why wait right now?", "why_signal"),
            ("What lot size fits my margin?", "sizing_risk"),
            ("Mark support and resistance zones", "support_resistance"),
            ("Clear AI lines", "clear_drawings"),
            ("Clear the chart", "clear_drawings"),
            ("What's the price?", "price"),
            ("Why is the price dropping?", "why_signal"),
            ("What's the trend?", "trend"),
            ("Is bitcoin going up or down", "trend"),
            ("How is my trade doing?", "my_trades"),
            ("Should I buy now", "why_signal"),
            ("How's bitcoin doing?", "why_signal"),
        ] {
            assert_eq!(ask(q).intent, name, "{q}");
        }
    }

    #[test]
    fn trade_questions_return_mtf_buy_and_sell_estimates_without_guaranteed_calls() {
        for q in [
            "Should I buy?",
            "sell now?",
            "Draw my entry",
            "Where should I enter?",
            "scalp gold",
            "why wait",
            "What are you thinking the next trade should be at market-open the chart?",
            "Give me a buy and sell estimate using multiple timeframes",
        ] {
            let r = ask(q);
            let a = r.answer.to_lowercase();
            for call in [
                "you should buy",
                "you should sell",
                "buy now",
                "sell now",
                "guaranteed",
                "verified",
            ] {
                assert!(!a.contains(call), "{q}: {a}");
            }
            assert!(r.answer.contains("MTF ("), "{q}: {}", r.answer);
            assert!(
                r.answer.contains("Buy ") && r.answer.contains("Sell "),
                "{q}: {}",
                r.answer
            );
            let est = r.estimate.as_ref().expect("mtf estimate missing");
            assert!(est.timeframes.len() >= 2, "{q}: {:?}", est.timeframes);
            assert!(
                est.buy.stop_loss < est.buy.entry && est.buy.entry < est.buy.take_profit,
                "{q}: {:?}",
                est.buy
            );
            assert!(
                est.sell.take_profit < est.sell.entry && est.sell.entry < est.sell.stop_loss,
                "{q}: {:?}",
                est.sell
            );
            assert!(est.buy.rr >= 1.5 && est.sell.rr >= 1.5, "{q}: {:?}", est);
        }
    }

    #[test]
    fn lines_match_levels_or_mtf_buy_and_sell_estimates() {
        let sr = ask("Mark support and resistance");
        assert!(sr.lines.len() >= 3);
        assert!(
            sr.lines
                .iter()
                .all(|l| l.price > 0.0 && l.label.contains("candle")),
            "{:?}",
            sr.lines
        );

        for q in [
            "Draw my entry, stop loss and target lines",
            "What are you thinking the next trade should be at market-open the chart?",
        ] {
            let r = ask(q);
            assert_eq!(r.lines.len(), 5, "{q}: {:?}", r.lines);
            assert!(r.lines.iter().any(|l| l.id == "ai-buy-entry"));
            assert!(r.lines.iter().any(|l| l.id == "ai-sell-entry"));
            assert!(r.lines.iter().all(|l| l.price > 0.0));
        }
        assert!(ask("Should I buy gold?").lines.is_empty());
    }

    #[test]
    fn the_size_answer_does_the_sum_and_says_when_it_does_not_fit() {
        // A stop 10 away, 100 ounces a lot: 0.01 lots risks $10 against $2.50.
        let a = ask("What lot size with a stop 10 away?").answer;
        assert!(
            a.contains("With your stop 10.00 away, even 0.01 lots risks $10.00"),
            "{a}"
        );
        // No stop known: none is made up.
        let a = ask("What lot size?").answer;
        assert!(
            a.contains("$2.50")
                && a.contains("Tell me the distance")
                && !a.contains("lots fits")
                && !a.contains("A stop"),
            "{a}"
        );
        // Nothing is filled in for them.
        let of = |equity: Option<f64>, risk_pct: Option<f64>, currency: Option<&str>| {
            answer(
                &Question {
                    prompt: "What lot size with a stop 10 away?".into(),
                    symbol: "XAUUSD".into(),
                    equity,
                    risk_pct,
                    currency: currency.map(Into::into),
                    ..Default::default()
                },
                &bars(4_000.0, 1.0),
            )
            .answer
        };
        let a = of(Some(500.0), None, None);
        assert!(a.starts_with("I don't know how much you risk on one trade. Each 1% of your $500 account is $5.00. On the order ticket, choose Risk %") && !a.contains("lots fits"), "{a}");
        for (equity, pct) in [(None, Some(0.5)), (None, None)] {
            let a = of(equity, pct, None);
            assert!(
                a.contains("can't see your account") && !a.contains('$') && !a.contains("1,000"),
                "{a}"
            );
        }
        // A pound account is told pounds, and is not compared with a loss in dollars.
        let a = of(Some(500.0), Some(0.5), Some("GBP"));
        assert!(
            a.starts_with(
                "Risk at most 2.50 GBP on one trade: that is 0.50% of your 500 GBP account."
            ) && !a.contains('$')
                && !a.contains("fits"),
            "{a}"
        );
        let big = Question {
            prompt: "size with a stop 10 away".into(),
            symbol: "XAUUSD".into(),
            equity: Some(10_000.0),
            risk_pct: Some(1.0),
            ..Default::default()
        };
        let a = answer(&big, &bars(4_000.0, 1.0)).answer;
        assert!(
            a.contains("about 0.10 lots") || a.contains("about 0.09 lots"),
            "{a}"
        );
    }

    fn with_ranges(prompt: &str, trades: Option<serde_json::Value>) -> String {
        let q = Question {
            prompt: prompt.into(),
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            equity: Some(10_000.0),
            risk_pct: Some(1.0),
            trades: trades.map(|t| serde_json::from_value(t).unwrap()),
            ranges: [1, 4, 24].map(crate::price_range::tests::sample).to_vec(),
            ..Default::default()
        };
        let a = answer(&q, &bars(4_000.0, 1.0)).answer;
        assert!(a.len() <= 480, "{} long: {a}", a.len());
        for no in [
            "safe place for your",
            "proven",
            "verified",
            "will be hit",
            "chance",
            "%.",
            "put your stop at",
        ] {
            assert!(!a.to_lowercase().contains(no), "{no}: {a}");
        }
        a
    }

    #[test]
    fn how_far_it_could_move_is_about_where_it_ends() {
        let a = with_ranges("How far could gold move today?", None);
        assert_eq!(
            a,
            "Over the next 24 hours the market is open, XAUUSD is likely to end within 48.99 of 4,079.00, about half the time, and within 166.57 nineteen times in twenty. It can go further on the way. On the first day of a shock it can go much further."
        );
        assert!(
            with_ranges("how far can it go in the next hour", None).starts_with(
                "Over the next hour the market is open, XAUUSD is likely to end within 10.00"
            )
        );
        assert!(
            with_ranges("How much could gold drop in the next four hours?", None)
                .contains("next 4 hours the market is open, XAUUSD is likely to end within 20.00")
        );
        assert!(!a.to_lowercase().contains("down") && !a.to_lowercase().contains(" up "));
        // None here: plainly so, with the reason when there is one.
        let none = ask("How far could gold move today?").answer;
        assert!(
            none.starts_with("There is no range for this market here. A usual 15-minute candle"),
            "{none}"
        );
        let q = Question {
            prompt: "how far could it move today".into(),
            symbol: "XAUUSD".into(),
            missing: vec![NoRange {
                hours: 24,
                why: "A public holiday is near.".into(),
            }],
            ..Default::default()
        };
        assert_eq!(answer(&q, &[]).answer, "A public holiday is near.");
        // A day's range that has not caught up with a jump is not given, nor used for a stop.
        let mut behind = [1, 4, 24].map(crate::price_range::tests::sample).to_vec();
        behind[2].half_50 = 9.0;
        let q = Question {
            prompt: "how far could it move today".into(),
            symbol: "XAUUSD".into(),
            ranges: behind,
            ..Default::default()
        };
        assert!(
            answer(&q, &[])
                .answer
                .starts_with("Price has just moved further")
        );
        let q = Question {
            prompt: "is a stop 12 away too close".into(),
            ..q
        };
        assert!(
            answer(&q, &bars(4_000.0, 1.0))
                .answer
                .contains("usual candles")
        );
        // Another market's range is never used for this one.
        let q = Question {
            prompt: "how far could it move today".into(),
            symbol: "EURUSD".into(),
            ranges: vec![crate::price_range::tests::sample(24)],
            ..Default::default()
        };
        assert!(answer(&q, &[]).answer.starts_with("There is no range"));
    }

    #[test]
    fn a_stop_is_compared_and_never_chosen_or_called_safe() {
        let trade = |sl: f64| {
            Some(
                serde_json::json!([{"symbol": "XAUUSD", "side": "buy", "price_open": 4_060.0, "sl": sl}]),
            )
        };
        for (sl, where_) in [
            (4_074.0, "inside both"),
            (4_050.0, "between the two"),
            (3_990.0, "outside both"),
        ] {
            let a = with_ranges("Is my stop too close?", trade(sl));
            assert!(a.contains(&format!("so it is {where_}.")), "{a}");
            assert!(a.contains("The edge of a range is not a safe place for a stop: price often reaches it and comes back.") && a.ends_with("Your plan decides."), "{a}");
        }
        assert!(
            with_ranges("is a stop 12 away too tight", None).starts_with(
                "Your stop is 12.00 away. After 1 hour price usually ends within 10.00"
            )
        );
        assert!(
            with_ranges("is a 50 pip stop too close", None).starts_with("Your stop is 5.00 away.")
        );
        assert!(
            with_ranges("Is my stop too close?", None)
                .starts_with("I can't see a stop on this market.")
        );
        assert!(
            ask("is a stop 12 away too close")
                .answer
                .contains("so that is 1.5 usual candles")
        );
        let a = with_ranges("Where should I put my stop loss?", None);
        assert!(a.starts_with("Put it where your plan says you are wrong: I don't pick one. For scale, after 4 hours price usually ends within 20.00 of here. The edge of that range is not a safe place for a stop"), "{a}");
        let a = with_ranges("What size with a stop 10 away?", None);
        assert!(
            a.contains("about 0.10 lots fits")
                && a.contains("For scale, after 4 hours price usually ends within 20.00 of here."),
            "{a}"
        );
        // Prices, shares and times are not distances.
        for p in [
            "is my stop at 4,050 too close",
            "risk 1% with my stop",
            "is my stop too close for 4 hours",
        ] {
            assert_eq!(said_distance(p, "XAUUSD"), None, "{p}");
        }
        assert_eq!(
            said_distance("is a 25 pip stop too tight", "EURUSD"),
            Some(0.0025)
        );
        assert_eq!(
            said_distance("is a 25 pip stop too tight", "USDJPY"),
            Some(0.25)
        );
        assert_eq!(said_distance("25 pips stop", "NAS100"), None);
    }

    #[test]
    fn old_prices_or_news_come_first_but_the_help_stays() {
        let q = Question {
            prompt: "Mark levels".into(),
            symbol: "XAUUSD".into(),
            held: Some("The market is closed.".into()),
            ..Default::default()
        };
        let r = answer(&q, &bars(4_000.0, 1.0));
        assert!(
            r.answer
                .starts_with("Don't open a trade now. The market is closed. XAUUSD"),
            "{}",
            r.answer
        );
        let q = Question {
            prompt: "What is a lot?".into(),
            ..q
        };
        assert!(!answer(&q, &[]).answer.contains("Don't open"));
    }

    #[test]
    fn an_answer_with_old_prices_says_how_old_and_does_not_sound_live() {
        for q in [
            "What's the price?",
            "What's the trend?",
            "Mark support and resistance",
            "How's gold doing?",
            "Should I buy gold?",
            "Where should I put my stop loss?",
            "What lot size?",
            "How is my trade doing?",
            "Should I close my trade?",
        ] {
            let r = ask_later(q, Some(12));
            assert!(r.answer.contains("The newest price is from about 12 hours ago: the market is closed or its prices have stopped."), "{q}: {}", r.answer);
            assert_eq!(r.as_of.as_deref(), Some("about 12 hours ago"));
            let r = ask_later(q, Some(43));
            assert!(
                r.answer
                    .contains("The market is closed, so this is as of about 2 days ago."),
                "{q}: {}",
                r.answer
            );
            for live in [
                "XAUUSD is",
                " it is ",
                "That is up",
                "is at",
                "is 40",
                "now $",
            ] {
                assert!(!r.answer.contains(live), "{q} {live}: {}", r.answer);
            }
            assert!(!ask(q).answer.contains(" ago"), "{q}");
            assert_eq!(ask(q).as_of, None);
        }
        assert!(
            ask_later("Should I close my trade?", Some(43))
                .answer
                .contains("You can't close it until the market opens.")
        );
        for q in ["What is a spread?", "I lost three in a row", "hello", ""] {
            assert!(!ask_later(q, Some(12)).answer.contains(" ago"), "{q}");
        }
    }

    #[test]
    fn a_feed_that_stopped_inside_a_long_candle_is_found_by_the_quote() {
        let b = bars(4_000.0, 1.0);
        let start = b[79].time;
        let said = |symbol: &str, tf: &str, after: i64, quote: Option<f64>| {
            let q = Question {
                prompt: "what's the price".into(),
                symbol: symbol.into(),
                timeframe: tf.into(),
                now: Some(start + after),
                price_age_secs: quote,
                ..Default::default()
            };
            answer(&q, &b).as_of
        };
        assert_eq!(said("XAUUSD", "H4", 10_800, None), None);
        assert_eq!(said("XAUUSD", "H4", 10_800, Some(5.0)), None);
        assert_eq!(
            said("XAUUSD", "H4", 10_800, Some(7_200.0)).as_deref(),
            Some("about 2 hours ago")
        );
        assert_eq!(
            said("XAUUSD", "D1", 43_200, Some(120.0)).as_deref(),
            Some("about 2 minutes ago")
        );
        // Crypto has no weekend: silence there is a stopped feed.
        let q = |symbol: &str| Question {
            prompt: "what's the price".into(),
            symbol: symbol.into(),
            timeframe: "M15".into(),
            now: Some(start + 43 * 3_600),
            ..Default::default()
        };
        assert!(
            answer(&q("BTCUSD"), &b)
                .answer
                .contains("prices have stopped")
        );
        assert!(
            answer(&q("EURUSD"), &b)
                .answer
                .starts_with("The market is closed")
        );
    }

    #[test]
    fn too_little_or_broken_history_is_said_plainly() {
        let q = Question {
            prompt: "How is it doing?".into(),
            symbol: "ETHUSD".into(),
            timeframe: "H1".into(),
            ..Default::default()
        };
        assert!(
            answer(&q, &[])
                .answer
                .contains("don't have enough hourly price history")
        );
        let mut b = bars(100.0, 0.1);
        b[70].close = f64::NAN;
        assert!(answer(&q, &b).answer.contains("don't have enough"));
        let nowhere = Question {
            prompt: "should I buy".into(),
            ..Default::default()
        };
        assert!(
            answer(&nowhere, &[])
                .answer
                .starts_with("I can describe a market")
        );
    }

    #[test]
    fn prices_of_any_size_read_well() {
        assert_eq!(price(0.00001234), "0.00001234");
        assert_eq!(price(157.123), "157.123");
        assert_eq!(price(90_000.5), "90,000.50");
        assert_eq!(price(1_234_567.0), "1,234,567.00");
        assert_eq!(price(999.5), "999.500");
        assert_eq!(
            (
                whole(500.4).as_str(),
                whole(999.6).as_str(),
                whole(10_000.0).as_str()
            ),
            ("500", "1,000", "10,000")
        );
        assert_eq!(
            (
                distance(10.0, 4_079.0).as_str(),
                distance(2_383.17, 90_000.0).as_str(),
                distance(0.0012, 1.1).as_str()
            ),
            ("10.00", "2,383.17", "0.00120")
        );
    }
}
