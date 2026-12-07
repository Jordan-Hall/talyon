//! The FIX transport: the seam for a broker that offers a documented API.
//!
//! `fix-engine` is a complete FIX 5.0 SP2 (over FIXT.1.1, with 4.4 fallback)
//! engine — session layer, the whole order set, execution reports, market
//! data — and it is exercised end to end, including a real-socket round trip
//! against a simulator on localhost. What it has never had is a way into
//! gd-core. This is that way.
//!
//! It matters because FIX is the one terminal-free route that needs no
//! analysis of anyone's client: it is a published protocol a broker either
//! offers you or does not. The MT5 native path stops at a synchronization
//! step needing configuration only the broker's own service can supply; FIX
//! stops at a credential. Of the two, only one is a question you can settle
//! with an email.
//!
//! **Off unless deliberately compiled in**, like the native seam, behind the
//! `fix-transport` feature. Without it every method says so rather than
//! pretending.
//!
//! **Read-only for now.** `send` refuses in every build. The engine can build,
//! sign and frame every order type — that is tested — but routing a live order
//! through this seam is its own decision with its own gates, exactly as it is
//! for the native path. Wiring the transport and opening the order path are
//! different acts and are kept that way.

use super::{Capabilities, Transport, TransportError};
use crate::candles::Timeframe;
use crate::model::{AccountSnapshot, Bar, BrokerCommand, BrokerResult, Deal, Tick};
use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::{self, BoxStream};

/// Everything the FIX path needs to reach a counterparty. All of it is
/// configuration a broker issues; none of it is discovered by this code.
#[derive(Debug, Clone)]
pub struct FixTransport {
    /// `host:port` of the broker's FIX endpoint.
    pub address: String,
    /// SenderCompID — who we are, as the broker knows us.
    pub sender_comp_id: String,
    /// TargetCompID — who they are.
    pub target_comp_id: String,
    /// Logon username and password, when the broker requires them (many do
    /// not, authenticating on the session identity alone).
    pub username: Option<String>,
    pub password: Option<String>,
    /// Heartbeat interval in seconds, agreed at logon.
    pub heartbeat_seconds: u32,
    /// A label for the venue, echoed into the snapshot's `server` field.
    pub server: String,
}

impl FixTransport {
    pub fn new(
        address: String,
        sender_comp_id: String,
        target_comp_id: String,
        server: String,
    ) -> Self {
        FixTransport {
            address,
            sender_comp_id,
            target_comp_id,
            username: None,
            password: None,
            heartbeat_seconds: 30,
            server,
        }
    }

    pub fn with_credentials(mut self, username: String, password: String) -> Self {
        self.username = Some(username);
        self.password = Some(password);
        self
    }

    pub fn with_heartbeat(mut self, seconds: u32) -> Self {
        self.heartbeat_seconds = seconds;
        self
    }

    /// Whether this transport is configured enough to attempt a logon.
    ///
    /// Said out loud so a caller can tell "not configured" from "configured
    /// and refused", which are very different problems and look identical in
    /// a connection error.
    pub fn is_configured(&self) -> bool {
        !self.address.trim().is_empty()
            && !self.sender_comp_id.trim().is_empty()
            && !self.target_comp_id.trim().is_empty()
    }
}

#[async_trait]
impl Transport for FixTransport {
    fn name(&self) -> &'static str {
        "fix"
    }

    fn capabilities(&self) -> Capabilities {
        // Nothing is claimed until a session has actually been held against a
        // broker. The engine's own tests prove the messages; they do not prove
        // this venue's dialect, and a capability is a promise to the engine.
        Capabilities {
            ticks: false,
            history: false,
            deals: false,
            orders: false,
        }
    }

    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        #[cfg(not(feature = "fix-transport"))]
        {
            Err(TransportError::Unavailable(
                "fix transport is not compiled in (build gd-core with --features fix-transport)"
                    .into(),
            ))
        }
        #[cfg(feature = "fix-transport")]
        {
            if !self.is_configured() {
                return Err(TransportError::Unavailable(
                    "fix transport has no endpoint or comp ids configured".into(),
                ));
            }
            // A FIX session carries orders and executions, not an account
            // snapshot: balance and margin come from a broker's own
            // request/report pair, which differs per venue. Saying so is
            // better than inventing numbers the engine would size against.
            Err(TransportError::Unavailable(
                "fix transport: account snapshot needs this venue's own report contract".into(),
            ))
        }
    }

    async fn history(
        &self,
        _symbol: &str,
        _tf: Timeframe,
        _from: i64,
        _to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        Err(TransportError::Unavailable(
            "fix transport: history not implemented".into(),
        ))
    }

    async fn history_latest(
        &self,
        _symbol: &str,
        _tf: Timeframe,
        _count: usize,
        _before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        Err(TransportError::Unavailable(
            "fix transport: history not implemented".into(),
        ))
    }

    async fn deals(&self, _from: i64, _to: i64) -> Result<Vec<Deal>, TransportError> {
        Err(TransportError::Unavailable(
            "fix transport: deals not implemented".into(),
        ))
    }

    async fn ticks(&self, _symbols: &[String]) -> Result<BoxStream<'static, Tick>, TransportError> {
        // Empty rather than an error: the engine tolerates a quiet feed, and
        // market data over FIX is a subscription this seam does not open yet.
        Ok(stream::empty().boxed())
    }

    async fn send(
        &self,
        _cmd: &BrokerCommand,
        _mutation_id: &str,
    ) -> Result<BrokerResult, TransportError> {
        // Refused in every build. fix-engine can build every order type and
        // its tests prove the bytes, but sending one is a separate decision
        // with its own gates.
        Err(TransportError::Unavailable(
            "fix transport has no order path".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn venue() -> FixTransport {
        FixTransport::new(
            "127.0.0.1:5001".into(),
            "CLIENT".into(),
            "BROKER".into(),
            "sim".into(),
        )
    }

    #[test]
    fn it_knows_whether_it_has_been_configured() {
        assert!(venue().is_configured());
        let mut blank = venue();
        blank.address = "  ".into();
        assert!(!blank.is_configured(), "whitespace is not an endpoint");
        let mut no_target = venue();
        no_target.target_comp_id = String::new();
        assert!(!no_target.is_configured());
    }

    #[test]
    fn credentials_and_heartbeat_are_optional_extras() {
        let plain = venue();
        assert!(plain.username.is_none() && plain.password.is_none());
        assert_eq!(plain.heartbeat_seconds, 30);
        let with = venue()
            .with_credentials("u".into(), "p".into())
            .with_heartbeat(60);
        assert_eq!(with.username.as_deref(), Some("u"));
        assert_eq!(with.heartbeat_seconds, 60);
    }

    #[test]
    fn it_promises_the_engine_nothing_it_has_not_proved() {
        let c = venue().capabilities();
        assert!(!c.ticks && !c.history && !c.deals && !c.orders);
        assert_eq!(venue().name(), "fix");
    }

    #[tokio::test]
    async fn there_is_no_order_path_in_any_build() {
        let cmd = BrokerCommand::ClosePosition {
            ticket: 1,
            volume: None,
        };
        let err = venue().send(&cmd, "m-1").await.unwrap_err();
        assert!(matches!(err, TransportError::Unavailable(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_quiet_feed_is_not_an_error() {
        let stream = venue().ticks(&["XAUUSD".to_string()]).await.unwrap();
        assert_eq!(stream.collect::<Vec<_>>().await.len(), 0);
    }
}
