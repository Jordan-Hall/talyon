//! Browser sessions run the same supervised core as the mobile service.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use talyon_core::host::Handle;
use tokio::sync::watch;

pub const IDLE: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Native,
    Webterm,
}

#[derive(Serialize)]
pub struct Status {
    pub connected: bool,
    pub account_id: Option<i64>,
    pub transport: Option<Mode>,
    pub server_trading_enabled: bool,
}
impl Status {
    pub fn disconnected() -> Self {
        Self {
            connected: false,
            account_id: None,
            transport: None,
            server_trading_enabled: false,
        }
    }

    pub fn with_server_trading(mut self, enabled: bool) -> Self {
        self.server_trading_enabled = enabled;
        self
    }
}

pub struct Session {
    pub user: i64,
    pub family: String,
    pub tenant: String,
    pub account: i64,
    pub login: i64,
    pub server: String,
    pub mode: Mode,
    pub handle: Mutex<Handle>,
    pub ended: watch::Sender<bool>,
    pub touched: Mutex<Instant>,
    /// When this session next renews the account's lease (account_lease.rs);
    /// None while it does not hold it.
    pub lease: Mutex<Option<Instant>>,
    pub signals: tokio::sync::mpsc::Sender<talyon_core::signals::inbox::Inbound>,
}
impl Session {
    pub fn status(&self) -> Status {
        if *self.ended.borrow() {
            return Status::disconnected();
        }
        Status {
            connected: true,
            account_id: Some(self.account),
            transport: Some(self.mode),
            server_trading_enabled: true,
        }
    }
    pub fn end(&self) {
        if self.ended.send_replace(true) {
            return;
        }
        self.handle.lock().unwrap().stop_now();
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.end();
    }
}

#[derive(Default)]
pub struct Sessions {
    active: Mutex<HashMap<(i64, String), Arc<Session>>>,
    pub connecting: tokio::sync::Mutex<()>,
}
impl Sessions {
    pub fn get(&self, user: i64, family: &str) -> Option<Arc<Session>> {
        self.active
            .lock()
            .unwrap()
            .get(&(user, family.to_owned()))
            .cloned()
    }
    pub fn all(&self) -> Vec<Arc<Session>> {
        self.active.lock().unwrap().values().cloned().collect()
    }
    pub fn busy(&self, login: i64, server: &str) -> bool {
        self.active
            .lock()
            .unwrap()
            .values()
            .any(|s| s.login == login && s.server.eq_ignore_ascii_case(server))
    }
    pub fn insert(&self, session: Arc<Session>) {
        self.active
            .lock()
            .unwrap()
            .insert((session.user, session.family.clone()), session);
    }
    pub fn disconnect_family(&self, user: i64, family: &str) {
        if let Some(s) = self
            .active
            .lock()
            .unwrap()
            .remove(&(user, family.to_owned()))
        {
            s.end();
        }
    }
    pub fn disconnect_except(&self, user: i64, keep: Option<&str>) {
        self.active.lock().unwrap().retain(|_, s| {
            let retain = s.user != user || keep == Some(s.family.as_str());
            if !retain {
                s.end();
            }
            retain
        });
    }
    pub fn disconnect_tenant(&self, tenant: &str) {
        self.active.lock().unwrap().retain(|_, s| {
            if s.tenant == tenant {
                s.end();
                false
            } else {
                true
            }
        });
    }
    pub fn disconnect_account(&self, account: i64) {
        self.active.lock().unwrap().retain(|_, s| {
            if s.account == account {
                s.end();
                false
            } else {
                true
            }
        });
    }
    pub fn forward(&self, users: &[(i64, String)], message: &talyon_core::signals::inbox::Inbound) {
        for session in self.all() {
            if users
                .iter()
                .any(|(user, tenant)| *user == session.user && *tenant == session.tenant)
                && {
                    let mut attributed = message.clone();
                    attributed.source = Some(talyon_core::signals::inbox::Source::Hub {
                        hub_id: "embedded_hub".into(),
                        tenant_id: session.tenant.clone(),
                        member_id: session.user,
                    });
                    session.signals.try_send(attributed).is_err()
                }
            {
                self.disconnect_family(session.user, &session.family);
            }
        }
    }
}

/// Explicit mobile API surface. Ingest, deployment and transport switching
/// cannot be reached through a browser account's core.
pub fn allowed(method: &str, path: &str) -> bool {
    if path.contains('%') || path.contains("..") || path.contains('\\') || path.contains('?') {
        return false;
    }
    let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
    match (method, parts.as_slice()) {
        (
            "GET",
            [
                "state" | "bars" | "deals" | "events" | "settings" | "markup" | "drawings"
                | "alerts" | "labels" | "ranker" | "log" | "signals" | "performance" | "standings"
                | "calendar" | "execution" | "rulebook" | "propguard" | "price-range"
                | "stop-check" | "size-check",
            ],
        ) => true,
        (
            "GET",
            ["signals", "history"]
            | ["strategies", "stats"]
            | ["propguard", "status" | "presets"]
            | ["analytics", "excursion" | "heatmap"]
            | ["scanner", "matrix"]
            | ["diagnostics", "execution-quality"]
            | ["execution", "policy" | "low-account-override"],
        ) => true,
        ("GET", ["scripts", "examples"]) => true,
        ("GET", ["positions", id, "breakeven"]) => id.parse::<i64>().is_ok_and(|v| v > 0),
        (
            "POST",
            [
                "watch" | "mutate" | "one-click" | "arm" | "disarm" | "network" | "labels"
                | "alerts",
            ],
        ) => true,
        ("POST", ["scripts", "run"] | ["research", "portfolio"]) => true,
        (
            "POST",
            [
                "execution",
                "trade-action" | "preview" | "pause" | "resume" | "reconcile",
            ]
            | ["standings", "hold"]
            | ["trade-groups"]
            | ["trade-groups", "split"]
            | ["ranker", "train"]
            | [
                "rulebook",
                "rules" | "read" | "clarify" | "status" | "advice",
            ]
            | ["orders", "batch" | "oco" | "plan"]
            | ["strategies", "sweep"]
            | ["strategies", "sweep", "choices"],
        ) => true,
        (
            "PUT",
            ["settings" | "drawings" | "propguard"]
            | ["execution", "policy" | "low-account-override"],
        ) => true,
        ("POST", ["positions", id, "trailing"]) => id.parse::<i64>().is_ok_and(|v| v > 0),
        (
            "POST",
            ["signals", id, "approve" | "reject"]
            | ["strategies", id, "backtest" | "group_backtest" | "split"],
        ) => valid_id(id),
        ("PUT" | "DELETE", ["rulebook", "rules", id]) | ("DELETE", ["rulebook", "pending", id]) => {
            valid_id(id)
        }
        ("DELETE", ["drawings" | "alerts", id]) => valid_id(id),
        ("POST", ["orders", "plan", id, "finish" | "cancel"]) => valid_id(id),
        _ => false,
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_surface_cannot_route_to_ingest_or_another_host() {
        for path in [
            "signals/inbound",
            "transport",
            "telegram",
            "app/apk",
            "../mutate",
            "https://example.com/mutate",
            "%2e%2e/mutate",
            "state?token=stolen",
        ] {
            for method in ["GET", "POST", "PUT", "DELETE"] {
                assert!(!allowed(method, path), "{method} {path}");
            }
        }
        assert!(allowed("POST", "one-click"));
        assert!(!allowed("GET", "one-click"));
        assert!(allowed("POST", "trade-groups") && allowed("POST", "trade-groups/split"));
        assert!(!allowed("DELETE", "trade-groups") && !allowed("POST", "trade-groups/other"));
        assert!(allowed("GET", "events"));
        assert!(allowed("POST", "signals/a-b/approve"));
        assert!(allowed("POST", "scripts/run"));
        assert!(allowed("GET", "scripts/examples"));
        assert!(allowed("POST", "research/portfolio"));
        assert!(allowed("GET", "alerts"));
        assert!(allowed("POST", "alerts"));
        assert!(allowed("DELETE", "alerts/alert-1"));
        assert!(!allowed("PUT", "alerts"));
        assert!(!allowed("DELETE", "alerts/"));
        assert!(!allowed("DELETE", "alerts/../mutate"));
    }

    #[test]
    fn the_rules_guardian_and_strategy_screens_reach_their_routes() {
        for (method, path) in [
            ("GET", "rulebook"),
            ("POST", "rulebook/rules"),
            ("PUT", "rulebook/rules/daily-loss_1"),
            ("DELETE", "rulebook/rules/daily-loss_1"),
            ("DELETE", "rulebook/pending/daily-loss_1"),
            ("POST", "rulebook/read"),
            ("POST", "rulebook/clarify"),
            ("POST", "rulebook/status"),
            ("POST", "rulebook/advice"),
            ("GET", "propguard"),
            ("PUT", "propguard"),
            ("GET", "propguard/status"),
            ("GET", "propguard/presets"),
            ("POST", "strategies/sweep"),
            ("POST", "strategies/sweep/choices"),
            ("POST", "strategies/orb/split"),
            ("POST", "strategies/orb/group_backtest"),
            ("POST", "orders/batch"),
            ("POST", "orders/oco"),
            ("POST", "orders/plan"),
            ("POST", "orders/plan/plan-1/finish"),
            ("POST", "orders/plan/plan-1/cancel"),
            ("GET", "scanner/matrix"),
            ("GET", "analytics/excursion"),
            ("GET", "analytics/heatmap"),
            ("GET", "diagnostics/execution-quality"),
            ("GET", "price-range"),
            ("GET", "stop-check"),
            ("GET", "size-check"),
        ] {
            assert!(allowed(method, path), "{method} {path}");
        }
        assert!(!allowed("PUT", "rulebook"));
        assert!(!allowed("PUT", "rulebook/rules/"));
        assert!(!allowed("PUT", "rulebook/pending/daily-loss_1"));
        assert!(!allowed("DELETE", "rulebook/rules/a/b"));
        assert!(!allowed("POST", "orders/guards"));
        assert!(!allowed("POST", "orders/plan/a.b/finish"));
        assert!(!allowed("POST", "orders/plan/plan-1"));
        assert!(!allowed("PUT", "copier/rules"));
    }
}
