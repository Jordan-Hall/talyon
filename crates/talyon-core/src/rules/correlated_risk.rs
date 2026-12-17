//! Account-level correlated exposure guard (S7).
//!
//! Limiting positions per symbol alone allows stacking 1% risk on XAUUSD, 1% on
//! XAGUSD, 1% on EURUSD, and 1% on GBPUSD simultaneously — all exposed to the
//! exact same USD shock. This module maps broker-suffixed symbols into canonical
//! correlation groups and enforces `correlated_exposure_cap_pct` across open
//! positions and pending orders.

use crate::model::{AccountSnapshot, Position};

/// Canonical correlation bucket for a broker symbol (strips broker suffixes like `m`, `.cash`, `+`).
pub fn correlated_group(symbol: &str) -> &'static str {
    let clean: String = symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    // Only strip trailing single-letter broker account suffixes (e.g. XAUUSDm, EURUSDc, US30r)
    // when the base symbol is longer than 3 chars so canonical 3-letter codes like XBR survive.
    let s = if clean.len() > 3
        && matches!(clean.as_bytes().last(), Some(b'M' | b'C' | b'R'))
        && !clean.ends_with("XBR")
        && !clean.ends_with("EUR")
        && !clean.ends_with("GER")
    {
        &clean[..clean.len() - 1]
    } else {
        clean.as_str()
    };
    if s.starts_with("XAU")
        || s.starts_with("GOLD")
        || s.starts_with("XAG")
        || s.starts_with("SILVER")
        || s.starts_with("XPT")
        || s.starts_with("XPD")
        || s.starts_with("EURUSD")
        || s.starts_with("GBPUSD")
        || s.starts_with("AUDUSD")
        || s.starts_with("NZDUSD")
    {
        return "usd_inverse_metals_fx";
    }
    if s.starts_with("USDCHF") || s.starts_with("USDCAD") {
        return "usd_direct_fx";
    }
    if s.starts_with("US30")
        || s.starts_with("DJ30")
        || s.starts_with("WS30")
        || s.starts_with("NAS100")
        || s.starts_with("USTEC")
        || s.starts_with("US100")
        || s.starts_with("NDX")
        || s.starts_with("SPX500")
        || s.starts_with("US500")
        || s.starts_with("SP500")
        || s.starts_with("US2000")
        || s.starts_with("RUT")
    {
        return "us_equity_indices";
    }
    if s.starts_with("GER40")
        || s.starts_with("DE40")
        || s.starts_with("DAX")
        || s.starts_with("UK100")
        || s.starts_with("FTSE")
        || s.starts_with("FRA40")
        || s.starts_with("ESTX50")
    {
        return "eu_equity_indices";
    }
    if s.starts_with("BTC")
        || s.starts_with("ETH")
        || s.starts_with("SOL")
        || s.starts_with("XRP")
        || s.starts_with("ADA")
        || s.starts_with("DOGE")
        || s.starts_with("LTC")
        || s.starts_with("AVAX")
        || s.starts_with("BNB")
    {
        return "crypto_majors";
    }
    if s.starts_with("USOIL")
        || s.starts_with("UKOIL")
        || s.starts_with("XTI")
        || s.starts_with("XBR")
        || s.starts_with("WTI")
    {
        return "energy";
    }
    if s.ends_with("JPY") {
        return "jpy_crosses";
    }
    "isolated"
}

/// Risk to stop-loss in account currency for one open position (0 if protected at/past breakeven).
pub fn position_open_risk_cash(pos: &Position, snap: &AccountSnapshot) -> f64 {
    if pos.sl > 0.0 && (pos.price_open - pos.sl) * pos.side.sign() <= 0.0 {
        return 0.0;
    }
    snap.specs
        .get(&pos.symbol)
        .and_then(|spec| {
            crate::execution::loss_to_stop(spec, pos.price_open, pos.sl, pos.volume).ok()
        })
        .unwrap_or_else(|| snap.equity.max(0.0) * 0.01)
}

/// Check whether adding `proposed_risk_cash` on `symbol` keeps correlated bucket exposure
/// within `cap_pct` of `snap.equity`. `cap_pct <= 0.0` disables the correlated group cap.
pub fn check_correlated_exposure(
    snap: &AccountSnapshot,
    symbol: &str,
    proposed_risk_cash: f64,
    cap_pct: f64,
) -> Result<(), String> {
    if cap_pct <= 0.0 || snap.equity <= 0.0 {
        return Ok(());
    }
    let group = correlated_group(symbol);
    let mut existing_cash = 0.0;
    for p in &snap.positions {
        let same_bucket = if group == "isolated" {
            p.symbol.eq_ignore_ascii_case(symbol)
        } else {
            correlated_group(&p.symbol) == group
        };
        if same_bucket {
            existing_cash += position_open_risk_cash(p, snap);
        }
    }
    for o in &snap.orders {
        let same_bucket = if group == "isolated" {
            o.symbol.eq_ignore_ascii_case(symbol)
        } else {
            correlated_group(&o.symbol) == group
        };
        if same_bucket {
            let side = o.kind.side();
            if o.sl > 0.0 && (o.price - o.sl) * side.sign() > 0.0 {
                if let Some(spec) = snap.specs.get(&o.symbol) {
                    if let Ok(loss) = crate::execution::loss_to_stop(spec, o.price, o.sl, o.volume)
                    {
                        existing_cash += loss;
                    }
                }
            }
        }
    }
    let total_pct = ((existing_cash + proposed_risk_cash.max(0.0)) / snap.equity) * 100.0;
    if total_pct > cap_pct + 1e-6 {
        return Err(format!(
            "Correlated exposure cap ({cap_pct:.2}%) exceeded for group '{group}': existing + proposed = {total_pct:.2}% of equity"
        ));
    }
    Ok(())
}

/// Strategy drawdown-scaled risk multiplier: when rolling drawdown exceeds `throttle_r`,
/// scales risk by `mult` (clamped to `[0.1, 1.0]`).
pub fn drawdown_throttled_risk(
    base_risk_pct: f64,
    current_drawdown_r: f64,
    throttle_r: f64,
    throttle_mult: f64,
) -> f64 {
    if throttle_r > 0.0 && current_drawdown_r >= throttle_r {
        let m = if throttle_mult > 0.0 {
            throttle_mult.clamp(0.1, 1.0)
        } else {
            0.5
        };
        base_risk_pct * m
    } else {
        base_risk_pct
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Side, SymbolSpec};
    use std::collections::HashMap;

    #[test]
    fn groups_correlated_symbols_and_blocks_excess_bucket_risk() {
        assert_eq!(correlated_group("XAUUSDm"), "usd_inverse_metals_fx");
        assert_eq!(correlated_group("EURUSD.r"), "usd_inverse_metals_fx");
        assert_eq!(correlated_group("USDCHF"), "usd_direct_fx");
        assert_eq!(correlated_group("USDCADm"), "usd_direct_fx");
        assert_eq!(correlated_group("US30.cash"), "us_equity_indices");
        assert_eq!(correlated_group("NAS100+"), "us_equity_indices");
        assert_eq!(correlated_group("GER40"), "eu_equity_indices");
        assert_eq!(correlated_group("UK100"), "eu_equity_indices");
        assert_eq!(correlated_group("BTCUSD"), "crypto_majors");
        assert_eq!(correlated_group("XRPUSD"), "crypto_majors");
        assert_eq!(correlated_group("XBR"), "energy");
        assert_eq!(correlated_group("XBRUSD"), "energy");
        assert_eq!(correlated_group("GBPJPY"), "jpy_crosses");

        let mut specs = HashMap::new();
        specs.insert(
            "XAUUSD".into(),
            SymbolSpec {
                symbol: "XAUUSD".into(),
                digits: 2,
                point: 0.01,
                tick_size: 0.01,
                tick_value: 1.0,
                contract_size: 100.0,
                volume_min: 0.01,
                volume_max: 100.0,
                volume_step: 0.01,
                ..Default::default()
            },
        );
        let snap = AccountSnapshot {
            equity: 10_000.0,
            balance: 10_000.0,
            specs,
            positions: vec![Position {
                ticket: 1,
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.15, // $10 stop * 100 * 0.15 = $150 = 1.5% risk
                price_open: 2650.0,
                sl: 2640.0,
                tp: 2670.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        // Adding $100 (1.0%) on EURUSD pushes usd_inverse_metals_fx to 2.5% > 2.0% cap
        let refused = check_correlated_exposure(&snap, "EURUSD", 100.0, 2.0);
        assert!(refused.is_err());
        // Adding $100 (1.0%) on US30 (different bucket) passes
        assert!(check_correlated_exposure(&snap, "US30", 100.0, 2.0).is_ok());
    }

    #[test]
    fn drawdown_throttle_halves_risk_past_threshold() {
        assert!((drawdown_throttled_risk(1.0, 1.5, 3.0, 0.5) - 1.0).abs() < 1e-9);
        assert!((drawdown_throttled_risk(1.0, 3.2, 3.0, 0.5) - 0.5).abs() < 1e-9);
    }
}
