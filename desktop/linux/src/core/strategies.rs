//! The strategy builder without the screen: what there is to choose, its
//! words, and the edits. An edit changes only its own field, so what this app
//! does not know about a strategy stays as it was. Whether a strategy can run
//! is the engine's to say (/strategies/check).

use serde_json::{json, Map, Value};

use super::json::{capital, flag, flag_or, int, list, num, num_opt, rows, text, words};
use super::markets::{kind as market_kind, seconds, TIMEFRAMES};
use super::money::{self, plain, typed};

pub const STEPS: [&str; 7] = [
    "Markets and timeframe",
    "Entry",
    "Confirmations",
    "Stop and target",
    "Exits",
    "Hours and risk",
    "Test and finish",
];
pub const MOST_TRIGGERS: usize = 5;
pub const MOST_CHECKS: usize = 10;
pub const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

type Choice = (String, String);
type Fixed = (&'static str, &'static str);

fn own(all: &[Fixed]) -> Vec<Choice> {
    all.iter()
        .map(|(k, w)| (k.to_string(), w.to_string()))
        .collect()
}

/// A whole number is written as one: the engine refuses 14.0 for a length.
fn n(v: f64) -> Value {
    if v == v.floor() && v.abs() < 1e15 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

fn has(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(|x| !x.is_null())
}

fn object<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| x.is_object())
}

fn drop_key(v: &mut Value, key: &str) {
    if let Some(o) = v.as_object_mut() {
        o.shift_remove(key);
    }
}

/// One thing to set in a strategy: where it is kept, how it is asked for, and
/// what the engine takes it as when it is left out.
#[derive(Clone, Debug)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub usual: Value,
    pub min: f64,
    pub max: f64,
    pub whole: bool,
    /// The engine leaves it out of its own file at the usual value, so this does too.
    pub omit: bool,
    pub choices: Vec<Choice>,
    pub line: String,
}

impl Field {
    pub fn is_switch(&self) -> bool {
        self.usual.is_boolean()
    }

    pub fn now(&self, doc: &Value) -> Value {
        doc.get(self.key)
            .filter(|v| !v.is_null())
            .unwrap_or(&self.usual)
            .clone()
    }

    pub fn words(&self, doc: &Value) -> String {
        match self.now(doc) {
            Value::Number(v) => plain(v.as_f64().unwrap_or(0.0)),
            Value::String(s) => s,
            v => v.to_string(),
        }
    }

    pub fn on(&self, doc: &Value) -> bool {
        self.now(doc).as_bool().unwrap_or(false)
    }

    pub fn set(&self, doc: &mut Value, value: Value) {
        let same = match (value.as_f64(), self.usual.as_f64()) {
            (Some(a), Some(b)) => a == b,
            _ => value == self.usual,
        };
        if self.omit && same {
            drop_key(doc, self.key);
        } else {
            doc[self.key] = value;
        }
    }

    /// What was typed, or why it cannot be used.
    pub fn typed(&self, s: &str) -> Result<Value, String> {
        match typed(s) {
            Some(v) if v >= self.min && v <= self.max && (!self.whole || v == v.floor()) => {
                Ok(if self.whole { json!(v as i64) } else { n(v) })
            }
            _ => Err(format!(
                "{}: {} {}.",
                self.label,
                if self.whole {
                    "a whole number"
                } else {
                    "a number"
                },
                if self.max < 1e9 {
                    format!("from {} to {}", plain(self.min), plain(self.max))
                } else {
                    format!("of {} or more", plain(self.min))
                }
            )),
        }
    }

    fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    fn omit(mut self) -> Self {
        self.omit = true;
        self
    }

    fn line(mut self, s: &str) -> Self {
        self.line = s.into();
        self
    }
}

fn number(key: &'static str, label: &'static str, usual: f64, min: f64, max: f64) -> Field {
    Field {
        key,
        label,
        usual: n(usual),
        min,
        max,
        whole: false,
        omit: false,
        choices: vec![],
        line: String::new(),
    }
}

fn yes(key: &'static str, label: &'static str, usual: bool) -> Field {
    Field {
        usual: json!(usual),
        ..number(key, label, 0.0, 0.0, 0.0)
    }
}

fn pick(key: &'static str, label: &'static str, usual: &str, choices: Vec<Choice>) -> Field {
    Field {
        usual: json!(usual),
        choices,
        ..number(key, label, 0.0, 0.0, 0.0)
    }
}

const MANY: f64 = 1e9;
const ANCHORS: [Fixed; 2] = [("day", "Today’s VWAP"), ("week", "This week’s VWAP")];
const AVERAGES: [Fixed; 2] = [("sma", "Simple"), ("ema", "Exponential")];

fn usual_session() -> Value {
    json!({ "start_minute": 0, "end_minute": 0, "days": [true, true, true, true, true, false, false] })
}

pub fn new(id: &str, markets: &[String]) -> Value {
    json!({
        "id": id, "name": "New strategy", "enabled": false, "symbols": markets, "timeframe": "M15", "entry": entry("structure_break"),
        "with_bias_only": true, "risk_pct": 0.5, "stop": stop("last_swing"), "tp_r": 2, "session": usual_session(),
        "max_positions": 1, "cooldown_bars": 3, "daily_loss_stop": 0,
    })
}

// ---- entry -----------------------------------------------------------------------

/// What a new trigger can be. The last value: it can only come first.
const KINDS: [(&str, &str, bool); 9] = [
    ("structure_break", "Structure break", false),
    ("level_bounce", "Bounce off a level", false),
    ("trend_line_break", "Trend line break", false),
    ("research", "Chart setup", false),
    ("vwap", "VWAP", true),
    ("order_block", "Order block retest", false),
    ("ma_cross", "Moving averages cross", false),
    ("smt", "SMT divergence, forex and gold", false),
    ("double_pattern", "M and W, double top or bottom", true),
];

pub const BREAKS: [Fixed; 3] = [
    ("bos", "Break of structure (BOS)"),
    ("choch", "Change of character (CHoCH)"),
    ("mss", "Market structure shift (MSS)"),
];

const SETUPS: [Fixed; 12] = [
    ("trend_pullback", "Pullback in a trend"),
    ("donchian_breakout", "Breakout of the recent range"),
    ("range_reversion", "Back into the range"),
    ("session_retest", "Session high or low retest"),
    ("fvg_retest", "Fair value gap retest"),
    ("ifvg_retest", "Inverse fair value gap retest"),
    ("rsi_pullback", "Sharp dip in a trend"),
    ("bollinger_squeeze", "Squeeze breakout"),
    ("inside_bar_breakout", "Inside bar breakout"),
    ("session_breakout", "Opening range breakout"),
    ("turn_of_month", "Turn of the month, daily indices"),
    ("ibs_reversion", "Close near the low, daily indices"),
];

fn with_now(mut offered: Vec<Choice>, now: &str, name: impl Fn(&str) -> String) -> Vec<Choice> {
    if !now.is_empty() && offered.iter().all(|(k, _)| k != now) {
        offered.push((now.into(), name(now)));
    }
    offered
}

pub fn triggers(main: bool, now: &str) -> Vec<Choice> {
    with_now(
        KINDS
            .iter()
            .filter(|k| main || !k.2)
            .map(|k| (k.0.to_string(), k.1.to_string()))
            .collect(),
        now,
        entry_name,
    )
}

/// The chart setups this strategy may pick. Two were only ever tested on the
/// daily candles of stock indices.
pub fn setups_for(s: &Value, now: &str) -> Vec<Choice> {
    let markets = words(s, "symbols");
    let daily_index = text(s, "timeframe") == "D1"
        && !markets.is_empty()
        && markets.iter().all(|m| market_kind(m) == "Indices");
    with_now(
        own(&SETUPS)
            .into_iter()
            .filter(|(k, _)| {
                daily_index || !matches!(k.as_str(), "turn_of_month" | "ibs_reversion")
            })
            .collect(),
        now,
        setup_name,
    )
}

fn setup_name(key: &str) -> String {
    if key == "liquidity_sweep" {
        return "Liquidity sweep".into();
    }
    SETUPS
        .iter()
        .find(|x| x.0 == key)
        .map_or_else(|| key.replace('_', " "), |x| x.1.into())
}

fn entry_name(kind: &str) -> String {
    match kind {
        "deterministic" => "Fixed model".into(),
        "h1_breakout" => "Hourly breakout".into(),
        "failed_break" => "Failed break of a previous high or low".into(),
        "level_cluster" => "Level cluster reversal".into(),
        "pine" => "Your Pine script".into(),
        _ => KINDS
            .iter()
            .find(|k| k.0 == kind)
            .map_or_else(|| kind.replace('_', " "), |k| k.1.into()),
    }
}

pub fn entry(kind: &str) -> Value {
    let mut e = json!({ "kind": kind });
    if kind == "structure_break" {
        e["kinds"] = json!(["bos", "choch"]);
    }
    if kind == "research" {
        e["model"] = json!({ "setup": "trend_pullback" });
    }
    for f in entry_fields(kind) {
        e[f.key] = f.usual;
    }
    match kind {
        "vwap" => {
            e["mode"] = json!("fade");
            e["band"] = json!(2);
        }
        "smt" => e["inverted"] = json!(true),
        "double_pattern" => e["pivot"] = json!(3),
        _ => {}
    }
    e
}

pub fn entry_fields(kind: &str) -> Vec<Field> {
    match kind {
        "level_bounce" => {
            vec![number("min_touches", "Touches the level needs", 2.0, 1.0, 50.0).whole()]
        }
        "trend_line_break" => vec![number(
            "min_score",
            "Lowest trend line score",
            0.5,
            0.0,
            MANY,
        )],
        "vwap" => vec![
            pick(
                "mode",
                "How",
                "pullback",
                own(&[
                    ("pullback", "Pullback to VWAP, with the trend"),
                    ("fade", "Fade a band, back to VWAP"),
                ]),
            ),
            pick("anchor", "VWAP from", "day", own(&ANCHORS)),
            number("band", "Band, in deviations from VWAP", 0.0, 0.0, 4.0),
        ],
        "double_pattern" => vec![
            pick(
                "way",
                "Way in",
                "break",
                own(&[
                    ("second_top", "At the second top"),
                    ("break", "On the break of the middle line"),
                    ("retest", "On the retest of the middle line"),
                ]),
            ),
            number("tolerance_atr", "Tops this close, in ATR", 0.3, 0.05, 3.0),
            number("depth_atr", "Tops above the line, in ATR", 1.0, 0.2, 10.0),
            number("lookback", "Second top within, candles", 60.0, 10.0, 500.0).whole(),
        ],
        "ma_cross" => vec![
            number("fast", "Fast average, candles", 9.0, 1.0, 499.0).whole(),
            pick("fast_ma", "Fast average", "ema", own(&AVERAGES)),
            number("slow", "Slow average, candles", 21.0, 2.0, 500.0).whole(),
            pick("slow_ma", "Slow average", "ema", own(&AVERAGES)),
            yes("buy", "Take buys", true),
            yes("sell", "Take sells", true),
        ],
        "order_block" => vec![
            number("max_age", "Oldest block, candles", 120.0, 5.0, 2000.0).whole(),
            number("pivot", "Swing size, candles each side", 2.0, 1.0, 20.0).whole(),
            yes("fresh", "First return only", true),
        ],
        "smt" => vec![
            pick(
                "peer",
                "Compared with",
                "USDJPY",
                own(&[
                    ("USDJPY", "USD/JPY"),
                    ("GBPUSD", "GBP/USD"),
                    ("USDCAD", "USD/CAD"),
                    ("GBPJPY", "GBP/JPY"),
                    ("DXY", "US dollar index"),
                ]),
            ),
            number("lookback", "Swings within, candles", 20.0, 5.0, 200.0).whole(),
            yes("inverted", "It normally moves the other way", false),
            yes(
                "require_full_engulfing",
                "Needs a full engulfing candle",
                true,
            ),
            yes("two_swing_stop", "Stop beyond both swings", true),
            yes("require_htf_irl", "Needs a gap on a bigger timeframe", true),
        ],
        _ => vec![],
    }
}

pub fn setup_fields(setup: &str) -> Vec<Field> {
    match setup {
        "rsi_pullback" => vec![
            number("slow", "Trend average, candles", 48.0, 13.0, 250.0).whole(),
            number("rsi_period", "RSI length, candles", 2.0, 2.0, 50.0)
                .whole()
                .omit(),
            number("rsi_level", "Buy when RSI is under", 10.0, 1.0, 49.0)
                .whole()
                .omit()
                .line("Sells when it is over 100 minus this."),
        ],
        "bollinger_squeeze" => vec![
            number("lookback", "Band length, candles", 20.0, 3.0, 200.0).whole(),
            number("band_sd", "Band width, deviations", 2.0, 0.5, 4.0).omit(),
            number(
                "squeeze_bars",
                "Narrowest of the last, candles",
                120.0,
                10.0,
                250.0,
            )
            .whole()
            .omit(),
        ],
        "inside_bar_breakout" => vec![
            number("fast", "Fast average, candles", 12.0, 2.0, 100.0).whole(),
            number("slow", "Slow average, candles", 48.0, 3.0, 250.0).whole(),
        ],
        "session_breakout" => vec![
            number(
                "session_start_utc",
                "Opens at, minutes after midnight",
                420.0,
                0.0,
                1439.0,
            )
            .whole()
            .line("480 is 08:00."),
            pick(
                "session_zone",
                "On the clock of",
                "fixed",
                own(&[
                    ("fixed", "UTC"),
                    ("london", "London"),
                    ("new_york", "New York"),
                ]),
            )
            .omit(),
            number(
                "session_range_minutes",
                "Range length, minutes",
                60.0,
                5.0,
                240.0,
            )
            .whole(),
        ],
        "turn_of_month" | "ibs_reversion" => vec![number(
            "slow",
            "Buy only above the average of, days",
            48.0,
            13.0,
            250.0,
        )
        .whole()],
        _ => vec![],
    }
}

/// The setup a "Chart setup" trigger uses.
pub fn setup_of(entry: &Value) -> String {
    let s = text(&entry["model"], "setup");
    if s.is_empty() {
        "trend_pullback".into()
    } else {
        s
    }
}

/// Another chart setup, at the settings it was tested with. The one it already
/// is stays as it is.
pub fn choose_setup(entry: &mut Value, setup: &str) {
    if object(entry, "model").is_some() && setup_of(entry) == setup {
        return;
    }
    let mut m = json!({ "setup": setup });
    let more = match setup {
        "rsi_pullback" => json!({ "slow": 200 }),
        "bollinger_squeeze" => json!({ "lookback": 20 }),
        "inside_bar_breakout" => json!({ "fast": 20, "slow": 50 }),
        "session_breakout" => {
            json!({ "session_start_utc": 480, "session_range_minutes": 60, "session_zone": "london" })
        }
        "turn_of_month" | "ibs_reversion" => json!({ "slow": 200, "long_only": true }),
        _ => json!({}),
    };
    for (k, v) in more.as_object().into_iter().flatten() {
        m[k.as_str()] = v.clone();
    }
    entry["model"] = m;
}

pub fn all_triggers(s: &Value) -> Vec<Value> {
    let first = object(s, "entry").cloned().unwrap_or_else(|| json!({}));
    std::iter::once(first)
        .chain(list(s, "also").into_iter().cloned())
        .collect()
}

/// The trigger at `at`, to change in place.
pub fn trigger_mut(s: &mut Value, at: usize) -> &mut Value {
    if at == 0 {
        &mut s["entry"]
    } else {
        &mut s["also"][at - 1]
    }
}

pub fn add_trigger(s: &mut Value) {
    if !s["also"].is_array() {
        s["also"] = json!([]);
    }
    if let Some(a) = s["also"].as_array_mut() {
        if a.len() < MOST_TRIGGERS - 1 {
            a.push(entry("structure_break"));
        }
    }
}

pub fn remove_trigger(s: &mut Value, at: usize) {
    let Some(a) = s.get_mut("also").and_then(Value::as_array_mut) else {
        return;
    };
    if at < 1 || at > a.len() {
        return;
    }
    a.remove(at - 1);
    if a.is_empty() {
        for k in ["also", "combine", "within_bars"] {
            drop_key(s, k);
        }
    }
}

pub fn combine() -> Field {
    pick(
        "combine",
        "With more than one trigger",
        "all",
        own(&[("all", "All of them"), ("any", "Any one of them")]),
    )
    .omit()
}

pub fn within() -> Field {
    number("within_bars", "All within, candles", 0.0, 0.0, 50.0)
        .whole()
        .omit()
        .line("0 or 1: all on the same candle.")
}

fn field_words(fields: &[Field], doc: &Value, key: &str) -> String {
    fields
        .iter()
        .find(|f| f.key == key)
        .map(|f| f.words(doc))
        .unwrap_or_else(|| plain(num(doc, key)))
}

fn field_chosen(fields: &[Field], doc: &Value, key: &str) -> String {
    let now = field_words(fields, doc, key);
    fields
        .iter()
        .find(|f| f.key == key)
        .and_then(|f| f.choices.iter().find(|c| c.0 == now))
        .map_or(now, |c| c.1.clone())
}

pub fn entry_words(e: &Value) -> String {
    let kind = text(e, "kind");
    let fields = entry_fields(&kind);
    let f = |k: &str| field_words(&fields, e, k);
    let lower = |k: &str| field_chosen(&fields, e, k).to_lowercase();
    let vwap = if text(e, "anchor") == "week" {
        "weekly"
    } else {
        "daily"
    };
    match kind.as_str() {
        "structure_break" => {
            let k: Vec<_> = words(e, "kinds")
                .iter()
                .map(|x| {
                    if x.eq_ignore_ascii_case("choch") {
                        "CHoCH".into()
                    } else {
                        x.to_uppercase()
                    }
                })
                .collect();
            format!(
                "Structure break ({})",
                if k.is_empty() {
                    "any".into()
                } else {
                    k.join(" or ")
                }
            )
        }
        "level_bounce" => format!(
            "Bounce off a level touched {} times or more",
            f("min_touches")
        ),
        "trend_line_break" => format!("Trend line break (score {} or more)", f("min_score")),
        "research" => format!("Chart setup: {}", setup_name(&setup_of(e))),
        "vwap" if text(e, "mode") == "fade" => format!(
            "VWAP fade from the {} deviation band ({vwap}), back to VWAP",
            f("band")
        ),
        "vwap" => format!(
            "Pullback to {} ({vwap}), with the trend",
            if num(e, "band") > 0.0 {
                format!("the {} deviation band", f("band"))
            } else {
                "VWAP".into()
            }
        ),
        "order_block" => format!(
            "Order block retest (blocks up to {} candles old{})",
            f("max_age"),
            if flag_or(e, "fresh", true) {
                ", first return only"
            } else {
                ""
            }
        ),
        "double_pattern" => format!("M and W, {}", lower("way")),
        "ma_cross" => format!(
            "Averages cross: {} {} over {} {}, {}",
            lower("fast_ma"),
            f("fast"),
            lower("slow_ma"),
            f("slow"),
            if !flag_or(e, "buy", true) {
                "sells only"
            } else if !flag_or(e, "sell", true) {
                "buys only"
            } else {
                "buys and sells"
            }
        ),
        "smt" => format!(
            "SMT divergence against {} within {} candles",
            f("peer"),
            f("lookback")
        ),
        "" => "No trigger".into(),
        k => entry_name(k),
    }
}

// ---- confirmations ---------------------------------------------------------------

const CHECKS: [Fixed; 15] = [
    ("ema_trend", "Trend agrees"),
    ("rsi", "Momentum agrees"),
    ("atr_band", "Market moving enough"),
    ("htf_bias", "Bigger picture agrees"),
    ("near_level", "Near a zone"),
    ("away_from_level", "Room to run"),
    ("away_from_opposing_fvg", "Clear of an opposing gap"),
    ("candle", "Candle pattern"),
    ("vwap_side", "Right side of VWAP"),
    ("flow", "Order flow agrees"),
    ("volume", "Volume spike"),
    ("in_order_block", "In an order block"),
    ("rsi_divergence", "RSI divergence"),
    ("when_near", "Confirm when near a zone"),
    ("any_of", "Any of these"),
];
pub const ZONES: [Fixed; 4] = [
    ("period_levels", "Day, week or month level"),
    ("fvg", "Fair value gap"),
    ("sr_levels", "Support or resistance zone"),
    ("session", "Session high or low"),
];
const PATTERNS: [Fixed; 5] = [
    ("engulfing", "Engulfing"),
    ("full_engulfing", "Full engulfing, body and wick"),
    ("pin_bar", "Pin bar"),
    ("inside_bar_break", "Inside bar break"),
    ("strong_close", "Strong close"),
];

/// Order flow is only read for Bitcoin: no other market here has it live.
pub fn flow_allowed(s: &Value) -> bool {
    let m = words(s, "symbols");
    !m.is_empty() && m.iter().all(|x| x.trim().to_uppercase().starts_with("BTC"))
}

pub fn checks_for(s: &Value, now: &str, inside: bool) -> Vec<Choice> {
    let offered = own(&CHECKS)
        .into_iter()
        .filter(|(k, _)| {
            (k != "flow" || now == "flow" || flow_allowed(s))
                && (!inside || !matches!(k.as_str(), "when_near" | "any_of"))
        })
        .collect();
    with_now(offered, now, |k| k.replace('_', " "))
}

/// Two timeframes up.
pub fn bigger(timeframe: &str) -> &'static str {
    match TIMEFRAMES.iter().position(|t| *t == timeframe) {
        Some(i) => TIMEFRAMES[(i + 2).min(TIMEFRAMES.len() - 1)],
        None => "H4",
    }
}

fn frames() -> Vec<Choice> {
    TIMEFRAMES
        .iter()
        .map(|t| (t.to_string(), t.to_string()))
        .collect()
}

pub fn check_fields(kind: &str, timeframe: &str) -> Vec<Field> {
    let mut with_own = vec![(String::new(), format!("The strategy’s own ({timeframe})"))];
    with_own.extend(frames());
    match kind {
        "ema_trend" => vec![
            number("fast", "Fast average, candles", 20.0, 1.0, 499.0).whole(),
            number("slow", "Slow average, candles", 50.0, 2.0, 500.0).whole(),
            pick("timeframe", "On timeframe", "", with_own),
        ],
        "rsi" => vec![
            number("period", "RSI length", 14.0, 2.0, 200.0).whole(),
            number("min", "Lowest", 50.0, 0.0, 100.0),
            number("max", "Highest", 80.0, 0.0, 100.0),
            yes("mirror", "Mirror the band for sells", true),
        ],
        "atr_band" => vec![
            number("period", "ATR length", 14.0, 1.0, 200.0).whole(),
            number("min_pips", "At least, pips", 10.0, 0.0, MANY),
            number("max_pips", "At most, pips", 0.0, 0.0, MANY).line("0 is no limit."),
        ],
        "htf_bias" => vec![pick("timeframe", "Bigger timeframe", bigger(timeframe), frames())],
        "near_level" => vec![pick("levels", "Zone", "period_levels", own(&ZONES)), number("max_atr", "Within, in ATR", 0.5, 0.0, 20.0)],
        "away_from_level" => vec![number("max_atr", "No level within, in ATR", 1.0, 0.0, 20.0)],
        "away_from_opposing_fvg" => vec![number("max_atr", "No opposing gap within, in ATR", 1.5, 0.0, 20.0), pick("timeframe", "Also look on", bigger(timeframe), with_own)],
        "candle" => vec![pick("pattern", "Pattern", "engulfing", own(&PATTERNS))],
        "vwap_side" => vec![pick("anchor", "VWAP from", "day", own(&ANCHORS))],
        "flow" => vec![
            number("bars", "Candles to add up", 3.0, 1.0, (86_400 / seconds(timeframe).max(1)).clamp(1, 50) as f64)
                .whole()
                .line("Reads live Bitcoin buying and selling. Without it the strategy is switched off and you are told. Tests estimate it from volume."),
        ],
        "volume" => vec![number("min", "At least, times the average", 1.5, 1.0, 10.0), number("lookback", "Average of, candles", 20.0, 5.0, 200.0).whole()],
        "in_order_block" => vec![number("max_age", "Oldest block, candles", 120.0, 5.0, 2000.0).whole(), number("pivot", "Swing size, candles each side", 2.0, 1.0, 20.0).whole()],
        "rsi_divergence" => vec![
            number("period", "RSI length", 14.0, 2.0, 100.0).whole(),
            number("recent", "Latest high within, candles", 10.0, 1.0, 100.0).whole(),
            number("lookback", "Against the candles before", 40.0, 10.0, 300.0).whole(),
        ],
        "when_near" => vec![number("max_atr", "Counts as near within, in ATR", 0.75, 0.1, 20.0)],
        "any_of" => vec![number("min_pass", "How many must agree", 1.0, 1.0, 10.0).whole()],
        _ => vec![],
    }
}

pub fn check(kind: &str, timeframe: &str) -> Value {
    let mut c = json!({ "kind": kind });
    for f in check_fields(kind, timeframe) {
        c[f.key] = f.usual;
    }
    if kind == "when_near" {
        c["zones"] = json!(["period_levels", "fvg"]);
        c["require"] = json!({ "kind": "candle", "pattern": "strong_close" });
    }
    if kind == "any_of" {
        c["checks"] = json!([{ "kind": "candle", "pattern": "strong_close" }, { "kind": "candle", "pattern": "engulfing" }]);
    }
    c
}

pub fn set_checks(s: &mut Value, checks: Vec<Value>) {
    if checks.is_empty() {
        drop_key(s, "confirmations");
    } else {
        s["confirmations"] = Value::Array(checks);
    }
}

pub fn check_words(c: &Value, timeframe: &str) -> String {
    let kind = text(c, "kind");
    let name = CHECKS
        .iter()
        .find(|k| k.0 == kind)
        .map_or_else(|| kind.replace('_', " "), |k| k.1.into());
    if kind == "any_of" {
        let each: Vec<_> = list(c, "checks")
            .iter()
            .map(|x| check_words(x, timeframe))
            .collect();
        return format!(
            "Any {} of: {}",
            plain(num_opt(c, "min_pass").unwrap_or(1.0)),
            each.join(" or ")
        );
    }
    if kind == "when_near" {
        let zones: Vec<_> = words(c, "zones")
            .iter()
            .map(|z| {
                ZONES
                    .iter()
                    .find(|x| x.0 == z)
                    .map_or(z.clone(), |x| x.1.to_lowercase())
            })
            .collect();
        return format!(
            "When within {} ATR of a {}: {}",
            plain(num_opt(c, "max_atr").unwrap_or(0.75)),
            zones.join(" or "),
            object(c, "require").map_or("nothing more".into(), |r| check_words(r, timeframe))
        );
    }
    let fields = check_fields(&kind, timeframe);
    let f = |k: &str| field_words(&fields, c, k);
    let lower = |k: &str| field_chosen(&fields, c, k).to_lowercase();
    let more = match kind.as_str() {
        "ema_trend" => {
            let t = f("timeframe");
            format!(
                "EMA {} over {} on {}",
                f("fast"),
                f("slow"),
                if t.is_empty() { timeframe.into() } else { t }
            )
        }
        "rsi" => format!(
            "RSI {} between {} and {}{}",
            f("period"),
            f("min"),
            f("max"),
            if flag_or(c, "mirror", true) {
                ", mirrored for sells"
            } else {
                ""
            }
        ),
        "atr_band" => {
            let mut s = format!("ATR {}", f("period"));
            if num(c, "min_pips") > 0.0 {
                s += &format!(", at least {} pips", f("min_pips"));
            }
            if num(c, "max_pips") > 0.0 {
                s += &format!(", at most {} pips", f("max_pips"));
            }
            s
        }
        "htf_bias" => f("timeframe"),
        "near_level" => format!("a {} within {} ATR", lower("levels"), f("max_atr")),
        "away_from_level" | "away_from_opposing_fvg" => format!("none within {} ATR", f("max_atr")),
        "candle" => lower("pattern"),
        "vwap_side" => if text(c, "anchor") == "week" {
            "weekly"
        } else {
            "daily"
        }
        .into(),
        "flow" => format!("last {} candles", f("bars")),
        "volume" => format!("{} times the {}-candle average", f("min"), f("lookback")),
        "in_order_block" => format!("up to {} candles old", f("max_age")),
        "rsi_divergence" => format!("RSI {}", f("period")),
        _ => String::new(),
    };
    if more.is_empty() {
        name
    } else {
        format!("{name} ({more})")
    }
}

// ---- stop and target -------------------------------------------------------------

pub const STOPS: [Fixed; 6] = [
    ("atr", "A number of ATR away"),
    ("pips", "A number of pips away"),
    ("last_swing", "Behind the signal candle"),
    ("swing", "Beyond the last swing"),
    ("level", "Beyond the nearest level"),
    ("structure_break", "Beyond the swing before the break"),
];
pub const LEVELS: [Fixed; 5] = [
    ("sr", "Support and resistance"),
    ("period", "Day, week and month levels"),
    ("session", "Session highs and lows"),
    ("swing", "Swing highs and lows"),
    ("fvg", "Fair value gaps"),
];
pub const STOP_LEVELS: [&str; 3] = ["sr", "period", "session"];
pub const TARGET_LEVELS: [&str; 4] = ["sr", "period", "session", "swing"];

pub fn stop_fields(mode: &str) -> Vec<Field> {
    let band = || {
        [
            number("min_stop_atr", "Shortest stop, in ATR", 0.25, 0.0, 50.0),
            number("max_stop_atr", "Longest stop, in ATR", 6.0, 0.0, 50.0),
        ]
    };
    let mut pads = vec![
        number("pad_atr", "Room beyond it, in ATR", 0.1, 0.0, 5.0),
        number("pad_pips", "Room beyond it, in pips", 0.0, 0.0, MANY),
    ];
    match mode {
        "atr" => vec![number("multiple", "Distance, in ATR", 1.5, 0.01, MANY)],
        "pips" => vec![number("pips", "Distance, in pips", 20.0, 0.01, MANY)],
        "level" => {
            pads.extend(band());
            pads
        }
        "swing" | "structure_break" => {
            pads.push(
                number(
                    "lookback",
                    "Look back, candles",
                    if mode == "swing" { 48.0 } else { 120.0 },
                    1.0,
                    1000.0,
                )
                .whole(),
            );
            pads.extend(band());
            pads
        }
        _ => vec![number(
            "pad_atr",
            "Room beyond the candle, in ATR",
            0.25,
            0.0,
            MANY,
        )],
    }
}

pub fn stop(mode: &str) -> Value {
    let mut s = json!({ "mode": mode });
    if mode == "level" {
        s["kinds"] = json!(STOP_LEVELS);
    }
    for f in stop_fields(mode) {
        s[f.key] = f.usual;
    }
    s
}

pub fn at_next_level(s: &Value) -> bool {
    text(&s["target"], "mode") == "next_level"
}

pub fn target_fields() -> Vec<Field> {
    vec![
        number(
            "min_r",
            "At least this many times the risk away",
            1.0,
            0.0,
            20.0,
        ),
        number("buffer_atr", "Short of the level by, in ATR", 0.1, 0.0, 5.0),
        number(
            "fallback_r",
            "When no level fits, times the risk",
            0.0,
            0.0,
            20.0,
        )
        .line("0 skips the trade."),
    ]
}

pub fn choose_target(s: &mut Value, next_level: bool) {
    if at_next_level(s) == next_level {
        return;
    }
    if next_level {
        s["target"] = json!({ "mode": "next_level", "kinds": TARGET_LEVELS, "min_r": 1, "buffer_atr": 0.1, "buffer_pips": 0, "fallback_r": 0 });
    } else {
        drop_key(s, "target");
    }
}

fn fixed_target(s: &Value) -> bool {
    text(&s["target"], "mode") == "r_multiple"
}

pub fn target_r(s: &Value) -> f64 {
    if fixed_target(s) {
        num_opt(&s["target"], "r").unwrap_or(2.0)
    } else {
        num(s, "tp_r")
    }
}

pub fn set_target_r(s: &mut Value, r: f64) {
    if fixed_target(s) {
        s["target"]["r"] = n(r);
    } else {
        s["tp_r"] = n(r);
    }
}

/// Where an entry aims by itself when no target is set, or None when one has to be.
pub fn own_aim(s: &Value) -> Option<&'static str> {
    if object(s, "target").is_some() || text(s, "combine") == "any" && !list(s, "also").is_empty() {
        return None;
    }
    let e = &s["entry"];
    match text(e, "kind").as_str() {
        "failed_break" => Some(if text(e, "aim") == "mid" {
            "the middle of the broken range"
        } else {
            "the other end of the broken range"
        }),
        "level_cluster" => Some(if text(e, "aim") == "next_line" {
            "the next line"
        } else {
            "the next cluster, else the next line"
        }),
        "double_pattern" => Some(if text(e, "way") == "second_top" {
            "the middle line"
        } else {
            "the pattern’s height"
        }),
        "vwap" if text(e, "mode") == "fade" => Some("VWAP"),
        _ => None,
    }
}

/// The levels a stop or target uses: the ones chosen, else the usual ones.
pub fn levels_of(on: &Value, usual: &[&str]) -> Vec<String> {
    let k = words(on, "kinds");
    if k.is_empty() {
        usual.iter().map(|x| x.to_string()).collect()
    } else {
        k
    }
}

fn level_words(on: &Value, usual: &[&str]) -> String {
    levels_of(on, usual)
        .iter()
        .map(|x| {
            LEVELS
                .iter()
                .find(|l| l.0 == x)
                .map_or(x.clone(), |l| l.1.to_lowercase())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn stop_words(s: &Value) -> String {
    let st = &s["stop"];
    let mode = Some(text(st, "mode"))
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "last_swing".into());
    let fields = stop_fields(&mode);
    let f = |k: &str| field_words(&fields, st, k);
    let pad = || {
        format!(
            "with {} ATR{} of room",
            f("pad_atr"),
            if num(st, "pad_pips") > 0.0 {
                format!(" and {} pips", f("pad_pips"))
            } else {
                String::new()
            }
        )
    };
    match mode.as_str() {
        "atr" => format!("Stop {} ATR away", f("multiple")),
        "pips" => format!("Stop {} pips away", f("pips")),
        "last_swing" => format!(
            "Stop behind the signal candle, with {} ATR of room",
            f("pad_atr")
        ),
        "swing" => format!(
            "Stop beyond the last swing within {} candles, {}",
            f("lookback"),
            pad()
        ),
        "level" => format!(
            "Stop beyond the nearest of: {}, {}",
            level_words(st, &STOP_LEVELS),
            pad()
        ),
        "structure_break" => format!("Stop beyond the swing before the break, {}", pad()),
        m => format!("Stop: {}", m.replace('_', " ")),
    }
}

pub fn target_words(s: &Value) -> String {
    if at_next_level(s) {
        let t = &s["target"];
        let back = num(t, "fallback_r");
        return format!(
            "target at the next of: {}, at least {}R away{}",
            level_words(t, &TARGET_LEVELS),
            plain(num_opt(t, "min_r").unwrap_or(1.0)),
            if back > 0.0 {
                format!(", else {}R", plain(back))
            } else {
                ", else no trade".into()
            }
        );
    }
    let r = target_r(s);
    match own_aim(s) {
        Some(aim) if r <= 0.0 => format!("target {aim}"),
        _ => format!("target {}R", plain(if r > 0.0 { r } else { 6.0 })),
    }
}

// ---- exits -----------------------------------------------------------------------

/// One way a strategy manages its own trades. `key` is what turns it on, at `on`.
pub struct Exit {
    pub key: &'static str,
    pub label: &'static str,
    pub line: &'static str,
    on: f64,
    drop: bool,
    pub fields: Vec<Field>,
}

fn exit(
    key: &'static str,
    label: &'static str,
    line: &'static str,
    on: f64,
    drop: bool,
    fields: Vec<Field>,
) -> Exit {
    Exit {
        key,
        label,
        line,
        on,
        drop,
        fields,
    }
}

pub fn exits() -> Vec<Exit> {
    vec![
        exit(
            "breakeven_r",
            "Move the stop to breakeven",
            "Moves the stop to the entry, plus a little, once the trade is ahead.",
            1.0,
            false,
            vec![
                number("breakeven_r", "At, times the risk", 1.0, 0.01, 20.0),
                number("lock_r", "Keep, times the risk", 0.05, 0.0, 20.0),
            ],
        ),
        exit(
            "trail_after_r",
            "Trail the stop",
            "Follows price once the trade is ahead. It only gets closer.",
            1.5,
            false,
            vec![
                number("trail_after_r", "After, times the risk", 1.5, 0.01, 20.0),
                number("trail_atr", "Behind price by, in ATR", 1.0, 0.01, 20.0),
            ],
        ),
        exit(
            "target_at_level",
            "Stop the target short of a level",
            "Brings the target in to just before the first day, week or month level on the way.",
            0.0,
            false,
            vec![
                number(
                    "level_min_r",
                    "Only levels at least, times the risk",
                    0.5,
                    0.0,
                    20.0,
                ),
                number("level_buffer_atr", "Short of it by, in ATR", 0.1, 0.0, 5.0),
            ],
        ),
        exit(
            "pyramid",
            "Add to a winner",
            "Adds as the trade moves on, and keeps the risk of the whole within the first trade’s.",
            0.0,
            true,
            vec![
                number("step_r", "Every, times the risk", 1.0, 0.01, 20.0),
                number("max_adds", "At most, adds", 2.0, 1.0, 10.0).whole(),
                yes("require_protected", "Only after breakeven", true),
            ],
        ),
        exit(
            "trail_bars",
            "Stop behind recent candles",
            "Keeps the stop at the lowest low of the last candles, or the highest high for a sell.",
            20.0,
            true,
            vec![number("trail_bars", "Behind the last, candles", 20.0, 2.0, 250.0).whole()],
        ),
        exit(
            "close_past_average",
            "Close past an average",
            "Closes once a candle closes past this average, in the trade’s favour.",
            5.0,
            true,
            vec![number(
                "close_past_average",
                "Average of the last, candles",
                5.0,
                2.0,
                250.0,
            )
            .whole()],
        ),
        exit(
            "exit_after_bars",
            "Close after some candles",
            "Closes the trade this many candles after it opened, win or lose.",
            5.0,
            true,
            vec![number("exit_after_bars", "Close after, candles", 5.0, 1.0, 250.0).whole()],
        ),
    ]
}

pub fn exit_on(s: &Value, x: &Exit) -> bool {
    let e = &s["exits"];
    match x.key {
        "pyramid" => object(e, "pyramid").is_some(),
        "target_at_level" => flag(e, x.key),
        k => num(e, k) > 0.0,
    }
}

/// What an exit's fields are kept in.
pub fn exit_part<'a>(s: &'a mut Value, x: &Exit) -> &'a mut Value {
    if x.key == "pyramid" {
        &mut s["exits"]["pyramid"]
    } else {
        &mut s["exits"]
    }
}

/// The first one on makes the strategy manage its own trades. The last one off
/// gives them back to the account's settings.
pub fn set_exit(s: &mut Value, x: &Exit, on: bool) {
    if object(s, "exits").is_none() {
        if !on {
            return;
        }
        s["exits"] = json!({ "breakeven_r": 0, "lock_r": 0.05, "trail_after_r": 0, "trail_atr": 1, "target_at_level": false, "level_min_r": 0.5, "level_buffer_atr": 0.1 });
    }
    let e = &mut s["exits"];
    match x.key {
        "pyramid" if on => {
            e["pyramid"] = json!({ "step_r": 1, "max_adds": 2, "require_protected": true, "lot_rule": { "rule": "same" } })
        }
        "target_at_level" => e[x.key] = json!(on),
        k if on => e[k] = n(x.on),
        k if x.drop => drop_key(e, k),
        k => e[k] = json!(0),
    }
    if !on && !exits().iter().any(|p| exit_on(s, p)) {
        drop_key(s, "exits");
    }
}

pub fn exit_words(s: &Value) -> String {
    let Some(e) = object(s, "exits") else {
        return "Exits: the account’s trade management".into();
    };
    let parts: Vec<_> = exits()
        .iter()
        .filter(|x| exit_on(s, x))
        .map(|x| {
            let v = plain(num(e, x.key));
            let p = &e["pyramid"];
            match x.key {
                "breakeven_r" => format!("breakeven at {v}R"),
                "trail_after_r" => format!(
                    "trail after {v}R by {} ATR",
                    plain(num_opt(e, "trail_atr").unwrap_or(1.0))
                ),
                "target_at_level" => "target stops short of a level".into(),
                "pyramid" => format!(
                    "add every {}R, up to {} times",
                    plain(num_opt(p, "step_r").unwrap_or(1.0)),
                    plain(num_opt(p, "max_adds").unwrap_or(2.0))
                ),
                "trail_bars" => format!("stop follows the last {v} candles"),
                "close_past_average" => format!("close past the {v}-candle average"),
                _ => format!("close after {v} candles"),
            }
        })
        .collect();
    format!(
        "Exits: {}",
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(", ")
        }
    )
}

// ---- hours, risk and how it runs -------------------------------------------------

pub fn risk() -> Vec<Field> {
    vec![
        number("risk_pct", "Risk a trade, percent", 0.5, 0.0, 100.0),
        number("max_positions", "Most trades open at once", 1.0, 1.0, 100.0).whole(),
        number(
            "cooldown_bars",
            "Candles between trades",
            0.0,
            0.0,
            10_000.0,
        )
        .whole(),
        number(
            "daily_loss_stop",
            "Stop for the day after losing",
            0.0,
            0.0,
            MANY,
        )
        .line("In the account’s money. 0 is off."),
    ]
}

pub fn guards() -> Vec<Field> {
    vec![
        number(
            "spread_guard_k",
            "Skip when the spread is over, times usual",
            0.0,
            0.0,
            20.0,
        )
        .omit(),
        number(
            "open_guard_minutes",
            "Wait after the market reopens, minutes",
            0.0,
            0.0,
            1440.0,
        )
        .whole()
        .omit(),
        number(
            "gap_guard_atr",
            "Skip after a reopening gap over, in ATR",
            0.0,
            0.0,
            20.0,
        )
        .omit(),
        number(
            "vol_target_pct",
            "Size to a yearly swing of, percent",
            0.0,
            0.0,
            100.0,
        )
        .omit()
        .line("Sizes trades from recent swings instead of the risk percent."),
        number(
            "vol_max_leverage",
            "Largest trade, times equity",
            0.0,
            0.0,
            100.0,
        )
        .omit(),
        number(
            "tick_vol_guard_k",
            "Skip a burst of ticks over, times usual",
            0.0,
            0.0,
            20.0,
        )
        .omit(),
        yes("rollover_guard", "Skip the daily rollover", false)
            .omit()
            .line("No entries from 16:55 to 17:10 New York time, when spreads widen."),
    ]
}

/// How many ways of staying out are on.
pub fn guards_on(s: &Value) -> usize {
    guards()
        .iter()
        .filter(|g| {
            if g.is_switch() {
                g.on(s)
            } else {
                num(s, g.key) != 0.0
            }
        })
        .count()
}

/// The hours a strategy trades, put in when they are missing.
pub fn session_mut(s: &mut Value) -> &mut Value {
    if object(s, "session").is_none() {
        s["session"] = usual_session();
    }
    &mut s["session"]
}

pub fn days_of(s: &Value) -> [bool; 7] {
    let usual = [true, true, true, true, true, false, false];
    match s["session"]["days"].as_array() {
        Some(d) if d.len() == 7 => std::array::from_fn(|i| d[i] == true),
        _ => usual,
    }
}

pub fn clock(minute: i64) -> String {
    format!("{:02}:{:02}", minute / 60 % 24, minute % 60)
}

/// "08:30" as minutes after midnight.
pub fn minute(s: &str) -> Option<i64> {
    let (h, m) = s.trim().split_once(':')?;
    if h.is_empty()
        || h.len() > 2
        || m.len() != 2
        || !h.chars().chain(m.chars()).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    (m < 60 && (h < 24 || h == 24 && m == 0)).then_some(h * 60 + m)
}

/// (key, name, what it does)
pub const MODES: [(&str, &str, &str); 3] = [
    (
        "auto",
        "Automatic",
        "Places the trade by itself when the setup appears.",
    ),
    (
        "alert",
        "Tell me",
        "Tells you when the setup appears, with a button to place it. Places nothing by itself.",
    ),
    ("off", "Off", "Not watched."),
];

pub fn mode(s: &Value) -> &'static str {
    match (flag(s, "enabled"), flag(s, "alert")) {
        (false, _) => "off",
        (_, true) => "alert",
        _ => "auto",
    }
}

pub fn set_mode(s: &mut Value, mode: &str) {
    s["enabled"] = json!(mode != "off");
    if mode == "alert" {
        s["alert"] = json!(true);
    }
    if mode == "auto" && has(s, "alert") {
        s["alert"] = json!(false);
    }
}

pub fn name(s: &Value) -> String {
    let n = text(s, "name");
    if n.is_empty() {
        "Strategy".into()
    } else {
        n
    }
}

pub fn summary(s: &Value) -> Vec<String> {
    let frame = text(s, "timeframe");
    let (all, checks, days, session) = (
        all_triggers(s),
        list(s, "confirmations"),
        days_of(s),
        &s["session"],
    );
    let (start, end) = (int(session, "start_minute"), int(session, "end_minute"));
    let each = all.iter().map(entry_words).collect::<Vec<_>>().join("; ");
    let hours = if session["uk_hours"].is_array() {
        "chosen UK hours".into()
    } else if start == end {
        "all day".into()
    } else {
        format!("{} to {} broker time", clock(start), clock(end))
    };
    let markets = words(s, "symbols");
    let on: Vec<_> = DAYS
        .iter()
        .zip(days)
        .filter(|(_, d)| *d)
        .map(|(n, _)| *n)
        .collect();
    let lost = num(s, "daily_loss_stop");
    vec![
        format!(
            "{}, {frame}",
            if markets.is_empty() {
                "Every market".into()
            } else {
                markets.join(", ")
            }
        ),
        if all.len() == 1 {
            format!("Enters on: {each}")
        } else if text(s, "combine") == "any" {
            format!("Enters on any of: {each}")
        } else {
            format!(
                "Enters when all of these happen within {} candles: {each}",
                int(s, "within_bars").max(1)
            )
        },
        if checks.is_empty() {
            "No confirmations".into()
        } else {
            format!(
                "Only when: {}",
                checks
                    .iter()
                    .map(|c| check_words(c, &frame))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        },
        format!("{}. {}", stop_words(s), capital(&target_words(s))),
        exit_words(s),
        format!(
            "{}, {hours}",
            if on.len() == 7 {
                "Every day".into()
            } else {
                on.join(" ")
            }
        ),
        format!(
            "Risks {}% a trade, up to {} open, {} candles between trades{}",
            plain(num(s, "risk_pct")),
            int(s, "max_positions"),
            int(s, "cooldown_bars"),
            if lost > 0.0 {
                format!(", stops for the day after losing {}", plain(lost))
            } else {
                String::new()
            }
        ),
    ]
}

// ---- the list --------------------------------------------------------------------

/// The saved order, with each strategy's session copies straight after it. A
/// copy whose original is gone stands alone.
pub fn order(all: &[Value]) -> Vec<(Value, bool)> {
    let ids: Vec<_> = all.iter().map(|s| text(s, "id")).collect();
    let is_copy = |s: &Value| {
        let from = text(s, "split_from");
        !from.is_empty() && from != text(s, "id") && ids.contains(&from)
    };
    let mut out = vec![];
    for s in all.iter().filter(|s| !is_copy(s)) {
        out.push((s.clone(), false));
        let id = text(s, "id");
        out.extend(
            all.iter()
                .filter(|c| is_copy(c) && text(c, "split_from") == id)
                .map(|c| (c.clone(), true)),
        );
    }
    out
}

/// Puts one strategy into the settings: over the one with its id, or at the
/// end. Its markets are added to those the engine watches.
pub fn put(settings: &mut Value, strategy: &Value) {
    for k in ["strategies", "symbols"] {
        if !settings[k].is_array() {
            settings[k] = json!([]);
        }
    }
    let id = text(strategy, "id");
    if let Some(all) = settings["strategies"].as_array_mut() {
        match all.iter_mut().find(|s| text(s, "id") == id) {
            Some(s) => *s = strategy.clone(),
            None => all.push(strategy.clone()),
        }
    }
    if let Some(markets) = settings["symbols"].as_array_mut() {
        for m in words(strategy, "symbols") {
            if !markets
                .iter()
                .any(|x| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(&m)))
            {
                markets.push(json!(m));
            }
        }
    }
}

pub fn remove(settings: &mut Value, id: &str) {
    if let Some(all) = settings.get_mut("strategies").and_then(Value::as_array_mut) {
        all.retain(|s| text(s, "id") != id);
    }
}

/// The settings the engine offers to vary, those with something to try. Their
/// values are plain numbers.
pub fn to_vary(answer: &Value) -> Vec<Value> {
    rows(answer)
        .into_iter()
        .filter(|c| c["values"].as_array().is_some_and(|v| !v.is_empty()))
        .cloned()
        .collect()
}

/// One side of the grid, at most six values of the setting `key`.
pub fn side(choices: &[Value], key: &str) -> Value {
    let values: Vec<Value> = choices
        .iter()
        .find(|c| text(c, "key") == key)
        .and_then(|c| c["values"].as_array())
        .map(|v| v.iter().take(6).cloned().collect())
        .unwrap_or_default();
    json!({ "key": key, "values": values })
}

/// A strategy found or read somewhere, ready to be added: its own id, and off.
pub fn fresh(found: &Value, id: &str, name: &str, market: &str) -> Value {
    let mut s = if found.is_object() {
        found.clone()
    } else {
        Value::Object(Map::new())
    };
    s["id"] = json!(id);
    if !name.is_empty() {
        s["name"] = json!(name.chars().take(60).collect::<String>());
    }
    if !market.is_empty() {
        s["symbols"] = json!([market]);
    }
    s["enabled"] = json!(false);
    s
}

/// Better settings put on a strategy: its own name, id and way to run stay.
pub fn better(s: &Value, found: &Value) -> Value {
    let mut next = found.clone();
    for k in ["id", "name", "enabled", "alert", "split_from"] {
        match s.get(k) {
            Some(v) => next[k] = v.clone(),
            None => drop_key(&mut next, k),
        }
    }
    next
}

/// One of the ready-made strategies on the timeframe it was tested on.
pub fn ready(s: &Value, frame: &str) -> Value {
    let mut found = object(&s["variants"], frame)
        .unwrap_or(&s["strategy"])
        .clone();
    for (k, v) in s["on_timeframe"][frame].as_object().into_iter().flatten() {
        found[k.as_str()] = v.clone();
    }
    found["timeframe"] = json!(frame);
    found
}

// ---- three ways to build one -----------------------------------------------------

pub const WAYS: [Fixed; 3] = [
    ("steps", "Step by step"),
    ("words", "In words"),
    ("pine", "Paste Pine"),
];
/// An example the engine reads in full: tried against it.
pub const EXAMPLE: &str = "Trade gold on M15 in the London session. Buy on a break of structure with the higher timeframe trend. Stop behind the last swing, target 2R.";

pub fn way_line(way: &str) -> &'static str {
    match way {
        "words" => "Say how it should trade. We show what we read, and what we did not.",
        "pine" => "Simple breakouts and moving-average crosses convert. We list what could not be converted. To run a script as it is, use Pine Studio.",
        _ => "",
    }
}

/// What was taken, what was not, and the strategy to look at, if there is one.
pub fn read(way: &str, answer: &Value) -> (Vec<String>, Vec<String>, Option<Value>) {
    let lines = |k: &str| {
        words(answer, k)
            .iter()
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
    };
    let found = object(answer, "strategy").cloned();
    if way == "pine" {
        const CANNOT: &str = "can't convert:";
        let left = lines("not_convertible")
            .into_iter()
            .map(|x| {
                if x.to_lowercase().starts_with(CANNOT) {
                    x[CANNOT.len()..].trim().to_string()
                } else {
                    x
                }
            })
            .collect();
        return (lines("notes"), left, found);
    }
    // A value nobody asked for is said to be a usual one, not theirs.
    let taken = lines("read_back")
        .into_iter()
        .map(|x| {
            x.strip_prefix("(default)")
                .map(|r| format!("Usual setting: {}", r.trim().trim_end_matches('.')))
                .unwrap_or(x)
        })
        .collect();
    (taken, lines("unread"), found)
}

pub fn nothing_read(way: &str) -> &'static str {
    if way == "pine" {
        "This could not be converted. Only simple breakouts and moving-average crosses convert today. Your script is still here to edit."
    } else {
        "We could not read a strategy from this. Nothing was taken. Your words are still here to edit."
    }
}

// ---- what a test found -----------------------------------------------------------

/// "▲ +2.40R".
pub fn r_words(v: f64) -> String {
    if v >= 0.005 {
        format!("▲ +{v:.2}R")
    } else if v <= -0.005 {
        format!("▼ −{:.2}R", -v)
    } else {
        "0.00R".into()
    }
}

fn percent(v: f64) -> String {
    if v >= 0.005 {
        format!("▲ +{v:.2}%")
    } else if v <= -0.005 {
        format!("▼ −{:.2}%", -v)
    } else {
        "0.00%".into()
    }
}

fn signed(v: f64) -> String {
    if v < 0.0 {
        format!("−{:.2}", -v)
    } else {
        format!("{v:.2}")
    }
}

pub fn won(r: &Value) -> String {
    let decided = num(r, "wins") + num(r, "losses");
    if decided > 0.0 {
        format!("{:.0}%", num(r, "wins") * 100.0 / decided)
    } else {
        "—".into()
    }
}

pub fn prices(r: &Value) -> &'static str {
    match text(r, "data_quality").as_str() {
        "ticks" => "On real ticks",
        "m1" => "On one-minute candles",
        _ => "On whole candles only",
    }
}

pub fn costs(r: &Value) -> String {
    let Some(c) = object(r, "costs") else {
        return "After an assumed spread and slippage.".into();
    };
    let charged = num(r, "swap_r") - num(r, "commission_r");
    format!(
        "After an assumed spread, slippage{}{}. These are rough figures for the market, not your broker’s.",
        if num(c, "commission_per_lot_side") > 0.0 { ", swap and commission" } else { " and swap" },
        if charged.abs() >= 0.005 { format!(" ({})", r_words(charged)) } else { String::new() }
    )
}

fn whole_money(v: f64, currency: &str) -> String {
    let body = money::grouped(v.round().abs(), 0);
    let minus = if v.round() < 0.0 { money::MINUS } else { "" };
    match money::sign(currency) {
        Some(s) => format!("{minus}{s}{body}"),
        None => format!("{minus}{body} {currency}").trim().to_string(),
    }
}

pub fn money_line(r: &Value) -> String {
    let m = &r["money"];
    let sized = num(m, "trades_sized");
    if sized == 0.0 {
        return String::new();
    }
    let currency = text(m, "currency");
    let days = num(m, "max_drawdown_days").round();
    let drop = if num(m, "max_drawdown_pct") >= 0.005 {
        let below = if days >= 1.0 {
            format!(
                " (up to {days:.0} {} below a high)",
                if days == 1.0 { "day" } else { "days" }
            )
        } else {
            String::new()
        };
        format!(
            ", largest drop ▼ −{:.2}%{below}",
            num(m, "max_drawdown_pct")
        )
    } else {
        String::new()
    };
    let ratios = if sized >= 2.0 {
        format!(
            " Sharpe {}, Sortino {}, Calmar {}, SQN {}.",
            signed(num(m, "sharpe")),
            signed(num(m, "sortino")),
            signed(num(m, "calmar")),
            signed(num(m, "sqn"))
        )
    } else {
        String::new()
    };
    format!(
        "From {} at {}% a trade{}: {} ({}){drop}.{ratios}",
        whole_money(num(m, "start_balance"), &currency),
        plain((num(m, "risk_pct") * 100.0).round() / 100.0),
        if flag(m, "compounding") {
            ", compounding"
        } else {
            ""
        },
        whole_money(num(m, "end_balance"), &currency),
        percent(num(m, "return_pct"))
    )
}

/// The balance after each closed trade. Empty when no trade was sized.
pub fn balance(r: &Value) -> Vec<f64> {
    let m = &r["money"];
    if num(m, "trades_sized") == 0.0 {
        return vec![];
    }
    let mut at = num(m, "start_balance");
    let mut all = vec![at];
    for t in list(r, "sample")
        .into_iter()
        .filter(|t| text(t, "outcome") != "open")
    {
        at += num(t, "profit");
        all.push(at);
    }
    all
}

/// "Lost in Asia and Friday.", or that nothing did.
pub fn lost(r: &Value) -> String {
    let split = &r["by_session"];
    let l: Vec<String> = list(split, "sessions")
        .into_iter()
        .chain(list(split, "days"))
        .filter(|x| num(x, "trades") > 0.0 && num(x, "total_r") < 0.0)
        .map(|x| {
            text(x, "label")
                .split(" (")
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    match l.split_last() {
        None => "● Every session made money or broke even.".into(),
        Some((last, [])) => format!("▲ Lost in {last}."),
        Some((last, rest)) => format!("▲ Lost in {} and {last}.", rest.join(", ")),
    }
}

pub fn trust(r: &Value) -> Vec<String> {
    let Some(b) = object(r, "robustness") else {
        return vec![];
    };
    let mut all = words(b, "words");
    let why = text(b, "gate_reason");
    all.push(if flag(b, "passes_gate") {
        "● It would pass the quality check.".into()
    } else {
        format!(
            "▲ {}",
            if why.is_empty() {
                "It would not pass the quality check."
            } else {
                &why
            }
        )
    });
    all
}

/// One trade of a test. `when` writes a time in UTC.
pub fn trade(t: &Value, when: impl Fn(i64) -> String) -> String {
    let p = |k: &str| plain(num(t, k));
    let at = Some(int(t, "entry_time"))
        .filter(|v| *v > 0)
        .unwrap_or_else(|| int(t, "time"));
    format!(
        "{}{}: in at {}, stop {}, target {}, out at {}{}",
        if text(t, "side").eq_ignore_ascii_case("sell") {
            "▼ Sell"
        } else {
            "▲ Buy"
        },
        if at > 0 {
            format!(" {}", when(at))
        } else {
            String::new()
        },
        p("entry"),
        p("stop"),
        p("target"),
        p("exit"),
        if text(t, "outcome") == "open" {
            ", still open"
        } else {
            ""
        }
    )
}

/// The hours worth keeping, as the engine suggests them. The engine writes one
/// number a day, a bit for each block of hours.
pub fn best_hours(r: &Value) -> Option<Vec<i64>> {
    let m = r["by_session"]["suggested_uk_hours"].as_array()?;
    let all: Vec<i64> = m
        .iter()
        .filter_map(Value::as_f64)
        .map(|v| v as i64)
        .collect();
    (m.len() == 7 && all.len() == 7).then_some(all)
}

/// A copy that trades only those hours: off, untested, and its own strategy.
pub fn hours_copy(strategy: &Value, hours: &[i64], id: &str) -> Value {
    let mut s = fresh(strategy, id, &format!("{}, best hours", name(strategy)), "");
    drop_key(&mut s, "evidence");
    s["split_from"] = json!("");
    s["alert"] = json!(false);
    let kept: Vec<i64> = hours.iter().map(|h| h & 31).collect();
    let session = session_mut(&mut s);
    session["start_minute"] = json!(0);
    session["end_minute"] = json!(0);
    session["days"] = json!(kept.iter().map(|h| *h != 0).collect::<Vec<_>>());
    session["uk_hours"] = json!(kept);
    s
}

/// One pair of the settings grid: "▲ +4.2", or a dash when it could not be tried.
pub fn cell(c: Option<&Value>) -> String {
    let Some(c) =
        c.filter(|c| c.is_object() && text(c, "invalid").is_empty() && !flag(c, "invalid"))
    else {
        return "—".into();
    };
    let v = num(c, "total_r");
    if v >= 0.05 {
        format!("▲ +{v:.1}")
    } else if v <= -0.05 {
        format!("▼ −{:.1}", -v)
    } else {
        "0.0".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s() -> Value {
        new("a", &["XAUUSD".into()])
    }

    #[test]
    fn a_new_one_is_off_and_says_what_it_does() {
        let v = s();
        assert_eq!(mode(&v), "off");
        let w = summary(&v);
        assert_eq!(w[0], "XAUUSD, M15");
        assert_eq!(w[1], "Enters on: Structure break (BOS or CHoCH)");
        assert_eq!(w[2], "No confirmations");
        assert_eq!(
            w[3],
            "Stop behind the signal candle, with 0.25 ATR of room. Target 2R"
        );
        assert_eq!(w[4], "Exits: the account’s trade management");
        assert_eq!(w[5], "Mon Tue Wed Thu Fri, all day");
        assert_eq!(
            w[6],
            "Risks 0.5% a trade, up to 1 open, 3 candles between trades"
        );
    }

    #[test]
    fn whole_numbers_stay_whole_and_wrong_ones_are_named() {
        let f = &entry_fields("ma_cross")[0];
        assert_eq!(f.typed("12").unwrap().to_string(), "12");
        assert_eq!(
            f.typed("12.5").unwrap_err(),
            "Fast average, candles: a whole number from 1 to 499."
        );
        assert_eq!(
            risk()[3].typed("-1").unwrap_err(),
            "Stop for the day after losing: a number of 0 or more."
        );
        assert_eq!(risk()[0].typed("0.25").unwrap(), json!(0.25));
    }

    #[test]
    fn a_usual_value_the_engine_leaves_out_is_left_out() {
        let mut v = s();
        let g = &guards()[0];
        g.set(&mut v, json!(3));
        assert_eq!(v["spread_guard_k"], 3);
        assert_eq!(guards_on(&v), 1);
        g.set(&mut v, json!(0.0));
        assert!(v.get("spread_guard_k").is_none());
        guards()[6].set(&mut v, json!(true));
        assert_eq!(guards_on(&v), 1);
    }

    #[test]
    fn triggers_are_added_up_to_five_and_the_last_takes_its_rule_with_it() {
        let mut v = s();
        for _ in 0..9 {
            add_trigger(&mut v);
        }
        assert_eq!(all_triggers(&v).len(), MOST_TRIGGERS);
        combine().set(&mut v, json!("any"));
        *trigger_mut(&mut v, 2) = entry("ma_cross");
        assert_eq!(text(&all_triggers(&v)[2], "kind"), "ma_cross");
        remove_trigger(&mut v, 0);
        assert_eq!(all_triggers(&v).len(), 5);
        for _ in 0..4 {
            remove_trigger(&mut v, 1);
        }
        assert!(v.get("also").is_none() && v.get("combine").is_none());
        assert!(!triggers(false, "").iter().any(|t| t.0 == "vwap"));
        assert!(triggers(true, "level_cluster")
            .iter()
            .any(|t| t.1 == "Level cluster reversal"));
    }

    #[test]
    fn what_the_app_does_not_know_stays() {
        let mut settings = json!({ "strategies": [{ "id": "a", "future": 1, "symbols": ["XAUUSD"] }], "symbols": ["xauusd"], "other": true });
        let mut v = settings["strategies"][0].clone();
        set_mode(&mut v, "auto");
        put(&mut settings, &v);
        put(&mut settings, &new("b", &["BTCUSD".into()]));
        assert_eq!(settings["strategies"][0]["future"], 1);
        assert_eq!(settings["symbols"], json!(["xauusd", "BTCUSD"]));
        assert_eq!(settings["other"], true);
        remove(&mut settings, "a");
        assert_eq!(settings["strategies"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn ways_to_run() {
        let mut v = s();
        for m in ["alert", "auto", "off", "alert"] {
            set_mode(&mut v, m);
            assert_eq!(mode(&v), m);
        }
    }

    #[test]
    fn setups_for_daily_indices_only_show_there() {
        let mut v = s();
        assert!(!setups_for(&v, "").iter().any(|x| x.0 == "ibs_reversion"));
        v["timeframe"] = json!("D1");
        v["symbols"] = json!(["NAS100"]);
        assert!(setups_for(&v, "").iter().any(|x| x.0 == "ibs_reversion"));
        let mut e = entry("research");
        e["model"]["mine"] = json!(1);
        choose_setup(&mut e, "trend_pullback");
        assert_eq!(e["model"]["mine"], 1);
        choose_setup(&mut e, "rsi_pullback");
        assert_eq!(e["model"], json!({ "setup": "rsi_pullback", "slow": 200 }));
    }

    #[test]
    fn checks_in_words() {
        assert_eq!(
            check_words(&check("ema_trend", "M15"), "M15"),
            "Trend agrees (EMA 20 over 50 on M15)"
        );
        assert_eq!(
            check_words(&check("htf_bias", "M15"), "M15"),
            "Bigger picture agrees (H1)"
        );
        assert_eq!(
            check_words(&check("any_of", "M15"), "M15"),
            "Any 1 of: Candle pattern (strong close) or Candle pattern (engulfing)"
        );
        assert_eq!(check_words(&check("when_near", "M15"), "M15"), "When within 0.75 ATR of a day, week or month level or fair value gap: Candle pattern (strong close)");
        assert!(!checks_for(&s(), "", false).iter().any(|c| c.0 == "flow"));
        assert!(checks_for(&new("b", &["BTCUSD".into()]), "", false)
            .iter()
            .any(|c| c.0 == "flow"));
        assert!(!checks_for(&s(), "", true).iter().any(|c| c.0 == "any_of"));
        let mut v = s();
        set_checks(&mut v, vec![check("rsi", "M15")]);
        set_checks(&mut v, vec![]);
        assert!(v.get("confirmations").is_none());
    }

    #[test]
    fn stops_and_targets() {
        let mut v = s();
        v["stop"] = stop("level");
        assert_eq!(stop_words(&v), "Stop beyond the nearest of: support and resistance, day, week and month levels, session highs and lows, with 0.1 ATR of room");
        choose_target(&mut v, true);
        assert!(target_words(&v).ends_with("at least 1R away, else no trade"));
        choose_target(&mut v, false);
        assert!(v.get("target").is_none());
        v["entry"] = entry("vwap");
        set_target_r(&mut v, 0.0);
        assert_eq!(target_words(&v), "target VWAP");
        v["target"] = json!({ "mode": "r_multiple", "r": 3 });
        assert_eq!(target_r(&v), 3.0);
        set_target_r(&mut v, 2.5);
        assert_eq!(v["target"]["r"], 2.5);
    }

    #[test]
    fn the_last_exit_off_gives_the_trades_back() {
        let mut v = s();
        for x in exits() {
            set_exit(&mut v, &x, true);
            assert!(exit_on(&v, &x), "{}", x.key);
        }
        assert!(exit_words(&v).contains("add every 1R, up to 2 times"));
        for x in exits() {
            assert!(v.get("exits").is_some());
            set_exit(&mut v, &x, false);
            assert!(!exit_on(&v, &x), "{}", x.key);
        }
        assert!(v.get("exits").is_none());
    }

    #[test]
    fn times_are_read_strictly() {
        assert_eq!(minute("08:30"), Some(510));
        assert_eq!(minute("24:00"), Some(1440));
        for bad in ["8.30", "24:01", "08:5", "", "+8:30", "08:60"] {
            assert_eq!(minute(bad), None, "{bad}");
        }
        assert_eq!(clock(1440), "00:00");
    }

    #[test]
    fn copies_follow_their_original() {
        let all = [
            json!({ "id": "a" }),
            json!({ "id": "b" }),
            json!({ "id": "c", "split_from": "a" }),
            json!({ "id": "d", "split_from": "gone" }),
        ];
        let o: Vec<_> = order(&all)
            .iter()
            .map(|(s, c)| (text(s, "id"), *c))
            .collect();
        assert_eq!(
            o,
            [
                ("a".into(), false),
                ("c".into(), true),
                ("b".into(), false),
                ("d".into(), false)
            ]
        );
    }

    #[test]
    fn what_was_read_says_what_was_not() {
        let a = json!({ "read_back": ["Gold", "(default) risk 0.5%."], "unread": ["when the moon is full"], "strategy": { "x": 1 } });
        let (taken, left, found) = read("words", &a);
        assert_eq!(taken, ["Gold", "Usual setting: risk 0.5%"]);
        assert_eq!(left, ["when the moon is full"]);
        assert!(found.is_some());
        let (_, left, found) = read(
            "pine",
            &json!({ "not_convertible": ["Can't convert: plot()"], "strategy": null }),
        );
        assert_eq!(left, ["plot()"]);
        assert!(found.is_none());
    }

    #[test]
    fn a_test_in_words() {
        let r = json!({
            "trades": 3, "wins": 2, "losses": 1,
            "money": { "trades_sized": 3, "start_balance": 10000, "end_balance": 10150, "return_pct": 1.5, "risk_pct": 0.5, "currency": "USD", "max_drawdown_pct": 0.5, "max_drawdown_days": 1 },
            "sample": [{ "profit": 100 }, { "profit": -50, "outcome": "loss" }, { "profit": 9, "outcome": "open" }],
            "by_session": { "sessions": [{ "label": "Asia (00:00)", "trades": 1, "total_r": -1 }], "days": [{ "label": "Friday", "trades": 1, "total_r": -1 }], "suggested_uk_hours": [0, 3, 0, 0, 0, 0, 0] },
        });
        assert_eq!(won(&r), "67%");
        assert_eq!(balance(&r), [10000.0, 10100.0, 10050.0]);
        assert_eq!(lost(&r), "▲ Lost in Asia and Friday.");
        assert!(money_line(&r).starts_with("From $10,000 at 0.5% a trade: $10,150 (▲ +1.50%), largest drop ▼ −0.50% (up to 1 day below a high)."), "{}", money_line(&r));
        let c = hours_copy(&s(), &best_hours(&r).unwrap(), "z");
        assert_eq!(
            days_of(&c),
            [false, true, false, false, false, false, false]
        );
        assert_eq!(mode(&c), "off");
        assert_eq!(name(&c), "New strategy, best hours");
        assert_eq!(summary(&c)[5], "Tue, chosen UK hours");
        assert_eq!(cell(Some(&json!({ "total_r": -2.0 }))), "▼ −2.0");
        assert_eq!(cell(Some(&json!({ "invalid": "fast over slow" }))), "—");
        assert_eq!(cell(None), "—");
    }

    #[test]
    fn found_settings_keep_the_strategys_own_name_and_way() {
        let mut mine = s();
        set_mode(&mut mine, "alert");
        let b = better(
            &mine,
            &json!({ "id": "x", "name": "y", "enabled": true, "split_from": "q", "tp_r": 3 }),
        );
        assert_eq!(
            (text(&b, "id"), text(&b, "name"), mode(&b)),
            ("a".into(), "New strategy".into(), "alert")
        );
        assert!(b.get("split_from").is_none());
        assert_eq!(b["tp_r"], 3);
        let r = ready(
            &json!({ "strategy": { "tp_r": 1 }, "on_timeframe": { "H1": { "tp_r": 4 } } }),
            "H1",
        );
        assert_eq!(r, json!({ "tp_r": 4, "timeframe": "H1" }));
    }
}
