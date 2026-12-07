//! A member's own computers, which run their own AI tools for their other
//! devices. The hub passes questions and answers between the two and keeps
//! neither: what was said stays on the computer.
//!
//! A computer is an access token with the `computer` scope, so listing,
//! expiry, sign-out-everywhere and bans work on it as on any other token.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

pub const SCOPE: &str = "computer";
pub const PAIR_MS: i64 = 10 * 60_000;
pub const MAX_PAIRING: usize = 500;
pub const MAX_BYTES: usize = 256 * 1024;
pub const ASK_WAIT: Duration = Duration::from_secs(30);
/// Questions one computer may have open at once.
const MAX_OPEN: usize = 32;

/// What a device may ask its owner's computer. Nothing else is passed on.
pub const OPS: &[&str] = &[
    "status", "threads", "thread", "new", "send", "events", "stop", "decide", "rename", "delete",
];

pub struct Pairing {
    code: String,
    secret: Vec<u8>,
    pub name: String,
    pub os: String,
    until_ms: i64,
    token: Option<String>,
}

pub enum Poll {
    Waiting,
    Gone,
    Done(String),
}

struct Online {
    conn: u64,
    tx: mpsc::Sender<String>,
    hello: Value,
    open: usize,
}

#[derive(Default)]
struct Inner {
    pairing: Vec<Pairing>,
    online: HashMap<i64, Online>,
    asked: HashMap<u64, (i64, u64, oneshot::Sender<Value>)>,
}

#[derive(Default)]
pub struct Computers {
    inner: Mutex<Inner>,
    next: AtomicU64,
}

/// A code people read off one screen and type on another: no 0/O or 1/I/L.
fn new_code() -> String {
    use rand::Rng;
    const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut rng = rand::rngs::OsRng;
    (0..8)
        .map(|_| LETTERS[rng.gen_range(0..LETTERS.len())] as char)
        .collect()
}

fn clean(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase()
}

impl Computers {
    /// The code to show and the secret the computer polls with.
    pub fn start(&self, name: &str, os: &str, now_ms: i64) -> Option<(String, String)> {
        let mut i = self.inner.lock().unwrap();
        i.pairing.retain(|p| p.until_ms > now_ms);
        if i.pairing.len() >= MAX_PAIRING {
            return None;
        }
        let code = new_code();
        let secret = crate::auth::random_token(32);
        i.pairing.push(Pairing {
            code: code.clone(),
            secret: crate::auth::sha256(secret.as_bytes()),
            name: name.into(),
            os: os.into(),
            until_ms: now_ms + PAIR_MS,
            token: None,
        });
        Some((code, secret))
    }

    pub fn look(&self, code: &str, now_ms: i64) -> Option<(String, String)> {
        let code = clean(code);
        let i = self.inner.lock().unwrap();
        i.pairing
            .iter()
            .find(|p| p.code == code && p.token.is_none() && p.until_ms > now_ms)
            .map(|p| (p.name.clone(), p.os.clone()))
    }

    /// Hands the new token to the waiting computer; false when the code is no longer waiting.
    pub fn approve(&self, code: &str, token: String, now_ms: i64) -> bool {
        let code = clean(code);
        let mut i = self.inner.lock().unwrap();
        match i
            .pairing
            .iter_mut()
            .find(|p| p.code == code && p.token.is_none() && p.until_ms > now_ms)
        {
            Some(p) => {
                p.token = Some(token);
                true
            }
            None => false,
        }
    }

    pub fn poll(&self, secret: &str, now_ms: i64) -> Poll {
        let hash = crate::auth::sha256(secret.as_bytes());
        let mut i = self.inner.lock().unwrap();
        i.pairing.retain(|p| p.until_ms > now_ms);
        let Some(at) = i
            .pairing
            .iter()
            .position(|p| crate::auth::same(&p.secret, &hash))
        else {
            return Poll::Gone;
        };
        if i.pairing[at].token.is_none() {
            return Poll::Waiting;
        }
        Poll::Done(i.pairing.remove(at).token.unwrap_or_default())
    }

    /// A computer came online. A second connection with its token replaces the first.
    pub fn connect(&self, token: i64) -> (u64, mpsc::Receiver<String>) {
        let conn = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::channel(MAX_OPEN);
        let mut i = self.inner.lock().unwrap();
        i.asked.retain(|_, (t, _, _)| *t != token);
        i.online.insert(
            token,
            Online {
                conn,
                tx,
                hello: json!({}),
                open: 0,
            },
        );
        (conn, rx)
    }

    pub fn disconnect(&self, token: i64, conn: u64) {
        let mut i = self.inner.lock().unwrap();
        if i.online.get(&token).is_some_and(|o| o.conn == conn) {
            i.online.remove(&token);
        }
        i.asked.retain(|_, (_, c, _)| *c != conn);
    }

    /// What the computer said of itself, while it is online.
    pub fn hello(&self, token: i64) -> Option<Value> {
        self.inner
            .lock()
            .unwrap()
            .online
            .get(&token)
            .map(|o| o.hello.clone())
    }

    /// Closes a computer's connection at once, when its token is deleted.
    pub fn drop_token(&self, token: i64) {
        let mut i = self.inner.lock().unwrap();
        i.online.remove(&token);
        i.asked.retain(|_, (t, _, _)| *t != token);
    }

    /// A message from the computer: what it is, or the answer to a question it was asked.
    pub fn heard(&self, token: i64, conn: u64, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let mut i = self.inner.lock().unwrap();
        if v["type"] == "hello" {
            if let Some(o) = i.online.get_mut(&token).filter(|o| o.conn == conn) {
                o.hello = json!({"version": v["version"], "tools": v["tools"]});
            }
            return;
        }
        let Some(id) = v["id"].as_u64() else { return };
        // Only the connection that was asked may answer.
        if i.asked
            .get(&id)
            .is_some_and(|(t, c, _)| *t == token && *c == conn)
        {
            if let Some((_, _, tx)) = i.asked.remove(&id) {
                let _ = tx.send(v);
            }
        }
    }

    /// Ask an online computer and wait for its answer. `Err` says why there is none.
    pub async fn ask(&self, token: i64, op: &str, args: &Value) -> Result<Value, &'static str> {
        const OFFLINE: &str = "that computer is not connected";
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        let conn = {
            let mut i = self.inner.lock().unwrap();
            let o = i.online.get_mut(&token).ok_or(OFFLINE)?;
            if o.open >= MAX_OPEN {
                return Err("that computer is busy");
            }
            o.tx.try_send(json!({"id": id, "op": op, "args": args}).to_string())
                .map_err(|_| "that computer is busy")?;
            o.open += 1;
            let conn = o.conn;
            i.asked.insert(id, (token, conn, tx));
            conn
        };
        // Runs when the caller hangs up too.
        struct Done<'a>(&'a Computers, i64, u64, u64);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                let mut i = self.0.inner.lock().unwrap();
                i.asked.remove(&self.3);
                if let Some(o) = i.online.get_mut(&self.1).filter(|o| o.conn == self.2) {
                    o.open = o.open.saturating_sub(1);
                }
            }
        }
        let _done = Done(self, token, conn, id);
        match tokio::time::timeout(ASK_WAIT, rx).await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(_)) => Err(OFFLINE),
            Err(_) => Err("that computer did not answer"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_used_once_and_only_its_computer_collects() {
        let c = Computers::default();
        let (code, secret) = c.start("Desk PC", "windows", 0).unwrap();
        assert!(matches!(c.poll(&secret, 1), Poll::Waiting));
        let typed = format!("{}-{}", &code[..4].to_lowercase(), &code[4..]);
        assert!(c.approve(&typed, "gdt_x".into(), 2));
        assert!(!c.approve(&code, "gdt_y".into(), 3) && c.look(&code, 3).is_none());
        assert!(matches!(c.poll("other", 4), Poll::Gone));
        assert!(matches!(c.poll(&secret, 5), Poll::Done(t) if t == "gdt_x"));
        assert!(matches!(c.poll(&secret, 6), Poll::Gone));
        let (late, secret) = c.start("Desk PC", "windows", 0).unwrap();
        assert!(
            !c.approve(&late, "gdt_z".into(), PAIR_MS)
                && matches!(c.poll(&secret, PAIR_MS), Poll::Gone)
        );
    }

    #[tokio::test]
    async fn only_the_asked_connection_answers_and_losing_it_ends_the_wait() {
        let c = std::sync::Arc::new(Computers::default());
        assert!(c.ask(1, "status", &json!({})).await.is_err());
        let (one, mut rx) = c.connect(1);
        let (two, _other) = c.connect(2);
        let ask = {
            let c = c.clone();
            tokio::spawn(async move { c.ask(1, "status", &json!({})).await })
        };
        let sent: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        let answer = |ok: &str| json!({"id": sent["id"], "ok": ok}).to_string();
        c.heard(2, two, &answer("forged"));
        c.heard(1, one, &answer("mine"));
        assert_eq!(ask.await.unwrap().unwrap()["ok"], "mine");
        let ask = {
            let c = c.clone();
            tokio::spawn(async move { c.ask(1, "status", &json!({})).await })
        };
        rx.recv().await.unwrap();
        c.drop_token(1);
        assert!(ask.await.unwrap().is_err() && c.hello(1).is_none());
    }
}
