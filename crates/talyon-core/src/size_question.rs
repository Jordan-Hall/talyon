//! One more question before an order that is far larger than usual, or than the account can carry.
//!
//! A price typed as lots is refused when it is over the market's maximum, but 30.25 typed for silver is a size like any
//! other. It never refuses and never changes a size: the app asks, and the trader decides. They can turn it off.

use crate::model::{Deal, DealEntry, SymbolSpec};
use serde::{Deserialize, Serialize};

/// An extra zero is exactly this.
const TIMES_USUAL: f64 = 10.0;
/// Where the broker has not said what a lot ties up: the trade is worth this many times the account.
const TIMES_ACCOUNT: f64 = 100.0;
const KEPT: usize = 20;
/// Fewer than this say nothing about what is usual.
const ENOUGH: usize = 3;
/// What the apps write on an order placed by hand. A strategy's, a channel's or an unknown note is not counted.
const BY_HAND: [&str; 5] = ["mobile", "chart", "oneclick", "web", "dom"];

/// The sizes placed by hand on one market.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    /// What is usual is read from these: the last ones, oldest first.
    pub sizes: Vec<f64>,
    /// Ones that were asked about and still sent, with their time in seconds. They wait here, so a mistake that was
    /// said yes to does not become usual.
    pub asked: Vec<(i64, f64)>,
}

/// So many of about one size, on two days, are a decision and no mistake.
const LEARNED: usize = 5;
/// Two trades are of about one size when neither is more than this many times the other.
const SIMILAR: f64 = 1.5;
/// Five quick taps either side of midnight are not two days.
const APART_SECS: i64 = 6 * 3_600;

impl Own {
    /// From past trades, the way they would have been kept had each been watched.
    pub fn from_deals(deals: &[Deal], symbol: &str) -> Own {
        let by_hand = |c: &str| c.is_empty() || BY_HAND.contains(&c.split('#').next().unwrap_or(c));
        let mut own: Vec<&Deal> = deals
            .iter()
            .filter(|d| d.entry == DealEntry::In && d.symbol == symbol && by_hand(d.comment.trim()))
            .collect();
        own.sort_by_key(|d| d.time);
        own.into_iter().fold(Own::default(), |mut kept, d| {
            kept.add(d.volume, d.time, unusual(d.volume, kept.usual()));
            kept
        })
    }

    /// One more trade that went. `asked`: it was far larger than usual.
    pub fn add(&mut self, lots: f64, at: i64, asked: bool) {
        if !lots.is_finite() || lots <= 0.0 {
            return;
        }
        if !asked {
            self.sizes.push(lots);
            keep_last(&mut self.sizes);
            return;
        }
        self.asked.push((at, lots));
        keep_last(&mut self.asked);
        let alike = |v: f64| v <= lots * SIMILAR && lots <= v * SIMILAR;
        let group: Vec<(i64, f64)> = self.asked.iter().copied().filter(|a| alike(a.1)).collect();
        let first = group.iter().map(|a| a.0).min().unwrap_or(at);
        let last = group.iter().map(|a| a.0).max().unwrap_or(at);
        if group.len() >= LEARNED
            && first.div_euclid(86_400) != last.div_euclid(86_400)
            && last - first >= APART_SECS
        {
            // From here on this is what they trade. Going back to smaller sizes brings the smaller usual back.
            self.sizes = group.iter().map(|a| a.1).collect();
            self.asked.retain(|a| !alike(a.1));
        }
    }

    /// The middle one, so one mistake does not become what is usual.
    pub fn usual(&self) -> Option<f64> {
        let mut s: Vec<f64> = self
            .sizes
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        if s.len() < ENOUGH {
            return None;
        }
        s.sort_by(f64::total_cmp);
        Some(s[(s.len() - 1) / 2])
    }
}

fn keep_last<T>(all: &mut Vec<T>) {
    let drop = all.len().saturating_sub(KEPT);
    all.drain(..drop);
}

fn unusual(lots: f64, usual: Option<f64>) -> bool {
    usual.is_some_and(|u| lots >= u * TIMES_USUAL - 1e-9)
}

pub struct Account<'a> {
    pub equity: f64,
    pub free_margin: f64,
    pub currency: &'a str,
}

/// What to say before this order goes, or none when there is nothing to ask.
pub fn question(
    lots: f64,
    usual: Option<f64>,
    spec: &SymbolSpec,
    price: f64,
    account: &Account,
) -> Option<String> {
    // Nothing smaller can be sent, so there is nothing to put right.
    if !lots.is_finite() || lots <= spec.volume_min + 1e-9 {
        return None;
    }
    let mut said = Vec::new();
    if let Some(u) = usual.filter(|_| unusual(lots, usual)) {
        said.push(format!(
            "{} is {} times your usual size on this market, {}.",
            words(lots),
            whole(lots / u),
            words(u)
        ));
    }
    let needs = lots * spec.margin_per_lot;
    if needs.is_finite() && needs > 0.0 {
        if account.equity > 0.0 && needs > account.free_margin.max(0.0) {
            said.push(format!(
                "It needs about {} of margin, and you have {} free.",
                money(needs, account.currency),
                money(account.free_margin.max(0.0), account.currency)
            ));
        }
    } else if let Some(worth) = worth_per_lot(spec, price).map(|n| n * lots) {
        if account.equity > 0.0 && worth >= account.equity * TIMES_ACCOUNT {
            said.push(format!(
                "The trade is worth about {} times your account.",
                whole(worth / account.equity)
            ));
        }
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// What one lot is worth in the account's money. As `entry_guards::notional_per_lot`, which the browser build leaves out.
fn worth_per_lot(spec: &SymbolSpec, price: f64) -> Option<f64> {
    let n = price * spec.tick_value / spec.tick_size;
    (n.is_finite() && n > 0.0).then_some(n)
}

fn words(lots: f64) -> String {
    let lots = (lots * 1e8).round() / 1e8;
    format!("{lots} {}", if lots == 1.0 { "lot" } else { "lots" })
}

fn whole(v: f64) -> String {
    grouped(&format!("{:.0}", v))
}

fn money(v: f64, currency: &str) -> String {
    let text = format!("{v:.2}");
    let (whole, part) = text.split_once('.').unwrap_or((&text, "00"));
    format!("{}.{part} {currency}", grouped(whole))
        .trim_end()
        .to_string()
}

fn grouped(digits: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Side;

    const ROOMY: Account = Account {
        equity: 1e9,
        free_margin: 1e9,
        currency: "USD",
    };

    #[test]
    fn a_silver_price_typed_as_lots_is_asked_about() {
        let silver = SymbolSpec {
            margin_per_lot: 1_500.0,
            ..SymbolSpec::xauusd()
        };
        let small = Account {
            equity: 62.0,
            free_margin: 55.0,
            currency: "GBP",
        };
        assert_eq!(
            question(30.25, Some(0.01), &silver, 30.25, &small).unwrap(),
            "30.25 lots is 3,025 times your usual size on this market, 0.01 lots. It needs about 45,375.00 GBP of margin, and you have 55.00 GBP free."
        );
        // No usual size yet: what the account can carry decides.
        assert_eq!(
            question(30.25, None, &silver, 30.25, &small).unwrap(),
            "It needs about 45,375.00 GBP of margin, and you have 55.00 GBP free."
        );
        assert_eq!(question(0.01, None, &silver, 30.25, &small), None);
    }

    #[test]
    fn an_extra_zero_is_asked_about_and_ordinary_changes_are_not() {
        let gold = SymbolSpec {
            margin_per_lot: 1.0,
            ..SymbolSpec::xauusd()
        };
        for (lots, asked) in [
            (0.01, false),
            (0.05, false),
            (0.09, false),
            (0.1, true),
            (1.0, true),
        ] {
            assert_eq!(
                question(lots, Some(0.01), &gold, 4_000.0, &ROOMY).is_some(),
                asked,
                "{lots}"
            );
        }
        assert_eq!(
            question(1.0, Some(0.1), &gold, 4_000.0, &ROOMY).unwrap(),
            "1 lot is 10 times your usual size on this market, 0.1 lots."
        );
        for odd in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(question(odd, Some(0.01), &gold, 4_000.0, &ROOMY), None);
        }
    }

    #[test]
    fn without_the_brokers_margin_the_trades_worth_is_compared() {
        let gold = SymbolSpec {
            margin_per_lot: 0.0,
            ..SymbolSpec::xauusd()
        };
        let account = Account {
            equity: 1_000.0,
            free_margin: 1_000.0,
            currency: "USD",
        };
        // One lot of gold here is worth 400,000.
        assert_eq!(question(0.24, None, &gold, 4_000.0, &account), None);
        assert_eq!(
            question(0.25, None, &gold, 4_000.0, &account).unwrap(),
            "The trade is worth about 100 times your account."
        );
        assert_eq!(
            question(1.0, None, &gold, 4_000.0, &account).unwrap(),
            "The trade is worth about 400 times your account."
        );
    }

    #[test]
    fn the_smallest_size_is_never_asked_about() {
        // A 10.00 account buying 0.01 gold: 400 times the account, more margin than it has, and nothing smaller to buy.
        let account = Account {
            equity: 10.0,
            free_margin: 10.0,
            currency: "USD",
        };
        for margin_per_lot in [0.0, 2_000.0] {
            let gold = SymbolSpec {
                margin_per_lot,
                ..SymbolSpec::xauusd()
            };
            assert_eq!(question(0.01, None, &gold, 4_000.0, &account), None);
            assert!(question(0.02, None, &gold, 4_000.0, &account).is_some());
        }
    }

    #[test]
    fn usual_is_the_middle_of_enough_trades_by_hand_on_that_market() {
        let of = |sizes: &[f64]| {
            Own {
                sizes: sizes.to_vec(),
                asked: vec![],
            }
            .usual()
        };
        assert_eq!(
            (of(&[0.01, 0.01]), of(&[0.01, 100.0, 0.02])),
            (None, Some(0.02))
        );
        let deal = |time: i64, symbol: &str, volume: f64, comment: &str, entry: DealEntry| Deal {
            ticket: time,
            order: 0,
            position_id: time,
            symbol: symbol.into(),
            side: Side::Buy,
            entry,
            volume,
            price: 1.0,
            profit: 0.0,
            swap: 0.0,
            commission: 0.0,
            time,
            comment: comment.into(),
        };
        let deals = [
            deal(3, "XAUUSD", 0.03, "mobile#ab12", DealEntry::In),
            deal(1, "XAUUSD", 0.01, "", DealEntry::In),
            deal(2, "XAUUSD", 0.02, "oneclick#ab13", DealEntry::In),
            deal(4, "XAUUSD", 5.0, "st:trend#ab14", DealEntry::In),
            deal(5, "XAUUSD", 6.0, "Gold channel#ab15", DealEntry::In),
            deal(6, "XAUUSD", 7.0, "", DealEntry::Out),
            deal(7, "EURUSD", 8.0, "", DealEntry::In),
        ];
        assert_eq!(Own::from_deals(&deals, "XAUUSD").sizes, [0.01, 0.02, 0.03]);
        // A mistake among them is left out, however often it was made.
        let mut more = deals.to_vec();
        more.extend((10..20).map(|t| deal(t, "XAUUSD", 30.25, "mobile#ab16", DealEntry::In)));
        more.push(deal(30, "XAUUSD", 0.05, "", DealEntry::In));
        assert_eq!(
            Own::from_deals(&more, "XAUUSD").sizes,
            [0.01, 0.02, 0.03, 0.05]
        );
        let mut many = Own::default();
        (1..=26).for_each(|v| many.add(f64::from(v), 0, false));
        assert_eq!(many.sizes, (7..=26).map(f64::from).collect::<Vec<_>>());
    }

    #[test]
    fn a_larger_size_becomes_usual_after_five_on_two_days_and_never_in_one_sitting() {
        const DAY: i64 = 86_400;
        let small = || Own {
            sizes: vec![0.01; 5],
            asked: vec![],
        };
        let after = |trades: &[(i64, f64)]| {
            let mut own = small();
            for (at, lots) in trades {
                let asked = unusual(*lots, own.usual());
                own.add(*lots, *at, asked);
            }
            own.usual().unwrap()
        };
        let noon = 10 * DAY + DAY / 2;
        // Any number in one losing streak teaches nothing, nor does a streak across midnight.
        assert_eq!(
            after(&(0..15).map(|i| (noon + i * 60, 0.1)).collect::<Vec<_>>()),
            0.01
        );
        assert_eq!(
            after(
                &(0..6)
                    .map(|i| (11 * DAY - 180 + i * 60, 0.1))
                    .collect::<Vec<_>>()
            ),
            0.01
        );
        // Four, or five of unlike sizes, are not enough.
        assert_eq!(
            after(&[
                (noon, 0.1),
                (noon + 60, 0.1),
                (noon + DAY, 0.1),
                (noon + DAY + 60, 0.1)
            ]),
            0.01
        );
        assert_eq!(
            after(&[
                (noon, 0.1),
                (noon + 60, 0.3),
                (noon + DAY, 1.0),
                (noon + DAY, 3.0),
                (noon + DAY, 9.0)
            ]),
            0.01
        );
        let taught = [
            (noon, 0.1),
            (noon + 60, 0.12),
            (noon + 120, 0.1),
            (noon + DAY, 0.1),
            (noon + DAY + 60, 0.11),
        ];
        assert_eq!(after(&taught), 0.1);
        // Ten times the new one is asked about, and smaller trades bring the smaller usual back.
        let mut own = small();
        taught
            .iter()
            .for_each(|(at, lots)| own.add(*lots, *at, true));
        assert!(!unusual(0.9, own.usual()) && unusual(1.0, own.usual()) && own.asked.is_empty());
        (0..10).for_each(|i| own.add(0.01, noon + 2 * DAY + i, false));
        assert_eq!(own.usual(), Some(0.01));
    }
}
