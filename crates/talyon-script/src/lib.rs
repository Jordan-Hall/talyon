//! # `talyon-script` — TalyonScript Language & Non-Repainting Orderflow VM
//!
//! TalyonScript is a source-available, TypeScript-syntax scripting language designed
//! for writing custom indicators and executable trading strategies with first-class
//! access to both OHLCV bars and order-flow microstructure (aggressive buy/sell
//! volume, delta, CVD, order-book depth/imbalance, funding rate, open interest,
//! liquidations, POC, and spread).
//!
//! ## Guarantees
//! - **Non-repainting by construction**: bars are processed strictly oldest-to-newest;
//!   `onBar()` can never inspect future bars (`t + 1`).
//! - **Deterministic & sandboxed**: pure Rust, `#![forbid(unsafe_code)]`, bounded
//!   step/instruction budget, zero filesystem or network access.
//! - **Strategy-ready**: scripts can both plot named indicator streams (`plot(...)`
//!   or `out_<name>(...)`) and emit discrete trade signals (`signal.buy()`,
//!   `signal.sell()`, `signal.exit()`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use talyon_studies::Bar;

/// Maximum VM operations permitted per bar before aborting a runaway script.
pub const MAX_OPS_PER_BAR: usize = 50_000;

/// Per-bar order-flow and microstructure snapshot fed alongside each OHLCV [`Bar`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderflowBar {
    /// Aggressive market buy volume on this bar.
    #[serde(default)]
    pub buy_volume: f64,
    /// Aggressive market sell volume on this bar.
    #[serde(default)]
    pub sell_volume: f64,
    /// Resting bid volume across top book levels.
    #[serde(default)]
    pub book_bid_vol: f64,
    /// Resting ask volume across top book levels.
    #[serde(default)]
    pub book_ask_vol: f64,
    /// Perpetual/futures funding rate (e.g. `0.0001` = 1 bp).
    #[serde(default)]
    pub funding_rate: f64,
    /// Open interest at bar close.
    #[serde(default)]
    pub open_interest: f64,
    /// Forced long liquidation volume on this bar.
    #[serde(default)]
    pub liquidations_long: f64,
    /// Forced short liquidation volume on this bar.
    #[serde(default)]
    pub liquidations_short: f64,
    /// Point of Control (highest-volume price level) for this bar.
    #[serde(default)]
    pub poc: f64,
    /// Bid-ask spread at bar close.
    #[serde(default)]
    pub spread: f64,
}

impl OrderflowBar {
    /// Volume delta (`buy_volume - sell_volume`).
    #[must_use]
    pub fn delta(&self) -> f64 {
        self.buy_volume - self.sell_volume
    }

    /// Order-book imbalance in `[-1.0, +1.0]`: `(bid - ask) / (bid + ask)`.
    #[must_use]
    pub fn book_imbalance(&self) -> f64 {
        let total = self.book_bid_vol + self.book_ask_vol;
        if total > 1e-12 {
            (self.book_bid_vol - self.book_ask_vol) / total
        } else {
            0.0
        }
    }
}

/// One combined market candle + microstructure bar for TalyonScript execution.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScriptBar {
    /// Standard OHLCV bar.
    pub bar: Bar,
    /// Optional order-flow microstructure fields (defaults to zeroes).
    #[serde(default)]
    pub orderflow: OrderflowBar,
}

impl From<Bar> for ScriptBar {
    fn from(bar: Bar) -> Self {
        Self {
            bar,
            orderflow: OrderflowBar::default(),
        }
    }
}

/// Declared script parameter (`param("name", default, ...)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDecl {
    /// Parameter name (accessible as `name` or `p_<name>()`).
    pub name: String,
    /// Default numeric value.
    pub default: f64,
    /// Optional minimum value for UI sliders/validation.
    #[serde(default)]
    pub min: Option<f64>,
    /// Optional maximum value for UI sliders/validation.
    #[serde(default)]
    pub max: Option<f64>,
}

/// Declared input stream mapping (`input("alias", source.field)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputDecl {
    /// Local variable alias (accessible as `alias` or `in_<alias>()`).
    pub alias: String,
    /// Source stream path (e.g. `ohlcv.close`, `orderflow.buy_volume`, `trades.volume`).
    pub source: String,
}

/// Visual placement hint for a declared output stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OutputPane {
    /// Draw overlaid on the main price chart.
    #[default]
    Overlay,
    /// Draw in a separate lower oscillator pane.
    Lower,
}

/// Declared plot output (`output("name", kind, pane)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputDecl {
    /// Output stream name (written via `plot("name", v)` or `out_<name>(v)`).
    pub name: String,
    /// Visual style (`line`, `histogram`, `area`, `dots`).
    pub style: String,
    /// Target chart pane.
    pub pane: OutputPane,
}

/// Discrete execution signal emitted on a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalAction {
    /// Enter or hold long (`+1`).
    Buy,
    /// Enter or hold short (`-1`).
    Sell,
    /// Exit / flatten position (`0`).
    Exit,
}

/// Timestamped signal emitted during script execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmittedSignal {
    /// Bar index (0-based).
    pub bar_index: usize,
    /// Bar Unix timestamp (seconds).
    pub time: i64,
    /// Emitted action.
    pub action: SignalAction,
    /// Close price at signal bar.
    pub price: f64,
}

/// Complete output of running a compiled [`Script`] over a bar series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    /// Declared parameters (with applied overrides).
    pub params: Vec<ParamDecl>,
    /// Declared input mappings.
    pub inputs: Vec<InputDecl>,
    /// Declared output streams.
    pub outputs: Vec<OutputDecl>,
    /// Computed plot values per output stream (one entry per bar; `None` for NaN/unset).
    pub series: BTreeMap<String, Vec<Option<f64>>>,
    /// Per-bar target position (`-1`, `0`, `+1`) ready for `research_gate::backtest_signals_next_open`.
    pub position_signals: Vec<i8>,
    /// Discrete signal events emitted by `signal.buy()` / `signal.sell()` / `signal.exit()`.
    pub events: Vec<EmittedSignal>,
}

/// Compilation or runtime error with 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptError {
    /// 1-based source line number (0 if not tied to a line).
    pub line: usize,
    /// Human-readable error message.
    pub message: String,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}", self.line, self.message)
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for ScriptError {}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum TokKind {
    Ident(String),
    Number(f64),
    Str(String),
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Semi,
    Dot,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Bang,
    Question,
    Eof,
}

#[derive(Debug, Clone)]
struct Tok {
    kind: TokKind,
    line: usize,
}

fn lex(src: &str) -> Result<Vec<Tok>, ScriptError> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < bytes.len() {
        let c = bytes[i] as char;
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c as u8;
            let start_line = line;
            i += 1;
            let mut s = String::new();
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 1;
                    s.push(bytes[i] as char);
                } else {
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    s.push(bytes[i] as char);
                }
                i += 1;
            }
            if i >= bytes.len() {
                return Err(ScriptError {
                    line: start_line,
                    message: "unterminated string literal".into(),
                });
            }
            i += 1;
            out.push(Tok {
                kind: TokKind::Str(s),
                line: start_line,
            });
            continue;
        }
        if c.is_ascii_digit()
            || (c == '.' && i + 1 < bytes.len() && (bytes[i + 1] as char).is_ascii_digit())
        {
            let start = i;
            while i < bytes.len()
                && ((bytes[i] as char).is_ascii_digit() || bytes[i] as char == '.')
            {
                i += 1;
            }
            let num: f64 = src[start..i].parse().map_err(|_| ScriptError {
                line,
                message: format!("invalid number '{}'", &src[start..i]),
            })?;
            out.push(Tok {
                kind: TokKind::Number(num),
                line,
            });
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len()
                && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_')
            {
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::Ident(src[start..i].to_string()),
                line,
            });
            continue;
        }
        let next = bytes.get(i + 1).copied().map(|b| b as char);
        let (kind, adv) = match (c, next) {
            ('+', Some('=')) => (TokKind::PlusAssign, 2),
            ('-', Some('=')) => (TokKind::MinusAssign, 2),
            ('*', Some('=')) => (TokKind::StarAssign, 2),
            ('/', Some('=')) => (TokKind::SlashAssign, 2),
            ('=', Some('=')) => (TokKind::Eq, 2),
            ('!', Some('=')) => (TokKind::Ne, 2),
            ('<', Some('=')) => (TokKind::Le, 2),
            ('>', Some('=')) => (TokKind::Ge, 2),
            ('&', Some('&')) => (TokKind::And, 2),
            ('|', Some('|')) => (TokKind::Or, 2),
            ('(', _) => (TokKind::LParen, 1),
            (')', _) => (TokKind::RParen, 1),
            ('{', _) => (TokKind::LBrace, 1),
            ('}', _) => (TokKind::RBrace, 1),
            (',', _) => (TokKind::Comma, 1),
            (':', _) => (TokKind::Colon, 1),
            (';', _) => (TokKind::Semi, 1),
            ('.', _) => (TokKind::Dot, 1),
            ('+', _) => (TokKind::Plus, 1),
            ('-', _) => (TokKind::Minus, 1),
            ('*', _) => (TokKind::Star, 1),
            ('/', _) => (TokKind::Slash, 1),
            ('%', _) => (TokKind::Percent, 1),
            ('=', _) => (TokKind::Assign, 1),
            ('<', _) => (TokKind::Lt, 1),
            ('>', _) => (TokKind::Gt, 1),
            ('!', _) => (TokKind::Bang, 1),
            ('?', _) => (TokKind::Question, 1),
            _ => {
                return Err(ScriptError {
                    line,
                    message: format!("unexpected character '{c}'"),
                });
            }
        };
        i += adv;
        out.push(Tok { kind, line });
    }

    out.push(Tok {
        kind: TokKind::Eof,
        line,
    });
    Ok(out)
}

// ---------------------------------------------------------------------------
// AST & Parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Expr {
    Num(f64),
    Bool(bool),
    Str(String),
    Var(String),
    Member {
        obj: String,
        field: String,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then_e: Box<Expr>,
        else_e: Box<Expr>,
    },
    Call {
        site_id: usize,
        callee: String,
        args: Vec<Expr>,
    },
}

#[derive(Debug, Clone, Copy)]
enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone)]
enum Stmt {
    Let {
        name: String,
        expr: Expr,
    },
    Assign {
        name: String,
        op: Option<BinOp>,
        expr: Expr,
    },
    Expr(Expr),
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
}

/// A compiled TalyonScript ready to run deterministically over any bar series.
#[derive(Debug, Clone)]
pub struct Script {
    params: Vec<ParamDecl>,
    inputs: Vec<InputDecl>,
    outputs: Vec<OutputDecl>,
    init_stmts: Vec<Stmt>,
    on_start: Vec<Stmt>,
    on_bar: Vec<Stmt>,
    callsite_count: usize,
}

impl Script {
    /// Declared parameters for UI / MCP introspection.
    #[must_use]
    pub fn params(&self) -> &[ParamDecl] {
        &self.params
    }

    /// Declared input streams.
    #[must_use]
    pub fn inputs(&self) -> &[InputDecl] {
        &self.inputs
    }

    /// Declared output streams.
    #[must_use]
    pub fn outputs(&self) -> &[OutputDecl] {
        &self.outputs
    }
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    next_site: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

    fn line(&self) -> usize {
        self.peek().line
    }

    fn eat_semi(&mut self) {
        while matches!(self.peek().kind, TokKind::Semi) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, expected: &TokKind) -> Result<(), ScriptError> {
        if &self.peek().kind == expected {
            self.pos += 1;
            Ok(())
        } else {
            Err(ScriptError {
                line: self.line(),
                message: format!("expected {:?}, found {:?}", expected, self.peek().kind),
            })
        }
    }

    fn expect_ident(&mut self) -> Result<String, ScriptError> {
        match self.peek().kind.clone() {
            TokKind::Ident(s) => {
                self.pos += 1;
                Ok(s)
            }
            other => Err(ScriptError {
                line: self.line(),
                message: format!("expected identifier, found {other:?}"),
            }),
        }
    }

    fn expect_str(&mut self) -> Result<String, ScriptError> {
        match self.peek().kind.clone() {
            TokKind::Str(s) => {
                self.pos += 1;
                Ok(s)
            }
            other => Err(ScriptError {
                line: self.line(),
                message: format!("expected string literal, found {other:?}"),
            }),
        }
    }

    fn skip_optional_type_annotation(&mut self) {
        if matches!(self.peek().kind, TokKind::Colon) {
            self.pos += 1;
            if matches!(self.peek().kind, TokKind::Ident(_)) {
                self.pos += 1;
            }
        }
    }

    fn parse_script(&mut self) -> Result<Script, ScriptError> {
        let mut params = Vec::new();
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut init_stmts = Vec::new();
        let mut on_start = Vec::new();
        let mut on_bar = Vec::new();

        self.eat_semi();
        while !matches!(self.peek().kind, TokKind::Eof) {
            match self.peek().kind.clone() {
                TokKind::Ident(ref kw) if kw == "param" => {
                    params.push(self.parse_param_decl()?);
                }
                TokKind::Ident(ref kw) if kw == "input" => {
                    inputs.push(self.parse_input_decl()?);
                }
                TokKind::Ident(ref kw) if kw == "output" => {
                    outputs.push(self.parse_output_decl()?);
                }
                TokKind::Ident(ref kw) if kw == "function" => {
                    self.pos += 1;
                    let name = self.expect_ident()?;
                    self.expect(&TokKind::LParen)?;
                    self.expect(&TokKind::RParen)?;
                    self.skip_optional_type_annotation();
                    let body = self.parse_block()?;
                    match name.as_str() {
                        "onStart" | "on_start" => on_start = body,
                        "onBar" | "on_bar" => on_bar = body,
                        other => {
                            return Err(ScriptError {
                                line: self.line(),
                                message: format!(
                                    "unknown lifecycle function '{other}'; expected onStart or onBar"
                                ),
                            });
                        }
                    }
                }
                TokKind::Ident(ref kw) if kw == "onBar" || kw == "on_bar" => {
                    self.pos += 1;
                    on_bar = self.parse_block()?;
                }
                TokKind::Ident(ref kw) if kw == "onStart" || kw == "on_start" => {
                    self.pos += 1;
                    on_start = self.parse_block()?;
                }
                _ => {
                    init_stmts.push(self.parse_stmt()?);
                }
            }
            self.eat_semi();
        }

        if on_bar.is_empty() && init_stmts.is_empty() {
            return Err(ScriptError {
                line: 1,
                message: "script must define an onBar() function or executable statements".into(),
            });
        }
        // Allow compact single-block scripts without explicit `function onBar() {}` wrapper.
        if on_bar.is_empty() {
            on_bar = std::mem::take(&mut init_stmts);
        }

        Ok(Script {
            params,
            inputs,
            outputs,
            init_stmts,
            on_start,
            on_bar,
            callsite_count: self.next_site,
        })
    }

    fn parse_param_decl(&mut self) -> Result<ParamDecl, ScriptError> {
        self.pos += 1; // param
        self.expect(&TokKind::LParen)?;
        let name = self.expect_str()?;
        self.expect(&TokKind::Comma)?;
        let default = self.parse_signed_number()?;
        let mut min = None;
        let mut max = None;
        if matches!(self.peek().kind, TokKind::Comma) {
            self.pos += 1;
            if matches!(self.peek().kind, TokKind::LBrace) {
                let opts = self.parse_object_options()?;
                min = opts.get("min").copied();
                max = opts.get("max").copied();
            }
        }
        self.expect(&TokKind::RParen)?;
        Ok(ParamDecl {
            name,
            default,
            min,
            max,
        })
    }

    fn parse_input_decl(&mut self) -> Result<InputDecl, ScriptError> {
        self.pos += 1; // input
        self.expect(&TokKind::LParen)?;
        let alias = self.expect_str()?;
        self.expect(&TokKind::Comma)?;
        let source = if let TokKind::Str(s) = self.peek().kind.clone() {
            self.pos += 1;
            s
        } else {
            let a = self.expect_ident()?;
            if matches!(self.peek().kind, TokKind::Dot) {
                self.pos += 1;
                let b = self.expect_ident()?;
                format!("{a}.{b}")
            } else {
                a
            }
        };
        if matches!(self.peek().kind, TokKind::Comma) {
            self.pos += 1;
            if matches!(self.peek().kind, TokKind::LBrace) {
                let _ = self.parse_object_options()?;
            }
        }
        self.expect(&TokKind::RParen)?;
        Ok(InputDecl { alias, source })
    }

    fn parse_output_decl(&mut self) -> Result<OutputDecl, ScriptError> {
        self.pos += 1; // output
        self.expect(&TokKind::LParen)?;
        let name = self.expect_str()?;
        let mut style = "line".to_string();
        let mut pane = OutputPane::Overlay;
        if matches!(self.peek().kind, TokKind::Comma) {
            self.pos += 1;
            style = match self.peek().kind.clone() {
                TokKind::Ident(s) | TokKind::Str(s) => {
                    self.pos += 1;
                    s
                }
                _ => "line".into(),
            };
        }
        if matches!(self.peek().kind, TokKind::Comma) {
            self.pos += 1;
            if let TokKind::Ident(s) | TokKind::Str(s) = self.peek().kind.clone() {
                self.pos += 1;
                if s.eq_ignore_ascii_case("lower") {
                    pane = OutputPane::Lower;
                }
            }
        }
        if matches!(self.peek().kind, TokKind::Comma) {
            self.pos += 1;
            if matches!(self.peek().kind, TokKind::LBrace) {
                let _ = self.parse_object_options()?;
            }
        }
        self.expect(&TokKind::RParen)?;
        Ok(OutputDecl { name, style, pane })
    }

    fn parse_signed_number(&mut self) -> Result<f64, ScriptError> {
        let neg = if matches!(self.peek().kind, TokKind::Minus) {
            self.pos += 1;
            true
        } else {
            false
        };
        match self.peek().kind {
            TokKind::Number(n) => {
                self.pos += 1;
                Ok(if neg { -n } else { n })
            }
            _ => Err(ScriptError {
                line: self.line(),
                message: "expected numeric literal".into(),
            }),
        }
    }

    fn parse_object_options(&mut self) -> Result<BTreeMap<String, f64>, ScriptError> {
        self.expect(&TokKind::LBrace)?;
        let mut map = BTreeMap::new();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            let key = match self.peek().kind.clone() {
                TokKind::Ident(s) | TokKind::Str(s) => {
                    self.pos += 1;
                    s
                }
                _ => {
                    self.pos += 1;
                    continue;
                }
            };
            self.expect(&TokKind::Colon)?;
            match self.peek().kind {
                TokKind::Number(_) | TokKind::Minus => {
                    let v = self.parse_signed_number()?;
                    map.insert(key, v);
                }
                TokKind::Str(_) | TokKind::Ident(_) => {
                    self.pos += 1;
                }
                TokKind::LBrace => {
                    let _ = self.parse_object_options()?;
                }
                _ => {
                    self.pos += 1;
                }
            }
            if matches!(self.peek().kind, TokKind::Comma) {
                self.pos += 1;
            }
        }
        self.expect(&TokKind::RBrace)?;
        Ok(map)
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, ScriptError> {
        self.expect(&TokKind::LBrace)?;
        let mut stmts = Vec::new();
        self.eat_semi();
        while !matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            stmts.push(self.parse_stmt()?);
            self.eat_semi();
        }
        self.expect(&TokKind::RBrace)?;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ScriptError> {
        match self.peek().kind.clone() {
            TokKind::Ident(ref kw) if kw == "let" || kw == "const" || kw == "var" => {
                self.pos += 1;
                let name = self.expect_ident()?;
                self.skip_optional_type_annotation();
                self.expect(&TokKind::Assign)?;
                let expr = self.parse_expr()?;
                Ok(Stmt::Let { name, expr })
            }
            TokKind::Ident(ref kw) if kw == "if" => {
                self.pos += 1;
                let has_paren = matches!(self.peek().kind, TokKind::LParen);
                if has_paren {
                    self.pos += 1;
                }
                let cond = self.parse_expr()?;
                if has_paren {
                    self.expect(&TokKind::RParen)?;
                }
                let then_body = self.parse_block()?;
                let else_body = if matches!(&self.peek().kind, TokKind::Ident(s) if s == "else") {
                    self.pos += 1;
                    if matches!(&self.peek().kind, TokKind::Ident(s) if s == "if") {
                        vec![self.parse_stmt()?]
                    } else {
                        self.parse_block()?
                    }
                } else {
                    Vec::new()
                };
                Ok(Stmt::If {
                    cond,
                    then_body,
                    else_body,
                })
            }
            TokKind::Ident(name) => {
                let next = self.toks.get(self.pos + 1).map(|t| &t.kind);
                let assign_op = match next {
                    Some(TokKind::Assign) => Some(None),
                    Some(TokKind::PlusAssign) => Some(Some(BinOp::Add)),
                    Some(TokKind::MinusAssign) => Some(Some(BinOp::Sub)),
                    Some(TokKind::StarAssign) => Some(Some(BinOp::Mul)),
                    Some(TokKind::SlashAssign) => Some(Some(BinOp::Div)),
                    _ => None,
                };
                if let Some(op) = assign_op {
                    self.pos += 2;
                    let expr = self.parse_expr()?;
                    Ok(Stmt::Assign { name, op, expr })
                } else {
                    Ok(Stmt::Expr(self.parse_expr()?))
                }
            }
            _ => Ok(Stmt::Expr(self.parse_expr()?)),
        }
    }

    fn parse_expr(&mut self) -> Result<Expr, ScriptError> {
        let cond = self.parse_or()?;
        if matches!(self.peek().kind, TokKind::Question) {
            self.pos += 1;
            let then_e = self.parse_expr()?;
            self.expect(&TokKind::Colon)?;
            let else_e = self.parse_expr()?;
            return Ok(Expr::Ternary {
                cond: Box::new(cond),
                then_e: Box::new(then_e),
                else_e: Box::new(else_e),
            });
        }
        Ok(cond)
    }

    fn parse_or(&mut self) -> Result<Expr, ScriptError> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek().kind, TokKind::Or) {
            self.pos += 1;
            let rhs = self.parse_and()?;
            lhs = Expr::Binary {
                op: BinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, ScriptError> {
        let mut lhs = self.parse_eq()?;
        while matches!(self.peek().kind, TokKind::And) {
            self.pos += 1;
            let rhs = self.parse_eq()?;
            lhs = Expr::Binary {
                op: BinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_eq(&mut self) -> Result<Expr, ScriptError> {
        let mut lhs = self.parse_cmp()?;
        while let Some(op) = match self.peek().kind {
            TokKind::Eq => Some(BinOp::Eq),
            TokKind::Ne => Some(BinOp::Ne),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_cmp()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<Expr, ScriptError> {
        let mut lhs = self.parse_add()?;
        while let Some(op) = match self.peek().kind {
            TokKind::Lt => Some(BinOp::Lt),
            TokKind::Le => Some(BinOp::Le),
            TokKind::Gt => Some(BinOp::Gt),
            TokKind::Ge => Some(BinOp::Ge),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_add()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, ScriptError> {
        let mut lhs = self.parse_mul()?;
        while let Some(op) = match self.peek().kind {
            TokKind::Plus => Some(BinOp::Add),
            TokKind::Minus => Some(BinOp::Sub),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_mul()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, ScriptError> {
        let mut lhs = self.parse_unary()?;
        while let Some(op) = match self.peek().kind {
            TokKind::Star => Some(BinOp::Mul),
            TokKind::Slash => Some(BinOp::Div),
            TokKind::Percent => Some(BinOp::Rem),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ScriptError> {
        match self.peek().kind {
            TokKind::Minus => {
                self.pos += 1;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            TokKind::Bang => {
                self.pos += 1;
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, ScriptError> {
        match self.peek().kind.clone() {
            TokKind::Number(n) => {
                self.pos += 1;
                Ok(Expr::Num(n))
            }
            TokKind::Str(s) => {
                self.pos += 1;
                Ok(Expr::Str(s))
            }
            TokKind::Ident(s) if s == "true" => {
                self.pos += 1;
                Ok(Expr::Bool(true))
            }
            TokKind::Ident(s) if s == "false" => {
                self.pos += 1;
                Ok(Expr::Bool(false))
            }
            TokKind::Ident(name) => {
                self.pos += 1;
                if matches!(self.peek().kind, TokKind::Dot) {
                    self.pos += 1;
                    let field = self.expect_ident()?;
                    if matches!(self.peek().kind, TokKind::LParen) {
                        let args = self.parse_call_args()?;
                        let site_id = self.next_site;
                        self.next_site += 1;
                        return Ok(Expr::Call {
                            site_id,
                            callee: format!("{name}.{field}"),
                            args,
                        });
                    }
                    return Ok(Expr::Member { obj: name, field });
                }
                if matches!(self.peek().kind, TokKind::LParen) {
                    let args = self.parse_call_args()?;
                    let site_id = self.next_site;
                    self.next_site += 1;
                    return Ok(Expr::Call {
                        site_id,
                        callee: name,
                        args,
                    });
                }
                Ok(Expr::Var(name))
            }
            TokKind::LParen => {
                self.pos += 1;
                let e = self.parse_expr()?;
                self.expect(&TokKind::RParen)?;
                Ok(e)
            }
            other => Err(ScriptError {
                line: self.line(),
                message: format!("unexpected token {other:?} in expression"),
            }),
        }
    }

    fn parse_call_args(&mut self) -> Result<Vec<Expr>, ScriptError> {
        self.expect(&TokKind::LParen)?;
        let mut args = Vec::new();
        while !matches!(self.peek().kind, TokKind::RParen | TokKind::Eof) {
            args.push(self.parse_expr()?);
            if matches!(self.peek().kind, TokKind::Comma) {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.expect(&TokKind::RParen)?;
        Ok(args)
    }
}

/// Compile TalyonScript source code into a deterministic [`Script`].
pub fn compile(source: &str) -> Result<Script, ScriptError> {
    let toks = lex(source)?;
    let mut parser = Parser {
        toks,
        pos: 0,
        next_site: 0,
    };
    parser.parse_script()
}

// ---------------------------------------------------------------------------
// Stateful Non-Repainting Bar-by-Bar VM
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Val {
    Num(f64),
    Bool(bool),
    Str(String),
}

impl Val {
    fn as_num(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            Val::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Val::Str(_) => f64::NAN,
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::Num(n) => n.is_finite() && *n != 0.0,
            Val::Str(s) => !s.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct SiteState {
    window: VecDeque<f64>,
    ema: Option<f64>,
    prev_val: Option<f64>,
    prev_a: Option<f64>,
    prev_b: Option<f64>,
    avg_gain: Option<f64>,
    avg_loss: Option<f64>,
}

struct Vm {
    vars: BTreeMap<String, Val>,
    params: BTreeMap<String, f64>,
    inputs: Vec<InputDecl>,
    sites: Vec<SiteState>,
    bar: ScriptBar,
    bar_index: usize,
    running_cvd: f64,
    bar_plots: BTreeMap<String, f64>,
    bar_signal: Option<SignalAction>,
    ops: usize,
}

impl Vm {
    fn resolve_source(&self, source: &str) -> f64 {
        match source {
            "ohlcv.open" | "open" => self.bar.bar.open,
            "ohlcv.high" | "high" => self.bar.bar.high,
            "ohlcv.low" | "low" => self.bar.bar.low,
            "ohlcv.close" | "close" => self.bar.bar.close,
            "ohlcv.volume" | "volume" => self.bar.bar.volume,
            "ohlcv.time" | "time" => self.bar.bar.time as f64,
            "orderflow.buy_volume" | "trades.buy_volume" => self.bar.orderflow.buy_volume,
            "orderflow.sell_volume" | "trades.sell_volume" => self.bar.orderflow.sell_volume,
            "orderflow.delta" => self.bar.orderflow.delta(),
            "orderflow.cvd" => self.running_cvd,
            "orderflow.book_bid_vol" => self.bar.orderflow.book_bid_vol,
            "orderflow.book_ask_vol" => self.bar.orderflow.book_ask_vol,
            "orderflow.book_imbalance" => self.bar.orderflow.book_imbalance(),
            "orderflow.funding_rate" => self.bar.orderflow.funding_rate,
            "orderflow.open_interest" => self.bar.orderflow.open_interest,
            "orderflow.liquidations_long" => self.bar.orderflow.liquidations_long,
            "orderflow.liquidations_short" => self.bar.orderflow.liquidations_short,
            "orderflow.poc" => self.bar.orderflow.poc,
            "orderflow.spread" => self.bar.orderflow.spread,
            _ => f64::NAN,
        }
    }

    fn refresh_bar_bindings(&mut self) {
        self.vars.insert("open".into(), Val::Num(self.bar.bar.open));
        self.vars.insert("high".into(), Val::Num(self.bar.bar.high));
        self.vars.insert("low".into(), Val::Num(self.bar.bar.low));
        self.vars
            .insert("close".into(), Val::Num(self.bar.bar.close));
        self.vars
            .insert("volume".into(), Val::Num(self.bar.bar.volume));
        self.vars
            .insert("bar_index".into(), Val::Num(self.bar_index as f64));
        for inp in self.inputs.clone() {
            let v = self.resolve_source(&inp.source);
            self.vars.insert(inp.alias, Val::Num(v));
        }
    }

    fn exec_block(&mut self, stmts: &[Stmt]) -> Result<(), ScriptError> {
        for s in stmts {
            self.step()?;
            self.exec_stmt(s)?;
        }
        Ok(())
    }

    fn step(&mut self) -> Result<(), ScriptError> {
        self.ops += 1;
        if self.ops > MAX_OPS_PER_BAR {
            return Err(ScriptError {
                line: 0,
                message: format!("exceeded instruction budget ({MAX_OPS_PER_BAR} ops/bar)"),
            });
        }
        Ok(())
    }

    fn exec_stmt(&mut self, stmt: &Stmt) -> Result<(), ScriptError> {
        match stmt {
            Stmt::Let { name, expr } => {
                let v = self.eval_expr(expr)?;
                self.vars.insert(name.clone(), v);
            }
            Stmt::Assign { name, op, expr } => {
                let rhs = self.eval_expr(expr)?;
                let val = match op {
                    None => rhs,
                    Some(bop) => {
                        let cur = self
                            .vars
                            .get(name)
                            .cloned()
                            .unwrap_or(Val::Num(0.0))
                            .as_num();
                        Val::Num(apply_num_bin(*bop, cur, rhs.as_num()))
                    }
                };
                self.vars.insert(name.clone(), val);
            }
            Stmt::Expr(e) => {
                let _ = self.eval_expr(e)?;
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                if self.eval_expr(cond)?.as_bool() {
                    self.exec_block(then_body)?;
                } else {
                    self.exec_block(else_body)?;
                }
            }
        }
        Ok(())
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Val, ScriptError> {
        self.step()?;
        match expr {
            Expr::Num(n) => Ok(Val::Num(*n)),
            Expr::Bool(b) => Ok(Val::Bool(*b)),
            Expr::Str(s) => Ok(Val::Str(s.clone())),
            Expr::Var(name) => {
                if let Some(v) = self.vars.get(name) {
                    return Ok(v.clone());
                }
                if let Some(p) = self.params.get(name) {
                    return Ok(Val::Num(*p));
                }
                Ok(Val::Num(self.resolve_source(name)))
            }
            Expr::Member { obj, field } => {
                Ok(Val::Num(self.resolve_source(&format!("{obj}.{field}"))))
            }
            Expr::Unary { op, expr } => {
                let v = self.eval_expr(expr)?;
                Ok(match op {
                    UnaryOp::Neg => Val::Num(-v.as_num()),
                    UnaryOp::Not => Val::Bool(!v.as_bool()),
                })
            }
            Expr::Binary { op, lhs, rhs } => {
                if matches!(op, BinOp::And) {
                    let l = self.eval_expr(lhs)?.as_bool();
                    return Ok(Val::Bool(l && self.eval_expr(rhs)?.as_bool()));
                }
                if matches!(op, BinOp::Or) {
                    let l = self.eval_expr(lhs)?.as_bool();
                    return Ok(Val::Bool(l || self.eval_expr(rhs)?.as_bool()));
                }
                let a = self.eval_expr(lhs)?.as_num();
                let b = self.eval_expr(rhs)?.as_num();
                Ok(match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        Val::Num(apply_num_bin(*op, a, b))
                    }
                    BinOp::Eq => Val::Bool((a - b).abs() < 1e-12),
                    BinOp::Ne => Val::Bool((a - b).abs() >= 1e-12),
                    BinOp::Lt => Val::Bool(a < b),
                    BinOp::Le => Val::Bool(a <= b),
                    BinOp::Gt => Val::Bool(a > b),
                    BinOp::Ge => Val::Bool(a >= b),
                    BinOp::And | BinOp::Or => unreachable!(),
                })
            }
            Expr::Ternary {
                cond,
                then_e,
                else_e,
            } => {
                if self.eval_expr(cond)?.as_bool() {
                    self.eval_expr(then_e)
                } else {
                    self.eval_expr(else_e)
                }
            }
            Expr::Call {
                site_id,
                callee,
                args,
            } => self.eval_call(*site_id, callee, args),
        }
    }

    fn eval_call(
        &mut self,
        site_id: usize,
        callee: &str,
        args: &[Expr],
    ) -> Result<Val, ScriptError> {
        // wrun-compatible helpers: p_<param>(), in_<input>(), out_<output>(v)
        if let Some(pname) = callee.strip_prefix("p_") {
            return Ok(Val::Num(*self.params.get(pname).unwrap_or(&f64::NAN)));
        }
        if let Some(iname) = callee.strip_prefix("in_") {
            return Ok(self.vars.get(iname).cloned().unwrap_or(Val::Num(f64::NAN)));
        }
        if let Some(oname) = callee.strip_prefix("out_") {
            let v = if let Some(a) = args.first() {
                self.eval_expr(a)?.as_num()
            } else {
                f64::NAN
            };
            self.bar_plots.insert(oname.to_string(), v);
            return Ok(Val::Num(v));
        }

        match callee {
            "plot" => {
                let name = match args.first().map(|a| self.eval_expr(a)).transpose()? {
                    Some(Val::Str(s)) => s,
                    _ => "out".into(),
                };
                let v = match args.get(1).map(|a| self.eval_expr(a)).transpose()? {
                    Some(val) => val.as_num(),
                    None => f64::NAN,
                };
                self.bar_plots.insert(name, v);
                Ok(Val::Num(v))
            }
            "signal.buy" | "strategy.buy" => {
                self.bar_signal = Some(SignalAction::Buy);
                Ok(Val::Bool(true))
            }
            "signal.sell" | "strategy.sell" => {
                self.bar_signal = Some(SignalAction::Sell);
                Ok(Val::Bool(true))
            }
            "signal.exit" | "strategy.exit" => {
                self.bar_signal = Some(SignalAction::Exit);
                Ok(Val::Bool(true))
            }
            "abs" | "Math.abs" => Ok(Val::Num(self.arg_num(args, 0)?.abs())),
            "sqrt" | "Math.sqrt" => Ok(Val::Num(self.arg_num(args, 0)?.sqrt())),
            "min" | "Math.min" => Ok(Val::Num(self.arg_num(args, 0)?.min(self.arg_num(args, 1)?))),
            "max" | "Math.max" => Ok(Val::Num(self.arg_num(args, 0)?.max(self.arg_num(args, 1)?))),
            "clamp" => {
                let x = self.arg_num(args, 0)?;
                let lo = self.arg_num(args, 1)?;
                let hi = self.arg_num(args, 2)?;
                Ok(Val::Num(x.clamp(lo, hi)))
            }
            "nz" => {
                let x = self.arg_num(args, 0)?;
                let repl = if args.len() > 1 {
                    self.arg_num(args, 1)?
                } else {
                    0.0
                };
                Ok(Val::Num(if x.is_finite() { x } else { repl }))
            }
            "isNaN" | "isnan" => Ok(Val::Bool(!self.arg_num(args, 0)?.is_finite())),
            "sma" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)?;
                let st = &mut self.sites[site_id];
                if x.is_finite() {
                    st.window.push_back(x);
                    while st.window.len() > len {
                        st.window.pop_front();
                    }
                }
                let out = if st.window.len() == len {
                    st.window.iter().sum::<f64>() / len as f64
                } else {
                    f64::NAN
                };
                Ok(Val::Num(out))
            }
            "ema" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)?;
                let alpha = 2.0 / (len as f64 + 1.0);
                let st = &mut self.sites[site_id];
                let out = if x.is_finite() {
                    let next = match st.ema {
                        Some(prev) => alpha * x + (1.0 - alpha) * prev,
                        None => x,
                    };
                    st.ema = Some(next);
                    next
                } else {
                    st.ema.unwrap_or(f64::NAN)
                };
                Ok(Val::Num(out))
            }
            "stdev" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)?;
                let st = &mut self.sites[site_id];
                if x.is_finite() {
                    st.window.push_back(x);
                    while st.window.len() > len {
                        st.window.pop_front();
                    }
                }
                let out = if st.window.len() >= 2 {
                    let mean = st.window.iter().sum::<f64>() / st.window.len() as f64;
                    let var = st.window.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                        / st.window.len() as f64;
                    var.sqrt()
                } else {
                    f64::NAN
                };
                Ok(Val::Num(out))
            }
            "zscore" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)?;
                let st = &mut self.sites[site_id];
                if x.is_finite() {
                    st.window.push_back(x);
                    while st.window.len() > len {
                        st.window.pop_front();
                    }
                }
                let out = if st.window.len() >= 2 && x.is_finite() {
                    let mean = st.window.iter().sum::<f64>() / st.window.len() as f64;
                    let sd = (st.window.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                        / st.window.len() as f64)
                        .sqrt();
                    if sd > 1e-12 { (x - mean) / sd } else { 0.0 }
                } else {
                    f64::NAN
                };
                Ok(Val::Num(out))
            }
            "highest" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)?;
                let st = &mut self.sites[site_id];
                if x.is_finite() {
                    st.window.push_back(x);
                    while st.window.len() > len {
                        st.window.pop_front();
                    }
                }
                let out = st.window.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                Ok(Val::Num(if out.is_finite() { out } else { f64::NAN }))
            }
            "lowest" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)?;
                let st = &mut self.sites[site_id];
                if x.is_finite() {
                    st.window.push_back(x);
                    while st.window.len() > len {
                        st.window.pop_front();
                    }
                }
                let out = st.window.iter().copied().fold(f64::INFINITY, f64::min);
                Ok(Val::Num(if out.is_finite() { out } else { f64::NAN }))
            }
            "rsi" => {
                let x = self.arg_num(args, 0)?;
                let len = self.arg_len(args, 1)? as f64;
                let st = &mut self.sites[site_id];
                let out = if x.is_finite() {
                    let res = if let Some(prev) = st.prev_val {
                        let diff = x - prev;
                        let gain = diff.max(0.0);
                        let loss = (-diff).max(0.0);
                        let ag = match st.avg_gain {
                            Some(g) => (g * (len - 1.0) + gain) / len,
                            None => gain,
                        };
                        let al = match st.avg_loss {
                            Some(l) => (l * (len - 1.0) + loss) / len,
                            None => loss,
                        };
                        st.avg_gain = Some(ag);
                        st.avg_loss = Some(al);
                        if al <= 1e-12 {
                            100.0
                        } else {
                            100.0 - 100.0 / (1.0 + ag / al)
                        }
                    } else {
                        50.0
                    };
                    st.prev_val = Some(x);
                    res
                } else {
                    f64::NAN
                };
                Ok(Val::Num(out))
            }
            "crossover" => {
                let a = self.arg_num(args, 0)?;
                let b = self.arg_num(args, 1)?;
                let st = &mut self.sites[site_id];
                let crossed = match (st.prev_a, st.prev_b) {
                    (Some(pa), Some(pb)) => pa <= pb && a > b,
                    _ => false,
                };
                st.prev_a = Some(a);
                st.prev_b = Some(b);
                Ok(Val::Bool(crossed))
            }
            "crossunder" => {
                let a = self.arg_num(args, 0)?;
                let b = self.arg_num(args, 1)?;
                let st = &mut self.sites[site_id];
                let crossed = match (st.prev_a, st.prev_b) {
                    (Some(pa), Some(pb)) => pa >= pb && a < b,
                    _ => false,
                };
                st.prev_a = Some(a);
                st.prev_b = Some(b);
                Ok(Val::Bool(crossed))
            }
            other => Err(ScriptError {
                line: 0,
                message: format!("unknown function '{other}'"),
            }),
        }
    }

    fn arg_num(&mut self, args: &[Expr], idx: usize) -> Result<f64, ScriptError> {
        let e = args.get(idx).ok_or_else(|| ScriptError {
            line: 0,
            message: format!("missing argument at index {idx}"),
        })?;
        Ok(self.eval_expr(e)?.as_num())
    }

    fn arg_len(&mut self, args: &[Expr], idx: usize) -> Result<usize, ScriptError> {
        let n = self.arg_num(args, idx)?;
        Ok(if n.is_finite() {
            (n.round() as isize).clamp(1, 5000) as usize
        } else {
            1
        })
    }
}

fn apply_num_bin(op: BinOp, a: f64, b: f64) -> f64 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => {
            if b.abs() < 1e-12 {
                f64::NAN
            } else {
                a / b
            }
        }
        BinOp::Rem => {
            if b.abs() < 1e-12 {
                f64::NAN
            } else {
                a % b
            }
        }
        _ => f64::NAN,
    }
}

/// Run a compiled [`Script`] over `bars` with optional parameter overrides.
pub fn run(
    script: &Script,
    bars: &[ScriptBar],
    param_overrides: &BTreeMap<String, f64>,
) -> Result<RunResult, ScriptError> {
    let mut params_map = BTreeMap::new();
    let mut resolved_params = Vec::with_capacity(script.params.len());
    for p in &script.params {
        let mut v = param_overrides.get(&p.name).copied().unwrap_or(p.default);
        if let Some(lo) = p.min {
            v = v.max(lo);
        }
        if let Some(hi) = p.max {
            v = v.min(hi);
        }
        params_map.insert(p.name.clone(), v);
        resolved_params.push(ParamDecl {
            default: v,
            ..p.clone()
        });
    }

    let mut vm = Vm {
        vars: BTreeMap::new(),
        params: params_map,
        inputs: script.inputs.clone(),
        sites: vec![SiteState::default(); script.callsite_count],
        bar: ScriptBar {
            bar: Bar {
                time: 0,
                open: 0.0,
                high: 0.0,
                low: 0.0,
                close: 0.0,
                volume: 0.0,
            },
            orderflow: OrderflowBar::default(),
        },
        bar_index: 0,
        running_cvd: 0.0,
        bar_plots: BTreeMap::new(),
        bar_signal: None,
        ops: 0,
    };

    vm.exec_block(&script.init_stmts)?;
    vm.exec_block(&script.on_start)?;

    let mut series: BTreeMap<String, Vec<Option<f64>>> = BTreeMap::new();
    for out in &script.outputs {
        series.insert(out.name.clone(), Vec::with_capacity(bars.len()));
    }
    let mut position_signals = Vec::with_capacity(bars.len());
    let mut events = Vec::new();
    let mut current_pos: i8 = 0;

    for (idx, sb) in bars.iter().enumerate() {
        vm.ops = 0;
        vm.bar = *sb;
        vm.bar_index = idx;
        vm.running_cvd += sb.orderflow.delta();
        vm.bar_plots.clear();
        vm.bar_signal = None;
        vm.refresh_bar_bindings();

        vm.exec_block(&script.on_bar)?;

        for (k, v) in &vm.bar_plots {
            if !series.contains_key(k) {
                series.insert(k.clone(), vec![None; idx]);
            }
            if let Some(vec) = series.get_mut(k) {
                while vec.len() < idx {
                    vec.push(None);
                }
                vec.push(v.is_finite().then_some(*v));
            }
        }
        for vec in series.values_mut() {
            if vec.len() <= idx {
                vec.push(None);
            }
        }

        if let Some(action) = vm.bar_signal {
            current_pos = match action {
                SignalAction::Buy => 1,
                SignalAction::Sell => -1,
                SignalAction::Exit => 0,
            };
            events.push(EmittedSignal {
                bar_index: idx,
                time: sb.bar.time,
                action,
                price: sb.bar.close,
            });
        }
        position_signals.push(current_pos);
    }

    Ok(RunResult {
        params: resolved_params,
        inputs: script.inputs.clone(),
        outputs: script.outputs.clone(),
        series,
        position_signals,
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_orderflow_bars(n: usize) -> Vec<ScriptBar> {
        (0..n)
            .map(|i| {
                let p = 3000.0 + i as f64 * 2.0;
                let buy = if i > 5 { 150.0 + i as f64 * 5.0 } else { 80.0 };
                let sell = if i > 5 { 70.0 } else { 110.0 };
                ScriptBar {
                    bar: Bar {
                        time: 1_700_000_000 + (i as i64) * 300,
                        open: p,
                        high: p + 3.0,
                        low: p - 1.5,
                        close: p + 1.5,
                        volume: buy + sell,
                    },
                    orderflow: OrderflowBar {
                        buy_volume: buy,
                        sell_volume: sell,
                        book_bid_vol: 500.0,
                        book_ask_vol: 250.0,
                        funding_rate: 0.0001,
                        open_interest: 10_000.0 + i as f64 * 50.0,
                        ..Default::default()
                    },
                }
            })
            .collect()
    }

    #[test]
    fn wrun_style_cvd_bands_and_orderflow_signals_execute_deterministically() {
        let src = r#"
            param("band_len", 5, { min: 2, max: 200 });
            input("close", ohlcv.close);
            input("buy", orderflow.buy_volume);
            input("sell", orderflow.sell_volume);

            output("cvd", line, lower);
            output("upper", line, lower);
            output("lower", line, lower);

            let cvd: f64 = 0.0;

            function onBar(): void {
                cvd += in_buy() - in_sell();
                let sd = nz(stdev(cvd, p_band_len()), 0.0);
                out_cvd(cvd);
                out_upper(cvd + sd);
                out_lower(cvd - sd);
                if (cvd > 0 && orderflow.book_imbalance > 0.2) {
                    signal.buy();
                } else {
                    signal.exit();
                }
            }
        "#;
        let script = compile(src).unwrap();
        assert_eq!(script.params().len(), 1);
        assert_eq!(script.outputs().len(), 3);
        assert_eq!(script.outputs()[0].pane, OutputPane::Lower);

        let bars = sample_orderflow_bars(20);
        let res = run(&script, &bars, &BTreeMap::new()).unwrap();
        assert_eq!(res.series["cvd"].len(), 20);
        assert!(res.series["cvd"][19].unwrap() > 1000.0);
        assert!(res.series["upper"][19].unwrap() > res.series["cvd"][19].unwrap());
        assert_eq!(*res.position_signals.last().unwrap(), 1);
        assert!(!res.events.is_empty());
    }

    #[test]
    fn non_repainting_prefix_invariance_holds() {
        let src = r#"
            output("fast", line, overlay);
            output("slow", line, overlay);
            function onBar() {
                let f = ema(close, 3);
                let s = ema(close, 7);
                plot("fast", f);
                plot("slow", s);
                if (crossover(f, s)) { signal.buy(); }
            }
        "#;
        let script = compile(src).unwrap();
        let full = sample_orderflow_bars(25);
        let r_short = run(&script, &full[..12], &BTreeMap::new()).unwrap();
        let r_full = run(&script, &full, &BTreeMap::new()).unwrap();
        assert_eq!(r_short.series["fast"], r_full.series["fast"][..12]);
        assert_eq!(r_short.series["slow"], r_full.series["slow"][..12]);
        assert_eq!(r_short.position_signals, r_full.position_signals[..12]);
    }
}
