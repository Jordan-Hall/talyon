//! A deliberate override of the normal position and risk ceilings.
//!
//! The default caps are sized for an account that must survive a bad run. An
//! owner who wants more concurrent exposure than that -- deliberately, with
//! their eyes open -- turns this on and states the new ceilings.
//!
//! Two things are on purpose here, and they are what make this an override
//! rather than a hole:
//!
//! - **You name the number, not "off".** There is no boolean that removes the
//!   limit. An account with no ceiling is one bad hour from zero, and a number
//!   you chose is something you can see, log and argue with later.
//! - **It only ever raises.** A ceiling lower than the configured one is
//!   ignored; the normal limit still applies. That way turning the override on
//!   can never quietly tighten something and cause a refusal nobody expects.
//!
//! Nothing here bypasses the broker's own margin or stop-out. It widens what
//! this engine allows, not what the account can actually afford.

use serde::{Deserialize, Serialize};

/// The largest ceilings that may be stated, so a typo cannot mean "infinite".
pub const MAX_POSITIONS_CEILING: u32 = 100;
pub const MAX_RISK_PCT_CEILING: f64 = 100.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiskOverride {
    /// Off unless the owner turns it on. Every field below is inert until then.
    #[serde(default)]
    pub enabled: bool,
    /// Concurrent positions permitted per strategy. `0` leaves the strategy's
    /// own limit alone.
    #[serde(default)]
    pub max_concurrent_positions: u32,
    /// Account-wide reserved-risk ceiling, as % of equity. `0` leaves
    /// `account_risk_cap_pct` alone.
    #[serde(default)]
    pub account_risk_cap_pct: f64,
}

impl Default for RiskOverride {
    fn default() -> Self {
        RiskOverride {
            enabled: false,
            max_concurrent_positions: 0,
            account_risk_cap_pct: 0.0,
        }
    }
}

impl RiskOverride {
    /// Reject a configuration that cannot be honoured, rather than clamping it
    /// silently -- a ceiling the owner did not choose is worse than an error.
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if self.max_concurrent_positions > MAX_POSITIONS_CEILING {
            return Err(format!(
                "risk_override.max_concurrent_positions must be at most {MAX_POSITIONS_CEILING}"
            ));
        }
        if !self.account_risk_cap_pct.is_finite()
            || self.account_risk_cap_pct < 0.0
            || self.account_risk_cap_pct > MAX_RISK_PCT_CEILING
        {
            return Err(format!(
                "risk_override.account_risk_cap_pct must be between 0 and {MAX_RISK_PCT_CEILING}"
            ));
        }
        if self.max_concurrent_positions == 0 && self.account_risk_cap_pct == 0.0 {
            return Err(
                "risk_override is enabled but raises nothing; set a ceiling or disable it".into(),
            );
        }
        Ok(())
    }

    /// The positions a strategy may hold, after the override.
    pub fn positions_for(&self, configured: u32) -> u32 {
        if !self.enabled {
            return configured;
        }
        configured.max(self.max_concurrent_positions)
    }

    /// The account risk ceiling in percent, after the override.
    pub fn risk_cap_pct_for(&self, configured: f64) -> f64 {
        if !self.enabled {
            return configured;
        }
        configured.max(self.account_risk_cap_pct)
    }

    /// What to say in the log when this is live. An override that nobody can
    /// see in the journal is indistinguishable from a bug months later.
    pub fn describe(&self) -> Option<String> {
        self.enabled.then(|| {
            let positions = match self.max_concurrent_positions {
                0 => "strategy limit unchanged".to_string(),
                n => format!("positions raised to at least {n}"),
            };
            let risk = match self.account_risk_cap_pct {
                p if p <= 0.0 => "account risk cap unchanged".to_string(),
                p => format!("account risk cap raised to at least {p:.2}%"),
            };
            format!("RISK OVERRIDE ACTIVE: {positions}, {risk}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(positions: u32, pct: f64) -> RiskOverride {
        RiskOverride {
            enabled: true,
            max_concurrent_positions: positions,
            account_risk_cap_pct: pct,
        }
    }

    #[test]
    fn disabled_changes_nothing() {
        let off = RiskOverride::default();
        assert_eq!(off.positions_for(1), 1);
        assert_eq!(off.risk_cap_pct_for(3.0), 3.0);
        assert_eq!(off.describe(), None);
        assert!(off.validate().is_ok());
    }

    #[test]
    fn it_raises_the_ceilings_it_names() {
        let o = on(6, 20.0);
        assert_eq!(o.positions_for(1), 6);
        assert_eq!(o.risk_cap_pct_for(3.0), 20.0);
    }

    #[test]
    fn it_never_lowers_an_existing_limit() {
        // A strategy already allowed 8; an override of 6 must not tighten it.
        let o = on(6, 2.0);
        assert_eq!(o.positions_for(8), 8);
        assert_eq!(o.risk_cap_pct_for(3.0), 3.0);
    }

    #[test]
    fn a_zero_field_leaves_that_limit_alone() {
        let positions_only = on(5, 0.0);
        assert_eq!(positions_only.positions_for(1), 5);
        assert_eq!(positions_only.risk_cap_pct_for(3.0), 3.0);

        let risk_only = on(0, 15.0);
        assert_eq!(risk_only.positions_for(1), 1);
        assert_eq!(risk_only.risk_cap_pct_for(3.0), 15.0);
    }

    #[test]
    fn an_override_that_raises_nothing_is_an_error() {
        assert!(on(0, 0.0).validate().is_err());
    }

    #[test]
    fn absurd_ceilings_are_refused_not_clamped() {
        assert!(on(MAX_POSITIONS_CEILING + 1, 10.0).validate().is_err());
        assert!(on(5, 101.0).validate().is_err());
        assert!(on(5, f64::NAN).validate().is_err());
        assert!(on(5, -1.0).validate().is_err());
    }

    #[test]
    fn the_ceilings_themselves_are_allowed() {
        assert!(
            on(MAX_POSITIONS_CEILING, MAX_RISK_PCT_CEILING)
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn an_active_override_says_so_for_the_log() {
        let described = on(6, 20.0).describe().unwrap();
        assert!(described.contains("RISK OVERRIDE ACTIVE"));
        assert!(described.contains("6"));
        assert!(described.contains("20.00%"));
    }
}
