//! Pure cap policy. Strategy records must come from the host's trusted settings.
use crate::model::{AccountSnapshot, BrokerCommand};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SmallAccount {
    pub enabled: bool,
    pub threshold_cash: f64,
    pub currency: String,
}
impl Default for SmallAccount {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_cash: 750.0,
            currency: "USD".into(),
        }
    }
}
impl SmallAccount {
    pub fn validate(&self) -> Result<(), String> {
        if !self.threshold_cash.is_finite()
            || self.threshold_cash <= 0.0
            || self.currency.len() != 3
            || !self.currency.bytes().all(|c| c.is_ascii_uppercase())
        {
            return Err(
                "small account policy requires a finite threshold and uppercase account currency"
                    .into(),
            );
        }
        Ok(())
    }
    pub fn active(&self, snapshot: &AccountSnapshot) -> bool {
        self.validate().is_ok()
            && self.enabled
            && snapshot.currency == self.currency
            && snapshot.equity.is_finite()
            && snapshot.equity > 0.0
            && snapshot.equity < self.threshold_cash
    }
    pub fn permits(&self, snapshot: &AccountSnapshot, volume: f64, minimum: f64) -> bool {
        if self.validate().is_err() {
            return false;
        }
        minimum_exception(
            snapshot.equity,
            self.threshold_cash,
            self.enabled,
            snapshot.currency == self.currency,
            true,
            volume,
            minimum,
        )
    }
}

fn minimum_exception(
    equity: f64,
    threshold: f64,
    enabled: bool,
    currency_matches: bool,
    native_strategy: bool,
    volume: f64,
    minimum: f64,
) -> bool {
    let positive = |value: f64| value.is_finite() && value > 0.0;
    enabled
        && currency_matches
        && native_strategy
        && positive(equity)
        && positive(threshold)
        && equity < threshold
        && positive(volume)
        && positive(minimum)
        && (volume - minimum).abs() <= 1e-9
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrategyAdmission {
    pub enabled: bool,
    pub id: String,
    pub symbols: Vec<String>,
    pub timeframe: String,
    pub deterministic_small_account: Option<SmallAccount>,
}
/// A cap calculation is not permission to dispatch or proof of reservation.
pub fn cap(
    strategies: &[StrategyAdmission],
    snapshot: &AccountSnapshot,
    command: &BrokerCommand,
    id: &str,
    automatic: bool,
    base_cap: f64,
    committed: f64,
    actual_risk: f64,
) -> Result<f64, String> {
    if !base_cap.is_finite()
        || base_cap < 0.0
        || !committed.is_finite()
        || committed < 0.0
        || !actual_risk.is_finite()
        || actual_risk <= 0.0
    {
        return Err("invalid_admission_risk".into());
    }
    if !automatic {
        return Ok(base_cap);
    }
    let BrokerCommand::Market { symbol, volume, .. } = command else {
        return Ok(base_cap);
    };
    let Some(spec) = snapshot.specs.get(symbol) else {
        return Ok(base_cap);
    };
    for strategy in strategies.iter().filter(|s| {
        s.enabled
            && (s.symbols.is_empty()
                || s.symbols
                    .iter()
                    .any(|value| value.eq_ignore_ascii_case(symbol)))
    }) {
        let prefix = format!(
            "st:{}:{}:{}:",
            strategy.id,
            symbol,
            strategy.timeframe.to_uppercase()
        );
        let Some(bar_time) = id
            .strip_prefix(&prefix)
            .and_then(|tail| tail.parse::<i64>().ok())
        else {
            continue;
        };
        if bar_time < 0 {
            continue;
        }
        if let Some(policy) = &strategy.deterministic_small_account {
            if policy.permits(snapshot, *volume, spec.volume_min) {
                let cap = base_cap.max(committed + actual_risk);
                if !cap.is_finite() {
                    return Err("admission_risk_overflow".into());
                }
                return Ok(cap);
            }
        }
    }
    Ok(base_cap)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    unsafe extern "C" {
        fn gd_minimum_exception(
            equity: f64,
            threshold: f64,
            enabled: i32,
            currency_matches: i32,
            native_strategy: i32,
            volume: f64,
            minimum: f64,
        ) -> i32;
    }
    #[test]
    fn portable_minimum_exception_matches_native_c_boundary_matrix() {
        for equity in [f64::NAN, f64::INFINITY, -1.0, 0.0, 749.999, 750.0, 750.001] {
            for threshold in [f64::NAN, f64::INFINITY, -1.0, 0.0, 750.0] {
                for volume in [
                    f64::NAN,
                    f64::INFINITY,
                    -1.0,
                    0.0,
                    0.009999999,
                    0.01,
                    0.0100000005,
                    0.02,
                ] {
                    for minimum in [f64::NAN, f64::INFINITY, -1.0, 0.0, 0.01] {
                        for enabled in [false, true] {
                            for currency in [false, true] {
                                for native in [false, true] {
                                    let expected = unsafe {
                                        gd_minimum_exception(
                                            equity,
                                            threshold,
                                            i32::from(enabled),
                                            i32::from(currency),
                                            i32::from(native),
                                            volume,
                                            minimum,
                                        ) != 0
                                    };
                                    assert_eq!(
                                        minimum_exception(
                                            equity, threshold, enabled, currency, native, volume,
                                            minimum
                                        ),
                                        expected
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
