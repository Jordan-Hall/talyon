//! Whether a channel has earned the right to trade on its own.
//!
//! A channel is put on auto by the owner, but staying there is decided by what
//! it actually did. This reads the live per-channel scorecard and, when a
//! channel is losing over a meaningful sample, quietly drops it from `Auto` to
//! `Notify`: its signals still arrive and are still shown, they just stop
//! opening trades by themselves.
//!
//! Three properties matter, and each is a deliberate choice:
//!
//! - **Innocent until proven.** Below `min_closed` closed trades there is not
//!   enough evidence to judge, so the channel keeps trading. Culling on three
//!   trades is culling on noise.
//! - **It heals.** The verdict is recomputed from the rolling scorecard every
//!   time, so a channel that comes good returns to auto on its own. Nothing is
//!   latched, and nothing needs the owner to remember to turn it back on.
//! - **It never silences.** A held channel drops to `Notify`, never `Off`. The
//!   owner still sees every signal and can take it by hand. Hiding a signal is
//!   a different and much worse decision than declining to auto-trade it.

use super::Mode;
use crate::research::scorecard::Score;
use serde::{Deserialize, Serialize};

/// When a channel stops being allowed to trade on its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoCullPolicy {
    /// Off by default: this takes trading decisions away from a channel the
    /// owner explicitly armed, so it is opted into, not assumed.
    #[serde(default)]
    pub enabled: bool,
    /// Closed trades required before any judgement is passed.
    #[serde(default = "d_min_closed")]
    pub min_closed: usize,
    /// Gross win / gross loss. At or below this the channel is held.
    #[serde(default = "d_min_pf")]
    pub min_profit_factor: f64,
    /// Average net per closed trade, in account currency. Held at or below.
    #[serde(default = "d_min_expectancy")]
    pub min_expectancy: f64,
    /// Peak-to-trough drawdown in R multiples that holds the channel even before
    /// `min_closed` trades are reached. Zero or less disables the drawdown trigger.
    #[serde(default = "d_max_drawdown_r")]
    pub max_drawdown_r: f64,
    /// Ask before taking a channel off auto, rather than doing it and saying
    /// so afterwards.
    ///
    /// The owner's objection, 22 Sep: a gate that silently demotes a channel
    /// they armed -- while the channel list still reads "auto" -- is the app
    /// disagreeing with itself. On by default: the judgement is still made and
    /// surfaced, but acting on it is the owner's.
    #[serde(default = "d_ask_first")]
    pub ask_first: bool,
    /// Channel ids the owner has agreed to hold. Only these are actually
    /// demoted while `ask_first` is on.
    #[serde(default)]
    pub approved_holds: Vec<i64>,
    /// Channel ids the owner has told to keep trading. The gate still measures
    /// them and still holds its opinion; it just stops asking, until the
    /// reason changes.
    #[serde(default)]
    pub dismissed_holds: Vec<i64>,
}

fn d_ask_first() -> bool {
    true
}

fn d_min_closed() -> usize {
    10
}
fn d_min_pf() -> f64 {
    1.0
}
fn d_min_expectancy() -> f64 {
    0.0
}
fn d_max_drawdown_r() -> f64 {
    5.0
}

impl Default for AutoCullPolicy {
    fn default() -> Self {
        AutoCullPolicy {
            enabled: false,
            min_closed: d_min_closed(),
            min_profit_factor: d_min_pf(),
            min_expectancy: d_min_expectancy(),
            max_drawdown_r: d_max_drawdown_r(),
            ask_first: d_ask_first(),
            approved_holds: Vec::new(),
            dismissed_holds: Vec::new(),
        }
    }
}

/// The verdict on one channel.
#[derive(Debug, Clone, PartialEq)]
pub enum Standing {
    /// Trades on its own, as configured.
    Admitted,
    /// Still notifies, but does not place. Carries the reason, which is worth
    /// showing to the owner -- a silent downgrade is indistinguishable from a
    /// bug.
    Held(String),
}

impl Standing {
    pub fn reason(&self) -> Option<&str> {
        match self {
            Standing::Admitted => None,
            Standing::Held(why) => Some(why),
        }
    }
}

/// Judge one channel from its scorecard entry.
///
/// `score` is `None` when the channel has no attributed deals yet, which is the
/// same situation as too few of them: not enough to judge.
pub fn assess(score: Option<&Score>, policy: &AutoCullPolicy) -> Standing {
    if !policy.enabled {
        return Standing::Admitted;
    }
    let Some(score) = score else {
        return Standing::Admitted;
    };
    if policy.max_drawdown_r > 0.0
        && score.closed >= 3
        && score.max_drawdown_r >= policy.max_drawdown_r
    {
        return Standing::Held(format!(
            "drawdown {:.1}R over {} closed trades reached the {:.1}R limit",
            score.max_drawdown_r, score.closed, policy.max_drawdown_r
        ));
    }
    if score.closed < policy.min_closed {
        return Standing::Admitted;
    }

    // Profit factor is absent when there were no losses at all, which is not a
    // reason to hold anything.
    if let Some(pf) = score.profit_factor
        && pf <= policy.min_profit_factor
    {
        return Standing::Held(format!(
            "profit factor {pf:.2} over {} closed trades is at or below {:.2}",
            score.closed, policy.min_profit_factor
        ));
    }
    if let Some(expectancy) = score.expectancy
        && expectancy <= policy.min_expectancy
    {
        return Standing::Held(format!(
            "expectancy {expectancy:.2} per trade over {} closed trades is at or below {:.2}",
            score.closed, policy.min_expectancy
        ));
    }
    Standing::Admitted
}

/// The mode a channel actually runs in, after its record is taken into account.
///
/// Only `Auto` can be downgraded, and only ever to `Notify`. A channel the owner
/// set to `Off` or `Notify` is left exactly where it was put.
/// What the engine will actually do, given the configured mode, the gate's
/// verdict, and whether the owner has agreed to act on it.
///
/// `approved` is false for a hold the owner has not answered yet: the verdict
/// is shown, the channel keeps trading, and nothing changes behind their back.
pub fn effective_mode(configured: Mode, standing: &Standing, approved: bool) -> Mode {
    match (configured, standing) {
        (Mode::Auto, Standing::Held(_)) if approved => Mode::Notify,
        (mode, _) => mode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(closed: usize, pf: Option<f64>, expectancy: Option<f64>) -> Score {
        Score {
            closed,
            profit_factor: pf,
            expectancy,
            ..Default::default()
        }
    }

    fn on() -> AutoCullPolicy {
        AutoCullPolicy {
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_disabled_policy_judges_nothing() {
        let losing = score(50, Some(0.4), Some(-3.0));
        assert_eq!(
            assess(Some(&losing), &AutoCullPolicy::default()),
            Standing::Admitted
        );
    }

    #[test]
    fn a_channel_with_too_little_history_keeps_trading() {
        // Losing badly, but over three trades that is noise, not evidence.
        let thin = score(3, Some(0.2), Some(-5.0));
        assert_eq!(assess(Some(&thin), &on()), Standing::Admitted);
    }

    #[test]
    fn a_channel_with_no_deals_yet_keeps_trading() {
        assert_eq!(assess(None, &on()), Standing::Admitted);
    }

    #[test]
    fn a_losing_channel_over_a_real_sample_is_held() {
        // The shape of the live BTC breakout holdout: profit factor 0.71.
        let losing = score(16, Some(0.71), Some(-0.60));
        let standing = assess(Some(&losing), &on());
        assert!(matches!(standing, Standing::Held(_)));
        assert!(standing.reason().unwrap().contains("profit factor 0.71"));
    }

    #[test]
    fn a_winning_channel_is_admitted() {
        let winning = score(30, Some(1.6), Some(1.25));
        assert_eq!(assess(Some(&winning), &on()), Standing::Admitted);
    }

    #[test]
    fn breaking_even_is_not_good_enough() {
        // Profit factor exactly 1.0 pays the spread for nothing.
        let flat = score(25, Some(1.0), Some(0.0));
        assert!(matches!(assess(Some(&flat), &on()), Standing::Held(_)));
    }

    #[test]
    fn no_losses_yet_is_not_a_reason_to_hold() {
        // profit_factor is None when nothing has lost; expectancy still decides.
        let unbeaten = score(12, None, Some(2.0));
        assert_eq!(assess(Some(&unbeaten), &on()), Standing::Admitted);
    }

    #[test]
    fn a_held_channel_drops_to_notify_never_off() {
        let held = Standing::Held("losing".into());
        // Agreed: the hold takes effect.
        assert_eq!(effective_mode(Mode::Auto, &held, true), Mode::Notify);
        // Not answered yet: the channel the owner armed keeps trading.
        assert_eq!(effective_mode(Mode::Auto, &held, false), Mode::Auto);
    }

    #[test]
    fn holding_never_promotes_or_silences_other_modes() {
        let held = Standing::Held("losing".into());
        assert_eq!(effective_mode(Mode::Off, &held, true), Mode::Off);
        assert_eq!(effective_mode(Mode::Notify, &held, true), Mode::Notify);
        // And an admitted channel is untouched.
        assert_eq!(
            effective_mode(Mode::Auto, &Standing::Admitted, true),
            Mode::Auto
        );
    }

    #[test]
    fn the_verdict_heals_when_the_record_does() {
        let policy = on();
        let bad = score(20, Some(0.8), Some(-0.5));
        assert!(matches!(assess(Some(&bad), &policy), Standing::Held(_)));
        // Same channel after it comes good -- nothing latched, no manual reset.
        let good = score(40, Some(1.4), Some(0.9));
        assert_eq!(assess(Some(&good), &policy), Standing::Admitted);
    }

    #[test]
    fn five_r_drawdown_holds_even_before_ten_closed_trades() {
        let mut s = score(5, Some(0.1), Some(-10.0));
        s.max_drawdown_r = 5.0;
        let standing = assess(Some(&s), &on());
        assert!(matches!(standing, Standing::Held(_)));
        assert!(standing.reason().unwrap().contains("drawdown 5.0R"));
        // Disabled policy still admits.
        assert_eq!(
            assess(Some(&s), &AutoCullPolicy::default()),
            Standing::Admitted
        );
        // Explicitly disabling the drawdown cap falls back to min_closed.
        let mut no_dd = on();
        no_dd.max_drawdown_r = 0.0;
        assert_eq!(assess(Some(&s), &no_dd), Standing::Admitted);
    }
}
