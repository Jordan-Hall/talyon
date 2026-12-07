//! The script vocabulary: the only host functions a script can call, and the
//! sandboxed engine that holds them. docs/SCRIPTS.md describes each one.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use rhai::packages::{
    ArithmeticPackage, BasicArrayPackage, BasicFnPackage, BasicIteratorPackage, BasicMapPackage,
    BasicMathPackage, BasicStringPackage, LogicPackage, MoreStringPackage, Package,
};
use rhai::{
    Array, Dynamic, Engine, EvalAltResult, FLOAT, INT, ImmutableString, Map, Module,
    OptimizationLevel, Scope, Shared,
};
use serde_json::Value;

use super::{Drawing, InputSpec, Limits, MAX_LENGTH, Plot, ta};
use crate::model::Bar;
use crate::timeframe::Timeframe;

/// Every host function a script may call, by name. Nothing else is
/// registered (tests hold the engine to this list), beyond Rhai's own
/// language: arithmetic, comparisons, strings, arrays, maths and loops.
pub const VOCABULARY: &[&str] = &[
    // studies
    "sma",
    "ema",
    "rma",
    "rsi",
    "atr",
    "tr",
    "highest",
    "lowest",
    "stdev",
    "vwap",
    "crossover",
    "crossunder",
    "change",
    // values
    "na",
    "nz",
    "ago",
    // bar time (never the clock)
    "hour",
    "minute",
    "weekday",
    "day_start",
    "week_start",
    // inputs
    "input_int",
    "input_float",
    "input_bool",
    "input_colour",
    "input_color",
    // outputs: drawings and plots only
    "plot",
    "hline",
    "alert_level",
    "hray",
    "line",
    "ray",
    "zone",
    "label",
];

/// Series arithmetic, element by element (`close - open`, `sma(close, 20) * 2`).
pub const OPERATORS: &[&str] = &["+", "-", "*", "/"];

/// The names a script is given, besides the functions.
pub const SERIES: &[&str] = &["open", "high", "low", "close", "volume", "time"];
const VALUES: &[&str] = &[
    "bar_count",
    "symbol",
    "timeframe",
    "tf_seconds",
    "color",
    "colour",
];

/// The colours a script may name as `color.red` (or `colour.red`).
pub const PALETTE: &[(&str, &str)] = &[
    ("red", "#F23645"),
    ("green", "#089981"),
    ("blue", "#2962FF"),
    ("orange", "#FF9800"),
    ("yellow", "#FFEB3B"),
    ("purple", "#9C27B0"),
    ("teal", "#00897B"),
    ("aqua", "#00BCD4"),
    ("lime", "#00E676"),
    ("maroon", "#880E4F"),
    ("navy", "#311B92"),
    ("fuchsia", "#E040FB"),
    ("olive", "#808000"),
    ("silver", "#B2B5BE"),
    ("gray", "#787B86"),
    ("grey", "#787B86"),
    ("white", "#FFFFFF"),
    ("black", "#363A45"),
    ("gold", "#E0B25C"),
];

const MAX_LOG_LINES: usize = 100;
const MAX_LOG_CHARS: usize = 200;
const MAX_TEXT_CHARS: usize = 200;
const MAX_NAME_CHARS: usize = 60;
/// 2000-01-01 to 2100-01-01, as the hub accepts.
const TIME_RANGE: std::ops::RangeInclusive<i64> = 946_684_800..=4_102_444_800;
const MAX_PRICE: f64 = 1e9;

type RR<T> = Result<T, Box<EvalAltResult>>;

fn fail<T>(message: impl Into<String>) -> RR<T> {
    Err(message.into().into())
}

// ---- one run's context ----------------------------------------------------------

#[derive(Default)]
pub(super) struct State {
    pub plots: Vec<Plot>,
    pub drawings: Vec<Drawing>,
    pub inputs: Vec<InputSpec>,
    pub log: Vec<String>,
    pub operations: u64,
}

struct Inner {
    bars: Vec<Bar>,
    symbol: String,
    tf: String,
    given: BTreeMap<String, Value>,
    limits: Limits,
    operations: AtomicU64,
    state: Mutex<State>,
}

#[derive(Clone)]
pub(super) struct Ctx(Arc<Inner>);

impl Ctx {
    pub fn new(
        bars: &[Bar],
        symbol: &str,
        tf: &str,
        given: BTreeMap<String, Value>,
        limits: Limits,
    ) -> Ctx {
        Ctx(Arc::new(Inner {
            bars: bars.to_vec(),
            symbol: symbol.to_string(),
            tf: tf.trim().to_uppercase(),
            given,
            limits,
            operations: AtomicU64::new(0),
            state: Mutex::new(State::default()),
        }))
    }

    /// What the run made.
    pub fn take(&self) -> State {
        let mut s = std::mem::take(&mut *self.state());
        s.operations = self.0.operations.load(Ordering::Relaxed);
        s
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn n(&self) -> usize {
        self.0.bars.len()
    }

    fn series_of(&self, pick: impl Fn(&Bar) -> f64) -> Vec<f64> {
        self.0.bars.iter().map(pick).collect()
    }

    fn last_time(&self) -> i64 {
        self.0.bars.last().map(|b| b.time).unwrap_or(0)
    }
}

// ---- values in and out ----------------------------------------------------------

fn num(d: &Dynamic, what: &str) -> RR<f64> {
    if let Some(f) = d.clone().try_cast::<FLOAT>() {
        Ok(f)
    } else if let Some(i) = d.clone().try_cast::<INT>() {
        Ok(i as f64)
    } else if d.is_unit() {
        Ok(f64::NAN)
    } else {
        fail(format!("{what} must be a number, not {}", d.type_name()))
    }
}

/// A series argument: an array of numbers, or one number for every bar.
fn series(ctx: &Ctx, d: &Dynamic, what: &str) -> RR<Vec<f64>> {
    if d.is_array() {
        let a = d.read_lock::<Array>().expect("an array");
        a.iter().map(|v| num(v, what)).collect()
    } else {
        Ok(vec![num(d, what)?; ctx.n()])
    }
}

fn length(d: &Dynamic, what: &str) -> RR<usize> {
    let v = num(d, what)?;
    if v.fract() != 0.0 || !(1.0..=MAX_LENGTH as f64).contains(&v) {
        return fail(format!(
            "{what} must be a whole number from 1 to {MAX_LENGTH}"
        ));
    }
    Ok(v as usize)
}

fn out(v: Vec<f64>) -> Array {
    v.into_iter().map(Dynamic::from_float).collect()
}

fn out_bools(v: Vec<bool>) -> Array {
    v.into_iter().map(Dynamic::from_bool).collect()
}

/// Two series of the same length; a number stands for itself at every bar.
fn pair(ctx: &Ctx, a: &Dynamic, b: &Dynamic, what: &str) -> RR<(Vec<f64>, Vec<f64>)> {
    let len = |d: &Dynamic| d.read_lock::<Array>().map(|a| a.len());
    let n = len(a).or_else(|| len(b)).unwrap_or(ctx.n());
    let one = |d: &Dynamic| {
        if d.is_array() {
            series(ctx, d, what)
        } else {
            Ok(vec![num(d, what)?; n])
        }
    };
    let (a, b) = (one(a)?, one(b)?);
    if a.len() != b.len() {
        return fail(format!(
            "{what} needs two series of the same length ({} and {})",
            a.len(),
            b.len()
        ));
    }
    Ok((a, b))
}

fn time_of(d: &Dynamic, what: &str) -> RR<Option<i64>> {
    let t = num(d, what)?;
    if t.is_nan() {
        return Ok(None);
    }
    let t = t as i64;
    if !TIME_RANGE.contains(&t) {
        return fail(format!(
            "{what} must be a bar time in unix seconds (2000 to 2100), not {t}"
        ));
    }
    Ok(Some(t))
}

fn price_of(d: &Dynamic, what: &str) -> RR<Option<f64>> {
    let p = num(d, what)?;
    if p.is_nan() {
        return Ok(None);
    }
    if !p.is_finite() || p <= 0.0 || p >= MAX_PRICE {
        return fail(format!(
            "{what} {p} cannot be drawn: a price is above 0 and below 1e9"
        ));
    }
    Ok(Some(p))
}

/// Plain text: bounded, no control characters and none that reorder text.
pub(super) fn check_text(text: &str, max: usize, what: &str) -> RR<()> {
    if text.chars().count() > max {
        return fail(format!("{what} is at most {max} characters"));
    }
    let reorders = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if text.chars().any(|c| c.is_control() || reorders(c)) {
        return fail(format!(
            "{what} may not hold control characters or line breaks"
        ));
    }
    Ok(())
}

fn text_of(d: &Dynamic, what: &str) -> RR<String> {
    let s = if d.is_unit() {
        String::new()
    } else {
        d.to_string()
    };
    check_text(&s, MAX_TEXT_CHARS, what)?;
    Ok(s)
}

pub(super) fn valid_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn colour_of(d: &Dynamic) -> RR<Option<String>> {
    if d.is_unit() {
        return Ok(None);
    }
    let s = d.to_string();
    if valid_colour(&s) {
        Ok(Some(s.to_uppercase()))
    } else {
        fail(format!("colour must be #RRGGBB, like #E0B25C, not {s:?}"))
    }
}

// ---- studies ------------------------------------------------------------------

fn register_studies(e: &mut Engine, ctx: &Ctx) {
    fn windowed(e: &mut Engine, ctx: &Ctx, name: &'static str, f: fn(&[f64], usize) -> Vec<f64>) {
        let c = ctx.clone();
        e.register_fn(name, move |src: Dynamic, len: Dynamic| -> RR<Array> {
            Ok(out(f(
                &series(&c, &src, name)?,
                length(&len, &format!("{name}'s length"))?,
            )))
        });
    }
    windowed(e, ctx, "sma", ta::sma);
    windowed(e, ctx, "ema", ta::ema);
    windowed(e, ctx, "rma", ta::rma);
    windowed(e, ctx, "rsi", ta::rsi);
    windowed(e, ctx, "highest", ta::highest);
    windowed(e, ctx, "lowest", ta::lowest);
    windowed(e, ctx, "stdev", ta::stdev);
    windowed(e, ctx, "change", ta::change);
    let c = ctx.clone();
    e.register_fn("change", move |src: Dynamic| -> RR<Array> {
        Ok(out(ta::change(&series(&c, &src, "change")?, 1)))
    });
    let c = ctx.clone();
    e.register_fn("highest", move |len: Dynamic| -> RR<Array> {
        Ok(out(ta::highest(
            &c.series_of(|b| b.high),
            length(&len, "highest's length")?,
        )))
    });
    let c = ctx.clone();
    e.register_fn("lowest", move |len: Dynamic| -> RR<Array> {
        Ok(out(ta::lowest(
            &c.series_of(|b| b.low),
            length(&len, "lowest's length")?,
        )))
    });
    let c = ctx.clone();
    e.register_fn("atr", move |len: Dynamic| -> RR<Array> {
        Ok(out(ta::atr(&c.0.bars, length(&len, "atr's length")?)))
    });
    let c = ctx.clone();
    e.register_fn("tr", move || -> Array { out(ta::true_range(&c.0.bars)) });
    let c = ctx.clone();
    e.register_fn("vwap", move || -> RR<Array> {
        match ta::vwap(&c.0.bars) {
            Some(v) => Ok(out(v)),
            None => fail("these bars carry no volume, so vwap cannot be worked out"),
        }
    });
    for (name, f) in [
        (
            "crossover",
            ta::crossover as fn(&[f64], &[f64]) -> Vec<bool>,
        ),
        ("crossunder", ta::crossunder),
    ] {
        let c = ctx.clone();
        e.register_fn(name, move |a: Dynamic, b: Dynamic| -> RR<Array> {
            let (a, b) = pair(&c, &a, &b, name)?;
            Ok(out_bools(f(&a, &b)))
        });
    }
}

// ---- values ---------------------------------------------------------------------

fn is_na(d: &Dynamic) -> bool {
    d.is_unit() || d.clone().try_cast::<FLOAT>().is_some_and(f64::is_nan)
}

fn register_values(e: &mut Engine) {
    e.register_fn("na", |d: Dynamic| is_na(&d));
    fn nz(d: Dynamic, with: Dynamic) -> Dynamic {
        if d.is_array() {
            let a = d.cast::<Array>();
            return Dynamic::from_array(a.into_iter().map(|v| nz(v, with.clone())).collect());
        }
        if is_na(&d) { with } else { d }
    }
    e.register_fn("nz", |d: Dynamic| nz(d, Dynamic::from_float(0.0)));
    e.register_fn("nz", nz);
    // Pine's close[n]: the value n bars before the latest.
    e.register_fn("ago", |src: Array, n: INT| -> Dynamic {
        let len = src.len() as INT;
        if n < 0 || n >= len {
            Dynamic::from_float(f64::NAN)
        } else {
            src[(len - 1 - n) as usize].clone()
        }
    });
}

fn register_time(e: &mut Engine) {
    fn t(d: &Dynamic) -> RR<i64> {
        let v = num(d, "a time")?;
        if v.is_finite() {
            Ok(v as i64)
        } else {
            fail("a time must be a number of unix seconds")
        }
    }
    e.register_fn("hour", |d: Dynamic| -> RR<INT> {
        Ok(t(&d)?.rem_euclid(86_400) / 3_600)
    });
    e.register_fn("minute", |d: Dynamic| -> RR<INT> {
        Ok(t(&d)?.rem_euclid(3_600) / 60)
    });
    // 1970-01-01 was a Thursday; Monday is 1, Sunday 7.
    e.register_fn("weekday", |d: Dynamic| -> RR<INT> {
        Ok((t(&d)?.div_euclid(86_400) + 3).rem_euclid(7) + 1)
    });
    e.register_fn("day_start", |d: Dynamic| -> RR<INT> {
        let t = t(&d)?;
        Ok(t - t.rem_euclid(86_400))
    });
    e.register_fn("week_start", |d: Dynamic| -> RR<INT> {
        let t = t(&d)?;
        let day = t - t.rem_euclid(86_400);
        Ok(day - (day.div_euclid(86_400) + 3).rem_euclid(7) * 86_400)
    });
}

fn register_operators(e: &mut Engine) {
    fn zip(a: &Array, b: &Array, op: &str, f: fn(f64, f64) -> f64) -> RR<Array> {
        if a.len() != b.len() {
            return fail(format!(
                "`{op}` needs two series of the same length ({} and {})",
                a.len(),
                b.len()
            ));
        }
        a.iter()
            .zip(b)
            .map(|(x, y)| {
                Ok(Dynamic::from_float(f(
                    num(x, "a series value")?,
                    num(y, "a series value")?,
                )))
            })
            .collect()
    }
    fn each(a: &Array, f: impl Fn(f64) -> f64) -> RR<Array> {
        a.iter()
            .map(|x| Ok(Dynamic::from_float(f(num(x, "a series value")?))))
            .collect()
    }
    for (op, f) in [
        ("+", (|x, y| x + y) as fn(f64, f64) -> f64),
        ("-", |x, y| x - y),
        ("*", |x, y| x * y),
        ("/", |x, y| x / y),
    ] {
        e.register_fn(op, move |a: Array, b: Array| zip(&a, &b, op, f));
        e.register_fn(op, move |a: Array, b: FLOAT| each(&a, |x| f(x, b)));
        e.register_fn(op, move |a: Array, b: INT| each(&a, |x| f(x, b as f64)));
        e.register_fn(op, move |a: FLOAT, b: Array| each(&b, |y| f(a, y)));
        e.register_fn(op, move |a: INT, b: Array| each(&b, |y| f(a as f64, y)));
    }
}

// ---- inputs ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Float,
    Bool,
    Colour,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Int => "int",
            Kind::Float => "float",
            Kind::Bool => "bool",
            Kind::Colour => "colour",
        }
    }
    fn describe(self) -> &'static str {
        match self {
            Kind::Int => "a whole number",
            Kind::Float => "a number",
            Kind::Bool => "true or false",
            Kind::Colour => "a colour like #E0B25C",
        }
    }
    /// The JSON value as this kind, if it is one and inside the range.
    fn read(self, v: &Value, min: Option<f64>, max: Option<f64>) -> Option<Value> {
        let in_range = |x: f64| min.is_none_or(|m| x >= m) && max.is_none_or(|m| x <= m);
        match self {
            Kind::Int => v
                .as_f64()
                .filter(|x| x.fract() == 0.0 && x.abs() < 1e15 && in_range(*x))
                .map(|x| Value::from(x as i64)),
            Kind::Float => v
                .as_f64()
                .filter(|x| x.is_finite() && in_range(*x))
                .map(Value::from),
            Kind::Bool => v.as_bool().map(Value::from),
            Kind::Colour => v
                .as_str()
                .filter(|s| valid_colour(s))
                .map(|s| Value::from(s.to_uppercase())),
        }
    }
}

fn to_dynamic(v: &Value) -> Dynamic {
    match v {
        Value::Bool(b) => Dynamic::from_bool(*b),
        Value::Number(n) if n.is_i64() => Dynamic::from_int(n.as_i64().unwrap_or_default()),
        Value::Number(n) => Dynamic::from_float(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Dynamic::from(s.clone()),
        _ => Dynamic::UNIT,
    }
}

impl Ctx {
    fn input(
        &self,
        name: &str,
        kind: Kind,
        default: Value,
        min: Option<f64>,
        max: Option<f64>,
    ) -> RR<Dynamic> {
        if name.trim().is_empty() {
            return fail("an input needs a name");
        }
        check_text(name, 40, "an input's name")?;
        if let (Some(lo), Some(hi)) = (min, max) {
            if lo > hi {
                return fail(format!(
                    "input `{name}`'s smallest value is above its largest"
                ));
            }
        }
        let range = match (min, max) {
            (Some(lo), Some(hi)) => format!(" from {lo} to {hi}"),
            _ => String::new(),
        };
        let default = kind.read(&default, min, max).ok_or_else(|| {
            format!(
                "input `{name}`'s default must be {}{range}",
                kind.describe()
            )
        })?;
        let mut st = self.state();
        if let Some(existing) = st.inputs.iter().find(|i| i.name == name) {
            if existing.kind != kind.name() {
                return fail(format!(
                    "input `{name}` is declared twice as different kinds"
                ));
            }
            return Ok(to_dynamic(&existing.value));
        }
        if st.inputs.len() >= self.0.limits.max_inputs {
            return fail(format!(
                "a script declares at most {} inputs",
                self.0.limits.max_inputs
            ));
        }
        let value = match self.0.given.get(name) {
            None => default.clone(),
            Some(v) => kind.read(v, min, max).ok_or_else(|| {
                format!("input `{name}` must be {}{range}, not {v}", kind.describe())
            })?,
        };
        let d = to_dynamic(&value);
        st.inputs.push(InputSpec {
            name: name.to_string(),
            kind: kind.name(),
            default,
            value,
            min,
            max,
        });
        Ok(d)
    }
}

fn register_inputs(e: &mut Engine, ctx: &Ctx) {
    let c = ctx.clone();
    e.register_fn("input_int", move |name: ImmutableString, default: INT| {
        c.input(&name, Kind::Int, default.into(), None, None)
    });
    let c = ctx.clone();
    e.register_fn(
        "input_int",
        move |name: ImmutableString, default: INT, min: INT, max: INT| {
            c.input(
                &name,
                Kind::Int,
                default.into(),
                Some(min as f64),
                Some(max as f64),
            )
        },
    );
    let c = ctx.clone();
    e.register_fn(
        "input_float",
        move |name: ImmutableString, default: Dynamic| -> RR<Dynamic> {
            c.input(
                &name,
                Kind::Float,
                Value::from(num(&default, "an input's default")?),
                None,
                None,
            )
        },
    );
    let c = ctx.clone();
    e.register_fn(
        "input_float",
        move |name: ImmutableString, default: Dynamic, min: Dynamic, max: Dynamic| -> RR<Dynamic> {
            let (lo, hi) = (
                num(&min, "an input's smallest value")?,
                num(&max, "an input's largest value")?,
            );
            c.input(
                &name,
                Kind::Float,
                Value::from(num(&default, "an input's default")?),
                Some(lo),
                Some(hi),
            )
        },
    );
    let c = ctx.clone();
    e.register_fn("input_bool", move |name: ImmutableString, default: bool| {
        c.input(&name, Kind::Bool, default.into(), None, None)
    });
    for alias in ["input_colour", "input_color"] {
        let c = ctx.clone();
        e.register_fn(
            alias,
            move |name: ImmutableString, default: ImmutableString| {
                c.input(
                    &name,
                    Kind::Colour,
                    Value::from(default.as_str()),
                    None,
                    None,
                )
            },
        );
    }
}

// ---- outputs: drawings and plots only ---------------------------------------------

impl Ctx {
    /// One drawing; a point with no value (NaN) means nothing is drawn.
    fn draw(
        &self,
        shape: &'static str,
        points: &[(Dynamic, Dynamic)],
        text: &Dynamic,
        colour: &Dynamic,
        alert: bool,
    ) -> RR<()> {
        let mut pts = Vec::with_capacity(points.len());
        for (t, p) in points {
            let (Some(t), Some(p)) = (
                time_of(t, shape)?,
                price_of(p, &format!("{shape}'s price"))?,
            ) else {
                return Ok(());
            };
            pts.push((t, p));
        }
        let text = text_of(text, &format!("{shape}'s text"))?;
        let colour = colour_of(colour)?;
        let mut st = self.state();
        if st.drawings.len() >= self.0.limits.max_drawings {
            return fail(format!(
                "a script draws at most {} shapes",
                self.0.limits.max_drawings
            ));
        }
        st.drawings.push(Drawing {
            shape,
            points: pts,
            text,
            colour,
            width: 2.0,
            alert,
            timeframe: self.0.tf.clone(),
        });
        Ok(())
    }

    fn level(&self, price: Dynamic, text: Dynamic, colour: Dynamic, alert: bool) -> RR<()> {
        let at = Dynamic::from_int(self.last_time());
        self.draw("hline", &[(at, price)], &text, &colour, alert)
    }

    fn plot(&self, src: Array, title: &str, colour: Dynamic, width: Dynamic) -> RR<()> {
        if src.len() != self.n() {
            return fail(format!(
                "plot needs one value per bar ({} values for {} bars)",
                src.len(),
                self.n()
            ));
        }
        check_text(title, MAX_NAME_CHARS, "a plot's title")?;
        let colour = colour_of(&colour)?;
        let width = if width.is_unit() {
            2.0
        } else {
            num(&width, "a plot's width")?
        };
        if !(0.5..=10.0).contains(&width) {
            return fail("a plot's width is from 0.5 to 10");
        }
        let mut points = Vec::with_capacity(src.len());
        for (b, v) in self.0.bars.iter().zip(&src) {
            let v = num(v, "a plotted value")?;
            if v.is_finite() {
                points.push((b.time, v));
            }
        }
        let mut st = self.state();
        if st.plots.len() >= self.0.limits.max_plots {
            return fail(format!(
                "a script plots at most {} series",
                self.0.limits.max_plots
            ));
        }
        st.plots.push(Plot {
            title: title.to_string(),
            colour,
            width,
            points,
        });
        Ok(())
    }
}

fn register_outputs(e: &mut Engine, ctx: &Ctx) {
    let u = || Dynamic::UNIT;
    let c = ctx.clone();
    e.register_fn("plot", move |src: Array, title: ImmutableString| {
        c.plot(src, &title, Dynamic::UNIT, Dynamic::UNIT)
    });
    let c = ctx.clone();
    e.register_fn(
        "plot",
        move |src: Array, title: ImmutableString, colour: Dynamic| {
            c.plot(src, &title, colour, Dynamic::UNIT)
        },
    );
    let c = ctx.clone();
    e.register_fn(
        "plot",
        move |src: Array, title: ImmutableString, colour: Dynamic, width: Dynamic| {
            c.plot(src, &title, colour, width)
        },
    );

    for (name, alert) in [("hline", false), ("alert_level", true)] {
        let c = ctx.clone();
        e.register_fn(name, move |p: Dynamic| c.level(p, u(), u(), alert));
        let c = ctx.clone();
        e.register_fn(name, move |p: Dynamic, text: Dynamic| {
            c.level(p, text, u(), alert)
        });
        let c = ctx.clone();
        e.register_fn(name, move |p: Dynamic, text: Dynamic, colour: Dynamic| {
            c.level(p, text, colour, alert)
        });
    }

    let c = ctx.clone();
    e.register_fn("hray", move |t: Dynamic, p: Dynamic, text: Dynamic| {
        c.draw("hray", &[(t, p)], &text, &u(), false)
    });
    let c = ctx.clone();
    e.register_fn(
        "hray",
        move |t: Dynamic, p: Dynamic, text: Dynamic, colour: Dynamic| {
            c.draw("hray", &[(t, p)], &text, &colour, false)
        },
    );

    for (name, shape) in [("line", "trend_line"), ("ray", "ray")] {
        let c = ctx.clone();
        e.register_fn(
            name,
            move |t1: Dynamic, p1: Dynamic, t2: Dynamic, p2: Dynamic| {
                c.draw(shape, &[(t1, p1), (t2, p2)], &u(), &u(), false)
            },
        );
        let c = ctx.clone();
        e.register_fn(
            name,
            move |t1: Dynamic, p1: Dynamic, t2: Dynamic, p2: Dynamic, colour: Dynamic| {
                c.draw(shape, &[(t1, p1), (t2, p2)], &u(), &colour, false)
            },
        );
    }

    let c = ctx.clone();
    e.register_fn(
        "zone",
        move |t1: Dynamic, top: Dynamic, t2: Dynamic, bottom: Dynamic| {
            c.draw("rect", &[(t1, top), (t2, bottom)], &u(), &u(), false)
        },
    );
    let c = ctx.clone();
    e.register_fn(
        "zone",
        move |t1: Dynamic, top: Dynamic, t2: Dynamic, bottom: Dynamic, text: Dynamic| {
            c.draw("rect", &[(t1, top), (t2, bottom)], &text, &u(), false)
        },
    );
    let c = ctx.clone();
    e.register_fn(
        "zone",
        move |t1: Dynamic,
              top: Dynamic,
              t2: Dynamic,
              bottom: Dynamic,
              text: Dynamic,
              colour: Dynamic| {
            c.draw("rect", &[(t1, top), (t2, bottom)], &text, &colour, false)
        },
    );

    let c = ctx.clone();
    e.register_fn("label", move |t: Dynamic, p: Dynamic, text: Dynamic| {
        c.draw("text", &[(t, p)], &text, &u(), false)
    });
    let c = ctx.clone();
    e.register_fn(
        "label",
        move |t: Dynamic, p: Dynamic, text: Dynamic, colour: Dynamic| {
            c.draw("text", &[(t, p)], &text, &colour, false)
        },
    );
}

// ---- the engine ---------------------------------------------------------------------

/// Rhai's own language, and nothing that reaches outside. Not Rhai's
/// "language core" package: it holds `sleep` (which would block the host
/// thread past every limit), `exit` and `parse_json`. No time package, no
/// module resolver (the `no_module` build), no blobs or bit fields. Maps are
/// in: plain data, handy for grouping values.
fn packages() -> &'static [Shared<Module>] {
    static PACKAGES: OnceLock<Vec<Shared<Module>>> = OnceLock::new();
    PACKAGES.get_or_init(|| {
        vec![
            ArithmeticPackage::new().as_shared_module(),
            LogicPackage::new().as_shared_module(),
            BasicStringPackage::new().as_shared_module(),
            MoreStringPackage::new().as_shared_module(),
            BasicIteratorPackage::new().as_shared_module(),
            BasicFnPackage::new().as_shared_module(),
            BasicMathPackage::new().as_shared_module(),
            BasicArrayPackage::new().as_shared_module(),
            BasicMapPackage::new().as_shared_module(),
        ]
    })
}

/// Stops a run past its wall-clock budget. wasm32 has no std clock, so there
/// the operation limit alone bounds a run.
#[cfg(not(target_arch = "wasm32"))]
fn past_budget(budget: std::time::Duration) -> impl Fn() -> bool + Send + Sync + 'static {
    let start = std::time::Instant::now();
    move || start.elapsed() > budget
}

#[cfg(target_arch = "wasm32")]
fn past_budget(_budget: std::time::Duration) -> impl Fn() -> bool + Send + Sync + 'static {
    || false
}

pub(super) fn engine(ctx: Ctx) -> Engine {
    let l = ctx.0.limits;
    let mut e = Engine::new_raw();
    for m in packages() {
        e.register_global_module(m.clone());
    }
    e.set_optimization_level(OptimizationLevel::Simple)
        .set_strict_variables(true)
        .set_max_operations(l.max_operations)
        .set_max_call_levels(l.max_call_levels)
        .set_max_expr_depths(l.max_expr_depth, (l.max_expr_depth / 2).max(8))
        .set_max_string_size(l.max_string_len)
        .set_max_array_size(l.max_array_len)
        .set_max_map_size(l.max_map_len)
        .set_max_variables(l.max_variables)
        .set_max_functions(l.max_functions)
        .disable_symbol("eval");

    let c = ctx.clone();
    let log = move |s: &str| {
        let mut st = c.state();
        if st.log.len() < MAX_LOG_LINES {
            st.log.push(s.chars().take(MAX_LOG_CHARS).collect());
        }
    };
    let log2 = log.clone();
    e.on_print(log);
    e.on_debug(move |s, _, _| log2(s));

    let c = ctx.clone();
    let over = past_budget(l.budget);
    e.on_progress(move |ops| {
        c.0.operations.store(ops, Ordering::Relaxed);
        if ops % 256 == 0 && over() {
            Some(Dynamic::from("time"))
        } else {
            None
        }
    });

    // Rhai checks a map's size when a function grows it, but not when
    // `m[key] = value` adds a key. So every time a script names a map, count
    // it (maps inside it too) and stop it past the limit.
    let max_map = l.max_map_len;
    #[allow(deprecated)] // Rhai marks on_var as volatile, not deprecated.
    e.on_var(move |name, _, ctx| match ctx.scope().get(name) {
        Some(v) if v.is_map() && map_entries(v) > max_map => Err(EvalAltResult::ErrorDataTooLarge(
            "Size of object map".into(),
            rhai::Position::NONE,
        )
        .into()),
        _ => Ok(None),
    });

    register_studies(&mut e, &ctx);
    register_values(&mut e);
    register_time(&mut e);
    register_operators(&mut e);
    register_inputs(&mut e, &ctx);
    register_outputs(&mut e, &ctx);
    e
}

/// Entries in a map, counting maps inside it.
fn map_entries(d: &Dynamic) -> usize {
    match d.read_lock::<Map>() {
        Some(m) => {
            m.len()
                + m.values()
                    .filter(|v| v.is_map())
                    .map(map_entries)
                    .sum::<usize>()
        }
        None => 0,
    }
}

/// The names a script may use, for compiling with strict variables. Plain
/// variables here (not constants) so nothing is folded into the compiled
/// script: the real values come with each run.
pub(super) fn compile_scope() -> Scope<'static> {
    let mut s = Scope::new();
    for name in SERIES.iter().chain(VALUES) {
        s.push(*name, ());
    }
    s
}

pub(super) fn run_scope(ctx: &Ctx) -> Scope<'static> {
    let bars = &ctx.0.bars;
    let mut s = Scope::new();
    let f = |pick: fn(&Bar) -> f64| -> Array {
        bars.iter().map(|b| Dynamic::from_float(pick(b))).collect()
    };
    s.push_constant("open", f(|b| b.open));
    s.push_constant("high", f(|b| b.high));
    s.push_constant("low", f(|b| b.low));
    s.push_constant("close", f(|b| b.close));
    s.push_constant("volume", f(|b| b.volume));
    s.push_constant(
        "time",
        bars.iter()
            .map(|b| Dynamic::from_int(b.time))
            .collect::<Array>(),
    );
    s.push_constant("bar_count", bars.len() as INT);
    s.push_constant("symbol", ctx.0.symbol.clone());
    s.push_constant("timeframe", ctx.0.tf.clone());
    s.push_constant(
        "tf_seconds",
        Timeframe::parse(&ctx.0.tf)
            .map(|t| t.seconds())
            .unwrap_or(0) as INT,
    );
    let palette: Map = PALETTE
        .iter()
        .map(|(k, v)| ((*k).into(), Dynamic::from(v.to_string())))
        .collect();
    s.push_constant("color", palette.clone());
    s.push_constant("colour", palette);
    s
}
