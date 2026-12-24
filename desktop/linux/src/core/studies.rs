//! The engine's studies: every app lists the same ones and draws the same numbers.

use serde_json::{json, Value};
use std::ffi::{CStr, CString};
use std::sync::OnceLock;

use super::json::{flag, int, list, num, num_opt, text, words};
use super::markets::{bar_json, Bar};
use super::money::plain;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub key: String,
    pub name: String,
    pub about: String,
    pub group: String,
    pub own_pane: bool,
    pub listed: bool,
    pub spec: Value,
}

/// Every study this build's engine draws.
pub fn catalogue() -> &'static [Info] {
    static ALL: OnceLock<Vec<Info>> = OnceLock::new();
    ALL.get_or_init(|| {
        let raw = talyon_desktop_ffi::gd_desktop_study_catalogue();
        let mut all = usual_ones();
        for i in read_catalogue(&take(raw)) {
            if !all.iter().any(|a| a.key == i.key) {
                all.push(i);
            }
        }
        all
    })
}

/// The ones every chart has had from the start. The engine draws them too, but
/// its list leaves them out; their keys are how every app saves them.
fn usual_ones() -> Vec<Info> {
    let one = |key: &str, name: &str, about: &str, group: &str, own_pane: bool, spec: Value| Info {
        key: key.into(),
        name: name.into(),
        about: about.into(),
        group: group.into(),
        own_pane,
        listed: true,
        spec,
    };
    vec![
        one(
            "ema20",
            "EMA 20",
            "An average that follows the price closely",
            "Averages",
            false,
            json!({"kind": "ema", "period": 20}),
        ),
        one(
            "ema50",
            "EMA 50",
            "The medium trend",
            "Averages",
            false,
            json!({"kind": "ema", "period": 50}),
        ),
        one(
            "ema200",
            "EMA 200",
            "The long trend",
            "Averages",
            false,
            json!({"kind": "ema", "period": 200}),
        ),
        one(
            "sma20",
            "SMA 20",
            "The plain average of 20 closes",
            "Averages",
            false,
            json!({"kind": "sma", "period": 20}),
        ),
        one(
            "vwap",
            "Day's average price",
            "The day's average, weighted by volume",
            "Averages",
            false,
            json!({"kind": "session_vwap"}),
        ),
        one(
            "bollinger",
            "Bollinger bands",
            "An average with two deviations either side",
            "Bands",
            false,
            json!({"kind": "bollinger", "period": 20, "deviations": 2.0}),
        ),
        one(
            "rsi",
            "RSI 14",
            "How strong recent rises are against falls",
            "Momentum",
            true,
            json!({"kind": "rsi", "period": 14}),
        ),
        one(
            "macd",
            "MACD",
            "A fast average less a slow one",
            "Momentum",
            true,
            json!({"kind": "macd", "fast": 12, "slow": 26, "signal": 9}),
        ),
    ]
}

/// How the lines of [`usual_ones`] are drawn: roles, levels and a fixed range.
fn usual_look(key: &str) -> (&'static [&'static str], &'static [f64], Option<(f64, f64)>) {
    match key {
        "bollinger" => (&["middle", "upper", "lower"], &[], None),
        "rsi" => (&["main"], &[30.0, 70.0], Some((0.0, 100.0))),
        "macd" => (&["main", "signal", "histogram"], &[], None),
        _ => (&["main"], &[], None),
    }
}

fn take(raw: *mut std::ffi::c_char) -> Value {
    if raw.is_null() {
        return Value::Null;
    }
    // SAFETY: the library hands over a valid, zero-ended string that is ours
    // until it is given back, once, below.
    let v =
        unsafe { serde_json::from_slice(CStr::from_ptr(raw).to_bytes()).unwrap_or(Value::Null) };
    talyon_desktop_ffi::gd_desktop_string_free(raw);
    v
}

/// Asks one of the engine's own questions, JSON in and out.
pub fn engine(
    f: extern "C" fn(*const std::ffi::c_char) -> *mut std::ffi::c_char,
    request: &Value,
) -> Value {
    CString::new(request.to_string()).map_or(Value::Null, |c| take(f(c.as_ptr())))
}

fn read_catalogue(v: &Value) -> Vec<Info> {
    list(v, "studies")
        .into_iter()
        .map(|s| Info {
            key: text(s, "key"),
            name: text(s, "name"),
            about: text(s, "about"),
            group: text(s, "group"),
            own_pane: text(s, "pane") == "sub",
            listed: flag(s, "listed"),
            spec: s.get("spec").cloned().unwrap_or(Value::Null),
        })
        .collect()
}

pub fn info(key: &str) -> Option<&'static Info> {
    catalogue().iter().find(|i| i.key == key)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Zone {
    pub name: String,
    pub start: i64,
    pub end: i64,
    pub high: f64,
    pub low: f64,
}

/// A study worked out for one set of candles: a value per candle and line, NaN
/// where there is none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawn {
    pub key: String,
    pub name: String,
    pub own_pane: bool,
    pub lines: Vec<Vec<f64>>,
    pub roles: Vec<String>,
    pub zones: Vec<Zone>,
    pub flags: Vec<Option<bool>>,
    pub levels: Vec<f64>,
    pub range: Option<(f64, f64)>,
    /// The colour and width a script gave each of its lines.
    pub colours: Vec<Option<u32>>,
    pub widths: Vec<f64>,
    pub extra: Option<Box<super::scripts::Extra>>,
}

impl Drawn {
    pub fn role(&self, line: usize) -> &str {
        self.roles.get(line).map_or("main", String::as_str)
    }

    pub fn at(&self, line: usize, i: usize) -> f64 {
        self.lines
            .get(line)
            .and_then(|l| l.get(i))
            .copied()
            .unwrap_or(f64::NAN)
    }

    /// The fixed scale, or what is on screen with the levels that belong to it.
    pub fn scale(&self, from: usize, to: usize) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for line in &self.lines {
            for v in line
                .iter()
                .take(to + 1)
                .skip(from)
                .filter(|v| v.is_finite())
            {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
        }
        if lo > hi {
            return None;
        }
        if let Some(r) = self.range.filter(|r| r.1 > r.0) {
            return Some(r);
        }
        let zero = self.roles.iter().any(|r| r == "histogram").then_some(0.0);
        for v in self.levels.iter().copied().chain(zero) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if hi > lo {
            return Some((lo, hi));
        }
        let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.01 };
        Some((lo - pad, hi + pad))
    }
}

/// Works out these studies, each with the member's own settings where they
/// have any. One the engine cannot draw costs only itself.
pub fn compute(bars: &[Bar], keys: &[String], settings: &Value) -> Vec<Drawn> {
    if bars.is_empty() || keys.is_empty() {
        return Vec::new();
    }
    let specs: Vec<Value> = keys
        .iter()
        .map(|k| engine_spec(k, spec_of(settings, k)))
        .collect();
    let request = json!({ "bars": bars.iter().map(bar_json).collect::<Vec<_>>(), "specs": specs });
    let answer = engine(talyon_desktop_ffi::gd_desktop_compute_studies, &request);
    let failed: Vec<i64> = list(&answer, "failed")
        .into_iter()
        .map(|f| int(f, "index"))
        .collect();
    let good = keys
        .iter()
        .enumerate()
        .filter(|(i, _)| !failed.contains(&(*i as i64)))
        .map(|(_, k)| k);
    let mut drawn = read(&answer);
    // Named by what was asked for: three averages are one kind to the engine.
    for (d, key) in drawn.iter_mut().zip(good) {
        d.key = key.clone();
        d.name = name_of(settings, key);
        if d.roles.is_empty() {
            let (roles, levels, range) = usual_look(key);
            d.roles = roles.iter().map(|r| r.to_string()).collect();
            d.levels = levels.to_vec();
            d.range = range;
            d.lines.truncate(roles.len());
        }
    }
    drawn
}

/// The engine's own words for a setting the apps save under another name.
fn engine_spec(key: &str, mut spec: Value) -> Value {
    match key {
        "bollinger" => {
            json!({ "kind": "bollinger", "period": spec["period"], "stddev": spec["deviations"] })
        }
        "vwap" => json!({ "kind": "session_vwap", "weekly": false, "band_mult": 1.0 }),
        _ if spec.get("kind").is_none() => json!({ "key": key }),
        _ => spec.take(),
    }
}

fn read(v: &Value) -> Vec<Drawn> {
    let numbers = |v: Option<&Value>| -> Vec<f64> {
        v.and_then(Value::as_array)
            .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())
            .unwrap_or_default()
    };
    list(v, "studies")
        .into_iter()
        .map(|s| Drawn {
            key: text(s, "key"),
            name: text(s, "name"),
            own_pane: text(s, "pane") == "sub",
            lines: list(s, "lines")
                .into_iter()
                .map(|l| numbers(l.get("values")))
                .collect(),
            roles: words(s, "roles"),
            zones: list(s, "boxes")
                .into_iter()
                .map(|b| Zone {
                    name: text(b, "name"),
                    start: int(b, "start_time"),
                    end: int(b, "end_time"),
                    high: num(b, "high"),
                    low: num(b, "low"),
                })
                .collect(),
            flags: s
                .get("flags")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(Value::as_bool).collect())
                .unwrap_or_default(),
            levels: numbers(s.get("levels"))
                .into_iter()
                .filter(|v| v.is_finite())
                .collect(),
            range: match numbers(s.get("range"))[..] {
                [a, b] => Some((a, b)),
                _ => None,
            },
            ..Drawn::default()
        })
        .collect()
}

// ---- what a study is set to ----

const FRACTIONS: [&str; 7] = [
    "multiplier",
    "deviations",
    "step",
    "max_step",
    "bb_mult",
    "kc_mult",
    "tolerance",
];
pub const MODES: [&str; 3] = ["classic", "fibonacci", "camarilla"];

fn label(name: &str) -> String {
    match name {
        "period" | "k_period" => "Length, in candles",
        "multiplier" => "Distance, in ATRs",
        "deviations" => "Width, in deviations",
        "max_step" => "Largest step",
        "fast" => "Fast length",
        "slow" => "Slow length",
        "signal" | "d_period" => "Signal length",
        "tenkan" => "Conversion line",
        "kijun" => "Base line",
        "senkou_b" => "Second cloud line",
        "bb_period" => "Bollinger length",
        "bb_mult" => "Bollinger width",
        "kc_period" => "Keltner length",
        "kc_mult" => "Keltner width",
        "smooth" | "k_smooth" => "Smoothing",
        "d_smooth" => "Signal smoothing",
        "rsi_period" => "RSI length",
        "stoch_period" => "Stochastic length",
        "width" => "Candles each side of a turn",
        "tolerance" => "How close counts as equal, in ATRs",
        "mode" => "How they are worked out",
        "weekly" => "Weekly instead of daily",
        _ => return super::json::capital(&name.replace('_', " ")),
    }
    .into()
}

/// One setting of a study, as its form shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub value: Value,
}

fn usual(key: &str) -> Value {
    info(key).map_or_else(|| json!({}), |i| i.spec.clone())
}

fn usable(name: &str, usual: &Value, value: &Value) -> bool {
    if usual.is_boolean() {
        return value.is_boolean();
    }
    if usual.is_string() {
        return name == "mode" && value.as_str().is_some_and(|v| MODES.contains(&v));
    }
    let Some(n) = value.as_f64().filter(|n| *n > 0.0) else {
        return false;
    };
    if FRACTIONS.contains(&name) {
        n <= 100.0
    } else {
        n.fract() == 0.0 && n <= 500.0
    }
}

/// The study's spec with the member's own numbers in it; one that cannot be
/// used stays at its usual.
pub fn spec_of(all: &Value, key: &str) -> Value {
    let mut spec = usual(key);
    if let (Some(s), Some(own)) = (
        spec.as_object_mut(),
        all.get(key).and_then(Value::as_object),
    ) {
        for (name, was) in s.iter_mut().filter(|(n, _)| *n != "kind") {
            if let Some(v) = own.get(name).filter(|v| usable(name, was, v)) {
                *was = v.clone();
            }
        }
    }
    spec
}

pub fn fields(all: &Value, key: &str) -> Vec<Field> {
    spec_of(all, key)
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(n, v)| *n != "kind" && !v.is_object() && !v.is_array())
        .map(|(n, v)| Field {
            name: n.clone(),
            label: label(n),
            value: v.clone(),
        })
        .collect()
}

/// Changes one setting. Only what differs from the usual is kept. False when
/// that value cannot be used.
pub fn set(all: &mut Value, key: &str, name: &str, value: Value) -> bool {
    let usual = usual(key);
    let Some(was) = usual.get(name).filter(|w| usable(name, w, &value)) else {
        return false;
    };
    if !all.is_object() {
        *all = json!({});
    }
    let same = match (was.as_f64(), value.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => *was == value,
    };
    let map = all.as_object_mut().expect("made an object above");
    let own = map.entry(key.to_string()).or_insert_with(|| json!({}));
    if let Some(o) = own.as_object_mut() {
        o.shift_remove(name);
        if !same {
            o.insert(name.into(), value);
        }
        if o.is_empty() {
            map.shift_remove(key);
        }
    }
    true
}

/// Its name with the length it has now: "RSI 21".
pub fn name_of(all: &Value, key: &str) -> String {
    if key == "volume" {
        return "Volume".into();
    }
    let name = info(key).map_or(key, |i| i.name.as_str()).to_string();
    match num_opt(&spec_of(all, key), "period").filter(|_| all.get(key).is_some()) {
        // "EMA 20" set to 34 is "EMA 34", never "EMA 20 (34)".
        Some(p) => format!(
            "{} {}",
            name.trim_end_matches(|c: char| c.is_ascii_digit())
                .trim_end(),
            plain(p)
        ),
        None => name,
    }
}

/// Enough figures to read whether the value is 1.0842 or 54,000.
pub fn value(v: f64) -> String {
    let digits = match v.abs() {
        s if s >= 1000.0 || s == 0.0 => 0,
        s if s >= 10.0 => 1,
        s if s >= 0.1 => 2,
        _ => 5,
    };
    let sign = if v < 0.0 { "-" } else { "" };
    format!("{sign}{}", super::money::grouped(v, digits))
}

/// Volume at each price, from the candles shown: each candle's volume is
/// shared evenly over the prices it covered, so it is an estimate.
pub fn volume_at_price(bars: &[Bar], low: f64, high: f64, rows: usize) -> Vec<f64> {
    let mut out = vec![0.0; rows.max(1)];
    if !(high > low) {
        return out;
    }
    let step = (high - low) / out.len() as f64;
    let last = out.len() - 1;
    for b in bars
        .iter()
        .filter(|b| b.volume > 0.0 && b.high >= low && b.low <= high)
    {
        let row = |p: f64| (((p - low) / step).max(0.0) as usize).min(last);
        let (from, to) = (row(b.low), row(b.high));
        let share = b.volume / (to - from + 1) as f64;
        out[from..=to].iter_mut().for_each(|v| *v += share);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let c = 100.0 + (i as f64 / 5.0).sin() * 10.0;
                Bar {
                    time: i as i64 * 900,
                    open: c - 1.0,
                    high: c + 2.0,
                    low: c - 2.0,
                    close: c,
                    volume: 10.0,
                }
            })
            .collect()
    }

    #[test]
    fn every_listed_study_is_drawn_by_this_engine() {
        assert!(catalogue().len() > 10);
        let keys: Vec<String> = catalogue()
            .iter()
            .filter(|i| i.listed)
            .map(|i| i.key.clone())
            .collect();
        let drawn = compute(&bars(400), &keys, &json!({}));
        for k in &keys {
            assert!(drawn.iter().any(|d| d.key == *k), "{k} is not drawn");
        }
    }

    #[test]
    fn a_study_keeps_only_what_differs_from_its_usual() {
        let key = catalogue()
            .iter()
            .find(|i| i.spec.get("period").is_some())
            .unwrap()
            .key
            .clone();
        let usual = usual(&key)["period"].clone();
        let mut all = json!({});
        assert!(set(&mut all, &key, "period", json!(33)));
        assert_eq!(all[&key], json!({"period": 33}));
        assert!(name_of(&all, &key).ends_with(" 33"));
        assert_eq!(spec_of(&all, &key)["period"], 33);
        assert!(!compute(&bars(100), &[key.clone()], &all).is_empty());
        for bad in [json!(0), json!(1.5), json!(501), json!("x")] {
            assert!(!set(&mut all, &key, "period", bad));
        }
        assert!(set(&mut all, &key, "period", usual));
        assert_eq!(all, json!({}));
    }

    #[test]
    fn a_pane_fits_its_values_and_its_levels() {
        let mut d = Drawn {
            lines: vec![vec![f64::NAN, 40.0, 60.0]],
            levels: vec![30.0, 70.0],
            ..Drawn::default()
        };
        assert_eq!(d.scale(0, 2), Some((30.0, 70.0)));
        d.range = Some((0.0, 100.0));
        assert_eq!(d.scale(0, 2), Some((0.0, 100.0)));
        assert_eq!(d.scale(0, 0), None);
    }

    #[test]
    fn volume_is_shared_over_the_prices_it_covered() {
        let b = [
            Bar {
                low: 0.0,
                high: 10.0,
                volume: 10.0,
                ..Bar::default()
            },
            Bar {
                low: 0.0,
                high: 1.0,
                volume: 4.0,
                ..Bar::default()
            },
        ];
        let v = volume_at_price(&b, 0.0, 10.0, 5);
        assert_eq!(v, [6.0, 2.0, 2.0, 2.0, 2.0]);
        assert_eq!(value(54_000.4), "54,000");
        assert_eq!(value(-1.234), "-1.23");
    }
}
