//! The member's own Pine scripts, what the script engine answered for one set
//! of candles as things to draw, and the words around them.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

use super::json::{flag, flag_or, int, list, num, num_opt, text, words};
use super::markets::{bar_json, Bar};
use super::money::{plain, typed};
use super::studies::{self, Drawn, Zone};

/// One script as every app keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    pub id: String,
    pub title: String,
    pub source: String,
    pub inputs: Value,
    pub enabled: bool,
    pub overlay: bool,
}

pub const MOST: usize = 24;
/// A study key that stands for a script.
pub const KEY: &str = "script:";
const OF_HUB: &str = "hub-";

impl Script {
    pub fn read(v: &Value) -> Option<Self> {
        let (id, source, title) = (
            text(v, "id").trim().to_string(),
            text(v, "source"),
            text(v, "title").trim().to_string(),
        );
        (!id.is_empty() && !source.trim().is_empty()).then(|| Self {
            id,
            title: if title.is_empty() {
                "Pine script".into()
            } else {
                title
            },
            source,
            inputs: v
                .get("inputs")
                .filter(|i| i.is_object())
                .cloned()
                .unwrap_or_else(|| json!({})),
            enabled: flag_or(v, "enabled", true),
            overlay: flag_or(v, "overlay", true),
        })
    }

    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "source": self.source, "inputs": self.inputs, "enabled": self.enabled, "overlay": self.overlay })
    }
}

/// The name every app gives a new script, so the same one saved twice is one.
pub fn id_for(title: &str, random: &str) -> String {
    let w: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let w = w.split_whitespace().collect::<Vec<_>>().join("-");
    format!("pine-{}", if w.is_empty() { random } else { &w })
}

/// The number the hub knows an installed script by; none for one of the member's own.
pub fn hub_id(id: &str) -> Option<i64> {
    id.strip_prefix(OF_HUB)?.parse().ok().filter(|n| *n > 0)
}

pub fn id_of(hub: i64) -> String {
    format!("{OF_HUB}{hub}")
}

/// The scripts on the charts, and those taken off, which are kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shelf {
    pub on: Vec<Script>,
    pub off: Vec<Script>,
}

impl Shelf {
    pub fn read(on: &Value, off: &Value) -> Self {
        let mut seen: Vec<String> = vec![];
        let mut one = |v: &Value| -> Vec<Script> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(Script::read)
                .filter(|s| {
                    let new = !seen.contains(&s.id);
                    seen.push(s.id.clone());
                    new
                })
                .take(MOST)
                .collect()
        };
        Self {
            on: one(on),
            off: one(off),
        }
    }

    pub fn find(&self, id: &str) -> Option<&Script> {
        self.on.iter().chain(&self.off).find(|s| s.id == id)
    }

    /// Puts one on the charts, or its new version in place of the old.
    pub fn save(&mut self, s: Script) -> Result<(), String> {
        match self.on.iter().position(|o| o.id == s.id) {
            Some(i) => self.on[i] = s.clone(),
            None if self.on.len() >= MOST => {
                return Err(format!(
                    "{MOST} scripts are on the charts already. Take one off first."
                ))
            }
            None => self.on.push(s.clone()),
        }
        self.off.retain(|o| o.id != s.id);
        Ok(())
    }

    pub fn show(&mut self, id: &str, on: bool) {
        self.on
            .iter_mut()
            .filter(|s| s.id == id)
            .for_each(|s| s.enabled = on);
    }

    pub fn set(&mut self, id: &str, inputs: Value) {
        self.on
            .iter_mut()
            .chain(&mut self.off)
            .filter(|s| s.id == id)
            .for_each(|s| s.inputs = inputs.clone());
    }

    /// Off the charts, and kept. The oldest kept one makes room when there is none.
    pub fn take_off(&mut self, id: &str) {
        if let Some(at) = self.on.iter().position(|s| s.id == id) {
            let s = self.on.remove(at);
            self.off.retain(|o| o.id != id);
            self.off.insert(0, s);
        }
    }

    pub fn delete(&mut self, id: &str) {
        self.on.retain(|s| s.id != id);
        self.off.retain(|s| s.id != id);
    }
}

/// A value a script asks for: a length, a switch, a choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Input {
    pub name: String,
    pub kind: String,
    pub value: Value,
    pub options: Vec<String>,
}

impl Input {
    pub fn number(&self) -> bool {
        matches!(self.kind.as_str(), "int" | "float")
    }

    /// What was typed as this input takes it.
    pub fn typed(&self, s: &str) -> Option<Value> {
        if !self.number() {
            return Some(json!(s));
        }
        let v = typed(s)?;
        if self.kind == "int" {
            (v == v.floor() && v.abs() < 1e15).then(|| json!(v as i64))
        } else {
            Some(json!(v))
        }
    }

    pub fn words(&self) -> String {
        match &self.value {
            Value::String(s) => s.clone(),
            Value::Number(n) => plain(n.as_f64().unwrap_or(0.0)),
            Value::Null => String::new(),
            v => v.to_string(),
        }
    }
}

pub fn inputs(chart: &Value, own: &Value) -> Vec<Input> {
    list(chart, "inputs")
        .into_iter()
        .filter(|i| !text(i, "name").is_empty())
        .map(|i| {
            let name = text(i, "name");
            let value = [own.get(&name), i.get("value"), i.get("default")]
                .into_iter()
                .flatten()
                .find(|v| !v.is_null())
                .cloned()
                .unwrap_or(Value::Null);
            Input {
                kind: text(i, "kind"),
                value,
                options: words(i, "options"),
                name,
            }
        })
        .collect()
}

pub fn request(
    source: Option<&str>,
    inputs: &Value,
    symbol: &str,
    tf: &str,
    bars: &[Bar],
) -> Value {
    let mut v = json!({ "symbol": symbol, "tf": tf, "inputs": inputs, "bars": bars.iter().map(bar_json).collect::<Vec<_>>() });
    if let Some(s) = source {
        v["source"] = json!(s);
    }
    v
}

/// Works a script out in this process. It may take a while.
pub fn run(source: &str, inputs: &Value, symbol: &str, tf: &str, bars: &[Bar]) -> Value {
    studies::engine(
        talyon_desktop_ffi::gd_pine_run,
        &request(Some(source), inputs, symbol, tf, bars),
    )
}

/// The same script tested over these candles: {chart, report, excursions}.
pub fn backtest(
    source: &str,
    inputs: &Value,
    symbol: &str,
    tf: &str,
    bars: &[Bar],
    along: bool,
    balance: f64,
    spread: f64,
) -> Value {
    let mut v = request(Some(source), inputs, symbol, tf, bars);
    v["mode"] = json!(if along { "real_ticks" } else { "trading_view" });
    v["initial_capital"] = json!(balance);
    v["spread"] = json!(spread);
    studies::engine(talyon_desktop_ffi::gd_pine_backtest, &v)
}

/// Why it did not run.
pub fn problem_in(chart: &Value) -> Option<String> {
    if !chart.is_object() {
        return Some("The answer could not be read.".into());
    }
    let e = chart.get("error").filter(|e| !e.is_null())?;
    let (line, m) = (
        int(e, "line"),
        e.as_str().map_or_else(|| text(e, "message"), String::from),
    );
    Some(format!(
        "{}{}",
        if line > 0 {
            format!("Line {line}: ")
        } else {
            String::new()
        },
        if m.is_empty() {
            "It could not be run.".into()
        } else {
            m
        }
    ))
}

/// Something a script put at a candle: a sign, or words.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub at: usize,
    pub price: f64,
    /// Which way it points; none for words alone.
    pub up: Option<bool>,
    pub under: bool,
    pub words: String,
    pub colour: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub t1: i64,
    pub p1: f64,
    pub t2: i64,
    pub p2: f64,
    pub colour: Option<u32>,
    pub width: f64,
}

/// A table a script writes on the chart, row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub place: String,
    pub rows: Vec<Vec<(String, Option<u32>)>>,
}

/// What a script draws besides lines.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Extra {
    pub marks: Vec<Mark>,
    pub segments: Vec<Segment>,
    pub levels: Vec<(f64, String, Option<u32>)>,
    /// Candles whose ground is coloured, and how strongly.
    pub backs: Vec<(usize, u32, f64)>,
    pub bars: BTreeMap<usize, u32>,
    pub tables: Vec<Table>,
}

/// "#RRGGBB", or "#RRGGBBAA" as Pine gives it, and how much of it shows.
pub fn colour_of(s: &str) -> Option<(u32, f64)> {
    let h = s
        .strip_prefix('#')
        .filter(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(if h.len() == 6 {
        (v, 1.0)
    } else {
        (v >> 8, f64::from(v & 0xFF) / 255.0)
    })
}

/// Fully see-through is how a script hides something.
fn hidden(s: &str) -> bool {
    colour_of(s).is_some_and(|c| c.1 < 0.02)
}

fn ink(v: &Value, key: &str) -> Option<u32> {
    colour_of(&text(v, key)).map(|c| c.0)
}

/// A script's answer as studies: one over the candles, and one for a pane of
/// its own when it has anything for that.
pub fn drawn(id: &str, title: &str, chart: &Value, bars: &[Bar]) -> Vec<Drawn> {
    let (Some(last), None) = (bars.last(), problem_in(chart)) else {
        return vec![];
    };
    let at: HashMap<i64, usize> = bars.iter().enumerate().map(|(i, b)| (b.time, i)).collect();
    let overlay = flag_or(chart, "overlay", true);
    let name = Some(text(chart, "title"))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| title.into());
    let part = |own: bool| {
        let mut d = Drawn {
            key: format!("{KEY}{id}"),
            name: name.clone(),
            own_pane: own,
            ..Drawn::default()
        };
        for p in list(chart, "plots")
            .into_iter()
            .filter(|p| flag_or(p, "overlay", overlay) != own && !hidden(&text(p, "color")))
        {
            let style = text(p, "style").to_lowercase();
            let mut line = vec![f64::NAN; bars.len()];
            for point in p
                .get("points")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let pair = (
                    point.get(0).and_then(Value::as_f64),
                    point.get(1).and_then(Value::as_f64),
                );
                if let (Some(t), Some(v)) = pair {
                    if let Some(i) = at.get(&(t as i64)) {
                        line[*i] = v;
                    }
                }
            }
            d.lines.push(line);
            d.roles.push(
                match () {
                    _ if style.contains("histogram") || style.contains("columns") => "histogram",
                    _ if style.contains("circles") || style.contains("cross") => "dots",
                    _ => "main",
                }
                .into(),
            );
            d.colours.push(ink(p, "color"));
            d.widths
                .push(num_opt(p, "width").unwrap_or(1.0).clamp(1.0, 6.0));
        }
        let mut x = Extra::default();
        let levels: Vec<&Value> = list(chart, "hlines")
            .into_iter()
            .filter(|h| num_opt(h, "price").is_some())
            .collect();
        if own != overlay {
            if own {
                d.levels = levels.iter().map(|l| num(l, "price")).collect();
            } else {
                x.levels = levels
                    .iter()
                    .map(|l| (num(l, "price"), text(l, "title"), ink(l, "color")))
                    .collect();
            }
            x.backs = list(chart, "bgcolors")
                .into_iter()
                .filter_map(|b| {
                    Some((
                        *at.get(&int(b, "time"))?,
                        colour_of(&text(b, "color")).filter(|c| c.1 >= 0.02)?,
                    ))
                })
                .map(|(i, c)| (i, c.0, c.1.min(0.35)))
                .collect();
        }
        if !own {
            x.marks = marks(chart, bars, &at);
            x.segments = list(chart, "lines")
                .into_iter()
                .filter(|l| int(l, "t1") <= last.time && !hidden(&text(l, "color")))
                .map(|l| Segment {
                    t1: int(l, "t1"),
                    p1: num(l, "p1"),
                    t2: int(l, "t2"),
                    p2: num(l, "p2"),
                    colour: ink(l, "color"),
                    width: num_opt(l, "width").unwrap_or(1.0).clamp(1.0, 6.0),
                })
                .collect();
            d.zones = list(chart, "boxes")
                .into_iter()
                .filter(|b| num(b, "bottom") <= num(b, "top") && int(b, "t1") <= last.time)
                .map(|b| Zone {
                    name: text(b, "text"),
                    start: int(b, "t1"),
                    end: int(b, "t2"),
                    high: num(b, "top"),
                    low: num(b, "bottom"),
                })
                .collect();
            x.bars = list(chart, "barcolors")
                .into_iter()
                .filter(|b| !hidden(&text(b, "color")))
                .filter_map(|b| Some((*at.get(&int(b, "time"))?, ink(b, "color")?)))
                .collect();
            x.tables = list(chart, "tables")
                .into_iter()
                .filter_map(table)
                .take(8)
                .collect();
        }
        if x != Extra::default() {
            d.extra = Some(Box::new(x));
        }
        d
    };
    let (over, under) = (part(false), part(true));
    let mut out = vec![];
    if !over.lines.is_empty() || over.extra.is_some() || !over.zones.is_empty() {
        out.push(over);
    }
    if !overlay || !under.lines.is_empty() {
        out.push(under);
    }
    out
}

fn marks(chart: &Value, bars: &[Bar], at: &HashMap<i64, usize>) -> Vec<Mark> {
    let mut out = vec![];
    for s in list(chart, "shapes")
        .into_iter()
        .filter(|s| !hidden(&text(s, "color")))
    {
        let Some(&i) = at.get(&int(s, "time")) else {
            continue;
        };
        let (shape, place) = (
            text(s, "shape").to_lowercase(),
            text(s, "location").to_lowercase(),
        );
        let under = place.contains("below") || place.contains("bottom");
        // A shape's own direction first; one that has none goes by where it was put.
        let up = shape.contains("up") || !shape.contains("down") && under;
        let price = if place.contains("above") || place.contains("top") {
            bars[i].high
        } else if under {
            bars[i].low
        } else {
            num_opt(s, "price").unwrap_or(bars[i].close)
        };
        out.push(Mark {
            at: i,
            price,
            up: Some(up),
            under: under || place.contains("absolute"),
            words: text(s, "text"),
            colour: ink(s, "color"),
        });
    }
    for l in list(chart, "labels") {
        if let (Some(&i), Some(price)) = (at.get(&int(l, "time")), num_opt(l, "price")) {
            out.push(Mark {
                at: i,
                price,
                up: None,
                under: false,
                words: text(l, "text"),
                colour: ink(l, "color"),
            });
        }
    }
    out
}

fn table(t: &Value) -> Option<Table> {
    let cells: Vec<_> = list(t, "cells")
        .into_iter()
        .filter(|c| (0..40).contains(&int(c, "row")) && (0..12).contains(&int(c, "col")))
        .collect();
    if cells.iter().all(|c| text(c, "text").trim().is_empty()) {
        return None;
    }
    let most = |k: &str| cells.iter().map(|c| int(c, k)).max().unwrap_or(0) as usize + 1;
    let mut rows = vec![vec![(String::new(), None); most("col")]; most("row")];
    for c in cells {
        let mut words = text(c, "text").replace('\n', " ").trim().to_string();
        if words.chars().count() > 60 {
            words = words.chars().take(59).chain(['…']).collect();
        }
        rows[int(c, "row") as usize][int(c, "col") as usize] = (
            words,
            colour_of(&text(c, "bg_color"))
                .filter(|c| c.1 > 0.5)
                .map(|c| c.0),
        );
    }
    Some(Table {
        place: text(t, "position").to_lowercase(),
        rows,
    })
}

// ---- words -----------------------------------------------------------------------

pub const STARTER: &str = r#"//@version=5
strategy("EMA Crossover ATR", overlay=true, initial_capital=10000, default_qty_type=strategy.fixed, default_qty_value=1)

fastLen = input.int(9, "Fast EMA", minval=2, maxval=200)
slowLen = input.int(21, "Slow EMA", minval=5, maxval=500)
atrLen  = input.int(14, "ATR Length", minval=2, maxval=100)
slMult  = input.float(1.5, "Stop ATR Multiple", minval=0.5, maxval=10.0)
tpMult  = input.float(3.0, "Target ATR Multiple", minval=0.5, maxval=20.0)

fast = ta.ema(close, fastLen)
slow = ta.ema(close, slowLen)
atrVal = ta.atr(atrLen)

plot(fast, "Fast EMA", color=color.blue, linewidth=2)
plot(slow, "Slow EMA", color=color.orange, linewidth=2)

if ta.crossover(fast, slow)
    strategy.entry("Long", strategy.long)
    strategy.exit("Long Exit", "Long", stop=close - atrVal * slMult, limit=close + atrVal * tpMult)

if ta.crossunder(fast, slow)
    strategy.entry("Short", strategy.short)
    strategy.exit("Short Exit", "Short", stop=close + atrVal * slMult, limit=close - atrVal * tpMult)
"#;

/// (what it is called, what is asked for)
pub const IDEAS: [(&str, &str); 6] = [
    (
        "Break of structure, strong close",
        "BOS breakout 20 bars with strong close, London session and 2.5R target",
    ),
    (
        "Liquidity sweep with the H1 trend",
        "Liquidity sweep 20 bar reversal with H1 trend filter and 2.5R target",
    ),
    (
        "EMA 9 and 21 with VWAP",
        "EMA 9 and 21 crossover strategy with VWAP confirmation, 1.5 ATR stop and 3R target",
    ),
    (
        "Averages and VWAP, to look at",
        "Chart indicator plotting EMA 20, 50, 200, VWAP and 20 bar levels",
    ),
    (
        "Squeeze breakout",
        "Bollinger Keltner squeeze breakout strategy with 1.5 ATR stop and 3R target",
    ),
    (
        "SuperTrend over the 200 EMA",
        "SuperTrend factor 3 ATR 10 trend follower above 200 EMA",
    ),
];

pub const AUDIENCES: [(&str, &str); 4] = [
    ("private", "Only me"),
    ("followers", "My followers"),
    ("brand", "Brand members"),
    ("public", "Everyone"),
];
pub const TIERS: [(&str, &str); 3] = [
    ("open", "Open, anyone can read the code"),
    ("protected", "Closed, the code stays hidden"),
    ("paid", "Paid"),
];

pub fn audience(key: &str) -> String {
    AUDIENCES
        .iter()
        .find(|a| a.0 == key)
        .map_or_else(|| key.into(), |a| a.1.into())
}

pub fn tier(s: &Value) -> String {
    let cents = num(s, "price_cents");
    match text(s, "access_tier").as_str() {
        "paid" if cents > 0.0 => format!("Paid, ${:.2}", cents / 100.0),
        "paid" => "Paid".into(),
        "protected" => "Closed code".into(),
        "invite_only" => "By invitation".into(),
        _ => "Open code".into(),
    }
}

pub fn kind(s: &Value) -> &'static str {
    if text(s, "kind") == "strategy" {
        "Strategy"
    } else {
        "Indicator"
    }
}

/// "4.6 out of 5, 12 boosts, on 40 members' charts".
pub fn standing(s: &Value) -> String {
    let (rating, boosts, on) = (
        num(s, "avg_rating"),
        int(s, "boosts"),
        int(s, "install_count"),
    );
    let mut all = vec![];
    if rating > 0.0 {
        all.push(format!("{rating:.1} out of 5"));
    }
    if boosts > 0 {
        all.push(format!(
            "{boosts} {}",
            if boosts == 1 { "boost" } else { "boosts" }
        ));
    }
    if on > 0 {
        all.push(format!(
            "on {on} {} charts",
            if on == 1 { "member’s" } else { "members’" }
        ));
    }
    if s["verified_backtest"].is_object() {
        all.push("✓ checked test".into());
    }
    all.join(", ")
}

pub fn repaints(chart: &Value) -> String {
    let w = words(chart, "repaint_warnings");
    if w.is_empty() {
        "It does not change its past signals.".into()
    } else {
        format!("▲ It may change its past signals: {}", w.join(" "))
    }
}

/// The strategy an account's engine runs from this script: it only tells until
/// its owner says otherwise.
pub fn as_strategy(
    id: &str,
    title: &str,
    source: &str,
    inputs: &Value,
    symbol: &str,
    tf: &str,
) -> Value {
    json!({
        "id": id, "name": title.chars().take(60).collect::<String>(), "enabled": true, "alert": true, "symbols": [symbol], "timeframe": tf, "risk_pct": 0.5, "tp_r": 2.0,
        "stop": { "mode": "last_swing", "pad_atr": 0.25 }, "entry": { "kind": "pine", "source": source, "inputs": inputs },
    })
}

/// What a test came to, in lines to show: (name, value).
pub fn figures(r: &Value) -> Vec<(&'static str, String)> {
    let pct = |v: f64| {
        if v >= 0.05 {
            format!("▲ +{v:.1}%")
        } else if v <= -0.05 {
            format!("▼ −{:.1}%", v.abs())
        } else {
            "0.0%".into()
        }
    };
    vec![
        (
            "Result",
            format!(
                "{} ({})",
                super::money::format(num(r, "net_profit"), "", true),
                pct(num(r, "return_pct"))
            ),
        ),
        ("Trades", int(r, "total_trades").to_string()),
        ("Won", format!("{:.1}%", num(r, "win_rate_pct"))),
        ("Won ÷ lost", format!("{:.2}", num(r, "profit_factor"))),
        (
            "Largest drop",
            format!("−{:.1}%", num(r, "max_drawdown_pct").abs()),
        ),
        ("Sharpe", format!("{:.2}", num(r, "sharpe_daily"))),
        ("Sortino", format!("{:.2}", num(r, "sortino_daily"))),
    ]
}

/// The money through a test, however the engine wrote its points.
pub fn equity(r: &Value) -> Vec<f64> {
    r.get("equity_curve")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            p.as_f64()
                .or_else(|| p.get(1).and_then(Value::as_f64))
                .or_else(|| num_opt(p, "equity"))
        })
        .collect()
}

/// Whether it has something for a pane under the candles.
pub fn draws_below(chart: &Value) -> bool {
    let overlay = flag_or(chart, "overlay", true);
    !overlay
        || list(chart, "plots")
            .into_iter()
            .any(|p| !flag_or(p, "overlay", overlay))
}

pub fn is_strategy(chart: &Value) -> bool {
    flag(chart, "is_strategy")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::studies::tests::bars;

    fn script(id: &str) -> Script {
        Script {
            id: id.into(),
            title: id.into(),
            source: "x".into(),
            inputs: json!({}),
            enabled: true,
            overlay: true,
        }
    }

    #[test]
    fn a_script_taken_off_is_kept_and_one_saved_twice_is_one() {
        let mut s = Shelf::default();
        s.save(script("a")).unwrap();
        s.save(Script {
            source: "y".into(),
            ..script("a")
        })
        .unwrap();
        assert_eq!((s.on.len(), s.on[0].source.as_str()), (1, "y"));
        s.take_off("a");
        assert!(s.on.is_empty() && s.find("a").is_some());
        s.save(script("a")).unwrap();
        assert!(s.off.is_empty());
        for i in 0..MOST {
            let _ = s.save(script(&format!("n{i}")));
        }
        assert_eq!(s.on.len(), MOST);
        assert!(s.save(script("more")).is_err());
        let v = Value::Array(s.on.iter().map(Script::to_json).collect());
        assert_eq!(
            Shelf::read(&v, &v),
            Shelf {
                on: s.on.clone(),
                off: vec![]
            }
        );
        s.delete("a");
        assert!(s.find("a").is_none());
    }

    #[test]
    fn names_and_numbers() {
        assert_eq!(id_for("EMA  Cross (9/21)", "r"), "pine-ema-cross-9-21");
        assert_eq!(id_for("…", "r"), "pine-r");
        assert_eq!(
            (hub_id(&id_of(7)), hub_id("pine-x"), hub_id("hub-x")),
            (Some(7), None, None)
        );
        assert_eq!(colour_of("#11223380"), Some((0x112233, 128.0 / 255.0)));
        assert_eq!(colour_of("#12345é"), None);
        let i = Input {
            name: "n".into(),
            kind: "int".into(),
            value: json!(3),
            options: vec![],
        };
        assert_eq!(
            (i.typed("4"), i.typed("4.5"), i.typed("x")),
            (Some(json!(4)), None, None)
        );
    }

    #[test]
    fn the_starter_runs_draws_and_can_be_tested() {
        let b = bars(400);
        let r = run(STARTER, &json!({}), "XAUUSD", "M15", &b);
        assert_eq!(problem_in(&r), None, "{r}");
        assert!(is_strategy(&r));
        let d = drawn("a", "A", &r, &b);
        assert_eq!(d.len(), 1, "it draws on the candles only");
        assert_eq!((d[0].key.as_str(), d[0].lines.len()), ("script:a", 2));
        assert!(d[0].lines[0][399].is_finite() && d[0].colours[0].is_some());
        assert!(inputs(&r, &json!({})).iter().any(|i| i.number()));
        // Its own numbers are used.
        let name = inputs(&r, &json!({}))[0].name.clone();
        let own = json!({ name.as_str(): 50 });
        assert_eq!(inputs(&r, &own)[0].value, 50);
        let r2 = run(STARTER, &own, "XAUUSD", "M15", &b);
        assert_ne!(
            drawn("a", "A", &r2, &b)[0].lines[0][399],
            d[0].lines[0][399]
        );
        let t = backtest(
            STARTER,
            &json!({}),
            "XAUUSD",
            "M15",
            &b,
            true,
            10_000.0,
            0.25,
        );
        assert_eq!(problem_in(&t["chart"]), None);
        assert!(int(&t["report"], "total_trades") > 0, "{}", t["report"]);
        assert!(equity(&t["report"]).len() > 1);
    }

    #[test]
    fn a_pane_script_and_a_broken_one() {
        let b = bars(200);
        let r = run("//@version=5\nindicator(\"Mine\", overlay=false)\nplot(ta.rsi(close, 14))\nhline(70)\n", &json!({}), "XAUUSD", "M15", &b);
        let d = drawn("p", "", &r, &b);
        assert_eq!(d.len(), 1);
        assert_eq!(
            (d[0].own_pane, d[0].levels.as_slice(), d[0].name.as_str()),
            (true, &[70.0][..], "Mine")
        );
        assert!(d[0].lines[0][199].is_finite());
        let bad = run(
            "//@version=5\nindicator(\"x\")\nplot(nope(\n",
            &json!({}),
            "XAUUSD",
            "M15",
            &b,
        );
        assert!(problem_in(&bad).is_some());
        assert!(drawn("p", "", &bad, &b).is_empty());
        assert_eq!(
            problem_in(&json!({ "error": { "line": 3, "message": "odd" } })).as_deref(),
            Some("Line 3: odd")
        );
    }

    #[test]
    fn everything_a_script_can_put_on_a_chart() {
        let b = bars(3);
        let c = json!({
            "title": "T", "overlay": true,
            "plots": [{ "style": "line", "color": "#00000000", "points": [[0, 1]] }],
            "hlines": [{ "price": 5, "title": "L" }],
            "shapes": [{ "time": 900, "shape": "shape_triangle_up", "location": "location.belowbar", "text": "in" }, { "time": 7, "shape": "x" }],
            "labels": [{ "time": 1800, "price": 9, "text": "hi" }],
            "lines": [{ "t1": 0, "p1": 1, "t2": 900, "p2": 2 }, { "t1": 99999, "p1": 1, "t2": 99999, "p2": 2 }],
            "boxes": [{ "t1": 0, "t2": 900, "top": 3, "bottom": 1 }],
            "bgcolors": [{ "time": 0, "color": "#FF0000FF" }],
            "barcolors": [{ "time": 0, "color": "#00FF00" }],
            "tables": [{ "position": "top_right", "cells": [{ "row": 1, "col": 0, "text": "a" }] }],
        });
        let d = drawn("x", "", &c, &b);
        assert_eq!(d.len(), 1);
        let x = d[0].extra.as_ref().unwrap();
        assert!(d[0].lines.is_empty(), "a see-through line is hidden");
        assert_eq!(
            (
                x.marks.len(),
                x.segments.len(),
                d[0].zones.len(),
                x.backs[0].2,
                x.bars[&0],
                x.tables[0].rows.len()
            ),
            (2, 1, 1, 0.35, 0x00FF00, 2)
        );
        assert_eq!(
            (x.marks[0].up, x.marks[0].under, x.marks[0].price),
            (Some(true), true, b[1].low)
        );
        assert_eq!(x.levels[0].1, "L");
    }
}
