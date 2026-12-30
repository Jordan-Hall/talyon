//! Pure entry checks shared by native execution and browser policy previews.
//! Hosts own authority, complete broker books, durable receipts and reservations.
use crate::model::{AccountSnapshot, BrokerCommand, Side};
use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "reason", rename_all = "snake_case")]
pub enum Refusal {
    Invalid(String),
    Stale(i64),
    StaleQuote(i64),
    Uncertain(String),
}

pub fn declared_risk(risk: Option<f64>) -> Result<(), Refusal> {
    if risk.is_some_and(|r| !r.is_finite() || r < 0.0) {
        return Err(Refusal::Invalid("invalid_declared_risk".into()));
    }
    Ok(())
}
pub fn snapshot_age(age: Option<i64>, maximum: u64) -> Result<(), Refusal> {
    match age {
        Some(age) if age >= 0 && age <= maximum as i64 => Ok(()),
        age => Err(Refusal::Stale(age.unwrap_or(-1))),
    }
}
pub fn quote_age(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
    now: i64,
    maximum: u64,
) -> Result<(), Refusal> {
    let age = command
        .symbol()
        .and_then(|s| snapshot.quotes.get(s))
        .map(|q| now.saturating_sub(q.time_ms));
    match age {
        Some(age) if age >= -5_000 && age <= maximum as i64 => Ok(()),
        age => Err(Refusal::StaleQuote(age.unwrap_or(-1))),
    }
}
pub fn daily_loss(
    id: &str,
    snapshot: &AccountSnapshot,
    limit_pct: f64,
    start: f64,
) -> Result<(), Refusal> {
    // Signals (bkt-) and strategies (st:) are both automatic entries.
    if (id.starts_with("bkt-") || id.starts_with("st:"))
        && limit_pct > 0.0
        && start > 0.0
        && snapshot.equity <= start * (1.0 - limit_pct / 100.0)
    {
        return Err(Refusal::Invalid(format!(
            "daily loss limit: equity {:.2} is {:.1}% below today's start {:.2}; no new signal entries until tomorrow",
            snapshot.equity,
            (1.0 - snapshot.equity / start) * 100.0,
            start
        )));
    }
    Ok(())
}
/// The owner's ceiling on one trade's risk as a share of equity.
pub fn trade_risk_share(
    snapshot: &AccountSnapshot,
    risk: f64,
    limit_pct: f64,
) -> Result<(), Refusal> {
    if limit_pct > 0.0 && risk > snapshot.equity * limit_pct / 100.0 + 1e-6 {
        let share = if snapshot.equity > 0.0 {
            format!(" ({:.1}% of the account)", risk / snapshot.equity * 100.0)
        } else {
            String::new()
        };
        return Err(Refusal::Invalid(format!(
            "this trade would lose {risk:.2} {}{share} at its stop; you allow {limit_pct}% most per trade",
            snapshot.currency
        )));
    }
    Ok(())
}
pub fn hedging(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
    forbid: bool,
    allow: bool,
) -> Result<(), Refusal> {
    if forbid || !allow {
        let side = match command {
            BrokerCommand::Market { side, .. } => Some(*side),
            BrokerCommand::Pending { kind, .. } => Some(kind.side()),
            _ => None,
        };
        if let (Some(symbol), Some(side)) = (command.symbol(), side) {
            if let Some(position) = snapshot
                .positions
                .iter()
                .find(|p| p.symbol == symbol && p.side != side)
            {
                let open = if position.side == Side::Buy {
                    "buy"
                } else {
                    "sell"
                };
                return Err(Refusal::Invalid(format!(
                    "hedging_not_allowed: a {open} on {symbol} is open (#{}). Close it first, or allow hedging in Settings.",
                    position.ticket
                )));
            }
        }
    }
    Ok(())
}
pub fn uncertainty(
    command: &BrokerCommand,
    id: &str,
    pending: &[(String, String)],
) -> Result<(), Refusal> {
    if let Some((other, _)) = pending.iter().find(|(other, raw)| {
        let Ok(previous) = serde_json::from_str::<BrokerCommand>(raw) else {
            return true;
        };
        command.duplicates_entry(id, &previous, other)
    }) {
        return Err(Refusal::Uncertain(other.clone()));
    }
    Ok(())
}
pub fn entry_risk(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
    declared: Option<f64>,
    one_click: bool,
) -> Result<(f64, bool), Refusal> {
    let unprotected = one_click
        && matches!(command, BrokerCommand::Market { sl, .. } | BrokerCommand::Pending { sl, .. } if *sl == 0.0);
    let risk = crate::execution::entry_risk_policy(command, snapshot, unprotected)
        .map_err(|code| Refusal::Invalid(size_words(&code, command, snapshot).unwrap_or(code)))?
        .ok_or_else(|| Refusal::Invalid("entry risk missing".into()))?
        .max(declared.unwrap_or(0.0));
    Ok((risk, unprotected))
}

/// What was wrong with the size, for the person who set it. No size is ever changed here.
fn size_words(code: &str, command: &BrokerCommand, snapshot: &AccountSnapshot) -> Option<String> {
    let volume = match command {
        BrokerCommand::Market { volume, .. } | BrokerCommand::Pending { volume, .. } => *volume,
        _ => return None,
    };
    let spec = snapshot.specs.get(command.symbol()?)?;
    match code {
        "invalid_broker_volume" if volume > spec.volume_max => Some(format!(
            "The most you can enter is {} lots.",
            spec.volume_max
        )),
        "invalid_broker_volume" if volume > 0.0 => Some(format!(
            "The least you can enter is {} lots.",
            spec.volume_min
        )),
        "volume_not_on_broker_step" => Some(format!(
            "The size must go up in steps of {} lots.",
            spec.volume_step
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_size_outside_the_range_is_refused_by_every_door_and_said_in_words() {
        let mut snapshot = AccountSnapshot {
            equity: 1e9,
            ..Default::default()
        };
        snapshot
            .specs
            .insert("XAUUSD".into(), crate::model::SymbolSpec::xauusd());
        snapshot.quotes.insert(
            "XAUUSD".into(),
            crate::model::Tick {
                bid: 3999.8,
                ask: 4000.0,
                ..Default::default()
            },
        );
        let at = |volume: f64, sl: f64, waiting: bool| {
            if waiting {
                BrokerCommand::Pending {
                    symbol: "XAUUSD".into(),
                    kind: crate::model::OrderKind::BuyLimit,
                    volume,
                    price: 3990.0,
                    sl,
                    tp: 0.0,
                    stop_limit: 0.0,
                    expiry: 0,
                    comment: String::new(),
                }
            } else {
                BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    volume,
                    sl,
                    tp: 0.0,
                    comment: String::new(),
                }
            }
        };
        for (volume, why) in [
            (59990.29, "The most you can enter is 100 lots."),
            (100.01, "The most you can enter is 100 lots."),
            (0.001, "The least you can enter is 0.01 lots."),
            (0.015, "The size must go up in steps of 0.01 lots."),
        ] {
            for (sl, waiting) in [(0.0, false), (3980.0, false), (0.0, true), (3980.0, true)] {
                assert_eq!(
                    entry_risk(&at(volume, sl, waiting), &snapshot, None, true),
                    Err(Refusal::Invalid(why.into())),
                    "{volume} {sl} {waiting}"
                );
            }
        }
        for volume in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(entry_risk(&at(volume, 0.0, false), &snapshot, None, true).is_err());
        }
        assert!(entry_risk(&at(100.0, 3980.0, false), &snapshot, None, false).is_ok());
    }
    #[test]
    fn snapshot_boundaries_preserve_native_refusals() {
        assert_eq!(snapshot_age(None, 5000), Err(Refusal::Stale(-1)));
        assert_eq!(snapshot_age(Some(-1), 5000), Err(Refusal::Stale(-1)));
        assert!(snapshot_age(Some(0), 5000).is_ok());
        assert!(snapshot_age(Some(5000), 5000).is_ok());
        assert_eq!(snapshot_age(Some(5001), 5000), Err(Refusal::Stale(5001)));
    }
    #[test]
    fn declared_risk_cannot_hide_non_finite_values() {
        for risk in [f64::NAN, f64::INFINITY, -1.0] {
            assert_eq!(
                declared_risk(Some(risk)),
                Err(Refusal::Invalid("invalid_declared_risk".into()))
            );
        }
        assert!(declared_risk(Some(0.0)).is_ok());
    }
    #[test]
    fn daily_loss_applies_only_to_signal_baskets_and_keeps_exact_message() {
        let snapshot = AccountSnapshot {
            equity: 950.0,
            ..Default::default()
        };
        assert!(daily_loss("manual", &snapshot, 5.0, 1000.0).is_ok());
        assert_eq!(daily_loss("bkt-signal", &snapshot, 5.0, 1000.0), Err(Refusal::Invalid(
            "daily loss limit: equity 950.00 is 5.0% below today's start 1000.00; no new signal entries until tomorrow".into())));
        assert!(daily_loss("bkt-signal", &snapshot, 5.0, 0.0).is_ok());
    }
    #[test]
    fn corrupt_uncertain_payload_holds_execution() {
        let command = BrokerCommand::CancelOrder { ticket: i64::MAX };
        assert_eq!(
            uncertainty(&command, "new", &[("old".into(), "bad JSON".into())]),
            Err(Refusal::Uncertain("old".into()))
        );
    }
}
