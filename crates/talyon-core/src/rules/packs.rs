//! Curated, walk-forward ranked Market Packs built directly from the compiled
//! strategy library and its historical out-of-sample results.
//!
//! Lives in `gd-core` so Android, Web, and Native Desktop render the exact same
//! packs, rankings, curves, and ready-to-save strategy configurations without
//! duplicating any ranking or filtering logic on the client.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

use super::library::{self, LibraryStrategy, MarketResult};
use super::strategy::Strategy;

/// One ranked setup inside a market pack, ready to add on Alert with 1 tap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackSetup {
    pub library_id: String,
    pub name: String,
    pub family: String,
    pub line: String,
    pub symbol: String,
    pub timeframe: String,
    pub verdict: String,
    pub proven: bool,
    pub holds: bool,
    pub trades: usize,
    pub wins: usize,
    pub win_rate_pct: f64,
    pub total_r: f64,
    pub profit_factor: f64,
    pub max_drawdown_r: f64,
    pub first_half_r: f64,
    pub second_half_r: f64,
    pub return_to_dd: f64,
    pub curve: Vec<f64>,
    pub costs: String,
    /// Ready-to-save engine strategy configured for this market & timeframe,
    /// always starting in Alert mode (never Auto) with sensible default risk.
    pub strategy: Strategy,
}

/// Curated pack of the top uncorrelated setups for one market.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketPack {
    pub symbol: String,
    pub label: String,
    pub asset_class: String,
    pub total_tested: usize,
    pub both_halves_count: usize,
    /// Up to 3 diversified top setups (different families where possible)
    /// that make up the 1-tap Market Pack.
    pub pack_ids: Vec<String>,
    /// Combined R across `pack_ids`.
    pub pack_total_r: f64,
    /// Average profit factor across `pack_ids`.
    pub pack_avg_pf: f64,
    /// Worst single-setup drawdown across `pack_ids`.
    pub pack_max_dd_r: f64,
    /// Normalized combined equity curve of `pack_ids` (up to 40 points).
    pub pack_curve: Vec<f64>,
    /// Top ranked setups for this market (up to 12, best first).
    pub setups: Vec<PackSetup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PacksResponse {
    pub generated: String,
    pub packs: Vec<MarketPack>,
}

fn asset_class(symbol: &str) -> &'static str {
    match symbol {
        "XAUUSD" | "XAGUSD" => "metals",
        "BTCUSD" | "ETHUSD" => "crypto",
        "NAS100" | "GER40" | "SP500" | "US30" | "UK100" | "JP225" => "indices",
        _ => "forex",
    }
}

fn quality_tier(r: &MarketResult) -> u8 {
    if r.proven {
        3
    } else if r.verdict == "holds" && r.trades >= 20 && r.profit_factor >= 1.15 {
        2
    } else if r.total_r > 0.0 && r.trades >= 15 && r.profit_factor >= 1.05 {
        1
    } else {
        0
    }
}

fn score_result(r: &MarketResult) -> f64 {
    if r.trades == 0 || !r.total_r.is_finite() || !r.profit_factor.is_finite() {
        return -1e9;
    }
    let dd = r.max_drawdown_r.max(1.0);
    let r_to_dd = (r.total_r / dd).clamp(-10.0, 12.0);
    let pf = r.profit_factor.clamp(0.0, 6.0);
    let half_bonus = if r.first_half_r > 0.0 && r.second_half_r > 0.0 {
        1.5
    } else {
        0.0
    };
    let sample_weight = (r.trades as f64 / 30.0).clamp(0.4, 1.4);
    (pf * 2.0 + r_to_dd * 1.4 + half_bonus) * sample_weight
}

fn combine_curves(curves: &[&[f64]]) -> Vec<f64> {
    let valid: Vec<&[f64]> = curves.iter().copied().filter(|c| !c.is_empty()).collect();
    if valid.is_empty() {
        return Vec::new();
    }
    let len = valid
        .iter()
        .map(|c| c.len())
        .max()
        .unwrap_or(0)
        .clamp(2, 40);
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let frac = if len <= 1 {
            0.0
        } else {
            i as f64 / (len - 1) as f64
        };
        let mut sum = 0.0;
        for c in &valid {
            let idx =
                ((frac * (c.len().saturating_sub(1)) as f64).round() as usize).min(c.len() - 1);
            sum += c[idx];
        }
        out.push(((sum / valid.len() as f64) * 100.0).round() / 100.0);
    }
    out
}

fn prepared_strategy(item: &LibraryStrategy, symbol: &str, tf: &str) -> Strategy {
    let mut st = item
        .variants
        .get(tf)
        .cloned()
        .unwrap_or_else(|| item.strategy.clone());
    st.id = format!(
        "pack_{}_{}_{}",
        item.id.trim_start_matches("lib_"),
        symbol.to_lowercase(),
        tf.to_lowercase()
    );
    st.name = format!("{} ({})", item.name, tf);
    st.symbols = vec![symbol.to_string()];
    st.timeframe = tf.to_string();
    st.enabled = true;
    st.alert = true; // Never auto-trade on install: user upgrades to Auto explicitly
    st.risk_pct = 0.5;
    if st.auto_pause_losses == 0 {
        st.auto_pause_losses = 4;
    }
    if st.auto_pause_drawdown_r <= 0.0 {
        st.auto_pause_drawdown_r = 3.0;
    }
    // Crypto trades 7 days; metals, indices, and FX trade Mon–Fri.
    let crypto = matches!(symbol, "BTCUSD" | "ETHUSD");
    st.session.days = if crypto {
        [true; 7]
    } else {
        [true, true, true, true, true, false, false]
    };
    st
}

/// Build curated market packs from the compiled strategy library.
pub fn build_packs(filter_symbol: Option<&str>) -> PacksResponse {
    let lib = library::library();
    let market_labels: BTreeMap<&str, &str> = library::all_markets().copied().collect();
    let canonical_order: Vec<&str> = library::all_markets().map(|(s, _)| *s).collect();

    // Collect every evaluated cell per symbol, keeping each library strategy's
    // best timeframe for that market so a pack never duplicates the same idea.
    let mut by_symbol: BTreeMap<String, Vec<(&LibraryStrategy, &MarketResult)>> = BTreeMap::new();
    let mut tested_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut holds_counts: BTreeMap<String, usize> = BTreeMap::new();

    for item in &library::tested() {
        for r in item
            .by_timeframe
            .iter()
            .filter(|r| r.verdict != "no_history")
        {
            if filter_symbol.is_none_or(|f| r.symbol.eq_ignore_ascii_case(f)) {
                *tested_counts.entry(r.symbol.clone()).or_default() += 1;
                if r.proven || r.verdict == "holds" {
                    *holds_counts.entry(r.symbol.clone()).or_default() += 1;
                }
            }
        }
    }
    for item in &lib {
        let cells = if !item.by_timeframe.is_empty() {
            &item.by_timeframe
        } else {
            &item.results
        };
        let mut best_for_sym: BTreeMap<String, &MarketResult> = BTreeMap::new();
        for r in cells {
            if r.symbol.is_empty() || r.verdict == "no_history" {
                continue;
            }
            if let Some(f) = filter_symbol {
                if !r.symbol.eq_ignore_ascii_case(f) {
                    continue;
                }
            }
            best_for_sym
                .entry(r.symbol.clone())
                .and_modify(|cur| {
                    let cur_key = (quality_tier(cur), score_result(cur));
                    let new_key = (quality_tier(r), score_result(r));
                    if new_key.0 > cur_key.0 || (new_key.0 == cur_key.0 && new_key.1 > cur_key.1) {
                        *cur = r;
                    }
                })
                .or_insert(r);
        }
        for (sym, best) in best_for_sym {
            by_symbol.entry(sym).or_default().push((item, best));
        }
    }

    let mut packs = Vec::new();
    for sym in canonical_order {
        if let Some(f) = filter_symbol {
            if !sym.eq_ignore_ascii_case(f) {
                continue;
            }
        }
        let Some(mut entries) = by_symbol.remove(sym) else {
            continue;
        };
        entries.sort_by(|(_, a), (_, b)| {
            quality_tier(b).cmp(&quality_tier(a)).then_with(|| {
                score_result(b)
                    .partial_cmp(&score_result(a))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });

        let setups: Vec<PackSetup> = entries
            .into_iter()
            .filter(|(_, r)| r.trades >= 10 && r.total_r > 0.0)
            .take(12)
            .map(|(item, r)| {
                let win_rate = if r.trades > 0 {
                    ((r.wins as f64 / r.trades as f64) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                let dd = r.max_drawdown_r.max(0.1);
                let r_to_dd = ((r.total_r / dd) * 100.0).round() / 100.0;
                PackSetup {
                    library_id: item.id.clone(),
                    name: item.name.clone(),
                    family: item.family.clone(),
                    line: item.line.clone(),
                    symbol: r.symbol.clone(),
                    timeframe: r.timeframe.clone(),
                    verdict: r.verdict.clone(),
                    proven: r.proven,
                    holds: r.proven || r.verdict == "holds",
                    trades: r.trades,
                    wins: r.wins,
                    win_rate_pct: win_rate,
                    total_r: (r.total_r * 10.0).round() / 10.0,
                    profit_factor: (r.profit_factor * 100.0).round() / 100.0,
                    max_drawdown_r: (r.max_drawdown_r * 10.0).round() / 10.0,
                    first_half_r: (r.first_half_r * 10.0).round() / 10.0,
                    second_half_r: (r.second_half_r * 10.0).round() / 10.0,
                    return_to_dd: r_to_dd,
                    curve: r.curve.clone(),
                    costs: r.costs.clone(),
                    strategy: prepared_strategy(item, &r.symbol, &r.timeframe),
                }
            })
            .collect();

        if setups.is_empty() {
            continue;
        }

        // Pick up to 3 uncorrelated setups (distinct families first) for the 1-tap Market Pack.
        let mut chosen: Vec<&PackSetup> = Vec::new();
        let mut seen_families: HashSet<&str> = HashSet::new();
        for s in &setups {
            if chosen.len() >= 3 {
                break;
            }
            if seen_families.insert(s.family.as_str()) {
                chosen.push(s);
            }
        }
        // Backfill up to 3 if fewer than 3 distinct families had positive setups.
        for s in &setups {
            if chosen.len() >= 3 {
                break;
            }
            if !chosen.iter().any(|c| c.library_id == s.library_id) {
                chosen.push(s);
            }
        }

        let pack_ids = chosen.iter().map(|s| s.library_id.clone()).collect();
        let pack_total_r = (chosen.iter().map(|s| s.total_r).sum::<f64>() * 10.0).round() / 10.0;
        let pack_avg_pf = if chosen.is_empty() {
            0.0
        } else {
            ((chosen.iter().map(|s| s.profit_factor).sum::<f64>() / chosen.len() as f64) * 100.0)
                .round()
                / 100.0
        };
        let pack_max_dd_r = chosen
            .iter()
            .map(|s| s.max_drawdown_r)
            .fold(0.0_f64, f64::max);
        let curve_refs: Vec<&[f64]> = chosen.iter().map(|s| s.curve.as_slice()).collect();
        let pack_curve = combine_curves(&curve_refs);

        packs.push(MarketPack {
            symbol: sym.to_string(),
            label: market_labels.get(sym).copied().unwrap_or(sym).to_string(),
            asset_class: asset_class(sym).to_string(),
            total_tested: *tested_counts.get(sym).unwrap_or(&0),
            both_halves_count: *holds_counts.get(sym).unwrap_or(&0),
            pack_ids,
            pack_total_r,
            pack_avg_pf,
            pack_max_dd_r,
            pack_curve,
            setups,
        });
    }

    PacksResponse {
        generated: "live".to_string(),
        packs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_ranked_market_packs_with_gold_and_diversified_families() {
        let resp = build_packs(None);
        assert!(!resp.packs.is_empty(), "expected at least one market pack");
        let gold = resp
            .packs
            .iter()
            .find(|p| p.symbol == "XAUUSD")
            .expect("XAUUSD pack");
        assert!(gold.both_halves_count > 0);
        assert!(!gold.pack_ids.is_empty() && gold.pack_ids.len() <= 3);
        assert!(gold.pack_total_r > 0.0);
        assert!(!gold.pack_curve.is_empty());
        // Every pack setup must default to Alert (never Auto) for safety.
        for s in &gold.setups {
            assert!(s.strategy.alert, "pack strategy must start on Alert");
            assert!(s.strategy.risk_pct > 0.0 && s.strategy.risk_pct <= 1.0);
        }
    }

    #[test]
    fn filters_single_market_case_insensitively() {
        let resp = build_packs(Some("btcusd"));
        assert_eq!(resp.packs.len(), 1);
        assert_eq!(resp.packs[0].symbol, "BTCUSD");
    }
}
