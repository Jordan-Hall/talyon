//! A broker the app itself speaks to. A paper account lives on the hub, which
//! only the app can sign in to, so each thing the engine asks of its broker is
//! handed to the app as one JSON request and answered with one JSON reply. The
//! engine, its rules and its ledger are the same ones an MT5 account runs under.

use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::{c_char, CString};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use talyon_core::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal, Tick};
use talyon_core::timeframe::Timeframe;
use talyon_core::transport::{Capabilities, TickStream, Transport, TransportError};
use tokio::sync::{broadcast, oneshot};

/// Called on an engine thread with a request number and its JSON. It must
/// return at once and answer later through [`answer`].
pub type AskCallback = extern "C" fn(i64, *const c_char);

/// Just under the engine's own 35 s send limit, so the app's answer decides.
const ANSWER_WITHIN: Duration = Duration::from_secs(33);

static WAITING: LazyLock<Mutex<HashMap<i64, oneshot::Sender<Value>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_ASK: AtomicI64 = AtomicI64::new(1);
static TICKS: LazyLock<broadcast::Sender<Tick>> = LazyLock::new(|| broadcast::channel(4096).0);

fn waiting() -> std::sync::MutexGuard<'static, HashMap<i64, oneshot::Sender<Value>>> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The app's reply to one request. False when nothing waits for it any more.
pub fn answer(id: i64, reply: Value) -> bool {
    match waiting().remove(&id) {
        Some(tx) => tx.send(reply).is_ok(),
        None => false,
    }
}

/// A live price from the app's own feed.
pub fn tick(t: Tick) {
    let _ = TICKS.send(t);
}

pub struct HostedTransport {
    ask: AskCallback,
}

/// Takes the request off the list however the wait ends, a cancelled one included.
struct Asked(i64);
impl Drop for Asked {
    fn drop(&mut self) {
        waiting().remove(&self.0);
    }
}

impl HostedTransport {
    pub fn new(ask: AskCallback) -> Self {
        Self { ask }
    }

    async fn ask(&self, request: Value) -> Result<Value, TransportError> {
        let id = NEXT_ASK.fetch_add(1, Ordering::Relaxed);
        let text = CString::new(request.to_string().replace('\0', " "))
            .map_err(|_| TransportError::Other("the request could not be written".into()))?;
        let (tx, rx) = oneshot::channel();
        waiting().insert(id, tx);
        let _asked = Asked(id);
        (self.ask)(id, text.as_ptr());
        let reply = match tokio::time::timeout(ANSWER_WITHIN, rx).await {
            Ok(Ok(reply)) => reply,
            _ => return Err(TransportError::Timeout),
        };
        read_reply(reply)
    }

    async fn ask_as<T: serde::de::DeserializeOwned>(
        &self,
        request: Value,
    ) -> Result<T, TransportError> {
        let ok = self.ask(request).await?;
        serde_json::from_value(ok).map_err(|e| {
            TransportError::Unavailable(format!("the app's answer was not readable: {e}"))
        })
    }
}

/// `{"ok": ...}`, `{"rejected": "why"}`, `{"unavailable": "why"}`; anything
/// else means nobody knows, which the engine treats as an order in doubt.
fn read_reply(mut reply: Value) -> Result<Value, TransportError> {
    if let Some(ok) = reply.get_mut("ok") {
        return Ok(ok.take());
    }
    if let Some(why) = reply.get("rejected").and_then(Value::as_str) {
        return Err(TransportError::Rejected {
            retcode: 10006,
            msg: why.into(),
        });
    }
    if let Some(why) = reply.get("unavailable").and_then(Value::as_str) {
        return Err(TransportError::Unavailable(why.into()));
    }
    Err(TransportError::Timeout)
}

#[async_trait]
impl Transport for HostedTransport {
    fn name(&self) -> &'static str {
        "paper"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            ticks: true,
            history: true,
            deals: true,
            orders: true,
        }
    }

    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        self.ask_as(json!({ "ask": "snapshot" })).await
    }

    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        let count = ((to - from) / tf.seconds() + 1).clamp(1, 1000) as usize;
        let mut bars = self.history_latest(symbol, tf, count, Some(to)).await?;
        bars.retain(|b| b.time >= from && b.time < to);
        Ok(bars)
    }

    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.ask_as(json!({ "ask": "bars", "symbol": symbol, "tf": tf.name(), "count": count, "before": before }))
            .await
    }

    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        Ok(self.deals_checked(from, to).await?.0)
    }

    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
        self.ask_as(json!({ "ask": "deals", "from": from, "to": to }))
            .await
    }

    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError> {
        let wanted: Arc<Vec<String>> = Arc::new(symbols.to_vec());
        let stream = futures::stream::unfold(TICKS.subscribe(), move |mut rx| {
            let wanted = wanted.clone();
            async move {
                loop {
                    match rx.recv().await {
                        Ok(t) if wanted.is_empty() || wanted.contains(&t.symbol) => {
                            return Some((t, rx))
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return None,
                    }
                }
            }
        });
        Ok(stream.boxed())
    }

    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        self.ask_as(json!({ "ask": "send", "command": cmd, "mutation_id": mutation_id }))
            .await
            // An order went out: an answer nobody can read leaves it in doubt.
            .map_err(|e| match e {
                TransportError::Unavailable(m) if m.starts_with("the app's answer") => {
                    TransportError::Timeout
                }
                other => other,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn echo(id: i64, text: *const c_char) {
        let request: Value =
            serde_json::from_str(unsafe { std::ffi::CStr::from_ptr(text) }.to_str().unwrap())
                .unwrap();
        let reply = match request["ask"].as_str().unwrap() {
            "deals" => json!({ "ok": [[], 42] }),
            "bars" => {
                json!({ "ok": (0..5).map(|i| json!({"time": i * 60, "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "volume": 0.0})).collect::<Vec<_>>() })
            }
            "send" if request["mutation_id"] == "refused" => {
                json!({ "rejected": "not enough margin" })
            }
            "send" if request["mutation_id"] == "garbled" => json!({ "ok": "?" }),
            "send" if request["mutation_id"] == "lost" => json!({ "unknown": true }),
            "send" => {
                json!({ "ok": { "ok": true, "retcode": 10009, "order": null, "deal": 7, "position": 7, "price": 2.0 } })
            }
            _ => json!({ "unavailable": "signed out" }),
        };
        std::thread::spawn(move || answer(id, reply));
    }

    #[tokio::test]
    async fn every_answer_means_what_the_app_said() {
        let t = HostedTransport::new(echo);
        let cmd = BrokerCommand::CancelOrder { ticket: 1 };
        assert_eq!(t.send(&cmd, "good").await.unwrap().position, Some(7));
        assert!(
            matches!(t.send(&cmd, "refused").await, Err(TransportError::Rejected { msg, .. }) if msg == "not enough margin")
        );
        // Neither of these proves the order was not placed.
        assert_eq!(t.send(&cmd, "lost").await, Err(TransportError::Timeout));
        assert_eq!(t.send(&cmd, "garbled").await, Err(TransportError::Timeout));
        assert_eq!(t.deals_checked(0, 1).await.unwrap().1, Some(42));
        assert!(matches!(
            t.snapshot().await,
            Err(TransportError::Unavailable(_))
        ));
        assert_eq!(
            t.history("X", Timeframe::M1, 60, 180).await.unwrap().len(),
            2
        );
        assert!(!answer(-5, json!({})));
    }

    #[tokio::test]
    async fn only_the_markets_asked_for_are_streamed() {
        let t = HostedTransport::new(echo);
        let mut s = t.ticks(&["B".to_string()]).await.unwrap();
        for symbol in ["A", "B"] {
            tick(Tick {
                symbol: symbol.into(),
                time_ms: 1,
                bid: 1.0,
                ask: 2.0,
            });
        }
        assert_eq!(s.next().await.unwrap().symbol, "B");
    }
}
