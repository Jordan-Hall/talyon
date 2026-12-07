//! Which settings should each channel run, judged on real broker ticks.
//!
//! Every channel is replayed tick by tick, buying on the ask and selling on
//! the bid, across a grid of every setting that decides a trade's result once
//! the message is read: whether a stop has to be stated, layering, the
//! broker's take-profit, the lock and ladder at the targets, and breakeven and
//! the trail. Trades are cut into time folds by when they opened; walk-forward
//! chooses on earlier folds only and scores on the next. The out-of-sample
//! numbers are the ones to act on.
//!
//!     cargo run --release --bin gd-config-fit -- data/signals data/xauusd_ticks.csv data/audit/settings.json [--threads 2] [--trades NAME]
//!         [--search | --matrix | --layering | --scalp | --stagger | --money] [--scores PATH] [--from-scores]
//!         [--trades-out PATH] [--traders OUT.json]
//!
//! Every replay is a realistic one unless `--ideal`: two seconds between a
//! post and the desk acting on it (`--delay-secs N`), 3.50 a lot each side
//! (`--commission X`), the broker's minimum stop distance on every stop move
//! (`--stops-level POINTS`, 20), and calls edited more than an hour after
//! they were posted left out (`--keep-edited`).
//!
//! `--search` tries take-profit plans, where one layer goes in a zone and entry
//! offsets against each channel exactly as configured.
//!
//! `--money` replays at real lot sizes (0.01, 0.02 and 0.03 on the first
//! leg) so a partial close rounds as the broker rounds it. With
//! `--trades-out` it writes every trade of each channel's shortlist, with its
//! worst open result, for the money and account-size report
//! (tools/money_html.py).

use std::fs;
use std::path::PathBuf;

use talyon_core::model::SymbolSpec;
use talyon_core::signals::replay::{
    Costs, Message, Series, Ticks, Trade, read_messages, read_tick_files, replay_with,
};
use talyon_core::signals::take_profit::{Step, StopAfter};
use talyon_core::signals::{AfterBreakeven, AtFirstTarget, ChannelConfig, ExitPolicy, ZoneEntry};

const FOLDS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
enum Manage {
    /// The channel's own breakeven and trail, as configured live.
    Live,
    Off,
    Hold(f64),
    Trail(f64, f64),
    /// Breakeven once the basket is this many pips up overall, added across
    /// its layers, then hold: every layer's stop to the combined breakeven.
    HoldTotal(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
struct Knobs {
    require_stop: bool,
    layers: usize,
    exit: ExitPolicy,
    manage: Manage,
    /// Our own ladder behind a single entry: (entries in all, pips apart).
    /// (0, 0) lays none.
    ladder: (usize, f64),
    /// Lots per layer relative to the first; empty is equal.
    weights: &'static [f64],
    /// Take the entry this many pips better than posted.
    offset: f64,
    /// Move the channel's stop by the same distance as the entry, keeping
    /// the trade's shape (and its risk in pips) rather than its stop level.
    offset_moves: bool,
    /// The channel exactly as its settings have it, every other knob
    /// ignored: what the desk runs now.
    as_is: bool,
    /// Take-profit plan: the shares closed at the channel's targets.
    plan: &'static [Step],
    /// Where one layer goes in a posted zone.
    zone: ZoneEntry,
    /// The first leg's lots in the replay; zero sizes on the nominal account.
    lot: f64,
    /// A first target this many pips past the first fill, ahead of the
    /// channel's own; zero adds none.
    quick: f64,
}

/// The knobs the older grids do not turn.
const PLAIN: Knobs = Knobs {
    require_stop: false,
    layers: 1,
    exit: ExitPolicy {
        broker_target: 2,
        lock_at_first_pips: None,
        ladder: true,
        bank_total_pips: None,
        stagger_targets: false,
        to_last_target: false,
        at_first_target: AtFirstTarget::CloseAllButFirst,
        ladder_behind: 1,
    },
    manage: Manage::Live,
    ladder: (0, 0.0),
    weights: &[],
    offset: 0.0,
    offset_moves: false,
    as_is: false,
    plan: &[],
    zone: ZoneEntry::Middle,
    lot: 0.0,
    quick: 0.0,
};

const fn step(target: usize, close_pct: f64, stop_after: StopAfter) -> Step {
    Step {
        target,
        close_pct,
        stop_after,
    }
}

/// Take-profit plans to try: one exit, half at TP1 and the stop to
/// breakeven, half at TP1 and a quarter at TP2, a third at each of TP1 and TP2.
const PLANS: [&[Step]; 4] = [
    &[],
    &[step(1, 50.0, StopAfter::Breakeven)],
    &[
        step(1, 50.0, StopAfter::Keep),
        step(2, 25.0, StopAfter::Keep),
    ],
    &[
        step(1, 33.0, StopAfter::Keep),
        step(2, 33.0, StopAfter::Keep),
    ],
];

impl Knobs {
    fn apply(&self, base: &ChannelConfig) -> ChannelConfig {
        if self.as_is {
            return base.clone();
        }
        let mut c = base.clone();
        c.take_profit_plan = self.plan.to_vec();
        c.zone_entry = self.zone;
        c.require_stated_stop = self.require_stop;
        c.range_layers = self.layers;
        c.max_layers = self.layers;
        c.exit = self.exit;
        c.layer_weights = self.weights.to_vec();
        c.entry_offset_pips = self.offset;
        c.offset_moves_stop = self.offset_moves;
        c.replay_first_lot = self.lot;
        c.replay_quick_target_pips = self.quick;
        if self.ladder.0 > 1 {
            c.ladder_layers = self.ladder.0;
            c.layer_gap_pips = self.ladder.1;
        }
        match self.manage {
            Manage::Live => {}
            Manage::Off => {
                c.breakeven_at_pips = 1e9;
                c.breakeven_at_r = 0.0;
            }
            Manage::Hold(be) => {
                c.breakeven_at_pips = be;
                c.breakeven_at_r = 0.0;
                c.after_breakeven = AfterBreakeven::Hold;
            }
            Manage::HoldTotal(be) => {
                c.breakeven_at_pips = be;
                c.breakeven_at_r = 0.0;
                c.breakeven_on_total = true;
                c.after_breakeven = AfterBreakeven::Hold;
            }
            Manage::Trail(be, trail) => {
                c.breakeven_at_pips = be;
                c.breakeven_at_r = 0.0;
                c.after_breakeven = AfterBreakeven::Trail;
                c.trail_pips = trail;
                c.trail_r = 0.0;
            }
        }
        c
    }

    fn name(&self) -> String {
        if self.as_is {
            return "as configured".into();
        }
        let e = &self.exit;
        let tp = if e.broker_target == 0 {
            "no-tp".to_string()
        } else {
            format!("tp{}", e.broker_target)
        };
        let lock = e
            .lock_at_first_pips
            .map(|l| format!("lock{l:.0}"))
            .unwrap_or_else(|| "nolock".into());
        let manage = match self.manage {
            Manage::Live => "mgmt-live".to_string(),
            Manage::Off => "be-off".to_string(),
            Manage::Hold(b) => format!("be{b:.0}-hold"),
            Manage::Trail(b, t) => format!("be{b:.0}-trail{t:.0}"),
            Manage::HoldTotal(b) => format!("be{b:.0}total-hold"),
        };
        let layering = if self.ladder.0 > 1 && !self.weights.is_empty() {
            format!(
                "ours{}x{:.0}w{}",
                self.ladder.0,
                self.ladder.1,
                self.weights
                    .iter()
                    .map(|w| format!("{w:.0}"))
                    .collect::<Vec<_>>()
                    .join(":")
            )
        } else if self.ladder.0 > 1 {
            format!("ours{}x{:.0}", self.ladder.0, self.ladder.1)
        } else if self.layers > 1 && !self.weights.is_empty() {
            format!(
                "layers3x{}",
                self.weights
                    .iter()
                    .map(|w| format!("{w:.0}"))
                    .collect::<Vec<_>>()
                    .join(":")
            )
        } else if self.layers > 1 {
            format!("layers{}", self.layers)
        } else {
            "layers1".to_string()
        };
        // push_str, not `String + &String`: another crate's `Add` impls on
        // String (rhai's) leave that without a single answer.
        let mut bank = e
            .bank_total_pips
            .map(|b| format!(" bank{b:.0}"))
            .unwrap_or_default();
        bank.push_str(if e.stagger_targets { " stagger" } else { "" });
        if self.offset > 0.0 {
            bank.push_str(&format!(
                " off{:.0}{}",
                self.offset,
                if self.offset_moves { "sl" } else { "" }
            ));
        }
        if !self.plan.is_empty() {
            bank.push_str(&format!(
                " plan{}",
                self.plan
                    .iter()
                    .map(|s| format!(
                        "{:.0}@tp{}{}",
                        s.close_pct,
                        s.target,
                        if s.stop_after == StopAfter::Breakeven {
                            "be"
                        } else {
                            ""
                        }
                    ))
                    .collect::<Vec<_>>()
                    .join("+")
            ));
        }
        if self.lot > 0.0 && !self.plan.is_empty() {
            bank.push_str(&format!(" @{:.2}", self.lot));
        }
        if self.quick > 0.0 {
            bank.push_str(&format!(" quick{:.0}", self.quick));
        }
        if self.layers == 1 && self.ladder.0 <= 1 {
            bank.push_str(match self.zone {
                ZoneEntry::NearEdge => " zone-near",
                ZoneEntry::Middle => "",
                ZoneEntry::FarEdge => " zone-far",
            });
        }
        format!(
            "{} {layering} {tp} {lock} {} {manage}{bank}",
            if self.require_stop {
                "needs-sl"
            } else {
                "any-sl"
            },
            if e.ladder { "ladder" } else { "noladder" },
        )
    }
}

/// What the desk ran before this fit: no stop required, three layers, TP2 at
/// the broker, the stop locked 5 pips past entry at TP1, then the ladder.
fn running_now() -> Knobs {
    Knobs {
        require_stop: false,
        layers: 3,
        exit: ExitPolicy {
            broker_target: 2,
            lock_at_first_pips: Some(5.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        manage: Manage::Live,
        ladder: (0, 0.0),
        weights: &[],
        offset: 0.0,
        ..PLAIN
    }
}

/// Everything at once, per channel: where the entry is taken, layering and
/// lots, the exit, breakeven and the trail, and whether a stop must be stated.
fn matrix_grid() -> Vec<Knobs> {
    let mut layering: Vec<(usize, (usize, f64), &'static [f64])> = vec![
        (1, (0, 0.0), &[]),
        (3, (0, 0.0), &[]),
        (3, (0, 0.0), &[1.0, 2.0, 4.0]),
    ];
    for gap in [15.0, 30.0, 40.0, 50.0] {
        layering.push((3, (3, gap), &[]));
        layering.push((3, (3, gap), &[1.0, 2.0, 4.0]));
    }
    let exits = [
        ExitPolicy {
            broker_target: 1,
            lock_at_first_pips: None,
            ladder: false,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 2,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 4,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 0,
            lock_at_first_pips: None,
            ladder: false,
            bank_total_pips: Some(40.0),
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 0,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: true,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
    ];
    let manages = [
        Manage::Off,
        Manage::Hold(20.0),
        Manage::Trail(20.0, 20.0),
        Manage::Trail(20.0, 30.0),
        Manage::Hold(40.0),
        Manage::Trail(40.0, 30.0),
        Manage::Trail(40.0, 50.0),
        Manage::HoldTotal(40.0),
    ];
    let mut out = Vec::new();
    for require_stop in [false, true] {
        for offset in [0.0, 15.0, 30.0, 50.0] {
            for &(layers, ladder, weights) in &layering {
                for exit in exits {
                    for manage in manages {
                        out.push(Knobs {
                            require_stop,
                            layers,
                            exit,
                            manage,
                            ladder,
                            weights,
                            offset,
                            ..PLAIN
                        });
                    }
                }
            }
        }
    }
    out.push(running_now());
    out
}

/// Partial plans for the money run: one exit, half at TP1 with the stop to
/// breakeven, half at TP1 keeping the stop, half then a quarter, and thirds.
const MONEY_PLANS: [&[Step]; 5] = [
    &[],
    &[step(1, 50.0, StopAfter::Breakeven)],
    &[step(1, 50.0, StopAfter::Keep)],
    &[
        step(1, 50.0, StopAfter::Keep),
        step(2, 25.0, StopAfter::Keep),
    ],
    &[
        step(1, 33.0, StopAfter::Keep),
        step(2, 33.0, StopAfter::Keep),
    ],
];

/// Entries taken this many pips better than posted, with the stop left at
/// the channel's level or moved the same distance.
const MONEY_OFFSETS: [(f64, bool); 7] = [
    (0.0, false),
    (15.0, false),
    (15.0, true),
    (30.0, false),
    (30.0, true),
    (50.0, false),
    (50.0, true),
];

/// The matrix pruned to the values that separated in the last run, with
/// partial plans, at real lots. Without a partial the result is the same at
/// any lot times the lot, so those replay once at 0.01; a partial rounds to
/// the broker's step, so those replay at 0.01, 0.02 and 0.03.
fn money_grid(money_lots: &'static [f64]) -> Vec<Knobs> {
    let layering: [(usize, (usize, f64), &'static [f64]); 6] = [
        (1, (0, 0.0), &[]),
        (3, (0, 0.0), &[]),
        (3, (0, 0.0), &[1.0, 2.0, 4.0]),
        (3, (3, 30.0), &[]),
        (3, (3, 30.0), &[1.0, 2.0, 4.0]),
        (3, (3, 30.0), &[1.0, 2.0, 3.0]),
    ];
    let exits = [
        ExitPolicy {
            broker_target: 1,
            lock_at_first_pips: None,
            ladder: false,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 2,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 0,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: true,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
    ];
    let manages = [
        Manage::Off,
        Manage::Hold(20.0),
        Manage::Trail(20.0, 30.0),
        Manage::HoldTotal(40.0),
    ];
    let mut out = vec![Knobs {
        lot: 0.01,
        ..as_configured()
    }];
    for require_stop in [false, true] {
        for (offset, offset_moves) in MONEY_OFFSETS {
            for &(layers, ladder, weights) in &layering {
                for exit in exits {
                    for manage in manages {
                        for plan in MONEY_PLANS {
                            let lots: &[f64] = if plan.is_empty() { &[0.01] } else { money_lots };
                            for &lot in lots {
                                out.push(Knobs {
                                    require_stop,
                                    layers,
                                    exit,
                                    manage,
                                    ladder,
                                    weights,
                                    offset,
                                    offset_moves,
                                    plan,
                                    lot,
                                    ..PLAIN
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    // A share off early at a fixed distance, the rest left to run: "0.10 lots,
    // 70% off at +25 pips, the runner on its original stop". The quick target
    // is TP1 here, so the channel's own TP1 is target 2 and its TP2 target 3.
    for require_stop in [false, true] {
        for quick in [15.0, 25.0, 40.0] {
            for (layers, weights) in [(1usize, &[] as &'static [f64]), (3, &[])] {
                for broker_target in [2usize, 3] {
                    for plan in QUICK_PLANS {
                        for manage in [Manage::Off, Manage::Trail(40.0, 30.0)] {
                            for &lot in money_lots {
                                out.push(Knobs {
                                    require_stop,
                                    layers,
                                    weights,
                                    plan,
                                    lot,
                                    quick,
                                    manage,
                                    exit: ExitPolicy {
                                        broker_target,
                                        lock_at_first_pips: None,
                                        ladder: false,
                                        bank_total_pips: None,
                                        stagger_targets: false,
                                        to_last_target: false,
                                        at_first_target: AtFirstTarget::CloseAllButFirst,
                                        ladder_behind: 1,
                                    },
                                    ..PLAIN
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// A share off at the quick target: 70% with the rest on its original
/// stop, 70% with the rest to breakeven, and half with the rest to breakeven.
const QUICK_PLANS: [&[Step]; 3] = [
    &[step(1, 70.0, StopAfter::Keep)],
    &[step(1, 70.0, StopAfter::Breakeven)],
    &[step(1, 50.0, StopAfter::Breakeven)],
];

/// The first leg's lots the money run replays a partial plan at: the
/// broker's 0.01 step decides what a share can be at each.
const MONEY_LOTS: [f64; 5] = [0.01, 0.02, 0.03, 0.05, 0.10];

/// A focused run adds the sizes traded for real, where 70% and a third
/// split differently again.
const FOCUS_LOTS: [f64; 8] = [0.01, 0.02, 0.03, 0.05, 0.10, 0.20, 0.50, 1.00];

/// A setting's name with no offset and no lot: the settings a focused run
/// keeps are named this way, and it tries each at every offset and lot.
fn focus_base(k: &Knobs) -> String {
    Knobs {
        offset: 0.0,
        offset_moves: false,
        lot: 0.0,
        ..*k
    }
    .name()
}

/// One target per layer, deepest first (a provider's lesson on zones), against every
/// layer sharing the broker target, with 3 to 5 layers across the zone.
fn stagger_grid() -> Vec<Knobs> {
    let mut out = Vec::new();
    for require_stop in [false, true] {
        for layers in [3usize, 4, 5] {
            for stagger_targets in [true, false] {
                for broker_target in if stagger_targets {
                    vec![0]
                } else {
                    vec![0, 2, 4]
                } {
                    for lock_at_first_pips in [None, Some(0.0)] {
                        for manage in [Manage::Live, Manage::HoldTotal(40.0), Manage::Off] {
                            out.push(Knobs {
                                require_stop,
                                layers,
                                exit: ExitPolicy {
                                    broker_target,
                                    lock_at_first_pips,
                                    ladder: true,
                                    bank_total_pips: None,
                                    stagger_targets,
                                    to_last_target: false,
                                    at_first_target: AtFirstTarget::CloseAllButFirst,
                                    ladder_behind: 1,
                                },
                                manage,
                                ladder: (0, 0.0),
                                weights: &[],
                                offset: 0.0,
                                ..PLAIN
                            });
                        }
                    }
                }
            }
        }
    }
    out.push(running_now());
    out
}

/// A scalping method providers teach: the call at the smallest
/// lot, relayers 30 pips apart at 0.02 then 0.03, and "collect all entries"
/// once the basket's total is blue.
fn scalp_grid() -> Vec<Knobs> {
    let ladders: [(usize, (usize, f64), &'static [f64]); 3] = [
        (1, (0, 0.0), &[]),
        (3, (3, 30.0), &[]),
        (3, (3, 30.0), &[1.0, 2.0, 3.0]),
    ];
    let mut out = Vec::new();
    for (layers, ladder, weights) in ladders {
        for bank_total_pips in [None, Some(20.0), Some(40.0), Some(50.0)] {
            for broker_target in [0, 1] {
                for manage in [Manage::Live, Manage::Off] {
                    out.push(Knobs {
                        require_stop: false,
                        layers,
                        exit: ExitPolicy {
                            broker_target,
                            lock_at_first_pips: None,
                            ladder: false,
                            bank_total_pips,
                            stagger_targets: false,
                            to_last_target: false,
                            at_first_target: AtFirstTarget::CloseAllButFirst,
                            ladder_behind: 1,
                        },
                        manage,
                        ladder,
                        weights,
                        offset: 0.0,
                        ..PLAIN
                    });
                }
            }
        }
    }
    out.push(running_now());
    out
}

/// Where to layer: only where the channel says, not at all, or our own
/// ladder at a fixed gap, each under the settings that held up best and
/// under breakeven at +40 overall.
fn layering_grid() -> Vec<Knobs> {
    // Their own layering, lots growing deeper as the lot table does, then
    // no layering, then a fixed ladder of our own.
    let mut modes: Vec<(usize, (usize, f64), &'static [f64])> = vec![
        (3, (0, 0.0), &[]),
        (3, (0, 0.0), &[1.0, 2.0, 2.0]),
        (3, (0, 0.0), &[1.0, 2.0, 3.0]),
        (3, (0, 0.0), &[1.0, 3.0, 5.0]),
        (1, (0, 0.0), &[]),
    ];
    for n in [2usize, 3] {
        for gap in [20.0, 30.0, 40.0, 50.0, 60.0] {
            modes.push((n, (n, gap), &[]));
        }
    }
    let mut out = Vec::new();
    for require_stop in [false, true] {
        for (layers, ladder, weights) in &modes {
            for broker_target in [0, 2, 4] {
                for manage in [Manage::Live, Manage::HoldTotal(40.0), Manage::Hold(40.0)] {
                    out.push(Knobs {
                        require_stop,
                        layers: *layers,
                        exit: ExitPolicy {
                            broker_target,
                            lock_at_first_pips: Some(5.0),
                            ladder: true,
                            bank_total_pips: None,
                            stagger_targets: false,
                            to_last_target: false,
                            at_first_target: AtFirstTarget::CloseAllButFirst,
                            ladder_behind: 1,
                        },
                        manage,
                        ladder: *ladder,
                        weights,
                        offset: 0.0,
                        ..PLAIN
                    });
                }
            }
        }
    }
    out
}

/// The channel as configured: what the desk runs now.
fn as_configured() -> Knobs {
    Knobs {
        as_is: true,
        ..PLAIN
    }
}

/// Take-profit plans, where one layer goes in a zone, and how much better
/// than posted the entry is taken, with the few exits, layerings and
/// management that have held up, per channel. Pruned by structure: where in
/// a zone only matters with one layer; the exits are the three families
/// (as runs now, TP2 with the lock and ladder, no take-profit on the ladder).
fn search_grid() -> Vec<Knobs> {
    let exits = [
        ExitPolicy {
            broker_target: 4,
            lock_at_first_pips: Some(5.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 2,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
        ExitPolicy {
            broker_target: 0,
            lock_at_first_pips: Some(0.0),
            ladder: true,
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::CloseAllButFirst,
            ladder_behind: 1,
        },
    ];
    let manages = [
        Manage::Live,
        Manage::Off,
        Manage::Hold(40.0),
        Manage::Trail(40.0, 30.0),
    ];
    let layerings = [
        (1, ZoneEntry::NearEdge),
        (1, ZoneEntry::Middle),
        (1, ZoneEntry::FarEdge),
        (3, ZoneEntry::Middle),
    ];
    let mut out = vec![as_configured()];
    for require_stop in [false, true] {
        for offset in [0.0, 15.0, 30.0] {
            for (layers, zone) in layerings {
                for plan in PLANS {
                    for exit in exits {
                        for manage in manages {
                            out.push(Knobs {
                                require_stop,
                                layers,
                                exit,
                                manage,
                                offset,
                                plan,
                                zone,
                                ..PLAIN
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

fn grid() -> Vec<Knobs> {
    let mut out = Vec::new();
    for require_stop in [false, true] {
        for layers in [3, 1] {
            for broker_target in [0, 1, 2, 3, 4, 5, 6] {
                for lock_at_first_pips in [None, Some(5.0), Some(10.0), Some(20.0), Some(30.0)] {
                    for ladder in [true, false] {
                        for manage in [
                            Manage::Live,
                            Manage::Off,
                            Manage::Hold(20.0),
                            Manage::Hold(40.0),
                            Manage::Trail(20.0, 30.0),
                            Manage::Trail(40.0, 30.0),
                            Manage::HoldTotal(40.0),
                        ] {
                            out.push(Knobs {
                                require_stop,
                                layers,
                                exit: ExitPolicy {
                                    broker_target,
                                    lock_at_first_pips,
                                    ladder,
                                    bank_total_pips: None,
                                    stagger_targets: false,
                                    to_last_target: false,
                                    at_first_target: AtFirstTarget::CloseAllButFirst,
                                    ladder_behind: 1,
                                },
                                manage,
                                ladder: (0, 0.0),
                                weights: &[],
                                offset: 0.0,
                                ..PLAIN
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Money follows volume: a three-leg basket stopped out loses three times
/// what a one-leg one does. Ticks already charge the spread on every fill.
fn leg_pips(t: &Trade) -> f64 {
    let units = if t.units > 0.0 {
        t.units
    } else {
        t.legs as f64
    };
    t.pips * units
}

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Score {
    trades: usize,
    wins: usize,
    net: f64,
    won: f64,
    lost: f64,
    /// Nights held past the broker's rollover, times the lots held in units
    /// of the first leg, for buys and for sells: swap is these times the
    /// broker's carry per lot.
    #[serde(default)]
    long_nights: f64,
    #[serde(default)]
    short_nights: f64,
}

/// Rollovers a trade was held through: 21:00 UTC on weekdays, three on
/// Wednesday for the weekend.
fn nights(opened: i64, closed: i64) -> f64 {
    const DAY: i64 = 86_400;
    let mut t = (opened - 21 * 3600).div_euclid(DAY) * DAY + 21 * 3600;
    if t <= opened {
        t += DAY;
    }
    let mut n = 0.0;
    while t <= closed {
        // 1970-01-01 was a Thursday.
        match (t.div_euclid(DAY) + 4).rem_euclid(7) {
            0 | 6 => {}
            3 => n += 3.0,
            _ => n += 1.0,
        }
        t += DAY;
    }
    n
}

/// How deep an account running one setting went, whole history: the fall
/// from its highest closed balance to its lowest point with every open trade
/// at its worst, and the most first-leg lots open at once (for margin).
#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Risk {
    drop: f64,
    peak_units: f64,
}

impl Risk {
    fn of(trades: &[Trade]) -> Risk {
        let mut order: Vec<&Trade> = trades.iter().collect();
        order.sort_by_key(|t| t.opened_at);
        let (mut bal, mut peak, mut drop, mut peak_units) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut open: Vec<&Trade> = Vec::new();
        for t in order {
            open.sort_by_key(|o| o.closed_at);
            while open.first().is_some_and(|o| o.closed_at <= t.opened_at) {
                bal += leg_pips(open.remove(0));
                peak = peak.max(bal);
                drop = drop.max(peak - bal);
            }
            open.push(t);
            let floating: f64 = open.iter().map(|o| o.worst.min(0.0)).sum();
            drop = drop.max(peak - (bal + floating));
            peak_units = peak_units.max(
                open.iter()
                    .map(|o| {
                        if o.units > 0.0 {
                            o.units
                        } else {
                            o.legs as f64
                        }
                    })
                    .sum(),
            );
        }
        for o in open {
            bal += leg_pips(o);
            drop = drop.max(peak - bal);
            peak = peak.max(bal);
        }
        Risk { drop, peak_units }
    }
}

impl Score {
    fn add(&mut self, t: &Trade) {
        let p = leg_pips(t);
        let units = if t.units > 0.0 {
            t.units
        } else {
            t.legs as f64
        };
        if t.side == talyon_core::model::Side::Buy {
            self.long_nights += nights(t.opened_at, t.closed_at) * units;
        } else {
            self.short_nights += nights(t.opened_at, t.closed_at) * units;
        }
        self.trades += 1;
        self.net += p;
        if p > 0.0 {
            self.wins += 1;
            self.won += p;
        } else {
            self.lost += p;
        }
    }
    fn merge(&mut self, o: &Score) {
        self.trades += o.trades;
        self.wins += o.wins;
        self.net += o.net;
        self.won += o.won;
        self.lost += o.lost;
        self.long_nights += o.long_nights;
        self.short_nights += o.short_nights;
    }
    fn line(&self) -> String {
        let losses = self.trades - self.wins;
        let avg_win = if self.wins > 0 {
            self.won / self.wins as f64
        } else {
            0.0
        };
        let avg_loss = if losses > 0 {
            self.lost / losses as f64
        } else {
            0.0
        };
        let pf = if self.lost < 0.0 {
            self.won / -self.lost
        } else {
            0.0
        };
        format!(
            "{:>4} trades {:>7.0} net {:>3.0}% won  win {:>5.1} loss {:>6.1}  pf {:>4.2}",
            self.trades,
            self.net,
            if self.trades > 0 {
                self.wins as f64 * 100.0 / self.trades as f64
            } else {
                0.0
            },
            avg_win,
            avg_loss,
            pf
        )
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Channel {
    name: String,
    /// Per grid entry, per fold.
    folds: Vec<[Score; FOLDS]>,
    /// Per grid entry, over the whole history.
    #[serde(default)]
    risk: Vec<Risk>,
}

fn live_config(settings: &serde_json::Value, id: i64, name: &str) -> ChannelConfig {
    let live = settings
        .get("signal_channels")
        .and_then(|c| c.as_array())
        .and_then(|cs| {
            cs.iter()
                .find(|c| c.get("id").and_then(|i| i.as_i64()) == Some(id))
        })
        .and_then(|c| serde_json::from_value::<ChannelConfig>(c.clone()).ok());
    let profile = talyon_core::signals::profiles::for_channel(id, name);
    let mut cfg = live.unwrap_or_else(|| profile.clone());
    // Words the profile has learned since the live settings were saved.
    if cfg.dialect.aliases.is_empty() {
        cfg.dialect.aliases = profile.dialect.aliases;
    }
    // The ticks are gold. A bitcoin call priced against them would be nonsense.
    cfg.symbols = vec!["XAUUSD".into()];
    cfg.default_symbol = "XAUUSD".into();
    cfg
}

/// The traders a channel carries: each tag its reader puts on a call where
/// several post, or the channel as one trader.
fn trader_sources(_channel: i64) -> Vec<(Option<&'static str>, Option<&'static str>)> {
    vec![(None, None)]
}

/// Each forum topic replayed as its own channel on the gold ticks.
fn replay_profiles<S: Series + ?Sized>(
    msgs: &[Message],
    prices: &S,
    base: &ChannelConfig,
    spec: &SymbolSpec,
) -> Vec<Trade> {
    use talyon_core::signals::{profiles, topics};
    let key = |m: &Message| topics::channel_key(base.id, m.topic);
    let mut keys: Vec<i64> = msgs.iter().map(key).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut trades: Vec<Trade> = Vec::new();
    for k in keys {
        if profiles::watch_only(k) {
            continue;
        }
        let cfg = match profiles::topic_profile(base, k) {
            Some(mut p) => {
                for tag in p.sources.clone() {
                    if let Some(r) = base.source_rules.get(&tag) {
                        p.source_rules.insert(tag, r.clone());
                    }
                }
                p.mode = talyon_core::signals::Mode::Auto;
                p.symbols = vec!["XAUUSD".into()];
                p.default_symbol = "XAUUSD".into();
                p
            }
            None => ChannelConfig {
                id: k,
                ..base.clone()
            },
        };
        let mine: Vec<Message> = msgs.iter().filter(|m| key(m) == k).cloned().collect();
        trades.extend(replay_on(&mine, prices, &cfg, spec));
    }
    trades.sort_by_key(|t| (t.opened_at, t.message_id));
    trades
}

/// Follow only on R in both halves, a profit factor of 1.2, 30 trades, at
/// least 20 winners and a worst run smaller than the total won; watch on R
/// overall; skip otherwise.
fn verdict_of(s: &serde_json::Value, n: usize) -> &'static str {
    let (a, b) = (
        s["first_half_r"].as_f64().unwrap_or(0.0),
        s["second_half_r"].as_f64().unwrap_or(0.0),
    );
    let pf = s["profit_factor"].as_f64().unwrap_or(f64::INFINITY); // null: nothing lost
    let winners = s["win_pct"].as_f64().unwrap_or(0.0) / 100.0 * n as f64;
    let sum = s["sum_r"].as_f64().unwrap_or(a + b);
    let dd = s["max_drawdown_r"].as_f64().unwrap_or(0.0);
    let steady = winners >= 19.5 && dd < sum;
    if a > 0.0 && b > 0.0 && pf >= 1.2 && n >= 30 && steady {
        "follow"
    } else if a + b > 0.0 {
        "watch"
    } else {
        "skip"
    }
}

fn topic_key_for(_source: Option<&str>) -> i64 {
    0
}

fn short_channel(name: &str) -> String {
    name.into()
}

/// One position per call, the zone entered at `zone`, the exit by name, the
/// trader's replies followed or not. The house pip breakeven is out of reach,
/// so only the exit decides where the stop goes.
fn trader_config(base: &ChannelConfig, zone: ZoneEntry, exit: &str, follow: bool) -> ChannelConfig {
    let mut c = base.clone();
    // The grid measures what it names: no trader's own rules over it.
    c.source_rules.clear();
    c.mode = talyon_core::signals::Mode::Auto;
    c.zone_entry = zone;
    c.range_layers = 1;
    c.max_layers = 1;
    c.ladder_layers = 0;
    c.follow_management = follow;
    c.breakeven_at_pips = 1e9;
    c.breakeven_at_r = 0.0;
    c.after_breakeven = AfterBreakeven::Hold;
    c.take_profit_plan = Vec::new();
    let policy = |broker_target: usize, lock: Option<f64>| ExitPolicy {
        broker_target,
        lock_at_first_pips: lock,
        ladder: false,
        bank_total_pips: None,
        stagger_targets: false,
        to_last_target: false,
        at_first_target: AtFirstTarget::CloseAllButFirst,
        ladder_behind: 1,
    };
    c.exit = match exit {
        "tp1" => policy(1, None),
        "half_tp1_be_tp3" => {
            c.take_profit_plan = vec![Step {
                target: 1,
                close_pct: 50.0,
                stop_after: StopAfter::Breakeven,
            }];
            policy(3, None)
        }
        // The furthest target the call gives.
        "be_tp1_last" => policy(20, Some(0.0)),
        _ => policy(2, Some(0.0)),
    };
    c
}

/// Each trade's result in R against the call's own stop (the channel's
/// default stop where the call gave none), with when it opened.
///
/// The replay stamps that stop on the trade (`Trade::stop`); reading the
/// opening message again is only the fallback. The opening message is the
/// teaser when a full call completed one ("GOLD BUY NOW 4190", then the
/// block), and the teaser has no stop, so reading it measured R from the
/// default stop instead of the trader's.
fn r_results(
    trades: &[Trade],
    msgs: &[Message],
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
) -> Vec<(i64, f64)> {
    let pip = spec.pip_size();
    trades
        .iter()
        .filter_map(|t| {
            let m = msgs.iter().find(|m| m.id == t.message_id)?;
            let stop = t
                .stop
                .or_else(|| {
                    match talyon_core::signals::parse::read(
                        talyon_core::signals::topics::channel_key(cfg.id, m.topic),
                        &m.text,
                        &cfg.dialect,
                        &cfg.default_symbol,
                        t.entry,
                    ) {
                        talyon_core::signals::parse::Intent::Open(d) => d.stop.or(d.hard_stop),
                        _ => None,
                    }
                })
                .unwrap_or(t.entry - t.side.sign() * cfg.default_stop_pips * pip);
            let risk = (t.entry - stop).abs();
            // `Trade::pips` is already the basket's average per unit of lots
            // (replay divides by `units`), and `entry` the filled legs' average,
            // so this is R on the money that filled. Dividing by `units` again
            // shrank every basket whose deeper layers filled: those are mostly
            // the losers (price went toward the stop), so layered and split
            // entries scored far better than they traded.
            (risk > 0.0).then(|| (t.opened_at, t.pips * pip / risk))
        })
        .collect()
}

fn summary(rs: &[(i64, f64)], half: i64) -> serde_json::Value {
    let n = rs.len();
    let sum: f64 = rs.iter().map(|r| r.1).sum();
    let won: f64 = rs.iter().filter(|r| r.1 > 0.0).map(|r| r.1).sum();
    let lost: f64 = -rs.iter().filter(|r| r.1 < 0.0).map(|r| r.1).sum::<f64>();
    let mut sorted = rs.to_vec();
    sorted.sort_by_key(|r| r.0);
    let (mut run, mut peak, mut dd) = (0.0f64, 0.0f64, 0.0f64);
    for r in &sorted {
        run += r.1;
        peak = peak.max(run);
        dd = dd.max(peak - run);
    }
    let round = |x: f64| (x * 100.0).round() / 100.0;
    serde_json::json!({
        "filled": n,
        "win_pct": if n > 0 { round(100.0 * rs.iter().filter(|r| r.1 > 0.0).count() as f64 / n as f64) } else { 0.0 },
        "sum_r": round(sum),
        "avg_r": if n > 0 { round(sum / n as f64) } else { 0.0 },
        "profit_factor": if lost > 0.0 { Some(round(won / lost)) } else { None },
        "max_drawdown_r": round(dd),
        "first_half_r": round(rs.iter().filter(|r| r.0 < half).map(|r| r.1).sum()),
        "second_half_r": round(rs.iter().filter(|r| r.0 >= half).map(|r| r.1).sum()),
    })
}

/// How many calls the trader made in the period, read as the desk reads
/// them, against the price when each was posted.
fn count_calls(msgs: &[Message], ticks: &Ticks, cfg: &ChannelConfig) -> usize {
    use talyon_core::signals::parse::{Context, InContext, Intent, in_context, read};
    use talyon_core::signals::replay::{Quote, Series};
    let mut context = Context::default();
    msgs.iter().filter(|m| {
        let i = ticks.seek(m.at).min(ticks.count().saturating_sub(1));
        let reference = ticks.at(i).mid();
        let reader_id = talyon_core::signals::topics::channel_key(cfg.id, m.topic);
        let text = match in_context(reader_id, &m.text, &cfg.dialect, &cfg.default_symbol, reference, m.at, &mut context) {
            InContext::Skip => return false,
            InContext::ReadAs { text, .. } => text,
            InContext::AsWritten => m.text.clone(),
        };
        matches!(read(reader_id, &text, &cfg.dialect, &cfg.default_symbol, reference), Intent::Open(d) if cfg.follows(&d))
    }).count()
}

/// What every replay here charges, set once from the command line. Unset (the
/// tests), nothing is charged.
static COSTS: std::sync::OnceLock<Costs> = std::sync::OnceLock::new();

/// One channel replayed with this run's costs.
fn replay_on<S: Series + ?Sized>(
    messages: &[Message],
    prices: &S,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
) -> Vec<Trade> {
    replay_with(
        messages,
        prices,
        cfg,
        spec,
        COSTS.get().unwrap_or(&Costs {
            delay_secs: 0,
            commission_per_lot_per_side: 0.0,
            drop_edited_after_secs: None,
        }),
    )
}

/// The costs asked for: realistic unless `--ideal`; `--delay-secs N`,
/// `--commission PER_LOT_PER_SIDE` and `--keep-edited` change one each.
fn costs_from(args: &[String]) -> Costs {
    if args.iter().any(|a| a == "--ideal") {
        return Costs::default();
    }
    let mut c = Costs::realistic();
    if let Some(d) = arg(args, "--delay-secs").and_then(|d| d.parse::<i64>().ok()) {
        c.delay_secs = d.max(0);
    }
    if let Some(f) = arg(args, "--commission").and_then(|f| f.parse::<f64>().ok()) {
        c.commission_per_lot_per_side = f.max(0.0);
    }
    if args.iter().any(|a| a == "--keep-edited") {
        c.drop_edited_after_secs = None;
    }
    c
}

/// The broker's minimum stop distance in points: the desk's gold symbol
/// reports 20 (0.20). `--stops-level N` for another broker; none with `--ideal`.
fn stops_level_from(args: &[String]) -> i64 {
    if args.iter().any(|a| a == "--ideal") {
        return 0;
    }
    arg(args, "--stops-level")
        .and_then(|n| n.parse::<i64>().ok())
        .unwrap_or(20)
        .max(0)
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// `--print-apply BASE.json NAMES.json 0,5,17`: each money setting's
/// ChannelConfig over BASE, as the replay ran it, with whether the engine's
/// settings checks take it. tools/recommended_setups.py is checked against
/// this; NAMES (the money run's `.names.json`) proves the grid still lines up
/// with the run the indices came from.
fn print_apply(rest: &[String]) -> std::io::Result<()> {
    let [base, names, indices, ..] = rest else {
        eprintln!("--print-apply BASE.json NAMES.json i,j,k");
        std::process::exit(2);
    };
    let base: ChannelConfig =
        serde_json::from_str(&fs::read_to_string(base)?).map_err(std::io::Error::other)?;
    let names: Vec<String> =
        serde_json::from_str(&fs::read_to_string(names)?).map_err(std::io::Error::other)?;
    // By name, not position: the grid has grown since older runs, and a
    // setting's name says everything it sets.
    let grid: std::collections::HashMap<String, Knobs> = money_grid(&FOCUS_LOTS)
        .into_iter()
        .map(|k| (k.name(), k))
        .collect();
    let mut out = Vec::new();
    for i in indices
        .split(',')
        .map(|s| s.trim().parse::<usize>().expect("an index"))
    {
        let knobs = grid
            .get(&names[i])
            .unwrap_or_else(|| panic!("setting {i} ({}) is no longer in the grid", names[i]));
        let c = knobs.apply(&base);
        out.push(serde_json::json!({
            "index": i,
            "name": names[i],
            "config": c,
            "exit_rules": c.validate_exit_rules().err(),
            "entry_rules": c.validate_entry_rules().err(),
        }));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&out).map_err(std::io::Error::other)?
    );
    Ok(())
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == "--print-apply") {
        return print_apply(&args[at + 1..]);
    }
    let dir = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "data/signals".into());
    let tick_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "data/xauusd_ticks.csv".into());
    let settings_path = args
        .get(3)
        .cloned()
        .unwrap_or_else(|| "data/audit/settings.json".into());
    let threads: usize = arg(&args, "--threads")
        .and_then(|t| t.parse().ok())
        .unwrap_or(2)
        .max(1);
    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings_path)?).unwrap_or_default();
    let spec = SymbolSpec {
        reference_price: 4300.0,
        stops_level_points: stops_level_from(&args),
        ..SymbolSpec::xauusd()
    };
    let costs = *COSTS.get_or_init(|| costs_from(&args));
    eprintln!(
        "replay costs: {} s to act, {} a lot each side, stop level {} points, calls edited later than {:?} s dropped",
        costs.delay_secs,
        costs.commission_per_lot_per_side,
        spec.stops_level_points,
        costs.drop_edited_after_secs
    );

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();
    let mut inputs: Vec<(String, ChannelConfig, Vec<Message>)> = Vec::new();
    for f in &files {
        let (name, msgs) = read_messages(f)?;
        let id: i64 = f
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('_').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let base = live_config(&settings, id, &name);
        inputs.push((name, base, msgs));
    }
    let first_msg = inputs
        .iter()
        .filter_map(|(_, _, m)| m.first().map(|m| m.at))
        .min()
        .unwrap_or(0);
    let raw = read_tick_files(&tick_path, spec.point, (first_msg - 86_400) * 1000)?;
    let (Some(first), Some(last)) = (
        raw.first().map(|t| t.ms / 1000),
        raw.last().map(|t| t.ms / 1000),
    ) else {
        eprintln!("no ticks in {tick_path}");
        return Ok(());
    };
    let ticks = Ticks {
        ticks: &raw,
        point: spec.point,
    };
    // Messages after the last tick cannot be judged; leaving them in would
    // count every basket they open as closed at the final price.
    for (_, _, m) in inputs.iter_mut() {
        m.retain(|m| m.at <= last);
    }
    // Folds start when most channels are posting, not at the first tick: a
    // fold with a handful of trades in it chooses on noise.
    let mut starts: Vec<i64> = inputs
        .iter()
        .filter_map(|(_, _, m)| m.first().map(|m| m.at))
        .collect();
    starts.sort();
    let from = starts
        .get(starts.len() / 2)
        .copied()
        .unwrap_or(first)
        .max(first);
    let fold_of = |t: &Trade| {
        ((((t.opened_at - from).max(0) as f64) / ((last - from + 1) as f64)) * FOLDS as f64)
            as usize
    };

    // `--traders OUT.json`: every Telegram trader on its own -- each trader
    // of a channel where several post (SIGNAL FORUM, by the tag its reader
    // puts on each call), and each single-trader channel -- replayed over a
    // small grid of the settings that decide a followed call's result: where
    // a zone is entered, the exit, and whether the trader's replies are
    // followed. The setting is chosen on the first half of the period and
    // reported on the second. See docs/research/2026-11-11-deskalpha-backtest.md.
    if let Some(out) = arg(&args, "--traders") {
        // `--channels config/channels.json`: each trader's published rules
        // (`source_rules`) from there, where the desk's settings have none.
        let published: serde_json::Value = arg(&args, "--channels")
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut traders = Vec::new();
        for (name, base, msgs) in &inputs {
            // The live profiles are replayed on the settings as given: the
            // published rules below are for the "published" row only, and laid
            // over the profiles they would make that row of the profile too.
            let live_base = base.clone();
            let mut base = base.clone();
            if base.source_rules.is_empty() {
                let entry = published.as_object().and_then(|o| {
                    o.values()
                        .find(|c| c.get("id").and_then(|i| i.as_i64()) == Some(base.id))
                });
                if let Some(rules) = entry
                    .and_then(|c| c.get("source_rules"))
                    .and_then(|r| serde_json::from_value(r.clone()).ok())
                {
                    base.source_rules = rules;
                }
            }
            let base = &base;
            let msgs: Vec<Message> = msgs.iter().filter(|m| m.at >= first).cloned().collect();
            let (Some(from), Some(to)) = (msgs.first().map(|m| m.at), msgs.last().map(|m| m.at))
            else {
                continue;
            };
            // `--half UNIX`: one fixed split for every trader, so halves
            // compare across runs; otherwise the middle of the messages.
            let half = arg(&args, "--half")
                .and_then(|h| h.parse::<i64>().ok())
                .unwrap_or(from + (to - from) / 2);
            // What live runs: every topic on its own profile and cap.
            let profiled = replay_profiles(&msgs, &ticks, &live_base, &spec);
            for (source, label) in trader_sources(base.id) {
                let mut cfg = base.clone();
                cfg.sources = source.map(|s| vec![s.to_string()]).unwrap_or_default();
                let signals = count_calls(&msgs, &ticks, &cfg);
                let mut grid = Vec::new();
                for (entry, zone) in [
                    ("edge", ZoneEntry::NearEdge),
                    ("middle", ZoneEntry::Middle),
                    ("far", ZoneEntry::FarEdge),
                ] {
                    for exit in ["be_tp1_tp2", "tp1", "half_tp1_be_tp3", "be_tp1_last"] {
                        for follow in [false, true] {
                            let c = trader_config(&cfg, zone, exit, follow);
                            let rs =
                                r_results(&replay_on(&msgs, &ticks, &c, &spec), &msgs, &c, &spec);
                            grid.push((entry, exit, follow, rs));
                        }
                    }
                }
                // The comparable line for every trader: the middle of a zone,
                // breakeven at TP1, out at TP2, replies not followed.
                let baseline = &grid
                    .iter()
                    .find(|g| g.0 == "middle" && g.1 == "be_tp1_tp2" && !g.2)
                    .unwrap()
                    .3;
                let first_r =
                    |rs: &[(i64, f64)]| rs.iter().filter(|r| r.0 < half).map(|r| r.1).sum::<f64>();
                let best = grid
                    .iter()
                    .filter(|g| g.3.iter().filter(|r| r.0 < half).count() >= 5)
                    .max_by(|a, b| first_r(&a.3).total_cmp(&first_r(&b.3)));
                let display = match label {
                    Some(l) => format!("{} · {l}", short_channel(name)),
                    None => name.clone(),
                };
                let mut row = summary(baseline, half);
                row["channel_id"] = serde_json::json!(base.id);
                row["channel"] = serde_json::json!(name);
                row["source"] = serde_json::json!(source);
                row["name"] = serde_json::json!(display);
                row["archived"] = serde_json::json!(false);
                row["from"] = serde_json::json!(from);
                row["to"] = serde_json::json!(to);
                row["signals"] = serde_json::json!(signals);
                row["baseline"] = serde_json::json!({"entry": "middle", "exit": "be_tp1_tp2", "follow_management": false});
                let verdict = match best {
                    Some((entry, exit, follow, rs)) => {
                        let s = summary(rs, half);
                        row["best"] = serde_json::json!({"entry": entry, "exit": exit, "follow_management": follow,
                            "chosen_on": "first_half", "trades": s["filled"], "first_half_r": s["first_half_r"],
                            "second_half_r": s["second_half_r"], "second_half_trades": rs.iter().filter(|r| r.0 >= half).count(),
                            "profit_factor": s["profit_factor"], "sum_r": s["sum_r"]});
                        verdict_of(&s, rs.len())
                    }
                    None => "skip",
                };
                // The verdict the phone shows is for what runs: the trader's
                // live profile when he has one, not the best grid row.
                let verdict =
                    if talyon_core::signals::profiles::topic_profile(base, topic_key_for(source))
                        .is_some()
                    {
                        let mine: Vec<Trade> = profiled
                            .iter()
                            .filter(|t| t.source.as_deref() == source)
                            .cloned()
                            .collect();
                        let rs = r_results(&mine, &msgs, base, &spec);
                        let s = summary(&rs, half);
                        let v = verdict_of(&s, rs.len());
                        row["profile"] = s;
                        v
                    } else {
                        verdict
                    };
                row["verdict"] = serde_json::json!(verdict);
                // The trader's own published way (`source_rules`), replayed by
                // the same engine as live runs it: the channel's settings with
                // his rules laid over them.
                if cfg.rules_for(source).is_some() {
                    let mut c = cfg.clone();
                    c.mode = talyon_core::signals::Mode::Auto;
                    let rs = r_results(&replay_on(&msgs, &ticks, &c, &spec), &msgs, &c, &spec);
                    let mut s = summary(&rs, half);
                    s["rules"] = serde_json::to_value(cfg.rules_for(source)).unwrap_or_default();
                    row["published"] = s;
                }
                eprintln!("{display}: {verdict}");
                traders.push(row);
            }
        }
        let doc = serde_json::json!({"generated_by": "gd-config-fit --traders", "ticks": tick_path, "traders": traders});
        fs::write(
            &out,
            serde_json::to_string_pretty(&doc).map_err(std::io::Error::other)?,
        )?;
        return Ok(());
    }

    if let Some(want) = arg(&args, "--trades") {
        // `--as-is`: the channel exactly as its settings have it, not the
        // desk's running defaults laid over them. `--json`: one line per
        // trade with the call's own stop and trader, for working out R.
        let as_is = args.iter().any(|a| a == "--as-is");
        let json = args.iter().any(|a| a == "--json");
        for (name, base, msgs) in &inputs {
            if !name.to_lowercase().contains(&want.to_lowercase()) {
                continue;
            }
            let cfg = if as_is {
                base.clone()
            } else {
                running_now().apply(base)
            };
            // `--profiles`: each topic on its own live profile and cap.
            let profiles = args.iter().any(|a| a == "--profiles");
            let trades = if profiles {
                replay_profiles(msgs, &ticks, &cfg, &spec)
            } else {
                replay_on(msgs, &ticks, &cfg, &spec)
            };
            for t in trades {
                if json {
                    let call = msgs.iter().find(|m| m.id == t.message_id).map(|m| {
                        talyon_core::signals::parse::read(
                            talyon_core::signals::topics::channel_key(cfg.id, m.topic),
                            &m.text,
                            &cfg.dialect,
                            &cfg.default_symbol,
                            t.entry,
                        )
                    });
                    // The trade's own trader and stop: for a trade taken again
                    // ("Re enter") its message reads as no call, so the call's.
                    let (stop, source) = match call {
                        Some(talyon_core::signals::parse::Intent::Open(d)) => {
                            (t.stop.or(d.stop), t.source.clone().or(d.source))
                        }
                        _ => (t.stop, t.source.clone()),
                    };
                    println!(
                        "{}",
                        serde_json::json!({"channel": name, "message_id": t.message_id, "source": source,
                        "opened_at": t.opened_at, "closed_at": t.closed_at, "side": t.side, "entry": t.entry, "exit": t.exit,
                        "stop": stop, "pips": t.pips, "units": t.units, "legs": t.legs, "reason": t.reason, "worst": t.worst})
                    );
                    continue;
                }
                let text = msgs
                    .iter()
                    .find(|m| m.id == t.message_id)
                    .map(|m| m.text.replace('\n', " / "))
                    .unwrap_or_default();
                println!(
                    "{} {} {:?} entry {:.2} exit {:.2} legs {} pips {:>7.1} {:?} {}m | {}",
                    name,
                    t.opened_at,
                    t.side,
                    t.entry,
                    t.exit,
                    t.legs,
                    t.pips,
                    t.reason,
                    (t.closed_at - t.opened_at) / 60,
                    text.chars().take(120).collect::<String>()
                );
            }
        }
        return Ok(());
    }

    let scores_path =
        arg(&args, "--scores").unwrap_or_else(|| "data/audit/config-fit-scores.json".into());
    let grid = if args.iter().any(|a| a == "--search") {
        search_grid()
    } else if args.iter().any(|a| a == "--layering") {
        layering_grid()
    } else if args.iter().any(|a| a == "--scalp") {
        scalp_grid()
    } else if args.iter().any(|a| a == "--stagger") {
        stagger_grid()
    } else if args.iter().any(|a| a == "--matrix") {
        matrix_grid()
    } else if args.iter().any(|a| a == "--money") {
        match arg(&args, "--focus") {
            // `--focus FILE`: a JSON list of base names (focus_base), from an
            // earlier money run's leaders; only those, at every offset and lot.
            Some(file) => {
                let keep: std::collections::HashSet<String> =
                    serde_json::from_str(&fs::read_to_string(&file)?)
                        .map_err(std::io::Error::other)?;
                let grid: Vec<Knobs> = money_grid(&FOCUS_LOTS)
                    .into_iter()
                    .filter(|k| k.as_is || keep.contains(&focus_base(k)))
                    .collect();
                eprintln!(
                    "focused on {} base settings: {} settings",
                    keep.len(),
                    grid.len()
                );
                grid
            }
            None => money_grid(&MONEY_LOTS),
        }
    } else {
        grid()
    };
    // What runs now: the channel as configured where the grid has it, else
    // the older grids' fixed stand-in.
    let now_idx = grid
        .iter()
        .position(|k| k.as_is)
        .or_else(|| grid.iter().position(|k| *k == running_now()))
        .expect("what runs now is in the grid");
    // The names beside the scores, so the saved run explains itself.
    let names: Vec<String> = grid.iter().map(|k| k.name()).collect();
    fs::write(
        format!("{scores_path}.names.json"),
        serde_json::to_string(&names).map_err(std::io::Error::other)?,
    )?;
    // Every setting's rules, and the run's facts, for the money page.
    let knobs: Vec<serde_json::Value> = grid
        .iter()
        .map(|k| serde_json::json!({ "name": k.name(), "knobs": k }))
        .collect();
    fs::write(
        format!("{scores_path}.knobs.json"),
        serde_json::to_string(&knobs).map_err(std::io::Error::other)?,
    )?;
    let meta = serde_json::json!({
        "ticks": raw.len(), "first": first, "last": last, "from": from, "folds": FOLDS,
        "channels": inputs.iter().map(|(n, _, m)| serde_json::json!({ "name": n, "messages": m.len(),
            "first": m.first().map(|m| m.at), "last": m.last().map(|m| m.at) })).collect::<Vec<_>>(),
    });
    fs::write(
        format!("{scores_path}.meta.json"),
        serde_json::to_string(&meta).map_err(std::io::Error::other)?,
    )?;
    let started = std::time::Instant::now();
    let reuse = args.iter().any(|a| a == "--from-scores");
    // Work goes out a config at a time, not a channel at a time: one busy
    // channel held the last run for hours after the rest had finished.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let cells: Vec<std::sync::Mutex<([Score; FOLDS], Risk)>> = (0..inputs.len() * grid.len())
        .map(|_| std::sync::Mutex::new(([Score::default(); FOLDS], Risk::default())))
        .collect();
    let left: Vec<std::sync::atomic::AtomicUsize> = inputs
        .iter()
        .map(|_| std::sync::atomic::AtomicUsize::new(grid.len()))
        .collect();
    if !reuse {
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= cells.len() {
                            break;
                        }
                        let (c, k) = (i / grid.len(), i % grid.len());
                        let (name, base, msgs) = &inputs[c];
                        let mut per = [Score::default(); FOLDS];
                        let trades = replay_on(msgs, &ticks, &grid[k].apply(base), &spec);
                        for t in &trades {
                            per[fold_of(t).min(FOLDS - 1)].add(t);
                        }
                        *cells[i].lock().unwrap() = (per, Risk::of(&trades));
                        if left[c].fetch_sub(1, std::sync::atomic::Ordering::Relaxed) == 1 {
                            eprintln!(
                                "{name}: {} configs in {:.0}s",
                                grid.len(),
                                started.elapsed().as_secs_f64()
                            );
                        }
                    }
                });
            }
        });
    }
    let channels: Vec<Channel> = if reuse {
        // Every score from the last run, so a new question costs seconds
        // rather than another pass over fifty million ticks.
        serde_json::from_str(&fs::read_to_string(&scores_path)?).map_err(std::io::Error::other)?
    } else {
        let channels: Vec<Channel> = inputs
            .iter()
            .enumerate()
            .map(|(c, (name, _, _))| Channel {
                name: name.clone(),
                folds: (0..grid.len())
                    .map(|k| cells[c * grid.len() + k].lock().unwrap().0)
                    .collect(),
                risk: (0..grid.len())
                    .map(|k| cells[c * grid.len() + k].lock().unwrap().1)
                    .collect(),
            })
            .collect();
        fs::write(
            &scores_path,
            serde_json::to_string(&channels).map_err(std::io::Error::other)?,
        )?;
        channels
    };

    let total = |c: &Channel, k: usize, range: std::ops::Range<usize>| {
        let mut s = Score::default();
        for f in range {
            s.merge(&c.folds[k][f]);
        }
        s
    };
    let pooled = |k: usize, range: std::ops::Range<usize>| {
        let mut s = Score::default();
        for c in &channels {
            s.merge(&total(c, k, range.clone()));
        }
        s
    };

    println!(
        "{} ticks, {} channels, {} configs, {FOLDS} folds, spread paid on every fill, results in leg-pips\n",
        raw.len(),
        channels.len(),
        grid.len()
    );

    println!(
        "== whole history, every channel together, best 30 (in-sample: read the shape, not the winner)"
    );
    let mut rows: Vec<(usize, Score)> = (0..grid.len()).map(|k| (k, pooled(k, 0..FOLDS))).collect();
    rows.sort_by(|a, b| b.1.net.partial_cmp(&a.1.net).unwrap());
    for (k, s) in rows.iter().take(30) {
        println!("  {:<58} {}", grid[*k].name(), s.line());
    }
    let rank = rows.iter().position(|(k, _)| *k == now_idx).unwrap_or(0) + 1;
    println!("  ...");
    println!(
        "  {:<58} {}  <- running now, rank {rank} of {}",
        grid[now_idx].name(),
        pooled(now_idx, 0..FOLDS).line(),
        grid.len()
    );

    // Each setting on its own: the best whole-history result with it fixed.
    // A setting that matters shows a wide gap between its values.
    println!("\n== each setting, best result with that value fixed");
    let best_with = |f: &dyn Fn(&Knobs) -> bool| {
        rows.iter()
            .find(|(k, _)| f(&grid[*k]))
            .map(|(k, s)| format!("{} ({})", s.line(), grid[*k].name()))
            .unwrap_or_default()
    };
    println!("  stop stated only  {}", best_with(&|k| k.require_stop));
    println!("  any stop          {}", best_with(&|k| !k.require_stop));
    println!("  3 layers          {}", best_with(&|k| k.layers == 3));
    println!("  1 layer           {}", best_with(&|k| k.layers == 1));
    for bt in 0..7 {
        println!(
            "  broker tp {bt}       {}",
            best_with(&|k| k.exit.broker_target == bt)
        );
    }
    for lock in [None, Some(5.0), Some(10.0), Some(20.0), Some(30.0)] {
        println!(
            "  lock {:<12} {}",
            format!("{lock:?}"),
            best_with(&|k| k.exit.lock_at_first_pips == lock)
        );
    }
    println!("  ladder on         {}", best_with(&|k| k.exit.ladder));
    println!("  ladder off        {}", best_with(&|k| !k.exit.ladder));
    for (i, plan) in PLANS.iter().enumerate() {
        println!(
            "  plan {i}            {}",
            best_with(&|k| !k.as_is && k.plan == *plan)
        );
    }
    for zone in [ZoneEntry::NearEdge, ZoneEntry::Middle, ZoneEntry::FarEdge] {
        println!(
            "  1 layer, {:<8} {}",
            format!("{zone:?}"),
            best_with(&|k| !k.as_is && k.layers == 1 && k.zone == zone)
        );
    }
    for offset in [0.0, 15.0, 30.0, 50.0] {
        println!(
            "  offset {offset:<10} {}",
            best_with(&|k| !k.as_is && k.offset == offset)
        );
    }

    // What each single change to what runs now does, fold by fold. A change
    // worth making helps in most folds, not only in the total.
    let fold_line = |k: usize| {
        (0..FOLDS)
            .map(|f| format!("{:>7.0}", pooled(k, f..f + 1).net))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let better_folds = |k: usize| {
        (0..FOLDS)
            .filter(|f| pooled(k, *f..*f + 1).net > pooled(now_idx, *f..*f + 1).net)
            .count()
    };
    println!("\n== one change to what runs now, net per fold");
    println!(
        "  {:<58} {}  total {:>7.0}",
        "running now",
        fold_line(now_idx),
        pooled(now_idx, 0..FOLDS).net
    );
    let now = grid[now_idx];
    // Against the channel as configured there is no single knob to change:
    // each channel runs its own settings.
    for (k, g) in grid.iter().enumerate().filter(|_| !now.as_is) {
        let changes = [
            g.require_stop != now.require_stop,
            g.layers != now.layers,
            g.exit.broker_target != now.exit.broker_target,
            g.exit.lock_at_first_pips != now.exit.lock_at_first_pips,
            g.exit.ladder != now.exit.ladder,
            g.manage != now.manage,
            g.ladder != now.ladder,
            g.weights != now.weights,
        ]
        .iter()
        .filter(|c| **c)
        .count();
        if changes == 1 {
            println!(
                "  {:<58} {}  total {:>7.0}  better in {}/{FOLDS}",
                g.name(),
                fold_line(k),
                pooled(k, 0..FOLDS).net,
                better_folds(k)
            );
        }
    }
    println!("\n== the best 10 over the whole history, net per fold");
    for (k, _) in rows.iter().take(10) {
        println!(
            "  {:<58} {}  better in {}/{FOLDS}",
            grid[*k].name(),
            fold_line(*k),
            better_folds(*k)
        );
    }

    println!("\n== walk-forward, one config for every channel");
    let mut chosen_oos = Score::default();
    let mut now_oos = Score::default();
    for f in 2..FOLDS {
        let best = (0..grid.len())
            .max_by(|a, b| {
                pooled(*a, 0..f)
                    .net
                    .partial_cmp(&pooled(*b, 0..f).net)
                    .unwrap()
            })
            .unwrap();
        let got = pooled(best, f..f + 1);
        let base = pooled(now_idx, f..f + 1);
        println!("  fold {f}: chose {:<58} {}", grid[best].name(), got.line());
        println!(
            "  fold {f}: now   {:<58} {}",
            grid[now_idx].name(),
            base.line()
        );
        chosen_oos.merge(&got);
        now_oos.merge(&base);
    }
    println!("  out of sample, chosen:      {}", chosen_oos.line());
    println!("  out of sample, running now: {}", now_oos.line());

    println!("\n== walk-forward, each channel choosing its own");
    let mut all_got = Score::default();
    let mut all_now = Score::default();
    for c in &channels {
        let mut got = Score::default();
        let mut base = Score::default();
        let mut picks = Vec::new();
        for f in 2..FOLDS {
            let best = (0..grid.len())
                .max_by(|a, b| {
                    total(c, *a, 0..f)
                        .net
                        .partial_cmp(&total(c, *b, 0..f).net)
                        .unwrap()
                })
                .unwrap();
            picks.push(grid[best].name());
            got.merge(&c.folds[best][f]);
            base.merge(&c.folds[now_idx][f]);
        }
        all_got.merge(&got);
        all_now.merge(&base);
        let whole = (0..grid.len())
            .max_by(|a, b| {
                total(c, *a, 0..FOLDS)
                    .net
                    .partial_cmp(&total(c, *b, 0..FOLDS).net)
                    .unwrap()
            })
            .unwrap();
        println!("  {}", c.name);
        println!("    chosen   {}", got.line());
        println!("    now      {}", base.line());
        println!(
            "    best all {}  ({})",
            total(c, whole, 0..FOLDS).line(),
            grid[whole].name()
        );
        println!("    picks    {}", picks.join(" | "));
    }
    println!("  every channel, own choice: {}", all_got.line());
    println!("  every channel, now:        {}", all_now.line());

    // The two most recent folds on their own: is anything positive on the
    // latest data it was not chosen on? The walk-forward pick for each fold
    // was chosen on the folds before it only. The best on these two folds is
    // chosen looking at them, so it is hindsight, shown only for scale.
    let recent = FOLDS - 2..FOLDS;
    println!(
        "\n== the recent two folds ({}-{}), per channel: walk-forward pick, now, and the best in hindsight",
        recent.start,
        recent.end - 1
    );
    println!(
        "  {:<34} {:>9} {:>9} {:>9}  positive out of sample?",
        "channel", "chosen", "now", "hindsight"
    );
    let mut recent_got = Score::default();
    let mut recent_now = Score::default();
    for c in &channels {
        let mut got = Score::default();
        let mut picks = Vec::new();
        for f in recent.clone() {
            let best = (0..grid.len())
                .max_by(|a, b| {
                    total(c, *a, 0..f)
                        .net
                        .partial_cmp(&total(c, *b, 0..f).net)
                        .unwrap()
                })
                .unwrap();
            got.merge(&c.folds[best][f]);
            picks.push(grid[best].name());
        }
        let now_s = total(c, now_idx, recent.clone());
        let hindsight = (0..grid.len())
            .max_by(|a, b| {
                total(c, *a, recent.clone())
                    .net
                    .partial_cmp(&total(c, *b, recent.clone()).net)
                    .unwrap()
            })
            .unwrap();
        recent_got.merge(&got);
        recent_now.merge(&now_s);
        println!(
            "  {:<34} {:>9.0} {:>9.0} {:>9.0}  {}  (picks: {}; hindsight: {})",
            c.name.chars().take(34).collect::<String>(),
            got.net,
            now_s.net,
            total(c, hindsight, recent.clone()).net,
            match (got.net > 0.0, now_s.net > 0.0) {
                (true, true) => "yes: the pick and now",
                (true, false) => "yes: the pick",
                (false, true) => "yes: now only",
                (false, false) => "no",
            },
            picks.join(" | "),
            grid[hindsight].name()
        );
    }
    println!("  every channel, picks: {}", recent_got.line());
    println!("  every channel, now:   {}", recent_now.line());

    if let Some(out) = arg(&args, "--trades-out") {
        write_trades(
            &out, &grid, &channels, &inputs, &ticks, &spec, &fold_of, from, last,
        )?;
    }
    Ok(())
}

/// Per channel, the settings worth a money question: the channel as
/// configured, each fold's walk-forward pick, the best over everything, the
/// best with a partial plan, the most often right of the profitable ones,
/// and the next best few. A setting with a partial plan brings its other
/// lot sizes, which trade differently.
fn shortlist(
    grid: &[Knobs],
    total: &dyn Fn(usize, std::ops::Range<usize>) -> Score,
) -> Vec<(usize, Vec<String>)> {
    let mut picks: Vec<(usize, String)> = Vec::new();
    if let Some(k) = grid.iter().position(|k| k.as_is) {
        picks.push((k, "as configured".into()));
    }
    let best_in = |range: std::ops::Range<usize>, keep: &dyn Fn(usize) -> bool| {
        (0..grid.len()).filter(|k| keep(*k)).max_by(|a, b| {
            total(*a, range.clone())
                .net
                .partial_cmp(&total(*b, range.clone()).net)
                .unwrap()
        })
    };
    for f in 2..FOLDS {
        if let Some(k) = best_in(0..f, &|_| true) {
            picks.push((k, format!("walk-forward pick for fold {f}")));
        }
    }
    if let Some(k) = best_in(0..FOLDS, &|_| true) {
        picks.push((k, "best over all the history".into()));
    }
    if let Some(k) = best_in(0..FOLDS, &|k| !grid[k].plan.is_empty()) {
        picks.push((k, "best with partial closes".into()));
    }
    let rate = |k: usize| {
        let s = total(k, 0..FOLDS);
        if s.trades >= 10 && s.net > 0.0 {
            s.wins as f64 / s.trades as f64
        } else {
            -1.0
        }
    };
    if let Some(k) = (0..grid.len())
        .filter(|k| rate(*k) > 0.0)
        .max_by(|a, b| rate(*a).partial_cmp(&rate(*b)).unwrap())
    {
        picks.push((k, "wins most often while profitable".into()));
    }
    let mut ranked: Vec<usize> = (0..grid.len()).collect();
    ranked.sort_by(|a, b| {
        total(*b, 0..FOLDS)
            .net
            .partial_cmp(&total(*a, 0..FOLDS).net)
            .unwrap()
    });
    for k in ranked.into_iter().take(4) {
        picks.push((k, "among the best over all the history".into()));
    }
    let mut out: Vec<(usize, Vec<String>)> = Vec::new();
    for (k, why) in picks {
        let siblings: Vec<usize> = if grid[k].plan.is_empty() {
            vec![k]
        } else {
            (0..grid.len())
                .filter(|j| {
                    Knobs {
                        lot: grid[k].lot,
                        ..grid[*j]
                    } == grid[k]
                })
                .collect()
        };
        for j in siblings {
            let why = if j == k {
                why.clone()
            } else {
                format!("{why} (at another lot size)")
            };
            match out.iter_mut().find(|(o, _)| *o == j) {
                Some((_, whys)) => whys.push(why),
                None => out.push((j, vec![why])),
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn write_trades(
    path: &str,
    grid: &[Knobs],
    channels: &[Channel],
    inputs: &[(String, ChannelConfig, Vec<Message>)],
    ticks: &Ticks,
    spec: &SymbolSpec,
    fold_of: &dyn Fn(&Trade) -> usize,
    from: i64,
    last: i64,
) -> std::io::Result<()> {
    let mut out = Vec::new();
    for (c, (name, base, msgs)) in channels.iter().zip(inputs) {
        let total = |k: usize, range: std::ops::Range<usize>| {
            let mut s = Score::default();
            for f in range {
                s.merge(&c.folds[k][f]);
            }
            s
        };
        let picks: Vec<usize> = (2..FOLDS)
            .map(|f| {
                (0..grid.len())
                    .max_by(|a, b| {
                        total(*a, 0..f)
                            .net
                            .partial_cmp(&total(*b, 0..f).net)
                            .unwrap()
                    })
                    .unwrap()
            })
            .collect();
        let setups: Vec<serde_json::Value> = shortlist(grid, &total)
            .into_iter()
            .map(|(k, why)| {
                // [opened, closed, side, pips across the legs, units, worst, legs, reason, fold]
                let trades: Vec<serde_json::Value> =
                    replay_on(msgs, ticks, &grid[k].apply(base), spec)
                        .iter()
                        .map(|t| {
                            serde_json::json!([
                                t.opened_at,
                                t.closed_at,
                                if t.side == talyon_core::model::Side::Buy {
                                    1
                                } else {
                                    -1
                                },
                                (leg_pips(t) * 10.0).round() / 10.0,
                                t.units,
                                (t.worst * 10.0).round() / 10.0,
                                t.legs,
                                format!("{:?}", t.reason).to_lowercase(),
                                fold_of(t).min(FOLDS - 1),
                                (t.entry * 100.0).round() / 100.0
                            ])
                        })
                        .collect();
                serde_json::json!({ "config": k, "why": why, "trades": trades })
            })
            .collect();
        eprintln!("{}: {} setups written", name, setups.len());
        out.push(serde_json::json!({ "name": name, "picks": picks, "setups": setups }));
    }
    let knobs: Vec<serde_json::Value> = grid
        .iter()
        .map(|k| serde_json::json!({ "name": k.name(), "knobs": k }))
        .collect();
    let doc = serde_json::json!({
        "folds": FOLDS,
        "from": from,
        "last": last,
        "configs": knobs,
        "channels": out,
    });
    fs::write(
        path,
        serde_json::to_string(&doc).map_err(std::io::Error::other)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use talyon_core::model::Side;
    use talyon_core::signals::replay::Exit;

    fn trade(entry: f64, pips: f64, units: f64, stop: Option<f64>) -> Trade {
        Trade {
            message_id: 1,
            opened_at: 100,
            closed_at: 200,
            side: Side::Buy,
            entry,
            exit: entry,
            legs: units as usize,
            units,
            pips,
            reason: Exit::Stop,
            worst: 0.0,
            source: None,
            stop,
        }
    }

    fn teaser() -> Vec<Message> {
        vec![Message {
            edited: None,
            id: 1,
            at: 100,
            reply_to: None,
            text: "GOLD BUY NOW 4190".into(),
            topic: Some(17),
        }]
    }

    #[test]
    fn a_layered_basket_stopped_out_is_one_r_not_a_quarter() {
        // Four layers filled, all stopped: the basket's average is 100 pips
        // under its average entry, which is 10 USD above the stop.
        let cfg = ChannelConfig::new(-1001000000001, "SIGNAL FORUM");
        let rs = r_results(
            &[trade(4190.0, -100.0, 4.0, Some(4180.0))],
            &teaser(),
            &cfg,
            &SymbolSpec::xauusd(),
        );
        assert_eq!(rs.len(), 1);
        assert!(
            (rs[0].1 + 1.0).abs() < 1e-9,
            "a full stop-out is -1R whatever the layer count, got {}",
            rs[0].1
        );
    }

    #[test]
    fn r_is_measured_from_the_stop_the_trade_carries_not_the_teasers_default() {
        // The opening message is a teaser with no stop; the replay stamped
        // the full call's stop (4180) on the trade. 50 pips won on a 100 pip
        // stop is half an R, not 50 over the default stop.
        let mut cfg = ChannelConfig::new(-1001000000001, "SIGNAL FORUM");
        cfg.default_stop_pips = 400.0;
        let rs = r_results(
            &[trade(4190.0, 50.0, 1.0, Some(4180.0))],
            &teaser(),
            &cfg,
            &SymbolSpec::xauusd(),
        );
        assert!((rs[0].1 - 0.5).abs() < 1e-9, "got {}", rs[0].1);
    }

    #[test]
    #[ignore = "needs channel profiles from a private brand pack"]
    fn a_replayed_four_layer_call_that_runs_to_its_stop_scores_about_minus_one_r() {
        // A layering rule: four layers every 10 pips. All four fill, then
        // price runs through the stop. Before the fix this scored about
        // -0.25R, because R divided the per-unit pips by the units again.
        use talyon_core::signals::replay::{Bar, replay};
        use talyon_core::signals::source_rules::{LayerRule, SourceRules};
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let mut c = ChannelConfig {
            lots_per_100: 0.0,
            ..ChannelConfig::new(-1001000000001, "SIGNAL FORUM")
        };
        c.mode = talyon_core::signals::Mode::Auto;
        c.range_layers = 1;
        c.max_layers = 1;
        c.symbols = vec!["XAUUSD".into()];
        c.source_rules.insert(
            "numbered".into(),
            SourceRules {
                layers: Some(LayerRule {
                    count: 4,
                    spacing_pips: 10.0,
                }),
                ..Default::default()
            },
        );
        let call = "1. GOLD BUY SETUP

Gold Buy Zone 4190 - 4185

SL : 4180

TP1 : 4200
TP2 : 4205";
        let msgs = vec![Message {
            edited: None,
            id: 10,
            at: 30,
            reply_to: Some(8),
            text: call.into(),
            topic: Some(8),
        }];
        let bars = [
            bar(0, 4195.0, 4194.0, 4195.0),
            bar(60, 4195.0, 4186.0, 4187.0),
            bar(120, 4187.0, 4178.0, 4179.0),
        ];
        let spec = SymbolSpec::xauusd();
        let trades = replay(&msgs, &bars, &c, &spec);
        assert_eq!((trades.len(), trades[0].legs), (1, 4), "{trades:?}");
        let rs = r_results(&trades, &msgs, &c, &spec);
        assert!(
            rs[0].1 < -0.9 && rs[0].1 > -1.3,
            "a full stop-out is about -1R, got {} from {:?}",
            rs[0].1,
            trades[0]
        );
    }

    /// Fault 5: a topic is replayed on its live profile, not the group row.
    #[test]
    #[ignore = "needs channel profiles from a private brand pack"]
    fn a_topic_replays_on_its_live_profile_and_rules_in_the_settings_lay_over_it() {
        use talyon_core::signals::replay::Bar;
        use talyon_core::signals::source_rules::{LayerRule, SourceRules};
        let bar = |time, high, low, close| Bar {
            time,
            open: close,
            high,
            low,
            close,
        };
        let call = "1. GOLD BUY SETUP

Gold Buy Zone 4190 - 4185

SL : 4180

TP1 : 4200
TP2 : 4205";
        // 09:00 UTC (inside London/NY 08:00-17:00 UK session).
        let base = 9 * 3600;
        let msgs = vec![
            Message {
                edited: None,
                id: 10,
                at: base + 30,
                reply_to: Some(8),
                text: call.into(),
                topic: Some(8),
            },
            Message {
                edited: None,
                id: 11,
                at: base + 30,
                reply_to: None,
                text: call.into(),
                topic: Some(7301),
            },
        ];
        let bars = [
            bar(base, 4195.0, 4194.0, 4195.0),
            bar(base + 60, 4195.0, 4184.5, 4189.0),
            bar(base + 120, 4200.5, 4189.0, 4200.0),
            bar(base + 180, 4206.0, 4200.0, 4205.5),
            bar(base + 240, 4206.0, 4205.0, 4205.5),
        ];
        let spec = SymbolSpec::xauusd();
        let mut group = ChannelConfig {
            lots_per_100: 0.0,
            ..ChannelConfig::new(-1001000000001, "SIGNAL FORUM")
        };
        group.mode = talyon_core::signals::Mode::Off;
        let trades = replay_profiles(&msgs, &bars[..], &group, &spec);
        // A layering profile: active in London/NY (08:00-17:00 UK), 5 layers across the zone,
        // close worst entries first, partial at TP1 + runner. The watched topic (7301) places nothing.
        assert_eq!(trades.len(), 1, "{trades:?}");
        assert_eq!(trades[0].message_id, 10);
        assert_eq!(
            trades[0].legs, 5,
            "the 5-layer profile, got {:?}",
            trades[0]
        );
        assert!(
            trades[0].exit >= 4200.0 && trades[0].exit <= 4206.0,
            "TP1/TP2 ladder exit, got {:?}",
            trades[0]
        );
        // Outside that London/NY session (midnight UTC): blocked by active-session filter.
        let night_msgs = vec![Message {
            edited: None,
            id: 12,
            at: 30,
            reply_to: Some(8),
            text: call.into(),
            topic: Some(8),
        }];
        let night_bars = [
            bar(0, 4195.0, 4194.0, 4195.0),
            bar(60, 4195.0, 4184.5, 4189.0),
            bar(120, 4200.5, 4189.0, 4200.0),
        ];
        assert!(
            replay_profiles(&night_msgs, &night_bars[..], &group, &spec).is_empty(),
            "midnight entry must be skipped"
        );
        // His rules in the settings replace his profile's.
        group.source_rules.insert(
            "numbered".into(),
            SourceRules {
                layers: Some(LayerRule {
                    count: 4,
                    spacing_pips: 10.0,
                }),
                ..Default::default()
            },
        );
        let trades = replay_profiles(&msgs, &bars[..], &group, &spec);
        assert_eq!(trades[0].legs, 4, "{trades:?}");
    }

    #[test]
    fn replays_are_realistic_unless_asked_otherwise() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(costs_from(&args(&[])), Costs::realistic());
        assert_eq!(stops_level_from(&args(&[])), 20);
        assert_eq!(costs_from(&args(&["--ideal"])), Costs::default());
        assert_eq!(stops_level_from(&args(&["--ideal"])), 0);
        let c = costs_from(&args(&[
            "--delay-secs",
            "5",
            "--commission",
            "0",
            "--keep-edited",
        ]));
        assert_eq!(
            c,
            Costs {
                delay_secs: 5,
                commission_per_lot_per_side: 0.0,
                drop_edited_after_secs: None
            }
        );
    }

    #[test]
    #[ignore = "needs channel profiles from a private brand pack"]
    fn every_deskalpha_trader_maps_to_a_set_up_topic() {
        let group = ChannelConfig::new(-1001000000001, "SIGNAL FORUM");
        for (source, _) in trader_sources(-1001000000001) {
            assert!(
                talyon_core::signals::profiles::topic_profile(&group, topic_key_for(source))
                    .is_some(),
                "{source:?}"
            );
        }
    }
}
