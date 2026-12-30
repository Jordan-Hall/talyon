//! The rulebook and the order checks for a broker session held by the browser.
//! The same rules, facts and refusals as the engine, with the ledger's part
//! (counts, latch, where each chain stands) passed in and handed back.
//!
//! Anything the browser has not measured is said and refused, never waved
//! through: a rule that cannot be checked must not look as if it passed.
use crate::{
    broker_words, clarify, day_worth, entry_preflight as preflight,
    model::{AccountSnapshot, BrokerCommand, Deal, MoneyKind, MoneyMove, Side},
    rule_facts::{self, Counts, RuleLine},
    rulebook::{self, Action, Book, Event, Facts, Metric, Progress, Rule},
    rules_english,
    trade_change::{self, Change, MobileAccount, TradeVersion},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;

/// What rules set off earlier: a hold on new trades (until, why) and where each chain stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Held {
    latch: Option<(i64, String)>,
    chains: HashMap<String, Progress>,
}

/// Minutes to or since the nearest release for the market; `None` inside means none is due.
#[derive(Debug, Clone, Default, Deserialize)]
struct News {
    high: Option<f64>,
    any: Option<f64>,
}

/// Closing prices of the charts the trend rules read, oldest first.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Trend {
    h1: Vec<f64>,
    h4: Vec<f64>,
    d1: Vec<f64>,
}

/// The account's own limits, read out of its engine settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct Limits {
    max_quote_age_ms: u64,
    forbid_hedging: bool,
    allow_hedging: bool,
    account_risk_cap_pct: f64,
    max_trade_risk_cash: f64,
    max_trade_risk_pct: f64,
    correlated_exposure_cap_pct: f64,
    currency_exposure_cap_pct: f64,
    account_max_leverage: f64,
    prop_guard: Option<talyon_propguard::PropRuleSet>,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_quote_age_ms: 60_000,
            forbid_hedging: false,
            allow_hedging: false,
            account_risk_cap_pct: 0.0,
            max_trade_risk_cash: 0.0,
            max_trade_risk_pct: 0.0,
            correlated_exposure_cap_pct: 0.0,
            currency_exposure_cap_pct: 0.0,
            account_max_leverage: 0.0,
            prop_guard: None,
        }
    }
}

/// The account and the trader's rules at one moment.
#[derive(Deserialize)]
struct Desk {
    now_ms: i64,
    book: Book,
    snapshot: AccountSnapshot,
    #[serde(default)]
    counts: Counts,
    #[serde(default)]
    held: Held,
    #[serde(default)]
    limits: Limits,
    /// Absent when the news calendar cannot be read.
    #[serde(default)]
    news: Option<News>,
    #[serde(default)]
    trend: Trend,
    /// What the browser remembers of the firm's days (`GuardDays` keeps it).
    #[serde(default)]
    guard_days: Option<talyon_propguard::GuardDays>,
    /// The peak by amount, which the Guardian measures from. Absent: the one in `counts`.
    #[serde(default)]
    guard_peak: Option<f64>,
}

/// A day's or week's start as this browser first saw it.
#[derive(Debug, Clone, Copy, Deserialize)]
struct First {
    at: i64,
    equity: f64,
    /// It was seen as the day began.
    seen: bool,
}

/// What the day and week starts are worked out from.
#[derive(Deserialize)]
struct Days {
    now_ms: i64,
    snapshot: AccountSnapshot,
    deals: Vec<Deal>,
    moves: Vec<MoneyMove>,
    #[serde(default)]
    day: Option<First>,
    #[serde(default)]
    week: Option<First>,
    #[serde(default)]
    mark: Option<day_worth::Mark>,
    /// Since when the history has not explained the balance (ms).
    #[serde(default)]
    odd: Option<i64>,
    /// The changes in the balance seen here: when (seconds), how much, and the equity just before.
    #[serde(default)]
    jumps: Vec<(i64, f64, f64)>,
    /// What the account is known to have stood at before a payment, by its ticket (text: a flattened request takes no
    /// number for a key).
    #[serde(default)]
    befores: HashMap<String, f64>,
    /// The peak by share, for the trader's own rule, and by amount, for the Guardian.
    #[serde(default)]
    peak: f64,
    #[serde(default)]
    peak_money: f64,
    /// The highs since the balance last changed, each with the second it began.
    #[serde(default)]
    highs: Vec<(i64, f64)>,
    #[serde(default)]
    guard: Option<(talyon_propguard::GuardDays, talyon_propguard::DayReset)>,
    /// (market, second, price).
    #[serde(default)]
    prices: Vec<(String, i64, f64)>,
}

/// The same sums as the engine's `day_start`: where the day and the week started, the peak, and what a change in the
/// balance was. `unexplained` is money the history does not show yet, with nothing else answered.
fn day_starts(d: Days) -> Value {
    let (now, snap) = (d.now_ms.div_euclid(1000), &d.snapshot);
    let long = d
        .odd
        .filter(|since| d.now_ms - since >= 2 * 60_000)
        .map(|_| d.jumps.last().map_or((now, None), |j| (j.0, Some(j.2))));
    let known = match day_worth::explain(d.mark, snap, &d.deals, &d.moves, now, long) {
        Ok(known) => known,
        Err(by) => return json!({"unexplained": by}),
    };
    let book = day_worth::Book {
        snap,
        deals: &d.deals,
        moves: &known.moves,
    };
    let today = now.div_euclid(86_400);
    let (day, week) = (today * 86_400, (today - (today + 3).rem_euclid(7)) * 86_400);
    let price = |at: i64| {
        let prices = &d.prices;
        move |s: &str| prices.iter().find(|p| p.0 == s && p.1 == at).map(|p| p.2)
    };
    let mut befores: std::collections::BTreeMap<i64, f64> = d
        .befores
        .iter()
        .filter_map(|(k, v)| Some((k.parse().ok()?, *v)))
        .collect();
    befores.extend(&known.befores);
    let mut jumps = d.jumps;
    for m in &known.new {
        let near = if m.kind == MoneyKind::Credit {
            (m.amount.abs() * 0.05).max(0.011)
        } else {
            0.011
        };
        if !befores.contains_key(&m.ticket)
            && let Some(i) = jumps
                .iter()
                .position(|(at, by, _)| (by - m.amount).abs() <= near && (at - m.time).abs() <= 600)
        {
            befores.insert(m.ticket, jumps.remove(i).2);
        }
    }
    let steps = day_worth::steps_of(
        book,
        now,
        |m| befores.get(&m.ticket).copied(),
        |s, at| price(at)(s),
    );
    let mut wanted: Vec<(String, i64)> = vec![];
    for m in known.moves.iter().filter(|m| {
        m.kind != MoneyKind::Cost
            && !befores.contains_key(&m.ticket)
            && (m.time >= week || known.new.iter().any(|n| n.ticket == m.ticket))
    }) {
        wanted.extend(
            day_worth::wanted(book, m)
                .into_iter()
                .map(|s| (s, day_worth::minute_of(m.time))),
        );
    }
    let mut start = |began: i64, first: Option<First>| {
        let seen = first.is_some_and(|f| f.seen);
        if !seen {
            wanted.extend(
                day_worth::wanted(book, began)
                    .into_iter()
                    .map(|s| (s, began)),
            );
        }
        let first = first.map_or(
            day_worth::Start {
                at: now,
                equity: snap.equity,
            },
            |f| day_worth::Start {
                at: f.at,
                equity: f.equity,
            },
        );
        day_worth::start_of(
            book,
            began,
            now,
            first,
            seen.then_some(day_worth::SEEN),
            &steps,
            price(began),
        )
        .map_or((snap.equity, snap.equity), |s| (s.money, s.share))
    };
    let ((day_money, day_start), (_, week_start)) = (start(day, d.day), start(week, d.week));
    let mut fresh: Vec<day_worth::Step> = known
        .new
        .iter()
        .filter_map(|m| {
            steps
                .iter()
                .find(|s| s.ticket == m.ticket)
                .cloned()
                .or_else(|| {
                    befores.get(&m.ticket).map(|b| day_worth::Step {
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
    let by_amount = |v: f64, after: i64| {
        v + known
            .new
            .iter()
            .filter(|m| m.time > after)
            .map(|m| m.amount)
            .sum::<f64>()
    };
    let by_share = |v: f64, after: i64| day_worth::by_share(v, &fresh, after);
    let carried = |old: f64, over: &dyn Fn(f64, i64) -> f64| {
        let old = if old > 0.0 { over(old, i64::MIN) } else { 0.0 };
        d.highs
            .iter()
            .map(|(at, high)| over(*high, at + 60))
            .fold(old.max(snap.equity), f64::max)
    };
    let (peak, peak_money) = (
        carried(d.peak, &by_share),
        carried(
            if d.peak_money > 0.0 {
                d.peak_money
            } else {
                d.peak
            },
            &by_amount,
        ),
    );
    befores.extend(
        steps
            .iter()
            .filter(|s| s.whole)
            .map(|s| (s.ticket, s.before)),
    );
    while befores.len() > 100 {
        befores.pop_first();
    }
    let guard_days = d.guard.map(|(mut days, reset)| {
        let began = day_worth::guard_day_began(reset, now);
        let unseen = !(days.day == reset.day(now) && days.reset == reset) && now - began > 120;
        days.see(reset, now, snap.effective_balance(), snap.equity, day_money);
        if unseen {
            wanted.extend(
                day_worth::wanted(book, began)
                    .into_iter()
                    .map(|s| (s, began)),
            );
        }
        day_worth::move_guard(
            &mut days,
            reset,
            unseen,
            book,
            &known.new,
            now,
            price(began),
        );
        days
    });
    json!({
        "day_start": day_start, "week_start": week_start, "peak": peak, "peak_money": peak_money, "mark": known.mark, "befores": befores,
        "warning": known.taken.map(|by| day_worth::unlisted_words(by, snap.balance, &snap.currency)),
        "guard_days": guard_days, "wanted": wanted,
    })
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    /// The book as the app shows it, with waits that are over applied.
    View {
        book: Book,
        now_ms: i64,
        #[serde(default)]
        held: Held,
    },
    Add {
        book: Book,
        rule: Rule,
        now_ms: i64,
    },
    Change {
        book: Book,
        id: String,
        rule: Rule,
        now_ms: i64,
    },
    Remove {
        book: Book,
        id: String,
        now_ms: i64,
    },
    Cancel {
        book: Book,
        id: String,
        now_ms: i64,
    },
    Read {
        text: String,
    },
    /// What this broker calls each market asked for.
    Markets {
        wanted: Vec<String>,
        listed: Vec<String>,
    },
    /// What a broker's refusal means.
    Refused {
        code: i32,
    },
    Clarify {
        sentence: String,
        #[serde(default)]
        answers: clarify::Answers,
    },
    /// May this order be sent?
    Entry {
        #[serde(flatten)]
        desk: Desk,
        id: String,
        command: BrokerCommand,
        #[serde(default)]
        risk_cash: Option<f64>,
        #[serde(default)]
        one_click: bool,
        /// Orders sent with no answer yet, as (id, command JSON).
        #[serde(default)]
        uncertain: Vec<(String, String)>,
    },
    /// May this reviewed trade be changed so? Answers the broker command to send.
    TradeChange {
        #[serde(flatten)]
        desk: Desk,
        account: MobileAccount,
        ticket: i64,
        expected: TradeVersion,
        operation: Change,
    },
    /// May this open trade's stop be moved there?
    StopChange {
        #[serde(flatten)]
        desk: Desk,
        ticket: i64,
        sl: f64,
    },
    /// Where each rule stands for an order not placed yet.
    Status {
        #[serde(flatten)]
        desk: Desk,
        symbol: String,
        buy: bool,
        lots: f64,
        sl: f64,
        tp: f64,
    },
    /// The account guardian's gauges.
    Guard {
        #[serde(flatten)]
        desk: Desk,
    },
    /// The prop firms' own limits, for this size of account.
    GuardPresets {
        balance: f64,
    },
    /// The firm's days with the account as it is now taken in, to be kept for next time.
    GuardDays {
        #[serde(default)]
        days: talyon_propguard::GuardDays,
        #[serde(default)]
        reset: talyon_propguard::DayReset,
        now_ms: i64,
        balance: f64,
        equity: f64,
        first_start: f64,
    },
    /// Where the day and the week started, from the broker's own history.
    DayStarts {
        #[serde(flatten)]
        days: Days,
    },
    /// The market's price at a moment, out of its 15-minute candles.
    PriceAt {
        bars: Vec<crate::model::Bar>,
        at: i64,
    },
    /// The Guardian's rules to save, or why not.
    GuardSave {
        #[serde(default)]
        saved: Option<talyon_propguard::PropRuleSet>,
        sent: Value,
    },
    /// The best day against the whole profit. `results`: (Unix seconds, money made).
    GuardBestDay {
        results: Vec<(i64, f64)>,
        #[serde(default)]
        reset: talyon_propguard::DayReset,
        cap_pct: f64,
    },
}

fn invalid(message: impl Into<String>) -> preflight::Refusal {
    preflight::Refusal::Invalid(message.into())
}

fn view(book: &Book, held: &Held, now: i64) -> Value {
    let day = now.div_euclid(DAY_MS);
    let rules: Vec<Value> = book
        .rules
        .iter()
        .map(|r| {
            let progress = (!r.then.is_empty()).then(|| {
                let fired: Vec<i64> = held
                    .chains
                    .get(&r.id)
                    .filter(|p| p.day == day)
                    .map(|p| p.fired_ms.clone())
                    .unwrap_or_default();
                json!({"fired": fired.len(), "fired_ms": fired, "resets_ms": (day + 1) * DAY_MS})
            });
            json!({
                "rule": r, "text": rulebook::describe(r),
                "free_until_ms": r.since_ms + rulebook::SETTLE_MS,
                "links": rulebook::describe_links(r), "progress": progress,
            })
        })
        .collect();
    let pending: Vec<Value> = book
        .pending
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "requested_ms": c.requested_ms, "effective_ms": c.effective_ms,
                "to": c.to, "text": c.to.as_ref().map(rulebook::describe),
                "links": c.to.as_ref().map(rulebook::describe_links),
            })
        })
        .collect();
    json!({"rules": rules, "pending": pending, "now_ms": now})
}

fn book_answer(book: Book, held: &Held, now: i64) -> Value {
    json!({"view": view(&book, held, now), "book": book})
}

impl Desk {
    fn day(&self) -> i64 {
        self.now_ms.div_euclid(DAY_MS)
    }

    fn reserved(&self) -> f64 {
        let s = &self.snapshot;
        let open: f64 = s
            .positions
            .iter()
            .map(|p| rule_facts::exposure(s, &p.symbol, p.side, p.price_open, p.sl, p.volume))
            .sum();
        let waiting: f64 = s
            .orders
            .iter()
            .map(|o| rule_facts::exposure(s, &o.symbol, o.kind.side(), o.price, o.sl, o.volume))
            .sum();
        open + waiting
    }

    /// Orders placed in the browser are always the trader's own.
    fn facts(&self, symbol: &str) -> Facts {
        rule_facts::account_facts(&self.snapshot, true, symbol, self.now_ms, &self.counts)
    }

    fn order_facts(&self, order: rule_facts::OrderShape, risk: f64, unprotected: bool) -> Facts {
        let mut facts = rule_facts::with_order(
            self.facts(order.symbol),
            &self.snapshot,
            order,
            risk,
            unprotected,
            self.reserved(),
        );
        if let Some(news) = &self.news {
            facts.minutes_to_news = news.high;
            facts.minutes_to_all_news = news.any;
        }
        facts.trend_h1 = rule_facts::trend_up(&self.trend.h1);
        facts.trend_h4 = rule_facts::trend_up(&self.trend.h4);
        facts.trend_d1 = rule_facts::trend_up(&self.trend.d1);
        facts
    }

    /// A rule about news with no calendar to read.
    fn unread(&self, r: &Rule) -> bool {
        self.news.is_none()
            && matches!(
                r.limit.metric,
                Metric::MinutesToNews | Metric::MinutesToAllNews
            )
    }

    fn fired(&self, r: &Rule) -> usize {
        self.held
            .chains
            .get(&r.id)
            .map_or(0, |p| p.fired_on(self.day()))
    }

    fn chain_started(&self, r: &Rule) -> bool {
        !r.then.is_empty() && r.action != Action::Refuse && self.fired(r) > 0
    }

    /// A longer hold already in force is kept.
    fn hold(&mut self, until: i64, message: &str) {
        if let Some((held, _)) = &self.held.latch {
            if *held >= until && self.now_ms < *held {
                return;
            }
        }
        self.held.latch = Some((until, message.to_string()));
    }

    fn hold_for(&mut self, action: Action, message: &str) -> bool {
        let until = match action {
            Action::StopForDay => (self.day() + 1) * DAY_MS,
            Action::PauseMinutes(n) => self.now_ms + n as i64 * 60_000,
            _ => return false,
        };
        self.hold(until, message);
        true
    }

    /// Fires every chain link that is due. A link that closes trades is not carried out here: the
    /// browser never trades by itself, so the entry is refused with the link's own words instead.
    fn advance_chains(&mut self, facts: &Facts) -> Option<String> {
        let mut stopped = None;
        for r in self.book.rules.clone() {
            if r.then.is_empty() {
                continue;
            }
            let mut p = self.held.chains.remove(&r.id).unwrap_or_default();
            let fired = rulebook::advance(&r, &mut p, facts, self.now_ms);
            self.held.chains.insert(r.id.clone(), p);
            for (link, action) in fired {
                let message = if link == 1 {
                    rulebook::refusal_text(&r, facts)
                } else {
                    rulebook::step_message(&r, link)
                };
                if self.hold_for(action, &message) || action == Action::CloseTrades {
                    stopped = Some(message);
                }
            }
        }
        stopped
    }

    fn guard_health(&self) -> talyon_propguard::AccountHealth {
        let s = &self.snapshot;
        talyon_propguard::AccountHealth {
            balance: s.balance,
            equity: s.equity,
            day_start_equity: if let Some(d) = self.guard_days.filter(|d| d.start_equity > 0.0) {
                d.start_equity
            } else if self.counts.day_start > 0.0 {
                self.counts.day_start
            } else {
                s.equity
            },
            high_water_mark: self
                .guard_peak
                .unwrap_or(self.counts.peak)
                .max(s.equity)
                .max(s.balance),
            open_risk_cash: self.reserved(),
            utc_hour: (self.now_ms.div_euclid(3_600_000)).rem_euclid(24) as u8,
            nearest_news_abs_secs: self
                .news
                .as_ref()
                .and_then(|n| n.high)
                .map(|minutes| (minutes * 60.0) as i64),
            day_end_high: self.guard_days.map_or(0.0, |d| d.high),
        }
    }

    /// Limits of the account's that need what only the phone and desktop engines have.
    fn unchecked_limit(&self) -> Option<&'static str> {
        let l = &self.limits;
        if l.correlated_exposure_cap_pct > 0.0 {
            Some("a limit on related markets")
        } else if l.currency_exposure_cap_pct > 0.0 {
            Some("a limit on each currency")
        } else if l.account_max_leverage > 0.0 {
            Some("a limit on leverage")
        } else if self.news.is_none()
            && l.prop_guard
                .as_ref()
                .is_some_and(|g| g.enabled && g.news_blackout_minutes > 0)
        {
            Some("a pause around big news")
        } else {
            None
        }
    }

    /// The money at risk and whether the order has no stop, or why it may not be sent.
    fn entry(
        &mut self,
        id: &str,
        cmd: &BrokerCommand,
        declared: Option<f64>,
        one_click: bool,
        uncertain: &[(String, String)],
    ) -> Result<(f64, bool), preflight::Refusal> {
        preflight::declared_risk(declared)?;
        let (rate, forbid, allow) = (
            self.limits.max_quote_age_ms,
            self.limits.forbid_hedging,
            self.limits.allow_hedging,
        );
        preflight::quote_age(cmd, &self.snapshot, self.now_ms, rate)?;
        preflight::hedging(cmd, &self.snapshot, forbid, allow)?;
        preflight::uncertainty(cmd, id, uncertain)?;
        let (risk, unprotected) = preflight::entry_risk(cmd, &self.snapshot, declared, one_click)?;
        let ccy = self.snapshot.currency.clone();
        let most = self.limits.max_trade_risk_cash;
        if most > 0.0 && !unprotected && risk > most + 1e-6 {
            return Err(invalid(format!(
                "trade risk {risk:.2} {ccy} exceeds your {most:.2} {ccy} max risk per trade"
            )));
        }
        if !unprotected {
            preflight::trade_risk_share(&self.snapshot, risk, self.limits.max_trade_risk_pct)?;
        }
        if let Some(what) = self.unchecked_limit() {
            return Err(invalid(format!(
                "This account has {what}, which the web app cannot check. Use the phone or desktop app, or turn the limit off."
            )));
        }
        self.rules(cmd, risk, unprotected)?;
        if let Some(guard) = self.limits.prop_guard.as_ref().filter(|g| g.enabled) {
            let verdict = talyon_propguard::evaluate_pre_trade(guard, &self.guard_health(), risk);
            if !verdict.allowed {
                return Err(invalid(format!(
                    "Account Guardian: {} (max safe risk: {:.2} {ccy})",
                    verdict.reasons.join(" "),
                    verdict.max_safe_risk_cash
                )));
            }
        }
        let cap = self.limits.account_risk_cap_pct;
        if cap > 0.0 && !unprotected {
            let most = self.snapshot.equity * cap / 100.0;
            let open = self.reserved();
            if open + risk > most + 1e-6 {
                return Err(invalid(format!(
                    "{open:.2} {ccy} is already at risk; this trade adds {risk:.2} and your cap is {cap}% ({most:.2} {ccy}). Close or tighten a trade, or raise the cap in Settings."
                )));
            }
        }
        Ok((risk, unprotected))
    }

    fn rules(
        &mut self,
        cmd: &BrokerCommand,
        risk: f64,
        unprotected: bool,
    ) -> Result<(), preflight::Refusal> {
        if self.book.rules.is_empty() {
            return Ok(());
        }
        if let Some((until, message)) = &self.held.latch {
            if self.now_ms < *until {
                return Err(invalid(message.clone()));
            }
        }
        let snapshot = self.snapshot.clone();
        let Some(order) = rule_facts::order_shape(cmd, &snapshot) else {
            return Ok(());
        };
        let facts = self.order_facts(order, risk, unprotected);
        if let Some(message) = self.advance_chains(&facts) {
            return Err(invalid(message));
        }
        let rules: Vec<Rule> = self
            .book
            .rules
            .iter()
            .filter(|r| !self.chain_started(r))
            .cloned()
            .collect();
        for r in &rules {
            if self.unread(r) && rulebook::applies(r, Event::Entry, &facts) {
                return Err(invalid(format!(
                    "non-negotiable: the news calendar is not available here, so \"{}\" cannot be checked. Use the phone or desktop app.",
                    rulebook::describe(r)
                )));
            }
        }
        rulebook::check(&rules, Event::Entry, &facts).map_err(|refusal| {
            self.hold_for(refusal.action, &refusal.message);
            invalid(refusal.message)
        })
    }

    fn trade_change(
        &self,
        account: &MobileAccount,
        ticket: i64,
        expected: &TradeVersion,
        operation: Change,
    ) -> Result<BrokerCommand, preflight::Refusal> {
        let command = trade_change::command(ticket, expected, operation)?;
        // The browser's account is the broker's own pushes, so it is as old as this request.
        let (now, snap) = (self.now_ms, &self.snapshot);
        let actual = trade_change::current(account, ticket, expected, snap, now, 5_000)?;
        trade_change::validate(&actual, operation, snap, now, self.limits.max_quote_age_ms)?;
        if let BrokerCommand::ModifyPosition { sl, .. } = &command {
            self.stop_change(ticket, *sl)?;
        }
        Ok(command)
    }

    fn stop_change(&self, ticket: i64, sl: f64) -> Result<(), preflight::Refusal> {
        let Some(p) = self.snapshot.position(ticket) else {
            return Ok(());
        };
        let facts = rule_facts::with_stop_change(self.facts(&p.symbol), p, sl);
        rulebook::check(&self.book.rules, Event::StopChange, &facts).map_err(|r| invalid(r.message))
    }

    fn status(&self, cmd: &BrokerCommand) -> Vec<RuleLine> {
        let mut lines = Vec::new();
        if self.book.rules.is_empty() {
            return lines;
        }
        if let Some((until, _)) = self.held.latch.as_ref().filter(|(u, _)| self.now_ms < *u) {
            let minute = (until / 60_000).rem_euclid(1440);
            lines.push(RuleLine {
                rule_id: "latch".into(),
                text: "A rule of yours has paused trading".into(),
                status: format!(
                    "Paused by your rule until {:02}:{:02} UTC",
                    minute / 60,
                    minute % 60
                ),
                blocking: true,
            });
        }
        let Some(order) = rule_facts::order_shape(cmd, &self.snapshot) else {
            return lines;
        };
        let risk = preflight::entry_risk(cmd, &self.snapshot, None, false).map_or(0.0, |(r, _)| r);
        let facts = self.order_facts(order, risk, false);
        for r in self
            .book
            .rules
            .iter()
            .filter(|r| rulebook::applies(r, Event::Entry, &facts))
        {
            let (status, blocking) = if self.chain_started(r) {
                (
                    format!(
                        "step {} of {} reached today; starts over at the next trading day",
                        self.fired(r),
                        r.then.len() + 1
                    ),
                    false,
                )
            } else if self.unread(r) {
                (
                    "cannot be checked here: the news calendar is not available".into(),
                    true,
                )
            } else if rulebook::broken(r, &facts) {
                (
                    format!("would refuse: {}", rulebook::refusal_text(r, &facts)),
                    true,
                )
            } else {
                (rule_facts::status_words(r, &facts), false)
            };
            lines.push(RuleLine {
                rule_id: r.id.clone(),
                text: rulebook::describe(r),
                status,
                blocking,
            });
        }
        lines
    }
}

fn answer(request: Request) -> Result<Value, String> {
    let settled = |book: Book, now: i64| rulebook::settle(book, now).0;
    let nothing = Held::default();
    Ok(match request {
        Request::View { book, now_ms, held } => book_answer(settled(book, now_ms), &held, now_ms),
        Request::Add { book, rule, now_ms } => book_answer(
            rulebook::add(settled(book, now_ms), rule, now_ms)?,
            &nothing,
            now_ms,
        ),
        Request::Change {
            book,
            id,
            rule,
            now_ms,
        } => book_answer(
            rulebook::change(settled(book, now_ms), &id, rule, now_ms)?,
            &nothing,
            now_ms,
        ),
        Request::Remove { book, id, now_ms } => book_answer(
            rulebook::remove(settled(book, now_ms), &id, now_ms)?,
            &nothing,
            now_ms,
        ),
        Request::Cancel { book, id, now_ms } => book_answer(
            rulebook::cancel(settled(book, now_ms), &id),
            &nothing,
            now_ms,
        ),
        Request::Markets { wanted, listed } => {
            let named = |name: &String| {
                let name = name.trim();
                listed
                    .iter()
                    .find(|l| *l == name)
                    .or_else(|| listed.iter().find(|l| l.eq_ignore_ascii_case(name)))
                    .cloned()
                    .or_else(|| broker_words::resolve_broker_alias(name, &listed))
            };
            json!(wanted.iter().map(named).collect::<Vec<_>>())
        }
        Request::Refused { code } => json!(broker_words::retcode_reason(code)),
        Request::Read { text } => {
            let text: String = text.chars().take(2_000).collect();
            json!(rules_english::read_book(&text))
        }
        Request::Clarify { sentence, answers } => {
            let sentence: String = sentence.chars().take(2_000).collect();
            json!(clarify::rule_step(&sentence, &answers))
        }
        Request::Entry {
            mut desk,
            id,
            command,
            risk_cash,
            one_click,
            uncertain,
        } => {
            desk.book = settled(std::mem::take(&mut desk.book), desk.now_ms);
            let verdict = desk.entry(&id, &command, risk_cash, one_click, &uncertain);
            let (risk, unprotected, refusal) = match verdict {
                Ok((risk, unprotected)) => (Some(risk), unprotected, None),
                Err(refusal) => (None, false, Some(refusal)),
            };
            json!({"refusal": refusal, "risk_cash": risk, "unprotected": unprotected, "held": desk.held})
        }
        Request::TradeChange {
            mut desk,
            account,
            ticket,
            expected,
            operation,
        } => {
            desk.book = settled(std::mem::take(&mut desk.book), desk.now_ms);
            match desk.trade_change(&account, ticket, &expected, operation) {
                Ok(command) => json!({"refusal": null, "command": command}),
                Err(refusal) => json!({"refusal": refusal, "command": null}),
            }
        }
        Request::StopChange {
            mut desk,
            ticket,
            sl,
        } => {
            desk.book = settled(std::mem::take(&mut desk.book), desk.now_ms);
            json!({"refusal": desk.stop_change(ticket, sl).err()})
        }
        Request::Status {
            mut desk,
            symbol,
            buy,
            lots,
            sl,
            tp,
        } => {
            desk.book = settled(std::mem::take(&mut desk.book), desk.now_ms);
            let command = BrokerCommand::Market {
                symbol,
                side: if buy { Side::Buy } else { Side::Sell },
                volume: lots,
                sl,
                tp,
                comment: String::new(),
            };
            json!({"lines": desk.status(&command)})
        }
        Request::Guard { desk } => {
            let rules = desk.limits.prop_guard.clone().unwrap_or_default();
            json!(talyon_propguard::evaluate_status(
                &rules,
                &desk.guard_health()
            ))
        }
        Request::GuardPresets { balance } => json!(talyon_propguard::presets(balance)),
        Request::GuardDays {
            mut days,
            reset,
            now_ms,
            balance,
            equity,
            first_start,
        } => {
            days.see(reset, now_ms.div_euclid(1000), balance, equity, first_start);
            json!(days)
        }
        Request::DayStarts { days } => day_starts(days),
        Request::PriceAt { bars, at } => json!(day_worth::price_in(&bars, at)),
        Request::GuardSave { saved, sent } => {
            let rules = talyon_propguard::PropRuleSet::merged(&saved.unwrap_or_default(), &sent)
                .map_err(|e| e.to_string())
                .and_then(|r| r.check().map(|()| r));
            match rules {
                Ok(rules) => json!({"rules": rules}),
                Err(why) => json!({"refused": why}),
            }
        }
        Request::GuardBestDay {
            results,
            reset,
            cap_pct,
        } => json!(talyon_propguard::best_day(results, reset, cap_pct)),
    })
}

pub(super) fn evaluate(raw: &str) -> String {
    let out = if raw.len() > super::MAX_INPUT_BYTES {
        Err("input_too_large".to_string())
    } else {
        serde_json::from_str::<Request>(raw)
            .map_err(|e| format!("invalid_request: {e}"))
            .and_then(answer)
    };
    match out {
        Ok(value) => json!({"ok": true, "value": value}),
        Err(error) => json!({"ok": false, "error": error}),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_766_400_000_000; // Monday 22 December 2025, 10:40 UTC.

    fn ask(request: Value) -> Value {
        let out: Value = serde_json::from_str(&evaluate(&request.to_string())).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        out["value"].clone()
    }
    fn rule(metric: &str, op: &str, value: f64, action: Value) -> Value {
        json!({"id": metric, "when": {"event": "entry"},
               "limit": {"metric": metric, "op": op, "value": value}, "action": action})
    }
    fn desk(op: &str, rules: Vec<Value>) -> Value {
        json!({
            "op": op, "now_ms": NOW, "id": "web-1", "one_click": true,
            "book": {"rules": rules, "pending": []},
            "command": {"type": "market", "symbol": "XAUUSD", "side": "buy", "volume": 0.1},
            "snapshot": {
                "login": 1, "server": "Demo", "currency": "USD", "balance": 10000.0, "equity": 10000.0,
                "margin": 0.0, "margin_free": 10000.0, "margin_level": 0.0, "orders": [],
                "positions": [{"ticket": 7, "symbol": "XAUUSD", "side": "buy", "volume": 0.1,
                    "price_open": 2600.0, "sl": 2590.0, "tp": 0.0, "profit": 0.0, "swap": 0.0,
                    "commission": 0.0, "time_open": 0, "comment": "", "magic": 0}],
                "specs": {"XAUUSD": {"symbol": "XAUUSD", "digits": 2, "point": 0.01, "tick_size": 0.01,
                    "tick_value": 1.0, "volume_min": 0.01, "volume_step": 0.01, "volume_max": 100.0,
                    "contract_size": 100.0, "stops_level_points": 0, "freeze_level_points": 0}},
                "quotes": {"XAUUSD": {"symbol": "XAUUSD", "time_ms": NOW, "bid": 2600.0, "ask": 2600.2}},
                "timestamp_ms": NOW
            }
        })
    }
    fn reason(v: &Value) -> &str {
        v["refusal"]["reason"].as_str().unwrap_or("")
    }

    #[test]
    fn an_order_with_no_stop_is_sent_unless_a_rule_asks_for_one() {
        let free = ask(desk("entry", vec![]));
        assert_eq!(free["refusal"], Value::Null);
        assert_eq!(free["unprotected"], true);
        let ruled = ask(desk(
            "entry",
            vec![rule("has_stop", "is", 0.0, json!("refuse"))],
        ));
        assert!(reason(&ruled).contains("this trade has no stop"), "{ruled}");
        let mut with_stop = desk("entry", vec![rule("has_stop", "is", 0.0, json!("refuse"))]);
        with_stop["command"]["sl"] = json!(2590.0);
        assert_eq!(ask(with_stop)["refusal"], Value::Null);
    }

    #[test]
    fn a_stop_for_the_day_holds_the_next_order_too() {
        let mut first = desk(
            "entry",
            vec![rule("losses_day", "max", 2.0, json!("stop_for_day"))],
        );
        first["counts"] = json!({"losses_day": 2});
        let out = ask(first.clone());
        assert!(reason(&out).contains("2 losses today"));
        assert_eq!(out["held"]["latch"][0], (NOW / DAY_MS + 1) * DAY_MS);
        // The counts are gone (a new page), the hold is not.
        first["counts"] = json!({});
        first["held"] = out["held"].clone();
        assert!(reason(&ask(first.clone())).contains("2 losses today"));
        first["now_ms"] = json!((NOW / DAY_MS + 1) * DAY_MS);
        first["snapshot"]["quotes"]["XAUUSD"]["time_ms"] = first["now_ms"].clone();
        assert_eq!(ask(first)["refusal"], Value::Null);
    }

    #[test]
    fn a_rule_the_browser_cannot_measure_refuses_and_says_so() {
        let news = vec![rule("minutes_to_news", "min", 15.0, json!("refuse"))];
        assert!(
            reason(&ask(desk("entry", news.clone()))).contains("news calendar is not available")
        );
        let mut read = desk("entry", news.clone());
        read["news"] = json!({"high": null, "any": null});
        assert_eq!(ask(read.clone())["refusal"], Value::Null);
        read["news"] = json!({"high": 5.0, "any": 5.0});
        assert!(reason(&ask(read)).contains("big news is 5 min away"));
        let trend = desk(
            "entry",
            vec![rule("with_trend", "is", 4.0, json!("refuse"))],
        );
        assert!(reason(&ask(trend.clone())).contains("trend cannot be read"));
        let mut rising = trend;
        rising["trend"] = json!({"h4": (0..80).map(|i| 2000.0 + i as f64).collect::<Vec<_>>()});
        assert_eq!(ask(rising)["refusal"], Value::Null);
        let mut capped = desk("entry", vec![]);
        capped["limits"] = json!({"account_max_leverage": 10.0, "unknown_setting": 1});
        assert!(reason(&ask(capped)).contains("a limit on leverage"));
    }

    #[test]
    fn account_limits_and_the_guardian_are_checked() {
        let mut cap = desk("entry", vec![]);
        cap["command"]["sl"] = json!(2590.0);
        cap["limits"] = json!({"account_risk_cap_pct": 1.5});
        // 100 is open and this adds 102; the cap is 150.
        assert!(reason(&ask(cap.clone())).contains("already at risk"));
        cap["limits"] = json!({"account_risk_cap_pct": 5.0});
        assert_eq!(ask(cap.clone())["refusal"], Value::Null);
        let guard = serde_json::to_value(talyon_propguard::PropRuleSet {
            enabled: true,
            initial_balance: 11_000.0,
            ..Default::default()
        })
        .unwrap();
        cap["limits"] = json!({"prop_guard": guard});
        cap["counts"] = json!({"day_start": 11000.0});
        assert!(reason(&ask(cap.clone())).contains("Daily loss limit reached"));
        cap["op"] = json!("guard");
        assert_eq!(ask(cap)["level"], "blocked");
    }

    #[test]
    fn the_browser_keeps_limits_in_money_and_the_firms_days() {
        let sent = json!({"enabled": true, "preset_name": "Custom", "initial_balance": 10_000.0,
            "max_daily_loss_pct": 0.0, "max_total_drawdown_pct": 0.0, "drawdown_kind": "static_initial", "day_reset": "chicago",
            "custom": {"total_loss": 400.0, "trail_day_end": true, "lock_at": 10_000.0}});
        let rules = ask(json!({"op": "guard_save", "sent": sent}))["rules"].clone();
        assert_eq!(rules["max_total_drawdown_pct"], 4.0);
        let mut bad = sent;
        bad["initial_balance"] = json!(0.0);
        assert!(ask(json!({"op": "guard_save", "sent": bad}))["refused"].is_string());

        let look = |days: Value, now_ms: i64, balance: f64| {
            ask(
                json!({"op": "guard_days", "days": days, "reset": "chicago", "now_ms": now_ms, "balance": balance, "equity": balance, "first_start": balance}),
            )
        };
        let first = look(json!({}), NOW, 10_300.0);
        assert_eq!(first["high"], 0.0);
        let next = look(first, NOW + 86_400_000, 10_300.0);
        assert_eq!(next["high"], 10_300.0);
        let mut guard = desk("guard", vec![]);
        guard["limits"] = json!({"prop_guard": rules});
        guard["guard_days"] = next;
        let status = ask(guard);
        assert_eq!(
            (&status["floor"], &status["custom_limits"]),
            (&json!(9_900.0), &json!(true))
        );

        let best = ask(
            json!({"op": "guard_best_day", "results": [[100, 60.0], [90_000, 40.0]], "cap_pct": 50.0}),
        );
        assert_eq!(
            (&best["share_pct"], &best["needed"]),
            (&json!(60.0), &json!(20.0))
        );
    }

    #[test]
    fn duplicate_of_an_unanswered_order_and_an_old_price_are_refused() {
        let mut twice = desk("entry", vec![]);
        twice["uncertain"] = json!([["web-0", twice["command"].to_string()]]);
        assert_eq!(ask(twice)["refusal"]["kind"], "uncertain");
        let mut old = desk("entry", vec![]);
        old["snapshot"]["quotes"]["XAUUSD"]["time_ms"] = json!(NOW - 61_000);
        assert_eq!(ask(old)["refusal"]["kind"], "stale_quote");
    }

    #[test]
    fn a_stop_is_not_loosened_when_a_rule_forbids_it() {
        let further = json!({"id": "a", "when": {"event": "stop_change"},
            "limit": {"metric": "stop_further", "op": "is", "value": 1.0}, "action": "refuse"});
        let mut ask_for = desk("stop_change", vec![further]);
        ask_for["ticket"] = json!(7);
        ask_for["sl"] = json!(2580.0);
        assert!(reason(&ask(ask_for.clone())).contains("never moved further away"));
        ask_for["sl"] = json!(2595.0);
        assert_eq!(ask(ask_for)["refusal"], Value::Null);
    }

    #[test]
    fn a_reviewed_trade_is_changed_only_as_it_was_seen() {
        let further = json!({"id": "a", "when": {"event": "stop_change"},
            "limit": {"metric": "stop_further", "op": "is", "value": 1.0}, "action": "refuse"});
        let mut edit = desk("trade_change", vec![further]);
        edit["account"] = json!({"login": 1, "server": "Demo", "currency": "USD"});
        edit["ticket"] = json!(7);
        edit["expected"] = json!({"symbol": "XAUUSD", "direction": "buy", "volume": 0.1,
            "entry": 2600.0, "sl": 2590.0, "tp": 0.0});
        edit["operation"] = json!({"action": "edit", "sl": 2595.0, "tp": 2650.0});
        let out = ask(edit.clone());
        assert_eq!(
            out["command"],
            json!({"type": "modify_position", "ticket": 7, "sl": 2595.0, "tp": 2650.0})
        );
        edit["operation"] = json!({"action": "edit", "sl": 2580.0, "tp": 0.0});
        assert!(reason(&ask(edit.clone())).contains("never moved further away"));
        edit["operation"] = json!({"action": "partial", "volume": 0.05});
        assert_eq!(ask(edit.clone())["command"]["volume"], 0.05);
        edit["expected"]["volume"] = json!(0.2);
        assert_eq!(
            reason(&ask(edit.clone())),
            "trade_changed_refresh_and_review"
        );
        edit["account"]["login"] = json!(2);
        assert_eq!(reason(&ask(edit)), "account_changed_refresh_required");
    }

    #[test]
    fn a_chain_moves_on_with_each_loss_and_is_shown() {
        let mut chained = rule("losses_day", "max", 1.0, json!({"pause_minutes": 30}));
        chained["then"] = json!([{"after": {"metric": "losses_day", "op": "max", "value": 1.0},
            "action": "stop_for_day"}]);
        let mut order = desk("entry", vec![chained]);
        order["counts"] = json!({"losses_day": 1});
        let first = ask(order.clone());
        assert_eq!(first["held"]["latch"][0], NOW + 30 * 60_000);
        order["held"] = first["held"].clone();
        order["now_ms"] = json!(NOW + 31 * 60_000);
        order["snapshot"]["quotes"]["XAUUSD"]["time_ms"] = order["now_ms"].clone();
        assert_eq!(ask(order.clone())["refusal"], Value::Null);
        order["counts"] = json!({"losses_day": 2});
        let second = ask(order.clone());
        assert_eq!(second["held"]["latch"][0], (NOW / DAY_MS + 1) * DAY_MS);
        let shown = ask(json!({"op": "view", "now_ms": NOW, "book": order["book"],
            "held": second["held"]}));
        assert_eq!(shown["view"]["rules"][0]["progress"]["fired"], 2);
    }

    #[test]
    fn the_book_keeps_the_day_long_wait() {
        let added = ask(json!({"op": "add", "book": {}, "now_ms": NOW,
            "rule": {"when": {"event": "entry"}, "action": "refuse",
                "limit": {"metric": "trades_day", "op": "max", "value": 3.0}}}));
        let id = added["book"]["rules"][0]["id"].clone();
        let later = NOW + 25 * 3_600_000;
        let asked = ask(json!({"op": "remove", "book": added["book"], "id": id, "now_ms": later}));
        assert_eq!(asked["book"]["rules"].as_array().unwrap().len(), 1);
        assert_eq!(asked["view"]["pending"][0]["to"], Value::Null);
        let gone = ask(json!({"op": "view", "book": asked["book"], "now_ms": later + DAY_MS}));
        assert_eq!(gone["book"]["rules"], json!([]));
        let read = ask(json!({"op": "read", "text": "Every trade has a stop."}));
        assert_eq!(read["rules"][0]["rule"]["limit"]["metric"], "has_stop");
    }

    #[test]
    fn markets_and_refusals_are_said_in_the_broker_s_own_terms() {
        let found = ask(
            json!({"op": "markets", "wanted": ["XAUUSD", "nas100", "NOPE"],
            "listed": ["USTEC", "XAUUSD+"]}),
        );
        assert_eq!(found, json!(["XAUUSD+", "USTEC", null]));
        let why = ask(json!({"op": "refused", "code": 10018}));
        assert_eq!(why, "the market is closed (broker code 10018)");
    }

    #[test]
    fn status_tells_each_rule_apart() {
        let mut ticket = desk(
            "status",
            vec![
                rule("trades_day", "max", 3.0, json!("refuse")),
                rule("has_stop", "is", 0.0, json!("refuse")),
            ],
        );
        for (k, v) in [
            ("symbol", json!("XAUUSD")),
            ("buy", json!(true)),
            ("lots", json!(0.1)),
            ("sl", json!(0.0)),
            ("tp", json!(0.0)),
        ] {
            ticket[k] = v;
        }
        let lines = ask(ticket)["lines"].clone();
        assert_eq!(lines[0]["status"], "3 of 3 left today");
        assert_eq!(lines[1]["blocking"], true);
    }
}
