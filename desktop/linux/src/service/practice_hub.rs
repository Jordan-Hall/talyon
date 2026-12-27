//! A pretend hub on this computer, for tests and for trying the app without
//! contacting anyone: one member, their paper accounts, and prices that move.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct World {
    pub accounts: Vec<Value>,
    pub alerts: Vec<Value>,
    pub configs: std::collections::HashMap<i64, (i64, Value, Value)>,
    /// What was asked: "POST /path", and the body.
    pub asked: Vec<(String, Value)>,
    /// Asks for a code after the password.
    pub wants_code: bool,
    /// The next order is placed, but its answer never arrives.
    pub lose_answer: bool,
    /// The member may use every part of the brand's admin.
    pub staff: bool,
    /// Closing this market is refused.
    pub closed_market: String,
    /// The member's saved charts, and how often they were saved.
    pub charts: (i64, Value),
    /// Charts members share: the chart, its drawings and its version.
    pub shared: Vec<Value>,
    /// Traders the member follows.
    follows: Vec<i64>,
    seen: Vec<String>,
    next: i64,
}

pub struct Hub {
    pub base: String,
    pub world: Arc<Mutex<World>>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

const MARKETS: [(&str, f64, i64, f64, f64); 5] = [
    ("XAUUSD", 4000.0, 2, 100.0, 0.3),
    ("BTCUSD", 95_000.0, 2, 1.0, 12.0),
    ("EURUSD", 1.17, 5, 100_000.0, 0.00008),
    ("US100", 25_000.0, 1, 10.0, 1.2),
    ("GER40", 24_000.0, 1, 10.0, 1.5),
];

/// A price that only depends on the time, so candles and ticks agree.
fn price(symbol: &str, seconds: f64) -> (f64, f64) {
    let m = MARKETS
        .iter()
        .find(|m| m.0 == symbol)
        .unwrap_or(&MARKETS[0]);
    let t = seconds / 60.0;
    let wave = (t / 7.0).sin() * 0.0006
        + (t / 31.0).sin() * 0.0021
        + (t / 173.0).cos() * 0.0048
        + (t * 1.7).sin() * 0.00022
        + (t / 1440.0).sin() * 0.012;
    let k = 10f64.powi(m.2 as i32);
    let bid = (m.1 * (1.0 + wave) * k).round() / k;
    (bid, ((bid + m.4) * k).round() / k)
}

fn bars(symbol: &str, tf: &str, count: i64, before: Option<i64>) -> Value {
    let step = match tf {
        "M1" => 60,
        "M5" => 300,
        "M15" => 900,
        "M30" => 1800,
        "H4" => 14_400,
        "D1" => 86_400,
        "W1" => 604_800,
        _ => 3600,
    };
    let s = now() / 1000;
    let last = before.map_or(s, |b| b.min(s) - 1) / step;
    let list: Vec<Value> = (0..count)
        .rev()
        .map(|i| {
            let from = (last - i) * step;
            let to = (from + step).min(s.max(from + 1));
            let at: Vec<f64> = (0..=12).map(|k| price(symbol, from as f64 + (to - from) as f64 * f64::from(k) / 12.0).0).collect();
            let (high, low) = at.iter().fold((f64::MIN, f64::MAX), |(h, l), p| (h.max(*p), l.min(*p)));
            json!({ "time": from, "open": at[0], "high": high, "low": low, "close": at[12], "volume": 300 + (from / step * 7919) % 700 })
        })
        .collect();
    json!({ "symbol": symbol, "tf": tf, "bars": list })
}

fn quotes() -> Vec<Value> {
    MARKETS.iter().map(|m| (m.0, price(m.0, now() as f64 / 1000.0))).map(|(s, (b, a))| json!({ "symbol": s, "bid": b, "ask": a, "time_ms": now(), "updated_ms": now() })).collect()
}

impl World {
    fn show(&self) -> Value {
        let markets: Vec<Value> = MARKETS
            .iter()
            .map(|m| json!({ "symbol": m.0, "digits": m.2, "per_unit": m.3, "contract_size": m.3 }))
            .collect();
        let accounts: Vec<Value> = self
            .accounts
            .iter()
            .map(|a| {
                let mut a = a.clone();
                a["markets"] = json!(markets);
                a
            })
            .collect();
        json!({ "accounts": accounts, "symbols": quotes() })
    }

    fn id(&mut self) -> i64 {
        self.next += 1;
        self.next
    }

    fn close(&mut self, account: usize, id: i64, pct: f64) -> Result<(), (u16, Value)> {
        let a = &mut self.accounts[account];
        let list = a["positions"].as_array_mut().expect("a list");
        let i = list
            .iter()
            .position(|p| p["id"] == id)
            .ok_or((404, json!({ "error": "that trade is not open" })))?;
        if list[i]["symbol"] == self.closed_market.as_str() {
            return Err((409, json!({ "error": "the market is closed" })));
        }
        let mut t = list[i].clone();
        let volume = t["volume"].as_f64().unwrap_or(0.0);
        let part = (volume * pct).round() / 100.0;
        let symbol = t["symbol"].as_str().unwrap_or_default().to_string();
        let (bid, ask) = price(&symbol, now() as f64 / 1000.0);
        let buy = t["side"] == "buy";
        let unit = MARKETS.iter().find(|m| m.0 == symbol).map_or(1.0, |m| m.3);
        let (exit, entry) = (
            if buy { bid } else { ask },
            t["entry_price"].as_f64().unwrap_or(0.0),
        );
        let pnl =
            ((if buy { exit - entry } else { entry - exit }) * unit * part * 100.0).round() / 100.0;
        if pct >= 100.0 {
            list.remove(i);
        } else {
            list[i]["volume"] = json!(((volume - part) * 100.0).round() / 100.0);
        }
        for (k, v) in [
            ("id", json!(id * 10 + 1)),
            ("volume", json!(part)),
            ("exit_price", json!(exit)),
            ("pnl", json!(pnl)),
            ("closed_ms", json!(now())),
            ("reason", json!("Closed by you")),
        ] {
            t[k] = v;
        }
        a["recent_trades"].as_array_mut().expect("a list").push(t);
        a["balance"] = json!(a["balance"].as_f64().unwrap_or(0.0) + pnl);
        a["equity"] = a["balance"].clone();
        Ok(())
    }

    fn order(&mut self, account: usize, b: &Value) {
        let mutation = b["client_mutation_id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        if self.seen.contains(&mutation) {
            return;
        }
        self.seen.push(mutation);
        let id = self.id();
        let symbol = b["symbol"].as_str().unwrap_or_default();
        let (bid, ask) = price(symbol, now() as f64 / 1000.0);
        let mut row = b.clone();
        row["id"] = json!(id);
        let list = if let Some(at) = b["price"].as_f64() {
            let buy = b["side"] == "buy";
            row["kind"] = json!(format!(
                "{}_{}",
                if buy { "buy" } else { "sell" },
                if (at < ask) == buy { "limit" } else { "stop" }
            ));
            row["created_ms"] = json!(now());
            "orders"
        } else {
            row["entry_price"] = json!(if b["side"] == "buy" { ask } else { bid });
            row["opened_ms"] = json!(now());
            "positions"
        };
        self.accounts[account][list]
            .as_array_mut()
            .expect("a list")
            .push(row);
    }

    /// The member is number 7; Alex, number 4, shares a gold chart with them.
    fn shared(
        &mut self,
        method: &str,
        parts: &[&str],
        expected: Option<i64>,
        b: &Value,
    ) -> (u16, Value) {
        if self.shared.is_empty() {
            let t = now() / 1000 / 900 * 900;
            let p = price("XAUUSD", t as f64).0.round();
            self.shared.push(json!({
                "chart": { "id": 1, "owner": { "id": 4, "name": "Alex Practice" }, "symbol": "XAUUSD", "timeframe": "M15", "visibility": "brand", "live": true }, "version": 1, "copying": false,
                "drawings": [
                    { "id": "s1", "shape": "hline", "points": [[t - 40_000, p + 12.0]], "text": "Weekly high", "colour": "#38bdf8", "width": 2, "alert": true, "timeframe": "" },
                    { "id": "s2", "shape": "rect", "points": [[t - 60_000, p - 14.0], [t - 9_000, p - 6.0]], "text": "Demand", "colour": "#a78bfa", "width": 1, "alert": false, "timeframe": "" },
                    { "id": "s3", "shape": "text", "points": [[t - 30_000, p + 20.0]], "text": "Wait for the close", "colour": "#d9a441", "width": 1, "alert": false, "timeframe": "M15" },
                ],
            }));
        }
        let missing = (404, json!({ "error": "that chart is not here" }));
        let brief = |c: &Value| {
            let mut v = c["chart"].clone();
            (v["version"], v["copying"]) = (c["version"].clone(), c["copying"].clone());
            v
        };
        let Some(id) = parts.first() else {
            if method == "GET" {
                return (
                    200,
                    json!({ "charts": self.shared.iter().map(brief).collect::<Vec<_>>() }),
                );
            }
            let id = self.shared.len() as i64 + 1;
            let mut chart = b.clone();
            (chart["id"], chart["owner"]) = (json!(id), json!({ "id": 7, "name": "Sam Example" }));
            self.shared
                .push(json!({ "chart": chart, "version": 1, "copying": false, "drawings": [] }));
            return (200, json!({ "chart": chart, "version": 1 }));
        };
        let Some(at) = self
            .shared
            .iter()
            .position(|c| c["chart"]["id"].to_string() == *id)
        else {
            return missing;
        };
        let c = &mut self.shared[at];
        // Every change but the end of a copy says which version it was made from.
        if method != "GET"
            && !(method == "DELETE" && parts.get(1) == Some(&"copy"))
            && expected != c["version"].as_i64()
        {
            return (409, json!({ "error": "the chart changed" }));
        }
        let mine = c["chart"]["owner"]["id"] == 7;
        match (method, &parts[1..]) {
            ("GET", []) => return (200, c.clone()),
            ("PUT" | "DELETE", ["copy"]) => {
                c["copying"] = json!(method == "PUT");
                return (200, json!({}));
            }
            _ if !mine => return (403, json!({ "error": "that chart is not yours" })),
            ("DELETE", []) => {
                self.shared.remove(at);
                return (200, json!({}));
            }
            ("PATCH", []) => {
                for (k, v) in b.as_object().into_iter().flatten() {
                    c["chart"][k] = v.clone();
                }
            }
            (_, ["drawings", d]) => {
                let list = c["drawings"].as_array_mut().expect("a list");
                let place = list.iter().position(|x| x["id"] == *d);
                let mut new = b.clone();
                new["id"] = json!(d);
                match (method, place) {
                    ("PUT", Some(i)) => list[i] = new,
                    ("PUT", None) => list.push(new),
                    (_, Some(i)) => drop(list.remove(i)),
                    _ => return missing,
                }
            }
            _ => return missing,
        }
        c["version"] = json!(c["version"].as_i64().unwrap_or(0) + 1);
        (200, c.clone())
    }

    fn answer(&mut self, method: &str, target: &str, b: &Value) -> (u16, Value) {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let q = |k: &str| {
            query
                .split('&')
                .find_map(|p| p.strip_prefix(k)?.strip_prefix('='))
                .unwrap_or_default()
                .to_string()
        };
        let tokens = json!({
            "access_token": "practice-access", "access_expires_in": 900, "refresh_token": "practice-refresh", "refresh_expires_in": 86_400,
            "user": { "id": 7, "tenant_id": "talyon", "email": "sam@example.com", "name": "Sam Example" },
        });
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        match (method, parts.as_slice()) {
            ("POST", ["v1", "auth", "login"]) if b["password"] != "practice-pass" => {
                (401, json!({ "error": "wrong email or password" }))
            }
            ("POST", ["v1", "auth", "login"]) if self.wants_code => (
                200,
                json!({ "mfa_required": true, "mfa_token": "m", "methods": ["totp", "email"] }),
            ),
            ("POST", ["v1", "auth", "mfa"]) if b["code"] != "123456" => {
                (401, json!({ "error": "that code is not right" }))
            }
            ("POST", ["v1", "auth", "login" | "mfa" | "register" | "refresh"]) => (200, tokens),
            ("POST", ["v1", "auth", ..]) => (200, json!({})),
            ("GET", ["v1", "me"]) => (
                200,
                json!({ "user": { "id": 7, "name": "Sam Example", "email": "sam@example.com" }, "tenant": { "switches": { "journal": true, "live_calls": true, "hubs_and_events": true, "trader_profiles": true } } }),
            ),
            ("GET", ["v1", "me", "capabilities"]) => (
                200,
                json!({ "capabilities": if self.staff { POWERS.to_vec() } else { vec![] }, "owner": self.staff, "acts_on_other_brands": self.staff, "tenant": brand("talyon", "Talyon", true) }),
            ),
            ("GET", ["v1", "accounts"]) => (200, json!({ "accounts": [] })),
            ("POST", ["v1", "accounts"]) => (
                200,
                json!({ "account": { "id": 3, "login": b["login"], "server": b["server"], "mode": b["mode"] } }),
            ),
            ("GET", ["v1", "accounts", "3", "native-profile"]) => (
                200,
                json!({ "address": "127.0.0.1:9", "profile": { "client_build": 6182, "server_build": 5000, "environment": "practice", "account": { "login": 1, "server": "Sim-Demo", "mode": "demo" } } }),
            ),
            ("GET", ["v1", "mt5", "servers"]) => (
                200,
                json!({ "servers": [{ "name": "Sim-Demo", "company": "Practice broker", "mode": "demo", "addresses": ["127.0.0.1:9"] }], "suggested": [{ "name": "Practice broker", "query": "Sim" }] }),
            ),
            ("GET", ["v1", "me", "chart-workspace"]) => (
                200,
                json!({ "workspace": { "version": self.charts.0, "workspace": self.charts.1 } }),
            ),
            ("PUT", ["v1", "me", "chart-workspace"]) if b["base_version"] != self.charts.0 => {
                (409, json!({ "error": "chart workspace version conflict" }))
            }
            ("PUT", ["v1", "me", "chart-workspace"]) => {
                self.charts = (self.charts.0 + 1, b["workspace"].clone());
                (
                    200,
                    json!({ "workspace": { "version": self.charts.0, "workspace": self.charts.1 } }),
                )
            }
            (_, ["v1", "charts", ..]) => {
                self.shared(method, &parts[2..], q("expected_version").parse().ok(), b)
            }
            ("GET", ["v1", "providers"]) => (
                200,
                json!({ "providers": [{ "id": 4, "name": "Alex Practice", "charts": 1, "following": self.follows.contains(&4) }] }),
            ),
            ("PUT" | "DELETE", ["v1", "follows", who]) => {
                let who: i64 = who.parse().unwrap_or(0);
                self.follows.retain(|f| *f != who);
                if method == "PUT" {
                    self.follows.push(who);
                }
                (200, json!({}))
            }
            ("POST", ["v1", "ai", "decide"]) => (
                200,
                json!({ "decision": decision(b["symbol"].as_str().unwrap_or("GER40"), "BUY", true) }),
            ),
            ("POST", ["v1", "ai", "ask"]) => (
                200,
                json!({ "answer": {
                "question": b["question"], "intent": "trade", "symbol": b["symbol"], "answer": "A made-up answer: the last hour closed above the range, so a small buy fits.",
                "bullets": ["The stop goes under the last low", "Wait if the spread widens"], "decision": decision(b["symbol"].as_str().unwrap_or("GER40"), "BUY", true), "discipline_tip": "Two losses in a row is a good time to stop.",
            } }),
            ),
            ("GET", ["v1", "me", "account-leases"]) => (200, json!({ "leases": [] })),
            ("GET", ["v1", "me", "alerts"]) => (200, json!({ "alerts": self.alerts })),
            ("POST", ["v1", "me", "alerts"]) => {
                let mut a = b.clone();
                a["id"] = json!(format!("a{}", self.id()));
                a["status"] = json!("watching");
                a["fired_count"] = json!(0);
                self.alerts.push(a.clone());
                (200, json!({ "alert": a }))
            }
            ("PUT", ["v1", "me", "alerts", id]) => {
                match self.alerts.iter_mut().find(|a| a["id"] == *id) {
                    Some(a) => {
                        let mut new = b.clone();
                        new["id"] = json!(id);
                        new["status"] = json!(if b["paused"] == true {
                            "paused"
                        } else {
                            "watching"
                        });
                        *a = new;
                        (200, json!({}))
                    }
                    None => (404, json!({ "error": "not found" })),
                }
            }
            ("DELETE", ["v1", "me", "alerts", id]) => {
                self.alerts.retain(|a| a["id"] != *id);
                (200, json!({}))
            }
            ("GET", ["v1", "public", "market", "quotes"]) => (200, json!({ "quotes": quotes() })),
            ("GET", ["v1", "public", "market", "bars"] | ["v1", "market", "bars"]) => (
                200,
                bars(
                    &q("symbol"),
                    &q("tf"),
                    q("count").parse().unwrap_or(300),
                    q("before").parse().ok(),
                ),
            ),
            ("GET", ["v1", "paper", "accounts"]) => (200, self.show()),
            ("POST", ["v1", "paper", "accounts"]) => {
                let id = self.id();
                let balance = b["starting_balance"].as_f64().unwrap_or(10_000.0);
                let mut a = b.clone();
                for (k, v) in [
                    ("id", json!(id)),
                    ("status", json!("active")),
                    ("balance", json!(balance)),
                    ("equity", json!(balance)),
                    ("trades_since_ms", json!(0)),
                    ("positions", json!([])),
                    ("orders", json!([])),
                    ("recent_trades", json!([])),
                ] {
                    a[k] = v;
                }
                self.accounts.push(a);
                (200, self.show())
            }
            (_, ["v1", "paper", "accounts", id, rest @ ..]) => {
                let id: i64 = id.parse().unwrap_or(0);
                let Some(i) = self.accounts.iter().position(|a| a["id"] == id) else {
                    return (404, json!({ "error": "not found" }));
                };
                match (method, rest) {
                    ("GET", ["config"]) => {
                        let (version, settings, rules) = self
                            .configs
                            .get(&id)
                            .cloned()
                            .unwrap_or((0, json!({}), json!([])));
                        (
                            200,
                            json!({ "config": { "version": version, "settings": settings, "rulebook": rules } }),
                        )
                    }
                    ("PUT", ["config"]) => {
                        let version = self.configs.get(&id).map_or(0, |c| c.0);
                        if b["base_version"] != version {
                            return (409, json!({ "error": "changed elsewhere" }));
                        }
                        self.configs.insert(
                            id,
                            (version + 1, b["settings"].clone(), b["rulebook"].clone()),
                        );
                        (200, json!({ "config": { "version": version + 1 } }))
                    }
                    ("POST", ["orders"]) => {
                        self.order(i, b);
                        (200, self.show())
                    }
                    ("PATCH", [kind @ ("positions" | "orders"), row]) => {
                        let row: i64 = row.parse().unwrap_or(0);
                        if let Some(t) = self.accounts[i][*kind]
                            .as_array_mut()
                            .and_then(|l| l.iter_mut().find(|t| t["id"] == row))
                        {
                            for (k, v) in b.as_object().into_iter().flatten() {
                                t[k] = v.clone();
                            }
                        }
                        (200, self.show())
                    }
                    ("DELETE", ["orders", row]) => {
                        let row: i64 = row.parse().unwrap_or(0);
                        if let Some(l) = self.accounts[i]["orders"].as_array_mut() {
                            l.retain(|t| t["id"] != row);
                        }
                        (200, self.show())
                    }
                    ("POST", ["positions", row, "close"]) => match self.close(
                        i,
                        row.parse().unwrap_or(0),
                        b["close_pct"].as_f64().unwrap_or(100.0),
                    ) {
                        Ok(()) => (200, self.show()),
                        Err(e) => e,
                    },
                    ("POST", ["reset"]) => {
                        let start = self.accounts[i]["starting_balance"].clone();
                        for (k, v) in [
                            ("balance", start.clone()),
                            ("equity", start),
                            ("positions", json!([])),
                            ("orders", json!([])),
                            ("recent_trades", json!([])),
                        ] {
                            self.accounts[i][k] = v;
                        }
                        (200, self.show())
                    }
                    ("PATCH", []) => {
                        for (k, v) in b.as_object().into_iter().flatten() {
                            self.accounts[i][k] = v.clone();
                        }
                        (200, self.show())
                    }
                    ("DELETE", []) => {
                        self.accounts.remove(i);
                        (200, self.show())
                    }
                    _ => (404, json!({ "error": "not found" })),
                }
            }
            ("GET", _) => sample(path, &q("past"))
                .map_or((404, json!({ "error": "not found" })), |v| (200, v)),
            // A change by staff is only written down, for a test to look at.
            (_, ["v1", "admin" | "platform", ..]) if self.staff => (
                200,
                json!({ "temporary_password": if path.ends_with("/users") { "one-time-practice" } else { "" }, "version": "8", "ok": true }),
            ),
            _ => (404, json!({ "error": "not found" })),
        }
    }
}

/// What a pretend AI makes of a market.
fn decision(symbol: &str, action: &str, may: bool) -> Value {
    let (bid, ask) = price(symbol, now() as f64 / 1000.0);
    let (up, r) = (if action == "SELL" { -1.0 } else { 1.0 }, bid * 0.002);
    json!({
        "symbol": symbol, "mode": "auto", "action": action, "p_buy": 0.61, "p_sell": 0.17, "p_flat": 0.22, "matched_rule": "Close above the last hour’s high in the London morning",
        "entry": ask, "stop_loss": ask - up * r, "take_profit": ask + up * r * 2.0, "rr": 2.0,
        "exit_plan": { "sl": ask - up * r, "sl_reason": "Under the last low.", "tp1": ask + up * r, "tp1_rr": 1.0, "tp1_reason": "At the middle of the range.", "tp2": ask + up * r * 2.0, "tp2_rr": 2.0, "tp2_reason": "At yesterday’s high.", "breakeven_trigger": "Once the first target is reached.", "trailing_rule": "Under each new low." },
        "top_drivers": [{ "feature": "Trend over an hour", "value": 0.42, "contribution": 0.2, "note": "Rising since the open." }, { "feature": "Spread", "value": -0.05, "contribution": -0.01, "note": "Normal for the time of day." }],
        "discipline": { "allow_execution": may, "score": if may { 92 } else { 55 }, "blocks": if may { json!([]) } else { json!(["The spread is wider than your limit"]) } },
        "explanation": if action == "WAIT" { "Nothing clear on any timeframe." } else { "Made up for practice: the hour and the quarter hour agree." },
    })
}

const POWERS: [&str; 19] = [
    "users.view",
    "users.manage",
    "users.promote",
    "roles.manage",
    "accounts.view",
    "channels.grant",
    "channels.label",
    "channels.trailing",
    "channels.manage",
    "channels.offer",
    "profiles.manage",
    "live.manage",
    "events.manage",
    "traders.manage",
    "branding.manage",
    "audit.view",
    "audit.view_all",
    "tenants.manage",
    "sessions.revoke",
];

fn brand(id: &str, name: &str, platform: bool) -> Value {
    json!({ "id": id, "name": name, "platform": platform, "status": "active", "accent": "#d9a441", "registration": "open", "switches": { "journal": true, "live_calls": true, "hubs_and_events": true, "trader_profiles": true } })
}

/// Pretend answers for what is only read.
fn sample(path: &str, past: &str) -> Option<Value> {
    let hour = 3_600_000;
    let person = json!({ "id": 7, "name": "Sam Example", "email": "sam@example.com", "member_status": "active", "entitled": true, "status": "active", "role": "customer", "role_name": "Customer", "accounts": [{ "login": 12_345 }] });
    let trader = json!({ "id": 4, "name": "Alex Practice", "headline": "Gold, one hour candles", "specialities": ["Gold", "Risk"], "followers": 12, "following": false, "bio": "A made-up trader.", "learning_notes": "Start with risk.", "path": [{ "kind": "course", "title": "Risk first", "note": "Read this before anything else.", "course_id": "t1" }] });
    let event = json!({ "id": 5, "title": "Practice meet-up", "description": "Bring your journal.", "kind": "in_person", "location": "Room 2", "hub": { "id": 1, "name": "London" }, "starts_ms": now() + 30 * hour, "ends_ms": now() + 32 * hour, "status": "scheduled", "capacity": 20, "going": 18, "waiting": 0, "spots_left": 2, "booking_open": true, "members_only": true });
    let live = json!({ "id": 6, "title": "Weekly outlook", "description": "What to watch.", "educator": { "id": 4, "name": "Alex Practice" }, "starts_ms": now() + 5 * hour, "duration_min": 60, "status": "scheduled", "entitled": true, "join_url": "https://example.com/join", "members_only": true });
    let coming = |v: &Value| {
        if past == "true" {
            json!([])
        } else {
            json!([v])
        }
    };
    let lesson = |id: &str, title: &str| json!({ "id": id, "title": title, "summary": "A short lesson.", "body": "Decide what you can lose before you decide what you can win.\n\nThen work out the size.", "body_md": "Decide what you can lose.", "minutes": 5, "key_takeaways": ["Size comes last"] });
    let track = json!({ "id": "t1", "number": 1, "title": "Risk first", "subtitle": "What to lose, before what to win", "estimated_minutes": 10, "free": true, "quiz_id": "q1", "quiz_pass_pct": 80, "drill_id": "", "lessons": [lesson("l1", "What a trade can cost"), lesson("l2", "Working out the size")], "quiz_questions": [{ "prompt": "What comes first?", "options": ["The loss you accept", "The target"] }] });
    let training = json!({ "state": { "readiness_score": 25, "streak_days": 2, "completed_lessons": ["l1"], "risk_status": "cleared", "certificates": [], "quiz_scores": {} }, "tracks": [track], "uk_support": [] });
    let mut own = track.clone();
    (own["custom"], own["id"]) = (json!(true), json!("custom:house-rules"));
    let brands = json!({ "tenants": [{ "tenant": brand("talyon", "Talyon", true), "channels": [] }, { "tenant": brand("goldco", "Gold Co", false), "channels": [{ "name": "Pulse" }] }] });
    let call = json!({ "id": 21, "channel_id": 1, "channel": "Pulse", "kind": "call", "at_ms": now() - hour, "text": "Buy gold 4000, stop 3990, targets 4020 and 4030", "call": { "symbol": "XAUUSD", "side": "buy", "entries": [4000], "stop": 3990, "targets": [4020, 4030] } });
    let entry = json!({ "id": 8, "source": "trade", "account": 12_345, "ticket": 991, "symbol": "XAUUSD", "side": "buy", "lots": 0.1, "open_price": 3990.0, "close_price": 4006.0, "stop_loss": null, "take_profit": null, "opened_ms": now() - 9 * hour, "closed_ms": now() - 7 * hour, "profit": 160.0, "setup": "Breakout", "result": "win", "r": null, "mindset_before": 4, "mindset_after": 4, "emotions": ["calm"], "notes": "Waited for the close.", "tags": ["london"], "images": [] });
    Some(match path {
        "/v1/training/me" | "/v1/public/training/catalogue" => training,
        "/v1/training/coach" => {
            json!({ "trades_analysed": 14, "recommendations": [{ "title": "Losses run past the stop", "detail": "Three of your last ten did.", "severity": "high", "track_id": "t1" }] })
        }
        "/v1/me/journal/accounts" => {
            json!({ "accounts": [{ "account": 12_345, "starting_balance": 10_000, "currency": "GBP" }] })
        }
        "/v1/me/journal/shares" => json!({ "shares": [], "mentors": [] }),
        "/v1/me/journal/summary" => json!({ "summary": {
            "trades": 5, "open": 1, "wins": 3, "losses": 2, "breakeven": 0, "win_rate": 0.6, "net": 184.5, "profit_factor": 2.1, "average_win": 117.4, "average_loss": -83.8, "average_r": 0.42,
            "r_trades": 4, "best": 160.0, "worst": -95.0, "balance": 10_184.5, "starting_balance": 10_000.0, "currencies": ["GBP"],
            "equity": [{ "balance": 10_092.0 }, { "balance": 9_997.0 }, { "balance": 10_097.2 }, { "balance": 10_024.5 }, { "balance": 10_184.5 }],
            "by_setup": [{ "setup": "Breakout", "trades": 3, "win_rate": 0.67, "net": 157.2 }, { "setup": "", "trades": 2, "win_rate": 0.5, "net": 27.3 }],
            "by_tag": [{ "tag": "london", "trades": 4, "win_rate": 0.75, "net": 256.8 }], "by_day": [{ "day": "2026-12-22", "trades": 5, "win_rate": 0.6, "net": 184.5 }],
        } }),
        "/v1/me/journal" => json!({ "entries": [entry], "next": null }),
        "/v1/me/journal/8" => json!({ "entry": entry }),
        "/v1/channels/records" => {
            json!({ "records": [{ "channel_id": 1, "calls": 14, "won": 8, "lost": 6, "win_rate": 0.57 }], "days": 30 })
        }
        "/v1/me/stats-consent" => json!({ "share_anonymized_stats": true }),
        "/v1/me/access-tokens" => json!({ "tokens": [] }),
        "/v1/me/security" => {
            json!({ "totp": false, "email_codes": false, "email_ready": true, "recovery_left": 0 })
        }
        "/v1/me/live-alerts" => json!({ "on": true }),
        "/v1/live-calls" | "/v1/admin/live-calls" => json!({ "sessions": coming(&live) }),
        "/v1/live-calls/next" => json!({ "session": live }),
        "/v1/events" | "/v1/admin/events" => json!({ "events": coming(&event) }),
        "/v1/events/next" => json!({ "event": event }),
        "/v1/me/rsvps" => json!({ "events": [] }),
        "/v1/hubs" | "/v1/admin/hubs" => {
            json!({ "hubs": [{ "id": 1, "name": "London", "city": "London", "address": "1 Example Street", "upcoming": 1 }] })
        }
        "/v1/me/calendar-feed" => json!({ "active": false, "path": "" }),
        "/v1/traders" | "/v1/admin/traders" => json!({ "traders": [trader] }),
        "/v1/traders/4" => json!({ "trader": trader, "path": trader["path"] }),
        "/v1/ai/models" => json!({
            "supported_symbols": ["GER40", "XAUUSD", "US100"],
            "models": [{ "symbol": "GER40", "horizon": "1 hour", "params": 48_210, "tested": "made +0.12R a trade over 400 practice trades" }],
            "rules": [{ "symbol": "XAUUSD", "side": "sell", "horizon_tag": "15 minutes", "rule_text": "A close back under yesterday’s high.", "tested": "made +0.08R a trade over 220 practice trades" }],
            "teachings": [{ "symbol": "GER40", "side": "long", "horizon": "1 hour", "plain_english": "Buy the first close above the morning range.", "tested": "made +0.10R a trade over 300 practice trades", "pine_script": "//@version=5", "rust_code": "fn signal() {}" }],
        }),
        "/v1/ai/record" => {
            let call = |symbol: &str, side: &str, state: &str, r: Option<f64>| json!({ "symbol": symbol, "mode": "auto", "side": side, "made_by": "rule", "entry": 20_000.0, "stop": 19_980.0, "target": 20_040.0, "state": state, "opened_ms": now() - 3_600_000, "r": r });
            let total = json!({ "calls": 4, "open": 1, "finished": 3, "won": 1, "lost": 2, "win_rate": 0.33, "net_r": -0.3, "average_r": -0.1, "profit_factor": 0.86, "max_drawdown_r": 2.2, "worst_losing_run": 2, "enough": false, "verdict": "Too few to judge: 3 of the 50 finished calls it takes." });
            let mut group = total.clone();
            group["symbol"] = json!("GER40");
            group["made_by"] = json!("rule");
            json!({ "total": total, "groups": [group], "open": [call("GER40", "buy", "open", None)], "finished": [call("GER40", "buy", "stop", Some(-1.1)), call("GER40", "sell", "target", Some(1.9)), call("GER40", "buy", "stop", Some(-1.1))], "enough_calls": 50, "sweep_minutes": 15, "swept_markets": ["GER40", "XAUUSD"] })
        }
        "/v1/ai/scan" => {
            json!({ "decisions": [decision("XAUUSD", "WAIT", false), decision("GER40", "BUY", true), decision("US100", "SELL", false)] })
        }
        "/v1/market/calendar" => {
            json!({ "events": [{ "name": "Consumer prices", "currency": "USD", "importance": "high", "timestamp": now() / 1000 + 7200, "forecast": "2.4%", "previous": "2.6%" }] })
        }
        "/v1/signals" => json!({ "events": [call] }),
        "/v1/channels" => {
            json!({ "channels": [{ "id": 1, "name": "Pulse", "setup": { "max_layers": 2 } }] })
        }
        "/v1/scripts" | "/v1/scripts/examples" | "/v1/scripts/marketplace" => {
            json!({ "scripts": [] })
        }
        "/v1/admin/members" => json!({ "members": [person] }),
        "/v1/admin/users" => json!({ "users": [person] }),
        "/v1/admin/roles" => {
            json!({ "roles": [{ "key": "customer", "name": "Customer", "builtin": true, "users": 40, "capabilities": [], "editable_by_you": true }, { "key": "support", "name": "Support", "users": 2, "capabilities": ["users.view", "sessions.revoke", "app.test_builds"], "editable_by_you": true }] })
        }
        "/v1/admin/accounts" => {
            json!({ "accounts": [{ "login": 12_345, "server": "Sim-Demo", "mode": "demo", "user_id": 7 }] })
        }
        "/v1/admin/channels" => {
            json!({ "channels": [{ "channel_id": 1, "name": "Pulse", "label": "", "live": true, "default_symbol": "XAUUSD", "trailing_allowed": true }] })
        }
        "/v1/admin/users/7/grants" => json!({ "grants": [], "entitled_channels": [1] }),
        "/v1/admin/native-profiles" => {
            json!({ "profiles": [{ "server": "Sim-Demo", "broker": "Practice broker", "updated_ms": now() }] })
        }
        "/v1/admin/events/5/rsvps" => {
            json!({ "attendees": [{ "user_id": 7, "name": "Sam Example", "state": "booked", "attended": false }] })
        }
        "/v1/admin/training/risk-reviews" => {
            json!({ "cleared_learners": 30, "hold_learners": 1, "holds": [{ "user_id": 9, "name": "Jo Example", "reasons": ["Borrowed money"] }] })
        }
        "/v1/admin/training/courses" => json!({ "tracks": [own] }),
        "/v1/admin/telegram" => {
            json!({ "username": "practice_bot", "version": "7", "groups": [{ "chat_id": "-1001", "title": "Members", "invite_link": "https://t.me/+practice" }] })
        }
        "/v1/admin/audit" | "/v1/platform/audit" => {
            json!({ "audit": [{ "id": 3, "action": "role.create", "target": "support", "at_ms": now(), "actor": 7, "tenant_id": "talyon" }] })
        }
        "/v1/admin/telemetry/status" => {
            json!({ "enabled": true, "sent_spans": 12_000, "failed_batches": 0 })
        }
        "/v1/platform/tenants" => brands,
        "/v1/platform/tenants/goldco/domains" => {
            json!({ "cname_target": "apps.example.com", "domains": [{ "host": "app.goldco.com", "verified_ms": 0 }] })
        }
        "/v1/platform/channels" => {
            json!({ "channels": [{ "id": 1, "name": "General — Gold", "enabled": true, "default_symbol": "XAUUSD" }, { "id": 2, "name": "Asia", "topic_id": 7, "parent_id": 1, "enabled": false }] })
        }
        "/v1/platform/partners" => {
            json!({ "applications": [{ "id": 1, "brand": "Gold Co", "email": "owner@example.com", "status": "waiting", "created_ms": now(), "billing": "monthly", "terms": { "annual_months": 10, "plan": { "name": "Starter", "monthly": 25_000, "setup": 0, "members": 500, "extra_member": 50 } } }] })
        }
        "/v1/platform/affiliates" => {
            json!({ "partners": [{ "id": 1, "name": "Pat Example", "code": "PAT", "status": "approved", "owed": 1250, "earned": 5000 }], "payments": [] })
        }
        "/v1/platform/status" => {
            json!({ "services": [{ "service": "desk", "up": true, "seen_ms": now(), "detail": "Running." }, { "service": "watcher", "up": false, "seen_ms": now() - hour, "down_since_ms": now() - hour, "detail": "No answer." }] })
        }
        "/v1/platform/speed" => {
            json!({ "summaries": [{ "kind": "order_send", "who": "members", "count": 40, "p50_ms": 120, "p95_ms": 480, "max_ms": 900 }] })
        }
        "/v1/platform/diagnostics" => {
            json!({ "summary": { "mt5_login_errors": 1 }, "accounts": [{ "user_id": 7, "tenant_id": "talyon", "login_masked": "••345", "server": "Sim-Demo", "lease_live": true, "diagnosis": "Working." }], "incidents": [{ "category": "timeout", "user_id": 7, "tenant_id": "talyon", "at_ms": now() - hour, "message": "No answer in 20 s." }] })
        }
        "/v1/platform/performance" => {
            json!({ "summary": { "trades": 120, "total_lots": 14.2, "win_rate_pct": 51.3, "profit_factor": 1.12, "total_won_usd": 5000, "total_lost_usd": 4460, "net_pnl_usd": 540 }, "privacy": { "contributing_traders": 9, "opted_in_users": 11, "opted_out_users": 3 }, "by_symbol": [{ "symbol": "XAUUSD", "trades": 80, "win_rate_pct": 52, "net_pnl_usd": 400, "total_lots": 9 }] })
        }
        _ => return None,
    })
}

fn serve(mut s: TcpStream, world: &Mutex<World>) -> std::io::Result<()> {
    let mut r = BufReader::new(s.try_clone()?);
    loop {
        let mut first = String::new();
        if r.read_line(&mut first)? == 0 {
            return Ok(());
        }
        let mut words = first.split_whitespace();
        let (method, target) = (
            words.next().unwrap_or_default().to_string(),
            words.next().unwrap_or_default().to_string(),
        );
        let mut length = 0;
        loop {
            let mut line = String::new();
            r.read_line(&mut line)?;
            if line.trim().is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0; length];
        r.read_exact(&mut body)?;
        if target == "/v1/public/market/ticks" {
            s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )?;
            s.write_all(
                format!(
                    "event: snapshot\ndata: {}\n\n",
                    json!({ "quotes": quotes() })
                )
                .as_bytes(),
            )?;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                for q in quotes() {
                    s.write_all(format!("event: tick\ndata: {q}\n\n").as_bytes())?;
                }
            }
        }
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let (code, answer) = {
            let mut w = world.lock().unwrap_or_else(|e| e.into_inner());
            w.asked.push((format!("{method} {target}"), body.clone()));
            let a = w.answer(&method, &target, &body);
            if method == "POST" && target.ends_with("/orders") && std::mem::take(&mut w.lose_answer)
            {
                return Ok(());
            }
            a
        };
        let answer = answer.to_string();
        s.write_all(format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).as_bytes())?;
    }
}

/// Starts it on this computer only. Port 0 takes any free one.
pub fn start(port: u16) -> Hub {
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("a free port");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    let world = Arc::new(Mutex::new(World::default()));
    let w = world.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let w = w.clone();
            std::thread::spawn(move || serve(s, &w));
        }
    });
    Hub { base, world }
}
