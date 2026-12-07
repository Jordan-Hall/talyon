//! How long each stage of an order took on its way to the broker and back
//! (requirement 3.14: the broker's confirmation took 0.35 s on one run and
//! 11 to 22 s on the next). Every time is measured from the moment the
//! transport took the order, so the stages add up along one line:
//!
//! - `start_ms`: the worker began it. Before this the order waited for the
//!   broker session's thread (another request, a reconnect).
//! - `probe_ms`: the link had been quiet, so it was checked first; how long
//!   that check took. Absent when the link was busy enough not to need it.
//! - `sent_ms`: the order was written to the socket.
//! - `first_ack_ms`: the broker's first answer: its provisional receipt with
//!   the order ticket, or the final result when that came first.
//! - `result_ms`: the final result, or when the transport handed the order
//!   back undecided.
//!
//! Kept in memory, the latest [`KEEP`], for Diagnostics (`GET /diagnostics/orders`)
//! and one log line per order.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::model::BrokerCommand;

/// How many orders Diagnostics keeps.
pub const KEEP: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderTiming {
    pub mutation_id: String,
    /// The command: market, pending, close_position, modify_position, ...
    pub kind: String,
    /// Wall clock when the transport took the order (ms since 1970).
    pub at_ms: i64,
    pub start_ms: Option<u64>,
    pub probe_ms: Option<u64>,
    pub sent_ms: Option<u64>,
    pub first_ack_ms: Option<u64>,
    pub result_ms: Option<u64>,
    /// confirmed, rejected, not_sent, uncertain or failed.
    pub outcome: String,
    pub retcode: Option<i32>,
}

impl OrderTiming {
    pub fn new(mutation_id: &str, command: &BrokerCommand, at_ms: i64) -> Self {
        let kind = serde_json::to_value(command)
            .ok()
            .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_owned))
            .unwrap_or_default();
        Self {
            mutation_id: mutation_id.into(),
            kind,
            at_ms,
            ..Default::default()
        }
    }

    /// Where the time went, stage by stage: queue, link check, send, broker's
    /// first answer, then to the final result. A stage not reached is absent.
    pub fn stages(&self) -> Vec<(&'static str, u64)> {
        let mut out = Vec::new();
        let mut last = 0;
        let mut step = |name: &'static str, at: Option<u64>| {
            if let Some(at) = at {
                out.push((name, at.saturating_sub(last)));
                last = at.max(last);
            }
        };
        step("queue", self.start_ms);
        // The link check sits between start and send; it is reported as its own span.
        if let (Some(start), Some(probe)) = (self.start_ms, self.probe_ms) {
            step("link_check", Some(start + probe));
        }
        step("send", self.sent_ms);
        step("broker_ack", self.first_ack_ms);
        step("to_result", self.result_ms);
        out
    }

    /// One line for the log: "market confirmed in 412 ms: queue 3, send 9, broker_ack 380, to_result 20".
    pub fn line(&self) -> String {
        let stages: Vec<String> = self
            .stages()
            .iter()
            .map(|(n, ms)| format!("{n} {ms}"))
            .collect();
        format!(
            "{} {} in {} ms: {}",
            if self.kind.is_empty() {
                "order"
            } else {
                &self.kind
            },
            if self.outcome.is_empty() {
                "unknown"
            } else {
                &self.outcome
            },
            self.result_ms
                .map(|m| m.to_string())
                .unwrap_or_else(|| "?".into()),
            stages.join(", ")
        )
    }
}

/// The latest orders' timings.
#[derive(Debug, Default)]
pub struct OrderTimings {
    list: Mutex<VecDeque<OrderTiming>>,
}

impl OrderTimings {
    pub fn push(&self, t: OrderTiming) {
        let mut list = self.list.lock().unwrap();
        if list.len() >= KEEP {
            list.pop_front();
        }
        list.push_back(t);
    }

    /// Oldest first.
    pub fn recent(&self) -> Vec<OrderTiming> {
        self.list.lock().unwrap().iter().cloned().collect()
    }
}

/// Median, 90th percentile and slowest of each stage, over `orders`, for the
/// Diagnostics summary. A stage no order reached is left out.
pub fn summary(orders: &[OrderTiming]) -> serde_json::Value {
    let mut by: std::collections::BTreeMap<&'static str, Vec<u64>> = Default::default();
    for o in orders {
        for (name, ms) in o.stages() {
            by.entry(name).or_default().push(ms);
        }
        if let Some(total) = o.result_ms {
            by.entry("total").or_default().push(total);
        }
    }
    let mut out = serde_json::Map::new();
    for (name, mut v) in by {
        v.sort_unstable();
        let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        out.insert(name.into(), serde_json::json!({"median": at(0.5), "p90": at(0.9), "max": v[v.len() - 1], "n": v.len()}));
    }
    serde_json::Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Side;

    fn market() -> BrokerCommand {
        BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 0.0,
            tp: 0.0,
            comment: String::new(),
        }
    }

    #[test]
    fn stages_split_one_line_and_add_up_to_the_total() {
        let t = OrderTiming {
            start_ms: Some(3),
            probe_ms: Some(40),
            sent_ms: Some(52),
            first_ack_ms: Some(400),
            result_ms: Some(11_400),
            outcome: "confirmed".into(),
            ..OrderTiming::new("m1", &market(), 1)
        };
        assert_eq!(t.kind, "market");
        let stages = t.stages();
        assert_eq!(
            stages,
            vec![
                ("queue", 3),
                ("link_check", 40),
                ("send", 9),
                ("broker_ack", 348),
                ("to_result", 11_000)
            ]
        );
        assert_eq!(stages.iter().map(|(_, ms)| ms).sum::<u64>(), 11_400);
        assert_eq!(
            t.line(),
            "market confirmed in 11400 ms: queue 3, link_check 40, send 9, broker_ack 348, to_result 11000"
        );
    }

    #[test]
    fn a_stage_not_reached_is_absent_not_zero() {
        let t = OrderTiming {
            start_ms: Some(2_100),
            result_ms: Some(2_100),
            outcome: "not_sent".into(),
            ..OrderTiming::new("m2", &market(), 1)
        };
        assert_eq!(t.stages(), vec![("queue", 2_100), ("to_result", 0)]);
    }

    #[test]
    fn only_the_latest_are_kept_and_summarised() {
        let all = OrderTimings::default();
        for i in 0..(KEEP as u64 + 5) {
            all.push(OrderTiming {
                start_ms: Some(1),
                sent_ms: Some(2),
                first_ack_ms: Some(2 + i),
                result_ms: Some(3 + i),
                ..OrderTiming::new(&format!("m{i}"), &market(), i as i64)
            });
        }
        let recent = all.recent();
        assert_eq!(recent.len(), KEEP);
        assert_eq!(recent[0].mutation_id, "m5");
        let s = summary(&recent);
        assert_eq!(s["total"]["max"], 3 + KEEP as u64 + 4);
        assert_eq!(s["queue"]["median"], 1);
        assert_eq!(s["total"]["n"], KEEP);
        assert!(s.get("link_check").is_none());
    }
}
