//! Fill-based attribution. No guessed wins from orders, signals or partial exits.
use crate::model::{Deal, DealEntry, Position};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attribution {
    pub source: String,
    pub label: String,
    pub basket: String,
    pub symbol: String,
    pub ticket: i64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Score {
    pub source: String,
    pub label: String,
    pub symbol: String,
    pub closed: usize,
    pub wins: usize,
    pub losses: usize,
    pub incomplete: usize,
    pub open: usize,
    pub net: f64,
    pub commission: f64,
    pub swap: f64,
    pub floating: f64,
    pub expectancy: Option<f64>,
    pub profit_factor: Option<f64>,
    pub cash_drawdown: f64,
    /// Peak-to-trough drawdown over closed baskets expressed in multiples of
    /// the average losing basket (`avg_loss`), so auto-cull can trigger at -5R.
    #[serde(default)]
    pub max_drawdown_r: f64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub scores: Vec<Score>,
    pub unmatched_deals: usize,
    pub duplicate_deals: usize,
    pub invalid_deals: usize,
    pub coverage: String,
}

pub fn calculate(deals: &[Deal], positions: &[Position], ownership: &[Attribution]) -> Report {
    let mut out = Report { coverage: "Supplied deal window only; entry commissions included. Cash drawdown excludes unrealised history. Missing entry/exit legs are excluded from win rate and expectancy. Spread and slippage are embedded in fills, not separately measured.".into(), ..Default::default() };
    let mut unique = BTreeMap::new();
    for d in deals {
        if ![d.volume, d.price, d.profit, d.swap, d.commission]
            .iter()
            .all(|v| v.is_finite())
            || d.volume <= 0.0
        {
            out.invalid_deals += 1;
            continue;
        }
        if unique.insert(d.ticket, d).is_some() {
            out.duplicate_deals += 1;
        }
    }
    let mut ordered: Vec<&Deal> = unique.into_values().collect();
    ordered.sort_by_key(|d| (d.time, d.ticket));
    let mut owners: BTreeMap<i64, Attribution> = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for d in &ordered {
        let matching: BTreeSet<(&str, &str)> = ownership
            .iter()
            .filter(|o| o.symbol == d.symbol && (o.ticket == d.position_id || o.ticket == d.order))
            .map(|o| (o.source.as_str(), o.basket.as_str()))
            .collect();
        let tag = d.comment.split('#').next().unwrap_or("");
        if matching.len() > 1
            || (d.entry == DealEntry::In
                && tag.starts_with("st:")
                && matching.iter().any(|(source, _)| *source != tag))
        {
            ambiguous.insert(d.position_id);
            continue;
        }
        let candidate = ownership
            .iter()
            .find(|o| o.symbol == d.symbol && (o.ticket == d.position_id || o.ticket == d.order))
            .cloned()
            .or_else(|| {
                let tag = d.comment.split('#').next().unwrap_or("");
                (d.entry == DealEntry::In && tag.starts_with("st:") && tag.len() > 3).then(|| {
                    Attribution {
                        source: tag.into(),
                        label: tag[3..].into(),
                        basket: format!("position:{}", d.position_id),
                        symbol: d.symbol.clone(),
                        ticket: d.position_id,
                    }
                })
            });
        if let Some(candidate) = candidate {
            if owners
                .get(&d.position_id)
                .is_some_and(|old| old.source != candidate.source || old.basket != candidate.basket)
            {
                ambiguous.insert(d.position_id);
            } else {
                owners.insert(d.position_id, candidate);
            }
        }
    }
    #[derive(Default)]
    struct Basket {
        net: f64,
        entries: f64,
        exits: f64,
        open: bool,
        reversal: bool,
    }
    let mut groups: BTreeMap<(String, String), Score> = BTreeMap::new();
    let mut baskets: BTreeMap<(String, String, String), Basket> = BTreeMap::new();
    let mut peaks: BTreeMap<(String, String), f64> = BTreeMap::new();
    for d in ordered {
        let Some(owner) = owners
            .get(&d.position_id)
            .filter(|_| !ambiguous.contains(&d.position_id))
        else {
            out.unmatched_deals += 1;
            continue;
        };
        let key = (owner.source.clone(), d.symbol.clone());
        let score = groups.entry(key.clone()).or_insert_with(|| Score {
            source: owner.source.clone(),
            label: owner.label.clone(),
            symbol: d.symbol.clone(),
            ..Default::default()
        });
        score.net += d.net();
        score.commission += d.commission;
        score.swap += d.swap;
        let peak = peaks.entry(key).or_insert(0.0);
        *peak = peak.max(score.net);
        score.cash_drawdown = score.cash_drawdown.max(*peak - score.net);
        let b = baskets
            .entry((owner.source.clone(), d.symbol.clone(), owner.basket.clone()))
            .or_default();
        b.net += d.net();
        match d.entry {
            DealEntry::In => b.entries += d.volume,
            DealEntry::Out => b.exits += d.volume,
            DealEntry::InOut => b.reversal = true,
        }
        b.open |= positions.iter().any(|p| p.ticket == d.position_id);
    }
    let mut win_loss: BTreeMap<(String, String), (f64, f64)> = BTreeMap::new();
    let mut closed_net: BTreeMap<(String, String), f64> = BTreeMap::new();
    for ((source, symbol, _), b) in baskets {
        let key = (source, symbol);
        let s = groups.get_mut(&key).unwrap();
        if b.open {
            s.open += 1;
        } else if !b.reversal && b.entries > 0.0 && (b.entries - b.exits).abs() < 1e-7 {
            s.closed += 1;
            if b.net > 0.0 {
                s.wins += 1;
            } else if b.net < 0.0 {
                s.losses += 1;
            }
            *closed_net.entry(key.clone()).or_default() += b.net;
            let totals = win_loss.entry(key).or_default();
            if b.net > 0.0 {
                totals.0 += b.net;
            } else {
                totals.1 -= b.net;
            }
        } else {
            s.incomplete += 1;
        }
    }
    for p in positions {
        if let Some(o) = owners
            .get(&p.ticket)
            .filter(|_| !ambiguous.contains(&p.ticket))
        {
            if let Some(s) = groups.get_mut(&(o.source.clone(), p.symbol.clone())) {
                s.floating += p.profit + p.swap;
            }
        }
    }
    for (key, s) in &mut groups {
        if s.closed > 0 {
            s.expectancy = Some(closed_net.get(key).copied().unwrap_or(0.0) / s.closed as f64);
        }
        if let Some((wins, losses)) = win_loss.get(key) {
            if *losses > 0.0 {
                s.profit_factor = Some(wins / losses);
                if s.losses > 0 {
                    let avg_loss = *losses / s.losses as f64;
                    if avg_loss > 0.0 && s.cash_drawdown > 0.0 {
                        s.max_drawdown_r = s.cash_drawdown / avg_loss;
                    }
                }
            }
        }
    }
    out.scores = groups.into_values().collect();
    out
}
