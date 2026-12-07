//! Chart scripts: small user programs, written in Rhai with a vocabulary
//! familiar to TradingView Pine users, that read a bar series and draw on the
//! chart. The one runtime the phone (gd-core in the app), the desk and later
//! the web (WASM) share, so a script draws the same everywhere.
//!
//! What a script can do is exactly [`VOCABULARY`] plus Rhai's own language
//! (arithmetic, strings, arrays, loops, functions). It cannot reach a file,
//! the network, the clock, a process or anything that trades: none of those
//! is registered, `eval` and `import` are off, and the build leaves out
//! Rhai's time and module features. Its only outputs are drawings and plots.
//!
//! Every run is bounded: steps of work, call depth, nesting, string, array
//! and map sizes, variables, and a wall-clock budget. A script over any limit
//! stops with a plain-English error and its line number; it never hangs or
//! crashes the host ([`run_isolated`] also contains a panic on its own
//! thread).
//!
//! The model is "whole series at once", not Pine's bar-by-bar: `close` is the
//! array of every close, oldest first, and `sma(close, 20)` returns the whole
//! average. A loop over `0..bar_count` does per-bar logic. See docs/SCRIPTS.md.

mod ta;
mod vocab;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rhai::{AST, EvalAltResult, ParseError, ParseErrorType, Position};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::Bar;

pub use vocab::{OPERATORS, VOCABULARY};

/// How much one run may do. The defaults suit a phone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Rhai operations (roughly: expressions evaluated).
    pub max_operations: u64,
    /// How deep functions may call functions.
    pub max_call_levels: usize,
    /// How deeply expressions may nest (top level; functions get half).
    pub max_expr_depth: usize,
    /// Characters in one string.
    pub max_string_len: usize,
    /// Items in one array, counting arrays inside it.
    pub max_array_len: usize,
    /// Entries in one object map.
    pub max_map_len: usize,
    /// Variables alive at once.
    pub max_variables: usize,
    /// Functions a script may define.
    pub max_functions: usize,
    /// Wall-clock time for one run. (Not enforced on wasm32, which has no
    /// std clock: the operation limit bounds it there.)
    pub budget: Duration,
    /// Bars a script may be given.
    pub max_bars: usize,
    /// Bytes of source.
    pub max_source_bytes: usize,
    /// Drawings one run may make.
    pub max_drawings: usize,
    /// Plotted series one run may make.
    pub max_plots: usize,
    /// Inputs one script may declare.
    pub max_inputs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_operations: 5_000_000,
            max_call_levels: 24,
            max_expr_depth: 64,
            max_string_len: 10_000,
            max_array_len: 50_000,
            max_map_len: 1_000,
            max_variables: 256,
            max_functions: 100,
            budget: Duration::from_millis(500),
            max_bars: 10_000,
            max_source_bytes: MAX_SOURCE_BYTES,
            max_drawings: MAX_DRAWINGS,
            max_plots: 20,
            max_inputs: 32,
        }
    }
}

/// A script's source is at most this many bytes (the hub's limit too).
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// As many drawings as a shared chart holds.
pub const MAX_DRAWINGS: usize = 200;
/// Longest period a built-in takes.
pub const MAX_LENGTH: i64 = 5_000;

// ---- what goes in and comes out -------------------------------------------------

/// One run: a script over bars, with the user's input values by name.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    pub source: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub symbol: String,
    /// The chart's timeframe name, e.g. "H1".
    #[serde(default)]
    pub tf: String,
    /// Oldest first.
    #[serde(default)]
    pub bars: Vec<Bar>,
}

/// An input a script declared, for the app to build its settings form.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InputSpec {
    pub name: String,
    /// int, float, bool or colour.
    pub kind: &'static str,
    pub default: serde_json::Value,
    /// What this run used: the user's value, or the default.
    pub value: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// A plotted line series: one point per bar that has a value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plot {
    pub title: String,
    pub colour: Option<String>,
    pub width: f64,
    /// (bar time in unix seconds, value)
    pub points: Vec<(i64, f64)>,
}

/// A drawing in the shape the app draws and the hub shares (its `DrawingIn`):
/// hline, hray, trend_line, ray, rect or text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Drawing {
    pub shape: &'static str,
    /// (unix seconds, price)
    pub points: Vec<(i64, f64)>,
    pub text: String,
    pub colour: Option<String>,
    pub width: f64,
    pub alert: bool,
    /// The chart's timeframe the script ran on.
    pub timeframe: String,
}

/// Where and why a script failed, in plain English.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScriptError {
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// What a run drew. On an error, `error` says why and the outputs are empty;
/// the inputs declared before the error are still listed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RunOutput {
    pub plots: Vec<Plot>,
    pub drawings: Vec<Drawing>,
    pub inputs: Vec<InputSpec>,
    /// What `print` and `debug` said, capped.
    pub log: Vec<String>,
    pub error: Option<ScriptError>,
    /// Rhai operations used.
    pub operations: u64,
}

// ---- compiling, with a cache -----------------------------------------------------

const AST_CACHE_SIZE: usize = 64;

fn ast_cache() -> &'static Mutex<HashMap<[u8; 32], Arc<AST>>> {
    static CACHE: OnceLock<Mutex<HashMap<[u8; 32], Arc<AST>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Compile a script, or say where it is wrong. Compiled scripts are cached by
/// the hash of their source, so running the same one again skips parsing.
pub fn compile(source: &str, limits: &Limits) -> Result<Arc<AST>, ScriptError> {
    if source.len() > limits.max_source_bytes {
        return Err(ScriptError {
            line: None,
            column: None,
            message: format!("a script is at most {} KB", limits.max_source_bytes / 1024),
        });
    }
    let key: [u8; 32] = Sha256::digest(source.as_bytes()).into();
    if let Some(ast) = ast_cache()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&key)
    {
        return Ok(ast.clone());
    }
    let engine = vocab::engine(vocab::Ctx::new(&[], "", "", BTreeMap::new(), *limits));
    let ast = engine
        .compile_with_scope(&vocab::compile_scope(), source)
        .map_err(|e| parse_error(&e, limits))?;
    let ast = Arc::new(ast);
    let mut cache = ast_cache().lock().unwrap_or_else(|p| p.into_inner());
    if cache.len() >= AST_CACHE_SIZE {
        cache.clear();
    }
    cache.insert(key, ast.clone());
    Ok(ast)
}

/// Whether a script compiles: what the hub checks before it stores one.
pub fn check(source: &str) -> Result<(), ScriptError> {
    compile(source, &Limits::default()).map(|_| ())
}

// ---- running -----------------------------------------------------------------------

/// Run a script on this thread. Prefer [`run_isolated`] from a server.
pub fn run(req: &RunRequest, limits: &Limits) -> RunOutput {
    let failed = |error: ScriptError| RunOutput {
        error: Some(error),
        ..Default::default()
    };
    if req.bars.len() > limits.max_bars {
        return failed(plain(format!(
            "a script runs over at most {} bars",
            limits.max_bars
        )));
    }
    if let Some(bad) = req.bars.iter().position(|b| {
        ![b.open, b.high, b.low, b.close, b.volume]
            .iter()
            .all(|v| v.is_finite())
    }) {
        return failed(plain(format!(
            "bar {bad} has a price or volume that is not a number"
        )));
    }
    if req.bars.windows(2).any(|w| w[1].time <= w[0].time) {
        return failed(plain("bars must be oldest first, one per time".into()));
    }
    let ast = match compile(&req.source, limits) {
        Ok(ast) => ast,
        Err(e) => return failed(e),
    };
    let ctx = vocab::Ctx::new(&req.bars, &req.symbol, &req.tf, req.inputs.clone(), *limits);
    let engine = vocab::engine(ctx.clone());
    let mut scope = vocab::run_scope(&ctx);
    let result = engine.run_ast_with_scope(&mut scope, &ast);
    let state = ctx.take();
    let operations = state.operations;
    match result {
        Ok(()) => RunOutput {
            plots: state.plots,
            drawings: state.drawings,
            inputs: state.inputs,
            log: state.log,
            error: None,
            operations,
        },
        Err(e) => RunOutput {
            inputs: state.inputs,
            log: state.log,
            error: Some(eval_error(&e, limits)),
            operations,
            ..Default::default()
        },
    }
}

/// Run a script on its own thread with a generous stack, so deep script
/// recursion meets the call limit long before the stack's end, and a panic
/// anywhere inside is a plain error rather than the host's.
pub fn run_isolated(req: RunRequest, limits: Limits) -> RunOutput {
    let worker = std::thread::Builder::new()
        .name("chart-script".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || run(&req, &limits));
    match worker.map(|h| h.join()) {
        Ok(Ok(out)) => out,
        Ok(Err(_)) => RunOutput {
            error: Some(plain("the script stopped unexpectedly".into())),
            ..Default::default()
        },
        Err(_) => RunOutput {
            error: Some(plain("the script could not be started".into())),
            ..Default::default()
        },
    }
}

// ---- errors, in plain English ---------------------------------------------------------

fn plain(message: String) -> ScriptError {
    ScriptError {
        line: None,
        column: None,
        message,
    }
}

fn at(pos: Position, message: String) -> ScriptError {
    ScriptError {
        line: pos.line(),
        column: pos.position(),
        message,
    }
}

fn parse_error(e: &ParseError, limits: &Limits) -> ScriptError {
    let message = match e.0.as_ref() {
        ParseErrorType::ExprTooDeep => format!(
            "the script nests too deeply (at most {} levels)",
            limits.max_expr_depth
        ),
        ParseErrorType::VariableUndefined(name) => format!("unknown name `{name}`"),
        ParseErrorType::Reserved(word) => {
            format!("`{word}` is a reserved word and cannot be used here")
        }
        ParseErrorType::TooManyFunctions => format!(
            "a script defines at most {} functions",
            limits.max_functions
        ),
        other => other.to_string(),
    };
    at(e.1, message)
}

/// The function's name from Rhai's "name (type, type)" signature.
fn fn_name(signature: &str) -> &str {
    signature.split([' ', '(']).next().unwrap_or(signature)
}

fn eval_error(e: &EvalAltResult, limits: &Limits) -> ScriptError {
    use EvalAltResult as E;
    let pos = e.position();
    let message = match e {
        // An error inside a script's own function: report the inner one, at its line.
        E::ErrorInFunctionCall(_, _, inner, _) => {
            let inner_err = eval_error(inner, limits);
            return if inner_err.line.is_some() {
                inner_err
            } else {
                ScriptError {
                    line: pos.line(),
                    column: pos.position(),
                    ..inner_err
                }
            };
        }
        E::ErrorTooManyOperations(_) => format!(
            "the script did too much work (more than {} steps) and was stopped; check for a loop that never ends",
            limits.max_operations
        ),
        E::ErrorTerminated(_, _) => format!(
            "the script ran for longer than {} ms and was stopped",
            limits.budget.as_millis()
        ),
        E::ErrorStackOverflow(_) => {
            format!(
                "functions called each other too deeply (more than {} levels) and were stopped",
                limits.max_call_levels
            )
        }
        E::ErrorDataTooLarge(what, _) => {
            let limit = if what.starts_with("Length of string") {
                format!("{} characters", limits.max_string_len)
            } else if what.starts_with("Size of object map") {
                format!("{} entries", limits.max_map_len)
            } else {
                format!("{} items", limits.max_array_len)
            };
            let thing = if what.starts_with("Length of string") {
                "a string"
            } else if what.starts_with("Size of object map") {
                "a map"
            } else {
                "an array"
            };
            format!("{thing} grew too large (the limit is {limit})")
        }
        E::ErrorTooManyVariables(_) => format!(
            "the script made too many variables (at most {})",
            limits.max_variables
        ),
        E::ErrorFunctionNotFound(sig, _) => {
            let name = fn_name(sig);
            if VOCABULARY.contains(&name) {
                format!("{name} was given the wrong kind or number of values ({sig})")
            } else {
                format!("there is no function `{name}` in chart scripts")
            }
        }
        E::ErrorVariableNotFound(name, _) => format!("unknown name `{name}`"),
        E::ErrorRuntime(value, _) => value.to_string(),
        other => {
            let text = other.to_string();
            match text.find(" (line ") {
                Some(i) => text[..i].to_string(),
                None => text,
            }
        }
    };
    at(pos, message)
}

// ---- examples ---------------------------------------------------------------------

/// A shipped example script.
#[derive(Debug, Clone, Serialize)]
pub struct Example {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub source: &'static str,
}

/// The example scripts that ship with the app, each tested.
pub fn examples() -> Vec<Example> {
    vec![
        Example {
            id: "previous-day-levels",
            name: "Previous day high and low",
            description: "Yesterday's high and low as levels, with an alert on each.",
            source: include_str!("examples/previous_day_levels.rhai"),
        },
        Example {
            id: "session-ranges",
            name: "Session ranges",
            description: "The Asia, London and New York session ranges of recent days as zones.",
            source: include_str!("examples/session_ranges.rhai"),
        },
        Example {
            id: "ema-cross",
            name: "EMA cross",
            description: "A fast and a slow EMA, labels where they cross, and alert levels at the last cross.",
            source: include_str!("examples/ema_cross.rhai"),
        },
        Example {
            id: "atr-bands",
            name: "ATR bands",
            description: "An EMA with bands a multiple of ATR above and below it.",
            source: include_str!("examples/atr_bands.rhai"),
        },
    ]
}
