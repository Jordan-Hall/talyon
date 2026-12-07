//! B7: "Try a range of settings". Two settings of a strategy, each over a
//! few values, every pair replayed on the same candles, shown as a grid. The
//! grid comes with how far its best cell can be trusted: the deflated Sharpe
//! with every cell counted as a try, and the chance of overfitting (CSCV,
//! [`super::backtest_robust::pbo`]) in plain words.

use super::backtest_robust::{pbo, pbo_words, r_by_stretch};
use super::strategy::{Backtest, BacktestTrade, Entry, StopMode, Strategy};
use crate::research::selection;
use serde::{Deserialize, Serialize};

/// Most values on one side of the grid.
pub const MAX_VALUES: usize = 6;
/// The stretches of time the chance of overfitting is judged over.
pub const STRETCHES: usize = 8;
/// Fewest trades the best cell needs before the chance of overfitting is told.
pub const MIN_PBO_TRADES: usize = 16;

/// A setting the grid can vary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SweepAxis {
    /// `stop_atr`, `target_r`, `cooldown`, `fast` or `slow`.
    pub key: String,
    pub values: Vec<f64>,
}

/// A setting on offer for this strategy, with its suggested values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisChoice {
    pub key: String,
    /// "Stop (× ATR)".
    pub label: String,
    pub values: Vec<f64>,
}

/// The settings the grid can vary for `st`, each with suggested values
/// around its own.
pub fn choices(st: &Strategy) -> Vec<AxisChoice> {
    let mut out = vec![
        AxisChoice {
            key: "stop_atr".into(),
            label: "Stop (× ATR)".into(),
            values: vec![1.0, 1.5, 2.0, 2.5, 3.0],
        },
        AxisChoice {
            key: "target_r".into(),
            label: "Target (R)".into(),
            values: vec![1.0, 1.5, 2.0, 2.5, 3.0],
        },
        AxisChoice {
            key: "cooldown".into(),
            label: "Candles to wait after a trade".into(),
            values: vec![0.0, 2.0, 4.0, 8.0, 16.0],
        },
    ];
    if matches!(st.entry, Entry::MaCross { .. }) {
        out.push(AxisChoice {
            key: "fast".into(),
            label: "Fast average".into(),
            values: vec![5.0, 9.0, 12.0, 20.0, 30.0],
        });
        out.push(AxisChoice {
            key: "slow".into(),
            label: "Slow average".into(),
            values: vec![21.0, 50.0, 100.0, 150.0, 200.0],
        });
    }
    out
}

fn label_of(key: &str) -> &'static str {
    match key {
        "stop_atr" => "Stop (× ATR)",
        "target_r" => "Target (R)",
        "cooldown" => "Candles to wait after a trade",
        "fast" => "Fast average",
        "slow" => "Slow average",
        _ => "",
    }
}

/// `st` with one setting set, or why it cannot take it.
pub fn apply(st: &Strategy, key: &str, v: f64) -> Result<Strategy, String> {
    let mut s = st.clone();
    match key {
        "stop_atr" => s.stop = StopMode::Atr { multiple: v },
        "target_r" => {
            s.target = None;
            s.tp_r = v;
        }
        "cooldown" => s.cooldown_bars = v.max(0.0).round() as u32,
        "fast" | "slow" => match &mut s.entry {
            Entry::MaCross { fast, slow, .. } => {
                let n = v.max(1.0).round() as u32;
                if key == "fast" { *fast = n } else { *slow = n }
            }
            _ => return Err("This strategy has no moving averages.".into()),
        },
        _ => return Err(format!("{key} is not a setting the grid can try.")),
    }
    s.evidence = None;
    s.validate_plan()?;
    Ok(s)
}

/// Checks the two sides of a grid before anything is replayed.
pub fn check_axes(x: &SweepAxis, y: &SweepAxis) -> Result<(), String> {
    if x.key == y.key {
        return Err("Choose two different settings.".into());
    }
    for a in [x, y] {
        if label_of(&a.key).is_empty() {
            return Err(format!("{} is not a setting the grid can try.", a.key));
        }
        if a.values.is_empty() || a.values.len() > MAX_VALUES {
            return Err(format!("Give 1 to {MAX_VALUES} values for each setting."));
        }
        if a.values.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("Values must be zero or more.".into());
        }
    }
    Ok(())
}

/// The grid's strategies, row by row (`y` down, `x` across): each cell's
/// strategy, or why that pair cannot be tried.
pub fn cells(st: &Strategy, x: &SweepAxis, y: &SweepAxis) -> Vec<Result<Strategy, String>> {
    let mut out = Vec::new();
    for yv in &y.values {
        for xv in &x.values {
            out.push(
                apply(st, &y.key, *yv)
                    .and_then(|s| apply(&s, &x.key, *xv))
                    .map(|mut s| {
                        s.id = format!("{}-sweep", st.id);
                        s
                    }),
            );
        }
    }
    out
}

/// One cell of the grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SweepCell {
    pub x: f64,
    pub y: f64,
    /// Why this pair could not be tried (then the numbers are zero).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid: Option<String>,
    pub trades: usize,
    pub total_r: f64,
    pub profit_factor: f64,
    pub win_rate: f64,
    pub max_drawdown_r: f64,
    /// Average R per trade over its spread (per trade, not yearly).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sharpe: Option<f64>,
}

/// The grid and how far its best cell can be trusted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Sweep {
    pub x: SweepAxis,
    pub x_label: String,
    pub y: SweepAxis,
    pub y_label: String,
    /// Row by row: `cells[row * x.values.len() + col]`.
    pub cells: Vec<SweepCell>,
    /// The cell with the most R (ties: the first).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<usize>,
    /// The chance of overfitting, 0 to 1, when there were enough trades.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pbo: Option<f64>,
    /// The best cell's deflated Sharpe, every tried cell counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deflated_sharpe: Option<f64>,
    pub symbol: String,
    pub timeframe: String,
    pub from: i64,
    pub to: i64,
    pub data_quality: String,
    pub words: Vec<String>,
}

fn pct(v: f64) -> String {
    format!("{:.0}%", (v * 100.0).clamp(0.0, 100.0))
}

fn closed(t: &[BacktestTrade]) -> Vec<f64> {
    t.iter()
        .filter(|t| t.outcome != "open")
        .map(|t| t.r)
        .collect()
}

/// The grid from each cell's strategy check (`cells`) and the replays of
/// the valid ones, in the same order.
pub fn summarise(
    x: SweepAxis,
    y: SweepAxis,
    tried: &[Result<Strategy, String>],
    mut results: std::vec::IntoIter<Backtest>,
) -> Sweep {
    let mut grid = Sweep {
        x_label: label_of(&x.key).into(),
        y_label: label_of(&y.key).into(),
        ..Default::default()
    };
    let mut runs: Vec<(usize, Backtest)> = Vec::new();
    for (i, t) in tried.iter().enumerate() {
        let (row, col) = (i / x.values.len().max(1), i % x.values.len().max(1));
        let mut cell = SweepCell {
            x: x.values[col],
            y: y.values[row],
            ..Default::default()
        };
        match t {
            Err(why) => cell.invalid = Some(why.clone()),
            Ok(_) => {
                if let Some(b) = results.next() {
                    cell.trades = b.trades;
                    cell.total_r = b.total_r;
                    cell.profit_factor = if b.gross_loss_r > 0.0 {
                        b.gross_win_r / b.gross_loss_r
                    } else {
                        0.0
                    };
                    cell.win_rate = if b.trades > 0 {
                        b.wins as f64 / b.trades as f64
                    } else {
                        0.0
                    };
                    cell.max_drawdown_r = b.max_drawdown_r;
                    cell.sharpe = selection::track_record(&closed(&b.sample)).map(|r| r.sharpe);
                    runs.push((i, b));
                }
            }
        }
        grid.cells.push(cell);
    }
    if let Some((_, b)) = runs.first() {
        grid.symbol = b.symbol.clone();
        grid.timeframe = b.timeframe.clone();
        grid.from = b.from;
        grid.to = b.to;
        grid.data_quality = b.data_quality.clone();
    }
    grid.best = runs.iter().fold(None::<usize>, |best, (i, _)| match best {
        Some(b) if grid.cells[b].total_r >= grid.cells[*i].total_r => Some(b),
        _ => Some(*i),
    });
    let sharpes: Vec<f64> = grid.cells.iter().filter_map(|c| c.sharpe).collect();
    let trials = runs.len().max(1);
    let spread = if sharpes.len() > 1 {
        let m = sharpes.iter().sum::<f64>() / sharpes.len() as f64;
        (sharpes.iter().map(|s| (s - m).powi(2)).sum::<f64>() / (sharpes.len() - 1) as f64).sqrt()
    } else {
        0.0
    };
    if let Some(b) = grid.best.and_then(|b| runs.iter().find(|(i, _)| *i == b)) {
        grid.deflated_sharpe = selection::track_record(&closed(&b.1.sample))
            .and_then(|r| selection::deflated_sharpe(&r, trials, spread));
        if b.1.trades >= MIN_PBO_TRADES && runs.len() >= 2 {
            let lists: Vec<&[BacktestTrade]> =
                runs.iter().map(|(_, r)| r.sample.as_slice()).collect();
            grid.pbo = pbo(&r_by_stretch(&lists, grid.from, grid.to, STRETCHES));
        }
        let c = &grid.cells[b.0];
        grid.words.push(format!(
            "Best: {} {} and {} {}, {:+.1}R over {} trades.",
            grid.y_label,
            trim(c.y),
            grid.x_label,
            trim(c.x),
            c.total_r,
            c.trades
        ));
    } else {
        grid.words
            .push("No pair of settings could be tried.".into());
    }
    grid.words.push(pbo_words(grid.pbo));
    if let Some(p) = grid.deflated_sharpe {
        grid.words.push(format!(
            "Chance the best cell's edge is real, allowing for the {trials} tried: {}.",
            pct(p)
        ));
    }
    let profitable = grid
        .cells
        .iter()
        .filter(|c| c.invalid.is_none() && c.total_r > 0.0)
        .count();
    grid.words
        .push(format!("{profitable} of {trials} pairs made money."));
    grid.x = x;
    grid.y = y;
    grid
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::structure::{StructureEvent, StructureKind};
    use crate::markup::{Bias, Markup};
    use crate::model::{Bar, SymbolSpec};
    use crate::rules::strategy::{BacktestOptions, Session, backtest_with};

    fn st() -> Strategy {
        Strategy {
            id: "bos".into(),
            enabled: true,
            risk_pct: 1.0,
            tp_r: 1.0,
            max_positions: 1,
            with_bias_only: false,
            cooldown_bars: 0,
            stop: StopMode::Atr { multiple: 1.0 },
            session: Session {
                start_minute: 0,
                end_minute: 0,
                days: [true; 7],
                uk_hours: None,
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_grid_on_fixed_candles_tries_every_pair_and_reports_its_trust() {
        // 400 hourly gold candles on a fixed zig-zag with a slow climb.
        let bars: Vec<Bar> = (0..400)
            .map(|i| {
                let wave = [0.0, 4.0, 9.0, 5.0, 1.0, -4.0, -8.0, -3.0, 2.0, 6.0];
                let c = 2000.0 + wave[i % 10] + i as f64 * 0.05;
                let o = 2000.0 + wave[(i + 9) % 10] + i as f64 * 0.05;
                Bar {
                    time: 1_768_176_000 + i as i64 * 3600,
                    open: o,
                    high: o.max(c) + 1.5,
                    low: o.min(c) - 1.5,
                    close: c,
                    volume: 1.0,
                }
            })
            .collect();
        let markup_at = |w: &[Bar]| {
            let i = w.len() - 1;
            Markup {
                symbol: "XAUUSD".into(),
                timeframe: "H1".into(),
                atr: 4.0,
                swings: vec![],
                trend_lines: vec![],
                levels: vec![],
                gaps: vec![],
                structure: vec![StructureEvent {
                    index: i,
                    time: w[i].time,
                    price: w[i].low,
                    bullish: w[i].close >= w[i].open,
                    kind: StructureKind::Bos,
                }],
                fib: None,
                sessions: vec![],
                periods: vec![],
                bias: Bias {
                    direction: "ranging".into(),
                    strength: 0.5,
                    summary: String::new(),
                },
            }
        };
        let x = SweepAxis {
            key: "target_r".into(),
            values: vec![1.0, 2.0, 3.0],
        };
        let y = SweepAxis {
            key: "stop_atr".into(),
            values: vec![1.0, 2.0],
        };
        check_axes(&x, &y).unwrap();
        let tried = cells(&st(), &x, &y);
        assert_eq!(tried.len(), 6);
        let opts = BacktestOptions {
            max_trades: usize::MAX,
            ..Default::default()
        };
        let results: Vec<Backtest> = tried
            .iter()
            .filter_map(|t| t.as_ref().ok())
            .map(|s| {
                backtest_with(
                    s,
                    "XAUUSD",
                    "H1",
                    &bars,
                    &SymbolSpec::xauusd(),
                    markup_at,
                    0,
                    1,
                    &opts,
                )
            })
            .collect();
        // Each cell is the strategy with exactly that pair set.
        let one = tried[4].as_ref().unwrap();
        assert_eq!(
            (one.stop.clone(), one.tp_r),
            (StopMode::Atr { multiple: 2.0 }, 2.0)
        );
        let expect: Vec<(f64, usize)> = results.iter().map(|b| (b.total_r, b.trades)).collect();
        let g = summarise(x, y, &tried, results.into_iter());
        assert_eq!(g.cells.len(), 6);
        assert_eq!(
            g.cells
                .iter()
                .map(|c| (c.total_r, c.trades))
                .collect::<Vec<_>>(),
            expect
        );
        assert_eq!(
            (g.cells[4].y, g.cells[4].x),
            (2.0, 2.0),
            "row by row: stop down, target across"
        );
        let best = g.best.unwrap();
        assert!(g.cells.iter().all(|c| c.total_r <= g.cells[best].total_r));
        assert!(
            g.cells[best].trades >= MIN_PBO_TRADES,
            "the fixture trades enough"
        );
        let p = g.pbo.expect("enough trades to judge");
        assert!((0.0..=1.0).contains(&p));
        assert!(
            g.words
                .iter()
                .any(|w| w.starts_with("Chance this result is luck: "))
        );
        assert!(g.deflated_sharpe.is_some());
    }

    #[test]
    fn a_bad_grid_is_refused_in_words() {
        let a = SweepAxis {
            key: "stop_atr".into(),
            values: vec![1.0],
        };
        assert!(check_axes(&a, &a).is_err());
        assert!(
            check_axes(
                &a,
                &SweepAxis {
                    key: "colour".into(),
                    values: vec![1.0]
                }
            )
            .is_err()
        );
        assert!(
            check_axes(
                &a,
                &SweepAxis {
                    key: "target_r".into(),
                    values: vec![1.0; 7]
                }
            )
            .is_err()
        );
        // Averages on a strategy without them: every cell says why.
        let tried = cells(
            &st(),
            &a,
            &SweepAxis {
                key: "fast".into(),
                values: vec![5.0],
            },
        );
        assert!(
            tried[0]
                .as_ref()
                .unwrap_err()
                .contains("no moving averages")
        );
        let g = summarise(
            a,
            SweepAxis {
                key: "fast".into(),
                values: vec![5.0],
            },
            &tried,
            Vec::new().into_iter(),
        );
        assert!(g.best.is_none() && g.cells[0].invalid.is_some());
    }
}
