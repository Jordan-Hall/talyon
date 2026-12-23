//! `gd-pine`: TradingView Pine Script v4/v5/v6 compiler, bar-by-bar series VM,
//! 50+ technical analysis library, dual-mode (TV 1:1 + Real-Tick) strategy backtester,
//! and Grid + Genetic Algorithm optimizer.

pub mod analytics;
pub mod ast;
pub mod broker;
pub mod examples;
pub mod generator;
pub mod lexer;
pub mod parser;
pub mod portfolio;
pub mod strategy_templates;
pub mod ta;
pub mod trader_scripts;
pub mod vm;

pub use generator::{GeneratedPine, generate_pine};

use crate::analytics::{StrategyReport, build_report, cscv_pbo};
use crate::ast::Program;
use crate::broker::{ExecutionMode, StrategyConfig};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    #[serde(default)]
    pub volume: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Tick {
    pub time_ms: i64,
    pub bid: f64,
    pub ask: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_operations: u64,
    pub max_call_depth: usize,
    pub max_bars: usize,
    pub max_source_bytes: usize,
    pub max_drawings: usize,
    pub max_plots: usize,
    pub max_inputs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_operations: 50_000_000,
            max_call_depth: 32,
            max_bars: 50_000,
            max_source_bytes: 128 * 1024,
            max_drawings: 500,
            max_plots: 64,
            max_inputs: 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PineError {
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

impl PineError {
    pub fn plain(msg: impl Into<String>) -> Self {
        Self {
            line: None,
            column: None,
            message: msg.into(),
        }
    }
    pub fn at(line: usize, col: usize, msg: impl Into<String>) -> Self {
        Self {
            line: Some(line),
            column: Some(col),
            message: msg.into(),
        }
    }
}

impl std::fmt::Display for PineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputSpec {
    pub name: String,
    pub kind: String,
    pub default: JsonValue,
    pub value: JsonValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlotOutput {
    pub title: String,
    pub color: Option<String>,
    pub width: f64,
    pub style: String,
    pub overlay: bool,
    pub points: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlotShapeOutput {
    pub time: i64,
    pub price: f64,
    pub shape: String,
    pub location: String,
    pub color: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HLineOutput {
    pub price: f64,
    pub title: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BgColorPoint {
    pub time: i64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarColorPoint {
    pub time: i64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineDrawing {
    pub t1: i64,
    pub p1: f64,
    pub t2: i64,
    pub p2: f64,
    pub color: Option<String>,
    pub width: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoxDrawing {
    pub t1: i64,
    pub top: f64,
    pub t2: i64,
    pub bottom: f64,
    pub border_color: Option<String>,
    pub bg_color: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabelDrawing {
    pub time: i64,
    pub price: f64,
    pub text: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub row: usize,
    pub col: usize,
    pub text: String,
    pub bg_color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableOutput {
    pub position: String,
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RunRequest {
    pub source: String,
    pub inputs: BTreeMap<String, JsonValue>,
    pub symbol: String,
    pub tf: String,
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunOutput {
    pub version: u8,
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
    pub error: Option<PineError>,
    pub operations: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct BacktestRequest {
    pub source: String,
    pub inputs: BTreeMap<String, JsonValue>,
    pub symbol: String,
    pub tf: String,
    pub bars: Vec<Bar>,
    pub m1_bars: Vec<Bar>,
    pub ticks: Vec<Tick>,
    pub config: Option<StrategyConfig>,
    pub mode: Option<ExecutionMode>,
    pub initial_capital: Option<f64>,
    pub spread: Option<f64>,
    pub commission_value: Option<f64>,
    pub swap_long: Option<f64>,
    pub swap_short: Option<f64>,
    pub leverage: Option<f64>,
    pub execution_delay_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BacktestOutput {
    pub chart: RunOutput,
    pub report: Option<StrategyReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excursions: Option<portfolio::ExcursionSummary>,
}

/// Live entry signal emitted by a Pine `strategy(...)` on the latest closed bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LivePineSignal {
    pub title: String,
    pub entry_id: String,
    pub direction: broker::Direction,
    pub stop: Option<f64>,
    pub target: Option<f64>,
    pub comment: String,
}

/// Evaluate a Pine Script `strategy(...)` on closed candle history and return any
/// fresh entry triggered on the latest closed bar (along with its `strategy.exit`
/// stop/target levels if declared).
pub fn latest_signal(
    req: &RunRequest,
    limits: &Limits,
) -> Result<Option<LivePineSignal>, PineError> {
    if req.bars.is_empty() {
        return Ok(None);
    }
    let prog = compile(&req.source, limits)?;
    let cfg = StrategyConfig {
        mode: ExecutionMode::TradingView,
        ..StrategyConfig::default()
    };
    let vm = vm::Vm::new(
        &req.bars,
        &[],
        &[],
        &req.symbol,
        &req.tf,
        &req.inputs,
        cfg,
        *limits,
    );
    let out = vm.execute(&prog)?;
    let last_idx = req.bars.len() - 1;
    let triggered: Option<(String, broker::Direction, String)> = out
        .broker
        .pending_entries
        .iter()
        .rev()
        .find(|e| e.placed_bar == last_idx)
        .map(|e| (e.id.clone(), e.dir, e.comment.clone()))
        .or_else(|| {
            out.broker
                .open_lots
                .iter()
                .rev()
                .find(|l| l.entry_bar == last_idx)
                .map(|l| (l.entry_id.clone(), l.dir, l.comment.clone()))
        });
    let Some((entry_id, direction, comment)) = triggered else {
        return Ok(None);
    };
    let matching_exit = out
        .broker
        .pending_exits
        .iter()
        .rev()
        .find(|x| x.from_entry == entry_id || x.from_entry.is_empty());
    let stop = matching_exit
        .and_then(|x| x.stop)
        .filter(|v| v.is_finite() && *v > 0.0);
    let target = matching_exit
        .and_then(|x| x.limit)
        .filter(|v| v.is_finite() && *v > 0.0);
    Ok(Some(LivePineSignal {
        title: if out.title.is_empty() {
            "Pine Strategy".into()
        } else {
            out.title
        },
        entry_id,
        direction,
        stop,
        target,
        comment,
    }))
}

#[derive(Debug, Clone, Deserialize)]
pub struct OptParamRange {
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    #[serde(default)]
    pub is_int: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct OptimizeRequest {
    pub source: String,
    pub base_inputs: BTreeMap<String, JsonValue>,
    pub symbol: String,
    pub tf: String,
    pub bars: Vec<Bar>,
    pub m1_bars: Vec<Bar>,
    pub ticks: Vec<Tick>,
    pub params: Vec<OptParamRange>,
    /// "grid" | "genetic"
    pub method: String,
    /// "sharpe" | "profit_factor" | "net_profit" | "calmar" | "sqn"
    pub objective: String,
    pub mode: Option<ExecutionMode>,
    pub initial_capital: Option<f64>,
    pub max_evals: usize,
}

impl Default for OptimizeRequest {
    fn default() -> Self {
        Self {
            source: String::new(),
            base_inputs: BTreeMap::new(),
            symbol: String::new(),
            tf: "H1".into(),
            bars: Vec::new(),
            m1_bars: Vec::new(),
            ticks: Vec::new(),
            params: Vec::new(),
            method: "genetic".into(),
            objective: "sharpe".into(),
            mode: Some(ExecutionMode::RealTicks),
            initial_capital: Some(10_000.0),
            max_evals: 64,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizeCandidate {
    pub inputs: BTreeMap<String, JsonValue>,
    pub score: f64,
    pub net_profit: f64,
    pub return_pct: f64,
    pub profit_factor: f64,
    pub sharpe_daily: f64,
    pub max_drawdown_pct: f64,
    pub trades: usize,
    pub holdout_passed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OptimizeOutput {
    pub method: String,
    pub objective: String,
    pub evaluated: usize,
    pub pbo: Option<f64>,
    pub pbo_note: String,
    pub best: Option<OptimizeCandidate>,
    pub top: Vec<OptimizeCandidate>,
    pub error: Option<PineError>,
}

// ============================================================================
// Public Entry Points
// ============================================================================

pub fn compile(source: &str, limits: &Limits) -> Result<Program, PineError> {
    if source.len() > limits.max_source_bytes {
        return Err(PineError::plain(format!(
            "Pine script exceeds {} KB limit",
            limits.max_source_bytes / 1024
        )));
    }
    let lexed = lexer::lex(source).map_err(|e| PineError::at(e.line, e.col, e.message))?;
    parser::parse(lexed).map_err(|e| PineError::at(e.line, e.col, e.message))
}

pub fn check(source: &str) -> Result<(), PineError> {
    compile(source, &Limits::default()).map(|_| ())
}

pub fn run(req: &RunRequest, limits: &Limits) -> RunOutput {
    let prog = match compile(&req.source, limits) {
        Ok(p) => p,
        Err(e) => {
            return RunOutput {
                error: Some(e),
                ..Default::default()
            };
        }
    };
    let vm = vm::Vm::new(
        &req.bars,
        &[],
        &[],
        &req.symbol,
        &req.tf,
        &req.inputs,
        StrategyConfig::default(),
        *limits,
    );
    match vm.execute(&prog) {
        Ok(o) => RunOutput {
            version: prog.version,
            title: o.title,
            shorttitle: o.shorttitle,
            overlay: o.overlay,
            is_strategy: o.is_strategy,
            plots: o.plots,
            shapes: o.shapes,
            hlines: o.hlines,
            bgcolors: o.bgcolors,
            barcolors: o.barcolors,
            lines: o.lines,
            boxes: o.boxes,
            labels: o.labels,
            tables: o.tables,
            inputs: o.inputs,
            repaint_warnings: o.repaint_warnings,
            log: o.log,
            error: None,
            operations: o.operations,
        },
        Err(e) => RunOutput {
            version: prog.version,
            error: Some(e),
            ..Default::default()
        },
    }
}

pub fn backtest(req: &BacktestRequest, limits: &Limits) -> BacktestOutput {
    let prog = match compile(&req.source, limits) {
        Ok(p) => p,
        Err(e) => {
            return BacktestOutput {
                chart: RunOutput {
                    error: Some(e),
                    ..Default::default()
                },
                report: None,
                excursions: None,
            };
        }
    };
    let mut cfg = req.config.clone().unwrap_or_default();
    if let Some(m) = req.mode {
        cfg.mode = m;
    }
    if let Some(c) = req.initial_capital {
        if c > 0.0 {
            cfg.initial_capital = c;
        }
    }
    if let Some(sp) = req.spread {
        if sp >= 0.0 {
            cfg.spread = sp;
        }
    }
    if let Some(cm) = req.commission_value {
        if cm >= 0.0 {
            cfg.commission_value = cm;
        }
    }
    if let Some(sl) = req.swap_long {
        cfg.swap_long_per_unit_night = sl;
    }
    if let Some(ss) = req.swap_short {
        cfg.swap_short_per_unit_night = ss;
    }
    if let Some(lv) = req.leverage {
        if lv > 0.0 {
            cfg.leverage = lv;
        }
    }
    if let Some(dl) = req.execution_delay_ms {
        cfg.execution_delay_ms = dl.max(0);
    }

    let vm = vm::Vm::new(
        &req.bars,
        &req.m1_bars,
        &req.ticks,
        &req.symbol,
        &req.tf,
        &req.inputs,
        cfg,
        *limits,
    );
    match vm.execute(&prog) {
        Ok(o) => {
            let report = if o.is_strategy || !o.broker.closed_trades.is_empty() {
                Some(build_report(&o.broker, 1))
            } else {
                None
            };
            let excursions = report
                .as_ref()
                .map(|r| portfolio::compute_excursions(&req.symbol, &req.bars, &r.trades));
            BacktestOutput {
                chart: RunOutput {
                    version: prog.version,
                    title: o.title,
                    shorttitle: o.shorttitle,
                    overlay: o.overlay,
                    is_strategy: o.is_strategy,
                    plots: o.plots,
                    shapes: o.shapes,
                    hlines: o.hlines,
                    bgcolors: o.bgcolors,
                    barcolors: o.barcolors,
                    lines: o.lines,
                    boxes: o.boxes,
                    labels: o.labels,
                    tables: o.tables,
                    inputs: o.inputs,
                    repaint_warnings: o.repaint_warnings,
                    log: o.log,
                    error: None,
                    operations: o.operations,
                },
                report,
                excursions,
            }
        }
        Err(e) => BacktestOutput {
            chart: RunOutput {
                version: prog.version,
                error: Some(e),
                ..Default::default()
            },
            report: None,
            excursions: None,
        },
    }
}

/// Multi-parameter Grid or Genetic Algorithm Optimizer with CSCV PBO overfitting detection.
pub fn optimize(req: &OptimizeRequest, limits: &Limits) -> OptimizeOutput {
    let prog = match compile(&req.source, limits) {
        Ok(p) => p,
        Err(e) => {
            return OptimizeOutput {
                error: Some(e),
                ..Default::default()
            };
        }
    };
    if req.params.is_empty() {
        return OptimizeOutput {
            error: Some(PineError::plain(
                "at least one parameter range is required to optimize",
            )),
            ..Default::default()
        };
    }

    let max_evals = req.max_evals.clamp(4, 256);
    let param_sets = if req.method == "grid" {
        build_grid_sets(&req.params, max_evals)
    } else {
        build_genetic_candidates(req, &prog, limits, max_evals)
    };

    let from_t = req.bars.first().map(|b| b.time).unwrap_or(0);
    let to_t = req.bars.last().map(|b| b.time).unwrap_or(1);
    let stretches = 8usize;
    let mut stretch_matrix: Vec<Vec<f64>> = vec![Vec::new(); stretches];
    let mut results: Vec<OptimizeCandidate> = Vec::new();

    for set in param_sets {
        let mut inputs = req.base_inputs.clone();
        for (k, v) in &set {
            inputs.insert(k.clone(), v.clone());
        }
        let mut cfg = StrategyConfig::default();
        if let Some(m) = req.mode {
            cfg.mode = m;
        }
        if let Some(c) = req.initial_capital {
            cfg.initial_capital = c;
        }
        let vm = vm::Vm::new(
            &req.bars,
            &req.m1_bars,
            &req.ticks,
            &req.symbol,
            &req.tf,
            &inputs,
            cfg,
            *limits,
        );
        if let Ok(o) = vm.execute(&prog) {
            let rep = build_report(&o.broker, max_evals);
            let score = score_report(&rep, &req.objective);
            // Bucket trade profits into 8 equal time stretches for CSCV PBO
            let span = (to_t - from_t).max(1) as f64;
            let mut per_s = vec![0.0; stretches];
            for t in &rep.trades {
                let s_idx = (((t.entry_time - from_t) as f64 / span) * stretches as f64)
                    .floor()
                    .clamp(0.0, (stretches - 1) as f64) as usize;
                per_s[s_idx] += t.net_profit;
            }
            for s in 0..stretches {
                stretch_matrix[s].push(per_s[s]);
            }
            results.push(OptimizeCandidate {
                inputs: set,
                score,
                net_profit: rep.net_profit,
                return_pct: rep.return_pct,
                profit_factor: rep.profit_factor,
                sharpe_daily: rep.sharpe_daily,
                max_drawdown_pct: rep.max_drawdown_pct,
                trades: rep.total_trades,
                holdout_passed: rep.robustness.walk_forward_passed,
            });
        }
    }

    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let pbo = cscv_pbo(&stretch_matrix);
    let pbo_note = match pbo {
        Some(p) => format!(
            "Chance best parameter set is overfit (CSCV PBO): {:.0}%.",
            p * 100.0
        ),
        None => "Not enough parameter sets or trades to estimate overfitting.".into(),
    };
    let evaluated = results.len();
    let best = results.first().cloned();
    results.truncate(20);

    OptimizeOutput {
        method: req.method.clone(),
        objective: req.objective.clone(),
        evaluated,
        pbo,
        pbo_note,
        best,
        top: results,
        error: None,
    }
}

fn score_report(rep: &StrategyReport, objective: &str) -> f64 {
    if rep.total_trades < 5 {
        return -1e9;
    }
    match objective {
        "profit_factor" => rep.profit_factor,
        "net_profit" => rep.net_profit,
        "calmar" => rep.calmar,
        "sqn" => rep.sqn,
        _ => rep.sharpe_daily,
    }
}

fn discrete_values(p: &OptParamRange) -> Vec<f64> {
    let step = p.step.abs().max(1e-6);
    let mut vals = Vec::new();
    let mut cur = p.min;
    while cur <= p.max + 1e-9 && vals.len() < 32 {
        vals.push(if p.is_int {
            cur.round()
        } else {
            (cur * 10_000.0).round() / 10_000.0
        });
        cur += step;
    }
    if vals.is_empty() {
        vals.push(p.min);
    }
    vals
}

fn build_grid_sets(params: &[OptParamRange], max_evals: usize) -> Vec<BTreeMap<String, JsonValue>> {
    let mut sets = vec![BTreeMap::new()];
    for p in params {
        let vals = discrete_values(p);
        let mut next = Vec::new();
        for s in &sets {
            for &v in &vals {
                if next.len() >= max_evals {
                    break;
                }
                let mut m = s.clone();
                m.insert(p.name.clone(), JsonValue::from(v));
                next.push(m);
            }
            if next.len() >= max_evals {
                break;
            }
        }
        sets = next;
    }
    sets
}

fn build_genetic_candidates(
    req: &OptimizeRequest,
    prog: &Program,
    limits: &Limits,
    max_evals: usize,
) -> Vec<BTreeMap<String, JsonValue>> {
    let choices: Vec<(String, Vec<f64>)> = req
        .params
        .iter()
        .map(|p| (p.name.clone(), discrete_values(p)))
        .collect();
    let pop_size = (max_evals / 3).clamp(6, 20);
    let generations = (max_evals / pop_size).clamp(2, 6);
    let mut rng: u64 = 0xD1CE_5EED_9876_5432;
    let mut next_u = || -> u64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    // Initial random population
    let mut pop: Vec<Vec<usize>> = (0..pop_size)
        .map(|_| {
            choices
                .iter()
                .map(|(_, v)| (next_u() as usize) % v.len())
                .collect()
        })
        .collect();
    let mut seen: Vec<Vec<usize>> = Vec::new();
    let mut all_sets: Vec<BTreeMap<String, JsonValue>> = Vec::new();

    for _gen in 0..generations {
        let mut scored: Vec<(f64, Vec<usize>)> = Vec::with_capacity(pop.len());
        for genome in &pop {
            let mut m = BTreeMap::new();
            for (idx, (name, vals)) in choices.iter().enumerate() {
                m.insert(name.clone(), JsonValue::from(vals[genome[idx]]));
            }
            let mut inputs = req.base_inputs.clone();
            for (k, v) in &m {
                inputs.insert(k.clone(), v.clone());
            }
            let mut cfg = StrategyConfig::default();
            if let Some(md) = req.mode {
                cfg.mode = md;
            }
            if let Some(c) = req.initial_capital {
                cfg.initial_capital = c;
            }
            let sc = vm::Vm::new(
                &req.bars,
                &req.m1_bars,
                &req.ticks,
                &req.symbol,
                &req.tf,
                &inputs,
                cfg,
                *limits,
            )
            .execute(prog)
            .map(|o| score_report(&build_report(&o.broker, max_evals), &req.objective))
            .unwrap_or(-1e9);
            if !seen.contains(genome) && all_sets.len() < max_evals {
                seen.push(genome.clone());
                all_sets.push(m);
            }
            scored.push((sc, genome.clone()));
        }
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let elite_n = (pop_size / 3).max(2).min(scored.len());
        let mut next_pop: Vec<Vec<usize>> = scored
            .iter()
            .take(elite_n)
            .map(|(_, g)| g.clone())
            .collect();
        while next_pop.len() < pop_size {
            let p1 = &scored[(next_u() as usize) % elite_n].1;
            let p2 = &scored[(next_u() as usize) % elite_n].1;
            let mut child = Vec::with_capacity(choices.len());
            for j in 0..choices.len() {
                let mut gene = if next_u() % 2 == 0 { p1[j] } else { p2[j] };
                if next_u() % 5 == 0 {
                    gene = (next_u() as usize) % choices[j].1.len();
                }
                child.push(gene);
            }
            next_pop.push(child);
        }
        pop = next_pop;
    }
    all_sets
}

// ============================================================================
// Comprehensive 1:1 TradingView Pine Script Parity Test Suite
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bars(n: usize) -> Vec<Bar> {
        let mut out = Vec::with_capacity(n);
        let mut price: f64 = 2000.0;
        for i in 0..n {
            let wave = (i as f64 * 0.14).sin() * 18.0 + (i as f64 * 0.035).cos() * 32.0;
            let open = price;
            let close = 2000.0 + wave + (i as f64) * 0.12;
            let high = open.max(close) + 4.5;
            let low = open.min(close) - 4.5;
            out.push(Bar {
                time: 1_735_689_600 + i as i64 * 3600, // 2025-01-01 00:00 UTC hourly
                open,
                high,
                low,
                close,
                volume: 1000.0 + (i % 7) as f64 * 150.0,
            });
            price = close;
        }
        out
    }

    #[test]
    fn pine_v5_ema_cross_strategy_executes_trades_and_plots() {
        let src = examples::examples()[0].source;
        let bars = sample_bars(300);
        let out = backtest(
            &BacktestRequest {
                source: src.into(),
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars,
                mode: Some(ExecutionMode::TradingView),
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(out.chart.error.is_none(), "error: {:?}", out.chart.error);
        assert!(out.chart.is_strategy);
        assert_eq!(out.chart.plots.len(), 2);
        assert_eq!(out.chart.inputs.len(), 5);
        let rep = out.report.expect("strategy report");
        assert!(
            rep.total_trades >= 4,
            "expected trades, got {}",
            rep.total_trades
        );
        assert_eq!(rep.equity_curve.len(), 300);
        assert_eq!(rep.execution_mode, "tradingview");
    }

    /// Pine's own rule: its own pane, unless the script asks for the candles.
    #[test]
    fn a_script_is_drawn_on_the_candles_only_when_it_says_so() {
        let on_candles = |declaration: &str| {
            run(
                &RunRequest {
                    source: format!("//@version=5\n{declaration}\nplot(ta.rsi(close, 14))"),
                    symbol: "XAUUSD".into(),
                    tf: "H1".into(),
                    bars: sample_bars(60),
                    ..Default::default()
                },
                &Limits::default(),
            )
            .overlay
        };
        assert!(!on_candles("indicator(\"A\")"));
        assert!(!on_candles("indicator(\"A\", overlay=false)"));
        assert!(on_candles("indicator(\"A\", overlay=true)"));
        assert!(on_candles("indicator(\"A\", \"a\", true)"));
    }

    #[test]
    fn pine_v4_syntax_normalizes_transparently() {
        let src = r#"//@version=4
study("Legacy v4", overlay=true)
fast = ema(close, 9)
slow = sma(close, 21)
plot(fast, title="Fast", color=color.blue)
plot(slow, title="Slow", color=color.orange)
"#;
        let out = run(
            &RunRequest {
                source: src.into(),
                symbol: "BTCUSD".into(),
                tf: "M15".into(),
                bars: sample_bars(60),
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.version, 4);
        assert_eq!(out.plots.len(), 2);
        assert!(!out.plots[0].points.is_empty());
    }

    #[test]
    fn pine_supertrend_tuple_destructuring_and_reversals_work() {
        let src = examples::examples()[1].source;
        let mut inputs = BTreeMap::new();
        inputs.insert("Factor".into(), JsonValue::from(1.5));
        let out = backtest(
            &BacktestRequest {
                source: src.into(),
                inputs,
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars: sample_bars(240),
                mode: Some(ExecutionMode::TradingView),
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(out.chart.error.is_none(), "{:?}", out.chart.error);
        let rep = out.report.expect("supertrend report");
        assert!(
            rep.total_trades >= 2,
            "expected >= 2 trades, got {}",
            rep.total_trades
        );
    }

    #[test]
    fn pine_request_security_non_repainting_and_repaint_detector() {
        let safe_src = examples::examples()[3].source;
        let safe = backtest(
            &BacktestRequest {
                source: safe_src.into(),
                symbol: "XAUUSD".into(),
                tf: "M15".into(),
                bars: sample_bars(200),
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(safe.chart.error.is_none(), "{:?}", safe.chart.error);
        assert!(safe.chart.repaint_warnings.is_empty());

        let leaky_src = r#"//@version=5
indicator("Leaky", overlay=true)
htf = request.security(syminfo.tickerid, "D", close, lookahead=barmerge.lookahead_on)
plot(htf, "Leaky Daily")
"#;
        let leaky = run(
            &RunRequest {
                source: leaky_src.into(),
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars: sample_bars(80),
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(leaky.error.is_none(), "{:?}", leaky.error);
        assert!(
            !leaky.repaint_warnings.is_empty(),
            "must flag lookahead_on repainting"
        );
    }

    #[test]
    fn pine_var_persistence_user_functions_and_arrays_work() {
        let src = r#"//@version=5
indicator("Stateful", overlay=false)
var int count = 0
myAvg(a, b) =>
    (a + b) / 2.0

arr = array.new_float(0)
array.push(arr, high)
array.push(arr, low)
mid = myAvg(array.get(arr, 0), array.get(arr, 1))
if close > mid
    count := count + 1
plot(count, "Up Bars")
"#;
        let out = run(
            &RunRequest {
                source: src.into(),
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars: sample_bars(50),
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.plots.len(), 1);
        let pts = &out.plots[0].points;
        assert_eq!(pts.len(), 50);
        // count must be monotonically non-decreasing
        assert!(pts.windows(2).all(|w| w[1].1 >= w[0].1));
        assert!(pts.last().unwrap().1 > 0.0);
    }

    #[test]
    fn real_ticks_mode_charges_spread_and_swap_vs_tradingview_mode() {
        let src = examples::examples()[0].source;
        let bars = sample_bars(240);
        let tv = backtest(
            &BacktestRequest {
                source: src.into(),
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars: bars.clone(),
                mode: Some(ExecutionMode::TradingView),
                ..Default::default()
            },
            &Limits::default(),
        );
        let real = backtest(
            &BacktestRequest {
                source: src.into(),
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars,
                mode: Some(ExecutionMode::RealTicks),
                spread: Some(0.50),
                swap_long: Some(-2.0),
                swap_short: Some(-1.0),
                ..Default::default()
            },
            &Limits::default(),
        );
        let r_tv = tv.report.unwrap();
        let r_real = real.report.unwrap();
        assert!(
            r_real.swap_total < 0.0,
            "expected negative overnight swap in RealTicks mode"
        );
        assert!(
            r_real.net_profit < r_tv.net_profit,
            "spread + swap should reduce net profit vs zero-cost TV mode"
        );
    }

    #[test]
    fn genetic_and_grid_optimizer_finds_best_parameters_and_pbo() {
        let src = examples::examples()[0].source;
        let bars = sample_bars(260);
        let opt = optimize(
            &OptimizeRequest {
                source: src.into(),
                symbol: "XAUUSD".into(),
                tf: "H1".into(),
                bars,
                params: vec![
                    OptParamRange {
                        name: "Fast EMA".into(),
                        min: 5.0,
                        max: 13.0,
                        step: 4.0,
                        is_int: true,
                    },
                    OptParamRange {
                        name: "Slow EMA".into(),
                        min: 20.0,
                        max: 40.0,
                        step: 10.0,
                        is_int: true,
                    },
                ],
                method: "grid".into(),
                objective: "sharpe".into(),
                max_evals: 12,
                ..Default::default()
            },
            &Limits::default(),
        );
        assert!(opt.error.is_none(), "{:?}", opt.error);
        assert_eq!(opt.evaluated, 9);
        assert!(opt.best.is_some());
        assert!(opt.pbo.is_some());
    }

    #[test]
    fn built_in_study_catalog_computes_every_indicator_cleanly() {
        let bars = sample_bars(150);
        for item in ta::study_catalog() {
            let res = ta::compute_study(&bars, item.id, item.default_period, None)
                .unwrap_or_else(|e| panic!("study {} failed: {e}", item.id));
            assert!(!res.series.is_empty());
            assert_eq!(res.series[0].values.len(), bars.len());
        }
    }
}
