//! Deterministic bar-by-bar series VM for Pine Script v4 / v5 / v6.
//!
//! Key 1:1 TradingView semantics implemented:
//! - Scripts execute once per bar from oldest (bar_index 0) to newest.
//! - Every variable maintains bar-indexed history so `x[n]` reads `n` bars back.
//! - `var` / `varip` variables initialize once and persist across bars via `:=`.
//! - Every `ta.*` call site maintains its own independent rolling state / history buffer,
//!   so calling `ta.ema(close, 9)` and `ta.ema(close, 21)` or calling indicators inside
//!   user-defined functions tracks completely independent series!
//! - Exact `na` propagation (`na + 1 == na`, `na == na` is false, `nz()`, `fixnan()`).
//! - Multi-timeframe `request.security()` resampling with strict `lookahead_off` default
//!   and automatic `repaint_warnings` if `lookahead_on` is used.
//! - Full `strategy.*` broker emulator calls + all `plot`/`plotshape`/`hline`/`bgcolor`/`line`/`box`/`label`/`table` visuals.

use crate::ast::*;
use crate::broker::{
    BrokerEmulator, CommissionType, Direction, PendingEntry, PendingExit, QtyType, StrategyConfig,
    civil_from_unix,
};
use crate::ta;
use crate::{
    Bar, BarColorPoint, BgColorPoint, BoxDrawing, HLineOutput, InputSpec, LabelDrawing, Limits,
    LineDrawing, PineError, PlotOutput, PlotShapeOutput, TableOutput, Tick,
};
use serde_json::Value as JsonValue;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub enum Val {
    Num(f64),
    Bool(bool),
    Str(String),
    Color(String),
    Na,
    Tuple(Vec<Val>),
    Array(usize), // handle into Vm::arrays
    Namespace(String),
    LineRef(usize),
    BoxRef(usize),
    LabelRef(usize),
    TableRef(usize),
}

impl Val {
    pub fn as_num(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            Val::Bool(true) => 1.0,
            Val::Bool(false) => 0.0,
            _ => f64::NAN,
        }
    }

    pub fn is_na(&self) -> bool {
        match self {
            Val::Na => true,
            Val::Num(n) => !n.is_finite(),
            _ => false,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::Num(n) => n.is_finite() && *n != 0.0,
            Val::Str(s) => !s.is_empty(),
            _ => false,
        }
    }

    pub fn as_str(&self) -> String {
        match self {
            Val::Str(s) | Val::Color(s) => s.clone(),
            Val::Num(n) if n.is_finite() => {
                if (n - n.round()).abs() < 1e-9 {
                    format!("{}", n.round() as i64)
                } else {
                    format!("{n:.4}")
                }
            }
            Val::Bool(b) => b.to_string(),
            Val::Na => "na".into(),
            _ => String::new(),
        }
    }

    pub fn as_color(&self) -> Option<String> {
        match self {
            Val::Color(c) => Some(c.clone()),
            Val::Str(s) if s.starts_with('#') => Some(s.clone()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
enum Flow {
    None(Val),
    Break,
    Continue,
}

#[derive(Debug, Clone)]
struct UserFn {
    params: Vec<Param>,
    body: Vec<Stmt>,
}

/// Historical value store for a single bar-indexed variable.
struct VarHistory {
    /// Values indexed by bar_index; `var` carries forward the previous bar's value.
    values: Vec<Val>,
    is_persistent: bool,
    initialized: bool,
}

impl VarHistory {
    fn new(is_persistent: bool) -> Self {
        Self {
            values: Vec::new(),
            is_persistent,
            initialized: false,
        }
    }

    fn set(&mut self, bar: usize, v: Val) {
        if self.values.len() <= bar {
            self.values.resize(bar + 1, Val::Na);
        }
        self.values[bar] = v;
        self.initialized = true;
    }

    fn get(&self, bar: usize, back: usize) -> Val {
        if back > bar {
            return Val::Na;
        }
        let idx = bar - back;
        if idx < self.values.len() {
            self.values[idx].clone()
        } else if self.is_persistent {
            self.values.last().cloned().unwrap_or(Val::Na)
        } else {
            Val::Na
        }
    }
}

/// Per-call-site series buffer for `ta.*` functions evaluated bar-by-bar.
#[derive(Default)]
struct SiteState {
    src_a: Vec<f64>,
    src_b: Vec<f64>,
    bool_hist: Vec<bool>,
    out_a: Vec<f64>,
    out_b: Vec<f64>,
    out_c: Vec<f64>,
    /// Cached HTF security series (resampled once per call site).
    htf_cache: Option<Vec<f64>>,
    /// Plot index in `Vm::plots`
    plot_idx: Option<usize>,
    /// HLine recorded flag
    hline_done: bool,
}

pub struct VmOutput {
    pub title: String,
    pub shorttitle: String,
    pub overlay: bool,
    pub is_strategy: bool,
    pub plots: Vec<PlotOutput>,
    pub shapes: Vec<PlotShapeOutput>,
    pub hlines: Vec<HLineOutput>,
    pub bgcolors: Vec<BgColorPoint>,
    pub barcolors: Vec<BarColorPoint>,
    pub lines: Vec<LineDrawing>,
    pub boxes: Vec<BoxDrawing>,
    pub labels: Vec<LabelDrawing>,
    pub tables: Vec<TableOutput>,
    pub inputs: Vec<InputSpec>,
    pub repaint_warnings: Vec<String>,
    pub log: Vec<String>,
    pub operations: u64,
    pub broker: BrokerEmulator,
}

pub struct Vm<'a> {
    bars: &'a [Bar],
    m1_bars: &'a [Bar],
    ticks: &'a [Tick],
    symbol: &'a str,
    timeframe: &'a str,
    tf_seconds: i64,
    user_inputs: &'a BTreeMap<String, JsonValue>,
    limits: Limits,
    // Execution state
    bar_idx: usize,
    ops: u64,
    call_depth: usize,
    vars: HashMap<String, VarHistory>,
    locals: Vec<HashMap<String, Val>>,
    funcs: HashMap<String, UserFn>,
    sites: HashMap<usize, SiteState>,
    arrays: Vec<Vec<Val>>,
    // Metadata & outputs
    pub title: String,
    pub shorttitle: String,
    pub overlay: bool,
    pub is_strategy: bool,
    plots: Vec<PlotOutput>,
    shapes: Vec<PlotShapeOutput>,
    hlines: Vec<HLineOutput>,
    bgcolors: Vec<BgColorPoint>,
    barcolors: Vec<BarColorPoint>,
    lines: Vec<LineDrawing>,
    boxes: Vec<BoxDrawing>,
    labels: Vec<LabelDrawing>,
    tables: Vec<TableOutput>,
    inputs: Vec<InputSpec>,
    seen_inputs: HashMap<String, usize>,
    repaint_warnings: Vec<String>,
    log: Vec<String>,
    broker: BrokerEmulator,
    base_cfg: StrategyConfig,
    m1_cursor: usize,
    tick_cursor: usize,
}

impl<'a> Vm<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        bars: &'a [Bar],
        m1_bars: &'a [Bar],
        ticks: &'a [Tick],
        symbol: &'a str,
        timeframe: &'a str,
        user_inputs: &'a BTreeMap<String, JsonValue>,
        cfg: StrategyConfig,
        limits: Limits,
    ) -> Self {
        let tf_seconds = parse_tf_seconds(timeframe);
        Self {
            bars,
            m1_bars,
            ticks,
            symbol,
            timeframe,
            tf_seconds,
            user_inputs,
            limits,
            bar_idx: 0,
            ops: 0,
            call_depth: 0,
            vars: HashMap::new(),
            locals: Vec::new(),
            funcs: HashMap::new(),
            sites: HashMap::new(),
            arrays: Vec::new(),
            title: cfg.title.clone(),
            shorttitle: cfg.shorttitle.clone(),
            overlay: cfg.overlay,
            is_strategy: false,
            plots: Vec::new(),
            shapes: Vec::new(),
            hlines: Vec::new(),
            bgcolors: Vec::new(),
            barcolors: Vec::new(),
            lines: Vec::new(),
            boxes: Vec::new(),
            labels: Vec::new(),
            tables: Vec::new(),
            inputs: Vec::new(),
            seen_inputs: HashMap::new(),
            repaint_warnings: Vec::new(),
            log: Vec::new(),
            broker: BrokerEmulator::new(cfg.clone()),
            base_cfg: cfg,
            m1_cursor: 0,
            tick_cursor: 0,
        }
    }

    pub fn execute(mut self, prog: &Program) -> Result<VmOutput, PineError> {
        if self.bars.len() > self.limits.max_bars {
            return Err(PineError::plain(format!(
                "at most {} bars are allowed per Pine run",
                self.limits.max_bars
            )));
        }
        // Pre-scan top-level `indicator(...)` / `strategy(...)` header so BrokerEmulator starts with
        // the script's initial_capital / default_qty / commission before bar 0.
        self.apply_header_if_present(prog)?;

        for idx in 0..self.bars.len() {
            self.bar_idx = idx;
            let bar = &self.bars[idx];
            let next_t = self
                .bars
                .get(idx + 1)
                .map(|b| b.time)
                .unwrap_or(bar.time + self.tf_seconds.max(60));
            let m1_slice = self.slice_m1(bar.time, next_t);
            let tick_slice = self.slice_ticks(bar.time * 1000, next_t * 1000);

            if self.is_strategy {
                self.broker.process_bar(idx, bar, m1_slice, tick_slice);
            }

            // Carry forward persistent (`var`/`varip`) variables into this bar.
            for hist in self.vars.values_mut() {
                if hist.is_persistent && hist.initialized {
                    let prev = hist.values.last().cloned().unwrap_or(Val::Na);
                    hist.set(idx, prev);
                }
            }

            for stmt in &prog.stmts {
                self.exec_stmt(stmt)?;
            }

            if self.is_strategy {
                self.broker.finish_bar(idx, bar);
            }
        }

        Ok(VmOutput {
            title: self.title,
            shorttitle: self.shorttitle,
            overlay: self.overlay,
            is_strategy: self.is_strategy,
            plots: self.plots,
            shapes: self.shapes,
            hlines: self.hlines,
            bgcolors: self.bgcolors,
            barcolors: self.barcolors,
            lines: self.lines,
            boxes: self.boxes,
            labels: self.labels,
            tables: self.tables,
            inputs: self.inputs,
            repaint_warnings: self.repaint_warnings,
            log: self.log,
            operations: self.ops,
            broker: self.broker,
        })
    }

    fn slice_m1(&mut self, from: i64, to: i64) -> &'a [Bar] {
        while self.m1_cursor < self.m1_bars.len() && self.m1_bars[self.m1_cursor].time < from {
            self.m1_cursor += 1;
        }
        let mut end = self.m1_cursor;
        while end < self.m1_bars.len() && self.m1_bars[end].time < to {
            end += 1;
        }
        &self.m1_bars[self.m1_cursor..end]
    }

    fn slice_ticks(&mut self, from_ms: i64, to_ms: i64) -> &'a [Tick] {
        while self.tick_cursor < self.ticks.len() && self.ticks[self.tick_cursor].time_ms < from_ms
        {
            self.tick_cursor += 1;
        }
        let mut end = self.tick_cursor;
        while end < self.ticks.len() && self.ticks[end].time_ms < to_ms {
            end += 1;
        }
        &self.ticks[self.tick_cursor..end]
    }

    fn apply_header_if_present(&mut self, prog: &Program) -> Result<(), PineError> {
        for stmt in &prog.stmts {
            if let StmtKind::Expr(Expr {
                kind: ExprKind::Call { callee, args, .. },
                ..
            }) = &stmt.kind
            {
                if let ExprKind::Ident(name) = &callee.kind {
                    if name == "strategy" || name == "indicator" || name == "study" {
                        let is_strat = name == "strategy";
                        self.is_strategy = is_strat;
                        let mut cfg = self.base_cfg.clone();
                        // Pine's own default: a pane of its own unless the
                        // script asks for the candles.
                        self.overlay = false;
                        cfg.overlay = false;
                        for (i, a) in args.iter().enumerate() {
                            let val = self.eval_const_expr(&a.value);
                            match (a.name.as_deref(), i) {
                                (Some("title"), _) | (None, 0) => {
                                    let t = val.as_str();
                                    if !t.is_empty() {
                                        self.title = t.clone();
                                        cfg.title = t;
                                    }
                                }
                                (Some("shorttitle"), _) | (None, 1) => {
                                    let t = val.as_str();
                                    if !t.is_empty() {
                                        self.shorttitle = t.clone();
                                        cfg.shorttitle = t;
                                    }
                                }
                                (Some("overlay"), _) | (None, 2) => {
                                    self.overlay = val.as_bool();
                                    cfg.overlay = self.overlay;
                                }
                                (Some("initial_capital"), _)
                                    if self.base_cfg.initial_capital == 10_000.0 =>
                                {
                                    let c = val.as_num();
                                    if c.is_finite() && c > 0.0 {
                                        cfg.initial_capital = c;
                                    }
                                }
                                (Some("default_qty_value"), _) => {
                                    let q = val.as_num();
                                    if q.is_finite() && q > 0.0 {
                                        cfg.default_qty_value = q;
                                    }
                                }
                                (Some("default_qty_type"), _) => match val.as_str().as_str() {
                                    "fixed" => cfg.default_qty_type = QtyType::Fixed,
                                    "cash" => cfg.default_qty_type = QtyType::Cash,
                                    "percent_of_equity" => {
                                        cfg.default_qty_type = QtyType::PercentOfEquity
                                    }
                                    _ => {}
                                },
                                (Some("pyramiding"), _) => {
                                    let p = val.as_num();
                                    if p.is_finite() && p >= 0.0 {
                                        cfg.pyramiding = p as usize;
                                    }
                                }
                                (Some("commission_type"), _) => match val.as_str().as_str() {
                                    "percent" => cfg.commission_type = CommissionType::Percent,
                                    "cash_per_contract" => {
                                        cfg.commission_type = CommissionType::CashPerContract
                                    }
                                    "cash_per_order" => {
                                        cfg.commission_type = CommissionType::CashPerOrder
                                    }
                                    _ => {}
                                },
                                (Some("commission_value"), _) => {
                                    let c = val.as_num();
                                    if c.is_finite() && c >= 0.0 {
                                        cfg.commission_value = c;
                                    }
                                }
                                (Some("slippage"), _) => {
                                    let s = val.as_num();
                                    if s.is_finite() && s >= 0.0 {
                                        cfg.slippage_ticks = s;
                                    }
                                }
                                (Some("process_orders_on_close"), _) => {
                                    cfg.process_orders_on_close = val.as_bool();
                                }
                                (Some("calc_on_every_tick"), _) => {
                                    cfg.calc_on_every_tick = val.as_bool();
                                }
                                _ => {}
                            }
                        }
                        self.broker = BrokerEmulator::new(cfg);
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn eval_const_expr(&self, expr: &Expr) -> Val {
        match &expr.kind {
            ExprKind::Number(n) => Val::Num(*n),
            ExprKind::Bool(b) => Val::Bool(*b),
            ExprKind::Str(s) => Val::Str(s.clone()),
            ExprKind::Color(c) => Val::Color(c.clone()),
            ExprKind::Na => Val::Na,
            ExprKind::Member { object, field } => {
                if let ExprKind::Ident(ns) = &object.kind {
                    if matches!(
                        ns.as_str(),
                        "strategy"
                            | "barmerge"
                            | "shape"
                            | "location"
                            | "size"
                            | "plot"
                            | "hline"
                            | "extend"
                            | "position"
                    ) {
                        return Val::Str(field.clone());
                    }
                    if ns == "color" || ns == "colour" {
                        return Val::Color(named_color(field).into());
                    }
                }
                Val::Na
            }
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr,
            } => Val::Num(-self.eval_const_expr(expr).as_num()),
            _ => Val::Na,
        }
    }

    fn tick_op(&mut self, span: &Span) -> Result<(), PineError> {
        self.ops += 1;
        if self.ops > self.limits.max_operations {
            return Err(PineError::at(
                span.line,
                span.col,
                format!(
                    "script exceeded operation limit ({})",
                    self.limits.max_operations
                ),
            ));
        }
        Ok(())
    }

    fn set_var(&mut self, name: &str, decl: DeclKind, val: Val) {
        if let Some(frame) = self.locals.last_mut() {
            frame.insert(name.to_string(), val);
            return;
        }
        let is_pers = matches!(decl, DeclKind::Var | DeclKind::VarIp);
        let entry = self
            .vars
            .entry(name.to_string())
            .or_insert_with(|| VarHistory::new(is_pers));
        entry.set(self.bar_idx, val);
    }

    fn reassign_var(&mut self, name: &str, op: AssignOp, rhs: Val) -> Result<Val, PineError> {
        let cur = self.get_var(name, 0);
        let next = match op {
            AssignOp::Assign => rhs,
            AssignOp::AddAssign => eval_binary(BinaryOp::Add, cur, rhs),
            AssignOp::SubAssign => eval_binary(BinaryOp::Sub, cur, rhs),
            AssignOp::MulAssign => eval_binary(BinaryOp::Mul, cur, rhs),
            AssignOp::DivAssign => eval_binary(BinaryOp::Div, cur, rhs),
            AssignOp::ModAssign => eval_binary(BinaryOp::Mod, cur, rhs),
        };
        if let Some(frame) = self.locals.last_mut() {
            if frame.contains_key(name) {
                frame.insert(name.to_string(), next.clone());
                return Ok(next);
            }
        }
        let entry = self
            .vars
            .entry(name.to_string())
            .or_insert_with(|| VarHistory::new(false));
        entry.set(self.bar_idx, next.clone());
        Ok(next)
    }

    fn get_var(&self, name: &str, back: usize) -> Val {
        if back == 0 {
            for frame in self.locals.iter().rev() {
                if let Some(v) = frame.get(name) {
                    return v.clone();
                }
            }
        }
        if let Some(hist) = self.vars.get(name) {
            return hist.get(self.bar_idx, back);
        }
        self.builtin_var(name, back)
    }

    fn builtin_var(&self, name: &str, back: usize) -> Val {
        if back > self.bar_idx {
            return Val::Na;
        }
        let i = self.bar_idx - back;
        let b = &self.bars[i];
        match name {
            "open" => Val::Num(b.open),
            "high" => Val::Num(b.high),
            "low" => Val::Num(b.low),
            "close" => Val::Num(b.close),
            "volume" => Val::Num(b.volume),
            "hl2" => Val::Num((b.high + b.low) * 0.5),
            "hlc3" => Val::Num((b.high + b.low + b.close) / 3.0),
            "ohlc4" => Val::Num((b.open + b.high + b.low + b.close) * 0.25),
            "hlcc4" => Val::Num((b.high + b.low + 2.0 * b.close) * 0.25),
            "time" => Val::Num((b.time * 1000) as f64),
            "time_close" => Val::Num(((b.time + self.tf_seconds.max(60)) * 1000) as f64),
            "bar_index" => Val::Num(i as f64),
            "last_bar_index" => Val::Num(self.bars.len().saturating_sub(1) as f64),
            "hour" => Val::Num((b.time.rem_euclid(86_400) / 3600) as f64),
            "minute" => Val::Num(((b.time.rem_euclid(3600)) / 60) as f64),
            "second" => Val::Num((b.time.rem_euclid(60)) as f64),
            "dayofweek" => {
                let (_, _, _, wd) = civil_from_unix(b.time);
                // Pine: Sunday=1, Monday=2, ..., Saturday=7
                Val::Num(if wd == 6 { 1.0 } else { (wd + 2) as f64 })
            }
            "year" => Val::Num(civil_from_unix(b.time).0 as f64),
            "month" => Val::Num(civil_from_unix(b.time).1 as f64),
            "dayofmonth" => Val::Num(civil_from_unix(b.time).2 as f64),
            // Namespaces
            "ta" | "math" | "str" | "color" | "colour" | "input" | "strategy" | "request"
            | "array" | "line" | "box" | "label" | "table" | "barstate" | "syminfo"
            | "timeframe" | "barmerge" | "shape" | "location" | "size" | "plot" | "hline"
            | "extend" | "xloc" | "yloc" | "position" | "currency" | "format" | "display" => {
                Val::Namespace(name.to_string())
            }
            _ => Val::Na,
        }
    }

    fn exec_block(&mut self, stmts: &[Stmt]) -> Result<Flow, PineError> {
        let mut last = Val::Na;
        for s in stmts {
            match self.exec_stmt(s)? {
                Flow::None(v) => last = v,
                Flow::Break => return Ok(Flow::Break),
                Flow::Continue => return Ok(Flow::Continue),
            }
        }
        Ok(Flow::None(last))
    }

    fn exec_stmt(&mut self, stmt: &Stmt) -> Result<Flow, PineError> {
        self.tick_op(&stmt.span)?;
        match &stmt.kind {
            StmtKind::Break => Ok(Flow::Break),
            StmtKind::Continue => Ok(Flow::Continue),
            StmtKind::FnDecl { name, params, body } => {
                if self.bar_idx == 0 {
                    self.funcs.insert(
                        name.clone(),
                        UserFn {
                            params: params.clone(),
                            body: body.clone(),
                        },
                    );
                }
                Ok(Flow::None(Val::Na))
            }
            StmtKind::VarDecl { decl, name, value } => {
                if matches!(decl, DeclKind::Var | DeclKind::VarIp) {
                    let already_init = self.vars.get(name).is_some_and(|h| h.initialized);
                    if already_init && self.locals.is_empty() {
                        return Ok(Flow::None(self.get_var(name, 0)));
                    }
                }
                let v = self.eval_expr(value)?;
                self.set_var(name, *decl, v.clone());
                Ok(Flow::None(v))
            }
            StmtKind::TupleDecl { decl, names, value } => {
                let v = self.eval_expr(value)?;
                match v {
                    Val::Tuple(items) => {
                        for (idx, n) in names.iter().enumerate() {
                            let item = items.get(idx).cloned().unwrap_or(Val::Na);
                            if n != "_" {
                                self.set_var(n, *decl, item);
                            }
                        }
                    }
                    other => {
                        if let Some(first) = names.first() {
                            if first != "_" {
                                self.set_var(first, *decl, other);
                            }
                        }
                    }
                }
                Ok(Flow::None(Val::Na))
            }
            StmtKind::Reassign { name, op, value } => {
                let rhs = self.eval_expr(value)?;
                let v = self.reassign_var(name, *op, rhs)?;
                Ok(Flow::None(v))
            }
            StmtKind::Expr(e) => Ok(Flow::None(self.eval_expr(e)?)),
            StmtKind::If {
                cond,
                then_body,
                elif_branches,
                else_body,
            } => {
                if self.eval_expr(cond)?.as_bool() {
                    return self.exec_block(then_body);
                }
                for (ec, eb) in elif_branches {
                    if self.eval_expr(ec)?.as_bool() {
                        return self.exec_block(eb);
                    }
                }
                if let Some(eb) = else_body {
                    return self.exec_block(eb);
                }
                Ok(Flow::None(Val::Na))
            }
            StmtKind::For {
                var,
                start,
                end,
                step,
                body,
            } => {
                let s = self.eval_expr(start)?.as_num();
                let e = self.eval_expr(end)?.as_num();
                let st = match step {
                    Some(se) => self.eval_expr(se)?.as_num(),
                    None => {
                        if e >= s {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                };
                if !s.is_finite() || !e.is_finite() || !st.is_finite() || st == 0.0 {
                    return Ok(Flow::None(Val::Na));
                }
                let mut cur = s;
                let mut iters = 0usize;
                let mut last = Val::Na;
                while (st > 0.0 && cur <= e + 1e-9) || (st < 0.0 && cur >= e - 1e-9) {
                    iters += 1;
                    if iters > 10_000 {
                        return Err(PineError::at(
                            stmt.span.line,
                            stmt.span.col,
                            "for loop exceeded 10,000 iterations",
                        ));
                    }
                    self.set_var(var, DeclKind::Normal, Val::Num(cur));
                    match self.exec_block(body)? {
                        Flow::None(v) => last = v,
                        Flow::Break => break,
                        Flow::Continue => {}
                    }
                    cur += st;
                }
                Ok(Flow::None(last))
            }
            StmtKind::ForIn { var, iter, body } => {
                let iv = self.eval_expr(iter)?;
                let items = match iv {
                    Val::Array(id) => self.arrays.get(id).cloned().unwrap_or_default(),
                    Val::Tuple(t) => t,
                    _ => Vec::new(),
                };
                let mut last = Val::Na;
                for item in items {
                    self.set_var(var, DeclKind::Normal, item);
                    match self.exec_block(body)? {
                        Flow::None(v) => last = v,
                        Flow::Break => break,
                        Flow::Continue => {}
                    }
                }
                Ok(Flow::None(last))
            }
            StmtKind::While { cond, body } => {
                let mut iters = 0usize;
                let mut last = Val::Na;
                while self.eval_expr(cond)?.as_bool() {
                    iters += 1;
                    if iters > 10_000 {
                        return Err(PineError::at(
                            stmt.span.line,
                            stmt.span.col,
                            "while loop exceeded 10,000 iterations",
                        ));
                    }
                    match self.exec_block(body)? {
                        Flow::None(v) => last = v,
                        Flow::Break => break,
                        Flow::Continue => {}
                    }
                }
                Ok(Flow::None(last))
            }
            StmtKind::Switch { expr, cases } => self.exec_switch(expr.as_ref(), cases),
        }
    }

    fn exec_switch(
        &mut self,
        expr: Option<&Expr>,
        cases: &[(Option<Expr>, Vec<Stmt>)],
    ) -> Result<Flow, PineError> {
        let target = match expr {
            Some(e) => Some(self.eval_expr(e)?),
            None => None,
        };
        for (cond_opt, body) in cases {
            match (cond_opt, &target) {
                (None, _) => return self.exec_block(body),
                (Some(c), Some(t)) => {
                    let cv = self.eval_expr(c)?;
                    if eval_binary(BinaryOp::Eq, t.clone(), cv).as_bool() {
                        return self.exec_block(body);
                    }
                }
                (Some(c), None) => {
                    if self.eval_expr(c)?.as_bool() {
                        return self.exec_block(body);
                    }
                }
            }
        }
        Ok(Flow::None(Val::Na))
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Val, PineError> {
        self.tick_op(&expr.span)?;
        match &expr.kind {
            ExprKind::Number(n) => Ok(Val::Num(*n)),
            ExprKind::Bool(b) => Ok(Val::Bool(*b)),
            ExprKind::Str(s) => Ok(Val::Str(s.clone())),
            ExprKind::Color(c) => Ok(Val::Color(c.clone())),
            ExprKind::Na => Ok(Val::Na),
            ExprKind::Ident(name) => Ok(self.get_var(name, 0)),
            ExprKind::Tuple(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.eval_expr(it)?);
                }
                Ok(Val::Tuple(vals))
            }
            ExprKind::ArrayLit(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.eval_expr(it)?);
                }
                let id = self.arrays.len();
                self.arrays.push(vals);
                Ok(Val::Array(id))
            }
            ExprKind::Unary { op, expr } => {
                let v = self.eval_expr(expr)?;
                Ok(match op {
                    UnaryOp::Neg => {
                        if v.is_na() {
                            Val::Na
                        } else {
                            Val::Num(-v.as_num())
                        }
                    }
                    UnaryOp::Pos => {
                        if v.is_na() {
                            Val::Na
                        } else {
                            Val::Num(v.as_num())
                        }
                    }
                    UnaryOp::Not => Val::Bool(!v.as_bool()),
                })
            }
            ExprKind::Binary { op, left, right } => {
                // Short-circuit logical ops
                if *op == BinaryOp::And {
                    let lv = self.eval_expr(left)?;
                    if !lv.as_bool() {
                        return Ok(Val::Bool(false));
                    }
                    let rv = self.eval_expr(right)?;
                    return Ok(Val::Bool(rv.as_bool()));
                }
                if *op == BinaryOp::Or {
                    let lv = self.eval_expr(left)?;
                    if lv.as_bool() {
                        return Ok(Val::Bool(true));
                    }
                    let rv = self.eval_expr(right)?;
                    return Ok(Val::Bool(rv.as_bool()));
                }
                let lv = self.eval_expr(left)?;
                let rv = self.eval_expr(right)?;
                Ok(eval_binary(*op, lv, rv))
            }
            ExprKind::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                if self.eval_expr(cond)?.as_bool() {
                    self.eval_expr(then_expr)
                } else {
                    self.eval_expr(else_expr)
                }
            }
            ExprKind::IfExpr {
                cond,
                then_body,
                elif_branches,
                else_body,
            } => {
                let flow = if self.eval_expr(cond)?.as_bool() {
                    self.exec_block(then_body)?
                } else {
                    let mut res = Flow::None(Val::Na);
                    let mut matched = false;
                    for (ec, eb) in elif_branches {
                        if self.eval_expr(ec)?.as_bool() {
                            res = self.exec_block(eb)?;
                            matched = true;
                            break;
                        }
                    }
                    if !matched {
                        if let Some(eb) = else_body {
                            res = self.exec_block(eb)?;
                        }
                    }
                    res
                };
                match flow {
                    Flow::None(v) => Ok(v),
                    _ => Ok(Val::Na),
                }
            }
            ExprKind::SwitchExpr { expr, cases } => {
                match self.exec_switch(expr.as_deref(), cases)? {
                    Flow::None(v) => Ok(v),
                    _ => Ok(Val::Na),
                }
            }
            ExprKind::Index { target, index } => {
                let idx_num = self.eval_expr(index)?.as_num();
                if !idx_num.is_finite() || idx_num < 0.0 {
                    return Ok(Val::Na);
                }
                let back = idx_num as usize;
                match &target.kind {
                    ExprKind::Ident(name) => Ok(self.get_var(name, back)),
                    ExprKind::Call { site_id, .. } => {
                        // Evaluate call on current bar so its history updates, then read `back` bars ago!
                        let cur_val = self.eval_expr(target)?;
                        if back == 0 {
                            return Ok(cur_val);
                        }
                        if let Some(st) = self.sites.get(site_id) {
                            if back < st.out_a.len() {
                                let v = st.out_a[st.out_a.len() - 1 - back];
                                return Ok(if v.is_finite() { Val::Num(v) } else { Val::Na });
                            }
                        }
                        Ok(Val::Na)
                    }
                    _ => {
                        let tv = self.eval_expr(target)?;
                        match tv {
                            Val::Array(id) => Ok(self
                                .arrays
                                .get(id)
                                .and_then(|a| a.get(back))
                                .cloned()
                                .unwrap_or(Val::Na)),
                            _ => Ok(if back == 0 { tv } else { Val::Na }),
                        }
                    }
                }
            }
            ExprKind::Member { object, field } => {
                let obj = self.eval_expr(object)?;
                Ok(self.eval_member(&obj, field))
            }
            ExprKind::Call {
                callee,
                args,
                site_id,
            } => self.eval_call(callee, args, *site_id, &expr.span),
        }
    }

    fn eval_member(&self, obj: &Val, field: &str) -> Val {
        let Val::Namespace(ns) = obj else {
            return Val::Na;
        };
        match (ns.as_str(), field) {
            ("color" | "colour", f) => Val::Color(named_color(f).into()),
            ("barstate", "isfirst") => Val::Bool(self.bar_idx == 0),
            ("barstate", "islast") => Val::Bool(self.bar_idx + 1 == self.bars.len()),
            ("barstate", "ishistory") => Val::Bool(self.bar_idx + 1 < self.bars.len()),
            ("barstate", "isrealtime") => Val::Bool(self.bar_idx + 1 == self.bars.len()),
            ("barstate", "isconfirmed") => Val::Bool(true),
            ("syminfo", "ticker") | ("syminfo", "tickerid") => Val::Str(self.symbol.into()),
            ("syminfo", "mintick") => Val::Num(self.broker.cfg.tick_size),
            ("syminfo", "pointvalue") => Val::Num(self.broker.cfg.point_value),
            ("syminfo", "currency") => Val::Str(self.broker.cfg.currency.clone()),
            ("timeframe", "period") => Val::Str(self.timeframe.into()),
            ("timeframe", "in_seconds") => Val::Num(self.tf_seconds as f64),
            ("timeframe", "isintraday") => Val::Bool(self.tf_seconds < 86_400),
            ("timeframe", "isdaily") => Val::Bool(self.tf_seconds == 86_400),
            ("timeframe", "isweekly") => Val::Bool(self.tf_seconds == 604_800),
            ("strategy", "long") => Val::Str("long".into()),
            ("strategy", "short") => Val::Str("short".into()),
            ("strategy", "fixed") => Val::Str("fixed".into()),
            ("strategy", "cash") => Val::Str("cash".into()),
            ("strategy", "percent_of_equity") => Val::Str("percent_of_equity".into()),
            ("strategy", "position_size") => Val::Num(self.broker.position_size()),
            ("strategy", "position_avg_price") => {
                let p = self.broker.position_avg_price();
                if p.is_finite() { Val::Num(p) } else { Val::Na }
            }
            ("strategy", "opentrades") => Val::Num(self.broker.open_lots.len() as f64),
            ("strategy", "closedtrades") => Val::Num(self.broker.closed_trades.len() as f64),
            ("strategy", "wintrades") => Val::Num(self.broker.win_trades() as f64),
            ("strategy", "losstrades") => Val::Num(self.broker.loss_trades() as f64),
            ("strategy", "netprofit") => Val::Num(self.broker.net_profit()),
            ("strategy", "grossprofit") => Val::Num(self.broker.gross_profit()),
            ("strategy", "grossloss") => Val::Num(self.broker.gross_loss()),
            ("strategy", "openprofit") => {
                Val::Num(self.broker.open_profit(self.bars[self.bar_idx].close))
            }
            ("strategy", "equity") => Val::Num(self.broker.equity(self.bars[self.bar_idx].close)),
            ("strategy", "initial_capital") => Val::Num(self.broker.cfg.initial_capital),
            ("strategy", "max_drawdown") => Val::Num(self.broker.max_drawdown),
            ("strategy", "commission") => Val::Namespace("strategy.commission".into()),
            ("strategy", "risk") => Val::Namespace("strategy.risk".into()),
            ("strategy", "direction") => Val::Namespace("strategy.direction".into()),
            ("strategy.commission", f) => Val::Str(f.into()),
            ("strategy.direction", f) => Val::Str(f.into()),
            ("barmerge", f) => Val::Str(f.into()),
            ("shape", f) => Val::Str(f.into()),
            ("location", f) => Val::Str(f.into()),
            ("size", f) => Val::Str(f.into()),
            ("plot", f) => Val::Str(f.into()),
            ("hline", f) => Val::Str(f.into()),
            ("extend", f) => Val::Str(f.into()),
            ("position", f) => Val::Str(f.into()),
            ("dayofweek", "sunday") => Val::Num(1.0),
            ("dayofweek", "monday") => Val::Num(2.0),
            ("dayofweek", "tuesday") => Val::Num(3.0),
            ("dayofweek", "wednesday") => Val::Num(4.0),
            ("dayofweek", "thursday") => Val::Num(5.0),
            ("dayofweek", "friday") => Val::Num(6.0),
            ("dayofweek", "saturday") => Val::Num(7.0),
            ("math", "pi") => Val::Num(std::f64::consts::PI),
            ("math", "e") => Val::Num(std::f64::consts::E),
            _ => Val::Namespace(format!("{ns}.{field}")),
        }
    }

    fn resolve_callee_name(&self, callee: &Expr) -> String {
        match &callee.kind {
            ExprKind::Ident(n) => normalize_v4_fn(n).into(),
            ExprKind::Member { object, field } => {
                let prefix = self.resolve_callee_name(object);
                format!("{prefix}.{field}")
            }
            _ => String::new(),
        }
    }

    fn eval_call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        site_id: usize,
        span: &Span,
    ) -> Result<Val, PineError> {
        let name = self.resolve_callee_name(callee);

        // Special lazy-arg call: `request.security(symbol, tf, expression, ...)`
        if name == "request.security" || name == "request.security_lower_tf" {
            return self.call_request_security(args, site_id, span);
        }

        // User-defined function
        if let Some(ufn) = self.funcs.get(&name).cloned() {
            if self.call_depth >= self.limits.max_call_depth {
                return Err(PineError::at(
                    span.line,
                    span.col,
                    "maximum function call depth exceeded",
                ));
            }
            let mut frame = HashMap::new();
            for (i, p) in ufn.params.iter().enumerate() {
                let arg_val = if let Some(named) = args
                    .iter()
                    .find(|a| a.name.as_deref() == Some(p.name.as_str()))
                {
                    self.eval_expr(&named.value)?
                } else if let Some(pos) = args.get(i).filter(|a| a.name.is_none()) {
                    self.eval_expr(&pos.value)?
                } else if let Some(def) = &p.default {
                    self.eval_expr(def)?
                } else {
                    Val::Na
                };
                frame.insert(p.name.clone(), arg_val);
            }
            self.call_depth += 1;
            self.locals.push(frame);
            let res = self.exec_block(&ufn.body);
            self.locals.pop();
            self.call_depth -= 1;
            return match res? {
                Flow::None(v) => Ok(v),
                _ => Ok(Val::Na),
            };
        }

        // Evaluate arguments
        let mut pos_vals: Vec<Val> = Vec::new();
        let mut named_vals: HashMap<String, Val> = HashMap::new();
        for a in args {
            let v = self.eval_expr(&a.value)?;
            if let Some(k) = &a.name {
                named_vals.insert(k.clone(), v);
            } else {
                pos_vals.push(v);
            }
        }
        let get = |idx: usize, key: &str| -> Option<Val> {
            named_vals
                .get(key)
                .cloned()
                .or_else(|| pos_vals.get(idx).cloned())
        };

        // ---- Header no-ops during bar loop ----
        if name == "indicator" || name == "strategy" || name == "study" {
            return Ok(Val::Na);
        }

        // ---- Core helpers ----
        match name.as_str() {
            "na" => {
                let v = pos_vals.first().cloned().unwrap_or(Val::Na);
                return Ok(Val::Bool(v.is_na()));
            }
            "nz" => {
                let v = pos_vals.first().cloned().unwrap_or(Val::Na);
                let rep = pos_vals.get(1).cloned().unwrap_or(Val::Num(0.0));
                return Ok(if v.is_na() { rep } else { v });
            }
            "fixnan" => {
                let v = pos_vals.first().cloned().unwrap_or(Val::Na).as_num();
                let st = self.sites.entry(site_id).or_default();
                let out = if v.is_finite() {
                    v
                } else {
                    st.out_a.last().copied().unwrap_or(f64::NAN)
                };
                st.out_a.push(out);
                return Ok(if out.is_finite() {
                    Val::Num(out)
                } else {
                    Val::Na
                });
            }
            "int" => {
                let n = pos_vals.first().map(|v| v.as_num()).unwrap_or(f64::NAN);
                return Ok(if n.is_finite() {
                    Val::Num(n.trunc())
                } else {
                    Val::Na
                });
            }
            "float" => {
                let n = pos_vals.first().map(|v| v.as_num()).unwrap_or(f64::NAN);
                return Ok(if n.is_finite() { Val::Num(n) } else { Val::Na });
            }
            "bool" => {
                return Ok(Val::Bool(pos_vals.first().is_some_and(|v| v.as_bool())));
            }
            "string" => {
                return Ok(Val::Str(
                    pos_vals.first().map(|v| v.as_str()).unwrap_or_default(),
                ));
            }
            "color.new" | "colour.new" => {
                let base = pos_vals
                    .first()
                    .and_then(|v| v.as_color())
                    .unwrap_or_else(|| "#D9A441".into());
                let transp = pos_vals
                    .get(1)
                    .map(|v| v.as_num())
                    .unwrap_or(0.0)
                    .clamp(0.0, 100.0);
                let alpha = ((100.0 - transp) / 100.0 * 255.0).round() as u8;
                let rgb = base.trim_start_matches('#');
                let hex6 = if rgb.len() >= 6 { &rgb[..6] } else { "D9A441" };
                return Ok(Val::Color(format!("#{hex6}{alpha:02X}")));
            }
            "color.rgb" => {
                let r = pos_vals
                    .first()
                    .map(|v| v.as_num())
                    .unwrap_or(0.0)
                    .clamp(0.0, 255.0) as u8;
                let g = pos_vals
                    .get(1)
                    .map(|v| v.as_num())
                    .unwrap_or(0.0)
                    .clamp(0.0, 255.0) as u8;
                let b = pos_vals
                    .get(2)
                    .map(|v| v.as_num())
                    .unwrap_or(0.0)
                    .clamp(0.0, 255.0) as u8;
                return Ok(Val::Color(format!("#{r:02X}{g:02X}{b:02X}")));
            }
            "log.info" | "log.warning" | "log.error" | "print" => {
                if self.log.len() < 100 {
                    let msg = pos_vals
                        .iter()
                        .map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    self.log.push(msg);
                }
                return Ok(Val::Na);
            }
            _ => {}
        }

        // ---- Inputs (`input.*`) ----
        if name.starts_with("input") {
            return Ok(self.call_input(&name, &pos_vals, &named_vals));
        }

        // ---- Math (`math.*`) ----
        if let Some(mf) = name.strip_prefix("math.") {
            return Ok(eval_math(mf, &pos_vals));
        }

        // ---- String (`str.*`) ----
        if let Some(sf) = name.strip_prefix("str.") {
            return Ok(eval_str(sf, &pos_vals));
        }

        // ---- Array (`array.*`) ----
        if let Some(af) = name.strip_prefix("array.") {
            return Ok(self.eval_array(af, &pos_vals));
        }

        // ---- Technical Analysis (`ta.*`) ----
        if let Some(tfn) = name.strip_prefix("ta.") {
            return Ok(self.eval_ta(tfn, &pos_vals, &named_vals, site_id));
        }

        // ---- Visual outputs ----
        match name.as_str() {
            "plot" => {
                let val = get(0, "series").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let title = get(1, "title")
                    .map(|v| v.as_str())
                    .unwrap_or_else(|| format!("Plot {}", site_id));
                let color = get(2, "color").and_then(|v| v.as_color());
                let width = get(3, "linewidth")
                    .map(|v| v.as_num())
                    .filter(|w| w.is_finite() && *w > 0.0)
                    .unwrap_or(2.0);
                let style = get(4, "style")
                    .map(|v| v.as_str())
                    .unwrap_or_else(|| "line".into());
                let bar_time = self.bars[self.bar_idx].time;
                let st = self.sites.entry(site_id).or_default();
                let pidx = match st.plot_idx {
                    Some(i) => i,
                    None => {
                        if self.plots.len() < self.limits.max_plots {
                            let idx = self.plots.len();
                            self.plots.push(PlotOutput {
                                title,
                                color,
                                width,
                                style,
                                overlay: self.overlay,
                                points: Vec::with_capacity(self.bars.len()),
                            });
                            st.plot_idx = Some(idx);
                            idx
                        } else {
                            return Ok(Val::Na);
                        }
                    }
                };
                if val.is_finite() {
                    self.plots[pidx].points.push((bar_time, val));
                }
                return Ok(Val::Num(pidx as f64));
            }
            "plotshape" | "plotchar" => {
                let cond = get(0, "series").is_some_and(|v| v.as_bool());
                if cond && self.shapes.len() < self.limits.max_drawings {
                    let b = &self.bars[self.bar_idx];
                    let location = get(3, "location")
                        .map(|v| v.as_str())
                        .unwrap_or_else(|| "abovebar".into());
                    let price = if location.contains("below") {
                        b.low
                    } else {
                        b.high
                    };
                    self.shapes.push(PlotShapeOutput {
                        time: b.time,
                        price,
                        shape: get(2, "style")
                            .or_else(|| get(2, "char"))
                            .map(|v| v.as_str())
                            .unwrap_or_else(|| "triangleup".into()),
                        location,
                        color: get(4, "color").and_then(|v| v.as_color()),
                        text: get(5, "text").map(|v| v.as_str()).unwrap_or_default(),
                    });
                }
                return Ok(Val::Na);
            }
            "hline" => {
                let st = self.sites.entry(site_id).or_default();
                if !st.hline_done {
                    st.hline_done = true;
                    let price = get(0, "price").map(|v| v.as_num()).unwrap_or(f64::NAN);
                    if price.is_finite() {
                        self.hlines.push(HLineOutput {
                            price,
                            title: get(1, "title").map(|v| v.as_str()).unwrap_or_default(),
                            color: get(2, "color").and_then(|v| v.as_color()),
                        });
                    }
                }
                return Ok(Val::Na);
            }
            "bgcolor" => {
                if let Some(c) = get(0, "color").and_then(|v| v.as_color()) {
                    if self.bgcolors.len() < self.limits.max_bars {
                        self.bgcolors.push(BgColorPoint {
                            time: self.bars[self.bar_idx].time,
                            color: c,
                        });
                    }
                }
                return Ok(Val::Na);
            }
            "barcolor" => {
                if let Some(c) = get(0, "color").and_then(|v| v.as_color()) {
                    if self.barcolors.len() < self.limits.max_bars {
                        self.barcolors.push(BarColorPoint {
                            time: self.bars[self.bar_idx].time,
                            color: c,
                        });
                    }
                }
                return Ok(Val::Na);
            }
            "fill" => return Ok(Val::Na),
            "line.new" => {
                if self.lines.len() < self.limits.max_drawings {
                    let x1 = self.bar_time_from_x(
                        get(0, "x1")
                            .map(|v| v.as_num())
                            .unwrap_or(self.bar_idx as f64),
                    );
                    let y1 = get(1, "y1").map(|v| v.as_num()).unwrap_or(0.0);
                    let x2 = self.bar_time_from_x(
                        get(2, "x2")
                            .map(|v| v.as_num())
                            .unwrap_or(self.bar_idx as f64),
                    );
                    let y2 = get(3, "y2").map(|v| v.as_num()).unwrap_or(0.0);
                    let idx = self.lines.len();
                    self.lines.push(LineDrawing {
                        t1: x1,
                        p1: y1,
                        t2: x2,
                        p2: y2,
                        color: get(6, "color").and_then(|v| v.as_color()),
                        width: get(8, "width")
                            .map(|v| v.as_num())
                            .filter(|w| w.is_finite() && *w > 0.0)
                            .unwrap_or(1.5),
                    });
                    return Ok(Val::LineRef(idx));
                }
                return Ok(Val::Na);
            }
            "box.new" => {
                if self.boxes.len() < self.limits.max_drawings {
                    let left = self.bar_time_from_x(
                        get(0, "left")
                            .map(|v| v.as_num())
                            .unwrap_or(self.bar_idx as f64),
                    );
                    let top = get(1, "top").map(|v| v.as_num()).unwrap_or(0.0);
                    let right = self.bar_time_from_x(
                        get(2, "right")
                            .map(|v| v.as_num())
                            .unwrap_or(self.bar_idx as f64),
                    );
                    let bottom = get(3, "bottom").map(|v| v.as_num()).unwrap_or(0.0);
                    let idx = self.boxes.len();
                    self.boxes.push(BoxDrawing {
                        t1: left,
                        top,
                        t2: right,
                        bottom,
                        border_color: get(4, "border_color").and_then(|v| v.as_color()),
                        bg_color: get(9, "bgcolor").and_then(|v| v.as_color()),
                        text: get(10, "text").map(|v| v.as_str()).unwrap_or_default(),
                    });
                    return Ok(Val::BoxRef(idx));
                }
                return Ok(Val::Na);
            }
            "label.new" => {
                if self.labels.len() < self.limits.max_drawings {
                    let x = self.bar_time_from_x(
                        get(0, "x")
                            .map(|v| v.as_num())
                            .unwrap_or(self.bar_idx as f64),
                    );
                    let y = get(1, "y")
                        .map(|v| v.as_num())
                        .unwrap_or(self.bars[self.bar_idx].close);
                    let text = get(2, "text").map(|v| v.as_str()).unwrap_or_default();
                    let idx = self.labels.len();
                    self.labels.push(LabelDrawing {
                        time: x,
                        price: y,
                        text,
                        color: get(5, "color").and_then(|v| v.as_color()),
                    });
                    return Ok(Val::LabelRef(idx));
                }
                return Ok(Val::Na);
            }
            "table.new" => {
                let idx = self.tables.len();
                self.tables.push(TableOutput {
                    position: get(0, "position")
                        .map(|v| v.as_str())
                        .unwrap_or_else(|| "top_right".into()),
                    cells: Vec::new(),
                });
                return Ok(Val::TableRef(idx));
            }
            "table.cell" => {
                if let Some(Val::TableRef(tid)) = pos_vals.first() {
                    if let Some(tbl) = self.tables.get_mut(*tid) {
                        let col = get(1, "column").map(|v| v.as_num() as usize).unwrap_or(0);
                        let row = get(2, "row").map(|v| v.as_num() as usize).unwrap_or(0);
                        let text = get(3, "text").map(|v| v.as_str()).unwrap_or_default();
                        let bg = get(6, "bgcolor").and_then(|v| v.as_color());
                        tbl.cells.retain(|c| !(c.row == row && c.col == col));
                        tbl.cells.push(crate::TableCell {
                            row,
                            col,
                            text,
                            bg_color: bg,
                        });
                    }
                }
                return Ok(Val::Na);
            }
            _ => {}
        }

        // ---- Strategy broker calls (`strategy.*`) ----
        if name.starts_with("strategy.") {
            self.is_strategy = true;
            return Ok(self.call_strategy(&name, &pos_vals, &named_vals));
        }

        Ok(Val::Na)
    }

    fn bar_time_from_x(&self, x: f64) -> i64 {
        if !x.is_finite() {
            return self.bars[self.bar_idx].time;
        }
        // Heuristic: >= 1e9 is unix ms or s; otherwise bar_index.
        if x >= 1e12 {
            (x / 1000.0) as i64
        } else if x >= 946_684_800.0 {
            x as i64
        } else {
            let i = (x.max(0.0) as usize).min(self.bars.len().saturating_sub(1));
            self.bars[i].time
        }
    }

    fn call_input(&mut self, name: &str, pos: &[Val], named: &HashMap<String, Val>) -> Val {
        let defval = named
            .get("defval")
            .cloned()
            .or_else(|| pos.first().cloned())
            .unwrap_or(Val::Num(0.0));
        let title = named
            .get("title")
            .cloned()
            .or_else(|| pos.get(1).cloned())
            .map(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Input {}", self.inputs.len() + 1));
        let kind: &'static str = match name {
            "input.int" => "int",
            "input.float" => "float",
            "input.bool" => "bool",
            "input.string" | "input.source" | "input.timeframe" | "input.session" => "string",
            "input.color" => "color",
            _ => match &defval {
                Val::Bool(_) => "bool",
                Val::Color(_) => "color",
                Val::Str(_) => "string",
                _ => "float",
            },
        };
        let min = named
            .get("minval")
            .map(|v| v.as_num())
            .filter(|n| n.is_finite());
        let max = named
            .get("maxval")
            .map(|v| v.as_num())
            .filter(|n| n.is_finite());
        let step = named
            .get("step")
            .map(|v| v.as_num())
            .filter(|n| n.is_finite());
        let group = named
            .get("group")
            .map(|v| v.as_str())
            .filter(|s| !s.is_empty());
        let tooltip = named
            .get("tooltip")
            .map(|v| v.as_str())
            .filter(|s| !s.is_empty());
        let options = named.get("options").and_then(|v| match v {
            Val::Tuple(items) => Some(items.iter().map(|i| i.as_str()).collect()),
            Val::Array(id) => self
                .arrays
                .get(*id)
                .map(|items| items.iter().map(|i| i.as_str()).collect()),
            _ => None,
        });

        let resolved = if let Some(u) = self.user_inputs.get(&title) {
            match (kind, u) {
                ("int", JsonValue::Number(n)) => n
                    .as_f64()
                    .map(|x| Val::Num(x.round()))
                    .unwrap_or(defval.clone()),
                ("float", JsonValue::Number(n)) => {
                    n.as_f64().map(Val::Num).unwrap_or(defval.clone())
                }
                ("bool", JsonValue::Bool(b)) => Val::Bool(*b),
                ("color", JsonValue::String(s)) => Val::Color(s.clone()),
                ("string", JsonValue::String(s)) => Val::Str(s.clone()),
                _ => defval.clone(),
            }
        } else {
            defval.clone()
        };

        // Clamp numeric inputs if bounds were specified
        let resolved = match (&resolved, min, max) {
            (Val::Num(v), Some(lo), Some(hi)) => Val::Num(v.clamp(lo, hi)),
            (Val::Num(v), Some(lo), None) => Val::Num(v.max(lo)),
            (Val::Num(v), None, Some(hi)) => Val::Num(v.min(hi)),
            _ => resolved,
        };

        if !self.seen_inputs.contains_key(&title) && self.inputs.len() < self.limits.max_inputs {
            let idx = self.inputs.len();
            self.seen_inputs.insert(title.clone(), idx);
            self.inputs.push(InputSpec {
                name: title,
                kind: kind.into(),
                default: val_to_json(&defval),
                value: val_to_json(&resolved),
                min,
                max,
                step,
                group,
                tooltip,
                options,
            });
        }
        resolved
    }

    fn call_strategy(&mut self, name: &str, pos: &[Val], named: &HashMap<String, Val>) -> Val {
        let get = |idx: usize, key: &str| -> Option<Val> {
            named.get(key).cloned().or_else(|| pos.get(idx).cloned())
        };
        match name {
            "strategy.entry" | "strategy.order" => {
                let id = get(0, "id")
                    .map(|v| v.as_str())
                    .unwrap_or_else(|| "Entry".into());
                let dir_s = get(1, "direction")
                    .map(|v| v.as_str())
                    .unwrap_or_else(|| "long".into());
                let dir = if dir_s == "short" {
                    Direction::Short
                } else {
                    Direction::Long
                };
                let qty = get(2, "qty")
                    .map(|v| v.as_num())
                    .filter(|q| q.is_finite() && *q > 0.0);
                let limit = get(3, "limit")
                    .map(|v| v.as_num())
                    .filter(|p| p.is_finite() && *p > 0.0);
                let stop = get(4, "stop")
                    .map(|v| v.as_num())
                    .filter(|p| p.is_finite() && *p > 0.0);
                let comment = get(6, "comment").map(|v| v.as_str()).unwrap_or_default();
                self.broker.submit_entry(PendingEntry {
                    id,
                    dir,
                    qty,
                    limit,
                    stop,
                    comment,
                    is_entry: name == "strategy.entry",
                    placed_bar: self.bar_idx,
                });
            }
            "strategy.exit" => {
                let id = get(0, "id")
                    .map(|v| v.as_str())
                    .unwrap_or_else(|| "Exit".into());
                let from_entry = get(1, "from_entry").map(|v| v.as_str()).unwrap_or_default();
                let qty = named
                    .get("qty")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let qty_percent = named
                    .get("qty_percent")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let profit_ticks = named
                    .get("profit")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let limit = named
                    .get("limit")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let loss_ticks = named
                    .get("loss")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let stop = named
                    .get("stop")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let trail_price = named
                    .get("trail_price")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let trail_points = named
                    .get("trail_points")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let trail_offset = named
                    .get("trail_offset")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0);
                let comment = named.get("comment").map(|v| v.as_str()).unwrap_or_default();
                self.broker.submit_exit(PendingExit {
                    id,
                    from_entry,
                    qty,
                    qty_percent,
                    limit,
                    stop,
                    profit_ticks,
                    loss_ticks,
                    trail_points,
                    trail_price,
                    trail_offset,
                    comment,
                });
            }
            "strategy.close" => {
                let id = get(0, "id").map(|v| v.as_str()).unwrap_or_default();
                let comment = get(1, "comment").map(|v| v.as_str()).unwrap_or_default();
                self.broker
                    .submit_close(if id.is_empty() { None } else { Some(id) }, comment);
            }
            "strategy.close_all" => {
                let comment = get(0, "comment").map(|v| v.as_str()).unwrap_or_default();
                self.broker.submit_close(None, comment);
            }
            "strategy.cancel" => {
                if let Some(id) = get(0, "id").map(|v| v.as_str()) {
                    self.broker.cancel(&id);
                }
            }
            "strategy.cancel_all" => self.broker.cancel_all(),
            "strategy.risk.max_drawdown" => {
                if let Some(v) = get(0, "value")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0)
                {
                    self.broker.cfg.max_drawdown_pct_limit = Some(v);
                }
            }
            "strategy.risk.max_intraday_loss" => {
                if let Some(v) = get(0, "value")
                    .map(|v| v.as_num())
                    .filter(|n| n.is_finite() && *n > 0.0)
                {
                    self.broker.cfg.max_intraday_loss_pct = Some(v);
                }
            }
            "strategy.risk.allow_entry_in" => {
                let dir = get(0, "value")
                    .map(|v| v.as_str())
                    .unwrap_or_else(|| "all".into());
                self.broker.cfg.allow_long = dir != "short";
                self.broker.cfg.allow_short = dir != "long";
            }
            _ => {}
        }
        Val::Na
    }

    fn call_request_security(
        &mut self,
        args: &[CallArg],
        site_id: usize,
        _span: &Span,
    ) -> Result<Val, PineError> {
        // Parse timeframe & lookahead on first bar, resample base bars to HTF, evaluate expression cleanly.
        let tf_str = match args.get(1) {
            Some(a) => self.eval_expr(&a.value)?.as_str(),
            None => self.timeframe.to_string(),
        };
        let lookahead_on = args
            .iter()
            .find(|a| a.name.as_deref() == Some("lookahead"))
            .or_else(|| args.get(4))
            .map(|a| self.eval_const_expr(&a.value).as_str())
            .is_some_and(|s| s == "lookahead_on");

        if self.bar_idx == 0 && lookahead_on {
            let msg = format!(
                "Repainting warning: request.security on timeframe `{tf_str}` uses barmerge.lookahead_on (future data leak)."
            );
            if !self.repaint_warnings.contains(&msg) {
                self.repaint_warnings.push(msg);
            }
        }

        if let Some(cached) = self.sites.get(&site_id).and_then(|s| s.htf_cache.as_ref()) {
            let v = cached.get(self.bar_idx).copied().unwrap_or(f64::NAN);
            return Ok(if v.is_finite() { Val::Num(v) } else { Val::Na });
        }

        // Resample base bars into HTF buckets, evaluate the 3rd arg expression in a sub-VM on HTF bars,
        // then align back to base bars with strict non-repainting alignment (previous closed HTF bar when lookahead_off).
        let htf_sec = parse_tf_seconds(&tf_str).max(self.tf_seconds.max(60));
        let (htf_bars, bucket_of_bar) = resample_bars(self.bars, htf_sec);
        let expr_arg = args.get(2).map(|a| a.value.clone());
        let htf_values: Vec<f64> = if let Some(expr_ast) = expr_arg {
            let sub_prog = Program {
                version: 5,
                stmts: vec![Stmt {
                    span: Span::new(1, 1),
                    kind: StmtKind::VarDecl {
                        decl: DeclKind::Normal,
                        name: "__sec_out".into(),
                        value: expr_ast,
                    },
                }],
            };
            let mut sub_vm = Vm::new(
                &htf_bars,
                &[],
                &[],
                self.symbol,
                &tf_str,
                self.user_inputs,
                StrategyConfig::default(),
                self.limits,
            );
            // Copy scalar/input variables into sub-VM so `ta.ema(close, htfLen)` sees `htfLen`!
            for (k, hist) in &self.vars {
                let mut h = VarHistory::new(true);
                h.set(0, hist.get(self.bar_idx, 0));
                sub_vm.vars.insert(k.clone(), h);
            }
            let mut out = vec![f64::NAN; htf_bars.len()];
            for i in 0..htf_bars.len() {
                sub_vm.bar_idx = i;
                for s in &sub_prog.stmts {
                    let _ = sub_vm.exec_stmt(s);
                }
                out[i] = sub_vm.get_var("__sec_out", 0).as_num();
            }
            out
        } else {
            htf_bars.iter().map(|b| b.close).collect()
        };

        let mut aligned = vec![f64::NAN; self.bars.len()];
        for (i, &bkt) in bucket_of_bar.iter().enumerate() {
            let idx = if lookahead_on {
                Some(bkt)
            } else {
                // Non-repainting: use last *closed* HTF bar (or current if this is the last base bar in that bucket)
                let is_bucket_close = bucket_of_bar.get(i + 1).is_none_or(|&next_b| next_b != bkt);
                if is_bucket_close {
                    Some(bkt)
                } else {
                    bkt.checked_sub(1)
                }
            };
            if let Some(k) = idx {
                if let Some(&v) = htf_values.get(k) {
                    aligned[i] = v;
                }
            }
        }
        let val = aligned.get(self.bar_idx).copied().unwrap_or(f64::NAN);
        self.sites.entry(site_id).or_default().htf_cache = Some(aligned);
        Ok(if val.is_finite() {
            Val::Num(val)
        } else {
            Val::Na
        })
    }

    fn eval_ta(
        &mut self,
        func: &str,
        pos: &[Val],
        named: &HashMap<String, Val>,
        site_id: usize,
    ) -> Val {
        let get = |idx: usize, key: &str| -> Option<Val> {
            named.get(key).cloned().or_else(|| pos.get(idx).cloned())
        };
        let i = self.bar_idx;
        let cur_bars = &self.bars[..=i];

        // Stateless / bar-history TA calls using per-site series buffer
        match func {
            "sma" | "ema" | "rma" | "wma" | "hma" | "stdev" | "variance" | "dev" | "rsi"
            | "cci" | "roc" | "mom" | "cmo" | "median" | "percentrank" | "highest" | "lowest"
            | "highestbars" | "lowestbars" | "change" | "cum" | "swma" => {
                // Handle single-arg highest(len)/lowest(len) & change(src)
                let (src_val, len) = if (func == "highest" || func == "lowest")
                    && pos.len() == 1
                    && named.is_empty()
                {
                    let s = if func == "highest" {
                        self.bars[i].high
                    } else {
                        self.bars[i].low
                    };
                    (s, pos[0].as_num().max(1.0) as usize)
                } else if func == "change" && pos.len() == 1 && named.is_empty() {
                    (pos[0].as_num(), 1)
                } else if func == "cum" || func == "swma" {
                    (get(0, "source").map(|v| v.as_num()).unwrap_or(f64::NAN), 1)
                } else {
                    let s = get(0, "source").map(|v| v.as_num()).unwrap_or(f64::NAN);
                    let l = get(1, "length")
                        .map(|v| v.as_num())
                        .unwrap_or(14.0)
                        .max(1.0) as usize;
                    (s, l)
                };
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src_val);
                let out = match func {
                    "sma" => incremental_sma(&st.src_a, len),
                    "ema" => incremental_ema(&st.src_a, &st.out_a, len),
                    "rma" => incremental_rma(&st.src_a, &st.out_a, len),
                    "wma" => *ta::wma(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "hma" => *ta::hma(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "stdev" => *ta::stdev(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "variance" => *ta::variance(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "dev" => *ta::dev(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "rsi" => *ta::rsi(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "cci" => *ta::cci(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "roc" => *ta::roc(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "mom" | "change" => {
                        let n = st.src_a.len();
                        if n > len {
                            st.src_a[n - 1] - st.src_a[n - 1 - len]
                        } else {
                            f64::NAN
                        }
                    }
                    "cmo" => *ta::cmo(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "median" => *ta::median(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "percentrank" => *ta::percentrank(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "highest" => window_extreme(&st.src_a, len, true),
                    "lowest" => window_extreme(&st.src_a, len, false),
                    "highestbars" => *ta::highestbars(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "lowestbars" => *ta::lowestbars(&st.src_a, len).last().unwrap_or(&f64::NAN),
                    "cum" => {
                        let prev = st
                            .out_a
                            .last()
                            .copied()
                            .filter(|x| x.is_finite())
                            .unwrap_or(0.0);
                        if src_val.is_finite() {
                            prev + src_val
                        } else {
                            prev
                        }
                    }
                    "swma" => *ta::swma(&st.src_a).last().unwrap_or(&f64::NAN),
                    _ => f64::NAN,
                };
                st.out_a.push(out);
                return if out.is_finite() {
                    Val::Num(out)
                } else {
                    Val::Na
                };
            }
            "crossover" | "crossunder" | "cross" => {
                let a = get(0, "source1").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let b = get(1, "source2").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let st = self.sites.entry(site_id).or_default();
                let res = if let (Some(&pa), Some(&pb)) = (st.src_a.last(), st.src_b.last()) {
                    if a.is_finite() && b.is_finite() && pa.is_finite() && pb.is_finite() {
                        match func {
                            "crossover" => a > b && pa <= pb,
                            "crossunder" => a < b && pa >= pb,
                            _ => (a > b && pa <= pb) || (a < b && pa >= pb),
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                st.src_a.push(a);
                st.src_b.push(b);
                return Val::Bool(res);
            }
            "rising" | "falling" => {
                let a = get(0, "source").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let len = get(1, "length").map(|v| v.as_num()).unwrap_or(1.0).max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(a);
                let n = st.src_a.len();
                let ok = n > len
                    && a.is_finite()
                    && st.src_a[(n - 1 - len)..(n - 1)]
                        .iter()
                        .all(|&v| v.is_finite() && if func == "rising" { a > v } else { a < v });
                return Val::Bool(ok);
            }
            "barssince" => {
                let cond = get(0, "condition").is_some_and(|v| v.as_bool());
                let st = self.sites.entry(site_id).or_default();
                st.bool_hist.push(cond);
                let out = st
                    .bool_hist
                    .iter()
                    .rev()
                    .position(|&c| c)
                    .map(|p| p as f64)
                    .unwrap_or(f64::NAN);
                st.out_a.push(out);
                return if out.is_finite() {
                    Val::Num(out)
                } else {
                    Val::Na
                };
            }
            "valuewhen" => {
                let cond = get(0, "condition").is_some_and(|v| v.as_bool());
                let src = get(1, "source").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let occ = get(2, "occurrence")
                    .map(|v| v.as_num())
                    .unwrap_or(0.0)
                    .max(0.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                if cond {
                    st.src_a.push(src);
                }
                let out = if occ < st.src_a.len() {
                    st.src_a[st.src_a.len() - 1 - occ]
                } else {
                    f64::NAN
                };
                st.out_a.push(out);
                return if out.is_finite() {
                    Val::Num(out)
                } else {
                    Val::Na
                };
            }
            "tr" => {
                let handle_na = get(0, "handle_na").is_some_and(|v| v.as_bool());
                let v = *ta::true_range(cur_bars, handle_na)
                    .last()
                    .unwrap_or(&f64::NAN);
                return if v.is_finite() { Val::Num(v) } else { Val::Na };
            }
            "atr" => {
                let len = get(0, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(14.0)
                    .max(1.0) as usize;
                let v = *ta::atr(cur_bars, len).last().unwrap_or(&f64::NAN);
                self.sites.entry(site_id).or_default().out_a.push(v);
                return if v.is_finite() { Val::Num(v) } else { Val::Na };
            }
            "vwap" => {
                let v = *ta::vwap(cur_bars).last().unwrap_or(&f64::NAN);
                return if v.is_finite() { Val::Num(v) } else { Val::Na };
            }
            "vwma" => {
                let src = get(0, "source")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let len = get(1, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                st.src_b.push(self.bars[i].volume);
                let v = *ta::vwma(&st.src_a, &st.src_b, len)
                    .last()
                    .unwrap_or(&f64::NAN);
                st.out_a.push(v);
                return if v.is_finite() { Val::Num(v) } else { Val::Na };
            }
            "linreg" => {
                let src = get(0, "source")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let len = get(1, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let off = get(2, "offset").map(|v| v.as_num()).unwrap_or(0.0).max(0.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let v = *ta::linreg(&st.src_a, len, off).last().unwrap_or(&f64::NAN);
                st.out_a.push(v);
                return if v.is_finite() { Val::Num(v) } else { Val::Na };
            }
            "alma" => {
                let src = get(0, "series")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let len = get(1, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let off = get(2, "offset").map(|v| v.as_num()).unwrap_or(0.85);
                let sig = get(3, "sigma").map(|v| v.as_num()).unwrap_or(6.0);
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let v = *ta::alma(&st.src_a, len, off, sig)
                    .last()
                    .unwrap_or(&f64::NAN);
                st.out_a.push(v);
                return if v.is_finite() { Val::Num(v) } else { Val::Na };
            }
            "supertrend" => {
                let factor = get(0, "factor").map(|v| v.as_num()).unwrap_or(3.0);
                let atr_len = get(1, "atrPeriod")
                    .map(|v| v.as_num())
                    .unwrap_or(10.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                if st.out_a.is_empty() {
                    let (sv, dv) = ta::supertrend(self.bars, factor, atr_len);
                    st.out_a = sv;
                    st.out_b = dv;
                }
                let s = st.out_a.get(i).copied().unwrap_or(f64::NAN);
                let d = st.out_b.get(i).copied().unwrap_or(f64::NAN);
                return Val::Tuple(vec![num_or_na(s), num_or_na(d)]);
            }
            "macd" => {
                let src = get(0, "source")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let fast = get(1, "fastlen")
                    .map(|v| v.as_num())
                    .unwrap_or(12.0)
                    .max(1.0) as usize;
                let slow = get(2, "slowlen")
                    .map(|v| v.as_num())
                    .unwrap_or(26.0)
                    .max(1.0) as usize;
                let sig = get(3, "siglen").map(|v| v.as_num()).unwrap_or(9.0).max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let (m, s, h) = ta::macd(&st.src_a, fast, slow, sig);
                let mv = *m.last().unwrap_or(&f64::NAN);
                let sv = *s.last().unwrap_or(&f64::NAN);
                let hv = *h.last().unwrap_or(&f64::NAN);
                return Val::Tuple(vec![num_or_na(mv), num_or_na(sv), num_or_na(hv)]);
            }
            "bb" => {
                let src = get(0, "series")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let len = get(1, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let mult = get(2, "mult").map(|v| v.as_num()).unwrap_or(2.0);
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let mid = incremental_sma(&st.src_a, len);
                let sd = *ta::stdev(&st.src_a, len).last().unwrap_or(&f64::NAN);
                return Val::Tuple(vec![
                    num_or_na(mid),
                    num_or_na(mid + mult * sd),
                    num_or_na(mid - mult * sd),
                ]);
            }
            "bbw" => {
                let src = get(0, "series")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let len = get(1, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let mult = get(2, "mult").map(|v| v.as_num()).unwrap_or(2.0);
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let mid = incremental_sma(&st.src_a, len);
                let sd = *ta::stdev(&st.src_a, len).last().unwrap_or(&f64::NAN);
                let w = if mid.is_finite() && mid != 0.0 {
                    2.0 * mult * sd / mid
                } else {
                    f64::NAN
                };
                return num_or_na(w);
            }
            "kc" => {
                let src = get(0, "series")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let len = get(1, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let mult = get(2, "mult").map(|v| v.as_num()).unwrap_or(2.0);
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let mid = incremental_ema(&st.src_a, &st.out_a, len);
                st.out_a.push(mid);
                let a = *ta::atr(cur_bars, len).last().unwrap_or(&f64::NAN);
                return Val::Tuple(vec![
                    num_or_na(mid),
                    num_or_na(mid + mult * a),
                    num_or_na(mid - mult * a),
                ]);
            }
            "dmi" => {
                let di_len = get(0, "diLength")
                    .map(|v| v.as_num())
                    .unwrap_or(14.0)
                    .max(1.0) as usize;
                let adx_len = get(1, "adxSmoothing")
                    .map(|v| v.as_num())
                    .unwrap_or(14.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                if st.out_a.is_empty() {
                    let (p, m, a) = ta::dmi(self.bars, di_len, adx_len);
                    st.out_a = p;
                    st.out_b = m;
                    st.out_c = a;
                }
                return Val::Tuple(vec![
                    num_or_na(st.out_a.get(i).copied().unwrap_or(f64::NAN)),
                    num_or_na(st.out_b.get(i).copied().unwrap_or(f64::NAN)),
                    num_or_na(st.out_c.get(i).copied().unwrap_or(f64::NAN)),
                ]);
            }
            "stoch" => {
                let src = get(0, "source")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let hi = get(1, "high")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].high);
                let lo = get(2, "low")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].low);
                let len = get(3, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(14.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(hi);
                st.src_b.push(lo);
                let hh = window_extreme(&st.src_a, len, true);
                let ll = window_extreme(&st.src_b, len, false);
                let v = if hh.is_finite() && ll.is_finite() {
                    if hh == ll {
                        50.0
                    } else {
                        100.0 * (src - ll) / (hh - ll)
                    }
                } else {
                    f64::NAN
                };
                return num_or_na(v);
            }
            "sar" => {
                let start = get(0, "start").map(|v| v.as_num()).unwrap_or(0.02);
                let inc = get(1, "inc").map(|v| v.as_num()).unwrap_or(0.02);
                let max_af = get(2, "max").map(|v| v.as_num()).unwrap_or(0.2);
                let st = self.sites.entry(site_id).or_default();
                if st.out_a.is_empty() {
                    st.out_a = ta::sar(self.bars, start, inc, max_af);
                }
                return num_or_na(st.out_a.get(i).copied().unwrap_or(f64::NAN));
            }
            "pivothigh" | "pivotlow" => {
                let (src, left, right) = if pos.len() == 2 {
                    let s = if func == "pivothigh" {
                        self.bars[i].high
                    } else {
                        self.bars[i].low
                    };
                    (
                        s,
                        pos[0].as_num().max(1.0) as usize,
                        pos[1].as_num().max(1.0) as usize,
                    )
                } else {
                    (
                        get(0, "source").map(|v| v.as_num()).unwrap_or(f64::NAN),
                        get(1, "leftbars")
                            .map(|v| v.as_num())
                            .unwrap_or(5.0)
                            .max(1.0) as usize,
                        get(2, "rightbars")
                            .map(|v| v.as_num())
                            .unwrap_or(5.0)
                            .max(1.0) as usize,
                    )
                };
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let v = if func == "pivothigh" {
                    *ta::pivothigh(&st.src_a, left, right)
                        .last()
                        .unwrap_or(&f64::NAN)
                } else {
                    *ta::pivotlow(&st.src_a, left, right)
                        .last()
                        .unwrap_or(&f64::NAN)
                };
                return num_or_na(v);
            }
            "mfi" => {
                let len = get(1, "length")
                    .or_else(|| get(0, "length"))
                    .map(|v| v.as_num())
                    .unwrap_or(14.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                if st.out_a.is_empty() {
                    st.out_a = ta::mfi(self.bars, len);
                }
                return num_or_na(st.out_a.get(i).copied().unwrap_or(f64::NAN));
            }
            "wpr" => {
                let len = get(0, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(14.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                if st.out_a.is_empty() {
                    st.out_a = ta::wpr(self.bars, len);
                }
                return num_or_na(st.out_a.get(i).copied().unwrap_or(f64::NAN));
            }
            "tsi" => {
                let src = get(0, "source")
                    .map(|v| v.as_num())
                    .unwrap_or(self.bars[i].close);
                let short = get(1, "short_length")
                    .map(|v| v.as_num())
                    .unwrap_or(13.0)
                    .max(1.0) as usize;
                let long = get(2, "long_length")
                    .map(|v| v.as_num())
                    .unwrap_or(25.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(src);
                let v = *ta::tsi(&st.src_a, short, long).last().unwrap_or(&f64::NAN);
                return num_or_na(v);
            }
            "correlation" => {
                let a = get(0, "source1").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let b = get(1, "source2").map(|v| v.as_num()).unwrap_or(f64::NAN);
                let len = get(2, "length")
                    .map(|v| v.as_num())
                    .unwrap_or(20.0)
                    .max(1.0) as usize;
                let st = self.sites.entry(site_id).or_default();
                st.src_a.push(a);
                st.src_b.push(b);
                let v = *ta::correlation(&st.src_a, &st.src_b, len)
                    .last()
                    .unwrap_or(&f64::NAN);
                return num_or_na(v);
            }
            _ => Val::Na,
        }
    }

    fn eval_array(&mut self, func: &str, pos: &[Val]) -> Val {
        match func {
            "new_float" | "new_int" | "new_bool" | "new_string" | "new_color" | "new" => {
                let size = pos
                    .first()
                    .map(|v| v.as_num().max(0.0) as usize)
                    .unwrap_or(0)
                    .min(10_000);
                let init = pos.get(1).cloned().unwrap_or(Val::Na);
                let id = self.arrays.len();
                self.arrays.push(vec![init; size]);
                Val::Array(id)
            }
            "from" => {
                let id = self.arrays.len();
                self.arrays.push(pos.to_vec());
                Val::Array(id)
            }
            "push" => {
                if let (Some(Val::Array(id)), Some(v)) = (pos.first(), pos.get(1)) {
                    if let Some(a) = self.arrays.get_mut(*id) {
                        if a.len() < 10_000 {
                            a.push(v.clone());
                        }
                    }
                }
                Val::Na
            }
            "pop" => {
                if let Some(Val::Array(id)) = pos.first() {
                    return self
                        .arrays
                        .get_mut(*id)
                        .and_then(|a| a.pop())
                        .unwrap_or(Val::Na);
                }
                Val::Na
            }
            "shift" => {
                if let Some(Val::Array(id)) = pos.first() {
                    if let Some(a) = self.arrays.get_mut(*id) {
                        if !a.is_empty() {
                            return a.remove(0);
                        }
                    }
                }
                Val::Na
            }
            "get" => {
                if let (Some(Val::Array(id)), Some(idx)) = (pos.first(), pos.get(1)) {
                    let k = idx.as_num() as isize;
                    if let Some(a) = self.arrays.get(*id) {
                        let ui = if k < 0 {
                            a.len().wrapping_add_signed(k)
                        } else {
                            k as usize
                        };
                        return a.get(ui).cloned().unwrap_or(Val::Na);
                    }
                }
                Val::Na
            }
            "set" => {
                if let (Some(Val::Array(id)), Some(idx), Some(v)) =
                    (pos.first(), pos.get(1), pos.get(2))
                {
                    let k = idx.as_num() as usize;
                    if let Some(a) = self.arrays.get_mut(*id) {
                        if k < a.len() {
                            a[k] = v.clone();
                        }
                    }
                }
                Val::Na
            }
            "size" => {
                if let Some(Val::Array(id)) = pos.first() {
                    return Val::Num(self.arrays.get(*id).map_or(0, Vec::len) as f64);
                }
                Val::Num(0.0)
            }
            "clear" => {
                if let Some(Val::Array(id)) = pos.first() {
                    if let Some(a) = self.arrays.get_mut(*id) {
                        a.clear();
                    }
                }
                Val::Na
            }
            "sum" | "avg" | "max" | "min" => {
                if let Some(Val::Array(id)) = pos.first() {
                    if let Some(a) = self.arrays.get(*id) {
                        let nums: Vec<f64> = a
                            .iter()
                            .map(|v| v.as_num())
                            .filter(|x| x.is_finite())
                            .collect();
                        if nums.is_empty() {
                            return Val::Na;
                        }
                        let v = match func {
                            "sum" => nums.iter().sum(),
                            "avg" => nums.iter().sum::<f64>() / nums.len() as f64,
                            "max" => nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                            "min" => nums.iter().copied().fold(f64::INFINITY, f64::min),
                            _ => f64::NAN,
                        };
                        return num_or_na(v);
                    }
                }
                Val::Na
            }
            _ => Val::Na,
        }
    }
}

// ============================================================================
// Pure helpers
// ============================================================================

fn num_or_na(v: f64) -> Val {
    if v.is_finite() { Val::Num(v) } else { Val::Na }
}

fn incremental_sma(src: &[f64], len: usize) -> f64 {
    let n = src.len();
    if len == 0 || n < len {
        return f64::NAN;
    }
    let slice = &src[(n - len)..n];
    if slice.iter().any(|v| !v.is_finite()) {
        return f64::NAN;
    }
    slice.iter().sum::<f64>() / len as f64
}

fn incremental_ema(src: &[f64], prev_out: &[f64], len: usize) -> f64 {
    let cur = *src.last().unwrap_or(&f64::NAN);
    if !cur.is_finite() || len == 0 {
        return f64::NAN;
    }
    if let Some(&prev) = prev_out.iter().rev().find(|v| v.is_finite()) {
        let alpha = 2.0 / (len as f64 + 1.0);
        alpha * cur + (1.0 - alpha) * prev
    } else {
        // Seed with SMA of first `len` finite values
        let finite: Vec<f64> = src.iter().copied().filter(|v| v.is_finite()).collect();
        if finite.len() == len {
            finite.iter().sum::<f64>() / len as f64
        } else {
            f64::NAN
        }
    }
}

fn incremental_rma(src: &[f64], prev_out: &[f64], len: usize) -> f64 {
    let cur = *src.last().unwrap_or(&f64::NAN);
    if !cur.is_finite() || len == 0 {
        return f64::NAN;
    }
    if let Some(&prev) = prev_out.iter().rev().find(|v| v.is_finite()) {
        let alpha = 1.0 / len as f64;
        alpha * cur + (1.0 - alpha) * prev
    } else {
        let finite: Vec<f64> = src.iter().copied().filter(|v| v.is_finite()).collect();
        if finite.len() == len {
            finite.iter().sum::<f64>() / len as f64
        } else {
            f64::NAN
        }
    }
}

fn window_extreme(src: &[f64], len: usize, want_max: bool) -> f64 {
    let n = src.len();
    if len == 0 || n < len {
        return f64::NAN;
    }
    let slice = &src[(n - len)..n];
    if slice.iter().any(|v| !v.is_finite()) {
        return f64::NAN;
    }
    if want_max {
        slice.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    } else {
        slice.iter().copied().fold(f64::INFINITY, f64::min)
    }
}

fn eval_binary(op: BinaryOp, left: Val, right: Val) -> Val {
    match op {
        BinaryOp::Add => {
            if let (Val::Str(a), Val::Str(b)) = (&left, &right) {
                return Val::Str(format!("{a}{b}"));
            }
            num_or_na(left.as_num() + right.as_num())
        }
        BinaryOp::Sub => num_or_na(left.as_num() - right.as_num()),
        BinaryOp::Mul => num_or_na(left.as_num() * right.as_num()),
        BinaryOp::Div => {
            let r = right.as_num();
            if r == 0.0 {
                Val::Na
            } else {
                num_or_na(left.as_num() / r)
            }
        }
        BinaryOp::Mod => {
            let r = right.as_num();
            if r == 0.0 {
                Val::Na
            } else {
                num_or_na(left.as_num() % r)
            }
        }
        BinaryOp::Eq => {
            if left.is_na() || right.is_na() {
                return Val::Bool(false);
            }
            match (&left, &right) {
                (Val::Str(a), Val::Str(b)) | (Val::Color(a), Val::Color(b)) => Val::Bool(a == b),
                (Val::Bool(a), Val::Bool(b)) => Val::Bool(a == b),
                _ => Val::Bool((left.as_num() - right.as_num()).abs() < 1e-12),
            }
        }
        BinaryOp::Ne => {
            if left.is_na() || right.is_na() {
                return Val::Bool(true);
            }
            match (&left, &right) {
                (Val::Str(a), Val::Str(b)) | (Val::Color(a), Val::Color(b)) => Val::Bool(a != b),
                (Val::Bool(a), Val::Bool(b)) => Val::Bool(a != b),
                _ => Val::Bool((left.as_num() - right.as_num()).abs() >= 1e-12),
            }
        }
        BinaryOp::Lt => {
            Val::Bool(!left.is_na() && !right.is_na() && left.as_num() < right.as_num())
        }
        BinaryOp::Le => {
            Val::Bool(!left.is_na() && !right.is_na() && left.as_num() <= right.as_num())
        }
        BinaryOp::Gt => {
            Val::Bool(!left.is_na() && !right.is_na() && left.as_num() > right.as_num())
        }
        BinaryOp::Ge => {
            Val::Bool(!left.is_na() && !right.is_na() && left.as_num() >= right.as_num())
        }
        BinaryOp::And => Val::Bool(left.as_bool() && right.as_bool()),
        BinaryOp::Or => Val::Bool(left.as_bool() || right.as_bool()),
    }
}

fn eval_math(func: &str, args: &[Val]) -> Val {
    let a = args.first().map(|v| v.as_num()).unwrap_or(f64::NAN);
    let b = args.get(1).map(|v| v.as_num()).unwrap_or(f64::NAN);
    let out = match func {
        "abs" => a.abs(),
        "ceil" => a.ceil(),
        "floor" => a.floor(),
        "round" => {
            if b.is_finite() {
                let p = 10f64.powf(b);
                (a * p).round() / p
            } else {
                a.round()
            }
        }
        "sqrt" => a.sqrt(),
        "pow" => a.powf(b),
        "exp" => a.exp(),
        "log" => a.ln(),
        "log10" => a.log10(),
        "sin" => a.sin(),
        "cos" => a.cos(),
        "tan" => a.tan(),
        "asin" => a.asin(),
        "acos" => a.acos(),
        "atan" => a.atan(),
        "sign" => {
            if a > 0.0 {
                1.0
            } else if a < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        "max" => args
            .iter()
            .map(|v| v.as_num())
            .filter(|x| x.is_finite())
            .fold(f64::NEG_INFINITY, f64::max),
        "min" => args
            .iter()
            .map(|v| v.as_num())
            .filter(|x| x.is_finite())
            .fold(f64::INFINITY, f64::min),
        "avg" => {
            let nums: Vec<f64> = args
                .iter()
                .map(|v| v.as_num())
                .filter(|x| x.is_finite())
                .collect();
            if nums.is_empty() {
                f64::NAN
            } else {
                nums.iter().sum::<f64>() / nums.len() as f64
            }
        }
        "sum" => args
            .iter()
            .map(|v| v.as_num())
            .filter(|x| x.is_finite())
            .sum(),
        _ => f64::NAN,
    };
    num_or_na(out)
}

fn eval_str(func: &str, args: &[Val]) -> Val {
    let a = args.first().map(|v| v.as_str()).unwrap_or_default();
    let b = args.get(1).map(|v| v.as_str()).unwrap_or_default();
    match func {
        "tostring" => Val::Str(a),
        "tonumber" => a.trim().parse::<f64>().map(Val::Num).unwrap_or(Val::Na),
        "length" => Val::Num(a.chars().count() as f64),
        "upper" => Val::Str(a.to_uppercase()),
        "lower" => Val::Str(a.to_lowercase()),
        "trim" => Val::Str(a.trim().to_string()),
        "contains" => Val::Bool(a.contains(&b)),
        "startswith" => Val::Bool(a.starts_with(&b)),
        "endswith" => Val::Bool(a.ends_with(&b)),
        "replace" => {
            let c = args.get(2).map(|v| v.as_str()).unwrap_or_default();
            Val::Str(a.replacen(&b, &c, 1))
        }
        "replace_all" => {
            let c = args.get(2).map(|v| v.as_str()).unwrap_or_default();
            Val::Str(a.replace(&b, &c))
        }
        "format" => {
            let mut out = a;
            for (i, arg) in args.iter().skip(1).enumerate() {
                out = out.replace(&format!("{{{i}}}"), &arg.as_str());
            }
            Val::Str(out)
        }
        _ => Val::Str(String::new()),
    }
}

/// Normalize Pine v4 global function names to Pine v5/v6 namespaces transparently.
fn normalize_v4_fn(name: &str) -> &str {
    match name {
        "sma" => "ta.sma",
        "ema" => "ta.ema",
        "rma" => "ta.rma",
        "wma" => "ta.wma",
        "vwma" => "ta.vwma",
        "hma" => "ta.hma",
        "swma" => "ta.swma",
        "alma" => "ta.alma",
        "linreg" => "ta.linreg",
        "rsi" => "ta.rsi",
        "macd" => "ta.macd",
        "atr" => "ta.atr",
        "tr" => "ta.tr",
        "supertrend" => "ta.supertrend",
        "bb" => "ta.bb",
        "bbw" => "ta.bbw",
        "kc" => "ta.kc",
        "dmi" => "ta.dmi",
        "stoch" => "ta.stoch",
        "cci" => "ta.cci",
        "mfi" => "ta.mfi",
        "mom" => "ta.mom",
        "roc" => "ta.roc",
        "sar" => "ta.sar",
        "vwap" => "ta.vwap",
        "pivothigh" => "ta.pivothigh",
        "pivotlow" => "ta.pivotlow",
        "highest" => "ta.highest",
        "lowest" => "ta.lowest",
        "highestbars" => "ta.highestbars",
        "lowestbars" => "ta.lowestbars",
        "barssince" => "ta.barssince",
        "valuewhen" => "ta.valuewhen",
        "crossover" => "ta.crossover",
        "crossunder" => "ta.crossunder",
        "cross" => "ta.cross",
        "rising" => "ta.rising",
        "falling" => "ta.falling",
        "change" => "ta.change",
        "stdev" => "ta.stdev",
        "variance" => "ta.variance",
        "dev" => "ta.dev",
        "cum" => "ta.cum",
        "correlation" => "ta.correlation",
        "percentrank" => "ta.percentrank",
        "median" => "ta.median",
        "security" => "request.security",
        "abs" => "math.abs",
        "max" => "math.max",
        "min" => "math.min",
        "avg" => "math.avg",
        "round" => "math.round",
        "floor" => "math.floor",
        "ceil" => "math.ceil",
        "sqrt" => "math.sqrt",
        "pow" => "math.pow",
        "exp" => "math.exp",
        "log" => "math.log",
        "log10" => "math.log10",
        "sign" => "math.sign",
        "tostring" => "str.tostring",
        other => other,
    }
}

fn named_color(name: &str) -> &'static str {
    match name {
        "red" => "#F23645",
        "green" => "#089981",
        "blue" => "#2962FF",
        "orange" => "#FF9800",
        "yellow" => "#FFEB3B",
        "purple" => "#9C27B0",
        "teal" => "#00897B",
        "aqua" => "#00BCD4",
        "lime" => "#00E676",
        "maroon" => "#880E4F",
        "navy" => "#311B92",
        "fuchsia" => "#E040FB",
        "olive" => "#808000",
        "silver" => "#B2B5BE",
        "gray" | "grey" => "#787B86",
        "white" => "#FFFFFF",
        "black" => "#363A45",
        "gold" => "#D9A441",
        _ => "#D9A441",
    }
}

fn val_to_json(v: &Val) -> JsonValue {
    match v {
        Val::Num(n) if n.is_finite() => JsonValue::from(*n),
        Val::Bool(b) => JsonValue::from(*b),
        Val::Str(s) | Val::Color(s) => JsonValue::from(s.clone()),
        _ => JsonValue::Null,
    }
}

pub fn parse_tf_seconds(tf: &str) -> i64 {
    let u = tf.trim().to_ascii_uppercase();
    if let Ok(mins) = u.parse::<i64>() {
        return mins * 60;
    }
    match u.as_str() {
        "M1" | "1M" => 60,
        "M2" | "2M" => 120,
        "M3" | "3M" => 180,
        "M5" | "5M" => 300,
        "M10" | "10M" => 600,
        "M15" | "15M" => 900,
        "M30" | "30M" => 1800,
        "H1" | "1H" | "60M" => 3600,
        "H2" | "2H" => 7200,
        "H4" | "4H" => 14400,
        "H6" | "6H" => 21600,
        "H8" | "8H" => 28800,
        "H12" | "12H" => 43200,
        "D" | "D1" | "1D" => 86400,
        "W" | "W1" | "1W" => 604800,
        "M" | "MN1" | "1MN" => 2592000,
        _ => 900,
    }
}

fn resample_bars(bars: &[Bar], htf_sec: i64) -> (Vec<Bar>, Vec<usize>) {
    let mut out: Vec<Bar> = Vec::new();
    let mut mapping = Vec::with_capacity(bars.len());
    let mut cur_bucket = i64::MIN;
    for b in bars {
        let bkt = b.time.div_euclid(htf_sec) * htf_sec;
        if bkt != cur_bucket {
            cur_bucket = bkt;
            out.push(Bar {
                time: bkt,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume,
            });
        } else if let Some(last) = out.last_mut() {
            if b.high > last.high {
                last.high = b.high;
            }
            if b.low < last.low {
                last.low = b.low;
            }
            last.close = b.close;
            last.volume += b.volume;
        }
        mapping.push(out.len() - 1);
    }
    (out, mapping)
}
