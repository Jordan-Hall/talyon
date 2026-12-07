//! Each trader's own way of trading, in a channel where several post.
//!
//! Several traders can post in one forum, each with their own way of taking
//! calls: one entry, with a second only when told; the zone layered every few
//! pips; two limits across the zone and scaling out; breakeven once TP1
//! prints. The channel's single settings cannot say all of those, so it keeps
//! `source_rules`: for a trader (by the tag its reader puts on his calls),
//! the settings that differ from the channel's.
//!
//! The rules do not add a second engine. `ChannelConfig::for_source` lays a
//! trader's rules over the channel's own settings and hands back an ordinary
//! `ChannelConfig`, which the planner, the basket manager and the replay use
//! exactly as they use any channel's. The one rule that needs memory -- step
//! away for a few hours after two losses -- is `cooling_off`, a pure function
//! of the trader's closed results that live and the replay both call.
//!
//! Every field is optional and an empty map is left out of the JSON, so a
//! channel without rules reads, plans and saves exactly as it always has.

use serde::{Deserialize, Serialize};

use super::take_profit::{self, Step, StopAfter};
use super::{AfterBreakeven, ChannelConfig, ZoneEntry};

/// Where the entries go in a posted zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryRule {
    /// One limit at the edge price reaches first.
    Edge,
    /// One limit halfway.
    Middle,
    /// One limit at the deep edge: the best price, the one most often missed.
    Far,
    /// Two limits, one at each edge ("split across two limits").
    Split,
}

/// Lay this many entries, this far apart, from the first.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LayerRule {
    pub count: usize,
    /// Zero, or left out, keeps the zone's own spacing.
    #[serde(default)]
    pub spacing_pips: f64,
}

/// When the stop goes to the entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct BreakevenRule {
    /// Once TP1 prints.
    #[serde(default)]
    pub at_tp1: bool,
    /// Once the trade is this many pips up, whether or not TP1 has printed
    /// ("after TP1, or 50-70 pips in profit"). None: no pip trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_pips: Option<f64>,
}

/// What is left after the partials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runner {
    /// Rides to the furthest target the call gives, the stop where breakeven
    /// left it.
    LastTarget,
    /// Rides to the furthest target, the stop stepping up behind each target
    /// as the next one prints.
    Ladder,
    /// No take-profit at all: the stop steps up behind each target and then
    /// trails price, so a move past the last target is still ridden.
    Trail,
}

/// A share taken off at a target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Partial {
    /// The posted target, counting from 1.
    pub target: usize,
    /// Per cent of the whole position.
    pub close_pct: f64,
}

/// How the trade comes off.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExitRule {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partials: Vec<Partial>,
    /// None leaves the rest to the channel's own take-profit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<Runner>,
    /// The trail distance for an open runner. None: the channel's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trail_pips: Option<f64>,
}

/// Take no new trades for some hours after a run of losses.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoolOff {
    pub losses: u32,
    pub hours: f64,
}

/// Active trading hours in UK (London, BST-aware) time: `[start_hour, end_hour)`.
/// Supports overnight wrap when `start_hour > end_hour` (e.g. `7..4` = 07:00–04:00 UK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveHours {
    pub start_hour: u8,
    pub end_hour: u8,
}

/// One trader's rules. Every field left out keeps the channel's own setting.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone_entry: Option<EntryRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<LayerRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_stop_pips: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakeven: Option<BreakevenRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<ExitRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_management: Option<bool>,
    /// One entry per call; a second only when the trader says to layer, at
    /// the price given.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layer_only_when_told: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cool_off: Option<CoolOff>,
    /// Active session window in UK time (London, BST-aware). Calls outside
    /// this window are refused; open trades are still managed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<ActiveHours>,
    /// Maximum new trades taken per UTC day for this trader (e.g. 8 a day).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_trades_per_day: Option<u32>,
    /// When partially closing a multi-layer basket, close the worst-priced
    /// filled entries first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close_worst_first: bool,
    /// How long an unfilled limit waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_ttl_minutes: Option<u32>,
    /// A one-line call with no stop yet is taken at market on
    /// the default stop, whatever the channel says of stated stops; the block
    /// that follows completes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub take_bare_calls: bool,
}

/// No breakeven by pips: the trigger the channel file uses for "off".
const NO_PIP_BREAKEVEN: f64 = 100_000.0;

impl SourceRules {
    /// The channel's settings with these rules laid over them.
    pub fn apply(&self, cfg: &mut ChannelConfig) {
        if let Some(entry) = self.zone_entry {
            cfg.ladder_layers = 0;
            cfg.layer_gap_pips = 0.0;
            match entry {
                EntryRule::Split => cfg.range_layers = 2,
                one => {
                    cfg.range_layers = 1;
                    cfg.zone_entry = match one {
                        EntryRule::Edge => ZoneEntry::NearEdge,
                        EntryRule::Far => ZoneEntry::FarEdge,
                        _ => ZoneEntry::Middle,
                    };
                }
            }
        }
        if let Some(l) = self.layers {
            let count = l.count.max(1);
            cfg.range_layers = count;
            cfg.ladder_layers = if count > 1 { count } else { 0 };
            cfg.layer_gap_pips = l.spacing_pips.max(0.0);
        }
        if self.layer_only_when_told {
            cfg.range_layers = 1;
            cfg.ladder_layers = 0;
            cfg.layer_gap_pips = 0.0;
            cfg.accept_relayers = true;
            // Room for a called layer.
            cfg.max_layers = cfg.max_layers.max(2);
        }
        cfg.max_layers = cfg.max_layers.max(cfg.range_layers).max(cfg.ladder_layers);
        if let Some(stop) = self.max_stop_pips {
            cfg.max_stop_pips = stop;
        }
        if self.take_bare_calls {
            cfg.require_stated_stop = false;
        }
        if let Some(be) = self.breakeven {
            cfg.exit.lock_at_first_pips = be.at_tp1.then_some(0.0);
            cfg.breakeven_at_pips = be.at_pips.unwrap_or(NO_PIP_BREAKEVEN);
            cfg.breakeven_at_r = 0.0;
            cfg.breakeven_on_total = false;
            cfg.after_breakeven = AfterBreakeven::Hold;
        }
        if let Some(exit) = &self.exit {
            if !exit.partials.is_empty() {
                cfg.take_profit_plan = exit
                    .partials
                    .iter()
                    .map(|p| Step {
                        target: p.target,
                        close_pct: p.close_pct,
                        stop_after: StopAfter::Keep,
                    })
                    .collect();
                // A share per target and a share per layer cannot both be had.
                cfg.exit.stagger_targets = false;
            }
            match exit.runner {
                None => {}
                Some(Runner::LastTarget) => {
                    cfg.exit.to_last_target = true;
                    cfg.exit.ladder = false;
                }
                Some(Runner::Ladder) => {
                    cfg.exit.to_last_target = true;
                    cfg.exit.ladder = true;
                }
                Some(Runner::Trail) => {
                    cfg.exit.to_last_target = false;
                    cfg.exit.broker_target = 0;
                    cfg.exit.ladder = true;
                    cfg.after_breakeven = AfterBreakeven::Trail;
                    cfg.trail_pips = exit.trail_pips.unwrap_or(cfg.trail_pips);
                    cfg.trail_r = 0.0;
                    // The trail starts from breakeven; with no pip trigger it
                    // starts once the trade is a trail's width up.
                    if cfg.breakeven_at_pips >= NO_PIP_BREAKEVEN || cfg.breakeven_at_r > 0.0 {
                        cfg.breakeven_at_pips = cfg.trail_pips;
                        cfg.breakeven_at_r = 0.0;
                    }
                }
            }
        }
        if let Some(follow) = self.follow_management {
            cfg.follow_management = follow;
        }
        if let Some(ttl) = self.pending_ttl_minutes {
            cfg.pending_ttl_minutes = ttl;
        }
        if self.close_worst_first {
            cfg.close_worst_first = true;
        }
    }

    /// The rules as the owner typed them. The engine trusts what passes.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(l) = self.layers {
            if l.count < 1 || l.count > 20 {
                return Err("layers.count must be between 1 and 20".into());
            }
            if !l.spacing_pips.is_finite() || l.spacing_pips < 0.0 {
                return Err("layers.spacing_pips must be 0 or more".into());
            }
        }
        let positive = |field: &str, v: Option<f64>| match v {
            Some(v) if !v.is_finite() || v <= 0.0 => Err(format!("{field} must be more than 0")),
            _ => Ok(()),
        };
        positive("max_stop_pips", self.max_stop_pips)?;
        positive("breakeven.at_pips", self.breakeven.and_then(|b| b.at_pips))?;
        if let Some(exit) = &self.exit {
            positive("exit.trail_pips", exit.trail_pips)?;
            let steps: Vec<Step> = exit
                .partials
                .iter()
                .map(|p| Step {
                    target: p.target,
                    close_pct: p.close_pct,
                    stop_after: StopAfter::Keep,
                })
                .collect();
            take_profit::validate(&steps).map_err(|e| format!("exit.partials {e}"))?;
        }
        if let Some(c) = self.cool_off {
            if c.losses < 1 {
                return Err("cool_off.losses must be 1 or more".into());
            }
            if !c.hours.is_finite() || c.hours <= 0.0 || c.hours > 168.0 {
                return Err("cool_off.hours must be more than 0 and at most 168".into());
            }
        }
        if let Some(s) = self.session {
            if s.start_hour >= 24 || s.end_hour > 24 || s.start_hour == s.end_hour {
                return Err("session hours must be 0..23 start, 1..24 end, and not equal".into());
            }
        }
        if let Some(n) = self.max_trades_per_day {
            if n == 0 || n > 100 {
                return Err("max_trades_per_day must be between 1 and 100".into());
            }
        }
        Ok(())
    }
}

/// Whether `utc_secs` falls inside `rule`'s active session in UK (London, BST-aware) time.
/// Supports overnight windows where `start_hour > end_hour` (e.g. 07:00–04:00 UK).
pub fn in_session(rule: &ActiveHours, utc_secs: i64) -> bool {
    let (_day, minute) = crate::rules::backtest_sessions::uk_local(utc_secs);
    let hour = (minute / 60) as u8;
    if rule.start_hour < rule.end_hour {
        hour >= rule.start_hour && hour < rule.end_hour
    } else {
        hour >= rule.start_hour || hour < rule.end_hour
    }
}

/// "08:00-17:00 UK" for refusal messages when a call arrives outside a trader's session.
pub fn session_text(rule: &ActiveHours) -> String {
    format!("{:02}:00-{:02}:00 UK", rule.start_hour, rule.end_hour % 24)
}

/// Until when (unix seconds) a trader is stepping away, or None. `results`
/// are his closed trades, oldest first, each when it closed and whether it
/// lost. A trade counts only once it has closed, and a trade that went
/// risk-free (its stop at the entry or better) is not a loss even when costs
/// leave it a little red. `rule.losses` losses in a row put him out until
/// `rule.hours` after the last of them; a win in between starts the count
/// again.
pub fn cooling_off(results: &[(i64, bool)], rule: &CoolOff, now: i64) -> Option<i64> {
    let n = rule.losses.max(1) as usize;
    if results.len() < n || !results[results.len() - n..].iter().all(|r| r.1) {
        return None;
    }
    let until = results[results.len() - 1].0 + (rule.hours * 3600.0).round() as i64;
    (now < until).then_some(until)
}

/// "14:05 UTC": when a cool-off ends, for the reason a call was not taken.
pub fn until_text(until: i64) -> String {
    let day = until.rem_euclid(86_400);
    format!("{:02}:{:02} UTC", day / 3600, day % 3600 / 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Side, SymbolSpec};
    use crate::signals::parse::Draft;
    use crate::signals::{ChannelConfig, plan};

    fn deskalpha() -> ChannelConfig {
        let mut c = ChannelConfig::new(-1001000000001, "ALPHA FORUM");
        c.range_layers = 1;
        c.max_layers = 1;
        c.breakeven_at_pips = NO_PIP_BREAKEVEN;
        c.after_breakeven = AfterBreakeven::Hold;
        c.lots_per_100 = 0.0;
        c
    }

    fn with(source: &str, rules: SourceRules) -> ChannelConfig {
        let mut c = deskalpha();
        c.source_rules.insert(source.into(), rules);
        c
    }

    fn zone(side: Side, a: f64, b: f64, stop: f64, targets: &[f64], source: &str) -> Draft {
        Draft {
            symbol: "XAUUSD".into(),
            side: Some(side),
            entries: vec![a, b],
            entry_is_range: true,
            stop: Some(stop),
            targets: targets.to_vec(),
            size_multiple: 1.0,
            source: Some(source.into()),
            ..Default::default()
        }
    }

    fn entries(d: &Draft, c: &ChannelConfig) -> Vec<f64> {
        let spec = SymbolSpec {
            reference_price: 2903.0,
            ..SymbolSpec::xauusd()
        };
        let p = plan(
            d,
            &c.for_source(d.source.as_deref()),
            &spec,
            100_000.0,
            2908.0,
            true,
        )
        .unwrap();
        p.legs
            .iter()
            .map(|l| (l.entry * 100.0).round() / 100.0)
            .collect()
    }

    #[test]
    fn a_channel_without_rules_is_unchanged_and_saves_as_before() {
        let c = deskalpha();
        assert_eq!(c.for_source(Some("numbered")), c);
        let json = serde_json::to_value(&c).unwrap();
        assert!(
            json.get("source_rules").is_none(),
            "an empty map is left out"
        );
        let old = r#"{"id": -1, "name": "old", "mode": "off", "sources": ["vip"]}"#;
        let read: ChannelConfig = serde_json::from_str(old).unwrap();
        assert!(read.source_rules.is_empty());
        let back: ChannelConfig =
            serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        assert_eq!(back, read);
    }

    #[test]
    fn the_rules_reach_only_their_trader() {
        let c = with(
            "numbered",
            SourceRules {
                max_stop_pips: Some(60.0),
                ..Default::default()
            },
        );
        assert_eq!(c.for_source(Some("numbered")).max_stop_pips, 60.0);
        assert_eq!(
            c.for_source(Some("NUMBERED")).max_stop_pips,
            60.0,
            "the tag in any case"
        );
        assert_eq!(c.for_source(Some("premium")).max_stop_pips, c.max_stop_pips);
        assert_eq!(c.for_source(None).max_stop_pips, c.max_stop_pips);
    }

    #[test]
    fn zone_entry_edge_middle_far_and_split() {
        let d = zone(
            Side::Buy,
            2903.0,
            2898.0,
            2893.0,
            &[2913.0, 2923.0],
            "premium",
        );
        for (rule, want) in [
            (EntryRule::Edge, vec![2903.0]),
            (EntryRule::Middle, vec![2900.5]),
            (EntryRule::Far, vec![2898.0]),
            (EntryRule::Split, vec![2903.0, 2898.0]),
        ] {
            let c = with(
                "premium",
                SourceRules {
                    zone_entry: Some(rule),
                    ..Default::default()
                },
            );
            assert_eq!(entries(&d, &c), want, "{rule:?}");
        }
    }

    #[test]
    fn sierra_layers_the_zone_four_times_every_ten_pips() {
        let c = with(
            "numbered",
            SourceRules {
                layers: Some(LayerRule {
                    count: 4,
                    spacing_pips: 10.0,
                }),
                ..Default::default()
            },
        );
        let d = zone(Side::Buy, 2903.0, 2898.0, 2893.0, &[2913.0], "numbered");
        assert_eq!(entries(&d, &c), vec![2903.0, 2902.0, 2901.0, 2900.0]);
        // A sell zone layers upwards from its near edge; a single price too.
        let s = zone(Side::Sell, 2902.0, 2908.0, 2913.0, &[2897.0], "numbered");
        assert_eq!(entries(&s, &c), vec![2902.0, 2903.0, 2904.0, 2905.0]);
        let one = Draft {
            entries: vec![2902.0],
            entry_is_range: false,
            ..s
        };
        assert_eq!(entries(&one, &c), vec![2902.0, 2903.0, 2904.0, 2905.0]);
    }

    #[test]
    fn xau_takes_one_entry_and_layers_only_when_told() {
        let mut base = deskalpha();
        base.accept_relayers = false;
        base.range_layers = 3;
        base.source_rules.insert(
            "deskalpha".into(),
            SourceRules {
                layer_only_when_told: true,
                ..Default::default()
            },
        );
        let c = base.for_source(Some("deskalpha"));
        assert_eq!(
            (c.range_layers, c.ladder_layers, c.accept_relayers),
            (1, 0, true)
        );
        assert!(c.max_layers >= 2, "room for a called layer");
        let d = zone(Side::Buy, 2861.0, 2860.0, 2854.0, &[2864.0], "deskalpha");
        assert_eq!(entries(&d, &base).len(), 1);
        // A call that names its layer ("Layered entry 2770") is told.
        let told = Draft {
            entries: vec![2905.0, 2900.0],
            entry_is_range: false,
            stop: Some(2893.0),
            targets: vec![2911.0],
            ..d
        };
        assert_eq!(entries(&told, &base), vec![2905.0, 2900.0]);
    }

    /// Owner, 29 Nov: signal trades went on with 15-pip stops and no room to breathe.
    #[test]
    fn a_minimum_stop_gives_a_tight_call_room_and_is_off_unless_set() {
        let mut c = with("premium", SourceRules::default());
        let spec = SymbolSpec {
            reference_price: 2903.0,
            ..SymbolSpec::xauusd()
        };
        let call = |stop: f64| Draft {
            entries: vec![2903.0],
            entry_is_range: false,
            ..zone(Side::Buy, 0.0, 0.0, stop, &[2913.0], "premium")
        };
        // Off: the channel's 15-pip stop is used as called.
        let as_called = plan(&call(2901.5), &c, &spec, 100_000.0, 2903.0, true).unwrap();
        assert!(
            (as_called.stop - 2901.5).abs() < 1e-9,
            "stop {}",
            as_called.stop
        );
        // Set to 40 pips: the stop moves out to 40 pips from the entry, and the size is worked out from that stop.
        c.min_stop_pips = 40.0;
        let roomy = plan(&call(2901.5), &c, &spec, 100_000.0, 2903.0, true).unwrap();
        assert!((roomy.stop - 2899.0).abs() < 1e-9, "stop {}", roomy.stop);
        // A stop already wider than the floor is the channel's.
        let wide = plan(&call(2896.0), &c, &spec, 100_000.0, 2903.0, true).unwrap();
        assert!((wide.stop - 2896.0).abs() < 1e-9, "stop {}", wide.stop);
        // A sell mirrors it.
        let sell = Draft {
            entries: vec![2903.0],
            entry_is_range: false,
            ..zone(Side::Sell, 0.0, 0.0, 2904.5, &[2893.0], "premium")
        };
        assert!(
            (plan(&sell, &c, &spec, 100_000.0, 2903.0, true)
                .unwrap()
                .stop
                - 2907.0)
                .abs()
                < 1e-9
        );
        // A floor beyond the channel's own maximum refuses instead of trading a stop nobody chose.
        c.min_stop_pips = 500.0;
        assert!(matches!(
            plan(&call(2901.5), &c, &spec, 100_000.0, 2903.0, true),
            Err(crate::signals::Refusal::StopTooFar(_))
        ));
        c.min_stop_pips = -1.0;
        assert!(matches!(
            plan(&call(2901.5), &c, &spec, 100_000.0, 2903.0, true),
            Err(crate::signals::Refusal::ChannelMisconfigured(
                "min_stop_pips"
            ))
        ));
    }

    #[test]
    fn max_stop_is_the_traders() {
        let c = with(
            "premium",
            SourceRules {
                max_stop_pips: Some(120.0),
                ..Default::default()
            },
        );
        let spec = SymbolSpec {
            reference_price: 2903.0,
            ..SymbolSpec::xauusd()
        };
        let wide = Draft {
            entries: vec![2903.0],
            entry_is_range: false,
            ..zone(Side::Buy, 0.0, 0.0, 2889.0, &[2913.0], "premium")
        };
        assert!(matches!(
            plan(
                &wide,
                &c.for_source(Some("premium")),
                &spec,
                100_000.0,
                2903.0,
                true
            ),
            Err(crate::signals::Refusal::StopTooFar(_))
        ));
        assert!(
            plan(
                &wide,
                &c.for_source(Some("vip")),
                &spec,
                100_000.0,
                2903.0,
                true
            )
            .is_ok()
        );
    }

    #[test]
    fn breakeven_at_tp1_or_at_pips() {
        let c = with(
            "deskalpha",
            SourceRules {
                breakeven: Some(BreakevenRule {
                    at_tp1: true,
                    at_pips: Some(60.0),
                }),
                ..Default::default()
            },
        )
        .for_source(Some("deskalpha"));
        assert_eq!(
            (
                c.exit.lock_at_first_pips,
                c.breakeven_at_pips,
                c.after_breakeven
            ),
            (Some(0.0), 60.0, AfterBreakeven::Hold)
        );
        let c = with(
            "vip",
            SourceRules {
                breakeven: Some(BreakevenRule {
                    at_tp1: true,
                    at_pips: None,
                }),
                ..Default::default()
            },
        )
        .for_source(Some("vip"));
        assert_eq!(
            (c.exit.lock_at_first_pips, c.breakeven_at_pips),
            (Some(0.0), NO_PIP_BREAKEVEN)
        );
        let c = with(
            "vip",
            SourceRules {
                breakeven: Some(BreakevenRule {
                    at_tp1: false,
                    at_pips: Some(50.0),
                }),
                ..Default::default()
            },
        )
        .for_source(Some("vip"));
        assert_eq!(
            (c.exit.lock_at_first_pips, c.breakeven_at_pips),
            (None, 50.0)
        );
    }

    #[test]
    fn half_at_tp1_and_a_runner_to_the_last_target() {
        let exit = ExitRule {
            partials: vec![Partial {
                target: 1,
                close_pct: 50.0,
            }],
            runner: Some(Runner::Ladder),
            trail_pips: None,
        };
        let c = with(
            "personal",
            SourceRules {
                exit: Some(exit),
                ..Default::default()
            },
        )
        .for_source(Some("personal"));
        assert_eq!(
            c.take_profit_plan,
            vec![Step {
                target: 1,
                close_pct: 50.0,
                stop_after: StopAfter::Keep
            }]
        );
        assert!(c.exit.ladder && c.exit.to_last_target);
        let t = [2906.0, 2908.0, 2913.0, 2923.0];
        assert_eq!(
            take_profit::broker_target(&t, &c),
            2923.0,
            "the rest rides to the last target"
        );
        assert_eq!(
            take_profit::broker_target(&t[..1], &c),
            0.0,
            "a call with TP1 alone leaves the rest on the stop"
        );
        // Without a plan, the last target too.
        let exit = ExitRule {
            runner: Some(Runner::LastTarget),
            ..Default::default()
        };
        let c = with(
            "vip",
            SourceRules {
                exit: Some(exit),
                ..Default::default()
            },
        )
        .for_source(Some("vip"));
        assert_eq!(
            (take_profit::broker_target(&t, &c), c.exit.ladder),
            (2923.0, false)
        );
    }

    #[test]
    fn an_open_runner_has_no_take_profit_and_trails() {
        let exit = ExitRule {
            partials: vec![
                Partial {
                    target: 1,
                    close_pct: 33.0,
                },
                Partial {
                    target: 2,
                    close_pct: 33.0,
                },
            ],
            runner: Some(Runner::Trail),
            trail_pips: Some(40.0),
        };
        let c = with(
            "teal",
            SourceRules {
                exit: Some(exit),
                ..Default::default()
            },
        )
        .for_source(Some("teal"));
        assert_eq!(
            take_profit::broker_target(&[2738.0, 2753.0, 2773.0], &c),
            0.0
        );
        assert_eq!(
            (
                c.after_breakeven,
                c.trail_pips,
                c.breakeven_at_pips,
                c.exit.ladder
            ),
            (AfterBreakeven::Trail, 40.0, 40.0, true)
        );
    }

    #[test]
    fn follow_management_and_the_limit_wait_are_the_traders() {
        let c = with(
            "teal",
            SourceRules {
                follow_management: Some(false),
                pending_ttl_minutes: Some(1440),
                ..Default::default()
            },
        );
        assert!(c.follow_management);
        let t = c.for_source(Some("teal"));
        assert_eq!((t.follow_management, t.pending_ttl_minutes), (false, 1440));
    }

    #[test]
    fn two_losses_in_a_row_step_him_away_for_three_hours() {
        let rule = CoolOff {
            losses: 2,
            hours: 3.0,
        };
        let h = 3600;
        assert_eq!(
            cooling_off(&[(0, true)], &rule, 10),
            None,
            "one loss is not two"
        );
        assert_eq!(
            cooling_off(&[(0, true), (h, true)], &rule, h + 10),
            Some(4 * h)
        );
        assert_eq!(
            cooling_off(&[(0, true), (h, true)], &rule, 4 * h),
            None,
            "back after three hours"
        );
        assert_eq!(
            cooling_off(&[(0, true), (h / 2, false), (h, true)], &rule, h + 10),
            None,
            "a win between starts the count again"
        );
        assert_eq!(
            cooling_off(&[(0, false), (h, true), (2 * h, true)], &rule, 2 * h + 1),
            Some(5 * h)
        );
    }

    #[test]
    fn rules_are_checked() {
        assert!(SourceRules::default().validate().is_ok());
        let bad = [
            SourceRules {
                layers: Some(LayerRule {
                    count: 0,
                    spacing_pips: 10.0,
                }),
                ..Default::default()
            },
            SourceRules {
                layers: Some(LayerRule {
                    count: 4,
                    spacing_pips: -1.0,
                }),
                ..Default::default()
            },
            SourceRules {
                max_stop_pips: Some(0.0),
                ..Default::default()
            },
            SourceRules {
                breakeven: Some(BreakevenRule {
                    at_tp1: true,
                    at_pips: Some(f64::NAN),
                }),
                ..Default::default()
            },
            SourceRules {
                exit: Some(ExitRule {
                    partials: vec![
                        Partial {
                            target: 1,
                            close_pct: 80.0,
                        },
                        Partial {
                            target: 2,
                            close_pct: 40.0,
                        },
                    ],
                    ..Default::default()
                }),
                ..Default::default()
            },
            SourceRules {
                cool_off: Some(CoolOff {
                    losses: 0,
                    hours: 3.0,
                }),
                ..Default::default()
            },
            SourceRules {
                cool_off: Some(CoolOff {
                    losses: 2,
                    hours: 0.0,
                }),
                ..Default::default()
            },
        ];
        for r in bad {
            assert!(r.validate().is_err(), "{r:?}");
        }
    }

    #[test]
    fn the_json_shape() {
        let raw = r#"{"zone_entry": "split", "layers": {"count": 4, "spacing_pips": 10}, "max_stop_pips": 120,
            "breakeven": {"at_tp1": true, "at_pips": 60}, "exit": {"partials": [{"target": 1, "close_pct": 50}], "runner": "ladder"},
            "follow_management": true, "layer_only_when_told": true, "cool_off": {"losses": 2, "hours": 3}, "pending_ttl_minutes": 600}"#;
        let r: SourceRules = serde_json::from_str(raw).unwrap();
        assert_eq!(
            r.layers,
            Some(LayerRule {
                count: 4,
                spacing_pips: 10.0
            })
        );
        assert_eq!(r.exit.as_ref().unwrap().runner, Some(Runner::Ladder));
        let back: SourceRules = serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        assert_eq!(
            serde_json::to_string(&SourceRules::default()).unwrap(),
            "{}"
        );
    }

    #[test]
    fn active_hours_supports_daytime_and_overnight_windows() {
        // 2026-01-15 is winter (GMT == UTC).
        let day_utc = 1_768_435_200_i64; // 2026-01-15 00:00:00 UTC
        let sierra = ActiveHours {
            start_hour: 8,
            end_hour: 17,
        };
        assert!(!in_session(&sierra, day_utc + 7 * 3600));
        assert!(in_session(&sierra, day_utc + 8 * 3600));
        assert!(in_session(&sierra, day_utc + 16 * 3600 + 30 * 60));
        assert!(!in_session(&sierra, day_utc + 17 * 3600));
        let garnet = ActiveHours {
            start_hour: 7,
            end_hour: 4,
        };
        assert!(in_session(&garnet, day_utc + 7 * 3600));
        assert!(in_session(&garnet, day_utc + 23 * 3600));
        assert!(in_session(&garnet, day_utc + 3 * 3600 + 30 * 60));
        assert!(!in_session(&garnet, day_utc + 4 * 3600));
        assert!(!in_session(&garnet, day_utc + 6 * 3600));
        assert_eq!(session_text(&garnet), "07:00-04:00 UK");
        assert!(
            SourceRules {
                session: Some(ActiveHours {
                    start_hour: 8,
                    end_hour: 8
                }),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            SourceRules {
                max_trades_per_day: Some(0),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            SourceRules {
                max_trades_per_day: Some(10),
                close_worst_first: true,
                ..Default::default()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn pinned_rules_sit_above_channel_defaults_and_under_member_source_rules() {
        let mut c = ChannelConfig::new(42, "Pinned channel");
        c.mode = super::super::Mode::Notify;
        c.risk_pct = 0.75;
        c.lots_per_100 = 0.02;
        c.max_stop_pips = 400.0;
        c.range_layers = 1;
        c.pinned_rules = Some(SourceRules {
            layers: Some(LayerRule {
                count: 3,
                spacing_pips: 15.0,
            }),
            max_stop_pips: Some(120.0),
            ..Default::default()
        });
        c.source_rules.insert(
            "vip".into(),
            SourceRules {
                max_stop_pips: Some(80.0),
                ..Default::default()
            },
        );
        // Without matching source_rules: pinned_rules apply over defaults.
        let from_pin = c.for_source(None);
        assert_eq!(from_pin.range_layers, 3);
        assert_eq!(from_pin.layer_gap_pips, 15.0);
        assert_eq!(from_pin.max_stop_pips, 120.0);
        // Pinned rules never switch a channel on, set Auto, or alter sizing.
        assert_eq!(from_pin.mode, super::super::Mode::Notify);
        assert_eq!(from_pin.risk_pct, 0.75);
        assert_eq!(from_pin.lots_per_100, 0.02);
        // With matching source_rules: member rules override pinned_rules while keeping non-overridden pin fields.
        let from_member = c.for_source(Some("VIP"));
        assert_eq!(from_member.max_stop_pips, 80.0);
        assert_eq!(from_member.range_layers, 3);
        assert_eq!(from_member.mode, super::super::Mode::Notify);
    }
}
