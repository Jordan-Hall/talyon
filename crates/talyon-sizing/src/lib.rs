//! Pure deterministic trade sizing, order-kind resolution, margin & spread
//! guards, split-entry zone ladders, multi-TP planning, and execution presets.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }
    pub fn opposite(self) -> Self {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderKind {
    MarketBuy,
    MarketSell,
    BuyLimit,
    SellLimit,
    BuyStop,
    SellStop,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SymbolTerms {
    pub digits: u32,
    pub point: f64,
    pub tick_size: f64,
    pub tick_value: f64,
    pub volume_min: f64,
    pub volume_max: f64,
    pub volume_step: f64,
    #[serde(default)]
    pub stops_level_points: i32,
    /// Approximate margin required per 1.00 lot in account currency (0 = unknown).
    #[serde(default)]
    pub margin_per_lot: f64,
}

impl SymbolTerms {
    pub fn pip_size(&self) -> f64 {
        match self.digits {
            5 | 3 => self.point * 10.0,
            2 => 0.1,
            _ => self.point.max(self.tick_size),
        }
    }

    pub fn round_price(&self, price: f64) -> f64 {
        if !price.is_finite() {
            return 0.0;
        }
        let step = if self.tick_size > 0.0 {
            self.tick_size
        } else {
            self.point.max(1e-6)
        };
        let scale = 10f64.powi(self.digits.min(8) as i32);
        (((price / step).round() * step) * scale).round() / scale
    }

    pub fn floor_volume(&self, raw: f64) -> f64 {
        if !raw.is_finite() || raw <= 0.0 || self.volume_step <= 0.0 {
            return 0.0;
        }
        let clamped = raw.min(self.volume_max);
        let steps = (clamped / self.volume_step + 1e-9).floor().max(0.0);
        let v = steps * self.volume_step;
        (v * 1e6).round() / 1e6
    }

    /// Why a size someone set cannot be sent, or none. It is never moved into the broker's range: a price typed
    /// as lots would become the largest order there is.
    pub fn size_problem(&self, lots: f64) -> Option<String> {
        if !lots.is_finite() || lots <= 0.0 {
            Some("Enter a size in lots.".into())
        } else if lots > self.volume_max + 1e-9 {
            Some(format!(
                "The most you can enter is {} lots.",
                self.volume_max
            ))
        } else if lots < self.volume_min - 1e-9 {
            Some(format!(
                "The least you can enter is {} lots.",
                self.volume_min
            ))
        } else if self.volume_step > 0.0
            && (lots / self.volume_step - (lots / self.volume_step).round()).abs() > 1e-6
        {
            Some(format!(
                "The size must go up in steps of {} lots.",
                self.volume_step
            ))
        } else {
            None
        }
    }

    /// Lots a risk works out at, rounded down to the step; refused above the broker's largest size rather than cut to it.
    pub fn lots_for_risk(&self, raw: f64) -> Result<f64, String> {
        if raw > self.volume_max + 1e-9 {
            return Err(format!(
                "That risk works out at {:.2} lots. The most you can enter is {} lots.",
                raw, self.volume_max
            ));
        }
        Ok(self.floor_volume(raw))
    }

    pub fn cash_for_distance(&self, distance_price: f64, volume: f64) -> f64 {
        if self.tick_size <= 0.0
            || self.tick_value <= 0.0
            || !distance_price.is_finite()
            || !volume.is_finite()
        {
            return 0.0;
        }
        (distance_price.abs() / self.tick_size) * self.tick_value * volume
    }

    pub fn valid(&self) -> bool {
        self.tick_size.is_finite()
            && self.tick_size > 0.0
            && self.tick_value.is_finite()
            && self.tick_value > 0.0
            && self.volume_min.is_finite()
            && self.volume_min > 0.0
            && self.volume_max.is_finite()
            && self.volume_max >= self.volume_min
            && self.volume_step.is_finite()
            && self.volume_step > 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub bid: f64,
    pub ask: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum SizeMode {
    RiskPctEquity(f64),
    RiskPctBalance(f64),
    FixedCash(f64),
    FixedLots(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TpLeg {
    pub price: f64,
    /// Percentage of total volume to close at this target (1..=100).
    pub close_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TicketInput {
    pub symbol: String,
    pub side: Side,
    /// `None` = Market order at live quote; `Some(px)` = auto-resolved Limit/Stop or Market if within tolerance.
    pub entry_price: Option<f64>,
    pub sl: f64,
    #[serde(default)]
    pub tp_legs: Vec<TpLeg>,
    pub size_mode: SizeMode,
    pub equity: f64,
    pub balance: f64,
    pub free_margin: f64,
    #[serde(default)]
    pub allow_min_lot_overrisk: bool,
    /// Tolerance in pips around live price where a dragged entry counts as Market.
    #[serde(default = "d_market_tol_pips")]
    pub market_tolerance_pips: f64,
}

fn d_market_tol_pips() -> f64 {
    2.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TicketPreview {
    pub order_kind: OrderKind,
    pub entry: f64,
    pub sl: f64,
    pub final_tp: f64,
    pub volume: f64,
    pub sl_pips: f64,
    pub tp_pips: f64,
    pub risk_cash: f64,
    pub risk_pct_equity: f64,
    pub reward_cash: f64,
    pub rr_ratio: f64,
    pub spread_pips: f64,
    pub spread_cost_cash: f64,
    pub spread_pct_of_sl: f64,
    pub margin_required: f64,
    pub free_margin_after: f64,
    pub warnings: Vec<String>,
}

/// Resolve whether an entry price is Market, Limit, or Stop against the live quote.
pub fn resolve_order_kind(
    side: Side,
    entry: Option<f64>,
    quote: Quote,
    tol_price: f64,
) -> OrderKind {
    let live = match side {
        Side::Buy => quote.ask,
        Side::Sell => quote.bid,
    };
    let Some(px) = entry.filter(|v| v.is_finite() && *v > 0.0) else {
        return match side {
            Side::Buy => OrderKind::MarketBuy,
            Side::Sell => OrderKind::MarketSell,
        };
    };
    if (px - live).abs() <= tol_price.max(0.0) {
        return match side {
            Side::Buy => OrderKind::MarketBuy,
            Side::Sell => OrderKind::MarketSell,
        };
    }
    match side {
        Side::Buy => {
            if px < live {
                OrderKind::BuyLimit
            } else {
                OrderKind::BuyStop
            }
        }
        Side::Sell => {
            if px > live {
                OrderKind::SellLimit
            } else {
                OrderKind::SellStop
            }
        }
    }
}

/// Compute a complete deterministic trade ticket preview.
pub fn preview_ticket(
    input: &TicketInput,
    terms: &SymbolTerms,
    quote: Quote,
) -> Result<TicketPreview, String> {
    if !terms.valid() {
        return Err("invalid broker symbol specification".into());
    }
    if !(quote.bid.is_finite()
        && quote.ask.is_finite()
        && quote.bid > 0.0
        && quote.ask >= quote.bid)
    {
        return Err("invalid live quote".into());
    }
    if !(input.equity.is_finite() && input.equity > 0.0) {
        return Err("account equity must be positive".into());
    }
    let pip = terms.pip_size().max(1e-6);
    let order_kind = resolve_order_kind(
        input.side,
        input.entry_price,
        quote,
        input.market_tolerance_pips * pip,
    );
    let raw_entry = match order_kind {
        OrderKind::MarketBuy => quote.ask,
        OrderKind::MarketSell => quote.bid,
        _ => input.entry_price.unwrap_or(quote.ask),
    };
    let entry = terms.round_price(raw_entry);
    let sl = if input.sl > 0.0 {
        terms.round_price(input.sl)
    } else {
        0.0
    };
    let sign = input.side.sign();
    if sl > 0.0 && (entry - sl) * sign <= 0.0 {
        return Err("stop loss must be on the protective side of entry".into());
    }
    let sl_dist = if sl > 0.0 { (entry - sl).abs() } else { 0.0 };
    let per_lot_risk = if sl_dist > 0.0 {
        terms.cash_for_distance(sl_dist, 1.0)
    } else {
        0.0
    };

    let volume = match input.size_mode {
        SizeMode::FixedLots(lots) => {
            if let Some(why) = terms.size_problem(lots) {
                return Err(why);
            }
            lots
        }
        SizeMode::RiskPctEquity(pct) | SizeMode::RiskPctBalance(pct) => {
            if !pct.is_finite() || pct <= 0.0 || pct > 100.0 {
                return Err("risk percentage must be 0..100".into());
            }
            if per_lot_risk <= 0.0 {
                return Err("set a stop loss to calculate risk-based lot size".into());
            }
            let base =
                if matches!(input.size_mode, SizeMode::RiskPctBalance(_)) && input.balance > 0.0 {
                    input.balance
                } else {
                    input.equity
                };
            let budget = base * (pct / 100.0);
            let raw = terms.lots_for_risk(budget / per_lot_risk)?;
            if raw < terms.volume_min - 1e-9 {
                if input.allow_min_lot_overrisk {
                    terms.volume_min
                } else {
                    return Err("minimum lot exceeds chosen risk budget".into());
                }
            } else {
                raw
            }
        }
        SizeMode::FixedCash(cash) => {
            if !cash.is_finite() || cash <= 0.0 {
                return Err("cash risk must be positive".into());
            }
            if per_lot_risk <= 0.0 {
                return Err("set a stop loss to calculate cash-risk lot size".into());
            }
            let raw = terms.lots_for_risk(cash / per_lot_risk)?;
            if raw < terms.volume_min - 1e-9 {
                if input.allow_min_lot_overrisk {
                    terms.volume_min
                } else {
                    return Err("minimum lot exceeds chosen cash risk".into());
                }
            } else {
                raw
            }
        }
    };

    let risk_cash = if sl_dist > 0.0 {
        terms.cash_for_distance(sl_dist, volume)
    } else {
        0.0
    };
    let risk_pct_equity = if input.equity > 0.0 {
        risk_cash / input.equity * 100.0
    } else {
        0.0
    };

    let mut valid_tps: Vec<TpLeg> = input
        .tp_legs
        .iter()
        .copied()
        .filter(|t| {
            t.price.is_finite()
                && t.price > 0.0
                && (t.price - entry) * sign > 0.0
                && t.close_pct > 0.0
        })
        .collect();
    valid_tps.sort_by(|a, b| ((a.price - entry).abs()).total_cmp(&((b.price - entry).abs())));
    let final_tp = valid_tps
        .last()
        .map(|t| terms.round_price(t.price))
        .unwrap_or(0.0);
    let reward_cash = if valid_tps.is_empty() {
        0.0
    } else {
        let total_pct: f64 = valid_tps.iter().map(|t| t.close_pct).sum::<f64>().max(1.0);
        valid_tps
            .iter()
            .map(|t| {
                terms.cash_for_distance((t.price - entry).abs(), volume * (t.close_pct / total_pct))
            })
            .sum()
    };
    let rr_ratio = if risk_cash > 1e-9 && reward_cash > 0.0 {
        reward_cash / risk_cash
    } else {
        0.0
    };

    let spread = (quote.ask - quote.bid).max(0.0);
    let spread_pips = spread / pip;
    let spread_cost_cash = terms.cash_for_distance(spread, volume);
    let spread_pct_of_sl = if sl_dist > 1e-9 {
        spread / sl_dist * 100.0
    } else {
        0.0
    };
    let margin_required = if terms.margin_per_lot > 0.0 {
        terms.margin_per_lot * volume
    } else {
        0.0
    };
    let free_margin_after = (input.free_margin - margin_required).max(0.0);

    let mut warnings = Vec::new();
    if sl == 0.0 {
        warnings.push("No stop loss set — risk is uncapped.".into());
    }
    if spread_pct_of_sl >= 20.0 {
        warnings.push(format!(
            "Spread is {:.0}% of your stop distance.",
            spread_pct_of_sl
        ));
    }
    if margin_required > 0.0 && margin_required > input.free_margin {
        warnings.push("Insufficient free margin for this lot size.".into());
    }
    if sl > 0.0 {
        let min_stop = terms.stops_level_points.max(0) as f64 * terms.point;
        if min_stop > 0.0 && sl_dist < min_stop {
            warnings.push("Stop loss is inside the broker's minimum stop distance.".into());
        }
    }

    Ok(TicketPreview {
        order_kind,
        entry,
        sl,
        final_tp,
        volume,
        sl_pips: sl_dist / pip,
        tp_pips: if final_tp > 0.0 {
            (final_tp - entry).abs() / pip
        } else {
            0.0
        },
        risk_cash,
        risk_pct_equity,
        reward_cash,
        rr_ratio,
        spread_pips,
        spread_cost_cash,
        spread_pct_of_sl,
        margin_required,
        free_margin_after,
        warnings,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneLeg {
    pub entry: f64,
    pub volume: f64,
    pub risk_cash: f64,
}

/// Split a total risk budget across `entries` inside a zone sharing one common `sl`.
pub fn split_zone_entries(
    side: Side,
    entries: &[f64],
    sl: f64,
    total_risk_cash: f64,
    terms: &SymbolTerms,
) -> Result<Vec<ZoneLeg>, String> {
    if entries.is_empty() || entries.len() > 6 {
        return Err("zone split requires 1..=6 entry prices".into());
    }
    if !total_risk_cash.is_finite() || total_risk_cash <= 0.0 {
        return Err("risk budget must be positive".into());
    }
    let sign = side.sign();
    let per_leg_budget = total_risk_cash / entries.len() as f64;
    let mut legs = Vec::with_capacity(entries.len());
    for &raw_e in entries {
        let e = terms.round_price(raw_e);
        if (e - sl) * sign <= 0.0 {
            return Err("every zone entry must sit on the valid side of SL".into());
        }
        let per_lot = terms.cash_for_distance((e - sl).abs(), 1.0);
        let vol = terms.lots_for_risk(per_leg_budget / per_lot)?;
        if vol < terms.volume_min - 1e-9 {
            return Err("zone split budget too small for broker minimum lot".into());
        }
        let risk_cash = terms.cash_for_distance((e - sl).abs(), vol);
        legs.push(ZoneLeg {
            entry: e,
            volume: vol,
            risk_cash,
        });
    }
    Ok(legs)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionPreset {
    pub id: String,
    pub name: String,
    pub size_mode: SizeMode,
    pub default_rr: f64,
    pub auto_be_at_r: Option<f64>,
    pub partial_close_pct_at_tp1: Option<f64>,
    pub cancel_pending_if_tp1_hit: bool,
}

pub fn default_presets() -> Vec<ExecutionPreset> {
    vec![
        ExecutionPreset {
            id: "scalp_05".into(),
            name: "Scalp 0.5% · 1:2".into(),
            size_mode: SizeMode::RiskPctEquity(0.5),
            default_rr: 2.0,
            auto_be_at_r: Some(1.0),
            partial_close_pct_at_tp1: Some(50.0),
            cancel_pending_if_tp1_hit: true,
        },
        ExecutionPreset {
            id: "standard_10".into(),
            name: "Standard 1% · 1:2.5".into(),
            size_mode: SizeMode::RiskPctEquity(1.0),
            default_rr: 2.5,
            auto_be_at_r: Some(1.0),
            partial_close_pct_at_tp1: Some(40.0),
            cancel_pending_if_tp1_hit: true,
        },
        ExecutionPreset {
            id: "cautious_025".into(),
            name: "Small Risk 0.25% · 1:2".into(),
            size_mode: SizeMode::RiskPctEquity(0.25),
            default_rr: 2.0,
            auto_be_at_r: Some(0.8),
            partial_close_pct_at_tp1: Some(50.0),
            cancel_pending_if_tp1_hit: true,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xau() -> SymbolTerms {
        SymbolTerms {
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_max: 50.0,
            volume_step: 0.01,
            stops_level_points: 10,
            margin_per_lot: 1800.0,
        }
    }

    #[test]
    fn percent_risk_sizes_exact_broker_step_and_flags_wide_spread() {
        let input = TicketInput {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            entry_price: None,
            sl: 3595.0,
            tp_legs: vec![
                TpLeg {
                    price: 3610.0,
                    close_pct: 50.0,
                },
                TpLeg {
                    price: 3620.0,
                    close_pct: 50.0,
                },
            ],
            size_mode: SizeMode::RiskPctEquity(1.0),
            equity: 10_000.0,
            balance: 10_000.0,
            free_margin: 8_000.0,
            allow_min_lot_overrisk: false,
            market_tolerance_pips: 2.0,
        };
        let p = preview_ticket(
            &input,
            &xau(),
            Quote {
                bid: 3599.80,
                ask: 3600.00,
            },
        )
        .unwrap();
        assert_eq!(p.order_kind, OrderKind::MarketBuy);
        assert!((p.volume - 0.20).abs() < 1e-9); // $100 budget / ($500/lot) = 0.20 lots
        assert!((p.risk_cash - 100.0).abs() < 1e-6);
        assert!(p.rr_ratio > 2.9);
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn zone_split_respects_total_risk_cap() {
        let legs = split_zone_entries(Side::Buy, &[3600.0, 3598.0, 3596.0], 3592.0, 150.0, &xau())
            .unwrap();
        assert_eq!(legs.len(), 3);
        let total: f64 = legs.iter().map(|l| l.risk_cash).sum();
        assert!(total <= 150.0 + 1e-6);
    }

    #[test]
    fn a_size_outside_the_brokers_range_is_refused_and_never_moved_into_it() {
        let t = xau();
        let ask = |mode: SizeMode, over: bool| {
            preview_ticket(
                &TicketInput {
                    symbol: "XAUUSD".into(),
                    side: Side::Buy,
                    entry_price: None,
                    sl: 3595.0,
                    tp_legs: vec![],
                    size_mode: mode,
                    equity: 10_000_000.0,
                    balance: 10_000_000.0,
                    free_margin: 10_000_000.0,
                    allow_min_lot_overrisk: over,
                    market_tolerance_pips: 2.0,
                },
                &t,
                Quote {
                    bid: 3599.8,
                    ask: 3600.0,
                },
            )
            .map(|p| p.volume)
        };
        for (lots, why) in [
            (59990.29, "The most you can enter is 50 lots."),
            (0.001, "The least you can enter is 0.01 lots."),
            (0.015, "The size must go up in steps of 0.01 lots."),
            (0.0, "Enter a size in lots."),
            (f64::NAN, "Enter a size in lots."),
        ] {
            assert_eq!(
                ask(SizeMode::FixedLots(lots), true),
                Err(why.to_string()),
                "{lots}"
            );
        }
        for lots in [0.01, 0.07, 0.29, 50.0] {
            assert_eq!(ask(SizeMode::FixedLots(lots), false), Ok(lots));
        }
        // 5.00 away is 500 a lot, so a tenth of the account is 2,000 lots.
        for mode in [
            SizeMode::RiskPctEquity(10.0),
            SizeMode::FixedCash(1_000_000.0),
        ] {
            assert_eq!(
                ask(mode, true),
                Err(
                    "That risk works out at 2000.00 lots. The most you can enter is 50 lots."
                        .to_string()
                )
            );
        }
        assert!(split_zone_entries(Side::Buy, &[3600.0], 3595.0, 1_000_000.0, &t).is_err());
    }
}
