//! Pre-Failure Flight Recorder (inspired by Jane Street's `magic-trace` ring-buffer model).
//!
//! Keeps a bounded in-memory ring buffer of recent execution events (ticks, spread spikes,
//! risk-gate evaluations, order sends, broker rejections). Whenever a critical trigger fires
//! (order rejection, excessive slippage, prop-guard breach, kill switch), [`FlightRecorder::snapshot`]
//! freezes the exact timeline leading up to the incident for post-mortem analysis.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlightEventKind {
    Tick,
    Signal,
    RiskCheck,
    OrderSent,
    OrderAck,
    OrderFill,
    OrderReject,
    KillSwitch,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlightEvent {
    pub seq: u64,
    pub at_ms: i64,
    pub kind: FlightEventKind,
    pub symbol: String,
    pub summary: String,
    #[serde(default)]
    pub metrics: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlightSnapshot {
    pub trigger_reason: String,
    pub triggered_at_ms: i64,
    pub capacity: usize,
    pub dropped_before_window: u64,
    pub events: Vec<FlightEvent>,
}

/// Bounded ring-buffer recorder for pre-incident execution timelines.
#[derive(Debug, Clone)]
pub struct FlightRecorder {
    capacity: usize,
    next_seq: u64,
    dropped: u64,
    ring: VecDeque<FlightEvent>,
}

impl FlightRecorder {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(8);
        Self {
            capacity: cap,
            next_seq: 1,
            dropped: 0,
            ring: VecDeque::with_capacity(cap),
        }
    }

    pub fn record(
        &mut self,
        at_ms: i64,
        kind: FlightEventKind,
        symbol: impl Into<String>,
        summary: impl Into<String>,
        metrics: serde_json::Value,
    ) -> u64 {
        if self.ring.len() == self.capacity {
            self.ring.pop_front();
            self.dropped += 1;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.ring.push_back(FlightEvent {
            seq,
            at_ms,
            kind,
            symbol: symbol.into(),
            summary: summary.into(),
            metrics,
        });
        seq
    }

    pub fn len(&self) -> usize {
        self.ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    /// Freeze the current rolling window into an immutable incident snapshot.
    pub fn snapshot(&self, reason: impl Into<String>, triggered_at_ms: i64) -> FlightSnapshot {
        FlightSnapshot {
            trigger_reason: reason.into(),
            triggered_at_ms,
            capacity: self.capacity,
            dropped_before_window: self.dropped,
            events: self.ring.iter().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_keeps_latest_events_and_snapshots_cleanly() {
        let mut rec = FlightRecorder::new(8);
        for i in 0..12 {
            rec.record(
                1000 + i * 10,
                FlightEventKind::Tick,
                "XAUUSD",
                format!("tick {i}"),
                serde_json::json!({"spread": 0.2}),
            );
        }
        assert_eq!(rec.len(), 8);
        let snap = rec.snapshot("slippage_spike", 1125);
        assert_eq!(snap.dropped_before_window, 4);
        assert_eq!(snap.events.len(), 8);
        assert_eq!(snap.events.first().unwrap().seq, 5);
        assert_eq!(snap.events.last().unwrap().seq, 12);
    }
}
