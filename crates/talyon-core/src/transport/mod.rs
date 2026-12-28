//! The broker transport boundary. gd-core never talks to a broker except
//! through this trait, so the execution path can be swapped without touching
//! the ledger, rules or API.

use crate::candles::Timeframe;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal, Tick};
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};

pub mod cached_deals;
pub mod fix;
pub mod mt5_native;
pub mod sim;
pub mod timing;
pub mod webterm;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Capabilities {
    pub ticks: bool,
    pub history: bool,
    pub deals: bool,
    pub orders: bool,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TransportError {
    #[error("transport unavailable: {0}")]
    Unavailable(String),
    #[error("rejected {retcode}: {msg}")]
    Rejected { retcode: i32, msg: String },
    #[error("timeout")]
    Timeout,
    #[error("{0}")]
    Other(String),
}

pub type TickStream = BoxStream<'static, Tick>;

#[async_trait]
pub trait Transport: Send + Sync {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError>;
    /// Bars with `from <= time < to`, ascending.
    async fn history(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError>;
    /// The newest `count` bars ending before `before` (unix seconds; `None` = now), ascending.
    async fn history_latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError>;
    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError>;
    /// The same deals, with the wall-clock time (unix ms) at which the broker
    /// read behind them began. A copy kept in memory can be older than the
    /// call, so only this time says what the history can prove absent.
    /// `None` is unknown: nothing is ever settled as absent on it. A wrapper
    /// must forward this, or the engine treats its history as unproven.
    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
        Ok((self.deals(from, to).await?, None))
    }
    /// Deposits, credits and charges from `from` (unix seconds), out of the history the last [`Self::deals`] read.
    /// None: this link cannot show them. A wrapper must forward this.
    fn money_moves(&self, _from: i64) -> Option<Vec<crate::model::MoneyMove>> {
        None
    }
    async fn ticks(&self, symbols: &[String]) -> Result<TickStream, TransportError>;
    /// Ask again for symbols whose prices have stopped arriving.
    ///
    /// A transport that restarts forgets what it was streaming, and the engine
    /// has no way to tell that apart from a quiet market. Re-asking is cheap
    /// and idempotent, so it is done rather than reasoned about.
    async fn resubscribe(&self, _symbols: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
    /// The phone's network changed (Wi-Fi to mobile, a new cell): drop the
    /// broker connection and make a fresh one now rather than wait for the
    /// old one to be found dead.
    async fn reconnect(&self) {}
    /// Read a definitive late result without transmitting another command.
    /// None means unknown, including missing receipts after a reconnect.
    async fn receipt(
        &self,
        _mutation_id: &str,
        _command: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        Ok(None)
    }
    /// Release a matching local reservation after durable broker reconciliation.
    async fn settled(&self, _mutation_id: &str, _receipt: &BrokerResult) {}
    /// Submit once. Local mutation IDs do not imply broker-side deduplication.
    async fn send(
        &self,
        cmd: &BrokerCommand,
        mutation_id: &str,
    ) -> Result<BrokerResult, TransportError>;
    /// The latest orders' stage timings (see `timing`), oldest first. Empty
    /// for a transport that does not measure them.
    fn order_timings(&self) -> Vec<timing::OrderTiming> {
        Vec::new()
    }
    /// The broker's market depth for `symbol`, as `crate::broker_depth` builds
    /// it: `{symbol, message, counts, stale, error}`, where `message` is what a
    /// device order-flow session on the `broker_depth` preset takes. Asking
    /// starts it; it stops a minute after the last ask.
    async fn broker_depth(&self, _symbol: &str) -> Result<serde_json::Value, TransportError> {
        Err(TransportError::Unavailable(
            "this broker link carries no market depth".into(),
        ))
    }
}
