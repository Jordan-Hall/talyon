//! Where the day and the week really started, for the trader's own loss rules, the limit on copied trades and prop guard.
//!
//! An engine that was running at midnight saw it. One that was off, new, or on another device did not, and until 1.3.8
//! took the first equity it saw for the start: a loss made before then was forgotten, and the rule let as much be lost
//! again. Now that start is worked out from the broker's closed trades, and until they have come in nobody is told that
//! the rule was checked. Closing and reducing trades never comes through here.

use crate::{
    day_worth::{
        At, Book, Explained, Mark, ROUGH, SEEN, SHUT_S, Start, Step, WORKED_OUT, by_share, explain,
        guard_day_began, minute_of, move_guard, price_in, start_of, start_words, steps_of,
        unexplained, wanted,
    },
    engine::{Engine, EngineError, now_ms},
    model::{AccountSnapshot, BrokerCommand, Deal, DealEntry, MoneyKind, MoneyMove},
    rulebook::{Event as RuleEvent, Metric, Who},
    transport::cached_deals::credit_changed,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::atomic::Ordering,
    time::Duration,
};

const DAY_MS: i64 = 86_400_000;
/// This close to midnight, on either side, the equity seen is the start.
const NEAR_MS: i64 = 2 * 60_000;
/// Not seen for longer than this, trades may have closed unseen.
const GAP_MS: i64 = 2 * 60_000;
/// How long the history may take before the trader is told that automatic trades are waiting.
const TELL_MS: i64 = 2 * 60_000;
/// One yes covers one order, sent again on the same market within this time and not by a double tap.
const AGAIN_MS: std::ops::RangeInclusive<i64> = 800..=120_000;

/// How long a price that did not come is left before it is asked for again.
const PRICE_AGAIN_MS: i64 = 5 * 60_000;
/// The furthest back the history is read to find money moved while nothing was running.
const BACK_S: i64 = 365 * 86_400;

/// The equity at `boundary`, when it was seen close enough to it. `last` is the sighting before this one.
pub(crate) fn seen_start(
    boundary: i64,
    now: i64,
    equity: f64,
    last: Option<(i64, f64)>,
) -> Option<f64> {
    if let Some((at, before)) = last
        && at < boundary
        && boundary - at <= NEAR_MS
    {
        return Some(before);
    }
    (0..=NEAR_MS).contains(&(now - boundary)).then_some(equity)
}

/// The trades that ended today: how many lost, and the runs since.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Ended {
    pub losses: u32,
    pub loss_run: u32,
    pub win_run: u32,
    pub last_loss: Option<i64>,
    pub last_loss_on: BTreeMap<String, i64>,
}

/// A trade closed in parts ends once, with all of it counted. `open` are those still running.
pub(crate) fn ended_today(deals: &[Deal], open: &HashSet<i64>, today: i64) -> Ended {
    let mut trades: BTreeMap<i64, (f64, i64, &str)> = BTreeMap::new();
    for d in deals {
        let t = trades.entry(d.position_id).or_insert((0.0, 0, &d.symbol));
        t.0 += d.net();
        if d.entry != DealEntry::In {
            t.1 = t.1.max(d.time);
        }
    }
    let mut done: Vec<_> = trades
        .into_iter()
        .filter(|(id, t)| t.1 >= today && !open.contains(id))
        .map(|(_, t)| t)
        .collect();
    done.sort_by_key(|t| t.1);
    done.into_iter()
        .fold(Ended::default(), |mut e, (money, at, symbol)| {
            if money < 0.0 {
                (e.losses, e.loss_run, e.win_run, e.last_loss) =
                    (e.losses + 1, e.loss_run + 1, 0, Some(at));
                e.last_loss_on.insert(symbol.to_string(), at);
            } else if money > 0.0 {
                (e.loss_run, e.win_run) = (0, e.win_run + 1);
            }
            e
        })
}

#[derive(Debug, Default)]
pub(crate) struct Watch {
    /// When the account was last read here, and what it was worth.
    last: Option<(i64, f64)>,
    /// Since when trades may have closed unseen. None: everything is known.
    waiting: Option<i64>,
    next_try: i64,
    told: bool,
    /// The market a trader was just told about, and when.
    asked: Option<(i64, String)>,
    /// The day, and prop guard's own, last looked at: the rest is only read when one of them changes.
    looked: Option<(i64, Option<i64>)>,
    /// Prop guard's day that began unseen.
    guard_day: Option<i64>,
    /// The account without its open profit, its balance, and the trades it had.
    cash: Option<(f64, f64, Vec<(i64, i64)>)>,
    /// When the balance changed with no trade beside it, until that is explained.
    jumped: Option<i64>,
    /// The changes seen with no trade beside them: when, how much, and the equity just before.
    jumps: Vec<(i64, f64, f64)>,
    /// Since when a price is awaited for what the account stood at when money moved.
    unpriced: Option<i64>,
    /// When to compare with the history next, with nobody waiting for it.
    look: Option<i64>,
    /// Since when the history has come and does not explain the balance.
    odd: Option<i64>,
    /// Since when nothing was connected (ms), until what the trades missed has been looked at, and when to look.
    away: Option<i64>,
    look_missed: i64,
    seen_saved: i64,
    /// Prices at the moments asked about, once read.
    prices: HashMap<(String, i64), f64>,
}

fn week_of(day: i64) -> i64 {
    (day + 3) / 7
}
fn week_began(day: i64) -> i64 {
    week_of(day) * 7 - 3
}

impl Engine {
    fn note(&self, key: &str, value: &str) {
        let _ = self.ledger.kv_set(key, value);
    }
    fn kept<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.noted(key)
            .and_then(|raw| serde_json::from_str(&raw).ok())
    }
    fn keep<T: Serialize>(&self, key: &str, value: &T) {
        if let Ok(raw) = serde_json::to_string(value) {
            self.note(key, &raw);
        }
    }
    /// The day and the week that hold `day`: where the start is, how it is known, what is kept of it, when it began.
    fn starts(day: i64) -> [(String, String, String, i64); 2] {
        let w = week_of(day);
        [
            (
                format!("day_start_equity:{day}"),
                format!("day_start_how:{day}"),
                format!("day_start_from:{day}"),
                day * 86_400,
            ),
            (
                format!("rule_week_start:{w}"),
                format!("week_start_how:{w}"),
                format!("week_start_from:{w}"),
                week_began(day) * 86_400,
            ),
        ]
    }
    fn noted(&self, key: &str) -> Option<String> {
        self.ledger
            .kv_get(key)
            .ok()
            .flatten()
            .filter(|v| !v.is_empty())
    }

    /// Every read of the account comes here first, before anything asks where the day started.
    pub(crate) fn watch_days(&self, snap: &AccountSnapshot, now: i64) {
        if !(snap.equity > 0.0) || snap.login == 0 {
            return;
        }
        let day = now.div_euclid(DAY_MS);
        let mut w = self.day_watch.lock().unwrap();
        let last = w.last;
        self.watch_money(&mut w, snap, now);
        if last.is_none_or(|(at, _)| now - at > GAP_MS) {
            w.away = last
                .map(|(at, _)| at)
                .or_else(|| self.noted("seen_at").and_then(|v| v.parse().ok()));
        }
        if now - w.seen_saved >= 30_000 {
            w.seen_saved = now;
            self.note("seen_at", &now.to_string());
        }
        let guard = self.settings.read().unwrap().prop_guard.clone();
        let looked = (day, guard.enabled.then(|| guard.day_reset.day(now / 1000)));
        if w.looked == Some(looked)
            && last.is_some_and(|(at, _)| (0..=GAP_MS).contains(&(now - at)))
        {
            w.last = Some((now, snap.equity));
            return;
        }
        w.looked = Some(looked);
        for (key, how, from, began) in Self::starts(day) {
            if self.noted(&key).is_none() {
                let began = began * 1000;
                let seen = seen_start(began, now, snap.equity, last);
                self.note(&key, &seen.unwrap_or(snap.equity).to_string());
                let at = match last {
                    Some((at, _)) if seen.is_some() && at < began && began - at <= NEAR_MS => at,
                    _ => now,
                };
                self.keep(
                    &from,
                    &Start {
                        at: at / 1000,
                        equity: seen.unwrap_or(snap.equity),
                    },
                );
                if seen.is_some() {
                    self.note(&how, SEEN);
                }
            }
        }
        // A peak from before this engine first saw the account is in the broker's history only.
        if self.noted("peak_from").is_none() {
            let new = self.noted("rule_equity_peak").is_none()
                && self.noted("modular_peak_equity").is_none();
            self.note("peak_from", &if new { 0 } else { now }.to_string());
        }
        if guard.enabled {
            let began = guard_day_began(guard.day_reset, now / 1000);
            let known = self
                .noted(&Self::guard_days_key(snap))
                .and_then(|raw| serde_json::from_str::<talyon_propguard::GuardDays>(&raw).ok())
                .is_some_and(|d| {
                    d.day == guard.day_reset.day(now / 1000) && d.reset == guard.day_reset
                });
            if !known && seen_start(began * 1000, now, snap.equity, None).is_none() {
                w.guard_day = Some(guard.day_reset.day(now / 1000));
                w.waiting.get_or_insert(now);
            }
        }
        if last.is_none_or(|(at, _)| now - at > GAP_MS) {
            (w.waiting, w.next_try, w.told) = (Some(now), 0, false);
            self.modular.hold_peak(snap.equity, now / 1000, false);
        }
        w.last = Some((now, snap.equity));
    }

    /// A change in the balance is a trade, or it is money put in, taken out or charged. Until the history says which, no
    /// new peak is taken from it, and with no trade beside it the loss rules wait as well.
    fn watch_money(&self, w: &mut Watch, snap: &AccountSnapshot, now: i64) {
        let mut trades: Vec<_> = snap
            .positions
            .iter()
            .map(|p| (p.ticket, (p.volume * 1e8).round() as i64))
            .collect();
        trades.sort_unstable();
        let worth = snap.effective_balance();
        let Some((was_worth, was_balance, had)) = w.cash.replace((worth, snap.balance, trades))
        else {
            return;
        };
        let paid = (snap.balance - was_balance).abs() > 0.005;
        if !paid && !credit_changed(worth, worth - was_worth) {
            return;
        }
        let alone = w.cash.as_ref().is_some_and(|(_, _, have)| *have == had);
        if alone {
            if let Some((_, before)) = w.last.filter(|(at, _)| (0..=GAP_MS).contains(&(now - at))) {
                w.jumps.push((
                    now / 1000,
                    if paid {
                        snap.balance - was_balance
                    } else {
                        worth - was_worth
                    },
                    before,
                ));
            }
            w.waiting.get_or_insert(now);
            w.next_try = 0;
            w.jumped.get_or_insert(now / 1000);
        }
        w.look = Some(now);
        self.modular.hold_peak(snap.equity, now / 1000, alone);
    }

    /// The balance has just changed with no trade beside it, and it is not yet known what that was.
    pub(crate) fn money_in_doubt(&self) -> bool {
        self.day_watch
            .lock()
            .unwrap()
            .jumped
            .is_some_and(|at| now_ms() - at * 1000 < TELL_MS)
    }

    /// Another account in the same records: nothing of the last one's may be measured against this one.
    pub(crate) fn forget_days(&self) {
        let day = now_ms().div_euclid(DAY_MS);
        for key in [
            "day_start_equity",
            "day_share_start",
            "day_start_how",
            "day_start_from",
            "day_money",
            "day_rough",
        ] {
            self.note(&format!("{key}:{day}"), "");
        }
        for key in [
            "rule_week_start",
            "week_share_start",
            "week_start_how",
            "week_start_from",
        ] {
            self.note(&format!("{key}:{}", week_of(day)), "");
        }
        for key in [
            "seen_at",
            "money_mark",
            "money_befores",
            "rule_equity_peak",
            "nn_losses",
            "nn_streak",
            "rule_win_streak",
            "nn_last_loss_ms",
        ] {
            self.note(key, "");
        }
        self.modular.forget_peaks(&self.ledger);
        self.note("peak_from", "0");
        *self.day_watch.lock().unwrap() = Watch::default();
    }

    pub(crate) fn days_wait(&self) -> bool {
        self.day_watch.lock().unwrap().waiting.is_some()
    }

    /// Reads the broker's closed trades, and the money moved, and puts right what was not seen. False when they did not
    /// come or do not explain the account yet.
    pub(crate) async fn settle_days(&self, within: Duration) -> bool {
        let Ok(_one) = self.day_settling.try_lock() else {
            return false;
        };
        if !self.days_wait() && self.day_watch.lock().unwrap().look.is_none() {
            return true;
        }
        let ends = tokio::time::Instant::now() + within;
        let now = now_ms();
        let day = now.div_euclid(DAY_MS);
        let mark: Option<Mark> = self.kept("money_mark");
        let from = (week_began(day) * 86_400).min((day - 1) * 86_400);
        let from = mark
            .as_ref()
            .map_or(from, |m| from.min(m.at - 86_400))
            .max(now / 1000 - BACK_S);
        let got = tokio::time::timeout(within, self.transport.deals(from, now / 1000 + 60)).await;
        let (Ok(Ok(deals)), Some(snap)) = (got, self.snapshot()) else {
            self.try_later();
            return false;
        };
        // A link that cannot show them leaves a change with nothing behind it, which is looked into below.
        let listed = self.transport.money_moves(from).unwrap_or_default();
        let (odd, jump) = {
            let w = self.day_watch.lock().unwrap();
            (
                w.odd,
                w.jumps
                    .last()
                    .copied()
                    .map(|(at, _, before)| (at, Some(before)))
                    .unwrap_or((w.jumped.unwrap_or(now / 1000), None)),
            )
        };
        // The history can be a moment behind the balance.
        let long = odd
            .is_some_and(|since| now - since >= TELL_MS)
            .then_some(jump);
        let known = match explain(mark, &snap, &deals, &listed, now / 1000, long) {
            Ok(known) => known,
            Err(_) => {
                let mut w = self.day_watch.lock().unwrap();
                if now - *w.odd.get_or_insert(now) >= 4_000 {
                    w.waiting.get_or_insert(now);
                }
                drop(w);
                self.try_later();
                return false;
            }
        };
        if let Some(by) = known.taken {
            self.warn_unlisted(by, &snap);
        }
        let (befores, wants) = self.known_befores(&known, week_began(day) * 86_400);
        self.read_prices(
            Book {
                snap: &snap,
                deals: &deals,
                moves: &known.moves,
            },
            &wants,
            now,
            ends,
        )
        .await;
        let steps = {
            let w = self.day_watch.lock().unwrap();
            steps_of(
                Book {
                    snap: &snap,
                    deals: &deals,
                    moves: &known.moves,
                },
                now / 1000,
                |m| befores.get(&m.ticket).copied(),
                |s, at| w.prices.get(&(s.to_string(), at)).copied(),
            )
        };
        // A peak is carried once, so a price for it is worth a short wait.
        if known
            .new
            .iter()
            .any(|m| steps.iter().any(|s| s.ticket == m.ticket && !s.whole))
        {
            let mut w = self.day_watch.lock().unwrap();
            if now - *w.unpriced.get_or_insert(now) < TELL_MS {
                w.waiting.get_or_insert(now);
                drop(w);
                self.try_later();
                return false;
            }
        }
        // Trades closed while the prices came are not in these deals.
        let unchanged = self.snapshot().is_some_and(|s| {
            s.login == snap.login && !unexplained(s.effective_balance(), s.balance - snap.balance)
        });
        if !unchanged {
            self.try_later();
            return false;
        }
        self.put_days_right(&snap, &deals, known, &steps, now);
        true
    }

    fn try_later(&self) {
        let mut w = self.day_watch.lock().unwrap();
        let now = now_ms();
        w.next_try = now
            + if w.waiting.is_some_and(|at| now - at > TELL_MS) {
                30_000
            } else {
                5_000
            };
        w.look = w.look.map(|_| w.next_try);
    }

    fn warn_unlisted(&self, by: f64, snap: &AccountSnapshot) {
        self.warn(crate::day_worth::unlisted_words(
            by,
            snap.balance,
            &snap.currency,
        ));
    }

    /// What the account is known to have stood at before each payment: seen here, or worked out before. And the payments
    /// it is still to be worked out for.
    fn known_befores(&self, known: &Explained, since: i64) -> (BTreeMap<i64, f64>, Vec<MoneyMove>) {
        let mut befores: BTreeMap<i64, f64> = self.kept("money_befores").unwrap_or_default();
        befores.extend(&known.befores);
        let mut jumps = self.day_watch.lock().unwrap().jumps.clone();
        for m in known
            .new
            .iter()
            .filter(|m| !known.befores.contains_key(&m.ticket))
        {
            // The same amount, at about the same time: the broker's clock may be a little off.
            let near = if m.kind == MoneyKind::Credit {
                (m.amount.abs() * 0.05).max(0.011)
            } else {
                0.011
            };
            if let Some(i) = jumps
                .iter()
                .position(|(at, by, _)| (by - m.amount).abs() <= near && (at - m.time).abs() <= 600)
            {
                befores.insert(m.ticket, jumps.remove(i).2);
            }
        }
        let wants = known.moves.iter().filter(|m| {
            m.kind != MoneyKind::Cost
                && !befores.contains_key(&m.ticket)
                && (m.time >= since || known.new.iter().any(|n| n.ticket == m.ticket))
        });
        let wants = wants.cloned().collect();
        (befores, wants)
    }

    /// The moments whose starts are still wanted, prop guard's own day among them.
    fn unknown_starts(&self, now: i64) -> Vec<i64> {
        let day = now.div_euclid(DAY_MS);
        let mut at: Vec<i64> = Self::starts(day)
            .into_iter()
            .filter(|(_, how, from, _)| {
                !matches!(self.noted(how).as_deref(), Some(SEEN))
                    && !(self.noted(how).as_deref() == Some(WORKED_OUT)
                        && self.noted(from).is_some())
            })
            .map(|s| s.3)
            .collect();
        if self.day_watch.lock().unwrap().guard_day.is_some() {
            at.push(guard_day_began(
                self.settings().prop_guard.day_reset,
                now / 1000,
            ));
        }
        at
    }

    /// The broker's own price at each wanted moment, for the trades that were open then.
    async fn read_prices(
        &self,
        book: Book<'_>,
        paid: &[MoneyMove],
        now: i64,
        ends: tokio::time::Instant,
    ) {
        let snap = book.snap;
        let starts = self
            .unknown_starts(now)
            .into_iter()
            .map(|at| (At::from(at), at));
        // The trades are those open at the second, the price is that of its minute.
        let missing: BTreeSet<(i64, String)> = starts
            .chain(paid.iter().map(|m| (At::from(m), minute_of(m.time))))
            .flat_map(|(at, minute)| wanted(book, at).into_iter().map(move |s| (minute, s)))
            .collect();
        for (at, symbol) in missing {
            let key = (symbol.clone(), at);
            if self.day_watch.lock().unwrap().prices.contains_key(&key) {
                continue;
            }
            // No price since: the market is shut, and the last one stands.
            let still = snap
                .quotes
                .get(&symbol)
                .filter(|q| {
                    q.bid > 0.0 && q.time_ms <= at * 1000 && at * 1000 - q.time_ms <= SHUT_S * 1000
                })
                .map(|q| q.bid);
            let mut price = still;
            let tf = if at % crate::day_worth::CANDLE_S == 0 {
                crate::candles::Timeframe::M15
            } else {
                crate::candles::Timeframe::M1
            };
            for (back, on) in [(3_600, 7_200), (SHUT_S, 2 * 86_400)] {
                if price.is_some() {
                    break;
                }
                let to = (at + on).min(now / 1000);
                match tokio::time::timeout_at(
                    ends,
                    self.transport.history(&symbol, tf, at - back, to),
                )
                .await
                {
                    Ok(Ok(bars)) => price = price_in(&bars, at),
                    _ => break,
                }
            }
            if let Some(price) = price {
                self.day_watch.lock().unwrap().prices.insert(key, price);
            }
        }
    }

    fn put_days_right(
        &self,
        snap: &AccountSnapshot,
        deals: &[Deal],
        known: Explained,
        steps: &[Step],
        now: i64,
    ) {
        let Explained {
            mark,
            moves,
            new,
            befores,
            ..
        } = known;
        let day = now.div_euclid(DAY_MS);
        let book = Book {
            snap,
            deals,
            moves: &moves,
        };
        let prices = self.day_watch.lock().unwrap().prices.clone();
        let mut again = false;
        for (key, how, from, began) in Self::starts(day) {
            let was = self.noted(&how);
            let kept: Option<Start> = self.kept(&from);
            // Before 1.3.9 only the figure was kept, and one that was worked out may have a deposit in it.
            let was = was.filter(|w| w != WORKED_OUT || kept.is_some());
            let first = kept.unwrap_or_else(|| Start {
                at: if was.as_deref() == Some(SEEN) {
                    began - 1
                } else {
                    now / 1000
                },
                equity: self
                    .noted(&key)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(snap.equity),
            });
            let price = |s: &str| prices.get(&(s.to_string(), began)).copied();
            let Some(b) = start_of(book, began, now / 1000, first, was.as_deref(), steps, price)
            else {
                continue;
            };
            self.note(&key, &b.money.to_string());
            self.note(&how, b.how);
            self.keep(&from, &b.keep);
            let is_day = key.starts_with("day_");
            self.note(
                &if is_day {
                    format!("day_share_start:{day}")
                } else {
                    format!("week_share_start:{}", week_of(day))
                },
                &b.share.to_string(),
            );
            if is_day {
                self.note(&format!("day_rough:{day}"), if b.rough { "1" } else { "" });
            }
            again |= b.how == ROUGH || b.rough;
        }
        let today: Vec<&MoneyMove> = moves
            .iter()
            .filter(|m| m.time >= day * 86_400 && m.kind != MoneyKind::Cost)
            .collect();
        self.keep(&format!("day_money:{day}"), &today);
        // Those just taken back were never listed, so what they stood at is known from when they were taken.
        let mut fresh: Vec<Step> = new
            .iter()
            .filter_map(|m| {
                steps
                    .iter()
                    .find(|s| s.ticket == m.ticket)
                    .cloned()
                    .or_else(|| {
                        befores.get(&m.ticket).map(|b| Step {
                            ticket: m.ticket,
                            time: m.time,
                            amount: m.amount,
                            before: *b,
                            whole: true,
                        })
                    })
            })
            .collect();
        fresh.sort_by_key(|s| (s.time, s.ticket));
        // A high held back began after the change it was seen with, give or take the broker's clock.
        let from = |at: Option<i64>| at.map_or(i64::MIN, |at| at + 60);
        self.modular.release_peak(
            &self.ledger,
            |v, at| {
                v + new
                    .iter()
                    .filter(|m| m.time > from(at))
                    .map(|m| m.amount)
                    .sum::<f64>()
            },
            |v, at| by_share(v, &fresh, from(at)),
        );
        self.move_daily_target(&fresh);
        let mut kept: BTreeMap<i64, f64> = self.kept("money_befores").unwrap_or_default();
        kept.extend(
            steps
                .iter()
                .filter(|s| s.whole)
                .map(|s| (s.ticket, s.before)),
        );
        while kept.len() > 300 {
            kept.pop_first();
        }
        self.keep("money_befores", &kept);
        self.keep("money_mark", &mark);
        let open: HashSet<i64> = snap.positions.iter().map(|p| p.ticket).collect();
        let e = ended_today(deals, &open, day * 86_400);
        let (losses, _) = self.losses_today();
        // Never fewer than were seen here.
        if e.losses >= losses {
            self.note("nn_losses", &format!("{day}:{}", e.losses));
            self.note("nn_streak", &format!("{day}:{}", e.loss_run));
            self.note("rule_win_streak", &format!("{day}:{}", e.win_run));
        }
        let later = |key: &str, at: i64| {
            if self
                .noted(key)
                .and_then(|v| v.parse::<f64>().ok())
                .is_none_or(|v| (v as i64) < at * 1000)
            {
                self.note(key, &(at * 1000).to_string());
            }
        };
        if let Some(at) = e.last_loss {
            later("nn_last_loss_ms", at);
        }
        for (symbol, at) in &e.last_loss_on {
            later(&crate::engine::rulebook_engine::last_loss_key(symbol), *at);
        }
        let reset = self.settings().prop_guard.day_reset;
        let (guard_day, began) = (reset.day(now / 1000), guard_day_began(reset, now / 1000));
        let key = Self::guard_days_key(snap);
        let mut days: talyon_propguard::GuardDays = self.kept(&key).unwrap_or_default();
        let before = days;
        let unseen = self.day_watch.lock().unwrap().guard_day.take() == Some(guard_day);
        if !move_guard(&mut days, reset, unseen, book, &new, now / 1000, |s| {
            prices.get(&(s.to_string(), began)).copied()
        }) {
            self.day_watch.lock().unwrap().guard_day = Some(guard_day);
            again = true;
        }
        if days != before {
            self.keep(&key, &days);
        }
        let mut w = self.day_watch.lock().unwrap();
        (w.waiting, w.asked, w.jumped, w.odd, w.unpriced) = (None, None, None, None, None);
        w.jumps.clear();
        w.look = again.then_some(now + PRICE_AGAIN_MS);
    }

    /// The highest day's end in the broker's history, for an engine that is new to the account. Never lowers a peak that was seen.
    pub(crate) fn peak_from_history(&self, closes: impl IntoIterator<Item = f64>) {
        if self.noted("peak_from").as_deref() != Some("0") {
            return;
        }
        let best = closes
            .into_iter()
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        self.modular.rule_peak_from_history(&self.ledger, best);
        self.note("peak_from", &now_ms().to_string());
    }

    pub(crate) fn peak_waits(&self) -> bool {
        self.noted("peak_from").as_deref() == Some("0")
    }

    /// Why a loss rule of theirs cannot be checked for this order yet, or none. `own`: placed by hand.
    pub(crate) fn unchecked_rule(&self, own: bool) -> Option<String> {
        let waits = self.days_wait();
        // Money moved since then moves the peak too.
        let peak = self.peak_waits() || waits;
        if !waits && !peak {
            return None;
        }
        let today = "today's closed trades haven't come in";
        let why =
            |name: &str, what: &str| Some(format!("Your {name} can't be checked yet: {what}."));
        let rules = self.rulebook().rules;
        let mine = rules.iter().filter(|r| {
            r.when.event == RuleEvent::Entry
                && !matches!((r.when.who, own), (Who::Own, false) | (Who::Auto, true))
        });
        let found = mine
            .filter_map(|r| match r.limit.metric {
                Metric::DayPnlPct if waits => why("daily loss rule", today),
                Metric::WeekPnlPct if waits => why(
                    "weekly loss rule",
                    "this week's closed trades haven't come in",
                ),
                Metric::LossesDay | Metric::LossStreak | Metric::WinStreak if waits => {
                    why("rule about losing or winning trades", today)
                }
                Metric::MinutesSinceLoss | Metric::MinutesSinceLossSymbol if waits => {
                    why("rule about waiting after a loss", today)
                }
                Metric::DrawdownPct if peak => why(
                    "rule about falling from your peak",
                    "your past trades haven't come in",
                ),
                _ => None,
            })
            .next();
        let s = self.settings();
        found
            .or_else(|| {
                (waits && s.prop_guard.enabled && s.prop_guard.max_daily_loss_pct > 0.0)
                    .then(|| why("Account Guardian daily limit", today))
                    .flatten()
            })
            .or_else(|| {
                (waits && s.prop_guard.enabled && s.prop_guard.max_total_drawdown_pct > 0.0)
                    .then(|| why("Account Guardian drawdown limit", today))
                    .flatten()
            })
            .or_else(|| {
                (waits && !own && s.signal_daily_loss_pct > 0.0)
                    .then(|| why("daily loss limit for automatic trades", today))
                    .flatten()
            })
    }

    /// Gives the history a moment to come before an order that one of these rules is about.
    pub(crate) async fn wait_for_days(&self, own: bool) {
        let until = now_ms() + if own { 2_000 } else { 10_000 };
        while self.days_wait() && self.unchecked_rule(own).is_some() && now_ms() < until {
            if !self
                .settle_days(Duration::from_millis((until - now_ms()).max(1) as u64))
                .await
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }

    /// An order by hand is held once and told why; sent again on the same market, it goes. An automatic one waits.
    pub(crate) fn hold_unchecked(
        &self,
        cmd: &BrokerCommand,
        own: bool,
        only_look: bool,
    ) -> Result<(), EngineError> {
        let Some(why) = self.unchecked_rule(own) else {
            return Ok(());
        };
        if !own {
            return Err(EngineError::Invalid(format!(
                "{why} Automatic trades wait until they do."
            )));
        }
        let symbol = cmd.symbol().unwrap_or_default().to_string();
        let now = now_ms();
        let mut w = self.day_watch.lock().unwrap();
        w.next_try = 0;
        if w.asked
            .as_ref()
            .is_some_and(|(at, on)| *on == symbol && AGAIN_MS.contains(&(now - at)))
        {
            if !only_look {
                w.asked = None;
            }
            return Ok(());
        }
        w.asked = Some((now, symbol));
        Err(EngineError::Invalid(format!(
            "{why} Nothing was sent. Send it again to place it anyway."
        )))
    }

    /// Beside the other loops: keeps asking for the history while it is wanted, and says so once when it does not come.
    pub(crate) async fn settle_loop(&self) {
        loop {
            let now = now_ms();
            let (due, late) = {
                let w = self.day_watch.lock().unwrap();
                (
                    w.waiting.is_some() && now >= w.next_try || w.look.is_some_and(|at| now >= at),
                    !w.told && w.odd.is_none() && w.waiting.is_some_and(|at| now - at > TELL_MS),
                )
            };
            if due && self.transport_up.load(Ordering::SeqCst) {
                self.settle_days(Duration::from_secs(45)).await;
            }
            if late && self.days_wait() {
                self.day_watch.lock().unwrap().told = true;
                if let Some(why) = self.unchecked_rule(false) {
                    self.warn(format!("{why} Automatic trades are waiting. It keeps trying; reconnect the account to try again now."));
                }
            }
            let missed = {
                let w = self.day_watch.lock().unwrap();
                w.away.filter(|_| now >= w.look_missed)
            };
            if let Some(since) = missed
                && self.transport_up.load(Ordering::SeqCst)
            {
                let looked = self.missed_partials(since).await;
                let mut w = self.day_watch.lock().unwrap();
                w.look_missed = now_ms() + 15_000;
                if looked && w.away == Some(since) {
                    w.away = None;
                }
            }
            if now / 1000 % 5 == 0 {
                self.tell_plans();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// How today's start is known, for beside the figure.
    pub(crate) fn day_start_note(&self) -> String {
        let day = now_ms().div_euclid(DAY_MS);
        let moves: Vec<MoneyMove> = self.kept(&format!("day_money:{day}")).unwrap_or_default();
        let currency = self.snapshot().map(|s| s.currency).unwrap_or_default();
        start_words(
            self.noted(&format!("day_start_how:{day}")).as_deref(),
            self.noted(&format!("day_rough:{day}")).is_some(),
            &moves,
            day * 86_400,
            &currency,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        candles::BarStore,
        engine::{ArmAck, MutateRequest},
        ledger::Ledger,
        model::{Position, Side},
        rulebook::{Action, Limit, Op, Rule, When, Window},
        settings::Settings,
        transport::sim::SimTransport,
    };
    use std::sync::Arc;

    const MIDNIGHT: i64 = 20_600 * DAY_MS;
    const HOUR: i64 = 3_600_000;

    fn deal(position_id: i64, time: i64, entry: DealEntry, profit: f64) -> Deal {
        Deal {
            ticket: time,
            order: 0,
            position_id,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            entry,
            volume: 0.1,
            price: 1.0,
            profit,
            swap: 0.0,
            commission: 0.0,
            time,
            comment: String::new(),
        }
    }

    #[test]
    fn a_start_counts_as_seen_only_within_two_minutes_of_midnight() {
        let at = |now: i64, last: Option<(i64, f64)>| {
            seen_start(
                MIDNIGHT,
                MIDNIGHT + now,
                900.0,
                last.map(|(t, v)| (MIDNIGHT + t, v)),
            )
        };
        // Running across midnight: the last figure before it.
        assert_eq!(at(1_000, Some((-1_000, 950.0))), Some(950.0));
        assert_eq!(at(119_000, None), Some(900.0));
        // Asleep since a minute before: that is still the start, whenever it wakes.
        assert_eq!(at(9 * HOUR, Some((-60_000, 950.0))), Some(950.0));
        // Off since the evening, or new at nine in the morning.
        assert_eq!(
            (
                at(9 * HOUR, Some((-3 * HOUR, 950.0))),
                at(9 * HOUR, None),
                at(121_000, None)
            ),
            (None, None, None)
        );
    }

    #[test]
    fn weeks_begin_on_monday() {
        for day in [
            20_454, /* Thu 1 Jan 2026 */
            20_600, 20_819, /* Fri 1 Jan 2027 */
        ] {
            let monday = week_began(day);
            assert!(
                (0..7).contains(&(day - monday))
                    && (monday + 3) % 7 == 0
                    && week_of(monday) == week_of(day)
                    && week_of(monday - 1) != week_of(day)
            );
        }
    }

    #[test]
    fn a_change_in_the_balance_is_a_trade_a_listed_payment_or_unexplained() {
        let t = MIDNIGHT / 1000;
        let account = |balance: f64, credit: f64| AccountSnapshot {
            balance,
            equity: balance + credit,
            ..Default::default()
        };
        let paid = |ticket: i64, amount: f64, kind: MoneyKind| MoneyMove {
            ticket,
            time: ticket,
            amount,
            kind,
        };
        let old = [deal(1, t, DealEntry::Out, -30.0)];
        let mark = explain(
            None,
            &account(1_000.0, 0.0),
            &old,
            &[paid(t - 5, 700.0, MoneyKind::Deposit)],
            t,
            None,
        )
        .ok()
        .unwrap();
        // The first look explains nothing away: an update does not move an old peak.
        assert!(mark.new.is_empty() && mark.mark.ticket == t);
        let mark = mark.mark;
        let now = [old[0].clone(), deal(2, t + 9, DealEntry::Out, -40.0)];
        // A trade, a deposit and a fee, all listed.
        let listed = [
            paid(t + 10, 500.0, MoneyKind::Deposit),
            paid(t + 11, -5.0, MoneyKind::Cost),
        ];
        let e = explain(
            Some(mark.clone()),
            &account(1_455.0, 0.0),
            &now,
            &listed,
            t + 20,
            None,
        )
        .ok()
        .unwrap();
        assert_eq!(e.new, listed[..1]);
        // Asked again: nothing is new.
        assert!(
            explain(
                Some(e.mark),
                &account(1_455.0, 0.0),
                &now,
                &listed,
                t + 30,
                None
            )
            .ok()
            .unwrap()
            .new
            .is_empty()
        );
        // Credit, apart from the balance or in it.
        for (balance, credit) in [(960.0, 100.0), (1_060.0, 0.0)] {
            assert_eq!(
                explain(
                    Some(mark.clone()),
                    &account(balance, credit),
                    &now,
                    &[paid(t + 10, 100.0, MoneyKind::Credit)],
                    t + 20,
                    None
                )
                .ok()
                .unwrap()
                .new
                .len(),
                1
            );
        }
        // Not listed.
        assert_eq!(
            explain(
                Some(mark.clone()),
                &account(1_460.0, 0.0),
                &now,
                &[],
                t + 20,
                None
            )
            .err(),
            Some(500.0)
        );
        // Long enough: taken as a deposit. Then listed after all, it counts once.
        let taken = explain(
            Some(mark.clone()),
            &account(1_460.0, 0.0),
            &now,
            &[],
            t + 20,
            Some((t + 10, Some(960.0))),
        )
        .ok()
        .unwrap();
        assert_eq!(
            (taken.taken, taken.new.len(), taken.moves[0].kind),
            (Some(500.0), 1, MoneyKind::Deposit)
        );
        let late = taken.mark;
        // Less than the trades explain is a loss, and moves nothing.
        let lost = explain(
            Some(mark.clone()),
            &account(460.0, 0.0),
            &now,
            &[],
            t + 20,
            Some((t + 10, None)),
        )
        .ok()
        .unwrap();
        assert_eq!(
            (lost.taken, lost.new.len(), lost.moves[0].kind),
            (Some(-500.0), 0, MoneyKind::Cost)
        );
        let e = explain(
            Some(late),
            &account(1_460.0, 0.0),
            &now,
            &[paid(t + 12, 500.0, MoneyKind::Deposit)],
            t + 40,
            None,
        )
        .ok()
        .unwrap();
        assert_eq!(
            (
                e.new.iter().map(|m| m.amount).sum::<f64>(),
                e.moves.len(),
                e.mark.unlisted.len()
            ),
            (0.0, 1, 0)
        );
    }

    #[test]
    fn todays_losing_trades_are_counted_whole_and_in_order() {
        let t = MIDNIGHT / 1000;
        let deals = [
            deal(1, t - 90, DealEntry::In, -1.0),
            deal(1, t + 10, DealEntry::Out, 5.0),
            deal(1, t + 20, DealEntry::Out, -20.0), // one loss, in two parts
            deal(2, t + 5, DealEntry::In, 0.0),
            deal(2, t + 30, DealEntry::Out, 8.0),
            deal(3, t + 31, DealEntry::In, 0.0),
            deal(3, t + 40, DealEntry::Out, -3.0),
            deal(4, t + 41, DealEntry::In, 0.0),
            deal(4, t + 50, DealEntry::Out, -9.0), // part closed, still running
            deal(5, t - 80, DealEntry::In, 0.0),
            deal(5, t - 10, DealEntry::Out, -7.0), // yesterday
        ];
        let e = ended_today(&deals, &HashSet::from([4]), t);
        assert_eq!(
            (e.losses, e.loss_run, e.win_run, e.last_loss),
            (2, 1, 0, Some(t + 40))
        );
        assert_eq!(ended_today(&[], &HashSet::new(), t), Ended::default());
    }

    #[test]
    fn prop_guards_day_begins_on_its_own_clock() {
        use talyon_propguard::DayReset;
        // 28 May 2026, 12:00 UTC. Summer time on both sides.
        let noon = 20_601 * 86_400 + 12 * 3_600;
        for (reset, back) in [
            (DayReset::Utc, 12),
            (DayReset::Prague, 14),
            (DayReset::Broker, 15),
            (DayReset::Chicago, 14),
        ] {
            assert_eq!(
                guard_day_began(reset, noon),
                noon - back * 3_600,
                "{reset:?}"
            );
        }
    }

    // ---- with an engine and a simulated broker ----

    async fn engine(
        sim: &SimTransport,
        ledger: &Arc<Ledger>,
        limit: Option<(Metric, Op, f64)>,
    ) -> Arc<Engine> {
        let mut s = Settings::default();
        s.transport = crate::settings::TransportConfig::Sim;
        ledger.activate_account(1, "Sim").unwrap();
        let e = Engine::new(
            "test",
            s,
            ledger.clone(),
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        e.refresh_snapshot().await.unwrap();
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        if let Some((metric, op, value)) = limit {
            e.rulebook_add(Rule {
                id: String::new(),
                note: String::new(),
                when: When {
                    event: metric.event(),
                    who: Who::All,
                    symbols: vec![],
                    days: vec![],
                    hours: None,
                },
                limit: Limit {
                    metric,
                    op,
                    value,
                    window: Window::Trade,
                },
                action: Action::Refuse,
                since_ms: 0,
                then: vec![],
            })
            .unwrap();
        }
        e
    }
    fn memory() -> Arc<Ledger> {
        Arc::new(Ledger::open_memory().unwrap())
    }
    fn market(id: &str) -> MutateRequest {
        MutateRequest {
            client_mutation_id: id.into(),
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.1,
                sl: 1_900.0,
                tp: 0.0,
                comment: String::new(),
            },
            risk_cash: None,
        }
    }
    /// An account that has just lost about 400 of 10,000 on one trade, as seen by an engine that watched it.
    async fn lost_four_percent() -> SimTransport {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2_000.0, 2_000.2, now_ms());
        let e = engine(&sim, &memory(), None).await;
        let ticket = {
            let r = e.mutate(market("seed")).await.unwrap();
            r.position.or(r.order).unwrap()
        };
        sim.push_tick("XAUUSD", 1_960.0, 1_960.2, now_ms());
        assert!(
            e.mutate(MutateRequest {
                client_mutation_id: "out".into(),
                command: BrokerCommand::ClosePosition {
                    ticket,
                    volume: None
                },
                risk_cash: None
            })
            .await
            .unwrap()
            .ok
        );
        sim
    }
    /// These use the real clock, where the first minutes of a day are a different case.
    fn just_after_midnight() -> bool {
        now_ms().rem_euclid(DAY_MS) < 5 * 60_000
    }
    fn why(r: Result<crate::model::BrokerResult, EngineError>) -> String {
        r.unwrap_err().to_string()
    }

    #[tokio::test]
    async fn a_reinstall_or_a_second_device_still_knows_what_was_lost_today() {
        if just_after_midnight() {
            return;
        }
        let sim = lost_four_percent().await;
        // Fresh records, first seen after the loss: a 3% rule used to pass here.
        let e = engine(&sim, &memory(), Some((Metric::DayPnlPct, Op::Min, -3.0))).await;
        assert!(
            (e.today_state().unwrap().start_equity - 9_600.0).abs() < 5.0,
            "before the trades have come in"
        );
        let refused = why(e.mutate(market("a")).await);
        assert!(
            refused.contains("the day is down 4.0%") && !refused.contains("can't be checked"),
            "{refused}"
        );
        let today = e.today_state().unwrap();
        assert!(
            (today.start_equity - 10_000.0).abs() < 1.0,
            "{}",
            today.start_equity
        );
        assert_eq!(
            (today.start_note.as_str(), today.losses),
            ("worked out from today's closed trades", 1)
        );
        // The week too, and the losing trades.
        for (metric, op, value, says) in [
            (Metric::WeekPnlPct, Op::Min, -3.0, "the week is down 4.0%"),
            (Metric::LossesDay, Op::Max, 0.0, ""),
        ] {
            let e = engine(&sim, &memory(), Some((metric, op, value))).await;
            let refused = why(e
                .one_click(MutateRequest {
                    client_mutation_id: "b".into(),
                    ..market("b")
                })
                .await);
            assert!(
                refused.contains(says) && !refused.contains("can't be checked"),
                "{metric:?}: {refused}"
            );
        }
        // A rule with room left lets it go.
        let e = engine(&sim, &memory(), Some((Metric::DayPnlPct, Op::Min, -8.0))).await;
        assert!(e.mutate(market("c")).await.unwrap().ok);
    }

    #[tokio::test]
    async fn a_phone_that_was_off_over_midnight_works_the_day_out_and_one_that_was_on_keeps_what_it_saw()
     {
        if just_after_midnight() {
            return;
        }
        let sim = lost_four_percent().await;
        let day = now_ms().div_euclid(DAY_MS);
        let ledger = memory();
        // Off since last night: only yesterday is in its records.
        ledger
            .kv_set(&format!("day_start_equity:{}", day - 1), "10500")
            .unwrap();
        let e = engine(&sim, &ledger, None).await;
        assert!(e.settle_days(Duration::from_secs(1)).await);
        assert!((e.today_state().unwrap().start_equity - 10_000.0).abs() < 1.0);
        // On at midnight with a losing trade held overnight: 9,700 was the true start. The sum would say 10,000 and stop it early.
        let ledger = memory();
        ledger
            .kv_set(&format!("day_start_equity:{day}"), "9700")
            .unwrap();
        ledger
            .kv_set(&format!("day_start_how:{day}"), SEEN)
            .unwrap();
        let e = engine(&sim, &ledger, Some((Metric::DayPnlPct, Op::Min, -3.0))).await;
        assert!(e.mutate(market("a")).await.unwrap().ok);
        assert_eq!(
            (
                e.today_state().unwrap().start_equity,
                e.today_state().unwrap().start_note.as_str()
            ),
            (9_700.0, "")
        );
        // Records from 1.3.7 do not say how the start was known, so it is worked out.
        let ledger = memory();
        ledger
            .kv_set(&format!("day_start_equity:{day}"), "9600")
            .unwrap();
        let e = engine(&sim, &ledger, None).await;
        assert!(e.settle_days(Duration::from_secs(1)).await);
        assert!((e.today_state().unwrap().start_equity - 10_000.0).abs() < 1.0);
    }

    #[tokio::test]
    async fn history_that_does_not_come_is_said_and_never_passes_by_itself() {
        let sim = lost_four_percent().await;
        sim.deals_time_out(true);
        let e = engine(&sim, &memory(), Some((Metric::DayPnlPct, Op::Min, -3.0))).await;
        let held = why(e.mutate(market("a")).await);
        assert!(held.contains("Your daily loss rule can't be checked yet: today's closed trades haven't come in. Nothing was sent. Send it again to place it anyway."), "{held}");
        // The ticket says so too, and it is no block.
        let line = e
            .rule_status("XAUUSD", true, 0.1, 1_900.0, 0.0, true)
            .remove(0);
        assert_eq!(
            (line.rule_id.as_str(), line.blocking, line.text.as_str()),
            (
                "unchecked",
                false,
                "Your daily loss rule can't be checked yet"
            )
        );
        // An automatic order never goes, however often it is sent.
        for id in ["st:x:XAUUSD:M15:1", "bkt-1-1"] {
            assert!(
                e.hold_unchecked(&market(id).command, false, false)
                    .unwrap_err()
                    .to_string()
                    .contains("Automatic trades wait until they do.")
            );
        }
        // Another market is another order; the same one, sent again, goes, once.
        let gold = market("b").command;
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(
            e.hold_unchecked(&gold, true, true).is_ok(),
            "looking does not use the yes up"
        );
        e.refresh_snapshot().await.unwrap();
        assert!(e.mutate(market("b")).await.unwrap().ok);
        e.refresh_snapshot().await.unwrap();
        assert!(why(e.mutate(market("c")).await).contains("can't be checked yet"));
        e.refresh_snapshot().await.unwrap();
        // Closing is never held.
        let ticket = e
            .snapshot()
            .unwrap()
            .positions
            .first()
            .map(|p: &Position| p.ticket);
        if let Some(ticket) = ticket {
            assert!(
                e.mutate(MutateRequest {
                    client_mutation_id: "x".into(),
                    command: BrokerCommand::ClosePosition {
                        ticket,
                        volume: None
                    },
                    risk_cash: None
                })
                .await
                .unwrap()
                .ok
            );
        }
        // It comes late: the rule is checked, and blocks.
        sim.deals_time_out(false);
        e.refresh_snapshot().await.unwrap();
        assert!(e.settle_days(Duration::from_secs(1)).await);
        if !just_after_midnight() {
            assert!(why(e.mutate(market("d")).await).contains("the day is down "));
        }
    }

    #[tokio::test]
    async fn without_such_a_rule_nobody_is_asked() {
        let sim = lost_four_percent().await;
        sim.deals_time_out(true);
        for limit in [None, Some((Metric::OpenTrades, Op::Max, 5.0))] {
            let e = engine(&sim, &memory(), limit).await;
            assert!(e.mutate(market("a")).await.unwrap().ok);
            assert!(e.hold_unchecked(&market("s").command, false, false).is_ok());
            // The limit on automatic trades holds those, and not a trade by hand.
            let mut s = e.settings();
            s.signal_daily_loss_pct = 3.0;
            e.update_settings(s).unwrap();
            assert!(
                e.hold_unchecked(&market("s").command, false, false)
                    .unwrap_err()
                    .to_string()
                    .contains("daily loss limit for automatic trades")
            );
            assert!(e.hold_unchecked(&market("h").command, true, false).is_ok());
        }
    }

    #[tokio::test]
    async fn prop_guard_works_its_own_day_out() {
        use talyon_propguard::DayReset;
        let sim = lost_four_percent().await;
        for reset in [DayReset::Utc, DayReset::Prague, DayReset::Chicago] {
            let now = now_ms() / 1000;
            if now - guard_day_began(reset, now) < 300 {
                continue;
            }
            let e = engine(&sim, &memory(), None).await;
            let mut s = e.settings();
            (
                s.prop_guard.enabled,
                s.prop_guard.day_reset,
                s.prop_guard.max_daily_loss_pct,
            ) = (true, reset, 3.0);
            e.update_settings(s).unwrap();
            e.refresh_snapshot().await.unwrap();
            assert!(e.settle_days(Duration::from_secs(1)).await);
            let start = e.guard_days(&e.snapshot().unwrap()).start_equity;
            assert!((start - 10_000.0).abs() < 1.0, "{reset:?}: {start}");
        }
    }

    #[tokio::test]
    async fn a_new_engine_takes_its_peak_from_history_and_an_older_one_keeps_what_it_saw() {
        let sim = lost_four_percent().await;
        let ledger = memory();
        let e = engine(&sim, &ledger, Some((Metric::DrawdownPct, Op::Max, 10.0))).await;
        assert!(e.settle_days(Duration::from_secs(1)).await);
        let held = why(e.mutate(market("a")).await);
        assert!(
            held.contains(
                "falling from your peak can't be checked yet: your past trades haven't come in"
            ),
            "{held}"
        );
        e.peak_from_history([9_000.0, 12_000.0, 10_000.0]);
        assert!(why(e.mutate(market("b")).await).contains("below its peak"));
        // Once known, later history changes nothing, and never lowers it.
        e.peak_from_history([50_000.0]);
        assert_eq!(e.modular.rule_peak_seen(), 12_000.0);
        // An engine updated from 1.3.7 has seen a peak: a year of history does not suddenly stop its owner.
        let ledger = memory();
        ledger.kv_set("rule_equity_peak", "9900").unwrap();
        let e = engine(&sim, &ledger, Some((Metric::DrawdownPct, Op::Max, 10.0))).await;
        assert!(e.settle_days(Duration::from_secs(1)).await);
        e.peak_from_history([12_000.0]);
        assert!(e.mutate(market("a")).await.unwrap().ok);
    }

    #[tokio::test]
    async fn another_account_in_the_same_records_starts_afresh() {
        let sim = lost_four_percent().await;
        let ledger = memory();
        let e = engine(&sim, &ledger, None).await;
        let day = now_ms().div_euclid(DAY_MS);
        ledger
            .kv_set(&format!("day_start_equity:{day}"), "50000")
            .unwrap();
        ledger.kv_set("rule_equity_peak", "60000").unwrap();
        e.forget_days();
        e.refresh_snapshot().await.unwrap();
        assert!(e.today_state().unwrap().start_equity < 10_001.0);
        assert!(e.days_wait() && e.peak_waits());
    }

    async fn settled(e: &Arc<Engine>) {
        e.refresh_snapshot().await.unwrap();
        assert!(e.settle_days(Duration::from_secs(2)).await);
    }
    fn high(e: &Engine) -> f64 {
        e.modular.peak_seen()
    }

    #[tokio::test]
    async fn money_paid_in_or_out_moves_the_starts_and_the_peak_and_is_never_a_result() {
        if just_after_midnight() {
            return;
        }
        for (amount, kind, says) in [
            (1_000.0, MoneyKind::Deposit, "a deposit of 1000.00 USD"),
            (-1_000.0, MoneyKind::Deposit, "a withdrawal of 1000.00 USD"),
            (500.0, MoneyKind::Credit, "broker credit of 500.00 USD"),
        ] {
            let sim = lost_four_percent().await;
            let ledger = memory();
            let e = engine(&sim, &ledger, None).await;
            settled(&e).await;
            let (start, peak) = (e.today_state().unwrap().start_equity, high(&e));
            sim.move_money(amount, kind, now_ms() / 1000, true);
            e.refresh_snapshot().await.unwrap();
            // Until the history has said what it was, the rules wait and no new peak is kept.
            assert!(e.days_wait() && e.money_in_doubt());
            assert_eq!(*e.modular.peak_equity.lock().unwrap(), peak);
            settled(&e).await;
            for _ in 0..2 {
                let today = e.today_state().unwrap();
                assert!(
                    (today.start_equity - start - amount).abs() < 0.01,
                    "{says}: {}",
                    today.start_equity
                );
                assert!(today.start_note.contains(says), "{}", today.start_note);
                assert!(
                    (high(&e) - peak - amount).abs() < 0.01,
                    "{says}: {}",
                    high(&e)
                );
                // Looked at again, it is not counted again.
                e.day_watch.lock().unwrap().look = Some(0);
                settled(&e).await;
            }
            // Nor after a restart.
            let e = engine(&sim, &ledger, None).await;
            settled(&e).await;
            assert!(
                (e.today_state().unwrap().start_equity - start - amount).abs() < 0.01
                    && (high(&e) - peak - amount).abs() < 0.01,
                "{says}, after a restart"
            );
        }
    }

    #[tokio::test]
    async fn a_deposit_made_while_the_app_was_off_is_no_profit_either() {
        if just_after_midnight() {
            return;
        }
        let sim = lost_four_percent().await;
        let ledger = memory();
        let e = engine(&sim, &ledger, None).await;
        settled(&e).await;
        let peak = high(&e);
        drop(e);
        sim.move_money(2_000.0, MoneyKind::Deposit, now_ms() / 1000, true);
        let e = engine(&sim, &ledger, Some((Metric::DayPnlPct, Op::Min, -3.0))).await;
        settled(&e).await;
        assert!((high(&e) - peak - 2_000.0).abs() < 0.01);
        // Down 4.0% before it was paid in, and after.
        assert!(why(e.mutate(market("a")).await).contains("the day is down 4.0%"));
    }

    #[tokio::test]
    async fn a_change_nobody_lists_is_said_and_taken_on_the_safe_side() {
        if just_after_midnight() {
            return;
        }
        for amount in [1_000.0, -1_000.0] {
            let sim = lost_four_percent().await;
            let e = engine(&sim, &memory(), Some((Metric::DayPnlPct, Op::Min, -90.0))).await;
            settled(&e).await;
            let (start, peak) = (e.today_state().unwrap().start_equity, high(&e));
            sim.move_money(amount, MoneyKind::Deposit, now_ms() / 1000, false);
            e.refresh_snapshot().await.unwrap();
            assert!(
                !e.settle_days(Duration::from_secs(1)).await,
                "it asks again first"
            );
            assert!(e.unchecked_rule(false).is_some());
            // Two minutes on.
            e.day_watch.lock().unwrap().odd = Some(now_ms() - TELL_MS - 1);
            settled(&e).await;
            let up = f64::max(amount, 0.0);
            assert!(
                (e.today_state().unwrap().start_equity - start - up).abs() < 0.01,
                "{amount}"
            );
            assert!((high(&e) - peak - up).abs() < 0.01, "{amount}");
            assert!(!e.days_wait());
        }
    }

    #[tokio::test]
    async fn trades_held_over_midnight_count_from_the_brokers_price_then() {
        if just_after_midnight() {
            return;
        }
        let began = now_ms().div_euclid(DAY_MS) * 86_400;
        let bar = |time: i64, open: f64| crate::model::Bar {
            time,
            open,
            high: open,
            low: open,
            close: open,
            volume: 1.0,
        };
        // Bought or sold yesterday at 2,000; at midnight 20 away; now 10 away. 0.1 lots of gold: 10 for each 1.00.
        for (side, stop) in [(Side::Buy, 1_900.0), (Side::Sell, 2_100.0)] {
            for won in [true, false] {
                for closed in [0.0, 0.05, 0.1] {
                    let sim = SimTransport::new(10_000.0);
                    sim.push_tick("XAUUSD", 2_000.0, 2_000.0, now_ms());
                    let e = engine(&sim, &memory(), None).await;
                    let mut order = market("seed");
                    order.command = BrokerCommand::Market {
                        symbol: "XAUUSD".into(),
                        side,
                        volume: 0.1,
                        sl: stop,
                        tp: 0.0,
                        comment: String::new(),
                    };
                    let ticket = {
                        let r = e.mutate(order).await.unwrap();
                        r.position.or(r.order).unwrap()
                    };
                    sim.backdate_position(ticket, began - 3_600);
                    let way = if won { side.sign() } else { -side.sign() };
                    let price = 2_000.0 + way * 10.0;
                    sim.push_tick("XAUUSD", price, price, now_ms());
                    if closed > 0.0 {
                        e.refresh_snapshot().await.unwrap();
                        assert!(
                            e.mutate(MutateRequest {
                                client_mutation_id: "out".into(),
                                command: BrokerCommand::ClosePosition {
                                    ticket,
                                    volume: (closed < 0.1).then_some(closed)
                                },
                                risk_cash: None
                            })
                            .await
                            .unwrap()
                            .ok
                        );
                    }
                    sim.set_history(
                        "XAUUSD",
                        vec![
                            bar(began - 900, 1.0),
                            bar(began, 2_000.0 + way * 20.0),
                            bar(began + 900, 1.0),
                        ],
                    );
                    let what = format!("{side:?} won {won} closed {closed}");
                    let fresh = engine(&sim, &memory(), None).await;
                    settled(&fresh).await;
                    let today = fresh.today_state().unwrap();
                    let stood = if won { 200.0 } else { -200.0 };
                    assert!(
                        (today.start_equity - 10_000.0 - stood).abs() < 0.01,
                        "{what}: {}",
                        today.start_equity
                    );
                    assert_eq!(
                        today.start_note, "worked out from today's closed trades",
                        "{what}"
                    );
                    // The price cannot be had: the higher of the cash and what was seen first, and it is said.
                    sim.history_time_out(true);
                    let blind = engine(&sim, &memory(), None).await;
                    settled(&blind).await;
                    let today = blind.today_state().unwrap();
                    let seen = blind.snapshot().unwrap().equity;
                    assert!(
                        (today.start_equity - seen.max(10_000.0)).abs() < 0.01,
                        "{what}: {}",
                        today.start_equity
                    );
                    assert!(
                        today.start_note.contains("worked out, and set high"),
                        "{what}"
                    );
                    // It comes later.
                    sim.history_time_out(false);
                    blind.day_watch.lock().unwrap().look = Some(0);
                    settled(&blind).await;
                    assert!(
                        (blind.today_state().unwrap().start_equity - 10_000.0 - stood).abs() < 0.01,
                        "{what}, later"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn the_adviser_never_calls_a_rule_kept_that_it_could_not_check() {
        if just_after_midnight() {
            return;
        }
        use crate::adviser::Verdict;
        let sim = lost_four_percent().await;
        sim.deals_time_out(true);
        let e = engine(&sim, &memory(), Some((Metric::DayPnlPct, Op::Min, -3.0))).await;
        let ask = |lots: f64, stop: f64| e.rule_advice("XAUUSD", true, lots, stop);
        let d = ask(0.1, 5.0);
        assert!(
            d.verdict == Verdict::Missing && d.sentence.starts_with("I can't say yet"),
            "{}",
            d.sentence
        );
        sim.deals_time_out(false);
        settled(&e).await;
        let d = ask(0.1, 5.0);
        assert!(
            d.verdict == Verdict::Block && d.sentence.contains("the day is down 4.0%"),
            "{}",
            d.sentence
        );
        // A market with no price, and an account with no rules.
        assert_eq!(
            e.rule_advice("EURUSD", true, 0.1, 0.0).verdict,
            Verdict::Missing
        );
        let e = engine(&sim, &memory(), None).await;
        assert_eq!(
            e.rule_advice("XAUUSD", true, 0.1, 5.0).verdict,
            Verdict::NotCoded
        );
        // One that is kept, and one it breaks.
        for (most, verdict) in [(2.0, Verdict::Allow), (0.1, Verdict::Block)] {
            let e = engine(&sim, &memory(), Some((Metric::RiskPct, Op::Max, most))).await;
            settled(&e).await;
            let d = e.rule_advice("XAUUSD", false, 0.1, 5.0);
            assert_eq!(d.verdict, verdict, "{}", d.sentence);
        }
        // Nothing was sent by asking.
        assert!(sim.snapshot_sync().positions.is_empty());
    }

    /// The day as a rule reads it, in percent, and how far below the peak.
    fn percents(e: &Engine) -> (f64, f64) {
        let equity = e.snapshot().unwrap().equity;
        let r = |v: f64| (v * 100.0).round() / 100.0;
        (
            r((equity / e.day_share_start(equity) - 1.0) * 100.0),
            r((1.0 - equity / e.modular.rule_peak_seen()) * 100.0),
        )
    }

    #[tokio::test]
    async fn a_tripped_percentage_rule_stays_tripped_whatever_is_paid_in_or_out() {
        if just_after_midnight() {
            return;
        }
        for (amount, off) in [
            (10_000.0, false),
            (-5_000.0, false),
            (10_000.0, true),
            (-5_000.0, true),
        ] {
            let sim = lost_four_percent().await;
            let ledger = memory();
            let mut e = engine(&sim, &ledger, Some((Metric::DayPnlPct, Op::Min, -3.0))).await;
            e.peak_from_history([12_000.0]);
            settled(&e).await;
            let before = percents(&e);
            assert_eq!(before, (-4.02, 20.02));

            sim.move_money(amount, MoneyKind::Deposit, now_ms() / 1000, true);
            if off {
                e = engine(&sim, &ledger, None).await;
            }
            settled(&e).await;
            assert_eq!(percents(&e), before, "{amount} off {off}");
            assert!(why(e.mutate(market("a")).await).contains("the day is down 4.0%"));
            // In money, 402 is what was lost.
            let today = e.today_state().unwrap();
            let equity = e.snapshot().unwrap().equity;
            assert!(
                (equity - today.start_equity + 402.0).abs() < 0.01
                    && (equity / today.share_start - 0.9598).abs() < 1e-6
            );
        }
    }
    #[tokio::test]
    async fn money_moved_while_a_trade_is_open_uses_the_equity_that_was_seen() {
        if just_after_midnight() {
            return;
        }
        for amount in [9_000.0, -4_000.0] {
            let sim = SimTransport::new(10_000.0);
            sim.push_tick("XAUUSD", 2_000.0, 2_000.0, now_ms());
            let e = engine(&sim, &memory(), None).await;
            settled(&e).await;
            assert!(e.mutate(market("open")).await.unwrap().ok);
            sim.push_tick("XAUUSD", 1_970.0, 1_970.0, now_ms());
            settled(&e).await;
            assert_eq!(percents(&e), (-3.0, 3.0));
            sim.move_money(amount, MoneyKind::Deposit, now_ms() / 1000, true);
            // No candle is needed for what was seen.
            sim.history_time_out(true);
            settled(&e).await;
            assert_eq!(percents(&e), (-3.0, 3.0), "{amount}");
            assert!(
                !e.today_state().unwrap().start_note.contains("safe side"),
                "{}",
                e.today_state().unwrap().start_note
            );
            // Back to the entry: the gain is on the new money.
            sim.push_tick("XAUUSD", 2_000.0, 2_000.0, now_ms());
            settled(&e).await;
            let want =
                ((0.97 * (1.0 + 300.0 / (9_700.0 + amount)) - 1.0) * 10_000.0).round() / 100.0;
            assert_eq!(percents(&e).0, want, "{amount}");
        }
    }

    #[tokio::test]
    async fn money_moved_while_off_with_a_trade_open_waits_for_the_price_then_takes_the_safe_side()
    {
        if just_after_midnight() {
            return;
        }
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2_000.0, 2_000.0, now_ms());
        let ledger = memory();
        let e = engine(&sim, &ledger, None).await;
        assert!(e.mutate(market("open")).await.unwrap().ok);
        settled(&e).await;
        drop(e);
        // Off: down to 1,960, money in, back to 1,980.
        let at = now_ms() / 1000;
        sim.push_tick("XAUUSD", 1_980.0, 1_980.0, now_ms());
        sim.move_money(9_600.0, MoneyKind::Deposit, at, true);
        let bar = |time: i64, open: f64| crate::model::Bar {
            time,
            open,
            high: open,
            low: open,
            close: open,
            volume: 1.0,
        };
        sim.history_time_out(true);
        let e = engine(&sim, &ledger, None).await;
        assert!(
            !e.settle_days(Duration::from_secs(1)).await && e.days_wait(),
            "a price is worth a short wait"
        );
        sim.history_time_out(false);
        sim.set_history("XAUUSD", vec![bar(minute_of(at), 1_960.0)]);
        settled(&e).await;
        // 0.96 kept, then 200 made on 19,200.
        assert_eq!(percents(&e).0, -3.0);
        // The same with no price for two minutes: the stricter of the ways, and it is said.
        let e = engine(&sim, &memory(), None).await;
        sim.history_time_out(true);
        e.day_watch.lock().unwrap().unpriced = Some(now_ms() - TELL_MS - 1);
        settled(&e).await;
        assert!(percents(&e).0 <= -1.02, "{:?}", percents(&e));
        assert!(
            e.today_state()
                .unwrap()
                .start_note
                .contains("worked out, on the safe side"),
            "{}",
            e.today_state().unwrap().start_note
        );
    }

    #[tokio::test]
    async fn the_daily_target_is_as_far_away_after_money_moves_and_the_guardian_moves_by_amount() {
        if just_after_midnight() {
            return;
        }
        let sim = lost_four_percent().await;
        let e = engine(&sim, &memory(), None).await;
        let mut s = e.settings();
        (
            s.daily_target.enabled,
            s.daily_target.target_pct,
            s.prop_guard.enabled,
        ) = (true, 2.0, true);
        e.update_settings(s).unwrap();
        settled(&e).await;
        let _ = e.evaluate_daily_target(&e.snapshot().unwrap()).await;
        let gain = e.daily_target_state().unwrap().gain_pct;
        let guard = e.guard_days(&e.snapshot().unwrap()).start_equity;
        let peak = high(&e);
        sim.move_money(10_000.0, MoneyKind::Deposit, now_ms() / 1000, true);
        settled(&e).await;
        let _ = e.evaluate_daily_target(&e.snapshot().unwrap()).await;
        let t = e.daily_target_state().unwrap();
        assert!(
            (t.gain_pct - gain).abs() < 0.01 && !t.hit,
            "{gain} then {}",
            t.gain_pct
        );
        assert!(
            (e.guard_days(&e.snapshot().unwrap()).start_equity - guard - 10_000.0).abs() < 0.01
        );
        assert!((high(&e) - peak - 10_000.0).abs() < 0.01);
    }
}
