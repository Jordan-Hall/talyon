//! The rulebook on the engine: where the owner's rules are kept, the facts
//! gathered for each order and stop change, and the latch a "stop for the
//! day" or "pause" rule sets. The rules themselves, their timing and their
//! checks are pure and live in `crate::rulebook`; this only reads the ledger,
//! the snapshot and stored candles (no broker call, so it is safe on the
//! order path). With no rules in the book it costs one ledger read.
use super::*;
use crate::rulebook::{self, Action, Book, Facts, Metric, Rule};

const BOOK: &str = "rulebook";
const LATCH: &str = "rulebook_latch";
/// Where each chained rule stands today: `rule_chain:<id>` holds its `Progress`.
const CHAIN: &str = "rule_chain:";
/// Closes a chain link asked for and not yet done: a list of `ChainClose`.
const CHAIN_CLOSE: &str = "rule_chain_close";

/// The trades a chain link said to close, as they were open when it fired.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ChainClose {
    rule_id: String,
    link: usize,
    message: String,
    tickets: Vec<i64>,
}

/// One line of the ticket's rule status.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleLine {
    pub rule_id: String,
    pub text: String,
    pub status: String,
    pub blocking: bool,
}

/// Short words for a rule that applies and is not broken.
fn rule_status_words(r: &Rule, f: &Facts) -> String {
    use Metric::*;
    let n = rulebook::num;
    let v = r.limit.value;
    let Some(m) = rulebook::measure(r, f) else {
        return match r.limit.metric {
            RiskPct => "measured once the trade has a stop".into(),
            _ => "checked when you place it".into(),
        };
    };
    let left = |used: f64| (v - used).max(0.0);
    match r.limit.metric {
        TradesDay => format!("{} of {} left today", n(left(m - 1.0)), n(v)),
        TradesDaySymbol => format!("{} of {} left today on this market", n(left(m - 1.0)), n(v)),
        OpenTrades => format!("{} of {} open slots free", n(left(m - 1.0)), n(v)),
        OpenTradesSymbol => format!(
            "{} of {} open slots free on this market",
            n(left(m - 1.0)),
            n(v)
        ),
        RiskPct => format!("{:.1}% of {}%", m, n(v)),
        OpenRiskPct => format!("{:.1}% of {}% open risk", m, n(v)),
        Lots => format!("{} of {} lots", n(m), n(v)),
        LossesDay => format!("{} of {} losses today", n(m), n(v)),
        LossStreak | WinStreak => format!("{} of {} in a row", n(m), n(v)),
        DayPnlPct => format!("day at {:.1}%, line at {}%", m, n(v)),
        WeekPnlPct => format!("week at {:.1}%, line at {}%", m, n(v)),
        DrawdownPct => format!("{:.1}% below peak, limit {}%", m, n(v)),
        MinutesSinceLoss | MinutesSinceLossSymbol => {
            format!("{:.0} min since your last loss, wait {}", m, n(v))
        }
        RewardRisk => format!("target {:.2} times the risk, you ask {}", m, n(v)),
        SpreadPips => format!("spread {:.1} of {} pips", m, n(v)),
        MinutesToNews => format!("red-folder news {:.0} min away, you wait {}", m, n(v)),
        MinutesToAllNews => format!("scheduled news {:.0} min away, you wait {}", m, n(v)),
        SessionOpenWait => format!("{:.0} min since session open, you wait {}", m, n(v)),
        _ => "within your rule".into(),
    }
}

fn day_now() -> i64 {
    now_ms() / 86_400_000
}
/// The market's own key part: letters and digits, upper case.
fn sym_key(symbol: &str) -> String {
    symbol
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

impl Engine {
    /// The rules in force and the changes waiting, with any wait that is over applied (and said).
    pub fn rulebook(&self) -> Book {
        let stored: Book = self
            .ledger
            .kv_get(BOOK)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        if stored.pending.is_empty() {
            return stored;
        }
        let (book, applied) = rulebook::settle(stored, now_ms());
        if !applied.is_empty() {
            let _ = self.save_rulebook(&book);
            self.emit(Event::Warning {
                message: "rules: a change you asked for 24 hours ago now applies".into(),
            });
        }
        book
    }

    fn save_rulebook(&self, book: &Book) -> Result<(), EngineError> {
        self.ledger.kv_set(
            BOOK,
            &serde_json::to_string(book).map_err(|e| EngineError::Invalid(e.to_string()))?,
        )?;
        Ok(())
    }

    /// A new rule: in force at once.
    pub fn rulebook_add(&self, rule: Rule) -> Result<Book, EngineError> {
        let book = rulebook::add(self.rulebook(), rule, now_ms()).map_err(EngineError::Invalid)?;
        self.save_rulebook(&book)?;
        Ok(book)
    }

    /// Replace a rule: at once in its first 24 hours, otherwise 24 hours from now.
    pub fn rulebook_change(&self, id: &str, rule: Rule) -> Result<Book, EngineError> {
        let book =
            rulebook::change(self.rulebook(), id, rule, now_ms()).map_err(EngineError::Invalid)?;
        self.save_rulebook(&book)?;
        Ok(book)
    }

    /// Remove a rule: same timing as a change.
    pub fn rulebook_remove(&self, id: &str) -> Result<Book, EngineError> {
        let book = rulebook::remove(self.rulebook(), id, now_ms()).map_err(EngineError::Invalid)?;
        self.save_rulebook(&book)?;
        Ok(book)
    }

    /// Call off a change that is still waiting.
    pub fn rulebook_cancel(&self, id: &str) -> Result<Book, EngineError> {
        let book = rulebook::cancel(self.rulebook(), id);
        self.save_rulebook(&book)?;
        Ok(book)
    }

    /// Move an older app's fixed rule set into the book, once (the engine does this when it
    /// starts): each rule that is on becomes a rule already past its free day (it was in
    /// force before), and the old set is cleared so nothing is moved twice. A loosening that
    /// had finished its 24 hours applies first; one still waiting is dropped: the rule stays,
    /// and the owner asks again in the book.
    pub fn rulebook_adopt_legacy(&self) -> Result<Book, EngineError> {
        use crate::legacy_rules::{KV_KEY, State};
        let mut book = self.rulebook();
        let Some(raw) = self.ledger.kv_get(KV_KEY)? else {
            return Ok(book);
        };
        let now = now_ms();
        let old = serde_json::from_str::<State>(&raw)
            .unwrap_or_default()
            .in_force(now);
        if old.any_on() {
            for (i, mut r) in rulebook::from_legacy(&old, now - rulebook::SETTLE_MS)
                .into_iter()
                .enumerate()
            {
                while book.rules.iter().any(|have| have.id == r.id) {
                    r.id = format!(
                        "r{:06x}",
                        (now as u64)
                            .wrapping_add(i as u64 * 7919)
                            .wrapping_add(book.rules.len() as u64)
                            & 0xff_ffff
                    );
                }
                book.rules.push(r);
            }
            self.save_rulebook(&book)?;
        }
        self.ledger.kv_delete(KV_KEY)?;
        Ok(book)
    }

    /// The tightest "stop when the day is down" rule that covers every trade, as a positive %; 0 with none.
    pub(super) fn rulebook_day_loss_pct(&self) -> f64 {
        self.rulebook()
            .rules
            .iter()
            .filter(|r| {
                r.limit.metric == Metric::DayPnlPct
                    && r.when.who == rulebook::Who::All
                    && r.when.symbols.is_empty()
            })
            .map(|r| r.limit.value.abs())
            .filter(|v| *v > 0.0)
            .fold(
                0.0,
                |least: f64, v| if least > 0.0 { least.min(v) } else { v },
            )
    }

    fn kv_num(&self, key: &str) -> Option<f64> {
        self.ledger
            .kv_get(key)
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
    }
    /// A counter kept as "day:n", read as 0 on another day.
    fn kv_today(&self, key: &str) -> u32 {
        self.ledger
            .kv_get(key)
            .ok()
            .flatten()
            .and_then(|v| {
                v.split_once(':').and_then(|(d, n)| {
                    (d.parse::<i64>().ok() == Some(day_now()))
                        .then(|| n.parse().ok())
                        .flatten()
                })
            })
            .unwrap_or(0)
    }

    /// A trade of the owner's own was accepted on [symbol]: counted for "trades a day on this market".
    pub(super) fn rule_note_entry(&self, symbol: &str) {
        let key = format!("rule_entries:{}", sym_key(symbol));
        let _ = self
            .ledger
            .kv_set(&key, &format!("{}:{}", day_now(), self.kv_today(&key) + 1));
    }

    /// A position on [symbol] closed with [profit]: the run of wins, and when this market last lost.
    pub(super) fn rule_note_close(&self, symbol: &str, profit: f64) {
        if profit > 0.0 {
            let _ = self.ledger.kv_set(
                "rule_win_streak",
                &format!("{}:{}", day_now(), self.kv_today("rule_win_streak") + 1),
            );
        } else if profit < 0.0 {
            let _ = self
                .ledger
                .kv_set("rule_win_streak", &format!("{}:0", day_now()));
            let _ = self.ledger.kv_set(
                &format!("rule_last_loss_ms:{}", sym_key(symbol)),
                &now_ms().to_string(),
            );
        }
    }

    /// Equity when this week (Monday, UTC) was first seen, and the highest equity seen.
    fn week_start_and_peak(&self, equity: f64, record: bool) -> (f64, f64) {
        // 1 Jan 1970 was a Thursday: +3 puts the week boundary on Monday.
        let week_key = format!("rule_week_start:{}", (day_now() + 3) / 7);
        let start = self.kv_num(&week_key).unwrap_or_else(|| {
            if record {
                let _ = self.ledger.kv_set(&week_key, &equity.to_string());
            }
            equity
        });
        let peak = self.kv_num("rule_equity_peak").unwrap_or(0.0);
        if record && equity > peak {
            let _ = self.ledger.kv_set("rule_equity_peak", &equity.to_string());
        }
        (start, peak.max(equity))
    }

    /// Minutes to or since the nearest high-impact (red-folder) release that moves [symbol]; None with nothing in the calendar.
    fn minutes_to_news(&self, symbol: &str) -> Option<f64> {
        let cal = self.news.snapshot().calendar?;
        let now = now_ms() as f64 / 1000.0;
        let moves = crate::calendar::news_currencies(symbol);
        cal.events
            .iter()
            .filter(|e| e.importance.eq_ignore_ascii_case("high"))
            .filter(|e| {
                moves.as_ref().map_or(true, |list| {
                    list.iter().any(|c| e.currency.eq_ignore_ascii_case(c))
                })
            })
            .map(|e| (e.timestamp - now).abs() / 60.0)
            .fold(None, |best: Option<f64>, m| {
                Some(best.map_or(m, |b| b.min(m)))
            })
    }

    /// Minutes to or since ANY scheduled release (high, medium, or low) that moves [symbol].
    fn minutes_to_all_news(&self, symbol: &str) -> Option<f64> {
        let cal = self.news.snapshot().calendar?;
        let now = now_ms() as f64 / 1000.0;
        let moves = crate::calendar::news_currencies(symbol);
        cal.events
            .iter()
            .filter(|e| {
                moves.as_ref().map_or(true, |list| {
                    list.iter().any(|c| e.currency.eq_ignore_ascii_case(c))
                })
            })
            .map(|e| (e.timestamp - now).abs() / 60.0)
            .fold(None, |best: Option<f64>, m| {
                Some(best.map_or(m, |b| b.min(m)))
            })
    }

    /// The clock and the account as every rule reads them.
    fn rule_facts_now(&self, snap: &AccountSnapshot, own: bool, symbol: &str) -> Facts {
        self.rule_facts_at(snap, own, symbol, true)
    }

    /// The same facts; with [record] false nothing is written (the status read for the ticket).
    fn rule_facts_at(
        &self,
        snap: &AccountSnapshot,
        own: bool,
        symbol: &str,
        record: bool,
    ) -> Facts {
        let now = now_ms();
        let day_start = if record {
            self.day_start_equity(snap.equity)
        } else {
            self.kv_num(&format!("day_start_equity:{}", day_now()))
                .unwrap_or(snap.equity)
        };
        let (week_start, peak) = self.week_start_and_peak(snap.equity, record);
        let pct = |from: f64| {
            if from > 0.0 {
                (snap.equity - from) / from * 100.0
            } else {
                0.0
            }
        };
        let (losses_day, loss_streak) = self.losses_today();
        let since = |at: Option<f64>| at.map(|ms| (now as f64 - ms) / 60_000.0);
        Facts {
            own,
            symbol: symbol.to_string(),
            open_trades: snap.positions.len() as u32,
            open_trades_symbol: snap.positions.iter().filter(|p| p.symbol == symbol).count() as u32,
            day_pnl_pct: pct(day_start),
            week_pnl_pct: pct(week_start),
            drawdown_pct: if peak > 0.0 {
                (peak - snap.equity) / peak * 100.0
            } else {
                0.0
            },
            trades_day: self.own_entries_today(),
            trades_day_symbol: self.kv_today(&format!("rule_entries:{}", sym_key(symbol))),
            losses_day,
            loss_streak,
            win_streak: self.kv_today("rule_win_streak"),
            minutes_since_loss: since(self.last_loss_ms().map(|v| v as f64)),
            minutes_since_loss_symbol: since(
                self.kv_num(&format!("rule_last_loss_ms:{}", sym_key(symbol))),
            ),
            // Thursday 1 Jan 1970 is weekday 4.
            weekday: ((day_now() + 3).rem_euclid(7) + 1) as u8,
            minute_of_day_utc: ((now / 60_000).rem_euclid(1440)) as u32,
            day_utc: now / 86_400_000,
            ..Facts::default()
        }
    }

    /// Everything an entry rule reads about this order. [order] is (symbol, buy, lots, entry price, sl, tp);
    /// [risk] is what it loses at its stop, in money. With [record] false nothing is written.
    fn rule_entry_facts(
        &self,
        book: &Book,
        snap: &AccountSnapshot,
        own: bool,
        order: (&str, bool, f64, f64, f64, f64),
        risk: f64,
        unprotected: bool,
        record: bool,
    ) -> Facts {
        let (symbol, buy, lots, entry, sl, tp) = order;
        let mut facts = self.rule_facts_at(snap, own, symbol, record);
        facts.buy = buy;
        facts.lots = lots;
        facts.has_stop = sl > 0.0;
        let measured = sl > 0.0 && !unprotected && snap.equity > 0.0;
        facts.risk_pct = measured.then(|| risk / snap.equity * 100.0);
        facts.open_risk_pct = if snap.equity > 0.0 {
            (self.ledger.reserved_total().unwrap_or(0.0) + if measured { risk } else { 0.0 })
                / snap.equity
                * 100.0
        } else {
            0.0
        };
        facts.reward_risk = (entry > 0.0 && sl > 0.0 && tp > 0.0 && (entry - sl).abs() > 0.0)
            .then(|| (tp - entry).abs() / (entry - sl).abs());
        let pip = snap.specs.get(symbol).map(|s| s.pip_size()).unwrap_or(0.0);
        facts.spread_pips = snap
            .quotes
            .get(symbol)
            .filter(|q| pip > 0.0 && q.ask >= q.bid && q.bid > 0.0)
            .map(|q| (q.ask - q.bid) / pip);
        facts.adding_to_loser = snap
            .positions
            .iter()
            .any(|p| p.symbol == symbol && (p.side == Side::Buy) == buy && p.profit < 0.0);
        if book
            .rules
            .iter()
            .any(|r| r.limit.metric == Metric::MinutesToNews)
        {
            facts.minutes_to_news = self.minutes_to_news(symbol);
        }
        if book
            .rules
            .iter()
            .any(|r| r.limit.metric == Metric::MinutesToAllNews)
        {
            facts.minutes_to_all_news = self.minutes_to_all_news(symbol);
        }
        if book
            .rules
            .iter()
            .any(|r| r.limit.metric == Metric::WithTrend)
        {
            let read = |name: &str| {
                crate::candles::Timeframe::parse(name).and_then(|tf| self.trend_up(symbol, tf))
            };
            facts.trend_h1 = read("H1");
            facts.trend_h4 = read("H4");
            facts.trend_d1 = read("D1");
        }
        facts
    }

    /// The latch a rule set: (until, message), or None.
    fn latch(&self) -> Option<(i64, String)> {
        self.ledger
            .kv_get(LATCH)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<(i64, String)>(&v).ok())
    }

    /// Hold new trades until [until] with [message]; a longer hold already in force is kept.
    fn set_latch(&self, until: i64, message: &str) {
        if let Some((held, _)) = self.latch() {
            if held >= until && now_ms() < held {
                return;
            }
        }
        let _ = self.ledger.kv_set(
            LATCH,
            &serde_json::to_string(&(until, message.to_string())).unwrap_or_default(),
        );
    }

    /// Where chained rule [id] stands today (nothing fired on a new day).
    pub fn rule_chain_progress(&self, id: &str) -> rulebook::Progress {
        let p: rulebook::Progress = self
            .ledger
            .kv_get(&format!("{CHAIN}{id}"))
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        if p.day == day_now() {
            p
        } else {
            rulebook::Progress {
                day: day_now(),
                ..Default::default()
            }
        }
    }

    /// A chained rule whose first link already fired today and holds trading by its latch,
    /// so the entry check does not set its pause again. A chain led by "no new trades"
    /// keeps refusing while broken, like a plain rule.
    fn chain_started(&self, r: &Rule) -> bool {
        !r.then.is_empty()
            && r.action != Action::Refuse
            && self.rule_chain_progress(&r.id).fired_on(day_now()) > 0
    }

    /// Move every chained rule on with [facts_for] (the facts a rule is read with): each link
    /// that is due fires once, in order. A pause or stop holds new trades; a close is queued
    /// for the upkeep loop, with the trades open now. Answers the latch message set, if any.
    fn rule_chains_advance(
        &self,
        book: &Book,
        snap: &AccountSnapshot,
        facts_for: &dyn Fn(&Rule) -> Facts,
    ) -> Option<String> {
        let mut held = None;
        for r in book.rules.iter().filter(|r| !r.then.is_empty()) {
            let key = format!("{CHAIN}{}", r.id);
            let mut p: rulebook::Progress = self
                .ledger
                .kv_get(&key)
                .ok()
                .flatten()
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default();
            let facts = facts_for(r);
            let before = p.clone();
            let fired = rulebook::advance(r, &mut p, &facts, now_ms());
            if p != before {
                let _ = self
                    .ledger
                    .kv_set(&key, &serde_json::to_string(&p).unwrap_or_default());
            }
            for (link, action) in fired {
                let message = if link == 1 {
                    rulebook::refusal_text(r, &facts)
                } else {
                    rulebook::step_message(r, link)
                };
                match action {
                    Action::StopForDay => {
                        self.set_latch((day_now() + 1) * 86_400_000, &message);
                        held = Some(message.clone());
                    }
                    Action::PauseMinutes(n) => {
                        self.set_latch(now_ms() + n as i64 * 60_000, &message);
                        held = Some(message.clone());
                    }
                    Action::CloseTrades => {
                        let tickets: Vec<i64> = snap
                            .positions
                            .iter()
                            .filter(|p| rulebook::covers_symbol(&r.when.symbols, &p.symbol))
                            .map(|p| p.ticket)
                            .collect();
                        let mut queue = self.chain_closes();
                        queue.push(ChainClose {
                            rule_id: r.id.clone(),
                            link,
                            message: message.clone(),
                            tickets,
                        });
                        let _ = self.ledger.kv_set(
                            CHAIN_CLOSE,
                            &serde_json::to_string(&queue).unwrap_or_default(),
                        );
                    }
                    Action::Refuse => {}
                }
                self.emit(Event::Warning { message });
            }
        }
        held
    }

    /// Chained rules after a losing close: it can set off the next link.
    pub(super) fn rule_chains_after_close(&self, snap: &AccountSnapshot) {
        let book = self.rulebook();
        if !book.rules.iter().any(|r| !r.then.is_empty()) {
            return;
        }
        self.rule_chains_advance(&book, snap, &|r: &Rule| self.rule_chain_facts(snap, r));
    }

    /// The facts a chain is read with away from an order. Losses count whatever market and
    /// whoever placed the trade, as the day's loss count always has; the rule's own market
    /// and who it is for decide which trades it holds back.
    fn rule_chain_facts(&self, snap: &AccountSnapshot, r: &Rule) -> Facts {
        let symbol = r.when.symbols.first().cloned().unwrap_or_default();
        self.rule_facts_now(snap, r.when.who != rulebook::Who::Auto, &symbol)
    }

    fn chain_closes(&self) -> Vec<ChainClose> {
        self.ledger
            .kv_get(CHAIN_CLOSE)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default()
    }

    /// A chain link asked for trades to be closed and they are not done yet.
    pub(super) fn rule_chain_close_waiting(&self) -> bool {
        !self.chain_closes().is_empty()
    }

    /// Once a minute: chains whose next link is about the day's result move on without a
    /// close to set them off, then any closes they asked for are made.
    pub(super) async fn rule_chains_upkeep(&self, minute: bool) {
        if minute {
            let book = self.rulebook();
            if book.rules.iter().any(|r| !r.then.is_empty()) {
                if let Some(snap) = self.snapshot() {
                    self.rule_chains_advance(&book, &snap, &|r: &Rule| {
                        self.rule_chain_facts(&snap, r)
                    });
                }
            }
        }
        self.rule_chain_closes().await;
    }

    /// Close the trades chain links asked for, through the normal order path (`rule:<rule>:s<link>:<ticket>`),
    /// three tries a trade at most, as the holding rules do. A request is done once none of its trades is left.
    async fn rule_chain_closes(&self) {
        let queue = self.chain_closes();
        if queue.is_empty() {
            return;
        }
        let Some(snap) = self.snapshot() else { return };
        let mut left = Vec::new();
        for c in queue.clone() {
            let mut waiting = Vec::new();
            for &ticket in &c.tickets {
                let Some(p) = snap.positions.iter().find(|p| p.ticket == ticket) else {
                    continue;
                };
                let tries_key = format!("rule_close_tries:{ticket}");
                let tries = self.kv_num(&tries_key).unwrap_or(0.0) as u32;
                if tries >= 3 {
                    continue;
                }
                let base = format!("rule:{}:s{}:{ticket}", c.rule_id, c.link);
                let id = if tries == 0 {
                    base
                } else {
                    format!("{base}:{}", tries + 1)
                };
                let req = MutateRequest {
                    client_mutation_id: id,
                    risk_cash: None,
                    command: BrokerCommand::ClosePosition {
                        ticket,
                        volume: None,
                    },
                };
                if matches!(self.mutate(req).await, Ok(r) if r.ok) {
                    self.emit(Event::Warning {
                        message: format!("Closed {} #{ticket}: {}", p.symbol, c.message),
                    });
                } else {
                    let _ = self.ledger.kv_set(&tries_key, &(tries + 1).to_string());
                    if tries + 1 >= 3 {
                        self.emit(Event::Warning { message: format!("Your rule says close {} #{ticket}, and the broker refused three times. Close it yourself.", p.symbol) });
                    } else {
                        waiting.push(ticket);
                    }
                }
            }
            if !waiting.is_empty() {
                left.push(ChainClose {
                    tickets: waiting,
                    ..c
                });
            }
        }
        // A close asked for while these were being made (a close can set off the next link) is kept.
        left.extend(
            self.chain_closes()
                .into_iter()
                .filter(|c| !queue.contains(c)),
        );
        let _ = self.ledger.kv_set(
            CHAIN_CLOSE,
            &serde_json::to_string(&left).unwrap_or_default(),
        );
    }

    /// Where the owner's rules stand for an order about to be placed, line by line, for the
    /// ticket. Read-only: the latch is only read, and nothing is written.
    pub fn rule_status(
        &self,
        symbol: &str,
        buy: bool,
        lots: f64,
        sl: f64,
        tp: f64,
        own: bool,
    ) -> Vec<RuleLine> {
        let book = self.rulebook();
        if book.rules.is_empty() {
            return Vec::new();
        }
        let Some(snap) = self.snapshot() else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        if let Some((until, _)) = self
            .ledger
            .kv_get(LATCH)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<(i64, String)>(&v).ok())
        {
            if now_ms() < until {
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
        }
        let entry = snap
            .quotes
            .get(symbol)
            .map(|q| if buy { q.ask } else { q.bid })
            .unwrap_or(0.0);
        let cmd = BrokerCommand::Market {
            symbol: symbol.to_string(),
            side: if buy { Side::Buy } else { Side::Sell },
            volume: lots,
            sl,
            tp,
            comment: String::new(),
        };
        let risk = crate::entry_preflight::entry_risk(&cmd, &snap, None, false)
            .map(|(r, _)| r)
            .unwrap_or(0.0);
        let facts = self.rule_entry_facts(
            &book,
            &snap,
            own,
            (symbol, buy, lots, entry, sl, tp),
            risk,
            false,
            false,
        );
        for r in book
            .rules
            .iter()
            .filter(|r| rulebook::applies(r, rulebook::Event::Entry, &facts))
        {
            if self.chain_started(r) {
                let done = self.rule_chain_progress(&r.id).fired_on(day_now());
                lines.push(RuleLine {
                    rule_id: r.id.clone(),
                    text: rulebook::describe(r),
                    status: format!(
                        "step {done} of {} reached today; starts over at the next trading day",
                        r.then.len() + 1
                    ),
                    blocking: false,
                });
                continue;
            }
            let broken = rulebook::broken(r, &facts);
            let status = if broken {
                format!("would refuse: {}", rulebook::refusal_text(r, &facts))
            } else {
                rule_status_words(r, &facts)
            };
            lines.push(RuleLine {
                rule_id: r.id.clone(),
                text: rulebook::describe(r),
                status,
                blocking: broken,
            });
        }
        lines
    }

    /// The owner's rules against a new entry. [risk] is what it loses at its stop, in money.
    pub(super) fn rule_check_entry(
        &self,
        id: &str,
        cmd: &BrokerCommand,
        snap: &AccountSnapshot,
        risk: f64,
        unprotected: bool,
    ) -> Result<(), EngineError> {
        let book = self.rulebook();
        if book.rules.is_empty() {
            return Ok(());
        }
        // A "stop for the day" or "pause" a rule set earlier still holds.
        if let Some((until, message)) = self
            .ledger
            .kv_get(LATCH)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<(i64, String)>(&v).ok())
        {
            if now_ms() < until {
                return Err(EngineError::Invalid(message));
            }
        }
        let (symbol, buy, lots, entry, sl, tp) = match cmd {
            BrokerCommand::Market {
                symbol,
                side,
                volume,
                sl,
                tp,
                ..
            } => {
                let buy = *side == Side::Buy;
                (
                    symbol.as_str(),
                    buy,
                    *volume,
                    snap.quotes
                        .get(symbol)
                        .map(|q| if buy { q.ask } else { q.bid })
                        .unwrap_or(0.0),
                    *sl,
                    *tp,
                )
            }
            BrokerCommand::Pending {
                symbol,
                kind,
                volume,
                price,
                sl,
                tp,
                ..
            } => (
                symbol.as_str(),
                kind.side() == Side::Buy,
                *volume,
                *price,
                *sl,
                *tp,
            ),
            _ => return Ok(()),
        };
        let facts = self.rule_entry_facts(
            &book,
            snap,
            !automatic_entry(id),
            (symbol, buy, lots, entry, sl, tp),
            risk,
            unprotected,
            true,
        );
        // A chain that is due fires here too (a close the desk has not seen yet), once.
        if book.rules.iter().any(|r| !r.then.is_empty()) {
            if let Some(message) = self.rule_chains_advance(&book, snap, &|_r: &Rule| facts.clone())
            {
                return Err(EngineError::Invalid(message));
            }
        }
        let rules: Vec<Rule> = book
            .rules
            .iter()
            .filter(|r| !self.chain_started(r))
            .cloned()
            .collect();
        match rulebook::check(&rules, rulebook::Event::Entry, &facts) {
            Ok(()) => Ok(()),
            Err(refusal) => {
                let until = match refusal.action {
                    Action::StopForDay => Some((day_now() + 1) * 86_400_000),
                    Action::PauseMinutes(n) => Some(now_ms() + n as i64 * 60_000),
                    _ => None,
                };
                if let Some(until) = until {
                    self.set_latch(until, &refusal.message);
                }
                Err(EngineError::Invalid(refusal.message))
            }
        }
    }

    /// The owner's rules against a change of stop on an open position.
    pub(super) fn rule_check_stop_change(
        &self,
        id: &str,
        ticket: i64,
        new_sl: f64,
    ) -> Result<(), EngineError> {
        let book = self.rulebook();
        if !book
            .rules
            .iter()
            .any(|r| r.when.event == rulebook::Event::StopChange)
        {
            return Ok(());
        }
        let Some(snap) = self.snapshot() else {
            return Ok(());
        };
        let Some(p) = snap.positions.iter().find(|p| p.ticket == ticket) else {
            return Ok(());
        };
        let mut facts = self.rule_facts_now(&snap, !automatic_entry(id), &p.symbol);
        facts.buy = p.side == Side::Buy;
        facts.stop_removed = p.sl > 0.0 && new_sl <= 0.0;
        facts.stop_further = p.sl > 0.0
            && new_sl > 0.0
            && if facts.buy {
                new_sl < p.sl - 1e-9
            } else {
                new_sl > p.sl + 1e-9
            };
        rulebook::check(&book.rules, rulebook::Event::StopChange, &facts)
            .map_err(|r| EngineError::Invalid(r.message))
    }

    /// The holding rules ("no trade held overnight", "closed before the weekend"):
    /// once a minute, off the tick path, each open trade a rule says may not be
    /// held is closed through the normal order path. The id `rule:<rule>:<ticket>`
    /// makes it once per trade; a close the broker refused is tried again on the
    /// next pass, three times at most (`:2`, `:3`), and then said.
    pub(super) async fn rule_close_holding(&self) {
        let book = self.rulebook();
        if !book
            .rules
            .iter()
            .any(|r| r.when.event == rulebook::Event::Holding && r.action == Action::CloseTrades)
        {
            return;
        }
        let Some(snap) = self.snapshot() else { return };
        let basket_tickets: std::collections::HashSet<i64> = self
            .signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .filter(|b| b.closed_ms == 0)
            .flat_map(|b| b.tickets.iter().copied())
            .collect();
        for p in &snap.positions {
            let own = !p.comment.starts_with("st:") && !basket_tickets.contains(&p.ticket);
            let mut facts = self.rule_facts_now(&snap, own, &p.symbol);
            facts.buy = p.side == Side::Buy;
            let Err(refusal) = rulebook::check(&book.rules, rulebook::Event::Holding, &facts)
            else {
                continue;
            };
            if refusal.action != Action::CloseTrades {
                continue;
            }
            let tries_key = format!("rule_close_tries:{}", p.ticket);
            let tries = self.kv_num(&tries_key).unwrap_or(0.0) as u32;
            if tries >= 3 {
                continue;
            }
            let base = format!("rule:{}:{}", refusal.rule_id, p.ticket);
            let id = if tries == 0 {
                base
            } else {
                format!("{base}:{}", tries + 1)
            };
            let req = MutateRequest {
                client_mutation_id: id,
                risk_cash: None,
                command: BrokerCommand::ClosePosition {
                    ticket: p.ticket,
                    volume: None,
                },
            };
            let ok = matches!(self.mutate(req).await, Ok(r) if r.ok);
            if ok {
                self.emit(Event::Warning {
                    message: format!("Closed {} #{}: {}", p.symbol, p.ticket, refusal.message),
                });
            } else {
                let _ = self.ledger.kv_set(&tries_key, &(tries + 1).to_string());
                if tries + 1 >= 3 {
                    self.emit(Event::Warning { message: format!("Your rule says close {} #{}, and the broker refused three times. Close it yourself.", p.symbol, p.ticket) });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rulebook::{ChainStep, Event as On, Limit, Op, When, Who, Window};
    use crate::transport::sim::SimTransport;

    fn rule(metric: Metric, op: Op, value: f64, action: Action) -> Rule {
        Rule {
            id: String::new(),
            note: String::new(),
            when: When {
                event: metric.event(),
                who: Who::All,
                symbols: Vec::new(),
                days: Vec::new(),
                hours: None,
            },
            limit: Limit {
                metric,
                op,
                value,
                window: Window::Trade,
            },
            action,
            since_ms: 0,
            then: vec![],
        }
    }
    fn market(id: &str, sl: f64) -> MutateRequest {
        MutateRequest {
            client_mutation_id: id.into(),
            command: BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.1,
                sl,
                tp: 0.0,
                comment: String::new(),
            },
            risk_cash: Some(100.0),
        }
    }
    async fn ready() -> (SimTransport, Arc<Engine>) {
        let sim = SimTransport::new(10_000.0);
        sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
        let mut s = Settings::default();
        s.transport = crate::settings::TransportConfig::Sim;
        let ledger = Arc::new(Ledger::open_memory().unwrap());
        ledger.activate_account(1, "Sim").unwrap();
        let e = Engine::new(
            "test",
            s,
            ledger,
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(sim.clone()),
        );
        e.refresh_snapshot().await.unwrap();
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        (sim, e)
    }

    #[tokio::test]
    async fn a_rule_in_the_book_refuses_the_order_and_an_empty_book_does_nothing() {
        let (_sim, e) = ready().await;
        assert!(
            e.mutate(market("a1", 1990.0)).await.unwrap().ok,
            "no rules: the order goes through"
        );
        // 0.1 lots with a 10-dollar stop on a 10,000 account risks about 1%: over a 0.5% limit.
        let book = e
            .rulebook_add(rule(Metric::RiskPct, Op::Max, 0.5, Action::Refuse))
            .unwrap();
        assert_eq!(book.rules.len(), 1);
        let refused = e
            .mutate(market("a2", 1990.0))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("non-negotiable") && refused.contains("0.5"),
            "{refused}"
        );
        // The rule is in its first day: removing it applies at once, and the order goes through again.
        let id = book.rules[0].id.clone();
        assert!(e.rulebook_remove(&id).unwrap().rules.is_empty());
        assert!(e.mutate(market("a3", 1990.0)).await.unwrap().ok);
    }

    #[tokio::test]
    async fn the_ticket_status_counts_what_is_left_marks_what_would_refuse_and_writes_nothing() {
        let (_sim, e) = ready().await;
        assert!(
            e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, true)
                .is_empty(),
            "no rules, no lines"
        );
        e.rulebook_add(rule(Metric::TradesDay, Op::Max, 3.0, Action::Refuse))
            .unwrap();
        e.count_own_entry();
        let lines = e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, true);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].status, "2 of 3 left today");
        assert!(!lines[0].blocking);
        // 0.1 lots with a 10-dollar stop risks about 1%: over a 0.5% limit.
        e.rulebook_add(rule(Metric::RiskPct, Op::Max, 0.5, Action::Refuse))
            .unwrap();
        // A stop that would pause the desk if the order were really placed.
        e.rulebook_add(rule(Metric::OpenTrades, Op::Max, 0.0, Action::StopForDay))
            .unwrap();
        let lines = e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, true);
        assert_eq!(lines.len(), 3);
        assert!(
            lines[1].blocking && lines[1].status.starts_with("would refuse:"),
            "{:?}",
            lines[1]
        );
        assert!(lines[2].blocking);
        let again = e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, true);
        assert_eq!(lines, again, "asking twice answers the same");
        assert!(
            e.ledger.kv_get(LATCH).unwrap().is_none(),
            "asking never sets the latch"
        );
        assert!(e.ledger.kv_get("rule_equity_peak").unwrap().is_none());
        assert!(
            e.ledger
                .kv_get(&format!("rule_week_start:{}", (day_now() + 3) / 7))
                .unwrap()
                .is_none()
        );
        // A rule that is for the desk's own trades only does not show on an automatic order.
        assert_eq!(
            e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, false).len(),
            3,
            "the rules here cover everyone"
        );
        // The latch, when a rule has set it, is the first line.
        let until = now_ms() + 30 * 60_000;
        e.ledger
            .kv_set(
                LATCH,
                &serde_json::to_string(&(until, "paused".to_string())).unwrap(),
            )
            .unwrap();
        let lines = e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, true);
        assert_eq!(lines.len(), 4);
        assert!(
            lines[0].blocking
                && lines[0].status.starts_with("Paused by your rule until ")
                && lines[0].status.ends_with(" UTC"),
            "{:?}",
            lines[0]
        );
    }

    #[tokio::test]
    async fn a_stop_only_comes_closer_when_the_book_says_so_and_stop_for_the_day_latches() {
        let (_sim, e) = ready().await;
        let r = e.mutate(market("b1", 1990.0)).await.unwrap();
        let ticket = r.position.unwrap();
        e.refresh_snapshot().await.unwrap();
        e.rulebook_add(rule(Metric::StopFurther, Op::Is, 1.0, Action::Refuse))
            .unwrap();
        let widen = MutateRequest {
            client_mutation_id: "b2".into(),
            command: BrokerCommand::ModifyPosition {
                ticket,
                sl: 1980.0,
                tp: 0.0,
            },
            risk_cash: None,
        };
        assert!(
            e.mutate(widen)
                .await
                .unwrap_err()
                .to_string()
                .contains("further away")
        );
        let tighten = MutateRequest {
            client_mutation_id: "b3".into(),
            command: BrokerCommand::ModifyPosition {
                ticket,
                sl: 1995.0,
                tp: 0.0,
            },
            risk_cash: None,
        };
        assert!(e.mutate(tighten).await.unwrap().ok);
        // One trade open and a limit of one: the next entry is refused and the day is stopped.
        e.rulebook_add(rule(Metric::OpenTrades, Op::Max, 1.0, Action::StopForDay))
            .unwrap();
        let first = e
            .mutate(market("b4", 1990.0))
            .await
            .unwrap_err()
            .to_string();
        assert!(first.contains("until tomorrow"), "{first}");
        assert!(
            e.ledger.kv_get(LATCH).unwrap().is_some(),
            "the stop for the day is kept"
        );
    }

    #[tokio::test]
    async fn the_fixed_rules_move_into_the_book_once_and_are_not_free_to_drop() {
        let (_sim, e) = ready().await;
        e.ledger
            .kv_set(
                crate::legacy_rules::KV_KEY,
                r#"{"rules":{"daily_loss_pct":3.0,"require_stop":true}}"#,
            )
            .unwrap();
        let book = e.rulebook_adopt_legacy().unwrap();
        assert_eq!(book.rules.len(), 2);
        assert_eq!(
            e.ledger.kv_get(crate::legacy_rules::KV_KEY).unwrap(),
            None,
            "the fixed set is cleared"
        );
        assert_eq!(e.rulebook_day_loss_pct(), 3.0);
        assert_eq!(
            e.state().today.unwrap().loss_limit_pct,
            3.0,
            "Today still shows the limit"
        );
        // They were in force before, so removing one waits 24 hours.
        let after = e.rulebook_remove(&book.rules[0].id).unwrap();
        assert_eq!((after.rules.len(), after.pending.len()), (2, 1));
        assert_eq!(
            e.rulebook_adopt_legacy().unwrap().rules.len(),
            2,
            "adopting again adds nothing"
        );
        let _ = On::Entry;
    }

    /// What an older app left in the ledger: the fixed rules, as their own screen saved them.
    const OLD_KV: &str = r#"{"rules":{"daily_loss_pct":3.0,"max_trades_per_day":1,"cooldown_after_loss_min":0,"require_stop":true,
        "with_trend":"h4","max_losses_in_a_row":2,"max_losses_per_day":0,"max_risk_pct":0.0,"min_rr":0.0,"max_open_trades":0,"keep_stop":true},
        "pending":{"rules":{},"requested_ms":1,"effective_ms":2}}"#;

    #[tokio::test]
    async fn an_old_phones_fixed_rules_move_into_the_book_when_the_engine_starts() {
        let ledger = Arc::new(Ledger::open_memory().unwrap());
        ledger.kv_set("non_negotiables", OLD_KV).unwrap();
        let start = || {
            Engine::new(
                "test",
                Settings::default(),
                ledger.clone(),
                Arc::new(BarStore::open_memory().unwrap()),
                Arc::new(SimTransport::new(10_000.0)),
            )
        };
        let e = start();
        let book = e.rulebook();
        let mut metrics: Vec<Metric> = book.rules.iter().map(|r| r.limit.metric).collect();
        metrics.sort_by_key(|m| format!("{m:?}"));
        // A loosening asked for and long since due (the "pending" above) applies first, as it would have: all off.
        assert!(
            book.rules.is_empty(),
            "the finished wait applied before the move: {metrics:?}"
        );
        assert_eq!(
            ledger.kv_get("non_negotiables").unwrap(),
            None,
            "the old rules are cleared"
        );

        // Without a finished wait, every rule on comes across, past its free day.
        let still: serde_json::Value = serde_json::from_str(OLD_KV).unwrap();
        ledger
            .kv_set(
                "non_negotiables",
                &serde_json::json!({ "rules": still["rules"] }).to_string(),
            )
            .unwrap();
        let e = start();
        let book = e.rulebook();
        let mut metrics: Vec<String> = book
            .rules
            .iter()
            .map(|r| format!("{:?}", r.limit.metric))
            .collect();
        metrics.sort();
        assert_eq!(
            metrics,
            [
                "DayPnlPct",
                "HasStop",
                "LossStreak",
                "StopFurther",
                "StopRemoved",
                "TradesDay",
                "WithTrend"
            ]
        );
        assert!(
            book.rules
                .iter()
                .all(|r| r.since_ms <= now_ms() - rulebook::SETTLE_MS),
            "they were in force before"
        );
        assert_eq!(e.rulebook_day_loss_pct(), 3.0);
        // Starting again adds nothing.
        drop(e);
        assert_eq!(start().rulebook().rules.len(), 7);
    }

    #[tokio::test]
    async fn a_holding_rule_closes_the_trade_once_and_only_for_whom_it_covers() {
        let (_sim, e) = ready().await;
        let ticket = e
            .mutate(market("h1", 1990.0))
            .await
            .unwrap()
            .position
            .unwrap();
        e.refresh_snapshot().await.unwrap();
        // A window of one minute that is not now: whatever the clock says, the trade is held outside it.
        let now_min = ((now_ms() / 60_000).rem_euclid(1440)) as u32;
        let hours = crate::rulebook::Hours {
            from_min: (now_min + 5) % 1440,
            to_min: (now_min + 6) % 1440,
            utc_offset_min: 0,
            zone: crate::rulebook::Zone::Fixed,
        };
        let mut auto_only = rule(Metric::HoldingOvernight, Op::Is, 1.0, Action::CloseTrades);
        auto_only.when.hours = Some(hours);
        auto_only.when.who = Who::Auto;
        e.rulebook_add(auto_only).unwrap();
        e.rule_close_holding().await;
        e.refresh_snapshot().await.unwrap();
        assert!(
            e.snapshot()
                .unwrap()
                .positions
                .iter()
                .any(|p| p.ticket == ticket),
            "a rule for automatic trades leaves a hand trade alone"
        );
        let mut everyone = rule(Metric::HoldingOvernight, Op::Is, 1.0, Action::CloseTrades);
        everyone.when.hours = Some(hours);
        let book = e.rulebook_add(everyone).unwrap();
        e.rule_close_holding().await;
        e.refresh_snapshot().await.unwrap();
        assert!(
            e.snapshot().unwrap().positions.is_empty(),
            "the trade is closed"
        );
        assert!(
            e.ledger
                .kv_get(&format!("rule_close_tries:{ticket}"))
                .unwrap()
                .is_none(),
            "closed first time"
        );
        let _ = book;
        // Running again with nothing open does nothing and fails nothing.
        e.rule_close_holding().await;
        assert!(
            e.ledger
                .kv_get(&format!("rule_close_tries:{ticket}"))
                .unwrap()
                .is_none()
        );
    }

    /// "After 2 losses in a row pause for 30 minutes, and if I lose again (the same day) stop for the day, then close what is open."
    fn chain() -> Rule {
        let mut r = rule(Metric::LossStreak, Op::Max, 2.0, Action::PauseMinutes(30));
        r.then = vec![
            ChainStep {
                after: Some(Limit {
                    metric: Metric::LossesDay,
                    op: Op::Max,
                    value: 1.0,
                    window: Window::Day,
                }),
                same_day: true,
                action: Action::StopForDay,
            },
            ChainStep {
                after: None,
                same_day: false,
                action: Action::CloseTrades,
            },
        ];
        r
    }

    #[tokio::test]
    async fn a_chain_pauses_then_stops_then_closes_in_order_and_once() {
        let (_sim, e) = ready().await;
        let id = e.rulebook_add(chain()).unwrap().rules[0].id.clone();
        assert!(e.mutate(market("c1", 1990.0)).await.unwrap().ok);
        e.refresh_snapshot().await.unwrap();
        let snap = e.snapshot().unwrap();
        // One loss: nothing yet.
        e.note_close(-5.0);
        e.rule_chains_after_close(&snap);
        assert!(e.latch().is_none());
        assert_eq!(e.rule_chain_progress(&id).fired_on(day_now()), 0);
        // The second loss in a row: the first link pauses trading for 30 minutes from now.
        e.note_close(-5.0);
        e.rule_chains_after_close(&snap);
        let (until, message) = e.latch().expect("the pause holds new trades");
        assert!(
            message.contains("2 losses in a row") && message.contains("30 min"),
            "{message}"
        );
        assert!(until > now_ms() + 29 * 60_000 && until <= now_ms() + 30 * 60_000);
        assert_eq!(e.rule_chain_progress(&id).fired_on(day_now()), 1);
        assert!(
            e.mutate(market("c2", 1990.0))
                .await
                .unwrap_err()
                .to_string()
                .contains("30 min")
        );
        // The pause is over: the first link does not fire again, and a trade goes through.
        e.ledger
            .kv_set(
                LATCH,
                &serde_json::to_string(&(now_ms() - 1, "over".to_string())).unwrap(),
            )
            .unwrap();
        assert!(
            e.mutate(market("c3", 1990.0)).await.unwrap().ok,
            "a fired link is not set again by the entry check"
        );
        let lines = e.rule_status("XAUUSD", true, 0.1, 1990.0, 0.0, true);
        assert!(
            lines.iter().any(|l| l.rule_id == id
                && !l.blocking
                && l.status.contains("step 1 of 3")
                && l.status.contains("next trading day")),
            "{lines:?}"
        );
        assert!(!e.rule_chain_close_waiting());
        // One more loss: the stop for the day, and straight after it every open trade is queued to close.
        e.refresh_snapshot().await.unwrap();
        let snap = e.snapshot().unwrap();
        assert_eq!(snap.positions.len(), 2);
        e.note_close(-5.0);
        e.rule_chains_after_close(&snap);
        let (until, message) = e.latch().unwrap();
        assert_eq!(until, (day_now() + 1) * 86_400_000);
        assert!(message.contains("step 2 of 3"), "{message}");
        assert_eq!(e.rule_chain_progress(&id).fired_on(day_now()), 3);
        assert!(e.rule_chain_close_waiting());
        // The upkeep closes them through the order path, once.
        e.rule_chains_upkeep(false).await;
        e.refresh_snapshot().await.unwrap();
        assert!(
            e.snapshot().unwrap().positions.is_empty(),
            "every trade is closed"
        );
        assert!(!e.rule_chain_close_waiting());
        // More losses fire nothing more today.
        e.note_close(-5.0);
        e.rule_chains_after_close(&e.snapshot().unwrap());
        assert_eq!(e.rule_chain_progress(&id).fired_ms.len(), 3);
        // The next trading day the chain starts over.
        let mut p = e.rule_chain_progress(&id);
        p.day -= 1;
        e.ledger
            .kv_set(&format!("{CHAIN}{id}"), &serde_json::to_string(&p).unwrap())
            .unwrap();
        assert_eq!(e.rule_chain_progress(&id).fired_on(day_now()), 0);
    }

    #[tokio::test]
    async fn a_longer_hold_is_never_cut_short_by_a_shorter_one() {
        let (_sim, e) = ready().await;
        let tomorrow = (day_now() + 1) * 86_400_000;
        e.set_latch(tomorrow, "stopped");
        e.set_latch(now_ms() + 60_000, "paused");
        assert_eq!(e.latch().unwrap(), (tomorrow, "stopped".to_string()));
    }
}
