//! Is every piece of the desk running? The hub reads the desk engine itself
//! (the reference poller) and the other services check in; a service that
//! goes quiet, or says it is failing, is reported to the platform's owners on
//! the "Talyon Desk Status" channel, and again when it recovers.
//!
//! On 27 Sep the PC's strategy desk stopped at 02:32 and nobody knew for a
//! day; on 28 Sep the broker refused the desk's logins for seven minutes.
//! Both would have been one notification.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::Serialize;

/// Outside Telegram's id range, among the platform's own ids.
pub const STATUS_CHANNEL: i64 = -2_000_000_000_100;
/// Ids at or below this are the platform's own, outside Telegram's range: no
/// ingester may post on them. Only the hub writes there (`STATUS_CHANNEL`).
pub const PLATFORM_IDS_FROM: i64 = -2_000_000_000_000;
/// Retired strategy channels.
pub const RETIRED_CHANNELS: [i64; 2] = [-2_000_000_000_001, -2_000_000_000_002];
pub const STATUS_CHANNEL_NAME: &str = "Talyon Desk Status";

/// A service that has not checked in for this long is down.
const QUIET_MS: i64 = 5 * 60_000;
/// The desk is read every five seconds, so it is missed sooner.
const DESK_QUIET_MS: i64 = 2 * 60_000;
/// Bitcoin trades all week: its price older than this means no prices at all.
const STALE_PRICE_MS: i64 = 5 * 60_000;
/// Down for this long before anyone is told: a restart is not an outage.
const GRACE_MS: i64 = 2 * 60_000;
/// While still down, reminded this often.
const REMIND_MS: i64 = 6 * 3_600_000;

pub const DESK: &str = "desk";

#[derive(Debug, Clone, Default)]
struct Service {
    seen_ms: Option<i64>,
    ok: bool,
    detail: String,
    down_since: Option<i64>,
    down_reason: String,
    told_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Status {
    pub service: String,
    pub up: bool,
    pub detail: String,
    pub seen_ms: Option<i64>,
    pub down_since_ms: Option<i64>,
}

/// What to tell the owners.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub service: String,
    pub text: String,
}

pub struct Ops {
    started_ms: i64,
    services: Mutex<BTreeMap<String, Service>>,
}

fn label(service: &str) -> String {
    match service {
        DESK => "Desk engine".into(),
        "watcher" => "Telegram watcher".into(),
        "strategies" => "BTC and gold strategies".into(),
        other => other.to_string(),
    }
}

fn minutes(ms: i64) -> String {
    let m = (ms / 60_000).max(1);
    if m < 120 {
        format!("{m} min")
    } else {
        format!("{} h {} min", m / 60, m % 60)
    }
}

impl Ops {
    /// `expected` services are watched from the start, so one that never
    /// comes up after a restart is reported too.
    pub fn new(expected: &[String], now_ms: i64) -> Self {
        let services = expected
            .iter()
            .map(|s| {
                (
                    s.clone(),
                    Service {
                        ok: true,
                        ..Default::default()
                    },
                )
            })
            .collect();
        Self {
            started_ms: now_ms,
            services: Mutex::new(services),
        }
    }

    pub fn check_in(&self, service: &str, ok: bool, detail: &str, now_ms: i64) {
        let mut all = self.services.lock().unwrap();
        let s = all.entry(service.to_string()).or_default();
        s.seen_ms = Some(now_ms);
        s.ok = ok;
        s.detail = detail.chars().take(200).collect();
    }

    /// The desk answered; `price_ms` is when its newest Bitcoin price was quoted.
    pub fn desk_read(&self, price_ms: Option<i64>, now_ms: i64) {
        match price_ms {
            Some(t) if now_ms - t > STALE_PRICE_MS => self.check_in(
                DESK,
                false,
                &format!("prices are {} old", minutes(now_ms - t)),
                now_ms,
            ),
            None => self.check_in(DESK, false, "no prices", now_ms),
            Some(_) => self.check_in(DESK, true, "", now_ms),
        }
    }

    fn fault(&self, name: &str, s: &Service, now_ms: i64) -> Option<String> {
        let quiet = if name == DESK {
            DESK_QUIET_MS
        } else {
            QUIET_MS
        };
        let since = s.seen_ms.unwrap_or(self.started_ms);
        if now_ms - since > quiet {
            return Some(match s.seen_ms {
                Some(_) => format!("no word from it for {}", minutes(now_ms - since)),
                None => "has not started".into(),
            });
        }
        (!s.ok).then(|| {
            if s.detail.is_empty() {
                "reports a fault".into()
            } else {
                s.detail.clone()
            }
        })
    }

    /// Advance every service's state; what the owners should hear now.
    pub fn review(&self, now_ms: i64) -> Vec<Notice> {
        let mut out = Vec::new();
        let mut all = self.services.lock().unwrap();
        let names: Vec<String> = all.keys().cloned().collect();
        for name in names {
            let fault = self.fault(&name, &all[&name], now_ms);
            let s = all.get_mut(&name).unwrap();
            match fault {
                Some(reason) => {
                    let since = *s.down_since.get_or_insert(now_ms);
                    s.down_reason = reason.clone();
                    let due = match s.told_ms {
                        None => now_ms - since >= GRACE_MS,
                        Some(t) => now_ms - t >= REMIND_MS,
                    };
                    if due {
                        let still = if s.told_ms.is_some() {
                            format!(", down for {}", minutes(now_ms - since))
                        } else {
                            String::new()
                        };
                        out.push(Notice {
                            service: name.clone(),
                            text: format!("{} is down: {reason}{still}", label(&name)),
                        });
                        s.told_ms = Some(now_ms);
                    }
                }
                None => {
                    if let (Some(since), Some(_)) = (s.down_since, s.told_ms) {
                        out.push(Notice {
                            service: name.clone(),
                            text: format!(
                                "{} is back after {}",
                                label(&name),
                                minutes(now_ms - since)
                            ),
                        });
                    }
                    s.down_since = None;
                    s.told_ms = None;
                    s.down_reason.clear();
                }
            }
        }
        out
    }

    pub fn status(&self, now_ms: i64) -> Vec<Status> {
        let all = self.services.lock().unwrap();
        all.iter()
            .map(|(name, s)| {
                let fault = self.fault(name, s, now_ms);
                Status {
                    service: name.clone(),
                    up: fault.is_none(),
                    detail: fault.unwrap_or_default(),
                    seen_ms: s.seen_ms,
                    down_since_ms: s.down_since,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: i64 = 60_000;

    #[test]
    fn a_service_that_goes_quiet_is_reported_once_after_the_grace_and_again_when_back() {
        let ops = Ops::new(&["watcher".into()], 0);
        ops.check_in("watcher", true, "", 0);
        assert!(ops.review(4 * M).is_empty());
        // Quiet from 5 min: down, but not told until 2 min later.
        assert!(ops.review(6 * M).is_empty());
        let told = ops.review(8 * M);
        assert_eq!(told.len(), 1);
        assert!(
            told[0]
                .text
                .starts_with("Telegram watcher is down: no word from it for 8 min"),
            "{}",
            told[0].text
        );
        assert!(ops.review(9 * M).is_empty());
        ops.check_in("watcher", true, "", 10 * M);
        let back = ops.review(10 * M);
        assert_eq!(back[0].text, "Telegram watcher is back after 4 min");
        assert!(ops.review(11 * M).is_empty());
    }

    #[test]
    fn a_restart_inside_the_grace_is_not_an_outage() {
        let ops = Ops::new(&[], 0);
        ops.check_in("strategies", false, "worker restarting", 0);
        assert!(ops.review(M).is_empty());
        ops.check_in("strategies", true, "", M);
        assert!(ops.review(4 * M).is_empty());
        ops.check_in("strategies", true, "", 9 * M);
        assert!(ops.review(10 * M).is_empty());
    }

    #[test]
    fn stale_desk_prices_are_a_fault_and_a_long_outage_is_reminded() {
        let ops = Ops::new(&[DESK.into()], 0);
        ops.desk_read(Some(0), 10 * M);
        ops.review(10 * M);
        let told = ops.review(12 * M);
        assert_eq!(told[0].text, "Desk engine is down: prices are 10 min old");
        ops.desk_read(Some(0), 12 * M + REMIND_MS);
        let again = ops.review(12 * M + REMIND_MS);
        assert!(again[0].text.contains("down for 6 h"), "{}", again[0].text);
    }

    #[test]
    fn an_expected_service_that_never_starts_is_reported() {
        let ops = Ops::new(&["strategies".into()], 0);
        assert!(ops.review(4 * M).is_empty());
        ops.review(6 * M);
        let told = ops.review(8 * M);
        assert_eq!(
            told[0].text,
            "BTC and gold strategies is down: has not started"
        );
        assert!(!ops.status(8 * M)[0].up);
    }
}
