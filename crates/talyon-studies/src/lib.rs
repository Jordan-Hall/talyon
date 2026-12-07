//! Pure deterministic chart studies, volume profiles (VPVR/FRVP), TPO market
//! profile, CVD, and sub-minute/Renko/Range bar builders.
//!
//! Zero async, zero IO, zero OS dependencies: runs identically in `gd-core`
//! (Android JNI + Desktop), `gd-hub`, and browser WASM.

pub mod bars;
pub mod catalogue;
pub mod formula;
pub mod levels;
pub mod momentum;
pub mod profile;
pub mod swings;
pub mod trend;
pub mod volatility;
pub mod volume;

use serde::{Deserialize, Serialize};

pub const MAX_BARS: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// Unix timestamp in seconds.
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    #[serde(default)]
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StudySpec {
    Ema {
        period: usize,
    },
    Sma {
        period: usize,
    },
    Wma {
        period: usize,
    },
    Hma {
        period: usize,
    },
    #[serde(alias = "supertrend")]
    SuperTrend {
        period: usize,
        multiplier: f64,
    },
    Ichimoku {
        tenkan: usize,
        kijun: usize,
        senkou_b: usize,
    },
    ParabolicSar {
        step: f64,
        max_step: f64,
    },
    Bollinger {
        period: usize,
        stddev: f64,
    },
    Atr {
        period: usize,
    },
    Keltner {
        period: usize,
        multiplier: f64,
    },
    Donchian {
        period: usize,
    },
    Squeeze {
        bb_period: usize,
        bb_mult: f64,
        kc_period: usize,
        kc_mult: f64,
    },
    Rsi {
        period: usize,
    },
    #[serde(alias = "stoch")]
    Stochastic {
        #[serde(alias = "k")]
        k_period: usize,
        #[serde(alias = "d")]
        d_period: usize,
        smooth: usize,
    },
    StochRsi {
        rsi_period: usize,
        stoch_period: usize,
        k_smooth: usize,
        d_smooth: usize,
    },
    Macd {
        fast: usize,
        slow: usize,
        signal: usize,
    },
    Adx {
        period: usize,
    },
    Cci {
        period: usize,
    },
    WilliamsR {
        period: usize,
    },
    SessionVwap {
        weekly: bool,
        band_mult: f64,
    },
    AnchoredVwap {
        anchor_time: i64,
    },
    Pivots {
        #[serde(alias = "style")]
        mode: levels::PivotMode,
        #[serde(default)]
        weekly: bool,
    },
    Killzones,
    Cvd,
    Chandelier {
        period: usize,
        multiplier: f64,
    },
    Regression {
        period: usize,
        deviations: f64,
    },
    Awesome,
    Accelerator,
    Obv,
    Mfi {
        period: usize,
    },
    Cmf {
        period: usize,
    },
    RsiDivergence {
        period: usize,
        width: usize,
    },
    SwingRange {
        width: usize,
    },
    Sweeps {
        width: usize,
    },
    EqualLevels {
        width: usize,
        tolerance: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyLine {
    pub name: String,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyOutput {
    pub id: String,
    pub pane: &'static str,
    pub lines: Vec<StudyLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<levels::SessionBox>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<bool>,
}

pub fn finite_opt(v: &[f64]) -> Vec<Option<f64>> {
    v.iter().map(|x| x.is_finite().then_some(*x)).collect()
}

pub fn validate_bars(bars: &[Bar]) -> Result<(), &'static str> {
    if bars.len() > MAX_BARS {
        return Err("too many bars (max 100000)");
    }
    if bars.iter().any(|b| {
        !b.open.is_finite()
            || !b.high.is_finite()
            || !b.low.is_finite()
            || !b.close.is_finite()
            || !b.volume.is_finite()
            || b.high < b.low
    }) {
        return Err("non-finite or inverted bar values");
    }
    Ok(())
}

/// Compute a batch of chart studies over `bars` in a single deterministic pass.
pub fn compute_bundle(bars: &[Bar], specs: &[StudySpec]) -> Result<Vec<StudyOutput>, &'static str> {
    validate_bars(bars)?;
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let mut out = Vec::with_capacity(specs.len());
    for spec in specs {
        let item = match spec {
            StudySpec::Ema { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("ema:{period}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "ema".into(),
                        values: finite_opt(&trend::ema(&closes, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Sma { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("sma:{period}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "sma".into(),
                        values: finite_opt(&trend::sma(&closes, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Wma { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("wma:{period}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "wma".into(),
                        values: finite_opt(&trend::wma(&closes, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Hma { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("hma:{period}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "hma".into(),
                        values: finite_opt(&trend::hma(&closes, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::SuperTrend { period, multiplier } => {
                check_period(*period)?;
                let st = trend::supertrend(bars, *period, *multiplier);
                StudyOutput {
                    id: format!("supertrend:{period}:{multiplier}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "line".into(),
                        values: finite_opt(&st.line),
                    }],
                    boxes: vec![],
                    flags: st.bullish,
                }
            }
            StudySpec::Ichimoku {
                tenkan,
                kijun,
                senkou_b,
            } => {
                check_period(*tenkan)?;
                check_period(*kijun)?;
                check_period(*senkou_b)?;
                let ic = trend::ichimoku(bars, *tenkan, *kijun, *senkou_b);
                StudyOutput {
                    id: format!("ichimoku:{tenkan}:{kijun}:{senkou_b}"),
                    pane: "price",
                    lines: vec![
                        StudyLine {
                            name: "tenkan".into(),
                            values: finite_opt(&ic.tenkan),
                        },
                        StudyLine {
                            name: "kijun".into(),
                            values: finite_opt(&ic.kijun),
                        },
                        StudyLine {
                            name: "senkou_a".into(),
                            values: finite_opt(&ic.senkou_a),
                        },
                        StudyLine {
                            name: "senkou_b".into(),
                            values: finite_opt(&ic.senkou_b),
                        },
                        StudyLine {
                            name: "chikou".into(),
                            values: finite_opt(&ic.chikou),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::ParabolicSar { step, max_step } => {
                let sar = trend::parabolic_sar(bars, *step, *max_step);
                StudyOutput {
                    id: format!("psar:{step}:{max_step}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "sar".into(),
                        values: finite_opt(&sar.values),
                    }],
                    boxes: vec![],
                    flags: sar.bullish,
                }
            }
            StudySpec::Bollinger { period, stddev } => {
                check_period(*period)?;
                let bb = volatility::bollinger(&closes, *period, *stddev);
                StudyOutput {
                    id: format!("bb:{period}:{stddev}"),
                    pane: "price",
                    lines: vec![
                        StudyLine {
                            name: "mid".into(),
                            values: finite_opt(&bb.mid),
                        },
                        StudyLine {
                            name: "upper".into(),
                            values: finite_opt(&bb.upper),
                        },
                        StudyLine {
                            name: "lower".into(),
                            values: finite_opt(&bb.lower),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Atr { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("atr:{period}"),
                    pane: "sub",
                    lines: vec![StudyLine {
                        name: "atr".into(),
                        values: finite_opt(&volatility::atr(bars, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Keltner { period, multiplier } => {
                check_period(*period)?;
                let kc = volatility::keltner(bars, *period, *multiplier);
                StudyOutput {
                    id: format!("keltner:{period}:{multiplier}"),
                    pane: "price",
                    lines: vec![
                        StudyLine {
                            name: "mid".into(),
                            values: finite_opt(&kc.mid),
                        },
                        StudyLine {
                            name: "upper".into(),
                            values: finite_opt(&kc.upper),
                        },
                        StudyLine {
                            name: "lower".into(),
                            values: finite_opt(&kc.lower),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Donchian { period } => {
                check_period(*period)?;
                let dc = volatility::donchian(bars, *period);
                StudyOutput {
                    id: format!("donchian:{period}"),
                    pane: "price",
                    lines: vec![
                        StudyLine {
                            name: "mid".into(),
                            values: finite_opt(&dc.mid),
                        },
                        StudyLine {
                            name: "upper".into(),
                            values: finite_opt(&dc.upper),
                        },
                        StudyLine {
                            name: "lower".into(),
                            values: finite_opt(&dc.lower),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Squeeze {
                bb_period,
                bb_mult,
                kc_period,
                kc_mult,
            } => {
                check_period(*bb_period)?;
                check_period(*kc_period)?;
                let sq = volatility::squeeze(bars, *bb_period, *bb_mult, *kc_period, *kc_mult);
                StudyOutput {
                    id: format!("squeeze:{bb_period}:{kc_period}"),
                    pane: "sub",
                    lines: vec![StudyLine {
                        name: "momentum".into(),
                        values: finite_opt(&sq.momentum),
                    }],
                    boxes: vec![],
                    flags: sq.on,
                }
            }
            StudySpec::Rsi { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("rsi:{period}"),
                    pane: "sub",
                    lines: vec![StudyLine {
                        name: "rsi".into(),
                        values: finite_opt(&momentum::rsi(&closes, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Stochastic {
                k_period,
                d_period,
                smooth,
            } => {
                check_period(*k_period)?;
                check_period(*d_period)?;
                check_period(*smooth)?;
                let s = momentum::stochastic(bars, *k_period, *d_period, *smooth);
                StudyOutput {
                    id: format!("stoch:{k_period}:{d_period}:{smooth}"),
                    pane: "sub",
                    lines: vec![
                        StudyLine {
                            name: "k".into(),
                            values: finite_opt(&s.k),
                        },
                        StudyLine {
                            name: "d".into(),
                            values: finite_opt(&s.d),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::StochRsi {
                rsi_period,
                stoch_period,
                k_smooth,
                d_smooth,
            } => {
                check_period(*rsi_period)?;
                check_period(*stoch_period)?;
                let s =
                    momentum::stoch_rsi(&closes, *rsi_period, *stoch_period, *k_smooth, *d_smooth);
                StudyOutput {
                    id: format!("stochrsi:{rsi_period}:{stoch_period}"),
                    pane: "sub",
                    lines: vec![
                        StudyLine {
                            name: "k".into(),
                            values: finite_opt(&s.k),
                        },
                        StudyLine {
                            name: "d".into(),
                            values: finite_opt(&s.d),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Macd { fast, slow, signal } => {
                check_period(*fast)?;
                check_period(*slow)?;
                check_period(*signal)?;
                let m = momentum::macd(&closes, *fast, *slow, *signal);
                StudyOutput {
                    id: format!("macd:{fast}:{slow}:{signal}"),
                    pane: "sub",
                    lines: vec![
                        StudyLine {
                            name: "line".into(),
                            values: finite_opt(&m.line),
                        },
                        StudyLine {
                            name: "signal".into(),
                            values: finite_opt(&m.signal),
                        },
                        StudyLine {
                            name: "hist".into(),
                            values: finite_opt(&m.hist),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Adx { period } => {
                check_period(*period)?;
                let a = momentum::adx(bars, *period);
                StudyOutput {
                    id: format!("adx:{period}"),
                    pane: "sub",
                    lines: vec![
                        StudyLine {
                            name: "adx".into(),
                            values: finite_opt(&a.adx),
                        },
                        StudyLine {
                            name: "plus_di".into(),
                            values: finite_opt(&a.plus_di),
                        },
                        StudyLine {
                            name: "minus_di".into(),
                            values: finite_opt(&a.minus_di),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Cci { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("cci:{period}"),
                    pane: "sub",
                    lines: vec![StudyLine {
                        name: "cci".into(),
                        values: finite_opt(&momentum::cci(bars, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::WilliamsR { period } => {
                check_period(*period)?;
                StudyOutput {
                    id: format!("willr:{period}"),
                    pane: "sub",
                    lines: vec![StudyLine {
                        name: "willr".into(),
                        values: finite_opt(&momentum::williams_r(bars, *period)),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::SessionVwap { weekly, band_mult } => {
                let v = levels::session_vwap(bars, *weekly, *band_mult);
                StudyOutput {
                    id: format!("vwap:{}", if *weekly { "week" } else { "day" }),
                    pane: "price",
                    lines: vec![
                        StudyLine {
                            name: "mid".into(),
                            values: finite_opt(&v.mid),
                        },
                        StudyLine {
                            name: "upper".into(),
                            values: finite_opt(&v.upper),
                        },
                        StudyLine {
                            name: "lower".into(),
                            values: finite_opt(&v.lower),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::AnchoredVwap { anchor_time } => {
                let v = levels::anchored_vwap(bars, *anchor_time);
                StudyOutput {
                    id: format!("avwap:{anchor_time}"),
                    pane: "price",
                    lines: vec![StudyLine {
                        name: "avwap".into(),
                        values: finite_opt(&v),
                    }],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Pivots { mode, weekly } => {
                let pv = levels::pivots(bars, *mode, *weekly);
                StudyOutput {
                    id: format!("pivots:{:?}:{}", mode, if *weekly { "W" } else { "D" }),
                    pane: "price",
                    lines: vec![
                        StudyLine {
                            name: "p".into(),
                            values: finite_opt(&pv.p),
                        },
                        StudyLine {
                            name: "r1".into(),
                            values: finite_opt(&pv.r1),
                        },
                        StudyLine {
                            name: "r2".into(),
                            values: finite_opt(&pv.r2),
                        },
                        StudyLine {
                            name: "s1".into(),
                            values: finite_opt(&pv.s1),
                        },
                        StudyLine {
                            name: "s2".into(),
                            values: finite_opt(&pv.s2),
                        },
                    ],
                    boxes: vec![],
                    flags: vec![],
                }
            }
            StudySpec::Killzones => StudyOutput {
                id: "killzones".into(),
                pane: "price",
                lines: vec![],
                boxes: levels::killzones(bars),
                flags: vec![],
            },
            StudySpec::Cvd => StudyOutput {
                id: "cvd".into(),
                pane: "sub",
                lines: vec![StudyLine {
                    name: "cvd".into(),
                    values: finite_opt(&profile::cvd(bars)),
                }],
                boxes: vec![],
                flags: vec![],
            },
            StudySpec::Chandelier { period, multiplier } => {
                check_period(*period)?;
                let c = trend::chandelier(bars, *period, *multiplier);
                StudyOutput {
                    flags: c.bullish,
                    ..plain(
                        format!("chandelier:{period}:{multiplier}"),
                        "price",
                        &[("line", &c.line)],
                    )
                }
            }
            StudySpec::Regression { period, deviations } => {
                check_period(*period)?;
                let r = trend::regression(&closes, *period, *deviations);
                plain(
                    format!("linreg:{period}:{deviations}"),
                    "price",
                    &[("mid", &r.mid), ("upper", &r.upper), ("lower", &r.lower)],
                )
            }
            StudySpec::Awesome => plain(
                "awesome".into(),
                "sub",
                &[("awesome", &momentum::awesome(bars))],
            ),
            StudySpec::Accelerator => plain(
                "accelerator".into(),
                "sub",
                &[("accelerator", &momentum::accelerator(bars))],
            ),
            StudySpec::Obv => plain("obv".into(), "sub", &[("obv", &volume::obv(bars))]),
            StudySpec::Mfi { period } => {
                check_period(*period)?;
                plain(
                    format!("mfi:{period}"),
                    "sub",
                    &[("mfi", &volume::mfi(bars, *period))],
                )
            }
            StudySpec::Cmf { period } => {
                check_period(*period)?;
                plain(
                    format!("cmf:{period}"),
                    "sub",
                    &[("cmf", &volume::cmf(bars, *period))],
                )
            }
            StudySpec::RsiDivergence { period, width } => {
                check_period(*period)?;
                check_period(*width)?;
                let m = swings::rsi_divergence(bars, *period, *width);
                plain(
                    format!("divergence:{period}:{width}"),
                    "price",
                    &[("up", &m.up), ("down", &m.down)],
                )
            }
            StudySpec::SwingRange { width } => {
                check_period(*width)?;
                let r = swings::range(bars, *width);
                plain(
                    format!("swing_range:{width}"),
                    "price",
                    &[("high", &r.high), ("low", &r.low), ("mid", &r.mid)],
                )
            }
            StudySpec::Sweeps { width } => {
                check_period(*width)?;
                let m = swings::sweeps(bars, *width);
                plain(
                    format!("sweeps:{width}"),
                    "price",
                    &[("up", &m.up), ("down", &m.down)],
                )
            }
            StudySpec::EqualLevels { width, tolerance } => {
                check_period(*width)?;
                let m = swings::equal_levels(bars, *width, *tolerance);
                plain(
                    format!("equal_levels:{width}"),
                    "price",
                    &[("up", &m.up), ("down", &m.down)],
                )
            }
        };
        out.push(item);
    }
    Ok(out)
}

fn plain(id: String, pane: &'static str, lines: &[(&str, &Vec<f64>)]) -> StudyOutput {
    StudyOutput {
        id,
        pane,
        lines: lines
            .iter()
            .map(|(name, v)| StudyLine {
                name: (*name).into(),
                values: finite_opt(v),
            })
            .collect(),
        boxes: vec![],
        flags: vec![],
    }
}

fn check_period(p: usize) -> Result<(), &'static str> {
    if (1..=500).contains(&p) {
        Ok(())
    } else {
        Err("period must be 1..=500")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let base = 3600.0 + (i as f64 * 0.25).sin() * 18.0 + (i as f64) * 0.15;
                Bar {
                    time: 1_700_000_000 + (i as i64) * 900,
                    open: base - 0.8,
                    high: base + 2.4,
                    low: base - 2.1,
                    close: base + 0.9,
                    volume: 120.0 + (i % 7) as f64 * 15.0,
                }
            })
            .collect()
    }

    #[test]
    fn bundle_computes_all_core_studies_deterministically_without_repainting() {
        let bars = sample_bars(160);
        let specs = vec![
            StudySpec::Ema { period: 21 },
            StudySpec::Sma { period: 50 },
            StudySpec::Wma { period: 14 },
            StudySpec::Hma { period: 16 },
            StudySpec::SuperTrend {
                period: 10,
                multiplier: 3.0,
            },
            StudySpec::Ichimoku {
                tenkan: 9,
                kijun: 26,
                senkou_b: 52,
            },
            StudySpec::ParabolicSar {
                step: 0.02,
                max_step: 0.2,
            },
            StudySpec::Bollinger {
                period: 20,
                stddev: 2.0,
            },
            StudySpec::Atr { period: 14 },
            StudySpec::Keltner {
                period: 20,
                multiplier: 1.5,
            },
            StudySpec::Donchian { period: 20 },
            StudySpec::Squeeze {
                bb_period: 20,
                bb_mult: 2.0,
                kc_period: 20,
                kc_mult: 1.5,
            },
            StudySpec::Rsi { period: 14 },
            StudySpec::Stochastic {
                k_period: 14,
                d_period: 3,
                smooth: 3,
            },
            StudySpec::StochRsi {
                rsi_period: 14,
                stoch_period: 14,
                k_smooth: 3,
                d_smooth: 3,
            },
            StudySpec::Macd {
                fast: 12,
                slow: 26,
                signal: 9,
            },
            StudySpec::Adx { period: 14 },
            StudySpec::Cci { period: 20 },
            StudySpec::WilliamsR { period: 14 },
            StudySpec::SessionVwap {
                weekly: false,
                band_mult: 1.0,
            },
            StudySpec::AnchoredVwap {
                anchor_time: bars[20].time,
            },
            StudySpec::Pivots {
                mode: levels::PivotMode::Classic,
                weekly: false,
            },
            StudySpec::Killzones,
            StudySpec::Cvd,
        ];
        let full = compute_bundle(&bars, &specs).unwrap();
        let prefix = compute_bundle(&bars[..100], &specs).unwrap();
        assert_eq!(full.len(), specs.len());
        // Non-repainting check for non-shifted studies (skip Ichimoku chikou which shifts back 26)
        for (idx, spec) in specs.iter().enumerate() {
            if matches!(spec, StudySpec::Ichimoku { .. } | StudySpec::Killzones) {
                continue;
            }
            for (l_idx, line) in prefix[idx].lines.iter().enumerate() {
                for i in 0..100 {
                    assert_eq!(
                        line.values[i], full[idx].lines[l_idx].values[i],
                        "repaint in {} line {} at {}",
                        full[idx].id, line.name, i
                    );
                }
            }
        }
    }
}
