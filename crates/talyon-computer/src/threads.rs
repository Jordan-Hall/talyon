//! The conversations, kept on this computer, and what other devices may ask of them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tokio::sync::watch;

use crate::claude::{self, Step};
use crate::{config, providers};

const MAX_TEXT: usize = 16_000;
const MAX_CONTEXT: usize = 100_000;
const MAX_RUNNING: usize = 2;
const MAX_THREADS: usize = 200;
/// What fits in one answer through the hub, with room for its wrapping.
const MAX_REPLY: usize = 200_000;
const MAX_HISTORY: usize = 60_000;
const MAX_EVENTS: usize = 2_000;
const TURN: Duration = Duration::from_secs(600);
const MAX_WAIT: u64 = 20;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Default)]
struct Thread {
    title: String,
    provider: String,
    model: Option<String>,
    effort: Option<String>,
    updated_ms: u64,
    events: Vec<Value>,
    seq: u64,
    live: String,
}

impl Thread {
    fn push(&mut self, kind: &str, mut v: Value) {
        self.seq += 1;
        v["seq"] = json!(self.seq);
        v["kind"] = json!(kind);
        v["at_ms"] = json!(now_ms());
        self.events.push(v);
        if self.events.len() > MAX_EVENTS {
            self.events.drain(..self.events.len() - MAX_EVENTS);
        }
        self.updated_ms = now_ms();
    }

    fn stored(&self) -> Value {
        let provider = if self.provider.is_empty() {
            "claude"
        } else {
            self.provider.as_str()
        };
        json!({"title": self.title, "provider": provider, "model": self.model, "effort": self.effort, "updated_ms": self.updated_ms, "seq": self.seq, "events": self.events})
    }

    fn after(&self, seq: u64) -> Vec<Value> {
        let mut size = 0;
        let mut out: Vec<Value> = self
            .events
            .iter()
            .rev()
            .take_while(|e| e["seq"].as_u64().unwrap_or(0) > seq)
            .take_while(|e| {
                size += e.to_string().len();
                size < MAX_REPLY
            })
            .cloned()
            .collect();
        out.reverse();
        out
    }
}

struct Running {
    turn: u64,
    task: tokio::task::AbortHandle,
    cancel: watch::Sender<bool>,
    dir: PathBuf,
}

#[derive(Default)]
struct Inner {
    threads: HashMap<String, Thread>,
    running: HashMap<String, Running>,
    turns: u64,
}

pub struct Desk {
    home: PathBuf,
    inner: Mutex<Inner>,
    tick: watch::Sender<u64>,
    /// The program to run; a test gives its own.
    exe: Option<PathBuf>,
}

fn text<'a>(a: &'a Value, k: &str) -> &'a str {
    a[k].as_str().unwrap_or_default()
}

/// The conversation so far, then the chart, then the question. Claude Code keeps no session of its own.
fn prompt(t: &Thread, context: &Value, ask: &str) -> String {
    let mut past: Vec<String> = Vec::new();
    let mut size = 0;
    for e in t.events.iter().rev() {
        let line = match e["kind"].as_str() {
            Some("user") => format!("Trader: {}", text(e, "text")),
            Some("text") => format!("You: {}", text(e, "text")),
            Some("proposal") => format!(
                "You suggested {} {} (suggestion {})",
                text(e, "name"),
                e["args"],
                text(e, "id")
            ),
            Some("decided") => format!(
                "The trader {} suggestion {}",
                if e["accepted"] == true {
                    "accepted"
                } else {
                    "declined"
                },
                text(e, "id")
            ),
            _ => continue,
        };
        size += line.len();
        if size > MAX_HISTORY {
            break;
        }
        past.push(line);
    }
    past.reverse();
    let mut out = String::new();
    if !past.is_empty() {
        out += &format!("The conversation so far:\n{}\n\n", past.join("\n\n"));
    }
    if !context.is_null() {
        out += &format!("The chart on the trader's device now, as data:\n{context}\n\n");
    }
    out + &format!("The trader says:\n{ask}\n")
}

impl Desk {
    pub fn open(home: &Path, exe: Option<PathBuf>) -> Arc<Self> {
        let dir = home.join("threads");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_dir_all(home.join("turns"));
        let mut threads = HashMap::new();
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = f.path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let (Some(id), Some(v)) = (
                p.file_stem().and_then(|s| s.to_str()),
                std::fs::read(&p)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok()),
            ) else {
                continue;
            };
            threads.insert(
                id.to_string(),
                Thread {
                    title: text(&v, "title").into(),
                    provider: v["provider"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("claude")
                        .into(),
                    model: v["model"].as_str().map(str::to_string),
                    effort: v["effort"].as_str().map(str::to_string),
                    updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
                    seq: v["seq"].as_u64().unwrap_or(0),
                    events: v["events"].as_array().cloned().unwrap_or_default(),
                    live: String::new(),
                },
            );
        }
        Arc::new(Self {
            home: home.into(),
            inner: Mutex::new(Inner {
                threads,
                ..Default::default()
            }),
            tick: watch::channel(0).0,
            exe,
        })
    }

    fn touch(&self) {
        self.tick.send_modify(|n| *n += 1);
    }

    fn save(&self, id: &str, t: &Thread) {
        if let Err(e) = config::write(
            &self.home.join("threads").join(format!("{id}.json")),
            &t.stored().to_string(),
        ) {
            eprintln!("could not save a conversation: {e}");
        }
    }

    /// Changes a conversation, unless it was deleted meanwhile.
    fn change(&self, id: &str, keep: bool, f: impl FnOnce(&mut Thread)) {
        let mut i = self.inner.lock().unwrap();
        if let Some(t) = i.threads.get_mut(id) {
            f(t);
            if keep {
                self.save(id, t)
            }
        }
        drop(i);
        self.touch();
    }

    pub async fn answer(self: &Arc<Self>, op: &str, a: &Value) -> Result<Value, String> {
        const GONE: &str = "that conversation is not on this computer";
        let id = text(a, "thread").to_string();
        match op {
            "status" => Ok(
                json!({"version": env!("CARGO_PKG_VERSION"), "tools": providers::all_tools().await}),
            ),
            "threads" => {
                let i = self.inner.lock().unwrap();
                let mut l: Vec<(u64, Value)> = i.threads.iter().map(|(id, t)| (t.updated_ms, json!({
                    "id": id, "title": t.title, "provider": if t.provider.is_empty() { "claude" } else { t.provider.as_str() }, "model": t.model, "effort": t.effort, "updated_ms": t.updated_ms, "running": i.running.contains_key(id)}))).collect();
                l.sort_by_key(|x| std::cmp::Reverse(x.0));
                Ok(json!({"threads": l.into_iter().map(|x| x.1).collect::<Vec<_>>()}))
            }
            "new" => {
                let (provider, model) = providers::validate_provider_model(
                    a["provider"].as_str(),
                    a["model"].as_str(),
                )?;
                let effort = providers::validate_effort(a["effort"].as_str())?;
                let id = uuid::Uuid::new_v4().to_string();
                let t = Thread {
                    title: "New chat".into(),
                    provider,
                    model,
                    effort,
                    updated_ms: now_ms(),
                    ..Default::default()
                };
                let mut i = self.inner.lock().unwrap();
                if i.threads.len() >= MAX_THREADS {
                    return Err("there are too many conversations; delete some first".into());
                }
                self.save(&id, &t);
                i.threads.insert(id.clone(), t);
                Ok(json!({"id": id}))
            }
            "thread" | "events" => self
                .events(&id, a, op == "events")
                .await
                .ok_or_else(|| GONE.into()),
            "rename" => {
                let title: String = text(a, "title")
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(80)
                    .collect();
                if title.is_empty() {
                    return Err("give it a name".into());
                }
                if !self.inner.lock().unwrap().threads.contains_key(&id) {
                    return Err(GONE.into());
                }
                self.change(&id, true, |t| t.title = title);
                Ok(json!({}))
            }
            "delete" => {
                self.stop(&id, false);
                let mut i = self.inner.lock().unwrap();
                // Only a known id becomes a file name.
                if i.threads.remove(&id).is_none() {
                    return Err(GONE.into());
                }
                std::fs::remove_file(self.home.join("threads").join(format!("{id}.json")))
                    .map_err(|e| e.to_string())?;
                drop(i);
                self.touch();
                Ok(json!({}))
            }
            "decide" => {
                let (of, accepted) = (
                    text(a, "proposal"),
                    a["accepted"].as_bool().ok_or("accepted or not?")?,
                );
                let mut i = self.inner.lock().unwrap();
                let t = i.threads.get_mut(&id).ok_or(GONE)?;
                let has = |kind: &str| {
                    t.events
                        .iter()
                        .any(|e| e["kind"] == kind && text(e, "id") == of)
                };
                if !has("proposal") {
                    return Err("that suggestion is not in this conversation".into());
                }
                // The first device to answer decides, so a suggestion is never carried out twice.
                if has("decided") {
                    return Err(
                        "that suggestion was already answered on one of your devices".into(),
                    );
                }
                t.push("decided", json!({"id": of, "accepted": accepted}));
                self.save(&id, t);
                drop(i);
                self.touch();
                Ok(json!({}))
            }
            "stop" => {
                self.stop(&id, true);
                Ok(json!({}))
            }
            "send" => self.send(&id, a).map(|seq| json!({"seq": seq})),
            _ => Err("this computer does not know how to do that; update it".into()),
        }
    }

    async fn events(&self, id: &str, a: &Value, wait: bool) -> Option<Value> {
        let after = a["after_seq"].as_u64().unwrap_or(0);
        let seen = a["live_len"].as_u64().unwrap_or(0) as usize;
        let until = tokio::time::Instant::now()
            + Duration::from_secs(if wait {
                a["wait"].as_u64().unwrap_or(0).min(MAX_WAIT)
            } else {
                0
            });
        let mut tick = self.tick.subscribe();
        loop {
            {
                let i = self.inner.lock().unwrap();
                let t = i.threads.get(id)?;
                let running = i.running.contains_key(id);
                let news = t.seq > after
                    || t.live.len() != seen
                    || a["running"].as_bool().is_some_and(|r| r != running);
                if news || tokio::time::Instant::now() >= until {
                    return Some(
                        json!({"title": t.title, "model": t.model, "seq": t.seq, "events": t.after(after),
                        "live": t.live, "live_len": t.live.len(), "running": running}),
                    );
                }
            }
            tokio::select! {
                _ = tick.changed() => {}
                _ = tokio::time::sleep_until(until) => {}
            }
        }
    }

    fn stop(&self, id: &str, say: bool) {
        let Some(r) = self.inner.lock().unwrap().running.remove(id) else {
            return;
        };
        let _ = r.cancel.send(true);
        r.task.abort();
        self.gather(id, &r.dir, &mut 0);
        let _ = std::fs::remove_dir_all(&r.dir);
        self.change(id, true, |t| {
            let live = std::mem::take(&mut t.live);
            if !live.trim().is_empty() {
                t.push("text", json!({"text": live}))
            }
            if say {
                t.push("stopped", json!({}))
            }
        });
    }

    /// Takes in suggestions the bridge has written since `done` of them.
    fn gather(&self, id: &str, dir: &Path, done: &mut usize) {
        let Ok(all) = std::fs::read_to_string(dir.join("proposals.jsonl")) else {
            return;
        };
        // The last line may be half written.
        let whole = &all[..all.rfind('\n').map_or(0, |n| n + 1)];
        let known = self
            .inner
            .lock()
            .unwrap()
            .threads
            .get(id)
            .map(|t| {
                t.events
                    .iter()
                    .filter(|e| e["kind"] == "proposal")
                    .filter_map(|e| e["id"].as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for line in whole.lines().skip(*done) {
            *done += 1;
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if known.iter().any(|k| *k == text(&v, "id")) {
                continue;
            }
            self.change(id, true, |t| {
                t.push(
                    "proposal",
                    json!({"id": v["id"], "name": v["name"], "args": v["args"]}),
                )
            });
        }
    }

    fn send(self: &Arc<Self>, id: &str, a: &Value) -> Result<u64, String> {
        let ask = text(a, "text").trim().to_string();
        if ask.is_empty() {
            return Err("write something first".into());
        }
        if ask.len() > MAX_TEXT {
            return Err("that message is too long".into());
        }
        if a["context"].to_string().len() > MAX_CONTEXT {
            return Err("there is too much chart data in that message".into());
        }
        let mut i = self.inner.lock().unwrap();
        if i.running.contains_key(id) {
            return Err("it is still answering".into());
        }
        if i.running.len() >= MAX_RUNNING {
            return Err(
                "this computer is answering two other conversations; wait for one to finish".into(),
            );
        }
        let t = i
            .threads
            .get_mut(id)
            .ok_or("that conversation is not on this computer")?;
        let provider = if t.provider.is_empty() {
            "claude".to_string()
        } else {
            t.provider.clone()
        };
        let exe = if provider == "claude" || self.exe.is_some() {
            Some(
                self.exe
                    .clone()
                    .or_else(claude::find)
                    .ok_or("Claude Code is not installed on this computer")?,
            )
        } else {
            None
        };
        let full = prompt(t, &a["context"], &ask);
        if t.title == "New chat" {
            t.title = ask.lines().next().unwrap_or("").chars().take(60).collect();
        }
        t.live.clear();
        t.push("user", json!({"text": ask}));
        let (seq, model, effort) = (t.seq, t.model.clone(), t.effort.clone());
        self.save(id, t);
        i.turns += 1;
        let turn = i.turns;
        let dir = self
            .home
            .join("turns")
            .join(uuid::Uuid::new_v4().to_string());
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (me, id2, dir2) = (self.clone(), id.to_string(), dir.clone());
        // Held until the running entry is in place.
        let task = tokio::spawn(async move {
            me.turn(
                id2, turn, provider, exe, dir2, model, effort, full, cancel_rx,
            )
            .await
        })
        .abort_handle();
        i.running.insert(
            id.to_string(),
            Running {
                turn,
                task,
                cancel: cancel_tx,
                dir,
            },
        );
        drop(i);
        self.touch();
        Ok(seq)
    }

    async fn turn(
        self: Arc<Self>,
        id: String,
        turn: u64,
        provider: String,
        exe: Option<PathBuf>,
        dir: PathBuf,
        model: Option<String>,
        effort: Option<String>,
        full: String,
        cancel_rx: watch::Receiver<bool>,
    ) {
        let mut done = 0;
        let ran = if let Some(exe) = exe {
            tokio::time::timeout(
                TURN,
                claude::run(&exe, &self.home, &dir, model.as_deref(), &full, |s| {
                    self.gather(&id, &dir, &mut done);
                    match s {
                        Step::Delta(d) => self.change(&id, false, |t| {
                            if t.live.len() < MAX_HISTORY {
                                t.live += &d
                            }
                        }),
                        Step::Text(x) => self.change(&id, true, |t| {
                            t.live.clear();
                            t.push("text", json!({"text": x}))
                        }),
                        Step::Tool(n) => {
                            self.change(&id, true, |t| t.push("tool", json!({"name": n})))
                        }
                        Step::Failed(e) => {
                            self.change(&id, true, |t| t.push("error", json!({"text": e})))
                        }
                        Step::Done => {}
                    }
                }),
            )
            .await
        } else {
            tokio::time::timeout(
                TURN,
                providers::run_harness_provider(
                    &provider,
                    &self.home,
                    &dir,
                    model.as_deref(),
                    effort.as_deref(),
                    &full,
                    cancel_rx,
                    |s| {
                        self.gather(&id, &dir, &mut done);
                        match s {
                            Step::Delta(d) => self.change(&id, false, |t| {
                                if t.live.len() < MAX_HISTORY {
                                    t.live += &d
                                }
                            }),
                            Step::Text(x) => self.change(&id, true, |t| {
                                t.live.clear();
                                t.push("text", json!({"text": x}))
                            }),
                            Step::Tool(n) => {
                                self.change(&id, true, |t| t.push("tool", json!({"name": n})))
                            }
                            Step::Failed(e) => {
                                self.change(&id, true, |t| t.push("error", json!({"text": e})))
                            }
                            Step::Done => {}
                        }
                    },
                ),
            )
            .await
        };
        self.gather(&id, &dir, &mut done);
        let failed = match ran {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(_) => Some("it took too long to answer".to_string()),
        };
        let mut i = self.inner.lock().unwrap();
        // A stop or delete got here first.
        if i.running.get(&id).is_none_or(|r| r.turn != turn) {
            return;
        }
        i.running.remove(&id);
        drop(i);
        let _ = std::fs::remove_dir_all(&dir);
        self.change(&id, true, |t| {
            t.live.clear();
            match failed {
                Some(e) => t.push("error", json!({"text": e})),
                None => t.push("done", json!({})),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        std::env::temp_dir().join(format!("gd-computer-test-{}", uuid::Uuid::new_v4()))
    }

    #[tokio::test]
    async fn conversations_survive_a_restart_and_an_unknown_id_touches_nothing() {
        let h = home();
        let d = Desk::open(&h, None);
        let id = text(
            &d.answer("new", &json!({"model": "opus"})).await.unwrap(),
            "id",
        )
        .to_string();
        d.answer("rename", &json!({"thread": id, "title": "Gold"}))
            .await
            .unwrap();
        let d = Desk::open(&h, None);
        assert_eq!(
            d.answer("threads", &json!({})).await.unwrap()["threads"][0]["title"],
            "Gold"
        );
        for op in ["delete", "rename", "send", "events", "thread"] {
            assert!(
                d.answer(
                    op,
                    &json!({"thread": "../config", "title": "x", "text": "x"})
                )
                .await
                .is_err(),
                "{op}"
            );
        }
        assert!(
            d.answer("new", &json!({"model": "x --tools default"}))
                .await
                .is_err()
                && d.answer("run", &json!({})).await.is_err()
        );
        d.answer("delete", &json!({"thread": id})).await.unwrap();
        assert_eq!(
            Desk::open(&h, None)
                .answer("threads", &json!({}))
                .await
                .unwrap()["threads"],
            json!([])
        );
        std::fs::remove_dir_all(h).unwrap();
    }

    #[tokio::test]
    async fn a_program_that_will_not_start_ends_the_turn_with_a_reason() {
        let h = home();
        let d = Desk::open(&h, Some(h.join("missing")));
        let id = text(&d.answer("new", &json!({})).await.unwrap(), "id").to_string();
        d.answer("send", &json!({"thread": id, "text": "hello"}))
            .await
            .unwrap();
        let mut seq = 1;
        let mut kinds = vec![];
        for _ in 0..20 {
            let v = d
                .answer(
                    "events",
                    &json!({"thread": id, "after_seq": seq, "wait": 2}),
                )
                .await
                .unwrap();
            seq = v["seq"].as_u64().unwrap();
            kinds.extend(
                v["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| text(e, "kind").to_string()),
            );
            if v["running"] == false {
                break;
            }
        }
        assert_eq!(kinds, ["error"]);
        std::fs::remove_dir_all(h).unwrap();
    }

    #[tokio::test]
    async fn a_suggestion_is_answered_once() {
        let h = home();
        let d = Desk::open(&h, None);
        let id = text(&d.answer("new", &json!({})).await.unwrap(), "id").to_string();
        d.change(&id, true, |t| {
            t.push(
                "proposal",
                json!({"id": "p", "name": "propose_alert", "args": {}}),
            )
        });
        let say = |p: &str| json!({"thread": id, "proposal": p, "accepted": true});
        assert!(d.answer("decide", &say("other")).await.is_err());
        d.answer("decide", &say("p")).await.unwrap();
        assert!(d.answer("decide", &say("p")).await.is_err());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_question_comes_last_after_what_was_said() {
        let mut t = Thread::default();
        t.push("user", json!({"text": "one"}));
        t.push("text", json!({"text": "two"}));
        let p = prompt(&t, &json!({"symbol": "XAUUSD"}), "three");
        let at = |s: &str| p.find(s).unwrap();
        assert!(
            at("Trader: one") < at("You: two")
                && at("You: two") < at("XAUUSD")
                && at("XAUUSD") < at("three")
        );
    }
}
