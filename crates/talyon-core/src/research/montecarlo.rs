//! What the backtest cannot tell you from one run: how bad it can get.
//!
//! A single equity curve is one ordering of the trades that happened. The same
//! trades in a different order give a different worst drawdown, and the order
//! they actually came in is not special -- it is one sample. On a small account
//! the number that decides survival is not the drawdown you *saw*, it is the one
//! you should *plan for*, and that is a distribution, not a point.
//!
//! This resamples the trade outcomes with replacement (a bootstrap -- the user's
//! "random the days") to build that distribution: the median max drawdown, the
//! bad-case (95th percentile) drawdown, the worst seen, and the share of
//! orderings that would have ruined the account. It is deterministic given a
//! seed, because a backtest result that changes every time you look at it is not
//! a result.
//!
//! It judges an outcome sequence; it does not run a backtest. Feed it the net
//! result of each closed trade, in account currency.

use serde::{Deserialize, Serialize};

/// The drawdown distribution over many resampled orderings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DrawdownStats {
    /// Resampled paths used.
    pub samples: usize,
    /// Trades per path (the length of the real sequence).
    pub trades: usize,
    /// Median of each path's worst peak-to-trough drawdown, account currency.
    pub median_max_drawdown: f64,
    /// The 95th-percentile worst drawdown: plan for this, not the median.
    pub p95_max_drawdown: f64,
    /// The deepest drawdown any resampled ordering produced.
    pub worst_max_drawdown: f64,
    /// Fraction of orderings whose running equity fell to or below zero, i.e.
    /// would have ruined the starting account before recovering.
    pub probability_of_ruin: f64,
    /// Median final equity across paths, from the given start.
    pub median_final_equity: f64,
}

/// A tiny deterministic PRNG. Reproducibility matters more than statistical
/// pedigree here -- the same seed must always give the same distribution, on
/// every machine, forever.
struct Xorshift(u64);
impl Xorshift {
    fn new(seed: u64) -> Self {
        // Avoid the zero state, which xorshift cannot leave.
        Xorshift(seed.max(1))
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// A uniform index in `0..n`.
    fn index(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// The worst peak-to-trough drawdown of one equity path, starting from `start`.
fn max_drawdown(nets: impl Iterator<Item = f64>, start: f64) -> (f64, f64, bool) {
    let mut equity = start;
    let mut peak = start;
    let mut worst = 0.0f64;
    let mut ruined = false;
    for net in nets {
        equity += net;
        if equity <= 0.0 {
            ruined = true;
        }
        if equity > peak {
            peak = equity;
        }
        let dd = peak - equity;
        if dd > worst {
            worst = dd;
        }
    }
    (worst, equity, ruined)
}

/// Bootstrap the drawdown distribution from a sequence of per-trade net results.
///
/// `starting_equity` anchors ruin and the equity curve. `samples` is how many
/// orderings to draw; `seed` fixes them. An empty sequence yields zeros.
pub fn bootstrap_drawdowns(
    nets: &[f64],
    starting_equity: f64,
    samples: usize,
    seed: u64,
) -> DrawdownStats {
    if nets.is_empty() || samples == 0 {
        return DrawdownStats {
            trades: nets.len(),
            median_final_equity: starting_equity,
            ..Default::default()
        };
    }
    let mut rng = Xorshift::new(seed);
    let mut drawdowns = Vec::with_capacity(samples);
    let mut finals = Vec::with_capacity(samples);
    let mut ruined = 0usize;
    for _ in 0..samples {
        let path = (0..nets.len()).map(|_| nets[rng.index(nets.len())]);
        let (dd, final_equity, was_ruined) = max_drawdown(path, starting_equity);
        drawdowns.push(dd);
        finals.push(final_equity);
        if was_ruined {
            ruined += 1;
        }
    }
    drawdowns.sort_by(|a, b| a.partial_cmp(b).unwrap());
    finals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |v: &[f64], p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];
    DrawdownStats {
        samples,
        trades: nets.len(),
        median_max_drawdown: pct(&drawdowns, 0.50),
        p95_max_drawdown: pct(&drawdowns, 0.95),
        worst_max_drawdown: *drawdowns.last().unwrap(),
        probability_of_ruin: ruined as f64 / samples as f64,
        median_final_equity: pct(&finals, 0.50),
    }
}

/// Block-bootstrap the drawdown distribution preserving streak/volatility clustering
/// (`block_size` consecutive trades sampled per draw, B9).
pub fn bootstrap_block_drawdowns(
    nets: &[f64],
    starting_equity: f64,
    block_size: usize,
    samples: usize,
    seed: u64,
) -> DrawdownStats {
    if nets.is_empty() || samples == 0 {
        return DrawdownStats {
            trades: nets.len(),
            median_final_equity: starting_equity,
            ..Default::default()
        };
    }
    let bsize = block_size.clamp(1, nets.len());
    let mut rng = Xorshift::new(seed);
    let mut drawdowns = Vec::with_capacity(samples);
    let mut finals = Vec::with_capacity(samples);
    let mut ruined = 0usize;
    let mut path_buf = Vec::with_capacity(nets.len());
    for _ in 0..samples {
        path_buf.clear();
        while path_buf.len() < nets.len() {
            let start = rng.index(nets.len());
            for j in 0..bsize {
                if path_buf.len() >= nets.len() {
                    break;
                }
                path_buf.push(nets[(start + j) % nets.len()]);
            }
        }
        let (dd, final_equity, was_ruined) =
            max_drawdown(path_buf.iter().copied(), starting_equity);
        drawdowns.push(dd);
        finals.push(final_equity);
        if was_ruined {
            ruined += 1;
        }
    }
    drawdowns.sort_by(|a, b| a.partial_cmp(b).unwrap());
    finals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |v: &[f64], p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];
    DrawdownStats {
        samples,
        trades: nets.len(),
        median_max_drawdown: pct(&drawdowns, 0.50),
        p95_max_drawdown: pct(&drawdowns, 0.95),
        worst_max_drawdown: *drawdowns.last().unwrap(),
        probability_of_ruin: ruined as f64 / samples as f64,
        median_final_equity: pct(&finals, 0.50),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_sequence_is_all_zeros_but_keeps_the_equity() {
        let stats = bootstrap_drawdowns(&[], 500.0, 1000, 1);
        assert_eq!(stats.trades, 0);
        assert_eq!(stats.worst_max_drawdown, 0.0);
        assert_eq!(stats.median_final_equity, 500.0);
        assert_eq!(stats.probability_of_ruin, 0.0);
    }

    #[test]
    fn it_is_deterministic_for_a_seed() {
        let nets = [2.0, -3.0, 1.5, -1.0, 4.0, -2.5];
        let a = bootstrap_drawdowns(&nets, 100.0, 2000, 42);
        let b = bootstrap_drawdowns(&nets, 100.0, 2000, 42);
        assert_eq!(a, b);
    }

    #[test]
    fn a_different_seed_draws_a_different_distribution() {
        // A richer sequence so drawdowns are not confined to a few discrete
        // values, then compare the whole distribution: two seeds must not
        // produce byte-identical stats, or the seed is being ignored.
        let nets: Vec<f64> = (0..40)
            .map(|i| if i % 3 == 0 { -3.7 } else { 2.1 } + (i as f64 % 5.0) * 0.3)
            .collect();
        let a = bootstrap_drawdowns(&nets, 300.0, 3000, 1);
        let b = bootstrap_drawdowns(&nets, 300.0, 3000, 2);
        assert_ne!(a, b);
    }

    #[test]
    fn all_wins_never_draw_down_or_ruin() {
        let nets = [1.0, 2.0, 0.5, 3.0];
        let stats = bootstrap_drawdowns(&nets, 50.0, 1000, 7);
        assert_eq!(stats.worst_max_drawdown, 0.0);
        assert_eq!(stats.probability_of_ruin, 0.0);
        // Every ordering banks the same total from the same start.
        assert!((stats.median_final_equity - (50.0 + 6.5)).abs() < 1e-9);
    }

    #[test]
    fn the_bad_case_is_at_least_the_median() {
        let nets = [5.0, -4.0, 3.0, -6.0, 2.0, -1.0, 4.0, -3.0];
        let stats = bootstrap_drawdowns(&nets, 200.0, 5000, 99);
        assert!(stats.p95_max_drawdown >= stats.median_max_drawdown);
        assert!(stats.worst_max_drawdown >= stats.p95_max_drawdown);
    }

    #[test]
    fn a_thin_account_against_big_losses_can_show_ruin() {
        // Four £30 losses would take £120; the account starts at £50, so many
        // orderings ruin it. The point of the tool: this risk is invisible in a
        // single run that happened to end green.
        let nets = [40.0, -30.0, -30.0, -30.0, -30.0, 45.0];
        let stats = bootstrap_drawdowns(&nets, 50.0, 5000, 3);
        assert!(
            stats.probability_of_ruin > 0.0,
            "thin account must show ruin risk"
        );
        assert!(stats.worst_max_drawdown >= 90.0);
    }

    #[test]
    fn more_samples_do_not_change_that_a_safe_sequence_is_safe() {
        let nets = [1.0, -0.5, 1.0, -0.5, 1.0];
        let stats = bootstrap_drawdowns(&nets, 1000.0, 10_000, 11);
        assert_eq!(stats.probability_of_ruin, 0.0);
        assert!(stats.p95_max_drawdown < 5.0);
    }
}
