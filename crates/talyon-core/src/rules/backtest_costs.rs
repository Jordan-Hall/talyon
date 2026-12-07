//! What a backtest charges beyond the spread: commission per lot per side
//! and the overnight swap, per market. The symbol spec carries neither (MT5
//! sends them in fields this engine does not read), so the defaults live in
//! [`default_costs`], in one place, and a backtest request can replace them.

use crate::model::SymbolSpec;
use serde::{Deserialize, Serialize};

/// How a swap figure is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwapUnit {
    /// Account money per lot per night (USD on the brokers this runs on).
    #[default]
    Money,
    /// Percent of the position's value per night (crypto and indices).
    Percent,
}

/// A market's trading costs. Negative swap is a charge, positive a credit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Costs {
    /// Commission in account money per lot, charged on the way in and again
    /// on the way out.
    pub commission_per_lot_side: f64,
    /// Swap per lot per night held long, and short.
    pub swap_long: f64,
    pub swap_short: f64,
    pub swap_unit: SwapUnit,
    /// The weekday (0 Monday .. 6 Sunday) whose rollover charges three
    /// nights, covering the weekend. `None` when no night is tripled.
    pub triple_swap_day: Option<u8>,
    /// True when the market trades and charges swap every night, weekends
    /// included (Bitcoin). Otherwise only the rollovers at the end of Monday
    /// to Friday are charged.
    pub weekend_swap: bool,
}
impl Default for Costs {
    fn default() -> Self {
        Self {
            commission_per_lot_side: 0.0,
            swap_long: 0.0,
            swap_short: 0.0,
            swap_unit: SwapUnit::Money,
            triple_swap_day: Some(2),
            weekend_swap: false,
        }
    }
}

/// The per-market defaults. These are rough figures for a standard account,
/// not any broker's live terms; a request can replace them. Commission is 0
/// because the assumed spreads (`strategy::assumed_spread`) are standard
/// account spreads, which carry the broker's fee; a raw-spread account pays
/// commission instead and should set it here.
///
/// - Gold: long -45, short +15 money per lot per night; three nights on Wednesday.
/// - Bitcoin: -0.055% of the position's value per night either way, every
///   night including weekends, none tripled.
/// - FX majors: long -6, short -2 money per lot per night; Wednesday triple.
/// - Indices: -0.02% of value per night either way; Friday triple.
/// - Anything else: -5 either way; Wednesday triple.
pub fn default_costs(spec: &SymbolSpec) -> Costs {
    let s: String = spec
        .symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if s.starts_with("XAU") || s.starts_with("GOLD") {
        return Costs {
            swap_long: -45.0,
            swap_short: 15.0,
            ..Costs::default()
        };
    }
    if s.starts_with("BTC") || s.starts_with("XBT") || s.starts_with("BITCOIN") {
        return Costs {
            swap_long: -0.055,
            swap_short: -0.055,
            swap_unit: SwapUnit::Percent,
            triple_swap_day: None,
            weekend_swap: true,
            ..Costs::default()
        };
    }
    if crate::model::is_index(&spec.symbol) {
        return Costs {
            swap_long: -0.02,
            swap_short: -0.02,
            swap_unit: SwapUnit::Percent,
            triple_swap_day: Some(4),
            ..Costs::default()
        };
    }
    const MAJORS: [&str; 7] = [
        "EURUSD", "GBPUSD", "USDJPY", "USDCHF", "AUDUSD", "NZDUSD", "USDCAD",
    ];
    if MAJORS.iter().any(|m| s.starts_with(m)) {
        return Costs {
            swap_long: -6.0,
            swap_short: -2.0,
            ..Costs::default()
        };
    }
    Costs {
        swap_long: -5.0,
        swap_short: -5.0,
        ..Costs::default()
    }
}

/// Typical raw/ECN round-trip broker commission per lot per side in USD.
/// FX majors and precious metals carry $3.50/lot/side ($7 round-trip); indices
/// and crypto are spread-priced by default ($0).
pub fn ecn_commission_per_lot_side(spec: &SymbolSpec) -> f64 {
    let s: String = spec
        .symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if s.starts_with("BTC")
        || s.starts_with("ETH")
        || s.starts_with("SOL")
        || s.starts_with("XRP")
        || crate::model::is_index(&spec.symbol)
    {
        0.0
    } else {
        3.50
    }
}

/// Default market costs plus the standard raw/ECN broker commission per lot per side.
pub fn default_costs_with_commission(spec: &SymbolSpec) -> Costs {
    let mut c = default_costs(spec);
    c.commission_per_lot_side = ecn_commission_per_lot_side(spec);
    c
}

/// DST-aware broker server offset (B7): when `fallback_offset` is an EET/EEST
/// MT5 server (+2h or +3h), returns the true UTC offset at `utc_seconds` so
/// multi-year backtests don't drift an hour across summer/winter transitions.
pub fn dst_server_offset(utc_seconds: i64, fallback_offset: i64) -> i64 {
    if fallback_offset == 7200 || fallback_offset == 10800 {
        talyon_pine::broker::dst_broker_offset_utc(utc_seconds)
    } else {
        fallback_offset
    }
}

/// The swap nights charged for holding from `from` to `to` (UTC seconds):
/// each server-day rollover in between counts, weighted. A market closed at
/// weekends charges the rollovers that end Monday to Friday, three on the
/// triple day; a weekend market charges every rollover.
pub fn swap_nights(costs: &Costs, from: i64, to: i64, server_offset: i64) -> f64 {
    if to <= from {
        return 0.0;
    }
    let first = (from + dst_server_offset(from, server_offset)).div_euclid(86_400);
    let last = (to + dst_server_offset(to, server_offset)).div_euclid(86_400);
    let mut nights = 0.0;
    // Each `day` is a server day that ended while the trade was open.
    for day in first..last {
        let weekday = (day + 3).rem_euclid(7) as u8; // 1 Jan 1970 was a Thursday
        if !costs.weekend_swap && weekday >= 5 {
            continue;
        }
        nights += if costs.triple_swap_day == Some(weekday) {
            3.0
        } else {
            1.0
        };
    }
    nights
}

/// Money one lot gains or loses per price unit (the value of a full price
/// move), from the tick value. Zero when the spec cannot say.
pub fn money_per_price(spec: &SymbolSpec) -> f64 {
    if spec.tick_size > 0.0 && spec.tick_value > 0.0 {
        spec.tick_value / spec.tick_size
    } else {
        0.0
    }
}

/// One lot's swap for one night in money, long or short, at `price`.
pub fn swap_per_lot_night(costs: &Costs, spec: &SymbolSpec, buy: bool, price: f64) -> f64 {
    let rate = if buy {
        costs.swap_long
    } else {
        costs.swap_short
    };
    match costs.swap_unit {
        SwapUnit::Money => rate,
        SwapUnit::Percent => rate / 100.0 * price.abs() * money_per_price(spec),
    }
}

/// A money amount per lot as R: per lot over the money one lot loses from
/// entry to the planned stop (`risk` in price). Lots cancel out.
pub fn per_lot_to_r(money_per_lot: f64, spec: &SymbolSpec, risk: f64) -> f64 {
    let at_risk = risk * money_per_price(spec);
    if at_risk > 0.0 {
        money_per_lot / at_risk
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 January 2026, a Thursday, as days since 1970.
    const JAN_1_2026: i64 = 20_454;
    fn at(day_of_2026: i64, hour: i64) -> i64 {
        (JAN_1_2026 + day_of_2026) * 86_400 + hour * 3600
    }
    fn gold() -> SymbolSpec {
        SymbolSpec {
            symbol: "XAUUSD".into(),
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100.0,
            ..Default::default()
        }
    }

    #[test]
    fn a_wednesday_night_is_three_nights_and_a_weekend_is_one() {
        let c = default_costs(&gold());
        // Tue 13 Jan 20:00 to Thu 15 Jan 08:00: Tuesday's rollover, then Wednesday's x3.
        assert_eq!(swap_nights(&c, at(12, 20), at(14, 8), 0), 4.0);
        // Fri 16 Jan 20:00 to Mon 19 Jan 08:00: only Friday's rollover.
        assert_eq!(swap_nights(&c, at(15, 20), at(18, 8), 0), 1.0);
        // inside one day: none
        assert_eq!(swap_nights(&c, at(12, 1), at(12, 23), 0), 0.0);
        // the server's day: 22:30 UTC Tuesday is already Wednesday at UTC+2,
        // so a hold to 23:30 UTC crosses no rollover there
        assert_eq!(
            swap_nights(&c, at(12, 22) + 1800, at(12, 23) + 1800, 7200),
            0.0
        );
        assert_eq!(
            swap_nights(&c, at(12, 22) + 1800, at(12, 23) + 1800, 0),
            0.0
        );
        assert_eq!(swap_nights(&c, at(12, 21), at(12, 23), 7200), 1.0);
    }

    #[test]
    fn bitcoin_charges_every_night_and_none_triple() {
        let btc = SymbolSpec {
            symbol: "BTCUSD".into(),
            tick_size: 0.01,
            tick_value: 0.01,
            ..gold()
        };
        let c = default_costs(&btc);
        assert_eq!(swap_nights(&c, at(15, 20), at(18, 8), 0), 3.0);
        // 0.055% of a 1-lot (1 BTC) position at 100,000 is 55 a night
        assert!((swap_per_lot_night(&c, &btc, true, 100_000.0) + 55.0).abs() < 1e-6);
    }

    #[test]
    fn costs_in_r_use_the_planned_risk() {
        let g = gold();
        // a 5.00 stop on one gold lot risks 500: a -45 night is -0.09 R
        assert!((per_lot_to_r(-45.0, &g, 5.0) + 0.09).abs() < 1e-12);
        assert_eq!(per_lot_to_r(-45.0, &g, 0.0), 0.0);
    }

    #[test]
    fn dst_server_offset_tracks_summer_and_winter_eet_rollover() {
        let c = default_costs(&gold());
        // Summer (July 2026): EEST is UTC+3 -> rollover at 21:00 UTC.
        // 20:30 UTC to 21:30 UTC on Tuesday 7 Jul 2026 crosses rollover in summer (UTC+3), not in winter (UTC+2).
        let july_tue_2030 = (JAN_1_2026 + 187) * 86_400 + 20 * 3600 + 1800;
        let july_tue_2130 = july_tue_2030 + 3600;
        assert_eq!(swap_nights(&c, july_tue_2030, july_tue_2130, 7200), 1.0);
        // Winter (Jan 2026): EET is UTC+2 -> rollover at 22:00 UTC.
        // 20:30 UTC to 21:30 UTC does NOT cross winter rollover.
        let jan_tue_2030 = (JAN_1_2026 + 12) * 86_400 + 20 * 3600 + 1800;
        let jan_tue_2130 = jan_tue_2030 + 3600;
        assert_eq!(swap_nights(&c, jan_tue_2030, jan_tue_2130, 10800), 0.0);
    }
}
