//! The FX majors' contract terms as the demo broker sends them: digits, tick
//! size and value, contract size and the overnight swap (how it is quoted,
//! long, short and the day charged three nights). Read once, read-only, from
//! demo 10000001 by `examples/native_fx_bars.rs` and kept in
//! `fx_broker_terms.json`, so a library test charges the broker's real swap
//! instead of [`default_costs`](super::backtest_costs::default_costs)'s rough one.
//!
//! The swap is a snapshot of the day it was read: brokers change it as
//! policy rates move, so a 30-year test charges today's swap every night.

use super::backtest_costs::{Costs, SwapUnit};
use crate::model::SymbolSpec;
use serde::{Deserialize, Serialize};

const TERMS: &str = include_str!("fx_broker_terms.json");

/// One symbol's terms. Swap as MT5 quotes it: `swap_mode` 1 is points, 2
/// base currency, 3 margin currency, 4 deposit currency, 5 a yearly percent
/// of the current price; `swap_3day` counts from 0 = Sunday, as MT5 does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolTerms {
    pub symbol: String,
    pub digits: u32,
    pub point: f64,
    pub tick_size: f64,
    /// Deposit money (USD) per tick per lot on the day it was read.
    pub tick_value: f64,
    pub contract_size: f64,
    #[serde(default)]
    pub base_currency: String,
    #[serde(default)]
    pub profit_currency: String,
    pub swap_mode: u32,
    pub swap_long: f64,
    pub swap_short: f64,
    pub swap_3day: u32,
    /// The median of the daily median spreads over the last year, in points.
    #[serde(default)]
    pub median_spread_points: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerTerms {
    /// The day the terms were read (YYYY-MM-DD).
    pub fetched: String,
    pub symbols: Vec<SymbolTerms>,
}

/// The terms kept in `fx_broker_terms.json`.
pub fn fx_terms() -> BrokerTerms {
    serde_json::from_str(TERMS).expect("fx_broker_terms.json parses (checked by a test)")
}

/// `symbol`'s terms, if it is one of the FX majors read.
pub fn terms_for(symbol: &str) -> Option<SymbolTerms> {
    fx_terms().symbols.into_iter().find(|t| t.symbol == symbol)
}

/// The ISO codes an FX pair is made of, for telling a pair from any other
/// six-letter name.
const CURRENCIES: &[&str] = &[
    "USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "NZD", "SEK", "NOK", "DKK", "SGD", "HKD",
    "MXN", "ZAR", "TRY", "PLN", "CNH",
];

/// A broker's name without its suffix: `EURUSD.r`, `eurusdm`, `EURUSD-ECN`
/// read as `EURUSD`. Names that are not six-letter pairs keep their letters
/// and digits, uppercased.
pub fn base_name(symbol: &str) -> String {
    let s: String = symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if s.len() > 6 && fx_pair(&s[..6]).is_some() {
        s[..6].to_string()
    } else {
        s
    }
}

/// The base and quote currency of a six-letter FX pair.
pub fn fx_pair(symbol: &str) -> Option<(&str, &str)> {
    if symbol.len() != 6 || !symbol.is_ascii() {
        return None;
    }
    let (b, q) = symbol.split_at(3);
    (b != q && CURRENCIES.contains(&b) && CURRENCIES.contains(&q)).then_some((b, q))
}

/// The research tools' spec for `symbol` at a recent `reference` price,
/// carrying the name given:
/// - the engine's presets for the index CFDs, gold and Bitcoin
///   ([`SymbolSpec::preset`], unchanged);
/// - the demo broker's read terms for the FX majors it holds ([`terms_for`]);
///   their tick value is USD as read on the `fetched` day;
/// - any other FX pair by convention: 100,000 a lot, 5 digits (3 for JPY),
///   lots 0.01 to 100 in 0.01 steps, and a tick value in the pair's quote
///   currency (1 USD a tick when it is quoted in USD; 100 yen for a JPY
///   cross), which [`super::fx_convert`] turns into the account's;
/// - ETHUSD as a one-coin contract quoted in USD, like the BTCUSD preset.
///
/// `None` for anything else: the caller says it cannot price it rather than
/// pretending it is gold.
pub fn spec_for(symbol: &str, reference: f64) -> Option<SymbolSpec> {
    let base = base_name(symbol);
    let mut spec = if let Some(p) = SymbolSpec::preset(&base) {
        SymbolSpec {
            reference_price: reference,
            ..p
        }
    } else if let Some(t) = terms_for(&base) {
        t.spec(reference)
    } else if let Some((_, quote)) = fx_pair(&base) {
        let (digits, point) = if quote == "JPY" {
            (3, 0.001)
        } else {
            (5, 0.00001)
        };
        SymbolSpec {
            reference_price: reference,
            symbol: base.clone(),
            digits,
            point,
            tick_size: point,
            tick_value: point * 100_000.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100_000.0,
            ..Default::default()
        }
    } else if base.starts_with("ETH") {
        SymbolSpec {
            reference_price: reference,
            symbol: base.clone(),
            ..SymbolSpec::btcusd()
        }
    } else {
        return None;
    };
    spec.symbol = symbol.to_string();
    Some(spec)
}

impl SymbolTerms {
    /// A symbol spec from the terms, at a recent `reference` price.
    pub fn spec(&self, reference: f64) -> SymbolSpec {
        SymbolSpec {
            reference_price: reference,
            symbol: self.symbol.clone(),
            digits: self.digits,
            point: self.point,
            tick_size: self.tick_size,
            tick_value: self.tick_value,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: self.contract_size,
            stops_level_points: 0,
            freeze_level_points: 0,
            margin_per_lot: 0.0,
            swap: None,
        }
    }

    /// Money per lot per night for a swap figure, or a percent a night for
    /// the interest modes. `None` for a mode the engine cannot charge.
    fn per_night(&self, v: f64) -> Option<(f64, SwapUnit)> {
        match self.swap_mode {
            0 => Some((0.0, SwapUnit::Money)),
            1 if self.tick_size > 0.0 => Some((
                v * self.tick_value * self.point / self.tick_size,
                SwapUnit::Money,
            )),
            4 => Some((v, SwapUnit::Money)),
            5 => Some((v / 360.0, SwapUnit::Percent)),
            _ => None,
        }
    }

    /// The broker's swap as the backtest charges it: per lot per night, the
    /// triple night on the broker's day (engine weekdays count from Monday),
    /// no commission (the spread is a standard account's).
    pub fn costs(&self) -> Option<Costs> {
        let (long, unit) = self.per_night(self.swap_long)?;
        let (short, _) = self.per_night(self.swap_short)?;
        Some(Costs {
            swap_long: long,
            swap_short: short,
            swap_unit: unit,
            triple_swap_day: Some(((self.swap_3day + 6) % 7) as u8),
            ..Costs::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fx_major_has_terms_the_engine_can_charge() {
        let t = fx_terms();
        assert!(!t.fetched.is_empty());
        for (sym, _) in super::super::library::FX_MAJORS {
            let s = terms_for(sym).unwrap_or_else(|| panic!("{sym}"));
            let c = s
                .costs()
                .unwrap_or_else(|| panic!("{sym}: swap mode {}", s.swap_mode));
            assert!(c.swap_long.is_finite() && c.swap_short.is_finite(), "{sym}");
            assert!(
                c.triple_swap_day.is_some_and(|d| d < 5),
                "{sym}: the triple night falls on a weekday"
            );
            assert!(s.spec(1.0).pip_size() > 0.0, "{sym}");
        }
    }

    #[test]
    fn spec_for_covers_fx_indices_and_crypto_with_their_own_pips() {
        let pip = |s: &str| spec_for(s, 0.0).unwrap_or_else(|| panic!("{s}")).pip_size();
        assert!((pip("EURUSD") - 0.0001).abs() < 1e-12);
        assert!((pip("EURUSD.r") - 0.0001).abs() < 1e-12);
        assert!((pip("USDJPY") - 0.01).abs() < 1e-12);
        assert!((pip("CHFJPY") - 0.01).abs() < 1e-12);
        assert!((pip("EURGBP") - 0.0001).abs() < 1e-12);
        assert!((pip("USDCHF") - 0.0001).abs() < 1e-12);
        for i in ["SP500", "SPX500", "NAS100", "GER40", "BTCUSD"] {
            assert!((pip(i) - 1.0).abs() < 1e-12, "{i}");
        }
        let eur = spec_for("EURUSD", 1.1).unwrap();
        assert_eq!(
            (
                eur.contract_size,
                eur.volume_min,
                eur.volume_step,
                eur.tick_value
            ),
            (100_000.0, 0.01, 0.01, 1.0)
        );
        let chf = spec_for("CHFJPY", 180.0).unwrap();
        assert_eq!((chf.contract_size, chf.digits), (100_000.0, 3));
        assert!(
            (chf.tick_value - 100.0).abs() < 1e-9,
            "yen a tick, converted later"
        );
        let sp = spec_for("SPX500", 6000.0).unwrap();
        assert_eq!(
            (sp.contract_size, sp.volume_min, sp.symbol.as_str()),
            (1.0, 0.1, "SPX500")
        );
        let eth = spec_for("ETHUSD", 3000.0).unwrap();
        assert_eq!((eth.contract_size, eth.tick_value), (1.0, 0.01));
        assert_eq!(spec_for("WHATEVER", 1.0), None);
    }

    #[test]
    fn gold_keeps_its_preset_exactly() {
        assert_eq!(
            spec_for("XAUUSD", 4300.0),
            Some(SymbolSpec {
                reference_price: 4300.0,
                ..SymbolSpec::xauusd()
            })
        );
    }

    #[test]
    fn swap_in_points_becomes_money_per_lot_and_the_triple_day_moves_to_monday_first() {
        let s = SymbolTerms {
            symbol: "USDJPY".into(),
            digits: 3,
            point: 0.001,
            tick_size: 0.001,
            tick_value: 0.64,
            contract_size: 100_000.0,
            base_currency: "USD".into(),
            profit_currency: "JPY".into(),
            swap_mode: 1,
            swap_long: 10.0,
            swap_short: -20.0,
            swap_3day: 3,
            median_spread_points: 0.0,
        };
        let c = s.costs().unwrap();
        assert!((c.swap_long - 6.4).abs() < 1e-9 && (c.swap_short + 12.8).abs() < 1e-9);
        assert_eq!(
            c.triple_swap_day,
            Some(2),
            "MT5's Wednesday (3) is the engine's 2"
        );
        assert!(SymbolTerms { swap_mode: 7, ..s }.costs().is_none());
    }
}
