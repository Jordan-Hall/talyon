//! "Find the best settings" for a strategy, honestly.
//!
//! A handful of variations of the strategy (where the stop goes, where the
//! target goes, the entry's main setting) are replayed on the same candles.
//! Each is ranked on the first half of the candles only, then shown with what
//! it did on the second half, which played no part in choosing it. A
//! variation is recommended only when it made money in both halves; otherwise
//! the owner is told nothing beat the strategy as it is.

use super::failed_break::RangeTarget;
use super::strategy::{Backtest, Entry, StopMode, Strategy};
use super::structure_exits::TargetMode;
use serde::{Deserialize, Serialize};

/// One variation: what changed, in words, and the strategy it makes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// "Stop 2 × ATR · target 3R"; "As it is" for the strategy unchanged.
    pub label: String,
    pub strategy: Strategy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub label: String,
    pub strategy: Strategy,
    pub trades: usize,
    pub total_r: f64,
    pub profit_factor: f64,
    pub max_drawdown_r: f64,
    pub first_half_trades: usize,
    pub first_half_r: f64,
    pub second_half_trades: usize,
    pub second_half_r: f64,
    /// Made money in both halves with enough trades in each.
    pub holds: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Optimised {
    /// The strategy as it is, scored the same way.
    pub current: Scored,
    /// Up to five variations, best first half first.
    pub ranked: Vec<Scored>,
    /// Index into `ranked` of the one to apply: the best first half that also
    /// held in the second; `None` when none did (keep the strategy as it is).
    pub best: Option<usize>,
    /// One sentence for the owner.
    pub summary: String,
}

/// Fewest trades in each half before a variation can be recommended.
pub const MIN_HALF_TRADES: usize = 8;

fn stop_words(s: &StopMode) -> String {
    match s {
        StopMode::Atr { multiple } => format!("stop {} × ATR", trim(*multiple)),
        StopMode::Pips { pips } => format!("stop {} pips", trim(*pips)),
        StopMode::LastSwing { .. } => "stop past the signal candle".into(),
        StopMode::Swing { .. } => "stop past the last swing".into(),
        StopMode::Level { .. } => "stop past the nearest level".into(),
        StopMode::StructureBreak { .. } => "stop past the structure".into(),
    }
}

fn target_words(st: &Strategy) -> String {
    match (&st.target, &st.entry) {
        (Some(TargetMode::RMultiple { r }), _) => format!("target {}R", trim(*r)),
        (Some(TargetMode::NextLevel { .. }), _) => "target the next level".into(),
        (
            None,
            Entry::FailedBreak {
                aim: RangeTarget::Mid,
                ..
            },
        ) => "target the range's middle".into(),
        (
            None,
            Entry::FailedBreak {
                aim: RangeTarget::Opposite,
                ..
            },
        ) => "target the range's other end".into(),
        (
            None,
            Entry::LevelCluster {
                aim: super::level_cluster::ClusterTarget::NextCluster,
                ..
            },
        ) => "target the next cluster".into(),
        (
            None,
            Entry::LevelCluster {
                aim: super::level_cluster::ClusterTarget::NextLine,
                ..
            },
        ) => "target the next line".into(),
        (None, _) if st.tp_r > 0.0 => format!("target {}R", trim(st.tp_r)),
        (
            None,
            Entry::Vwap {
                mode: super::flow::VwapMode::Fade,
                ..
            },
        ) => "target VWAP".into(),
        (
            None,
            Entry::DoublePattern {
                way: super::double_pattern::Way::SecondTop,
                ..
            },
        ) => "target the middle line".into(),
        (None, Entry::DoublePattern { .. }) => "target the pattern's height".into(),
        (None, _) => "no target".into(),
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The variations of `st` to try, the strategy itself first ("As it is").
/// Every one passes the engine's checks; an invalid mix is never tried.
pub fn variants(st: &Strategy) -> Vec<Variant> {
    let mut out: Vec<Variant> = vec![Variant {
        label: "As it is".into(),
        strategy: st.clone(),
    }];
    let mut push = |label: String, s: Strategy| {
        if s.validate_plan().is_ok() && !out.iter().any(|v| v.strategy == s) {
            out.push(Variant { label, strategy: s });
        }
    };
    let fixed_model = matches!(
        st.entry,
        Entry::Deterministic { .. } | Entry::H1Breakout { .. }
    );
    if fixed_model {
        return out;
    }
    let stops = [
        StopMode::Atr { multiple: 1.0 },
        StopMode::Atr { multiple: 1.5 },
        StopMode::Atr { multiple: 2.0 },
        StopMode::LastSwing { pad_atr: 0.25 },
        StopMode::Swing {
            pad_atr: 0.1,
            pad_pips: 0.0,
            lookback: 48,
            min_stop_atr: 0.25,
            max_stop_atr: 6.0,
        },
    ];
    let failed = matches!(st.entry, Entry::FailedBreak { .. });
    let cluster = matches!(st.entry, Entry::LevelCluster { .. });
    // Targets: R multiples, the next level, and for a failed break its own two aims.
    let mut targets: Vec<(Option<TargetMode>, f64, Option<RangeTarget>)> = vec![
        (None, 1.5, None),
        (None, 2.0, None),
        (None, 3.0, None),
        (
            Some(TargetMode::NextLevel {
                kinds: super::structure_exits::default_target_kinds(),
                min_r: 1.5,
                buffer_atr: 0.1,
                buffer_pips: 0.0,
                fallback_r: 2.0,
            }),
            2.0,
            None,
        ),
    ];
    if failed {
        targets = vec![
            (None, 0.0, Some(RangeTarget::Mid)),
            (None, 0.0, Some(RangeTarget::Opposite)),
            (Some(TargetMode::RMultiple { r: 2.0 }), 2.0, None),
        ];
    }
    // A cluster reversal: its own two aims (the RangeTarget slot is unused) and R multiples.
    let cluster_aims = [
        super::level_cluster::ClusterTarget::NextCluster,
        super::level_cluster::ClusterTarget::NextLine,
    ];
    // A VWAP fade aims back at VWAP by itself (tp_r 0), or at R multiples.
    if matches!(
        st.entry,
        Entry::Vwap {
            mode: super::flow::VwapMode::Fade,
            ..
        } | Entry::DoublePattern { .. }
    ) {
        targets = vec![(None, 0.0, None), (None, 1.5, None), (None, 2.0, None)];
    }
    if cluster {
        targets = vec![
            (None, 0.0, None),
            (None, 0.0, Some(RangeTarget::Mid)),
            (Some(TargetMode::RMultiple { r: 1.5 }), 1.5, None),
            (Some(TargetMode::RMultiple { r: 2.0 }), 2.0, None),
        ];
    }
    for stop in &stops {
        for (target, tp_r, aim) in &targets {
            let mut s = st.clone();
            s.stop = stop.clone();
            s.target = target.clone();
            s.tp_r = *tp_r;
            if let (Some(a), Entry::FailedBreak { aim: x, .. }) = (aim, &mut s.entry) {
                *x = *a;
            }
            // For a cluster reversal the Mid marker means "the next line", none "the next cluster".
            if let Entry::LevelCluster { aim: x, .. } = &mut s.entry {
                if target.is_none() {
                    *x = if aim.is_some() {
                        cluster_aims[1]
                    } else {
                        cluster_aims[0]
                    };
                }
            }
            // A level target and a level cap on the exits never go together.
            if s.target.is_some() || failed || cluster {
                if let Some(e) = s.exits.as_mut() {
                    e.target_at_level = false;
                }
            }
            push(
                format!("{} · {}", cap(&stop_words(&s.stop)), target_words(&s)),
                s,
            );
        }
    }
    // The entry's main setting, around its own value, with the stop and target as they are.
    let mut entry_variant = |label: String, e: Entry| {
        let mut s = st.clone();
        s.entry = e;
        push(label, s);
    };
    match &st.entry {
        Entry::Research { model } => {
            use crate::research::setups::Setup;
            match model.setup {
                Setup::TrendPullback => {
                    for (f, sl) in [(9usize, 21usize), (12, 48), (20, 50), (50, 200)] {
                        if (f, sl) != (model.fast, model.slow) {
                            entry_variant(
                                format!("Averages {f} and {sl}"),
                                Entry::Research {
                                    model: crate::research::setups::Model {
                                        fast: f,
                                        slow: sl,
                                        ..model.clone()
                                    },
                                },
                            );
                        }
                    }
                }
                Setup::FvgRetest => {
                    for g in [0.1, 0.25, 0.5] {
                        entry_variant(
                            format!("Gaps of {} × ATR or more", trim(g)),
                            Entry::Research {
                                model: crate::research::setups::Model {
                                    min_gap_atr: g,
                                    ..model.clone()
                                },
                            },
                        );
                    }
                }
                Setup::SessionRetest => {
                    for m in [30u32, 60, 120] {
                        entry_variant(
                            format!("Range of the first {m} minutes"),
                            Entry::Research {
                                model: crate::research::setups::Model {
                                    session_range_minutes: m,
                                    ..model.clone()
                                },
                            },
                        );
                    }
                }
                _ => {
                    for n in [10usize, 20, 40, 55] {
                        if n != model.lookback {
                            entry_variant(
                                format!("Look back {n} candles"),
                                Entry::Research {
                                    model: crate::research::setups::Model {
                                        lookback: n,
                                        ..model.clone()
                                    },
                                },
                            );
                        }
                    }
                }
            }
            entry_variant(
                if model.higher_timeframe_trend {
                    "Without the bigger-trend filter".into()
                } else {
                    "Only with the bigger trend".into()
                },
                Entry::Research {
                    model: crate::research::setups::Model {
                        higher_timeframe_trend: !model.higher_timeframe_trend,
                        ..model.clone()
                    },
                },
            );
        }
        Entry::FailedBreak { periods, aim } => {
            use crate::markup::periods::Period;
            for (p, words) in [
                (vec![Period::Day], "Yesterday's range"),
                (vec![Period::Week], "Last week's range"),
                (vec![Period::Month], "Last month's range"),
                (
                    vec![Period::Day, Period::Week, Period::Month],
                    "Day, week and month",
                ),
            ] {
                if &p != periods {
                    entry_variant(
                        words.into(),
                        Entry::FailedBreak {
                            periods: p,
                            aim: *aim,
                        },
                    );
                }
            }
        }
        Entry::LevelCluster {
            lines,
            width_atr,
            min_lines,
            aim,
        } => {
            for w in [0.25, 0.5, 1.0] {
                if (w - width_atr).abs() > 1e-9 {
                    entry_variant(
                        format!("Lines within {} × ATR", trim(w)),
                        Entry::LevelCluster {
                            lines: lines.clone(),
                            width_atr: w,
                            min_lines: *min_lines,
                            aim: *aim,
                        },
                    );
                }
            }
            for n in [2u32, 3] {
                if n != *min_lines {
                    entry_variant(
                        format!("{n} lines or more in a cluster"),
                        Entry::LevelCluster {
                            lines: lines.clone(),
                            width_atr: *width_atr,
                            min_lines: n,
                            aim: *aim,
                        },
                    );
                }
            }
        }
        Entry::Vwap { anchor, band, mode } => {
            use super::flow::{VwapAnchor, VwapMode};
            let bands: &[f64] = if *mode == VwapMode::Fade {
                &[1.5, 2.0, 2.5]
            } else {
                &[0.0, 0.5, 1.0]
            };
            for &k in bands {
                if (k - band).abs() > 1e-9 {
                    entry_variant(
                        if k > 0.0 {
                            format!("Band {} deviations", trim(k))
                        } else {
                            "VWAP itself".into()
                        },
                        Entry::Vwap {
                            anchor: *anchor,
                            band: k,
                            mode: *mode,
                        },
                    );
                }
            }
            let other = if *anchor == VwapAnchor::Day {
                VwapAnchor::Week
            } else {
                VwapAnchor::Day
            };
            entry_variant(
                if other == VwapAnchor::Week {
                    "Weekly VWAP".into()
                } else {
                    "Daily VWAP".into()
                },
                Entry::Vwap {
                    anchor: other,
                    band: *band,
                    mode: *mode,
                },
            );
        }
        Entry::OrderBlock {
            pivot,
            max_age,
            fresh,
        } => {
            for a in [48u32, 120, 240] {
                if a != *max_age {
                    entry_variant(
                        format!("Blocks up to {a} candles old"),
                        Entry::OrderBlock {
                            pivot: *pivot,
                            max_age: a,
                            fresh: *fresh,
                        },
                    );
                }
            }
            for p in [2usize, 3, 5] {
                if p != *pivot {
                    entry_variant(
                        format!("Swings of {p} candles each side"),
                        Entry::OrderBlock {
                            pivot: p,
                            max_age: *max_age,
                            fresh: *fresh,
                        },
                    );
                }
            }
            entry_variant(
                if *fresh {
                    "Also blocks price has visited".into()
                } else {
                    "Only the first visit".into()
                },
                Entry::OrderBlock {
                    pivot: *pivot,
                    max_age: *max_age,
                    fresh: !*fresh,
                },
            );
        }
        Entry::DoublePattern {
            way,
            tolerance_atr,
            depth_atr,
            lookback,
            pivot,
        } => {
            use super::double_pattern::Way;
            for (w, words) in [
                (Way::SecondTop, "In at the second top"),
                (Way::Break, "In on the break of the middle line"),
                (Way::Retest, "In on the retest of the middle line"),
            ] {
                if w != *way {
                    entry_variant(
                        words.into(),
                        Entry::DoublePattern {
                            way: w,
                            tolerance_atr: *tolerance_atr,
                            depth_atr: *depth_atr,
                            lookback: *lookback,
                            pivot: *pivot,
                        },
                    );
                }
            }
            for t in [0.2, 0.3, 0.5] {
                if (t - tolerance_atr).abs() > 1e-9 {
                    entry_variant(
                        format!("Tops within {} × ATR", trim(t)),
                        Entry::DoublePattern {
                            way: *way,
                            tolerance_atr: t,
                            depth_atr: *depth_atr,
                            lookback: *lookback,
                            pivot: *pivot,
                        },
                    );
                }
            }
        }
        Entry::LevelBounce { min_touches } => {
            for n in [2u32, 3, 4] {
                if n != *min_touches {
                    entry_variant(
                        format!("Levels touched {n} times or more"),
                        Entry::LevelBounce { min_touches: n },
                    );
                }
            }
        }
        _ => {}
    }
    out
}

fn profit_factor(b: &Backtest) -> f64 {
    if b.gross_loss_r > 0.0 {
        b.gross_win_r / b.gross_loss_r
    } else {
        0.0
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn score(label: String, strategy: Strategy, b: &Backtest) -> Scored {
    let holds = b.first_half_trades >= MIN_HALF_TRADES
        && b.second_half_trades >= MIN_HALF_TRADES
        && b.first_half_r > 0.0
        && b.second_half_r > 0.0;
    let r = |v: f64| (v * 100.0).round() / 100.0;
    Scored {
        label,
        strategy,
        trades: b.trades,
        total_r: r(b.total_r),
        profit_factor: r(profit_factor(b)),
        max_drawdown_r: r(b.max_drawdown_r),
        first_half_trades: b.first_half_trades,
        first_half_r: r(b.first_half_r),
        second_half_trades: b.second_half_trades,
        second_half_r: r(b.second_half_r),
        holds,
    }
}

/// The variations ranked on their first half; the best first half that also
/// held in the second is the one to apply.
pub fn rank(variants: Vec<Variant>, results: Vec<Backtest>) -> Optimised {
    let mut scored: Vec<Scored> = variants
        .into_iter()
        .zip(results.iter())
        .map(|(v, b)| score(v.label, v.strategy, b))
        .collect();
    let current = scored.remove(0);
    scored.retain(|s| s.first_half_trades >= MIN_HALF_TRADES);
    scored.sort_by(|a, b| b.first_half_r.total_cmp(&a.first_half_r));
    scored.truncate(5);
    let best = scored
        .iter()
        .position(|s| s.holds && s.first_half_r > current.first_half_r);
    let summary = match best {
        Some(i) => format!(
            "{} did best on the first half ({:+.1}R) and held on the second ({:+.1}R).",
            scored[i].label, scored[i].first_half_r, scored[i].second_half_r
        ),
        None if current.holds => {
            "Nothing beat it as it is, which made money in both halves. Keep it.".into()
        }
        None => {
            "Nothing made money in both halves. No setting here is worth trusting on this market."
                .into()
        }
    };
    Optimised {
        current,
        ranked: scored,
        best,
        summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(id: &str) -> Strategy {
        super::super::library::strategy_for(id, "XAUUSD", "s1").unwrap()
    }

    #[test]
    fn every_variation_is_valid_and_the_first_is_the_strategy_itself() {
        for s in super::super::library::strategies() {
            // On a market it is offered on: the index setups refuse gold.
            let market = s.markets.first().map(String::as_str).unwrap_or("XAUUSD");
            let st = super::super::library::strategy_for(&s.id, market, "s1").unwrap();
            let v = variants(&st);
            assert_eq!(v[0].label, "As it is");
            assert_eq!(v[0].strategy, st);
            // A fixed model (the desk's BTC H1 breakout) is offered only as it is.
            if matches!(
                st.entry,
                Entry::Deterministic { .. } | Entry::H1Breakout { .. }
            ) {
                assert_eq!(v.len(), 1, "{}", s.id);
                continue;
            }
            assert!(v.len() > 10, "{}: {} variations", s.id, v.len());
            for x in &v {
                x.strategy
                    .validate_plan()
                    .unwrap_or_else(|e| panic!("{} {}: {e}", s.id, x.label));
            }
        }
    }

    #[test]
    fn a_level_target_never_meets_a_level_capped_exit() {
        let mut st = lib("lib_turtle_breakout");
        st.exits = Some(super::super::exits::StrategyExits {
            target_at_level: true,
            ..Default::default()
        });
        for v in variants(&st) {
            if matches!(v.strategy.target, Some(TargetMode::NextLevel { .. })) {
                assert!(!v.strategy.exits.as_ref().unwrap().target_at_level);
            }
        }
    }

    fn bt(first: (usize, f64), second: (usize, f64)) -> Backtest {
        Backtest {
            trades: first.0 + second.0,
            first_half_trades: first.0,
            first_half_r: first.1,
            second_half_trades: second.0,
            second_half_r: second.1,
            total_r: first.1 + second.1,
            gross_win_r: 10.0,
            gross_loss_r: 5.0,
            ..Default::default()
        }
    }

    #[test]
    fn the_pick_is_made_on_the_first_half_and_must_hold_on_the_second() {
        let st = lib("lib_turtle_breakout");
        let v = |l: &str| Variant {
            label: l.into(),
            strategy: st.clone(),
        };
        let o = rank(
            vec![v("As it is"), v("A"), v("B"), v("C")],
            vec![
                bt((10, 1.0), (10, -1.0)),
                bt((10, 9.0), (10, -3.0)),
                bt((10, 5.0), (10, 2.0)),
                bt((3, 20.0), (3, 5.0)),
            ],
        );
        assert_eq!(
            o.ranked[0].label, "A",
            "best first half first; C has too few trades"
        );
        assert!(o.ranked.iter().all(|s| s.label != "C"));
        assert_eq!(o.best, Some(1), "A lost on the second half, so B");
        assert!(o.summary.starts_with("B did best"));
        let none = rank(
            vec![v("As it is"), v("A")],
            vec![bt((10, 1.0), (10, -1.0)), bt((10, 9.0), (10, -3.0))],
        );
        assert_eq!(none.best, None);
        assert!(none.summary.starts_with("Nothing made money"));
    }
}
