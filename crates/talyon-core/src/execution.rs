//! Broker constraints shared by native strategies, signal baskets and dispatch.
//! Cash amounts use the broker's account-currency tick value, never a USD assumption.
use crate::model::{AccountSnapshot, Bar, BrokerCommand, Side, SymbolSpec};

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}
fn quantity_tolerance(bound: f64) -> f64 {
    bound * (f64::EPSILON * 8.0)
}

pub fn validate_spec(spec: &SymbolSpec) -> Result<(), String> {
    if !positive(spec.tick_size)
        || !positive(spec.tick_value)
        || !positive(spec.volume_min)
        || !positive(spec.volume_step)
        || !positive(spec.volume_max)
        || spec.volume_max < spec.volume_min
        || !positive(spec.point)
    {
        return Err("invalid_broker_symbol_spec".into());
    }
    Ok(())
}

/// Floor to a broker volume step without silently promoting to the minimum.
pub fn floor_volume(volume: f64, spec: &SymbolSpec) -> f64 {
    if !volume.is_finite()
        || volume <= 0.0
        || !positive(spec.volume_step)
        || !positive(spec.volume_max)
    {
        return 0.0;
    }
    let steps = (volume.min(spec.volume_max) / spec.volume_step + 1e-9).floor();
    let rounded = steps.max(0.0) * spec.volume_step;
    if rounded.is_finite() { rounded } else { 0.0 }
}

/// The minimum may exceed a target budget only when explicitly allowed by
/// the caller. The resulting actual risk must still pass the execution policy.
pub fn size_for_budget(
    spec: &SymbolSpec,
    budget: f64,
    per_lot: f64,
    allow_minimum: bool,
) -> Result<f64, String> {
    validate_spec(spec)?;
    if !positive(budget) || !positive(per_lot) {
        return Err("invalid_risk_budget".into());
    }
    let requested = budget / per_lot;
    let requested_steps = requested.min(spec.volume_max) / spec.volume_step;
    if !requested.is_finite() || !requested_steps.is_finite() {
        return Err("non_finite_volume_calculation".into());
    }
    let rounded = floor_volume(requested, spec);
    if rounded == 0.0 && requested_steps >= 1.0 {
        return Err("non_finite_volume_calculation".into());
    }
    if rounded == 0.0 || rounded < spec.volume_min - quantity_tolerance(spec.volume_min) {
        if allow_minimum {
            Ok(spec.volume_min)
        } else {
            Err("minimum_lot_exceeds_budget".into())
        }
    } else {
        Ok(rounded)
    }
}

pub fn loss_to_stop(spec: &SymbolSpec, entry: f64, stop: f64, volume: f64) -> Result<f64, String> {
    validate_spec(spec)?;
    if !positive(entry) || !positive(stop) || !positive(volume) {
        return Err("invalid_entry_stop_or_volume".into());
    }
    let loss = (entry - stop).abs() / spec.tick_size * spec.tick_value * volume;
    if !loss.is_finite() {
        return Err("non_finite_cash_risk".into());
    }
    Ok(loss)
}

/// Authoritative price-to-stop risk, excluding fees, slippage and financing.
/// A caller's optional estimate cannot reduce this computed amount.
pub fn entry_risk(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
) -> Result<Option<f64>, String> {
    entry_risk_policy(command, snapshot, false)
}

/// An order placed by hand may have no stop: a stop is asked for by the
/// trader's own rules, not by us. A stop-limit order still needs one. Its loss is
/// unknown: reserve account equity, as for existing unprotected positions.
pub(crate) fn entry_risk_policy(
    command: &BrokerCommand,
    snapshot: &AccountSnapshot,
    allow_unprotected: bool,
) -> Result<Option<f64>, String> {
    let (symbol, side, volume, entry, stop, target) = match command {
        BrokerCommand::Market {
            symbol,
            side,
            volume,
            sl,
            tp,
            ..
        } => {
            let q = snapshot.quotes.get(symbol).ok_or("no_quote")?;
            if !positive(q.bid) || !positive(q.ask) || q.ask < q.bid {
                return Err("invalid_quote".into());
            }
            (
                symbol,
                *side,
                *volume,
                if *side == Side::Buy { q.ask } else { q.bid },
                *sl,
                *tp,
            )
        }
        BrokerCommand::Pending {
            symbol,
            kind,
            volume,
            price,
            sl,
            tp,
            stop_limit,
            ..
        } => {
            if !positive(*price) {
                return Err("invalid_pending_price".into());
            }
            let entry = if kind.needs_stop_limit() {
                if !positive(*stop_limit) {
                    return Err("invalid_stop_limit_price".into());
                }
                let sign = kind.side().sign();
                let no_stop = allow_unprotected && *sl == 0.0;
                if !no_stop
                    && (!positive(*sl)
                        || (*price - *sl) * sign <= 0.0
                        || (*stop_limit - *sl) * sign <= 0.0)
                {
                    return Err("protective_stop_required_on_correct_side".into());
                }
                if !tp.is_finite()
                    || *tp < 0.0
                    || (*tp > 0.0
                        && ((*tp - *price) * sign <= 0.0 || (*tp - *stop_limit) * sign <= 0.0))
                {
                    return Err("target_on_wrong_side".into());
                }
                // A trigger is not a fill price. Reserve conservatively for
                // either level, rather than treating an absent limit as zero.
                if kind.side() == Side::Buy {
                    price.max(*stop_limit)
                } else {
                    price.min(*stop_limit)
                }
            } else {
                *price
            };
            (symbol, kind.side(), *volume, entry, *sl, *tp)
        }
        _ => return Ok(None),
    };
    if !positive(snapshot.equity) {
        return Err("invalid_account_equity".into());
    }
    let spec = snapshot
        .specs
        .get(symbol)
        .ok_or("missing_broker_symbol_spec")?;
    validate_spec(spec)?;
    if !positive(volume)
        || volume < spec.volume_min - quantity_tolerance(spec.volume_min)
        || volume > spec.volume_max + quantity_tolerance(spec.volume_max)
    {
        return Err("invalid_broker_volume".into());
    }
    let steps = volume / spec.volume_step;
    if !steps.is_finite() || (steps - steps.round()).abs() > 1e-7 {
        return Err("volume_not_on_broker_step".into());
    }
    if allow_unprotected && stop == 0.0 {
        if !positive(entry)
            || !target.is_finite()
            || target < 0.0
            || (target > 0.0 && (target - entry) * side.sign() <= 0.0)
        {
            return Err("invalid_unprotected_prices".into());
        }
        return Ok(Some(snapshot.equity));
    }
    if !positive(entry) || !positive(stop) || (entry - stop) * side.sign() <= 0.0 {
        return Err("protective_stop_required_on_correct_side".into());
    }
    if !target.is_finite()
        || target < 0.0
        || (target > 0.0 && (target - entry) * side.sign() <= 0.0)
    {
        return Err("target_on_wrong_side".into());
    }
    let minimum = spec.stops_level_points.max(0) as f64 * spec.point;
    if (entry - stop).abs() + 1e-9 < minimum {
        return Err("stop_inside_broker_minimum".into());
    }
    let risk = loss_to_stop(spec, entry, stop, volume)?;
    if !positive(risk) {
        return Err("invalid_cash_risk".into());
    }
    Ok(Some(risk))
}

/// A partial close must leave a valid remainder. An indivisible minimum lot is
/// retained, not converted into an unsolicited full close.
pub fn partial_close_volume(
    volume: f64,
    fraction: f64,
    spec: &SymbolSpec,
) -> Result<Option<f64>, String> {
    validate_spec(spec)?;
    if !positive(volume) || !positive(fraction) || fraction > 1.0 {
        return Err("invalid_partial_close_fraction_or_volume".into());
    }
    if fraction == 1.0 {
        return Ok(Some(volume));
    }
    let close = floor_volume(volume * fraction, spec);
    let remainder = volume - close;
    if !positive(close)
        || !positive(remainder)
        || close < spec.volume_min - quantity_tolerance(spec.volume_min)
        || remainder < spec.volume_min - quantity_tolerance(spec.volume_min)
    {
        return Ok(None);
    }
    let remainder_steps = remainder / spec.volume_step;
    if !remainder_steps.is_finite() || (remainder_steps - remainder_steps.round()).abs() > 1e-7 {
        return Ok(None);
    }
    Ok(Some(close))
}

/// A strategy window must end on the exact closed candle that triggered it.
pub fn closed_window(mut bars: Vec<Bar>, closed: &Bar) -> Vec<Bar> {
    bars.retain(|b| b.time < closed.time);
    bars.sort_by_key(|b| b.time);
    bars.dedup_by_key(|b| b.time);
    bars.push(*closed);
    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{OrderKind, Tick};
    #[test]
    fn finite_inputs_cannot_overflow_volume_steps_or_promote_minimum() {
        let spec = SymbolSpec {
            volume_min: 1e-308,
            volume_step: 1e-308,
            volume_max: 1e308,
            ..SymbolSpec::xauusd()
        };
        assert_eq!(floor_volume(1e308, &spec), 0.0);
        let below_step = SymbolSpec {
            volume_min: 0.001,
            volume_step: 0.01,
            ..SymbolSpec::xauusd()
        };
        assert_eq!(
            size_for_budget(&below_step, 0.005, 1.0, true).unwrap(),
            0.001
        );
        for allow_minimum in [false, true] {
            assert!(size_for_budget(&spec, 1e308, 1.0, allow_minimum).is_err());
            assert!(size_for_budget(&SymbolSpec::xauusd(), 1e308, 1e-308, allow_minimum).is_err());
        }
        assert_eq!(partial_close_volume(1e308, 0.5, &spec).unwrap(), None);
        let mut snap = AccountSnapshot {
            equity: 1e308,
            ..Default::default()
        };
        snap.specs.insert("XAUUSD".into(), spec);
        let cmd = BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 1e308,
            price: 2000.0,
            sl: 1990.0,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        };
        assert_eq!(
            entry_risk(&cmd, &snap).unwrap_err(),
            "volume_not_on_broker_step"
        );
    }
    #[test]
    fn a_stop_limit_order_needs_a_stop_only_when_the_rules_ask_for_one() {
        let mut snap = AccountSnapshot {
            equity: 10_000.0,
            ..Default::default()
        };
        snap.specs.insert("XAUUSD".into(), SymbolSpec::xauusd());
        let order = |sl, tp| BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyStopLimit,
            volume: 0.1,
            price: 2010.0,
            sl,
            tp,
            stop_limit: 2005.0,
            expiry: 0,
            comment: String::new(),
        };
        assert!(entry_risk_policy(&order(0.0, 0.0), &snap, true).is_ok());
        assert_eq!(
            entry_risk_policy(&order(0.0, 0.0), &snap, false).unwrap_err(),
            "protective_stop_required_on_correct_side"
        );
        // A stop that is given must still be on the right side.
        assert!(entry_risk_policy(&order(2007.0, 0.0), &snap, true).is_err());
        assert!(entry_risk_policy(&order(0.0, 2007.0), &snap, true).is_err());
    }
    #[test]
    fn tiny_broker_minimum_never_produces_zero_sized_or_partial_volume() {
        let spec = SymbolSpec {
            volume_min: 1e-308,
            volume_step: 1e-308,
            ..SymbolSpec::xauusd()
        };
        assert_eq!(size_for_budget(&spec, 1e-308, 2.0, true).unwrap(), 1e-308);
        assert_eq!(
            size_for_budget(&spec, 1e-308, 2.0, false).unwrap_err(),
            "minimum_lot_exceeds_budget"
        );
        assert_eq!(partial_close_volume(1e-308, 0.5, &spec).unwrap(), None);
        assert_eq!(
            partial_close_volume(1e-308, 1.0, &spec).unwrap(),
            Some(1e-308)
        );
    }
    #[test]
    fn positive_volumes_below_broker_minimum_are_not_hidden_by_tolerance() {
        let spec = SymbolSpec {
            volume_min: 1e-10,
            volume_step: 1e-11,
            volume_max: 2e-10,
            ..SymbolSpec::xauusd()
        };
        assert_eq!(
            size_for_budget(&spec, 5e-11, 1.0, false).unwrap_err(),
            "minimum_lot_exceeds_budget"
        );
        assert_eq!(size_for_budget(&spec, 5e-11, 1.0, true).unwrap(), 1e-10);
        assert_eq!(partial_close_volume(1e-10, 0.5, &spec).unwrap(), None);
        let mut snap = AccountSnapshot {
            equity: 100.0,
            ..Default::default()
        };
        snap.specs.insert("XAUUSD".into(), spec);
        let command = |volume| BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume,
            price: 2000.0,
            sl: 1990.0,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        };
        assert_eq!(
            entry_risk(&command(5e-11), &snap).unwrap_err(),
            "invalid_broker_volume"
        );
        assert_eq!(
            entry_risk(&command(3e-10), &snap).unwrap_err(),
            "invalid_broker_volume"
        );
    }
    #[test]
    fn normal_lot_bounds_allow_float_rounding_without_admitting_subminimum_lots() {
        let spec = SymbolSpec::xauusd();
        let near_minimum = spec.volume_min - spec.volume_min * f64::EPSILON;
        let near_maximum = spec.volume_max + spec.volume_max * f64::EPSILON;
        assert_eq!(
            size_for_budget(&spec, near_minimum, 1.0, false).unwrap(),
            0.01
        );
        let close = partial_close_volume(0.03, 2.0 / 3.0, &spec)
            .unwrap()
            .unwrap();
        assert!((close - 0.02).abs() <= quantity_tolerance(0.02));
        let mut snap = AccountSnapshot {
            equity: 100.0,
            ..Default::default()
        };
        snap.specs.insert("XAUUSD".into(), spec);
        let command = |volume| BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume,
            price: 2000.0,
            sl: 1990.0,
            tp: 0.0,
            stop_limit: 0.0,
            expiry: 0,
            comment: String::new(),
        };
        assert!(entry_risk(&command(near_minimum), &snap).unwrap().unwrap() > 0.0);
        assert!(entry_risk(&command(near_maximum), &snap).unwrap().unwrap() > 0.0);
        assert_eq!(
            entry_risk(&command(0.009), &snap).unwrap_err(),
            "invalid_broker_volume"
        );
    }
    #[test]
    fn index_cfds_size_by_points_and_their_tenth_lot_steps() {
        for spec in [SymbolSpec::sp500(), SymbolSpec::nas100()] {
            // a 20-point stop on one lot loses 20 USD (0.01 point = 0.01 USD)
            let per_lot = loss_to_stop(&spec, 6_000.0, 5_980.0, 1.0).unwrap();
            assert!((per_lot - 20.0).abs() < 1e-9, "{per_lot}");
            assert!(
                (loss_to_stop(&spec, 6_000.0, 6_020.0, 0.3).unwrap() - 6.0).abs() < 1e-9,
                "a short, 0.3 lots"
            );
            // 50 USD of risk at 20 USD a lot: 2.5 lots, on the 0.1 step
            assert!((size_for_budget(&spec, 50.0, per_lot, false).unwrap() - 2.5).abs() < 1e-9);
            // 3 USD of risk is 0.15 lots: down to the 0.1 step
            assert!((size_for_budget(&spec, 3.0, per_lot, false).unwrap() - 0.1).abs() < 1e-9);
            // under the minimum's risk, only when the minimum is allowed
            assert!(size_for_budget(&spec, 1.0, per_lot, false).is_err());
            assert!((size_for_budget(&spec, 1.0, per_lot, true).unwrap() - 0.1).abs() < 1e-9);
        }
        let ger = SymbolSpec::ger40();
        assert_eq!(
            (ger.volume_min, ger.volume_step, ger.contract_size),
            (0.1, 0.1, 1.0)
        );
        assert!(
            loss_to_stop(&ger, 24_000.0, 23_980.0, 1.0).unwrap() > 20.0,
            "EUR points cost more in USD"
        );
    }

    #[test]
    fn hundred_dollar_gold_account_can_use_minimum_without_changing_stop() {
        let spec = SymbolSpec::xauusd();
        let per_lot = loss_to_stop(&spec, 2000.0, 1990.0, 1.0).unwrap();
        assert!(size_for_budget(&spec, 0.5, per_lot, false).is_err());
        let lots = size_for_budget(&spec, 0.5, per_lot, true).unwrap();
        assert!((lots - 0.01).abs() < 1e-9);
        assert!((per_lot * lots - 10.0).abs() < 1e-9);
    }
    #[test]
    fn zero_nan_and_negative_budgets_never_trade_the_minimum() {
        for budget in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(size_for_budget(&SymbolSpec::xauusd(), budget, 100.0, true).is_err());
        }
    }
    #[test]
    fn fractional_broker_steps_are_not_rounded_to_two_decimals() {
        let spec = SymbolSpec {
            volume_min: 0.001,
            volume_step: 0.001,
            ..SymbolSpec::btcusd()
        };
        assert!((floor_volume(0.0039, &spec) - 0.003).abs() < 1e-12);
        assert!((size_for_budget(&spec, 0.31, 100.0, false).unwrap() - 0.003).abs() < 1e-12);
    }
    #[test]
    fn partial_close_keeps_indivisible_minimum_lots() {
        let spec = SymbolSpec::xauusd();
        assert_eq!(partial_close_volume(0.01, 0.5, &spec).unwrap(), None);
        assert_eq!(partial_close_volume(0.02, 0.5, &spec).unwrap(), Some(0.01));
        assert_eq!(partial_close_volume(0.03, 0.5, &spec).unwrap(), Some(0.01));
        assert!(partial_close_volume(0.02, f64::NAN, &spec).is_err());
    }
    #[test]
    fn closed_window_discards_the_new_forming_bar() {
        let closed = Bar {
            time: 900,
            close: 2000.0,
            ..Default::default()
        };
        let forming = Bar {
            time: 1800,
            close: 1000.0,
            ..Default::default()
        };
        let out = closed_window(
            vec![
                Bar {
                    time: 0,
                    ..Default::default()
                },
                closed,
                forming,
            ],
            &closed,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out.last(), Some(&closed));
    }
    #[test]
    fn actual_cash_risk_uses_ask_and_broker_tick_value() {
        let mut snap = AccountSnapshot {
            equity: 100.0,
            ..Default::default()
        };
        snap.specs.insert("XAUUSD".into(), SymbolSpec::xauusd());
        snap.quotes.insert(
            "XAUUSD".into(),
            Tick {
                symbol: "XAUUSD".into(),
                bid: 2000.0,
                ask: 2000.2,
                ..Default::default()
            },
        );
        let cmd = BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 1990.0,
            tp: 0.0,
            comment: String::new(),
        };
        assert!((entry_risk(&cmd, &snap).unwrap().unwrap() - 10.2).abs() < 1e-8);
        snap.specs.get_mut("XAUUSD").unwrap().tick_value = f64::NAN;
        assert!(entry_risk(&cmd, &snap).is_err());
    }
    #[test]
    fn stop_limit_requires_a_real_limit_and_protection_at_both_prices() {
        let mut snap = AccountSnapshot {
            equity: 100.0,
            ..Default::default()
        };
        snap.specs.insert("XAUUSD".into(), SymbolSpec::xauusd());
        let command = |limit, stop| BrokerCommand::Pending {
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyStopLimit,
            volume: 0.01,
            price: 2005.0,
            sl: stop,
            tp: 2020.0,
            stop_limit: limit,
            expiry: 0,
            comment: String::new(),
        };
        for limit in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(entry_risk(&command(limit, 1990.0), &snap).is_err());
        }
        assert!(entry_risk(&command(2000.0, 2002.0), &snap).is_err());
        assert!(
            (entry_risk(&command(2000.0, 1990.0), &snap)
                .unwrap()
                .unwrap()
                - 15.0)
                .abs()
                < 1e-9
        );
    }
}
