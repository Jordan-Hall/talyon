use super::super::TransportError;
use crate::model::Tick;
use broker_wire_session::{
    LoginProfile,
    client::{Client, Config},
    endpoints::EndpointPool,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tokio::sync::{broadcast, oneshot};

type Advance = Box<dyn FnMut(Result<&mut Client, TransportError>) -> bool + Send>;
struct Job {
    run: Advance,
    caller_gone: Arc<std::sync::atomic::AtomicBool>,
}
struct Caller(Arc<std::sync::atomic::AtomicBool>);
impl Drop for Caller {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Request ID to (mutation ID, command) for every trade still in doubt.
pub type InFlight =
    Arc<Mutex<std::collections::BTreeMap<i32, (String, crate::model::BrokerCommand)>>>;

pub struct Worker {
    jobs: mpsc::SyncSender<Job>,
    pub quotes: broadcast::Sender<Tick>,
    /// Trades sent whose final broker result has not arrived and which the
    /// engine has not yet settled from the book, by request ID. Only a command
    /// that could conflict with one of these is held back.
    pub in_flight: InFlight,
    pub settled_trades: Arc<Mutex<BTreeSet<i32>>>,
    pub receipts:
        Arc<Mutex<std::collections::BTreeMap<i32, broker_wire_session::client::TradeOutcome>>>,
    pub subscriptions: Arc<Mutex<BTreeSet<String>>>,
    /// Symbols requested by the engine that the broker did not list in its
    /// catalog during this session; skipped cleanly so one missing market
    /// never breaks the tick stream for valid symbols. Cleared on reconnect.
    pub unsupported: Arc<Mutex<BTreeSet<String>>>,
    /// Set when the phone's network changes: the session is dropped and made
    /// again at once.
    pub renew: Arc<std::sync::atomic::AtomicBool>,
    /// Whether this worker holds a logged-in session right now.
    pub connected: Arc<std::sync::atomic::AtomicBool>,
    /// The broker refused this login and has never taken it: neither this worker nor one
    /// that defers to it asks again.
    pub refused: Arc<std::sync::atomic::AtomicBool>,
}

/// The session another worker lets go first: whether it is logged in, and whether it was refused.
pub type First = (
    Arc<std::sync::atomic::AtomicBool>,
    Arc<std::sync::atomic::AtomicBool>,
);

/// How long a worker that defers to another (the history session, to the
/// prices session) waits for it before logging in anyway.
pub const DEFER_AT_MOST: Duration = Duration::from_secs(45);

impl Worker {
    pub fn new(
        address: String,
        login: u64,
        password: String,
        client_build: u16,
        profile_path: String,
        server: String,
        idle_close: Option<Duration>,
        // Another worker whose session comes first: this one does not log in
        // while that one is still logging in, for up to DEFER_AT_MOST. Both
        // download the account's ~160 KB synchronization at once otherwise,
        // and on a slow phone link neither finished inside its deadline, so
        // prices waited behind chart history that nobody could see yet.
        defer_to: Option<First>,
    ) -> Self {
        let (jobs, receiver) = mpsc::sync_channel::<Job>(64);
        let (quotes, _) = broadcast::channel(4096);
        let subscriptions = Arc::new(Mutex::new(BTreeSet::new()));
        let unsupported = Arc::new(Mutex::new(BTreeSet::new()));
        let unsupported_seen = unsupported.clone();
        let in_flight: InFlight = Default::default();
        let in_flight_seen = in_flight.clone();
        let settled_trades = Arc::new(Mutex::new(BTreeSet::new()));
        let settled_seen = settled_trades.clone();
        let receipts = Arc::new(Mutex::new(std::collections::BTreeMap::new()));
        let receipt_output = receipts.clone();
        let desired = subscriptions.clone();
        let output = quotes.clone();
        let renew = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let renew_seen = renew.clone();
        let connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let connected_out = connected.clone();
        let refused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refused_out = refused.clone();
        std::thread::Builder::new()
            .name("mt5-native".into())
            .spawn(move || {
                let mut endpoints: Option<EndpointPool> = None;
                let mut connect = |failures: u32| {
                    let profile = std::fs::read_to_string(&profile_path).map_err(|_| {
                        TransportError::Unavailable("cannot read native login profile".into())
                    })?;
                    let profile = LoginProfile::from_json(&profile).map_err(error)?;
                    profile.validate_account(login, &server).map_err(error)?;
                    let config = Config {
                        address: address.clone(), login, password: password.clone(), client_build,
                        profile,
                    };
                    // Measured for the first login and again when logins keep
                    // failing; a dropped session goes straight back to the
                    // access point it was on.
                    if endpoints.is_none() || failures.is_multiple_of(3) && failures > 0 {
                        let learned: Vec<String> = endpoints.as_ref()
                            .map(|pool| pool.addresses().map(str::to_string).collect()).unwrap_or_default();
                        endpoints = Some(EndpointPool::new(&super::dial::rank(&address, &learned)).map_err(error)?);
                    }
                    let endpoints = endpoints.as_mut().expect("made above");
                    let started = Instant::now();
                    let mut client = Client::connect_with_endpoints(&config, endpoints).map_err(error)?;
                    tracing::info!(target: "talyon_core::native", "native login took {} ms", started.elapsed().as_millis());
                    unsupported_seen.lock().unwrap().clear();
                    let mut symbols: Vec<_> = desired.lock().unwrap().iter().cloned().collect();
                    symbols.extend(client.state.positions.iter().map(|p| p.symbol.clone()));
                    let (known, unknown) = super::filter_known_symbols(
                        &symbols,
                        client.state.symbols.iter().map(|s| s.name.as_str()),
                    );
                    if !unknown.is_empty() {
                        tracing::info!(
                            target: "talyon_core::native",
                            "skipping symbols not listed by broker on connect: {unknown:?}"
                        );
                        unsupported_seen.lock().unwrap().extend(unknown);
                    }
                    if !known.is_empty() {
                        super::subscribe_resilient(&mut client, &known, &desired, &unsupported_seen)?;
                    }
                    Ok::<_, TransportError>(client)
                };
                let mut client: Option<Client> = None;
                let mut unresolved: Vec<broker_wire_session::client::TradePending> = Vec::new();
                let mut retry_at = Instant::now();
                let mut failures = 0u32;
                // A login the broker has taken before may be refused while it restarts, so it is
                // tried again, slowly. One it has never taken is asked once: only the trader's
                // own next connect (a new worker) asks again.
                let mut accepted = false;
                let mut last_error = TransportError::Unavailable("native session disconnected".into());
                let mut pending: Vec<Job> = Vec::new();
                let mut last_work = Instant::now();
                let mut deferring_since: Option<Instant> = None;
                loop {
                    connected_out.store(client.is_some(), std::sync::atomic::Ordering::SeqCst);
                    // A session with nothing to stream and nothing in hand logs
                    // out: the history session is needed now and then, and the
                    // broker allows an account only a few sessions at once.
                    if let (Some(idle), Some(connected)) = (idle_close, client.as_ref()) {
                        if desired.lock().unwrap().is_empty() && pending.is_empty() && unresolved.is_empty()
                            && connected.trades_in_flight() == 0 && last_work.elapsed() > idle {
                            tracing::info!(target: "talyon_core::native", "idle session closed");
                            client = None;
                        }
                    }
                    for id in std::mem::take(&mut *settled_seen.lock().unwrap()) {
                        if let Some(connected) = client.as_mut() { connected.settle_trade(id); }
                        unresolved.retain(|pending| pending.request_id() != id);
                        in_flight_seen.lock().unwrap().remove(&id);
                    }
                    if renew_seen.swap(false, std::sync::atomic::Ordering::SeqCst) && client.is_some() {
                        tracing::info!(target: "talyon_core::native", "network changed: reconnecting now");
                        for mut job in pending.drain(..) { (job.run)(Err(TransportError::Unavailable("native session renewed".into()))); }
                        unresolved = client.as_ref().map(Client::unresolved_trades).unwrap_or_default();
                        client = None;
                        retry_at = Instant::now();
                    }
                    // Connected, the socket is the wait: draining it blocks up
                    // to 20 ms for the broker, so a job waits no longer than
                    // that. Disconnected, the jobs are.
                    let job = if client.is_some() {
                        match receiver.try_recv() {
                            Ok(job) => Some(job),
                            Err(mpsc::TryRecvError::Disconnected) => break,
                            Err(mpsc::TryRecvError::Empty) => None,
                        }
                    } else {
                        match receiver.recv_timeout(Duration::from_millis(100)) {
                            Ok(job) => Some(job),
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                        }
                    };
                    let job = job.filter(|job| !job.caller_gone.load(std::sync::atomic::Ordering::SeqCst));
                    if job.is_some() || !pending.is_empty() { last_work = Instant::now(); }
                    let needed = job.is_some() || !pending.is_empty() || !desired.lock().unwrap().is_empty();
                    let first_ready = defer_to.as_ref().is_none_or(|(ready, _)| ready.load(std::sync::atomic::Ordering::SeqCst));
                    // The same login: what the broker refused there it would refuse here.
                    if client.is_none() && !accepted
                        && defer_to.as_ref().is_some_and(|(_, no)| no.load(std::sync::atomic::Ordering::SeqCst))
                        && !refused_out.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        last_error = TransportError::Unavailable("login refused; check the account number, password and server".into());
                    }
                    let refused = refused_out.load(std::sync::atomic::Ordering::SeqCst);
                    let held = client.is_none() && !refused && !first_ready && needed
                        && deferring_since.get_or_insert_with(Instant::now).elapsed() < DEFER_AT_MOST;
                    if first_ready { deferring_since = None; }
                    if client.is_none() && needed && !refused && Instant::now() >= retry_at && !held {
                        match connect(failures) {
                            Ok(mut connected) => {
                                for pending in unresolved.drain(..) {
                                    // Same account and server by construction; a
                                    // tracker that does not fit is logged, never moved.
                                    if let Err(error) = connected.resume_trade_receipts(pending) {
                                        tracing::warn!(target: "talyon_core::native", "trade receipt not carried over: {error}");
                                    }
                                }
                                if failures > 0 {
                                    tracing::info!(target: "talyon_core::native", "native session reconnected after {failures} failed attempts");
                                }
                                failures = 0;
                                accepted = true;
                                client = Some(connected);
                            }
                            Err(error) => {
                                let wait = next_attempt(failures + 1, &error, accepted);
                                failures += 1;
                                match wait {
                                    Some(wait) => {
                                        tracing::warn!(target: "talyon_core::native", "native reconnect failed: {error}; next attempt in {}s", wait.as_secs());
                                        retry_at = Instant::now() + wait;
                                    }
                                    None => {
                                        tracing::warn!(target: "talyon_core::native", "native login refused: {error}; not trying again by itself");
                                        refused_out.store(true, std::sync::atomic::Ordering::SeqCst);
                                    }
                                }
                                last_error = error;
                            }
                        }
                    }
                    if let Some(mut job) = job {
                        if pending.len() >= 64 {
                            (job.run)(Err(TransportError::Unavailable("native pending request limit reached".into())));
                        } else if held {
                            // Waits for its turn rather than failing at once.
                            pending.push(job);
                        } else if !(job.run)(client.as_mut().ok_or_else(|| last_error.clone())) { pending.push(job); }
                    }
                    if held {
                        // A caller that gave up meanwhile is dropped unsent.
                        pending.retain(|job| !job.caller_gone.load(std::sync::atomic::Ordering::SeqCst));
                    } else {
                        pending.retain_mut(|job| !(job.run)(client.as_mut().ok_or_else(|| last_error.clone())));
                    }
                    if let Some(connected) = client.as_mut() {
                        let health = drain(connected).and_then(|_| super::mapping::offset(connected));
                        let changes = connected.take_trade_receipts();
                        if !changes.is_empty() {
                            let mut receipts = receipt_output.lock().unwrap();
                            for (id, outcome) in changes {
                                if receipts.len() >= 1024 { receipts.pop_first(); }
                                receipts.insert(id, outcome);
                                in_flight_seen.lock().unwrap().remove(&id);
                            }
                        }
                        match health {
                            Ok(offset) => {
                                for quote in connected.take_quotes() {
                                    let _ = output.send(Tick {
                                        symbol: quote.symbol, time_ms: quote.time_ms - offset * 1000,
                                        bid: quote.bid, ask: quote.ask,
                                    });
                                }
                            }
                            Err(error) => {
                                tracing::warn!(target: "talyon_core::native", quotes = !desired.lock().unwrap().is_empty(), "native session disconnected: {error}");
                                last_error = error;
                                for mut job in pending.drain(..) { (job.run)(Err(last_error.clone())); }
                                unresolved = connected.unresolved_trades();
                                client = None;
                                retry_at = Instant::now() + retry_delay(0);
                            }
                        }
                    }
                }
            })
            .expect("create native session worker");
        Self {
            jobs,
            quotes,
            in_flight,
            settled_trades,
            receipts,
            subscriptions,
            unsupported,
            renew,
            connected,
            refused,
        }
    }

    pub async fn call<T: Send + 'static>(
        &self,
        run: impl FnOnce(&mut Client) -> Result<T, TransportError> + Send + 'static,
    ) -> Result<T, TransportError> {
        let mut run = Some(run);
        self.call_pending(false, move |client| {
            run.take().expect("one immediate call")(client).map(Some)
        })
        .await
    }

    /// A long-lived job nobody awaits: it runs on every pass until it returns
    /// true. A dropped session hands it `Err` and it should end then.
    pub fn run_background(
        &self,
        run: impl FnMut(Result<&mut Client, TransportError>) -> bool + Send + 'static,
    ) -> Result<(), TransportError> {
        self.jobs
            .try_send(Job {
                run: Box::new(run),
                caller_gone: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            })
            .map_err(|_| TransportError::Unavailable("native worker queue unavailable".into()))
    }

    pub async fn call_pending<T: Send + 'static>(
        &self,
        finish_started_read: bool,
        mut advance: impl FnMut(&mut Client) -> Result<Option<T>, TransportError> + Send + 'static,
    ) -> Result<T, TransportError> {
        let (sender, receiver) = oneshot::channel();
        let mut sender = Some(sender);
        let mut started = false;
        let caller = Caller(Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let run: Advance = Box::new(move |client: Result<&mut Client, TransportError>| {
            // Never send a queued request after its caller has timed out.
            // Sent trades remain tracked by Client even after this job ends.
            // A history read already sent still completes to populate the cache.
            if sender.as_ref().is_none_or(|sender| sender.is_closed())
                && (!started || !finish_started_read)
            {
                return true;
            }
            let result = client.and_then(&mut advance);
            match result {
                Ok(None) => {
                    started = true;
                    false
                }
                Ok(Some(value)) => {
                    let _ = sender.take().unwrap().send(Ok(value));
                    true
                }
                Err(error) => {
                    let _ = sender.take().unwrap().send(Err(error));
                    true
                }
            }
        });
        self.jobs
            .try_send(Job {
                run,
                caller_gone: caller.0.clone(),
            })
            .map_err(|_| TransportError::Unavailable("native worker queue unavailable".into()))?;
        receiver
            .await
            .map_err(|_| TransportError::Unavailable("native worker stopped".into()))?
    }
}

/// Messages read per pass at most, so a job still gets its turn while the
/// broker streams without a pause.
const DRAIN_LIMIT: usize = 1000;

/// Reads every message the broker has sent, not one per pass. At a busy
/// market the broker writes more than one message per pass; reading one left
/// the rest queued in the socket, and every quote behind them aged without
/// limit (78 minutes behind on 28 September while the link read "up").
fn drain(client: &mut Client) -> Result<(), TransportError> {
    let started = Instant::now();
    let mut wait = Duration::from_millis(20);
    for _ in 0..DRAIN_LIMIT {
        if client.poll(wait).map_err(error)?.is_none() {
            break;
        }
        if started.elapsed() >= Duration::from_millis(20) {
            break;
        }
        wait = Duration::from_millis(1);
    }
    Ok(())
}

/// A native session failure in the words the app shows after "Native MT5
/// down:". The broker's own detail is kept after a colon where it helps.
pub fn error(error: broker_wire_session::protocol::ProtocolError) -> TransportError {
    let detail = error.to_string();
    if detail.contains("deadline exceeded") {
        return TransportError::Timeout;
    }
    let plain = if detail.starts_with("connect:") || detail.starts_with("address:") {
        format!("cannot reach the broker ({detail})")
    } else if detail.contains("server closed the connection")
        || detail.starts_with("read:")
        || detail.starts_with("write:")
    {
        format!("connection to the broker dropped ({detail})")
    } else if detail.contains("sent nothing") {
        format!("connection went silent ({detail})")
    } else if rejected_status(&detail) == Some(SESSION_LIMIT) {
        format!("the broker is not taking another login for this account yet ({detail})")
    } else if detail.contains("authentication rejected") || detail.contains("challenge rejected") {
        format!("login refused; check the account number, password and server ({detail})")
    } else if detail.contains("unsupported broker server build") {
        format!("this broker runs an MT5 version the app cannot connect to ({detail})")
    } else if detail.contains("different account")
        || detail.contains("different server")
        || detail.contains("server name")
        || detail.contains("server identity")
    {
        format!(
            "login profile does not match this account; pick the server from the broker's list again ({detail})"
        )
    } else if detail.contains("certificate authentication") {
        format!(
            "this account needs a certificate to log in, which the app does not support ({detail})"
        )
    } else {
        detail
    };
    TransportError::Unavailable(plain)
}

/// Seconds to wait before the nth consecutive failed connection attempt is
/// retried: quick after a dropped session, slower while a broker keeps
/// refusing, so a wrong password is not retried every few seconds forever.
fn retry_delay(failures: u32) -> Duration {
    const STEPS: [u64; 6] = [1, 3, 5, 15, 30, 60];
    Duration::from_secs(STEPS[(failures as usize).min(STEPS.len() - 1)])
}

/// The broker already has as many sessions for the account as it allows.
const SESSION_LIMIT: u32 = 11;

/// The status in "authentication rejected with status N".
fn rejected_status(detail: &str) -> Option<u32> {
    let (_, tail) = detail.split_once("rejected with status ")?;
    let end = tail
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(tail.len());
    tail[..end].parse().ok()
}

/// How long until the next attempt, or None when the broker refused a login it has never
/// taken: repeating a wrong password is what gets an account locked.
fn next_attempt(failures: u32, error: &TransportError, accepted: bool) -> Option<Duration> {
    if !accepted && error.to_string().contains("login refused") {
        return None;
    }
    Some(refusal_delay(failures, error))
}

fn refusal_delay(failures: u32, error: &TransportError) -> Duration {
    let detail = error.to_string();
    if rejected_status(&detail) == Some(SESSION_LIMIT) {
        return Duration::from_secs(300 * (1u64 << failures.saturating_sub(1).min(3)));
    }
    // The broker said no to this login. Asking again every few seconds cannot
    // help and is what gets an account locked, so after two quick tries (a
    // broker restarting refuses too) it waits minutes.
    if detail.contains("login refused") && failures > 2 {
        return Duration::from_secs(300 * (1u64 << (failures - 3).min(3)));
    }
    retry_delay(failures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use broker_wire_session::protocol::ProtocolError;

    #[test]
    fn broker_failures_read_plainly_and_a_deadline_is_a_timeout() {
        let e = |m: &str| error(ProtocolError::new(m)).to_string();
        assert_eq!(
            error(ProtocolError::new("request deadline exceeded")),
            TransportError::Timeout
        );
        assert!(e("connect: connection refused").contains("cannot reach the broker"));
        assert!(e("server closed the connection").contains("connection to the broker dropped"));
        assert!(e("broker sent nothing for 45 s").contains("connection went silent"));
        assert!(e("authentication rejected with status 64").contains("login refused"));
        assert!(e("bar response symbol mismatch").ends_with("bar response symbol mismatch"));
    }

    #[test]
    fn a_refusing_broker_is_retried_ever_more_slowly() {
        assert_eq!(retry_delay(0), Duration::from_secs(1));
        assert!(retry_delay(2) < retry_delay(4));
        assert_eq!(retry_delay(50), Duration::from_secs(60));
    }

    #[test]
    fn a_refused_login_stops_being_repeated_after_two_quick_tries() {
        let refused = error(ProtocolError::new("authentication rejected with status 64"));
        assert_eq!(refusal_delay(1, &refused), retry_delay(1));
        assert_eq!(refusal_delay(2, &refused), retry_delay(2));
        assert_eq!(refusal_delay(3, &refused), Duration::from_secs(300));
        assert_eq!(refusal_delay(40, &refused), Duration::from_secs(2400));
        let dropped = error(ProtocolError::new("server closed the connection"));
        assert_eq!(refusal_delay(40, &dropped), Duration::from_secs(60));
    }

    #[test]
    fn a_login_the_broker_never_took_is_not_tried_again() {
        let refused = error(ProtocolError::new("authentication rejected with status 64"));
        assert_eq!(next_attempt(1, &refused, false), None);
        assert_eq!(next_attempt(1, &refused, true), Some(retry_delay(1)));
        for other in [
            "server closed the connection",
            "connect: timed out",
            "authentication rejected with status 11",
        ] {
            let e = error(ProtocolError::new(other));
            assert_eq!(next_attempt(1, &e, false), Some(refusal_delay(1, &e)));
        }
    }

    #[test]
    fn what_is_wrong_is_said_and_not_blamed_on_the_password() {
        let e = |m: &str| error(ProtocolError::new(m)).to_string();
        for (raw, said) in [
            (
                "unsupported broker server build 3900; 4072 or newer is required",
                "MT5 version",
            ),
            (
                "native login profile does not match the server identity",
                "pick the server",
            ),
            ("authentication rejected with status 11", "another login"),
        ] {
            assert!(e(raw).contains(said), "{}", e(raw));
            assert!(!e(raw).contains("password"), "{}", e(raw));
        }
    }

    #[test]
    fn session_limit_refusal_waits_minutes_and_does_not_match_other_statuses() {
        let refused = error(ProtocolError::new("authentication rejected with status 11"));
        assert_eq!(refusal_delay(1, &refused), Duration::from_secs(300));
        assert_eq!(refusal_delay(2, &refused), Duration::from_secs(600));
        assert_eq!(refusal_delay(50, &refused), Duration::from_secs(2400));
        assert_eq!(
            refusal_delay(
                1,
                &error(ProtocolError::new(
                    "authentication rejected with status 118"
                ))
            ),
            retry_delay(1)
        );
    }

    #[tokio::test]
    async fn canceling_a_queued_caller_marks_the_job_before_any_connection_is_needed() {
        let (jobs, receiver) = mpsc::sync_channel(1);
        let (quotes, _) = broadcast::channel(1);
        let worker = Arc::new(Worker {
            jobs,
            quotes,
            in_flight: Default::default(),
            settled_trades: Default::default(),
            receipts: Default::default(),
            subscriptions: Default::default(),
            unsupported: Default::default(),
            renew: Default::default(),
            connected: Default::default(),
            refused: Default::default(),
        });
        let pending = {
            let worker = worker.clone();
            tokio::spawn(async move { worker.call(|_| Ok(())).await })
        };
        tokio::task::yield_now().await;
        let mut job = receiver.try_recv().unwrap();
        assert!(!job.caller_gone.load(std::sync::atomic::Ordering::SeqCst));
        pending.abort();
        let _ = pending.await;
        assert!(job.caller_gone.load(std::sync::atomic::Ordering::SeqCst));
        assert!((job.run)(Err(TransportError::Unavailable(
            "no connection".into()
        ))));
    }

    #[tokio::test]
    async fn account_or_server_mismatch_is_rejected_before_dialing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profile.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "client_build":6182,"server_build":5830,"environment":"synthetic",
                "account":{"login":12345,"mode":"demo","server":"Expected-Demo"}
            })
            .to_string(),
        )
        .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        for (login, server, reason) in [
            (12346, "Expected-Demo", "different account"),
            (12345, "Other-Demo", "different server"),
        ] {
            let worker = Worker::new(
                listener.local_addr().unwrap().to_string(),
                login,
                "synthetic".into(),
                6182,
                path.to_string_lossy().into(),
                server.into(),
                None,
                None,
            );
            let error = worker.call(|_| Ok(())).await.unwrap_err();
            assert!(error.to_string().contains(reason));
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }

    /// The history session waits for the prices session before logging in,
    /// and its requests wait with it rather than failing.
    #[tokio::test]
    async fn a_deferring_worker_waits_for_the_first_session_before_dialing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profile.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "client_build":6182,"server_build":5830,"environment":"synthetic",
                "account":{"login":12345,"mode":"demo","server":"Expected-Demo"}
            })
            .to_string(),
        )
        .unwrap();
        let first = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // A profile for another account: any login attempt fails at once, so
        // an answer within the wait would mean it dialed too early.
        let worker = Worker::new(
            "127.0.0.1:9".into(),
            99,
            "synthetic".into(),
            6182,
            path.to_string_lossy().into(),
            "Expected-Demo".into(),
            None,
            Some((first.clone(), Default::default())),
        );
        let call = worker.call(|_| Ok(()));
        tokio::pin!(call);
        assert!(
            tokio::time::timeout(Duration::from_millis(400), &mut call)
                .await
                .is_err(),
            "it waited"
        );
        first.store(true, std::sync::atomic::Ordering::SeqCst);
        let error = tokio::time::timeout(Duration::from_secs(5), call)
            .await
            .expect("it dialed once the first session was up")
            .unwrap_err();
        assert!(error.to_string().contains("different account"), "{error}");
    }

    /// A login the prices session was refused is not tried a second time by the history one.
    #[tokio::test]
    async fn a_deferring_worker_does_not_repeat_a_refused_login() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let refused = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let worker = Worker::new(
            listener.local_addr().unwrap().to_string(),
            12345,
            "synthetic".into(),
            6182,
            "no-such-profile.json".into(),
            "Expected-Demo".into(),
            None,
            Some((Default::default(), refused)),
        );
        for _ in 0..2 {
            let call = worker.call(|_| Ok(()));
            let error = tokio::time::timeout(Duration::from_secs(5), call)
                .await
                .expect("it answers at once instead of waiting its turn")
                .unwrap_err();
            assert!(error.to_string().contains("login refused"), "{error}");
        }
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
