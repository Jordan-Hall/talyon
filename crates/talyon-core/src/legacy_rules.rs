//! The fixed rule set older apps kept (ledger key `non_negotiables`), before
//! the rulebook. Only what is needed to read it back survives here: the engine
//! moves it into the rulebook once, when it starts (`rulebook_adopt_legacy`,
//! `rulebook::from_legacy`), and clears it. Nothing checks these any more.
use serde::{Deserialize, Serialize};

/// The ledger key the old set was kept under.
pub const KV_KEY: &str = "non_negotiables";

/// The chart whose trend a trade of your own had to follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrendChart {
    #[default]
    Off,
    H1,
    H4,
    D1,
}

/// The old set, as it was stored. 0 or false is off.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub daily_loss_pct: f64,
    pub max_trades_per_day: u32,
    pub cooldown_after_loss_min: u32,
    pub require_stop: bool,
    pub with_trend: TrendChart,
    pub max_losses_in_a_row: u32,
    pub max_losses_per_day: u32,
    pub max_risk_pct: f64,
    pub min_rr: f64,
    pub max_open_trades: u32,
    pub keep_stop: bool,
}

/// A loosening the owner asked for, applied whole once its 24 hours were over.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub rules: Rules,
    pub requested_ms: i64,
    pub effective_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub rules: Rules,
    pub pending: Option<Pending>,
}

impl Rules {
    pub fn any_on(&self) -> bool {
        self.daily_loss_pct > 0.0
            || self.max_trades_per_day > 0
            || self.cooldown_after_loss_min > 0
            || self.require_stop
            || self.with_trend != TrendChart::Off
            || self.max_losses_in_a_row > 0
            || self.max_losses_per_day > 0
            || self.max_risk_pct > 0.0
            || self.min_rr > 0.0
            || self.max_open_trades > 0
            || self.keep_stop
    }
}

impl State {
    /// The rules in force at [now]: a loosening whose 24 hours are over applies, as it
    /// would have; one still waiting is dropped and the stricter rules stay.
    pub fn in_force(&self, now: i64) -> Rules {
        match self.pending {
            Some(p) if p.effective_ms <= now => p.rules,
            _ => self.rules,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_shape_reads_back_and_a_finished_wait_applies() {
        let raw = r#"{"rules":{"daily_loss_pct":3.0,"require_stop":true,"with_trend":"h4","keep_stop":true},
            "pending":{"rules":{"daily_loss_pct":3.0},"requested_ms":0,"effective_ms":100}}"#;
        let s: State = serde_json::from_str(raw).unwrap();
        assert_eq!(s.rules.with_trend, TrendChart::H4);
        assert!(s.rules.any_on() && s.rules.require_stop && s.rules.keep_stop);
        assert_eq!(
            s.in_force(99),
            s.rules,
            "still waiting: the stricter rules stay"
        );
        assert_eq!(
            s.in_force(100),
            Rules {
                daily_loss_pct: 3.0,
                ..Rules::default()
            }
        );
        assert!(!serde_json::from_str::<State>("{}").unwrap().rules.any_on());
    }
}
