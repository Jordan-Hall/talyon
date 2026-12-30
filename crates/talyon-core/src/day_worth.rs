//! What an account was worth at a moment in the past, from the broker's own records. The same sums for the engine and
//! for the browser.
//!
//! A start is kept as the worth at a known time. Money put in or taken out since then is added each time it is read, so
//! nothing can be counted twice. It is added in two ways, for two uses:
//! - by amount, for money: what was made or lost today, and the limits a prop firm measures from a fixed balance;
//! - by share, for the trader's own percentages: down 4% before a deposit or a withdrawal is down 4% after it, and only
//!   what is made or lost from then on counts on the new money.

use crate::model::{AccountSnapshot, Bar, Deal, DealEntry, MoneyKind, MoneyMove, Side};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// How a start is known, as it is kept beside it.
pub const SEEN: &str = "seen";
pub const WORKED_OUT: &str = "worked_out";
/// Worked out, but the price at that moment was not to be had: the higher of two figures, which allows the smaller loss.
pub const ROUGH: &str = "worked_out_high";

const DAY_S: i64 = 86_400;
pub const CANDLE_S: i64 = 900;
/// The longest a market is shut before its last price no longer stands for the moment.
pub const SHUT_S: i64 = 4 * DAY_S;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Start {
    /// Unix seconds. Money moved after this is not in `equity`.
    pub at: i64,
    pub equity: f64,
}

/// The account now, and what its history says.
#[derive(Clone, Copy)]
pub struct Book<'a> {
    pub snap: &'a AccountSnapshot,
    pub deals: &'a [Deal],
    pub moves: &'a [MoneyMove],
}

/// Deposits, withdrawals and credits after `at`.
pub fn put_in_since(moves: &[MoneyMove], at: i64) -> f64 {
    moves
        .iter()
        .filter(|m| m.time > at && m.kind != MoneyKind::Cost)
        .map(|m| m.amount)
        .sum()
}

/// Below this an account is empty. A share of nothing cannot be carried on, a share of this can.
const LEAST: f64 = 0.01;

/// Money put in or taken out, and what the account stood at just before.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub ticket: i64,
    pub time: i64,
    pub amount: f64,
    pub before: f64,
    /// False: `before` leaves out open trades, because a price or a trade's record is missing.
    pub whole: bool,
}

/// A start or a peak carried over one payment, so that the account is as far from it, in percent, as it was.
pub fn after_step(value: f64, s: &Step) -> f64 {
    let before = s.before.max(LEAST);
    let share = value.max(LEAST) * (s.before.max(0.0) + s.amount).max(LEAST) / before;
    // Not known what it stood at: the higher of the two ways, which allows the smaller loss.
    if s.whole {
        share
    } else {
        share.max(value + s.amount)
    }
}

/// The same over every payment after `at`, in time order.
pub fn by_share(value: f64, steps: &[Step], at: i64) -> f64 {
    steps.iter().filter(|s| s.time > at).fold(value, after_step)
}

/// Every payment with what the account stood at just before it. `seen`: what is known of that already. `price`: the
/// market's price in that minute.
pub fn steps_of(
    book: Book,
    now: i64,
    seen: impl Fn(&MoneyMove) -> Option<f64>,
    price: impl Fn(&str, i64) -> Option<f64>,
) -> Vec<Step> {
    let mut moves: Vec<&MoneyMove> = book.moves.iter().collect();
    moves.sort_by_key(|m| (m.time, m.ticket));
    let mut steps = vec![];
    for m in moves.into_iter().filter(|m| m.kind != MoneyKind::Cost) {
        let (before, whole) = match seen(m) {
            Some(before) => (before, true),
            None => stood_at(
                book,
                At {
                    time: m.time,
                    ticket: m.ticket,
                },
                now,
                |s| price(s, minute_of(m.time)),
            ),
        };
        if before.is_finite() {
            steps.push(Step {
                ticket: m.ticket,
                time: m.time,
                amount: m.amount,
                before,
                whole,
            });
        }
    }
    steps
}

pub fn minute_of(at: i64) -> i64 {
    at.div_euclid(60) * 60
}

/// The highest a day has ended on, carried over the money moved since: for an account whose peak nobody watched.
pub fn highest_close(worth: f64, deals: &[Deal], moves: &[MoneyMove], today: i64) -> f64 {
    let moves = reversals(moves);
    let mut all: Vec<(i64, i64, f64, bool)> = deals
        .iter()
        .map(|d| (d.time, d.ticket, d.net(), false))
        .collect();
    all.extend(
        moves
            .iter()
            .map(|m| (m.time, m.ticket, m.amount, m.kind != MoneyKind::Cost)),
    );
    all.sort_by_key(|x| (x.0, x.1));
    let mut cash = worth - all.iter().map(|x| x.2).sum::<f64>();
    let (mut peak, mut day) = (0.0_f64, None);
    for (time, ticket, amount, paid) in all {
        let on = time.div_euclid(DAY_S);
        if day.is_some_and(|d| d < on) {
            peak = peak.max(cash);
        }
        day = Some(on);
        if paid && peak > 0.0 {
            peak = after_step(
                peak,
                &Step {
                    ticket,
                    time,
                    amount,
                    before: cash,
                    whole: true,
                },
            );
        }
        cash += amount;
    }
    if day.is_some_and(|d| d < today) {
        peak.max(cash)
    } else {
        peak
    }
}

/// A correction that takes back a deposit to the cent undoes it. It is not a loss.
pub fn reversals(moves: &[MoneyMove]) -> Vec<MoneyMove> {
    let mut out = moves.to_vec();
    out.sort_by_key(|m| (m.time, m.ticket));
    let mut undone = HashSet::new();
    for i in 0..out.len() {
        if out[i].kind != MoneyKind::Cost || out[i].amount >= 0.0 {
            continue;
        }
        let same = (0..i).rev().find(|j| {
            !undone.contains(j)
                && out[*j].kind != MoneyKind::Cost
                && (out[*j].amount + out[i].amount).abs() < 0.005
        });
        if let Some(j) = same {
            undone.insert(j);
            out[i].kind = out[j].kind;
        }
    }
    out
}

/// A moment in the broker's history. Within one second its tickets give the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    pub time: i64,
    pub ticket: i64,
}

impl At {
    fn then(self, time: i64, ticket: i64) -> bool {
        At { time, ticket } >= self
    }
}

impl From<i64> for At {
    /// Before everything in that second.
    fn from(time: i64) -> Self {
        At {
            time,
            ticket: i64::MIN,
        }
    }
}

impl From<&MoneyMove> for At {
    fn from(m: &MoneyMove) -> Self {
        At {
            time: m.time,
            ticket: m.ticket,
        }
    }
}

/// A trade, or the part of one, that was open at the moment asked about.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub symbol: String,
    side: Side,
    lots: f64,
    /// It made `made` at `price`: what it made at any other price follows from the two.
    price: f64,
    made: f64,
    swap: f64,
    commission: f64,
    /// The swap above runs to here.
    until: i64,
}

/// What was open at `at`. None: these records cannot tell.
pub fn held_at(book: Book, at: At) -> Option<Vec<Held>> {
    #[derive(Default)]
    struct Parts {
        old: bool,
        added: bool,
        turned: bool,
        lots_in: f64,
        lots_out: f64,
    }
    let mut trades: BTreeMap<i64, Parts> = BTreeMap::new();
    for d in book.deals {
        let t = trades.entry(d.position_id).or_default();
        match (at.then(d.time, d.ticket), d.entry) {
            (false, _) => t.old = true,
            (true, DealEntry::In) => (t.added, t.lots_in) = (true, t.lots_in + d.volume),
            (true, DealEntry::Out) => t.lots_out += d.volume,
            (true, DealEntry::InOut) => t.turned = true,
        }
    }
    let opened_later = |p: &crate::model::Position| {
        let opened = book.deals.iter().find(|d| {
            d.position_id == p.ticket && d.entry == DealEntry::In && d.time == p.time_open
        });
        at.then(p.time_open, opened.map_or(i64::MAX, |d| d.ticket))
    };
    for p in &book.snap.positions {
        let t = trades.entry(p.ticket).or_default();
        if opened_later(p) {
            t.added = true
        } else {
            t.old = true
        }
    }
    // One position added to or turned round since: its price and size then are not in what is left of it.
    if trades
        .values()
        .any(|t| t.turned || t.added && (t.old || t.lots_out > t.lots_in + 1e-9 && t.lots_in > 0.0))
    {
        return None;
    }
    let open = book
        .snap
        .positions
        .iter()
        .filter(|p| !opened_later(p))
        .map(|p| Held {
            symbol: p.symbol.clone(),
            side: p.side,
            lots: p.volume,
            price: p.price_open,
            made: 0.0,
            swap: p.swap,
            commission: p.commission,
            until: i64::MAX,
        });
    let closed = book
        .deals
        .iter()
        .filter(|d| {
            at.then(d.time, d.ticket) && d.entry == DealEntry::Out && !trades[&d.position_id].added
        })
        .map(|d| Held {
            symbol: d.symbol.clone(),
            // A buy is closed by a sell.
            side: d.side.opposite(),
            lots: d.volume,
            price: d.price,
            made: d.profit,
            swap: d.swap,
            // Charged on closing, which was later.
            commission: 0.0,
            until: d.time,
        });
    Some(open.chain(closed).collect())
}

/// Nights charged between two moments: one for each of the broker's midnights, three on its triple day and then none at
/// the weekend.
fn nights(from: i64, until: i64, offset: i64, triple: Option<u8>) -> f64 {
    let day = |t: i64| t.saturating_add(offset).div_euclid(DAY_S);
    (day(from)..day(until))
        .map(|d| match ((d + 4).rem_euclid(7) as u8, triple) {
            (weekday, Some(t)) if weekday == t => 3.0,
            (0 | 6, Some(_)) => 0.0,
            _ => 1.0,
        })
        .sum()
}

impl Held {
    /// What it stood at, with `price` as the market's price then.
    fn worth(&self, snap: &AccountSnapshot, at: i64, price: f64, now: i64) -> Option<f64> {
        let spec = snap.specs.get(&self.symbol)?;
        let per_price = spec.tick_value / spec.tick_size;
        if !(per_price.is_finite() && per_price > 0.0 && price > 0.0) {
            return None;
        }
        let later = nights(
            at,
            self.until.min(now),
            snap.server_utc_offset_seconds.unwrap_or(0),
            spec.swap.and_then(|s| s.triple_day),
        );
        let swap = match spec.swap_per_lot_night(self.side) {
            _ if later == 0.0 => self.swap,
            Some(night) => self.swap - night * self.lots * later,
            // Not known how much of it came later. None of a charge is put before, which leaves the higher start.
            None => self.swap.max(0.0),
        };
        let worth = self.made - self.side.sign() * (self.price - price) * per_price * self.lots
            + swap
            + self.commission;
        worth.is_finite().then_some(worth)
    }
}

/// The market's price at `at` from its 15-minute candles: the one that opened then or, when the market was shut, the last
/// before. A gap with nothing after it may be missing history, so it is not taken for a shut market.
pub fn price_in(bars: &[Bar], at: i64) -> Option<f64> {
    let good = |v: f64| (v.is_finite() && v > 0.0).then_some(v);
    if let Some(b) = bars.iter().find(|b| b.time == at) {
        return good(b.open);
    }
    let before = bars.iter().filter(|b| b.time < at).max_by_key(|b| b.time)?;
    (at - before.time <= SHUT_S && bars.iter().any(|b| b.time > at))
        .then(|| good(before.close))
        .flatten()
}

/// The markets whose price at `at` is wanted.
pub fn wanted(book: Book, at: impl Into<At>) -> BTreeSet<String> {
    held_at(book, at.into())
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.symbol)
        .collect()
}

/// What the account stood at at `at`, open trades included. False: without them, because a price or a trade's record is
/// missing.
fn stood_at(book: Book, at: At, now: i64, price: impl Fn(&str) -> Option<f64>) -> (f64, bool) {
    let later: f64 = book
        .deals
        .iter()
        .filter(|d| at.then(d.time, d.ticket))
        .map(Deal::net)
        .sum::<f64>()
        + book
            .moves
            .iter()
            .filter(|m| at.then(m.time, m.ticket))
            .map(|m| m.amount)
            .sum::<f64>();
    let cash = book.snap.effective_balance() - later;
    let open = held_at(book, at).and_then(|held| {
        held.iter()
            .map(|h| h.worth(book.snap, at.time, price(&h.symbol)?, now))
            .sum::<Option<f64>>()
    });
    (cash + open.unwrap_or(0.0), open.is_some())
}

/// The same, or nothing for an account that was empty.
pub fn worth_at(
    book: Book,
    at: i64,
    now: i64,
    price: impl Fn(&str) -> Option<f64>,
) -> Option<(f64, bool)> {
    Some(stood_at(book, at.into(), now, price))
        .filter(|(worth, _)| worth.is_finite() && *worth > 0.0)
}

/// Where a day or a week started.
#[derive(Debug, Clone, PartialEq)]
pub struct Began {
    /// By amount: what the account is measured against in money.
    pub money: f64,
    /// By share: what the trader's percentages are measured against.
    pub share: f64,
    pub keep: Start,
    pub how: &'static str,
    /// What the account stood at when money moved is not known, so the share is on the safe side.
    pub rough: bool,
}

/// Where a day or week that began at `began` started. `first` is what was seen of it here, `how` what was known before.
pub fn start_of(
    book: Book,
    began: i64,
    now: i64,
    first: Start,
    how: Option<&str>,
    steps: &[Step],
    price: impl Fn(&str) -> Option<f64>,
) -> Option<Began> {
    let with = |s: Start| {
        (
            s.equity + put_in_since(book.moves, s.at),
            by_share(s.equity, steps, s.at),
        )
    };
    let settled = match how {
        Some(SEEN) => Some((first, SEEN)),
        Some(WORKED_OUT) => Some((first, WORKED_OUT)),
        _ => None,
    };
    let ((money, share), keep, how) = match settled {
        Some((s, how)) => (with(s), s, how),
        None => {
            let (equity, whole) = stood_at(book, began.into(), now, price);
            if !equity.is_finite() || equity < -0.5 {
                return None;
            }
            let then = Start {
                at: began - 1,
                equity,
            };
            if whole {
                (with(then), then, WORKED_OUT)
            } else {
                let (a, b) = (with(then), with(first));
                ((a.0.max(b.0), a.1.max(b.1)), first, ROUGH)
            }
        }
    };
    let rough = steps.iter().any(|s| s.time > keep.at && !s.whole);
    (money.is_finite() && money > 0.0 && share.is_finite()).then_some(Began {
        money,
        share,
        keep,
        how,
        rough,
    })
}

/// The account when everything about it was last explained. The next change is measured from here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub balance: f64,
    /// With credit.
    pub worth: f64,
    /// The newest line of the broker's history then.
    pub ticket: i64,
    /// Unix seconds.
    pub at: i64,
    /// Changes the broker's history never explained.
    #[serde(default)]
    pub unlisted: Vec<Unlisted>,
}

/// When the balance changed, by how much, and what the account stood at just before.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Unlisted {
    pub at: i64,
    pub amount: f64,
    pub before: f64,
}

/// What came of comparing the account with its history.
pub struct Explained {
    pub mark: Mark,
    /// Every deposit, credit and charge, those never listed among them.
    pub moves: Vec<MoneyMove>,
    /// The part of them that is new since the last time and is not a result.
    pub new: Vec<MoneyMove>,
    /// A change taken on the safe side just now, because the history never showed it.
    pub taken: Option<f64>,
    /// What the account stood at before those the history never listed, by their ticket.
    pub befores: BTreeMap<i64, f64>,
}

/// Smaller than this is rounding, or a swap on its way.
pub fn unexplained(worth: f64, by: f64) -> bool {
    by.abs() > (worth.abs() * 0.0005).max(0.5)
}

impl Unlisted {
    fn as_move(self) -> MoneyMove {
        // On the safe side: more than the trades explain is money put in, less is a loss. The broker gives no ticket below zero.
        MoneyMove {
            ticket: -self.at,
            time: self.at,
            amount: self.amount,
            kind: if self.amount > 0.0 {
                MoneyKind::Deposit
            } else {
                MoneyKind::Cost
            },
        }
    }
}

/// Whether the history explains what the account is worth now. Err: by how much it does not. `long`: it has been asked for
/// long enough, and this is when the change came and what the account stood at before; what is left is then taken on the
/// safe side.
pub fn explain(
    mark: Option<Mark>,
    snap: &AccountSnapshot,
    deals: &[Deal],
    listed: &[MoneyMove],
    now: i64,
    long: Option<(i64, Option<f64>)>,
) -> Result<Explained, f64> {
    let listed = &reversals(listed)[..];
    let newest = deals
        .iter()
        .map(|d| d.ticket)
        .chain(listed.iter().map(|m| m.ticket))
        .max()
        .unwrap_or(0);
    let first = mark.is_none();
    let (balance, worth) = (snap.balance, snap.effective_balance());
    let mut mark = mark.unwrap_or(Mark {
        balance,
        worth,
        ticket: newest,
        at: now,
        unlisted: vec![],
    });
    let mut new: Vec<MoneyMove> = listed
        .iter()
        .filter(|m| m.ticket > mark.ticket)
        .cloned()
        .collect();
    let mut taken = None;
    let mut befores = BTreeMap::new();
    if !first {
        let paid = |credit: bool| {
            new.iter()
                .filter(|m| credit || m.kind != MoneyKind::Credit)
                .map(|m| m.amount)
                .sum::<f64>()
        };
        let traded = deals
            .iter()
            .filter(|d| d.ticket > mark.ticket)
            .map(Deal::net)
            .sum::<f64>();
        // The balance, which never holds credit; and with it, for an account that trades on credit alone or a broker that
        // pays its bonus into the balance.
        let rests = [
            balance - mark.balance - traded - paid(false),
            balance - mark.balance - traded - paid(true),
            worth - mark.worth - traded - paid(true),
        ];
        let rest = if balance > 0.0 && mark.balance > 0.0 {
            rests[0]
        } else {
            rests[2]
        };
        let rest = if rests.iter().any(|r| !unexplained(worth, *r)) {
            0.0
        } else {
            rest
        };
        if unexplained(worth, rest) {
            // One from before that is listed now after all.
            if let Some(i) = mark
                .unlisted
                .iter()
                .position(|was| !unexplained(worth, rest + was.amount))
            {
                let was = mark.unlisted.remove(i);
                let undone = MoneyMove {
                    ticket: i64::MIN + was.at,
                    amount: -was.amount,
                    ..was.as_move()
                };
                befores.insert(undone.ticket, was.before + was.amount);
                new.push(undone);
            } else if let Some((at, before)) = long {
                let was = Unlisted {
                    at,
                    amount: rest,
                    before: before.unwrap_or(snap.equity - rest),
                };
                mark.unlisted.push(was);
                new.push(was.as_move());
                taken = Some(rest);
            } else {
                return Err(rest);
            }
        }
    }
    new.retain(|m| m.kind != MoneyKind::Cost);
    (mark.balance, mark.worth, mark.ticket, mark.at) =
        (balance, worth, mark.ticket.max(newest), now);
    mark.unlisted.retain(|u| now - u.at < 14 * 86_400);
    befores.extend(mark.unlisted.iter().map(|u| (-u.at, u.before)));
    let moves = listed
        .iter()
        .cloned()
        .chain(mark.unlisted.iter().map(|u| u.as_move()))
        .collect();
    Ok(Explained {
        mark,
        moves,
        new,
        taken,
        befores,
    })
}

/// When `reset`'s day that holds `now` (seconds) began.
pub fn guard_day_began(reset: talyon_propguard::DayReset, now: i64) -> i64 {
    let day = reset.day(now);
    let minute = now.div_euclid(60) * 60;
    (0..26 * 60)
        .map(|m| minute - m * 60)
        .find(|t| reset.day(*t - 60) != day)
        .unwrap_or(minute)
}

/// Prop guard's own days: its highest day's end moves with money paid in or out, and so does a start that was seen. One
/// that was not is worked out. False when that had to be done without a price.
pub fn move_guard(
    days: &mut talyon_propguard::GuardDays,
    reset: talyon_propguard::DayReset,
    unseen: bool,
    book: Book,
    new: &[MoneyMove],
    now: i64,
    price: impl Fn(&str) -> Option<f64>,
) -> bool {
    let (today, began) = (reset.day(now), guard_day_began(reset, now));
    let moved = |from: i64| {
        new.iter()
            .filter(|m| m.time >= from)
            .map(|m| m.amount)
            .sum::<f64>()
    };
    if days.high > 0.0 {
        days.high = (days.high + moved(i64::MIN)).max(0.0);
    }
    if !unseen {
        if days.day == today && days.start_equity > 0.0 && moved(began) != 0.0 {
            days.start_equity = (days.start_equity + moved(began)).max(1.0);
        }
        return true;
    }
    let Some((worth, whole)) = worth_at(book, began, now, price) else {
        return true;
    };
    let start = worth + put_in_since(book.moves, began - 1);
    // With no price, the higher of the two, which allows the smaller loss.
    let seen = if days.day == today && days.start_equity > 0.0 {
        days.start_equity
    } else {
        book.snap.equity
    };
    (days.day, days.reset, days.start_equity) =
        (today, reset, if whole { start } else { start.max(seen) });
    if days.balance <= 0.0 {
        days.balance = book.snap.effective_balance();
    }
    whole
}

/// What is said when the balance changed and the history never showed why. Changing a rule waits a day once the rule is a
/// day old, and that is said too: it must not sound like a way out at once.
pub fn unlisted_words(by: f64, balance: f64, currency: &str) -> String {
    let saw = format!(
        "Your balance went from {:.2} to {balance:.2} {currency} with no trade, deposit or withdrawal in your broker's history for the difference.",
        balance - by
    );
    let then = if by > 0.0 {
        "It is treated as a deposit, so it is not counted as profit."
    } else {
        "It is counted as a loss, in case it was one. If you took the money out, your loss rules may stop you when they should not."
    };
    format!(
        "{saw} {then} If your broker lists it later, this is put right by itself. You can change a rule under Rules; a change to a rule more than a day old starts 24 hours later."
    )
}

/// How the day's start is known, in words, for beside the figure.
pub fn start_words(
    how: Option<&str>,
    rough: bool,
    moves: &[MoneyMove],
    began: i64,
    currency: &str,
) -> String {
    let mut said = match how {
        Some(SEEN) => vec![],
        Some(ROUGH) => vec![
            "worked out, and set high because the price at midnight couldn't be read".to_string(),
        ],
        Some(_) => vec!["worked out from today's closed trades".into()],
        None => vec!["first seen part-way through today; closed trades haven't come in".into()],
    };
    if rough {
        said.push("the percentage from before money moved is worked out, on the safe side".into());
    }
    for (kind, came, went) in [
        (MoneyKind::Deposit, "a deposit", "a withdrawal"),
        (MoneyKind::Credit, "broker credit", "credit taken back"),
    ] {
        let today = || {
            moves
                .iter()
                .filter(move |m| m.kind == kind && m.time >= began)
                .map(|m| m.amount)
        };
        let (came_in, went_out) = (
            today().filter(|v| *v > 0.0).sum::<f64>(),
            -today().filter(|v| *v < 0.0).sum::<f64>(),
        );
        if came_in > 0.0 {
            said.push(format!(
                "{came} of {came_in:.2} {currency} today isn't counted as profit"
            ));
        }
        if went_out > 0.0 {
            said.push(format!(
                "{went} of {went_out:.2} {currency} today isn't counted as a loss"
            ));
        }
    }
    said.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Position, SwapTerms, SymbolSpec};

    /// A Wednesday, 00:00 UTC.
    const B: i64 = 20_600 * DAY_S;
    const NOW: i64 = B + 10 * 3_600;

    fn snap(balance: f64, positions: Vec<Position>) -> AccountSnapshot {
        let mut gold = SymbolSpec::xauusd();
        gold.swap = None;
        AccountSnapshot {
            equity: balance
                + positions
                    .iter()
                    .map(|p| p.profit + p.swap + p.commission)
                    .sum::<f64>(),
            balance,
            positions,
            specs: [("XAUUSD".to_string(), gold)].into(),
            server_utc_offset_seconds: Some(0),
            ..Default::default()
        }
    }
    fn per_price() -> f64 {
        let s = SymbolSpec::xauusd();
        s.tick_value / s.tick_size
    }
    fn deal(
        position_id: i64,
        time: i64,
        side: Side,
        entry: DealEntry,
        volume: f64,
        price: f64,
        profit: f64,
    ) -> Deal {
        Deal {
            ticket: time,
            order: 0,
            position_id,
            symbol: "XAUUSD".into(),
            side,
            entry,
            volume,
            price,
            profit,
            swap: 0.0,
            commission: 0.0,
            time,
            comment: String::new(),
        }
    }
    fn position(
        ticket: i64,
        side: Side,
        volume: f64,
        price_open: f64,
        time_open: i64,
        profit: f64,
    ) -> Position {
        Position {
            ticket,
            symbol: "XAUUSD".into(),
            side,
            volume,
            price_open,
            time_open,
            profit,
            ..Default::default()
        }
    }
    fn moved(time: i64, amount: f64, kind: MoneyKind) -> MoneyMove {
        MoneyMove {
            ticket: time,
            time,
            amount,
            kind,
        }
    }
    fn worth(
        s: &AccountSnapshot,
        deals: &[Deal],
        moves: &[MoneyMove],
        price: Option<f64>,
    ) -> (f64, bool) {
        let (v, whole) = worth_at(
            Book {
                snap: s,
                deals,
                moves,
            },
            B,
            NOW,
            |_| price,
        )
        .unwrap();
        ((v * 100.0).round() / 100.0, whole)
    }

    #[test]
    fn a_trade_held_over_midnight_is_worth_what_it_stood_at_then() {
        let k = per_price() * 0.1;
        // Bought or sold at 2,000 yesterday with 10,000 in the account; at midnight the price was 2,010, at the close 2,004.
        for (side, sign) in [(Side::Buy, 1.0), (Side::Sell, -1.0)] {
            let at_midnight = 10_000.0 + sign * 10.0 * k;
            let made = sign * 4.0 * k;
            // Closed today: a winner that gave some back lost money today, whatever it made in all, and the other way round.
            let out = [deal(
                1,
                B + 60,
                side.opposite(),
                DealEntry::Out,
                0.1,
                2_004.0,
                made,
            )];
            assert_eq!(
                worth(&snap(10_000.0 + made, vec![]), &out, &[], Some(2_010.0)),
                (at_midnight, true),
                "{side:?} closed"
            );
            // Still open.
            let s = snap(
                10_000.0,
                vec![position(1, side, 0.1, 2_000.0, B - 60, made)],
            );
            assert_eq!(
                worth(&s, &[], &[], Some(2_010.0)),
                (at_midnight, true),
                "{side:?} open"
            );
            // Half closed today, half still open.
            let half = [deal(
                1,
                B + 60,
                side.opposite(),
                DealEntry::Out,
                0.05,
                2_004.0,
                made / 2.0,
            )];
            let s = snap(
                10_000.0 + made / 2.0,
                vec![position(
                    1,
                    side,
                    0.05,
                    2_000.0,
                    B - 60,
                    sign * 7.0 * k / 2.0,
                )],
            );
            assert_eq!(
                worth(&s, &half, &[], Some(2_010.0)),
                (at_midnight, true),
                "{side:?} part closed"
            );
            // Without the price: the cash alone, and it says so.
            assert_eq!(worth(&s, &half, &[], None), (10_000.0, false));
        }
        // A trade opened today was not there at midnight, and needs no price.
        let today = [
            deal(2, B + 5, Side::Buy, DealEntry::In, 0.1, 2_000.0, 0.0),
            deal(2, B + 60, Side::Sell, DealEntry::Out, 0.1, 1_990.0, -100.0),
        ];
        assert_eq!(
            worth(&snap(9_900.0, vec![]), &today, &[], None),
            (10_000.0, true)
        );
    }

    #[test]
    fn swap_and_commission_count_only_as_far_as_they_had_come_by_then() {
        let mut p = position(1, Side::Buy, 0.1, 2_000.0, B - 60, 0.0);
        (p.swap, p.commission) = (-6.0, -1.0);
        let s = snap(10_000.0, vec![p.clone()]);
        // No night since: all of it was there.
        assert_eq!(worth(&s, &[], &[], Some(2_000.0)), (9_993.0, true));
        // The broker's midnight is 21:00 UTC... and has passed since. Its rate says what that night cost.
        let mut s = snap(10_000.0, vec![p]);
        s.server_utc_offset_seconds = Some(3 * 3_600);
        let later = |s: &AccountSnapshot, now: i64| {
            worth_at(
                Book {
                    snap: s,
                    deals: &[],
                    moves: &[],
                },
                B,
                now,
                |_| Some(2_000.0),
            )
            .unwrap()
            .0
        };
        // Not known how much of the swap came since: none of it is put before midnight.
        assert_eq!(later(&s, B + 22 * 3_600), 9_999.0);
        let gold = s.specs.get_mut("XAUUSD").unwrap();
        gold.swap = Some(SwapTerms {
            long_points: -20.0,
            short_points: 5.0,
            triple_day: Some(3),
        });
        let night = gold.swap_per_lot_night(Side::Buy).unwrap() * 0.1;
        let weekday = ((B / DAY_S) + 4).rem_euclid(7);
        let charged = if weekday == 3 { 3.0 } else { 1.0 };
        assert!((later(&s, B + 22 * 3_600) - (9_993.0 - night * charged)).abs() < 1e-9);
        assert_eq!(later(&s, B + 20 * 3_600), 9_993.0);
        // Friday's and the weekend's nights with a triple Wednesday: one, none, none.
        let friday = (0..7)
            .map(|d| B + d * DAY_S)
            .find(|t| (t / DAY_S + 4).rem_euclid(7) == 5)
            .unwrap();
        assert_eq!(
            (
                nights(friday, friday + 3 * DAY_S, 0, Some(3)),
                nights(friday, friday + 3 * DAY_S, 0, None)
            ),
            (1.0, 3.0)
        );
        assert_eq!(
            nights(friday - 4 * DAY_S, friday + 3 * DAY_S, 0, Some(3)),
            7.0
        );
    }

    #[test]
    fn one_position_added_to_or_turned_round_since_is_not_guessed() {
        let s = snap(
            10_000.0,
            vec![position(1, Side::Buy, 0.2, 2_005.0, B - 60, 0.0)],
        );
        assert_eq!(
            worth(
                &s,
                &[deal(1, B + 5, Side::Buy, DealEntry::In, 0.1, 2_010.0, 0.0)],
                &[],
                Some(2_000.0)
            ),
            (10_000.0, false)
        );
        assert!(
            !worth(
                &s,
                &[deal(
                    1,
                    B + 5,
                    Side::Sell,
                    DealEntry::InOut,
                    0.1,
                    2_010.0,
                    0.0
                )],
                &[],
                Some(2_000.0)
            )
            .1
        );
        // More came out than went in: some of it was there before.
        let more = [
            deal(3, B + 5, Side::Buy, DealEntry::In, 0.1, 2_000.0, 0.0),
            deal(3, B + 6, Side::Sell, DealEntry::Out, 0.3, 2_000.0, 0.0),
        ];
        assert!(!worth(&snap(10_000.0, vec![]), &more, &[], Some(2_000.0)).1);
    }

    #[test]
    fn a_deposit_is_no_profit_a_withdrawal_no_loss_and_a_charge_is_one() {
        let lost = [
            deal(1, B + 5, Side::Buy, DealEntry::In, 0.1, 2_000.0, 0.0),
            deal(1, B + 60, Side::Sell, DealEntry::Out, 0.1, 1_990.0, -400.0),
        ];
        let day = |balance: f64, moves: &[MoneyMove], first: Start, how: Option<&str>| {
            let s = snap(balance, vec![]);
            let book = Book {
                snap: &s,
                deals: &lost,
                moves,
            };
            let b = start_of(
                book,
                B,
                NOW,
                first,
                how,
                &steps_of(book, NOW, |_| None, |_, _| None),
                |_| None,
            )
            .unwrap();
            (b.money, b.keep, b.how)
        };
        let none = Start {
            at: NOW,
            equity: 1.0,
        };
        let seen = Start {
            at: B + 1,
            equity: 10_000.0,
        };
        // Each time 400 has been lost, however the start is known.
        for (amount, kind) in [
            (500.0, MoneyKind::Deposit),
            (-500.0, MoneyKind::Deposit),
            (300.0, MoneyKind::Credit),
            (-300.0, MoneyKind::Credit),
        ] {
            let moves = [moved(B + 100, amount, kind)];
            let balance = 9_600.0 + amount;
            for (first, how) in [(none, None), (seen, Some(SEEN))] {
                let (start, keep, _) = day(balance, &moves, first, how);
                assert_eq!(
                    (start, balance - start),
                    (10_000.0 + amount, -400.0),
                    "{amount} {kind:?} {how:?}"
                );
                assert_eq!(keep.equity, 10_000.0, "what is kept is the worth then");
                // Read again, and again after another deposit: never twice.
                let how = how.or(Some(WORKED_OUT));
                assert_eq!(day(balance, &moves, keep, how).0, start);
                let more = [moves[0].clone(), moved(B + 200, 50.0, MoneyKind::Deposit)];
                assert_eq!(day(balance + 50.0, &more, keep, how).0, start + 50.0);
            }
        }
        // A fee is part of the day's result.
        let fee = [moved(B + 100, -25.0, MoneyKind::Cost)];
        assert_eq!(day(9_575.0, &fee, none, None).0, 10_000.0);
        assert_eq!(day(9_575.0, &fee, seen, Some(SEEN)).0, 10_000.0);
        // Paid in before the day was seen: already in it.
        assert_eq!(
            day(
                9_600.0,
                &[moved(B - 5, 500.0, MoneyKind::Deposit)],
                seen,
                Some(SEEN)
            )
            .0,
            10_000.0
        );
    }

    /// The day's percentage as a rule reads it, with every payment worked out from the deals.
    fn percent(
        s: &AccountSnapshot,
        deals: &[Deal],
        moves: &[MoneyMove],
        price: Option<f64>,
    ) -> (f64, bool) {
        let moves = reversals(moves);
        let book = Book {
            snap: s,
            deals,
            moves: &moves,
        };
        let steps = steps_of(book, NOW, |_| None, |_, _| price);
        let b = start_of(
            book,
            B,
            NOW,
            Start {
                at: NOW,
                equity: s.equity,
            },
            None,
            &steps,
            |_| price,
        )
        .unwrap();
        (((s.equity / b.share - 1.0) * 1e6).round() / 1e4, b.rough)
    }
    fn closed(at: i64, profit: f64) -> [Deal; 2] {
        [
            deal(at, at - 1, Side::Buy, DealEntry::In, 0.1, 2_000.0, 0.0),
            deal(at, at, Side::Sell, DealEntry::Out, 0.1, 2_000.0, profit),
        ]
    }

    #[test]
    fn a_percentage_is_the_same_just_after_money_moves_and_counts_on_the_new_money_from_then_on() {
        use MoneyKind::{Credit, Deposit};
        let down = closed(B + 60, -400.0);
        // 10,000 at midnight, 400 lost, then money in, out, and credit.
        for (amount, kind) in [
            (10_000.0, Deposit),
            (-5_000.0, Deposit),
            (-9_600.0 + 0.5, Deposit),
            (3_000.0, Credit),
        ] {
            assert_eq!(
                percent(
                    &snap(9_600.0 + amount, vec![]),
                    &down,
                    &[moved(B + 100, amount, kind)],
                    None
                ),
                (-4.0, false),
                "{amount}"
            );
        }
        // Up 2%, 10,000 in, then 1% of the new money lost: 1.02 x 0.99.
        let deals = [closed(B + 60, 200.0), closed(B + 200, -202.0)].concat();
        assert_eq!(
            percent(
                &snap(19_998.0, vec![]),
                &deals,
                &[moved(B + 100, 10_000.0, Deposit)],
                None
            )
            .0,
            0.98
        );
        // Two in a day, with a loss between: 0.96 x 0.95, whichever way they are listed.
        let deals = [closed(B + 60, -400.0), closed(B + 150, -980.0)].concat();
        let two = [
            moved(B + 200, -3_620.0, Deposit),
            moved(B + 100, 10_000.0, Deposit),
        ];
        assert_eq!(percent(&snap(15_000.0, vec![]), &deals, &two, None).0, -8.8);
        // Taken all out and put in again later: still 4% down.
        assert_eq!(
            percent(
                &snap(5_000.0, vec![]),
                &down,
                &[
                    moved(B + 100, -9_600.0, Deposit),
                    moved(B + 200, 5_000.0, Deposit)
                ],
                None
            )
            .0,
            -4.0
        );
        // Two in the same second.
        assert_eq!(
            percent(
                &snap(10_600.0, vec![]),
                &down,
                &[
                    moved(B + 100, 500.0, Deposit),
                    MoneyMove {
                        ticket: 9_999_999_999,
                        ..moved(B + 100, 500.0, Deposit)
                    }
                ],
                None
            )
            .0,
            -4.0
        );
        // A new account's first money is where it started.
        assert_eq!(
            percent(
                &snap(9_600.0, vec![]),
                &closed(B + 160, -400.0),
                &[moved(B + 100, 10_000.0, Deposit)],
                None
            )
            .0,
            -4.0
        );
    }

    #[test]
    fn a_deposit_taken_back_leaves_the_day_as_it_was() {
        let down = closed(B + 60, -400.0);
        // As a withdrawal, and as the broker's own correction, which would otherwise read as a fee.
        for kind in [MoneyKind::Deposit, MoneyKind::Cost] {
            let moves = [
                moved(B + 100, 1_000.0, MoneyKind::Deposit),
                moved(B + 200, -1_000.0, kind),
            ];
            assert_eq!(
                percent(&snap(9_600.0, vec![]), &down, &moves, None),
                (-4.0, false),
                "{kind:?}"
            );
        }
        // A fee of another size is still a loss, and so is a second correction of the same one.
        let moves = [
            moved(B + 100, 1_000.0, MoneyKind::Deposit),
            moved(B + 200, -1_000.0, MoneyKind::Cost),
            moved(B + 300, -1_000.0, MoneyKind::Cost),
        ];
        assert_eq!(
            reversals(&moves).iter().map(|m| m.kind).collect::<Vec<_>>(),
            [MoneyKind::Deposit, MoneyKind::Deposit, MoneyKind::Cost]
        );
        assert_eq!(
            reversals(&[
                moved(B, 1_000.0, MoneyKind::Deposit),
                moved(B + 1, -999.0, MoneyKind::Cost)
            ])[1]
                .kind,
            MoneyKind::Cost
        );
    }

    #[test]
    fn money_moved_with_a_trade_open_is_measured_with_the_trade_at_its_price_then() {
        let k = per_price() * 0.1;
        // Bought today at 2,000 with 10,000; 4% down at 1,960 when the money came; now at 1,980. Sold: the other way round.
        for (side, sign) in [(Side::Buy, 1.0), (Side::Sell, -1.0)] {
            let opened = [deal(1, B + 50, side, DealEntry::In, 0.1, 2_000.0, 0.0)];
            for amount in [9_600.0, -4_800.0] {
                let s = snap(
                    10_000.0 + amount,
                    vec![position(1, side, 0.1, 2_000.0, B + 50, -20.0 * k)],
                );
                let moves = [moved(B + 100, amount, MoneyKind::Deposit)];
                // 200 of the 400 has come back, on 9,600 + amount.
                let want = ((0.96 * (1.0 + 200.0 / (9_600.0 + amount)) - 1.0) * 1e6).round() / 1e4;
                assert_eq!(
                    percent(&s, &opened, &moves, Some(2_000.0 - sign * 40.0)),
                    (want, false),
                    "{side:?} {amount}"
                );
                // Without that price: said, and never less strict than with it, nor than by amount.
                let (blind, rough) = percent(&s, &opened, &moves, None);
                let by_amount = ((s.equity / (10_000.0 + amount) - 1.0) * 1e6).round() / 1e4;
                assert!(
                    rough && blind <= by_amount,
                    "{side:?} {amount}: {blind} against {by_amount}"
                );
            }
        }
    }

    #[test]
    fn an_old_peak_is_carried_over_the_money_moved_since() {
        let day = |d: i64| B - d * DAY_S;
        let today = B / DAY_S;
        // 10,000 in, up to 12,000, down to 10,000, then 10,000 more: 16.7% below the peak before and after.
        let moves = [
            moved(day(9), 10_000.0, MoneyKind::Deposit),
            moved(day(3), 10_000.0, MoneyKind::Deposit),
        ];
        let deals = [closed(day(8), 2_000.0), closed(day(6), -2_000.0)].concat();
        assert!((highest_close(20_000.0, &deals, &moves, today) - 24_000.0).abs() < 1e-6);
        // Taken out instead.
        let moves = [
            moves[0].clone(),
            moved(day(3), -5_000.0, MoneyKind::Deposit),
        ];
        assert!((highest_close(5_000.0, &deals, &moves, today) - 6_000.0).abs() < 1e-6);
        // Today's high is not a day's end.
        assert_eq!(
            highest_close(
                10_500.0,
                &closed(B + 9, 500.0),
                &[moved(day(2), 10_000.0, MoneyKind::Deposit)],
                today
            ),
            10_000.0
        );
        assert_eq!(highest_close(10_000.0, &[], &[], today), 0.0);
    }

    #[test]
    fn without_the_price_the_start_that_allows_the_smaller_loss_is_used() {
        // Held over midnight and closed for 100 more than the cash had: the cash says 10,000.
        let out = [deal(
            1,
            B + 60,
            Side::Sell,
            DealEntry::Out,
            0.1,
            2_010.0,
            100.0,
        )];
        let s = snap(10_100.0, vec![]);
        for (first, start) in [(10_250.0, 10_250.0), (9_700.0, 10_000.0)] {
            let first = Start {
                at: B + 30,
                equity: first,
            };
            let got = start_of(
                Book {
                    snap: &s,
                    deals: &out,
                    moves: &[],
                },
                B,
                NOW,
                first,
                None,
                &[],
                |_| None,
            )
            .unwrap();
            assert_eq!(
                got,
                Began {
                    money: start,
                    share: start,
                    keep: first,
                    how: ROUGH,
                    rough: false
                }
            );
            // When the price comes after all, it is put right.
            assert_eq!(
                start_of(
                    Book {
                        snap: &s,
                        deals: &out,
                        moves: &[]
                    },
                    B,
                    NOW,
                    first,
                    Some(ROUGH),
                    &[],
                    |_| Some(2_000.0)
                )
                .unwrap()
                .how,
                WORKED_OUT
            );
        }
    }

    #[test]
    fn the_price_is_the_candle_that_opened_then_or_the_last_of_a_shut_market() {
        let bar = |time: i64, open: f64, close: f64| Bar {
            time,
            open,
            high: open.max(close),
            low: open.min(close),
            close,
            volume: 1.0,
        };
        assert_eq!(
            price_in(&[bar(B - CANDLE_S, 1.0, 2.0), bar(B, 3.0, 4.0)], B),
            Some(3.0)
        );
        assert_eq!(
            price_in(&[bar(B - 2 * DAY_S, 1.0, 2.0), bar(B + 3_600, 3.0, 4.0)], B),
            Some(2.0)
        );
        // Nothing since, too long ago, or no price at all.
        assert_eq!(price_in(&[bar(B - CANDLE_S, 1.0, 2.0)], B), None);
        assert_eq!(
            price_in(&[bar(B - 5 * DAY_S, 1.0, 2.0), bar(B + 3_600, 3.0, 4.0)], B),
            None
        );
        assert_eq!(
            (price_in(&[], B), price_in(&[bar(B, 0.0, 0.0)], B)),
            (None, None)
        );
    }

    #[test]
    fn deposits_and_credit_are_said_apart() {
        let moves = [
            moved(B + 1, 500.0, MoneyKind::Deposit),
            moved(B + 2, -200.0, MoneyKind::Deposit),
            moved(B + 3, 50.0, MoneyKind::Credit),
            moved(B + 4, -3.0, MoneyKind::Cost),
            moved(B - 1, 9.0, MoneyKind::Deposit),
        ];
        assert_eq!(
            start_words(Some(SEEN), false, &moves, B, "USD"),
            "a deposit of 500.00 USD today isn't counted as profit; a withdrawal of 200.00 USD today isn't counted as a loss; broker credit of 50.00 USD today isn't counted as profit"
        );
        assert_eq!(
            start_words(Some(WORKED_OUT), false, &[], B, "USD"),
            "worked out from today's closed trades"
        );
        assert_eq!(start_words(Some(SEEN), false, &[], B, "USD"), "");
        assert!(start_words(Some(ROUGH), false, &[], B, "USD").starts_with("worked out"));
    }
}
