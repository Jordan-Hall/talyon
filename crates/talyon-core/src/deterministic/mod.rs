//! Fixed, versioned native model shared verbatim with the tick research runner.
//! No model network calls, random signal generation, or online parameter fitting.
use crate::model::{AccountSnapshot, Bar, BrokerCommand, Side, SymbolSpec};
use crate::rules::strategy::{Entry, Strategy};
use serde::{Deserialize, Serialize};

pub const VERSION: &str = "gd-deterministic-v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub fast: u32,
    pub slow: u32,
    pub atr: u32,
    pub breakout: u32,
    pub efficiency: u32,
    pub trend_min_er: f64,
    pub range_max_er: f64,
    pub trend_separation_atr: f64,
    pub range_z: f64,
    pub stop_atr: f64,
    /// Optional fixed price distance; zero selects stop_atr * ATR.
    pub stop_distance: f64,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            fast: 12,
            slow: 48,
            atr: 14,
            breakout: 20,
            efficiency: 20,
            trend_min_er: 0.35,
            range_max_er: 0.20,
            trend_separation_atr: 0.25,
            range_z: 1.5,
            stop_atr: 2.0,
            stop_distance: 0.0,
        }
    }
}

#[repr(C)]
struct RawModel {
    abi: u32,
    fast: u32,
    slow: u32,
    atr: u32,
    breakout: u32,
    efficiency: u32,
    trend_min_er: f64,
    range_max_er: f64,
    trend_separation_atr: f64,
    range_z: f64,
    stop_atr: f64,
    stop_distance: f64,
}
impl From<&Model> for RawModel {
    fn from(m: &Model) -> Self {
        Self {
            abi: 1,
            fast: m.fast,
            slow: m.slow,
            atr: m.atr,
            breakout: m.breakout,
            efficiency: m.efficiency,
            trend_min_er: m.trend_min_er,
            range_max_er: m.range_max_er,
            trend_separation_atr: m.trend_separation_atr,
            range_z: m.range_z,
            stop_atr: m.stop_atr,
            stop_distance: m.stop_distance,
        }
    }
}
#[repr(C)]
struct RawBar {
    time: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}
#[repr(C)]
#[derive(Default)]
struct RawDecision {
    side: i32,
    reason: i32,
    atr: f64,
    efficiency: f64,
    raw_stop: f64,
}

unsafe extern "C" {
    fn gd_model_abi() -> u32;
    fn gd_model_validate(config: *const RawModel) -> i32;
    fn gd_model_evaluate(
        bars: *const RawBar,
        count: usize,
        config: *const RawModel,
        out: *mut RawDecision,
    ) -> i32;
    fn gd_size(
        budget: f64,
        per_lot: f64,
        minimum: f64,
        step: f64,
        maximum: f64,
        allow_minimum: i32,
        volume: *mut f64,
    ) -> i32;
}

impl Model {
    pub fn validate(&self) -> Result<(), String> {
        let raw = RawModel::from(self);
        // The immutable repr(C) input and synchronous call cannot outlive raw.
        if unsafe { gd_model_abi() != 1 || gd_model_validate(&raw) != 0 } {
            return Err("invalid deterministic model configuration or ABI".into());
        }
        Ok(())
    }
    pub fn evaluate(&self, bars: &[Bar]) -> Result<Option<crate::rules::strategy::Signal>, String> {
        self.validate()?;
        let config = RawModel::from(self);
        let raw: Vec<RawBar> = bars
            .iter()
            .map(|b| RawBar {
                time: b.time,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
            })
            .collect();
        let mut decision = RawDecision::default();
        // All pointers reference live, correctly sized allocations; the kernel
        // writes only to decision and never retains pointers or mutates bars.
        let status = unsafe { gd_model_evaluate(raw.as_ptr(), raw.len(), &config, &mut decision) };
        if status != 0 {
            return Err(format!("deterministic_input_error:{status}"));
        }
        if decision.side == 0 {
            return Ok(None);
        }
        let reason = match decision.reason {
            1 => "breakout",
            2 => "trend_pullback",
            3 => "range_rejection",
            _ => return Err("unknown deterministic decision".into()),
        };
        Ok(Some(crate::rules::strategy::Signal {
            side: if decision.side == 1 {
                Side::Buy
            } else {
                Side::Sell
            },
            reason: format!("{VERSION}:{reason}"),
            stop_anchor: decision.raw_stop,
            target: None,
        }))
    }
}

pub use crate::admission_cap::SmallAccount;

pub fn validate_strategy(strategy: &Strategy) -> Result<(), String> {
    if let Entry::Deterministic {
        model,
        small_account,
    } = &strategy.entry
    {
        model.validate()?;
        small_account.validate()?;
        // Keep the ownership label intact beside the broker reconciliation tag.
        if strategy.id.is_empty()
            || strategy.id.len() > 19
            || !strategy
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(
                "deterministic strategy IDs must be 1-19 ASCII letters, digits, '-' or '_'".into(),
            );
        }
    }
    Ok(())
}

pub fn small_account_for(strategy: &Strategy, snapshot: &AccountSnapshot) -> bool {
    match &strategy.entry {
        Entry::Deterministic { small_account, .. } => small_account.active(snapshot),
        _ => false,
    }
}

pub fn size(
    budget: f64,
    per_lot: f64,
    spec: &SymbolSpec,
    allow_minimum: bool,
) -> Result<f64, String> {
    crate::execution::validate_spec(spec)?;
    let mut volume = 0.0;
    let status = unsafe {
        gd_size(
            budget,
            per_lot,
            spec.volume_min,
            spec.volume_step,
            spec.volume_max,
            i32::from(allow_minimum),
            &mut volume,
        )
    };
    if status == 0 {
        Ok(volume)
    } else {
        Err(format!("deterministic_sizing:{status}"))
    }
}

/// Extend this one native strategy reservation only. Never rewrite account
/// settings, trust a caller-declared risk, or grant an oversized-lot exception.
pub fn admission_cap(
    strategies: &[Strategy],
    snapshot: &AccountSnapshot,
    command: &BrokerCommand,
    id: &str,
    automatic: bool,
    base_cap: f64,
    committed: f64,
    actual_risk: f64,
) -> Result<f64, String> {
    let policies: Vec<_> = strategies
        .iter()
        .map(|strategy| crate::admission_cap::StrategyAdmission {
            enabled: strategy.enabled,
            id: strategy.id.clone(),
            symbols: strategy.symbols.clone(),
            timeframe: strategy.timeframe.clone(),
            deterministic_small_account: match &strategy.entry {
                Entry::Deterministic { small_account, .. } => Some(small_account.clone()),
                _ => None,
            },
        })
        .collect();
    crate::admission_cap::cap(
        &policies,
        snapshot,
        command,
        id,
        automatic,
        base_cap,
        committed,
        actual_risk,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abi_and_default_configuration_are_valid() {
        Model::default().validate().unwrap();
    }
    #[test]
    fn native_sizing_preserves_minimum_lot_without_hiding_risk() {
        let spec = SymbolSpec::xauusd();
        assert!(size(0.5, 1000.0, &spec, false).is_err());
        assert_eq!(size(0.5, 1000.0, &spec, true).unwrap(), 0.01);
    }
    #[test]
    fn threshold_is_strict_and_currency_explicit() {
        let p = SmallAccount {
            enabled: true,
            ..Default::default()
        };
        let s = AccountSnapshot {
            equity: 749.99,
            currency: "USD".into(),
            ..Default::default()
        };
        assert!(p.permits(&s, 0.01, 0.01));
        assert!(!p.permits(
            &AccountSnapshot {
                equity: 750.0,
                ..s.clone()
            },
            0.01,
            0.01
        ));
        assert!(!p.permits(
            &AccountSnapshot {
                currency: "GBP".into(),
                ..s.clone()
            },
            0.01,
            0.01
        ));
        assert!(!p.permits(&s, 0.02, 0.01));
    }
    #[test]
    fn public_requests_never_receive_the_automatic_minimum_exception() {
        let mut s = AccountSnapshot {
            equity: 100.0,
            currency: "USD".into(),
            ..Default::default()
        };
        s.specs.insert("XAUUSD".into(), SymbolSpec::xauusd());
        let st = Strategy {
            id: "d1".into(),
            enabled: true,
            entry: Entry::Deterministic {
                model: Model::default(),
                small_account: SmallAccount {
                    enabled: true,
                    ..Default::default()
                },
            },
            ..Default::default()
        };
        let cmd = BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 1990.0,
            tp: 2020.0,
            comment: String::new(),
        };
        assert_eq!(
            admission_cap(
                &[st.clone()],
                &s,
                &cmd,
                "st:d1:XAUUSD:M15:900",
                false,
                3.0,
                0.0,
                10.2
            )
            .unwrap(),
            3.0
        );
        assert_eq!(
            admission_cap(
                &[st],
                &s,
                &cmd,
                "st:d1:XAUUSD:M15:900",
                true,
                3.0,
                0.0,
                10.2
            )
            .unwrap(),
            10.2
        );
    }
}
