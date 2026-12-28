//! Deal history kept in memory in front of a slow broker.
//!
//! On the native session every deal request costs the broker 12-30 s whatever
//! its range (28 Sep, OVH), and the engine, the API and the Python desk each
//! ask several times a minute, so requests queued behind one another. Deals
//! never change once written, so the first request fetches the range asked
//! for and later ones fetch only what is new.
//!
//! The copy is served only while nothing could have added a deal: any send, or
//! a change in the positions, orders or balance the account reports, marks it
//! stale and the next request waits for the new deals. Reconciling a send that
//! is in doubt therefore always sees the broker's latest history. The new
//! deals are fetched in the background the moment the copy goes stale, so by
//! the time a strategy entry or a reconcile asks, they are usually there and
//! nothing on the way to an order waits on the broker.
//!
//! A send cut off by the engine's timeout never reaches the line that marks
//! the copy stale, and a refresh that fails while only age asked for it hands
//! back the copy it has. So the copy cannot promise it is newer than a send:
//! `deals_checked` returns, beside the deals, the time the fetch behind them
//! began, and only that time decides what the history proves absent.
use super::{Capabilities, TickStream, Transport, TransportError};
use crate::candles::Timeframe;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal};
use async_trait::async_trait;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A copy older than this is refreshed even when nothing was seen to change,
/// for deals the account's own updates do not reveal (a deposit, say).
const MAX_AGE: Duration = Duration::from_secs(120);
/// New deals are fetched from this far before the last fetch, so one written
/// with a slightly earlier broker time is not missed.
const OVERLAP_S: i64 = 3_600;
/// History fetched when the engine starts: enough for a month's screen.
const WARM_DAYS: i64 = 35;

#[derive(Default)]
struct Copy {
    account: Option<(String, i64)>,
    /// Deals are complete from this time on; `None` until the first fetch.
    from: Option<i64>,
    deals: BTreeMap<i64, Deal>,
    fetched_until: i64,
    fetched_at: Option<Instant>,
    /// Wall-clock time (unix ms) the last successful fetch was asked for:
    /// the copy holds every deal the broker had written by then.
    fetched_ms: Option<i64>,
    stale: bool,
}

#[derive(Default)]
struct Shared {
    copy: tokio::sync::Mutex<Copy>,
    stale: Mutex<bool>,
    seen: Mutex<Option<String>>,
    /// What the account was worth with its credit, which the balance does not show.
    worth: Mutex<Option<f64>>,
    refreshing: std::sync::atomic::AtomicBool,
}

pub struct CachedDeals {
    inner: Arc<dyn Transport>,
    shared: Arc<Shared>,
}

impl CachedDeals {
    pub fn new(inner: Arc<dyn Transport>) -> Self {
        let this = Self {
            inner,
            shared: Arc::default(),
        };
        this.warm();
        this
    }

    /// The first month of history costs the broker up to a minute, longer than
    /// a screen waits. Fetch it in the background as soon as the engine starts,
    /// again until the session is up and answers.
    fn warm(&self) {
        if std::env::var_os("GD_NO_HISTORY_WARM").is_some() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (inner, shared) = (self.inner.clone(), self.shared.clone());
        runtime.spawn(async move {
            for _ in 0..20 {
                if load(&inner, &shared, now() - WARM_DAYS * 86_400, now() + 60)
                    .await
                    .is_ok()
                {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }

    /// Something may have added a deal: note it and fetch the new ones now,
    /// in the background, one fetch at a time.
    fn mark_stale(&self) {
        use std::sync::atomic::Ordering;
        *self.shared.stale.lock().unwrap() = true;
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.shared.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let (inner, shared) = (self.inner.clone(), self.shared.clone());
        runtime.spawn(async move {
            // Again while something went stale during the fetch.
            loop {
                let from = shared.copy.lock().await.from;
                let Some(from) = from else { break };
                let _ = load(&inner, &shared, from, now() + 60).await;
                if !*shared.stale.lock().unwrap() {
                    break;
                }
            }
            shared.refreshing.store(false, Ordering::SeqCst);
        });
    }
}

fn now() -> i64 {
    crate::engine::now_ms() / 1000
}

/// Credit given or taken back. Too small a change may be the account's equity and its trades read a moment apart.
pub(crate) fn credit_changed(worth: f64, by: f64) -> bool {
    by.abs() > (worth.abs() * 0.005).max(1.0)
}

/// What the account shows that a new deal would change.
fn signature(s: &AccountSnapshot) -> String {
    let mut positions: Vec<_> = s
        .positions
        .iter()
        .map(|p| (p.ticket, (p.volume * 1e8).round() as i64))
        .collect();
    positions.sort();
    let mut orders: Vec<_> = s.orders.iter().map(|o| o.ticket).collect();
    orders.sort();
    format!(
        "{}|{}|{:?}|{:?}|{}",
        s.server,
        s.login,
        positions,
        orders,
        (s.balance * 100.0).round() as i64
    )
}

async fn load(
    inner: &Arc<dyn Transport>,
    shared: &Shared,
    from: i64,
    to: i64,
) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
    let mut copy = shared.copy.lock().await;
    let account = history_account(&inner.snapshot().await?)?;
    if copy.account.as_ref() != Some(&account) {
        *copy = Copy {
            account: Some(account.clone()),
            ..Default::default()
        };
    }
    if std::mem::take(&mut *shared.stale.lock().unwrap()) {
        copy.stale = true;
    }
    let covered = copy.from.is_some_and(|f| f <= from);
    let fresh = copy.fetched_at.is_some_and(|t| t.elapsed() < MAX_AGE) && !copy.stale;
    if !(covered && fresh) {
        let until = now() + 60;
        let start = match copy.from {
            Some(f) if f <= from => (copy.fetched_until - 60 - OVERLAP_S).max(f),
            _ => from,
        };
        let asked_ms = crate::engine::now_ms();
        match inner.deals(start, until).await {
            Ok(fetched) => {
                if history_account(&inner.snapshot().await?)? != account {
                    *copy = Copy::default();
                    return Err(TransportError::Unavailable(
                        "account changed during history fetch".into(),
                    ));
                }
                if !covered {
                    copy.from = Some(copy.from.map_or(from, |f| f.min(from)));
                }
                for d in fetched {
                    copy.deals.insert(d.ticket, d);
                }
                copy.fetched_until = until;
                copy.fetched_at = Some(Instant::now());
                // Either fetch runs up to now: the whole copy is as of this ask.
                copy.fetched_ms = Some(asked_ms);
                copy.stale = false;
            }
            // Only age asked for this refresh: the copy is still whole.
            Err(_) if covered && !copy.stale => {}
            Err(e) => return Err(e),
        }
    }
    let mut out: Vec<Deal> = copy
        .deals
        .values()
        .filter(|d| d.time >= from && d.time < to)
        .cloned()
        .collect();
    out.sort_by_key(|d| (d.time, d.ticket));
    Ok((out, copy.fetched_ms))
}

fn history_account(snapshot: &AccountSnapshot) -> Result<(String, i64), TransportError> {
    if snapshot.login <= 0 || snapshot.server.trim().is_empty() {
        return Err(TransportError::Unavailable(
            "history account is not observed".into(),
        ));
    }
    Ok((snapshot.server.clone(), snapshot.login))
}

#[async_trait]
impl Transport for CachedDeals {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        let s = self.inner.snapshot().await?;
        let seen = signature(&s);
        let mut last = self.shared.seen.lock().unwrap();
        if last.as_deref() != Some(seen.as_str()) {
            if last.is_some() {
                self.mark_stale();
            }
            *last = Some(seen);
        }
        drop(last);
        let worth = s.effective_balance();
        let was = self.shared.worth.lock().unwrap().replace(worth);
        if was.is_some_and(|was| credit_changed(worth, worth - was)) {
            self.mark_stale();
        }
        Ok(s)
    }

    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        self.inner.history(symbol, tf, from, to).await
    }

    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.inner.history_latest(symbol, tf, count, before).await
    }

    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        Ok(self.deals_checked(from, to).await?.0)
    }

    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
        let (inner, shared) = (self.inner.clone(), self.shared.clone());
        // A screen or reconciliation timeout must not discard a slow history
        // response. The mutex coalesces callers; the task finishes the cache.
        tokio::spawn(async move { load(&inner, &shared, from, to).await })
            .await
            .map_err(|e| TransportError::Unavailable(format!("history task stopped: {e}")))?
    }

    fn money_moves(&self, from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        self.inner.money_moves(from)
    }
    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError> {
        self.inner.ticks(symbols).await
    }

    async fn resubscribe(&self, symbols: &[String]) -> Result<(), TransportError> {
        self.inner.resubscribe(symbols).await
    }

    async fn reconnect(&self) {
        self.inner.reconnect().await
    }

    async fn settled(&self, id: &str, receipt: &BrokerResult) {
        self.inner.settled(id, receipt).await;
    }
    fn order_timings(&self) -> Vec<super::timing::OrderTiming> {
        self.inner.order_timings()
    }
    async fn broker_depth(&self, symbol: &str) -> Result<serde_json::Value, TransportError> {
        self.inner.broker_depth(symbol).await
    }
    async fn receipt(
        &self,
        id: &str,
        command: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        self.inner.receipt(id, command).await
    }
    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        let result = self.inner.send(cmd, mutation_id).await;
        self.mark_stale();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DealEntry, Side};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Broker {
        deals: Mutex<Vec<Deal>>,
        asked: Mutex<Vec<(i64, i64)>>,
        fail: std::sync::atomic::AtomicBool,
        balance: Mutex<f64>,
        sends: AtomicUsize,
        account: std::sync::atomic::AtomicI64,
        switch_during_fetch: std::sync::atomic::AtomicBool,
        delay_ms: std::sync::atomic::AtomicU64,
    }

    fn deal(ticket: i64, time: i64) -> Deal {
        Deal {
            ticket,
            order: ticket,
            position_id: ticket,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            entry: DealEntry::Out,
            volume: 0.01,
            price: 1.0,
            profit: 1.0,
            swap: 0.0,
            commission: 0.0,
            time,
            comment: String::new(),
        }
    }

    #[async_trait]
    impl Transport for Broker {
        fn name(&self) -> &'static str {
            "test"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
            Ok(AccountSnapshot {
                balance: *self.balance.lock().unwrap(),
                login: 1 + self.account.load(Ordering::SeqCst),
                server: "s".into(),
                ..Default::default()
            })
        }
        async fn history(
            &self,
            _: &str,
            _: Timeframe,
            _: i64,
            _: i64,
        ) -> Result<Vec<Bar>, TransportError> {
            Ok(vec![])
        }
        async fn history_latest(
            &self,
            _: &str,
            _: Timeframe,
            _: usize,
            _: Option<i64>,
        ) -> Result<Vec<Bar>, TransportError> {
            Ok(vec![])
        }
        async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
            self.asked.lock().unwrap().push((from, to));
            tokio::time::sleep(Duration::from_millis(self.delay_ms.load(Ordering::SeqCst))).await;
            if self.fail.load(Ordering::SeqCst) {
                return Err(TransportError::Timeout);
            }
            if self.switch_during_fetch.swap(false, Ordering::SeqCst) {
                self.account.fetch_add(1, Ordering::SeqCst);
            }
            Ok(self
                .deals
                .lock()
                .unwrap()
                .iter()
                .filter(|d| d.time >= from && d.time < to)
                .cloned()
                .collect())
        }
        async fn ticks(&self, _: &[String]) -> Result<TickStream, TransportError> {
            Err(TransportError::Timeout)
        }
        async fn send(&self, _: &BrokerCommand, _: &str) -> Result<BrokerResult, TransportError> {
            self.sends.fetch_add(1, Ordering::SeqCst);
            Err(TransportError::Timeout)
        }
    }

    fn setup() -> (Arc<Broker>, CachedDeals) {
        let broker = Arc::new(Broker::default());
        let t = now();
        broker
            .deals
            .lock()
            .unwrap()
            .extend([deal(1, t - 5 * 86400), deal(2, t - 3600)]);
        let cached = CachedDeals {
            inner: broker.clone(),
            shared: Arc::default(),
        };
        (broker, cached)
    }

    #[tokio::test]
    async fn a_second_request_inside_the_range_is_answered_from_memory() {
        let (broker, cached) = setup();
        let t = now();
        assert_eq!(cached.deals(t - 7 * 86400, t + 60).await.unwrap().len(), 2);
        assert_eq!(
            cached
                .deals(t - 86400, t + 60)
                .await
                .unwrap()
                .iter()
                .map(|d| d.ticket)
                .collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(broker.asked.lock().unwrap().len(), 1);
        // Wider than what is held: fetched.
        cached.deals(t - 30 * 86400, t + 60).await.unwrap();
        assert_eq!(broker.asked.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_cancelled_reader_does_not_cancel_the_cache_fill() {
        let (broker, cached) = setup();
        let cached = Arc::new(cached);
        broker.delay_ms.store(60, Ordering::SeqCst);
        let reader = tokio::spawn({
            let cached = cached.clone();
            async move { cached.deals(now() - 7 * 86400, now() + 60).await }
        });
        while broker.asked.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        reader.abort();
        let _ = reader.await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            cached
                .deals(now() - 7 * 86400, now() + 60)
                .await
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            broker.asked.lock().unwrap().len(),
            1,
            "the original broker response populated the cache"
        );
    }

    #[tokio::test]
    async fn construction_warms_history_without_a_screen_request() {
        let broker = Arc::new(Broker::default());
        let _cached = CachedDeals::new(broker.clone());
        for _ in 0..50 {
            if !broker.asked.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(broker.asked.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_new_account_never_inherits_the_previous_accounts_history() {
        let (broker, cached) = setup();
        let t = now();
        assert_eq!(cached.deals(t - 7 * 86400, t + 60).await.unwrap().len(), 2);
        broker.account.store(1, Ordering::SeqCst);
        *broker.deals.lock().unwrap() = vec![deal(3, t)];
        let got = cached.deals(t - 7 * 86400, t + 60).await.unwrap();
        assert_eq!(got.iter().map(|d| d.ticket).collect::<Vec<_>>(), vec![3]);
        assert!(broker.asked.lock().unwrap()[1].0 <= t - 7 * 86400);
    }

    #[tokio::test]
    async fn an_account_switch_during_fetch_discards_the_result() {
        let (broker, cached) = setup();
        broker.switch_during_fetch.store(true, Ordering::SeqCst);
        assert!(cached.deals(now() - 7 * 86400, now() + 60).await.is_err());
        broker.deals.lock().unwrap().clear();
        assert!(
            cached
                .deals(now() - 7 * 86400, now() + 60)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn after_a_send_the_next_request_fetches_only_what_is_new_and_sees_it() {
        let (broker, cached) = setup();
        let t = now();
        cached.deals(t - 7 * 86400, t + 60).await.unwrap();
        let _ = cached
            .send(&BrokerCommand::CancelOrder { ticket: 9 }, "m")
            .await;
        broker.deals.lock().unwrap().push(deal(3, t));
        let got = cached.deals(t - 7 * 86400, t + 60).await.unwrap();
        assert_eq!(
            got.iter().map(|d| d.ticket).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        let asked = broker.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2);
        assert!(
            asked[1].0 >= t - OVERLAP_S - 120,
            "second fetch is incremental: {:?}",
            asked[1]
        );
    }

    #[tokio::test]
    async fn a_balance_change_makes_the_copy_stale() {
        let (broker, cached) = setup();
        let t = now();
        cached.snapshot().await.unwrap();
        cached.deals(t - 86400, t + 60).await.unwrap();
        cached.snapshot().await.unwrap();
        cached.deals(t - 86400, t + 60).await.unwrap();
        assert_eq!(broker.asked.lock().unwrap().len(), 1);
        *broker.balance.lock().unwrap() = 12.5;
        cached.snapshot().await.unwrap();
        cached.deals(t - 86400, t + 60).await.unwrap();
        assert_eq!(broker.asked.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_failed_fetch_after_a_send_is_an_error_not_old_history() {
        let (broker, cached) = setup();
        let t = now();
        cached.deals(t - 86400, t + 60).await.unwrap();
        broker.fail.store(true, Ordering::SeqCst);
        let _ = cached
            .send(&BrokerCommand::CancelOrder { ticket: 9 }, "m")
            .await;
        assert!(cached.deals(t - 86400, t + 60).await.is_err());
        assert_eq!(broker.sends.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_new_deals_are_fetched_in_the_background_straight_after_a_send() {
        let (broker, cached) = setup();
        let t = now();
        cached.deals(t - 7 * 86400, t + 60).await.unwrap();
        broker.deals.lock().unwrap().push(deal(3, t));
        let _ = cached
            .send(&BrokerCommand::CancelOrder { ticket: 9 }, "m")
            .await;
        for _ in 0..50 {
            if broker.asked.lock().unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            broker.asked.lock().unwrap().len(),
            2,
            "fetched without anyone asking"
        );
        // Asked for now, it is already there: no third fetch.
        let got = cached.deals(t - 7 * 86400, t + 60).await.unwrap();
        assert_eq!(
            got.iter().map(|d| d.ticket).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(broker.asked.lock().unwrap().len(), 2);
    }

    /// The copy says when the fetch behind it began, not when it was served:
    /// a copy served from memory, or kept after a failed refresh, carries
    /// its old time, and a new account starts with none.
    #[tokio::test]
    async fn served_deals_carry_the_time_their_fetch_began() {
        let (broker, cached) = setup();
        let t = now();
        let before = crate::engine::now_ms();
        let (_, first) = cached.deals_checked(t - 86400, t + 60).await.unwrap();
        let first = first.expect("a fetch was made");
        assert!(first >= before && first <= crate::engine::now_ms());
        tokio::time::sleep(Duration::from_millis(5)).await;
        let (_, served) = cached.deals_checked(t - 86400, t + 60).await.unwrap();
        assert_eq!(
            served,
            Some(first),
            "served from memory: still the first fetch"
        );
        // Something may have added a deal: the next answer is a new fetch.
        let _ = cached
            .send(&BrokerCommand::CancelOrder { ticket: 9 }, "m")
            .await;
        let (_, refetched) = cached.deals_checked(t - 86400, t + 60).await.unwrap();
        assert!(refetched.unwrap() > first);
        // A new account's history has no time until it is fetched for it.
        broker.fail.store(true, Ordering::SeqCst);
        broker.account.store(1, Ordering::SeqCst);
        assert!(cached.deals_checked(t - 86400, t + 60).await.is_err());
    }
}
