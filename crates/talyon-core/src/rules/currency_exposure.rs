//! Net currency exposure cap. Each position is split into the two things it
//! is long and short: a buy of EURUSD is long EUR and short USD; a buy of
//! XAUUSD long XAU and short USD; a buy of SP500 long SP500 and short USD.
//! Each leg carries the position's risk to its stop in the account currency,
//! so long EURUSD plus long GBPUSD adds up to a double short USD. A new
//! entry is refused when it would push any currency's net exposure past
//! `cap_pct` of equity (and further from zero than it already is).
//! `cap_pct <= 0` turns the cap off, the default.

use crate::model::{AccountSnapshot, Side};
use std::collections::BTreeMap;

/// The two legs of a market: (what a buy is long, what it is short).
/// `None` when the name says neither.
pub fn legs(symbol: &str) -> Option<(String, String)> {
    let base = super::broker_terms::base_name(symbol);
    if let Some((b, q)) = super::broker_terms::fx_pair(&base) {
        return Some((b.into(), q.into()));
    }
    let quote = super::fx_convert::quote_currency(symbol)?;
    let asset = match crate::model::index_symbol(&base) {
        Some(canonical) => canonical.to_string(),
        None => base
            .strip_suffix(quote.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or(base.clone()),
    };
    (asset != quote).then_some((asset, quote))
}

/// Net exposure per currency in account money: + long, - short.
pub fn net_exposure(items: &[(String, Side, f64)]) -> BTreeMap<String, f64> {
    let mut net = BTreeMap::new();
    for (symbol, side, risk) in items {
        let Some((long, short)) = legs(symbol) else {
            continue;
        };
        let r = side.sign() * risk.max(0.0);
        *net.entry(long).or_insert(0.0) += r;
        *net.entry(short).or_insert(0.0) -= r;
    }
    net
}

/// The open positions and pending orders of `snap` as (symbol, side, risk cash).
pub fn book(snap: &AccountSnapshot) -> Vec<(String, Side, f64)> {
    let mut out: Vec<(String, Side, f64)> = snap
        .positions
        .iter()
        .map(|p| {
            (
                p.symbol.clone(),
                p.side,
                super::correlated_risk::position_open_risk_cash(p, snap),
            )
        })
        .collect();
    for o in &snap.orders {
        let side = o.kind.side();
        let risk = if o.sl > 0.0 && (o.price - o.sl) * side.sign() > 0.0 {
            snap.specs
                .get(&o.symbol)
                .and_then(|s| crate::execution::loss_to_stop(s, o.price, o.sl, o.volume).ok())
                .unwrap_or(0.0)
        } else {
            0.0
        };
        out.push((o.symbol.clone(), side, risk));
    }
    out
}

/// Refuses `proposed` (symbol, side, risk) when a currency it touches would
/// end beyond `cap_pct` of `equity` and further out than before.
pub fn check(
    existing: &[(String, Side, f64)],
    proposed: (&str, Side, f64),
    equity: f64,
    cap_pct: f64,
) -> Result<(), String> {
    if cap_pct <= 0.0 || equity <= 0.0 {
        return Ok(());
    }
    let Some((long, short)) = legs(proposed.0) else {
        return Ok(());
    };
    let before = net_exposure(existing);
    let mut all = existing.to_vec();
    all.push((proposed.0.to_string(), proposed.1, proposed.2));
    let after = net_exposure(&all);
    let limit = equity * cap_pct / 100.0;
    for ccy in [long, short] {
        let a = after.get(&ccy).copied().unwrap_or(0.0);
        let b = before.get(&ccy).copied().unwrap_or(0.0);
        if a.abs() > limit + 1e-6 && a.abs() > b.abs() + 1e-9 {
            return Err(format!(
                "Currency exposure cap ({cap_pct:.2}%) exceeded for {ccy}: net {} {:.2}% of equity",
                if a > 0.0 { "long" } else { "short" },
                a.abs() / equity * 100.0
            ));
        }
    }
    Ok(())
}

/// [`check`] against an account snapshot's positions and orders.
pub fn check_snapshot(
    snap: &AccountSnapshot,
    symbol: &str,
    side: Side,
    risk: f64,
    cap_pct: f64,
) -> Result<(), String> {
    if cap_pct <= 0.0 {
        return Ok(());
    }
    check(&book(snap), (symbol, side, risk), snap.equity, cap_pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_markets_into_their_two_legs() {
        assert_eq!(legs("EURUSD.r"), Some(("EUR".into(), "USD".into())));
        assert_eq!(legs("usdjpym"), Some(("USD".into(), "JPY".into())));
        assert_eq!(legs("XAUUSD"), Some(("XAU".into(), "USD".into())));
        assert_eq!(legs("BTCUSD"), Some(("BTC".into(), "USD".into())));
        assert_eq!(legs("US500"), Some(("SP500".into(), "USD".into())));
        assert_eq!(legs("GER40"), Some(("GER40".into(), "EUR".into())));
    }

    #[test]
    fn long_eurusd_and_long_gbpusd_is_a_double_short_usd() {
        let book = vec![("EURUSD".to_string(), Side::Buy, 100.0)];
        // Cap 1.5% of 10,000 = 150: a second 100 short USD makes 200.
        let refused = check(&book, ("GBPUSD", Side::Buy, 100.0), 10_000.0, 1.5);
        assert!(refused.unwrap_err().contains("USD"));
        // Selling USDJPY is also short USD.
        assert!(check(&book, ("USDJPY", Side::Sell, 100.0), 10_000.0, 1.5).is_err());
        // Buying USDJPY offsets the short USD: allowed.
        assert!(check(&book, ("USDJPY", Side::Buy, 100.0), 10_000.0, 1.5).is_ok());
        // Off by default.
        assert!(check(&book, ("GBPUSD", Side::Buy, 100.0), 10_000.0, 0.0).is_ok());
        let net = net_exposure(&[
            ("EURUSD".into(), Side::Buy, 100.0),
            ("GBPUSD".into(), Side::Buy, 50.0),
        ]);
        assert_eq!(net["USD"], -150.0);
        assert_eq!(net["EUR"], 100.0);
    }
}
