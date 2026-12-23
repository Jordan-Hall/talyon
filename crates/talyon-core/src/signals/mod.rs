//! Provider signal parsing, planning and basket management, performed natively.
pub mod basket;
pub mod copy_stop;
pub mod engine_ops;
pub mod inbox;
pub mod parse;
pub mod partial_trail;
pub mod pinned;
pub mod source_rules;
pub mod take_profit;
pub mod topics;
pub mod words;

#[cfg(test)]
mod uk_time_tests {
    use super::next_uk_time;

    #[test]
    fn a_uk_time_is_bst_in_summer_and_gmt_in_winter() {
        // Fri 26 Sep 2025 12:00 UTC: 9:50pm BST is 20:50 UTC that evening.
        let noon = 1_758_888_000;
        assert_eq!(next_uk_time(noon, 21, 50), noon + 8 * 3600 + 50 * 60);
        // Wed 26 Nov 2025 12:00 UTC: 9:50pm GMT is 21:50 UTC.
        let winter = 1_764_158_400;
        assert_eq!(next_uk_time(winter, 21, 50), winter + 9 * 3600 + 50 * 60);
        // Asked after the time today: tomorrow.
        assert_eq!(next_uk_time(noon, 9, 0), noon + 20 * 3600);
    }
}

/// The next UK wall-clock `hour:minute` at or after `after_s` (unix seconds),
/// as unix seconds. These channels post and speak in UK time: GMT in winter,
/// BST (UTC+1) from the last Sunday in March to the last Sunday in October.
pub fn next_uk_time(after_s: i64, hour: u8, minute: u8) -> i64 {
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }
    fn last_sunday(y: i64, m: i64) -> i64 {
        let last = days_from_civil(y, m, 31);
        last - (last + 4).rem_euclid(7)
    }
    let bst = |s: i64| {
        let days = s.div_euclid(86_400);
        let year = 1970 + days / 365;
        (year - 1..=year + 1).any(|y| {
            let start = last_sunday(y, 3) * 86_400 + 3_600;
            let end = last_sunday(y, 10) * 86_400 + 3_600;
            s >= start && s < end
        })
    };
    let wall = hour as i64 * 3_600 + minute as i64 * 60;
    let day = after_s.div_euclid(86_400) * 86_400;
    (-1..=2)
        .map(|d| {
            let naive = day + d * 86_400 + wall;
            naive - if bst(naive - 3_600) { 3_600 } else { 0 }
        })
        .filter(|t| *t >= after_s)
        .min()
        .unwrap_or(after_s)
}
pub mod journal;
#[cfg(test)]
mod planning_regression_tests;
pub mod profiles;
pub mod replay;
pub mod resume;
pub mod standing;
pub mod store;
#[cfg(test)]
mod tests;

use crate::model::{Side, SymbolSpec};
use parse::{Dialect, Draft};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    Notify,
    Auto,
}
impl Default for Mode {
    fn default() -> Self {
        Mode::Off
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterBreakeven {
    Hold,
    Trail,
    BankHalfThenTrail,
}
impl Default for AfterBreakeven {
    fn default() -> Self {
        AfterBreakeven::Trail
    }
}

/// Where a single entry goes in a zone the channel posts, "buy 3058 - 3048".
/// Only a zone taken as one layer; with more, the layers span it edge to edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneEntry {
    /// The edge price reaches first: the top of a buy zone, the bottom of a
    /// sell zone. Fills most often, at the worst price in the zone.
    NearEdge,
    /// Halfway, which is what a one-layer zone has always been.
    #[default]
    Middle,
    /// The edge furthest into the zone: the best price, and the one most
    /// often missed.
    FarEdge,
}

/// How a basket leaves the market once its targets start printing: which
/// target the broker holds, and where the stops go as each one is reached.
///
/// One definition, used by the live desk and by the replay, so a backtest of
/// these settings measures the strategy that actually runs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExitPolicy {
    /// The posted target the broker holds as take-profit, counting from 1; the
    /// furthest is used when a channel posts fewer. 0 sets none, and the trade
    /// ends on its stop as the ladder and the trail move it.
    #[serde(default = "d_broker_target")]
    pub broker_target: usize,
    /// When the first target prints, the stops go to the first entry plus
    /// this many pips. None leaves them where they are.
    ///
    /// 20, not 5: `gd-exit-fit` walk-forward over 11 channels, 1,299 baskets
    /// out of sample, beat +5 in every fold (+1,825 leg-pips after costs).
    /// +5 banked scraps; +30 and +50 gave back more than they saved.
    #[serde(default = "d_lock_first")]
    pub lock_at_first_pips: Option<f64>,
    /// From the second target on, the stops go to the target before the one
    /// that just printed.
    #[serde(default = "d_ladder")]
    pub ladder: bool,
    /// Close the whole basket once its total is this many pips up, counted in
    /// units of its first leg's lots: "you're just looking for the top number
    /// to be blue ... collect all entries" (a provider's scalping lesson). None
    /// leaves the exit to the targets and the stop.
    #[serde(default)]
    pub bank_total_pips: Option<f64>,
    /// One target per layer, deepest layer first: the layer that travelled
    /// furthest closes at TP1, the next at TP2, and so on. "Close your
    /// furthest away layer ... at TP1 ... close your second furthest away
    /// layer at TP2" (a provider's lesson on zones). Off: every layer shares
    /// the broker target.
    #[serde(default)]
    pub stagger_targets: bool,
    /// The broker holds the furthest target the call gives, whatever
    /// `broker_target` says: a runner "to the last target" on a call with
    /// three targets or six. Past a take-profit plan, only when the call has a
    /// target beyond the plan's last step; otherwise the rest runs on its
    /// stop. Set by a trader's `source_rules`; left out of the JSON when off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_last_target: bool,
    /// What happens to the entries when the first target prints, besides
    /// the stop lock. Left out of the JSON at its default.
    #[serde(default, skip_serializing_if = "AtFirstTarget::is_default")]
    pub at_first_target: AtFirstTarget,
    /// How many targets behind the one that just printed the ladder puts the
    /// stop. 1: the target before it, from TP2 on. 2: the stops stay where
    /// they are through TP2, then go to TP1 at TP3, TP2 at TP4 and so on, so
    /// a pullback after a target has room. Left out of the JSON at 1.
    #[serde(default = "d_ladder_behind", skip_serializing_if = "is_one")]
    pub ladder_behind: usize,
}

fn d_ladder_behind() -> usize {
    1
}
fn is_one(n: &usize) -> bool {
    *n == 1
}

/// What a basket does with its entries when TP1 prints. Only for a channel
/// the desk manages: one that holds its own stop after breakeven (Forum's
/// "hold"), or closes at its targets by a take-profit plan or one target per
/// entry, keeps its own way (`basket::at_first_target`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtFirstTarget {
    /// Every entry stays open on the locked stop.
    LockOnly,
    /// The entries added after the first close; the first runs on the lock.
    /// The default from the 22 Nov review's walk-forward: of 120 gold calls,
    /// 14 baskets changed against lock-only, 13 for the better, both halves
    /// up (+$9 and +$4 per 0.01-lot entry); closing everything gained more on
    /// average but could cost up to $14.50 at the 5th percentile
    /// (docs/research/2026-11-22-live-trade-review.md, section 5).
    #[default]
    CloseAllButFirst,
    /// Every entry closes at TP1.
    CloseAll,
}
impl AtFirstTarget {
    pub fn is_default(&self) -> bool {
        *self == AtFirstTarget::default()
    }
}
fn d_broker_target() -> usize {
    2
}
fn d_lock_first() -> Option<f64> {
    Some(20.0)
}
fn d_ladder() -> bool {
    true
}
impl Default for ExitPolicy {
    fn default() -> Self {
        ExitPolicy {
            broker_target: d_broker_target(),
            lock_at_first_pips: d_lock_first(),
            ladder: d_ladder(),
            bank_total_pips: None,
            stagger_targets: false,
            to_last_target: false,
            at_first_target: AtFirstTarget::default(),
            ladder_behind: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelConfig {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub default_symbol: String,
    /// Target cash risk of the basket, not each leg. Minimum lots may exceed it.
    #[serde(default = "d_risk")]
    pub risk_pct: f64,
    #[serde(default = "d_max_stop")]
    pub max_stop_pips: f64,
    /// Room to breathe: a stop closer to the entry than this many pips is
    /// moved out to it before the trade is sized. 0 (the default) leaves every
    /// stop where the channel put it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min_stop_pips: f64,
    #[serde(default = "d_max_entry_pct")]
    pub max_entry_distance_pct: f64,
    #[serde(default = "d_risk_cap")]
    pub risk_cap_pct: f64,
    /// Lots for the whole basket per 100 of equity (0.01 = 0.01 lots per
    /// £100). Above zero this sizes the trade instead of `risk_pct`, held to
    /// `lot_rule_max_risk_pct` at the stop; the broker minimum lot is always
    /// allowed. Zero sizes by `risk_pct`.
    #[serde(default = "d_lots_per_100")]
    pub lots_per_100: f64,
    #[serde(default = "d_lot_rule_max_risk")]
    pub lot_rule_max_risk_pct: f64,
    /// Replays only: the first leg's lots, the rest by `layer_weights`, so a
    /// partial close rounds as it would at that size. Zero sizes as live.
    #[serde(skip)]
    pub replay_first_lot: f64,
    /// Replays only: a target this many pips past the first fill, put in
    /// front of the channel's own, so a plan can take its first share there
    /// ("70% off at +25 pips"). Zero adds none.
    #[serde(skip)]
    pub replay_quick_target_pips: f64,
    #[serde(default = "d_stop")]
    pub default_stop_pips: f64,
    #[serde(default)]
    pub default_target_pips: Vec<f64>,
    #[serde(default = "d_layers")]
    pub range_layers: usize,
    #[serde(default = "d_max_layers")]
    pub max_layers: usize,
    #[serde(default = "d_be")]
    pub breakeven_at_pips: f64,
    /// Protect at this multiple of the trade's OWN risk instead of a fixed
    /// pip count. Zero keeps the pip trigger.
    ///
    /// A fixed trigger cannot mean the same thing on two trades. On gold
    /// `breakeven_at_pips = 20` is $2.00, which against a channel's $10 stop
    /// fires at 0.2R — so any ordinary retrace ends the trade at zero, and
    /// the winners never get room to become winners. Measured against a
    /// trade's own stop, 1.0 means "protect once it has made what it was
    /// risking", which is the same decision on every instrument.
    #[serde(default)]
    pub breakeven_at_r: f64,
    /// Count `breakeven_at_pips` as the basket's pips added across its legs,
    /// the way the channels count "+40 overall", rather than per leg. Three
    /// layers each 14 pips up is +42 overall and triggers; per leg it would
    /// wait for +120.
    #[serde(default)]
    pub breakeven_on_total: bool,
    #[serde(default)]
    pub after_breakeven: AfterBreakeven,
    #[serde(default = "d_trail")]
    pub trail_pips: f64,
    #[serde(default)]
    pub exit: ExitPolicy,
    /// Trail this multiple of the trade's own risk behind price. Zero keeps
    /// `trail_pips`. Same reasoning as `breakeven_at_r`: 30 pips is a loose
    /// leash on a 400-pip stop and a stranglehold on a 40-pip one.
    #[serde(default)]
    pub trail_r: f64,
    #[serde(default = "d_trail_step")]
    pub trail_step_pips: f64,
    #[serde(default = "d_ttl")]
    pub pending_ttl_minutes: u32,
    #[serde(default = "d_max_baskets")]
    pub max_baskets: usize,
    /// Refuse to plan a trade this channel gave no stop for, instead of
    /// inventing one from `default_stop_pips`.
    ///
    /// An invented stop is not the channel's idea of where the trade is
    /// wrong — it is ours, wearing their entry. On gold the default works
    /// out to exactly $10.00 (100 pips at a $0.10 pip), and five of the
    /// twelve losing gold trades on this account finished at exactly that
    /// distance, on posts that gave entries and targets and no stop at all.
    ///
    /// Off by default: a channel that always states its stop is unaffected
    /// either way, and turning this on for one that does not is a decision
    /// about that channel, not about the parser.
    /// Take this channel's trades a set distance BETTER than it posted:
    /// lower for a buy, higher for a sell. Zero takes the signal as it comes,
    /// which is the default and what every channel starts on.
    ///
    /// Some channels are consistently early, and waiting 30 pips for a better
    /// fill is a real edge on them and a way to miss every trade on others.
    /// Which it is, is a measurement — `signals::replay` plans through this
    /// same function, so a channel can be replayed at several offsets and the
    /// answer read off rather than argued about.
    #[serde(default)]
    pub entry_offset_pips: f64,
    /// Whether the stop moves with an offset entry.
    ///
    /// True keeps the distance, so the trade is the same shape, just relocated.
    /// False takes a call with a stated stop as posted: the offset would move
    /// the entry toward a stop that stays put and squeeze the room the channel
    /// gave (a 40-pip stop became 10). It still applies to calls with no stop.
    #[serde(default)]
    pub offset_moves_stop: bool,
    /// Space layers this many pips apart instead of where the channel put
    /// them. Zero keeps the channel's own spacing, which is the default.
    #[serde(default)]
    pub layer_gap_pips: f64,
    /// Lay our own ladder on a call that gives a single entry: this many
    /// entries in all, `layer_gap_pips` apart behind the first, every one
    /// on the call's stop. Zero lays none and layers only where the channel
    /// says to.
    #[serde(default)]
    pub ladder_layers: usize,
    /// Lot size of each layer relative to the first, in order: [1, 2, 2] is
    /// 0.01 then two of 0.02. The channels put the most on the deepest layers,
    /// nearest the stop, where each lot risks least. Empty is equal lots. The
    /// basket as a whole still sizes to the channel's risk budget.
    #[serde(default)]
    pub layer_weights: Vec<f64>,
    #[serde(default)]
    pub require_stated_stop: bool,
    /// The hours this channel may open trades, painted on the week grid in UK
    /// time (Monday first; bit n is block n of `rules::strategy::UK_BLOCKS`),
    /// the same grid a strategy uses. `None`, the default, is every hour.
    /// Management of trades already open is never held by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uk_hours: Option<[u8; 7]>,
    /// Where one layer goes in a posted zone. Middle is the default.
    #[serde(default)]
    pub zone_entry: ZoneEntry,
    /// Whether a later "relayer" message may add layers to the trade. Off, its
    /// stop and targets still reach the trade and nothing is added. On by
    /// default, as it has always been.
    #[serde(default = "d_true")]
    pub accept_relayers: bool,
    /// Take the trade off in pieces at its targets: "50% at TP1, 20% at TP2,
    /// the rest runs". Empty is one exit, the way it has always been. See
    /// `signals::take_profit`.
    #[serde(default)]
    pub take_profit_plan: Vec<take_profit::Step>,
    /// A small account's help: when a step's share rounds below the broker's
    /// minimum (half of 0.01 lots), close the whole position at that target
    /// instead of only moving its stop. Off by default; left out of the JSON
    /// when off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close_all_when_too_small: bool,
    #[serde(default = "d_true")]
    pub follow_management: bool,
    #[serde(default = "d_true")]
    pub follow_size_multiple: bool,
    #[serde(default)]
    pub dialect: Dialect,
    /// The brand's policy for this hub channel (gd-hub `trailing_allowed`),
    /// written by the phone. Off: no stop on this channel's trades is ever
    /// trailed -- not by its own rule, the house rule or a per-trade setting.
    /// Breakeven and the target ladder still apply.
    #[serde(default = "d_true")]
    pub trailing_allowed: bool,
    /// For a channel where several traders post (ALPHA FORUM), the ones to
    /// follow, by the tag its reader puts on each call ("personal", "vip").
    /// Empty follows every call, as every channel always has. Left out of the
    /// JSON when empty, so the settings an older app sees are unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    /// Each trader's own way of trading, by the same tag: one entry and a
    /// layer only when told, or four layers every 10 pips. Laid
    /// over this channel's settings for that trader's calls only (see
    /// `signals::source_rules`). Left out of the JSON when empty.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub source_rules: std::collections::BTreeMap<String, source_rules::SourceRules>,
    /// Rules parsed from the channel's pinned "how to take the trade" post
    /// (stage 2): laid over channel defaults and under the member's own
    /// `source_rules`. Never switches a channel on, never sets Auto, and never
    /// overrides risk/lot sizing. Left out of the JSON when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_rules: Option<source_rules::SourceRules>,
    /// "Stop copying at a loss": off until the member turns it on (see
    /// `signals::copy_stop`). Left out of the JSON while never set.
    #[serde(default, skip_serializing_if = "copy_stop::CopyStop::is_unset")]
    pub copy_stop: copy_stop::CopyStop,
    /// When partially closing a multi-layer basket, close the worst-priced
    /// filled entries first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close_worst_first: bool,
    /// Optional per-channel Smart Reversal Protection rule (overrides account default
    /// for this channel's trades; still overridable per open ticket).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversal_guard: Option<crate::rules::reversal_guard::ReversalGuardRule>,
}
fn d_risk() -> f64 {
    0.5
}
fn d_risk_cap() -> f64 {
    1.0
}
fn d_lots_per_100() -> f64 {
    0.01
}
fn d_lot_rule_max_risk() -> f64 {
    5.0
}
fn d_max_stop() -> f64 {
    400.0
}
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
fn d_max_entry_pct() -> f64 {
    2.0
}
fn d_stop() -> f64 {
    100.0
}
/// One entry unless the channel's own rules say otherwise (owner, 23 and 29
/// Nov: layer only as the channel says). A trader's rules, read from its
/// profile or its pinned post, set the layers through `SourceRules::apply`.
fn d_layers() -> usize {
    1
}
fn d_max_layers() -> usize {
    6
}
fn d_be() -> f64 {
    20.0
}
fn d_trail() -> f64 {
    30.0
}
fn d_trail_step() -> f64 {
    5.0
}
fn d_ttl() -> u32 {
    240
}
fn d_max_baskets() -> usize {
    2
}
fn d_true() -> bool {
    true
}
impl ChannelConfig {
    /// Sized by `risk_pct` alone, as every channel was before the lot rule.
    #[cfg(test)]
    pub fn risk_sized(id: i64, name: &str) -> Self {
        Self {
            lots_per_100: 0.0,
            ..Self::new(id, name)
        }
    }

    pub fn new(id: i64, name: &str) -> Self {
        Self {
            id,
            name: name.into(),
            mode: Mode::Off,
            symbols: Vec::new(),
            default_symbol: "XAUUSD".into(),
            risk_pct: d_risk(),
            risk_cap_pct: d_risk_cap(),
            lots_per_100: d_lots_per_100(),
            lot_rule_max_risk_pct: d_lot_rule_max_risk(),
            replay_first_lot: 0.0,
            replay_quick_target_pips: 0.0,
            max_stop_pips: d_max_stop(),
            min_stop_pips: 0.0,
            max_entry_distance_pct: d_max_entry_pct(),
            default_stop_pips: d_stop(),
            default_target_pips: Vec::new(),
            range_layers: d_layers(),
            max_layers: d_max_layers(),
            breakeven_at_pips: d_be(),
            breakeven_at_r: 0.0,
            breakeven_on_total: false,
            trail_r: 0.0,
            after_breakeven: AfterBreakeven::default(),
            trail_pips: d_trail(),
            exit: ExitPolicy::default(),
            trail_step_pips: d_trail_step(),
            pending_ttl_minutes: d_ttl(),
            max_baskets: d_max_baskets(),
            entry_offset_pips: 0.0,
            offset_moves_stop: false,
            layer_gap_pips: 0.0,
            ladder_layers: 0,
            layer_weights: Vec::new(),
            require_stated_stop: false,
            zone_entry: ZoneEntry::default(),
            accept_relayers: true,
            take_profit_plan: Vec::new(),
            close_all_when_too_small: false,
            follow_management: true,
            follow_size_multiple: true,
            dialect: Dialect::default(),
            trailing_allowed: true,
            sources: Vec::new(),
            source_rules: std::collections::BTreeMap::new(),
            pinned_rules: None,
            copy_stop: copy_stop::CopyStop::default(),
            close_worst_first: false,
            reversal_guard: None,
            uk_hours: None,
        }
    }

    /// Whether this channel's painted hours allow a new trade at `utc_secs`.
    /// No grid allows every hour.
    pub fn hours_allow(&self, utc_secs: i64) -> bool {
        match self.uk_hours {
            None => true,
            Some(mask) => {
                let (day, block) = crate::rules::strategy::uk_block(utc_secs);
                mask[day] & (1 << block) != 0
            }
        }
    }

    /// Whether this channel follows the trader who made `draft`'s call. A
    /// call from a channel set to follow some of its traders must name one of
    /// them: an untagged call there is not followed.
    pub fn follows(&self, draft: &Draft) -> bool {
        self.sources.is_empty()
            || draft
                .source
                .as_deref()
                .is_some_and(|s| self.sources.iter().any(|x| x.eq_ignore_ascii_case(s)))
    }

    /// The rules of the trader who made a call, if this channel has any for
    /// him (`source_rules`, by tag in any case).
    pub fn rules_for(&self, source: Option<&str>) -> Option<&source_rules::SourceRules> {
        let source = source?;
        self.source_rules
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(source))
            .map(|(_, r)| r)
    }

    /// This channel's settings as they apply to `source`'s calls: its own,
    /// with the channel's `pinned_rules` laid over them, and then that trader's
    /// `source_rules` laid over both. Precedence: member's `source_rules` >
    /// `pinned_rules` > channel defaults. Pinned rules never switch a channel
    /// on, never set Auto, and never change risk or lot sizing.
    /// Every place that plans, places or manages a trader's trade -- live and
    /// in the replay -- goes through this, so both run the same rules.
    pub fn for_source(&self, source: Option<&str>) -> ChannelConfig {
        let mut c = self.clone();
        if let Some(pinned) = &self.pinned_rules {
            pinned.apply(&mut c);
        }
        if let Some(rules) = self.rules_for(source) {
            rules.apply(&mut c);
        }
        c
    }

    /// The take-profit plan, checked wherever settings are saved. New, so no
    /// stored channel can already break it.
    pub fn validate_exit_rules(&self) -> Result<(), String> {
        take_profit::validate(&self.take_profit_plan)
            .map_err(|e| format!("take_profit_plan {e}"))?;
        if !self.take_profit_plan.is_empty() && self.exit.stagger_targets {
            return Err("take_profit_plan cannot be used with exit.stagger_targets: both close the position at its targets".into());
        }
        if let Some(pinned) = &self.pinned_rules {
            pinned
                .validate()
                .map_err(|e| format!("pinned_rules: {e}"))?;
        }
        for (source, rules) in &self.source_rules {
            rules
                .validate()
                .map_err(|e| format!("source_rules.{source}: {e}"))?;
        }
        if let Some(rg) = &self.reversal_guard {
            rg.validate().map_err(|e| format!("reversal_guard: {e}"))?;
        }
        Ok(())
    }

    /// The entry and layering settings as an editor sends them. Checked at the
    /// API only: these fields are older than the check, and a desk-side write
    /// (fitting a new channel, answering a hold) must not start failing over a
    /// value `plan` has always tolerated.
    pub fn validate_entry_rules(&self) -> Result<(), String> {
        if self.range_layers < 1 || self.range_layers > 20 {
            return Err("range_layers must be between 1 and 20".into());
        }
        if self.max_layers < 1 || self.max_layers > 20 {
            return Err("max_layers must be between 1 and 20".into());
        }
        if self.ladder_layers > 20 {
            return Err("ladder_layers must be 20 or fewer".into());
        }
        for (field, v) in [
            ("entry_offset_pips", self.entry_offset_pips),
            ("layer_gap_pips", self.layer_gap_pips),
        ] {
            if !v.is_finite() || v < 0.0 {
                return Err(format!("{field} must be 0 or more"));
            }
        }
        if let Some(i) = self
            .layer_weights
            .iter()
            .position(|w| !w.is_finite() || *w <= 0.0)
        {
            return Err(format!("layer_weights[{}] must be more than 0", i + 1));
        }
        if self.layer_weights.len() > 20 {
            return Err("layer_weights: at most 20".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub entry: f64,
    pub volume: f64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub symbol: String,
    pub side: Side,
    pub legs: Vec<Leg>,
    pub stop: f64,
    pub targets: Vec<f64>,
    pub stop_assumed: bool,
    pub risk_cash: f64,
    pub dropped_legs: usize,
    pub over_budget: bool,
    /// `risk_cash` as a percentage of equity when planned. The smallest lot can
    /// make it many times the channel's setting on a small account.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub risk_pct: f64,
    /// The trader who made the call, in a channel where several post: the
    /// basket keeps it, so its trade is managed by that trader's rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The prices the call stated, lowest and highest, before any zone rule
    /// picked one of them: a bare call made inside this zone is the same trade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<[f64; 2]>,
}

/// How near a bare call's fill must be to a full block, in pips, for the
/// block to be that call's details rather than a new trade. The fill is not
/// the price quoted: a "buy now" call fills at the ask a moment
/// later, and most one-line calls followed by a block
/// filled 1-3 USD outside that block's zone (all but one within 3).
pub const BARE_CALL_ENTRY_PIPS: f64 = 30.0;

impl Plan {
    /// Whether a bare call filled or resting at `price` is this plan's trade:
    /// within a few pips of its first entry (the market, for a market call),
    /// or of the zone the call stated. "Buy now 2908" then "Entry 2908_2903"
    /// is one trade even when this channel takes the middle of the zone.
    pub fn completes_bare(&self, price: f64, pip: f64, market: f64) -> bool {
        let near = BARE_CALL_ENTRY_PIPS * pip;
        let first = self
            .legs
            .first()
            .map(|l| if l.entry > 0.0 { l.entry } else { market });
        first.is_some_and(|e| (price - e).abs() <= near)
            || self
                .zone
                .is_some_and(|[lo, hi]| price >= lo - near && price <= hi + near)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    NoSide,
    /// The call names no market a reader recognises (`parse::NO_INSTRUMENT`):
    /// a question for the user, never the channel's default market.
    NoInstrument,
    SymbolNotAllowed(String),
    TooSmall,
    StopWrongSide,
    StopTooFar(f64),
    EntryTooFar(f64),
    /// One of this channel's own settings is not a usable number. The message
    /// may be perfectly good; the fault is local, and saying so is the
    /// difference between fixing a setting and distrusting a channel.
    ChannelMisconfigured(&'static str),
    /// The channel gave no stop and this channel is set to require one.
    StopNotStated,
    /// Every target the channel posted sits behind the entry, so there is no
    /// level this trade could be taken off at in profit. Distinct from a
    /// misread entry: the message parsed fine, it just has nowhere to go.
    NoTargetAhead,
    /// A topic that is only watched (`profiles::WATCH_ONLY`): its signals are
    /// shown and never placed.
    WatchOnly,
}

/// Whether a call can still be taken again ("Re enter" under it): price has
/// not gone through its stop. Without a price or a stop there is nothing to
/// say it has not. Live and the replay both ask this.
pub fn reentry_valid(draft: &Draft, market: f64) -> bool {
    match (draft.side, draft.stop.or(draft.hard_stop)) {
        (Some(side), Some(stop)) if market.is_finite() && market > 0.0 => {
            (market - stop) * side.sign() > 0.0
        }
        _ => true,
    }
}

/// The entries a call names, a range cut into the channel's layers, first
/// to fill first.
fn plan_entries(draft: &Draft, cfg: &ChannelConfig, max_layers: usize) -> Vec<f64> {
    if !(draft.entry_is_range && draft.entries.len() == 2) {
        return draft.entries.clone();
    }
    let (a, b) = (draft.entries[0], draft.entries[1]);
    let n = cfg.range_layers.clamp(1, max_layers);
    if n == 1 {
        let (near, far) = match draft.side {
            Some(Side::Buy) => (a.max(b), a.min(b)),
            Some(Side::Sell) => (a.min(b), a.max(b)),
            None => return vec![a + (b - a) / 2.0],
        };
        return vec![match cfg.zone_entry {
            ZoneEntry::NearEdge => near,
            ZoneEntry::Middle => a + (b - a) / 2.0,
            ZoneEntry::FarEdge => far,
        }];
    }
    let (lo, hi) = (a.min(b), a.max(b));
    let step = (hi - lo) / (n - 1) as f64;
    let mut v: Vec<f64> = (0..n).map(|i| lo + step * i as f64).collect();
    if draft.side == Some(Side::Buy) {
        v.reverse();
    }
    v
}

/// The prices a call stated, lowest and highest; none for a market call.
fn zone(draft: &Draft) -> Option<[f64; 2]> {
    let lo = draft.entries.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = draft
        .entries
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    (lo.is_finite() && hi.is_finite()).then_some([lo, hi])
}

pub fn plan(
    draft: &Draft,
    cfg: &ChannelConfig,
    spec: &SymbolSpec,
    equity: f64,
    market: f64,
    keep_all_layers: bool,
) -> Result<Plan, Refusal> {
    if draft.symbol == parse::NO_INSTRUMENT {
        return Err(Refusal::NoInstrument);
    }
    if profiles::is_watch_only(cfg) {
        return Err(Refusal::WatchOnly);
    }
    let side = draft.side.ok_or(Refusal::NoSide)?;
    let symbol = if draft.symbol.is_empty() {
        &cfg.default_symbol
    } else {
        &draft.symbol
    };
    if symbol.is_empty()
        || (!cfg.symbols.is_empty()
            && !cfg.symbols.iter().any(|s| {
                s.eq_ignore_ascii_case(symbol)
                    || (s.eq_ignore_ascii_case(&spec.symbol)
                        && spec
                            .symbol
                            .to_ascii_lowercase()
                            .starts_with(&symbol.to_ascii_lowercase()))
            }))
    {
        return Err(Refusal::SymbolNotAllowed(symbol.clone()));
    }
    // The order goes under the broker's own name for the market: the call
    // says NAS100, this broker lists NAS100.r, and `spec` is that listing.
    let symbol = if spec.symbol.is_empty() {
        symbol
    } else {
        &spec.symbol
    };
    if crate::execution::validate_spec(spec).is_err()
        || !equity.is_finite()
        || equity <= 0.0
        || !cfg.risk_pct.is_finite()
        || cfg.risk_pct <= 0.0
        || !cfg.risk_cap_pct.is_finite()
        || cfg.risk_cap_pct < 0.0
        || !draft.size_multiple.is_finite()
    {
        return Err(Refusal::TooSmall);
    }
    let pip = spec.pip_size();
    if !pip.is_finite() || pip <= 0.0 {
        return Err(Refusal::TooSmall);
    }
    let sign = side.sign();
    if draft.entries.iter().any(|e| !e.is_finite() || *e <= 0.0) {
        return Err(Refusal::EntryTooFar(f64::INFINITY));
    }
    let max_layers = cfg.max_layers.max(1);
    let mut entries = if draft.entries.is_empty() {
        vec![0.0]
    } else if draft.market {
        // A zone called "now": in at market, then the rest of the zone
        // below it (above, for a sell) as layers, the way the channel counts
        // pips from the best entry. The market fill is the zone's first
        // rung; the rest wait where price has not yet been.
        let zone = Draft {
            market: false,
            ..draft.clone()
        };
        let rest = plan_entries(&zone, cfg, max_layers);
        let better: Vec<f64> = if market.is_finite() && market > 0.0 {
            rest.into_iter()
                .skip(1)
                .filter(|e| (market - e) * sign > 0.0)
                .collect()
        } else {
            Vec::new()
        };
        std::iter::once(0.0).chain(better).collect()
    } else {
        plan_entries(draft, cfg, max_layers)
    };
    // Our own ladder behind a single entry. A market entry has no price yet,
    // so the rungs are measured from the market it will fill at.
    if entries.len() == 1 && cfg.ladder_layers > 1 && cfg.layer_gap_pips > 0.0 {
        let first = if entries[0] > 0.0 { entries[0] } else { market };
        if first.is_finite() && first > 0.0 {
            let gap = cfg.layer_gap_pips * spec.pip_size();
            for i in 1..cfg.ladder_layers.min(max_layers) {
                entries.push(first - side.sign() * gap * i as f64);
            }
        }
    }
    let asked = entries.len();
    entries.truncate(max_layers);
    if !cfg.entry_offset_pips.is_finite() || cfg.entry_offset_pips < 0.0 {
        return Err(Refusal::ChannelMisconfigured("entry_offset_pips"));
    }
    if !cfg.layer_gap_pips.is_finite() || cfg.layer_gap_pips < 0.0 {
        return Err(Refusal::ChannelMisconfigured("layer_gap_pips"));
    }
    // Take the trade better than posted, and optionally re-space the layers.
    // A market order has no price to improve, so it is left alone: "30 pips
    // better than now" is a limit order the channel did not ask for.
    // A stop the channel stated is room it chose to give the trade. Moving the
    // entry toward a stop that stays put takes that room away: a 30-pip offset
    // turned a channel's 40-pip stop into 10 (audit, 24 Nov). So with a stated
    // stop the offset either moves the stop with it or is not used at all.
    let stated_stop = draft.hard_stop.or(draft.stop).is_some();
    let offset = if stated_stop && !cfg.offset_moves_stop {
        0.0
    } else {
        cfg.entry_offset_pips * pip
    };
    // "Take it 30 pips in": on a market call that means a limit that far
    // better than where the market is now, so the market is its price.
    if offset > 0.0
        && entries.first().is_some_and(|e| *e <= 0.0)
        && market.is_finite()
        && market > 0.0
    {
        entries[0] = market;
    }
    let priced = entries.first().is_some_and(|e| *e > 0.0);
    if priced && (offset > 0.0 || cfg.layer_gap_pips > 0.0) {
        let first = entries[0] - sign * offset;
        if cfg.layer_gap_pips > 0.0 {
            // Our own ladder, same number of rungs, each deeper one further
            // from the market in the direction the fill improves.
            let gap = cfg.layer_gap_pips * pip;
            for (i, e) in entries.iter_mut().enumerate() {
                *e = first - sign * gap * i as f64;
            }
        } else {
            // Their shape, moved: the gaps between their layers were their
            // idea and are left exactly as posted.
            for e in entries.iter_mut() {
                *e -= sign * offset;
            }
            let _ = first;
        }
        if entries.iter().any(|e| !e.is_finite() || *e <= 0.0) {
            return Err(Refusal::EntryTooFar(f64::INFINITY));
        }
    }
    let reference = if entries[0] > 0.0 {
        entries[0]
    } else if market > 0.0 {
        market
    } else {
        spec.reference_price
    };
    if !reference.is_finite() || reference <= 0.0 {
        return Err(Refusal::EntryTooFar(f64::INFINITY));
    }
    let (stop, stop_assumed) = match (draft.hard_stop.or(draft.stop), draft.stop_distance_pips) {
        (Some(s), _) => (s, false),
        (None, Some(d)) => (reference - sign * d * pip, false),
        (None, None) => (reference - sign * cfg.default_stop_pips * pip, true),
    };
    // A stop the channel stated is a level it chose, so it only moves if this
    // channel is set to keep the shape of the trade rather than the level.
    // An invented stop was measured from the offset entry already.
    let stop = if priced && offset > 0.0 && cfg.offset_moves_stop && !stop_assumed {
        stop - sign * offset
    } else {
        stop
    };
    if stop_assumed && cfg.require_stated_stop {
        return Err(Refusal::StopNotStated);
    }
    if !stop.is_finite() || stop <= 0.0 {
        return Err(Refusal::StopWrongSide);
    }
    if !cfg.max_stop_pips.is_finite() || cfg.max_stop_pips <= 0.0 {
        return Err(Refusal::ChannelMisconfigured("max_stop_pips"));
    }
    if !cfg.max_entry_distance_pct.is_finite() || cfg.max_entry_distance_pct < 0.0 {
        return Err(Refusal::ChannelMisconfigured("max_entry_distance_pct"));
    }
    if !cfg.min_stop_pips.is_finite() || cfg.min_stop_pips < 0.0 {
        return Err(Refusal::ChannelMisconfigured("min_stop_pips"));
    }
    let actual_entry = |e: f64| if e > 0.0 { e } else { reference };
    // Room to breathe (owner, 29 Nov): with a floor set, a stop nearer than
    // it to any leg moves out to the floor from the leg nearest the stop. The
    // size below is worked out from the stop that will be sent, and the
    // channel's maximum still applies to it.
    let stop = if cfg.min_stop_pips > 0.0 {
        let nearest = entries
            .iter()
            .map(|e| actual_entry(*e))
            .fold(f64::NAN, |a, e| {
                if a.is_nan() || (e - a) * sign < 0.0 {
                    e
                } else {
                    a
                }
            });
        let floor = nearest - sign * cfg.min_stop_pips * pip;
        if nearest.is_finite() && (stop - floor) * sign > 0.0 {
            floor
        } else {
            stop
        }
    } else {
        stop
    };
    for e in &entries {
        let entry = actual_entry(*e);
        if !entry.is_finite() || (entry - stop) * sign <= 0.0 {
            return Err(Refusal::StopWrongSide);
        }
        let stop_pips = (entry - stop).abs() / pip;
        if stop_pips > cfg.max_stop_pips + 1e-9 {
            return Err(Refusal::StopTooFar(stop_pips));
        }
        if market.is_finite() && market > 0.0 && *e > 0.0 {
            let away = (e - market).abs() / market * 100.0;
            if away > cfg.max_entry_distance_pct + 1e-9 {
                return Err(Refusal::EntryTooFar(away));
            }
        }
    }
    let targets: Vec<f64> = if draft.targets.is_empty() {
        cfg.default_target_pips
            .iter()
            .map(|t| reference + sign * t * pip)
            .collect()
    } else {
        draft.targets.clone()
    };
    // A channel posting a zone often puts its first target inside that zone:
    // "sell 3047-3055, TP1 3049" is a real target for the leg filled at 3055
    // and nonsense for the one at 3047. Refusing the whole signal over it threw
    // away tradeable posts. Keep the targets that are
    // ahead of every leg -- so a broker TP is valid for all of them -- and
    // refuse only when that leaves nothing.
    let offered = targets.len();
    let targets: Vec<f64> = targets
        .into_iter()
        .filter(|t| {
            t.is_finite()
                && *t > 0.0
                && entries.iter().all(|e| (*t - actual_entry(*e)) * sign > 0.0)
        })
        .collect();
    // A channel that posts no target at all is managed to its stop, which is
    // allowed. A channel that posted targets and has none left is not.
    if offered > 0 && targets.is_empty() {
        return Err(Refusal::NoTargetAhead);
    }
    let multiple = if cfg.follow_size_multiple && draft.size_multiple > 0.0 {
        draft.size_multiple
    } else {
        1.0
    };
    let lot_rule = cfg.lots_per_100 > 0.0 && cfg.lots_per_100.is_finite();
    let pct = if lot_rule {
        cfg.lot_rule_max_risk_pct
    } else {
        (cfg.risk_pct * multiple).min(cfg.risk_cap_pct.max(cfg.risk_pct))
    };
    // A bare call ("🔴98 SELL", no stop yet) is the first layer of a trade the
    // channel layers into with later messages: it takes one layer's share of
    // the budget and leaves the rest for them.
    let share = if stop_assumed && entries.len() == 1 && max_layers > 1 {
        1.0 / max_layers as f64
    } else {
        1.0
    };
    let budget = equity * pct / 100.0 * share;
    if !budget.is_finite() || budget <= 0.0 {
        return Err(Refusal::TooSmall);
    }
    let weight = |i: usize| {
        cfg.layer_weights
            .get(i)
            .copied()
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(1.0)
    };
    let per_lot = |es: &[f64]| -> Result<f64, Refusal> {
        es.iter().enumerate().try_fold(0.0, |total, (i, entry)| {
            crate::execution::loss_to_stop(spec, actual_entry(*entry), stop, 1.0)
                .map(|risk| total + risk * weight(i))
                .map_err(|_| Refusal::TooSmall)
        })
    };
    // Layers are trimmed to the budget, down to a single leg, unless the
    // owner has explicitly chosen to keep every relayer leg
    // (``signals_keep_all_layers``). The cap override on its own only lets
    // that one leg exceed the cap at the broker minimum lot: on 17 Sep
    // keeping every leg turned one post into four legs and a fifth of the
    // account.
    if !keep_all_layers {
        while entries.len() > 1 {
            let loss = per_lot(&entries)?;
            if loss.is_finite()
                && loss > 0.0
                && crate::execution::floor_volume(budget / loss, spec) + 1e-9 >= spec.volume_min
            {
                break;
            }
            entries.pop();
        }
    }
    let loss = per_lot(&entries)?;
    let volume = crate::execution::size_for_budget(spec, budget, loss, true)
        .map_err(|_| Refusal::TooSmall)?;
    let volume = if lot_rule {
        let weights: f64 = (0..entries.len()).map(weight).sum();
        let per_leg = crate::execution::floor_volume(
            equity / 100.0 * cfg.lots_per_100 * multiple * share / weights,
            spec,
        )
        .max(spec.volume_min);
        volume.min(per_leg)
    } else {
        volume
    };
    let legs: Vec<Leg> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let v = if weight(i) == 1.0 {
                volume
            } else {
                crate::execution::floor_volume(volume * weight(i), spec).max(spec.volume_min)
            };
            Leg {
                entry: *e,
                volume: v,
            }
        })
        .collect();
    let risk_cash = legs.iter().try_fold(0.0, |total, l| {
        crate::execution::loss_to_stop(spec, actual_entry(l.entry), stop, l.volume)
            .map(|r| total + r)
            .map_err(|_| Refusal::TooSmall)
    })?;
    if !risk_cash.is_finite() || risk_cash <= 0.0 {
        return Err(Refusal::TooSmall);
    }
    Ok(Plan {
        symbol: symbol.clone(),
        side,
        dropped_legs: asked.saturating_sub(legs.len()),
        legs,
        stop,
        targets,
        stop_assumed,
        risk_cash,
        over_budget: risk_cash > budget + 1e-9,
        risk_pct: risk_cash / equity * 100.0,
        source: draft.source.clone(),
        zone: zone(draft),
    })
}
