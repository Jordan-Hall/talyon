//! Persistent multi-thread AI Agent Harness orchestrator.
//!
//! Manages threads (SQLite-backed), streaming event logs, tool approval gates
//! (`Plan` / `ApprovalRequired` / `Auto`), thread forking, turn cancellation,
//! and secure in-memory/vault BYOK keys.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::adapters::{
    AdapterChunk, PermissionMode, TurnRequest, build_kedge_system_prompt, run_provider_stream,
};
use crate::providers::{ProviderDescriptor, ProviderId, discover_providers};
use crate::tools::{ToolRisk, ToolSpec, builtin_tools, execute_tool, tool_risk};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiThread {
    pub id: String,
    pub title: String,
    pub provider: ProviderId,
    pub model: String,
    pub reasoning_effort: String,
    pub mode: PermissionMode,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateThreadInput {
    pub title: String,
    pub provider: ProviderId,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub mode: PermissionMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HarnessEventKind {
    TurnStarted {
        turn_id: String,
        provider: ProviderId,
        model: String,
    },
    TextDelta {
        turn_id: String,
        delta: String,
    },
    ThinkingDelta {
        turn_id: String,
        delta: String,
    },
    ToolNotice {
        turn_id: String,
        name: String,
        summary: String,
    },
    ApprovalRequested {
        approval_id: String,
        tool_name: String,
        summary: String,
        args: Value,
    },
    ApprovalResolved {
        approval_id: String,
        tool_name: String,
        approved: bool,
    },
    ToolResult {
        tool_name: String,
        ok: bool,
        output: Value,
    },
    Usage {
        turn_id: String,
        input_tokens: u64,
        output_tokens: u64,
    },
    TurnCompleted {
        turn_id: String,
        text: String,
    },
    TurnError {
        turn_id: String,
        message: String,
    },
    TurnCancelled {
        turn_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessEvent {
    pub seq: i64,
    pub thread_id: String,
    pub at_ms: i64,
    #[serde(flatten)]
    pub kind: HarnessEventKind,
}

#[derive(Debug, Clone)]
struct PendingApproval {
    thread_id: String,
    tool_name: String,
    args: Value,
}

pub struct AiHarness {
    db: Mutex<Connection>,
    vault_keys: Mutex<HashMap<ProviderId, String>>,
    custom_endpoints: Mutex<HashMap<ProviderId, String>>,
    active_cancels: Mutex<HashMap<String, watch::Sender<bool>>>,
    pending_approvals: Mutex<HashMap<String, PendingApproval>>,
    seq: AtomicI64,
    events: Mutex<HashMap<String, Vec<HarnessEvent>>>,
}

impl AiHarness {
    pub fn open(path: Option<&Path>) -> Result<Arc<Self>, String> {
        let conn = match path {
            Some(p) => {
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create harness dir: {e}"))?;
                }
                Connection::open(p).map_err(|e| format!("open harness sqlite: {e}"))?
            }
            None => Connection::open_in_memory().map_err(|e| format!("open memory sqlite: {e}"))?,
        };
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ai_threads (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                reasoning_effort TEXT NOT NULL,
                mode TEXT NOT NULL,
                created_ms INTEGER NOT NULL,
                updated_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ai_messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                thread_id TEXT NOT NULL,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                created_ms INTEGER NOT NULL
            );",
        )
        .map_err(|e| format!("init harness schema: {e}"))?;
        Ok(Arc::new(Self {
            db: Mutex::new(conn),
            vault_keys: Mutex::new(HashMap::new()),
            custom_endpoints: Mutex::new(HashMap::new()),
            active_cancels: Mutex::new(HashMap::new()),
            pending_approvals: Mutex::new(HashMap::new()),
            seq: AtomicI64::new(1),
            events: Mutex::new(HashMap::new()),
        }))
    }

    pub fn discover_providers(&self) -> Vec<ProviderDescriptor> {
        let keys = self.vault_keys.lock().unwrap_or_else(|e| e.into_inner());
        discover_providers(&keys)
    }

    pub fn list_tools(&self) -> Vec<ToolSpec> {
        builtin_tools()
    }

    /// Stores a BYOK key in memory (never echoed back by any API).
    pub fn set_api_key(
        &self,
        provider: ProviderId,
        api_key: String,
        custom_endpoint: Option<String>,
    ) {
        let mut keys = self.vault_keys.lock().unwrap_or_else(|e| e.into_inner());
        if api_key.trim().is_empty() {
            keys.remove(&provider);
        } else {
            keys.insert(provider, api_key.trim().to_string());
        }
        if let Some(ep) = custom_endpoint.filter(|s| !s.trim().is_empty()) {
            self.custom_endpoints
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(provider, ep.trim().to_string());
        }
    }

    pub fn create_thread(&self, input: CreateThreadInput) -> Result<AiThread, String> {
        let catalog = self.discover_providers();
        let desc = catalog.iter().find(|p| p.id == input.provider);
        let model = input
            .model
            .filter(|m| !m.trim().is_empty())
            .or_else(|| desc.map(|d| d.default_model.clone()))
            .unwrap_or_else(|| "default".into());
        let effort = input
            .reasoning_effort
            .filter(|r| !r.trim().is_empty())
            .unwrap_or_else(|| "medium".into());
        let id = format!("thr-{}", uuid::Uuid::new_v4().simple());
        let ts = now_ms();
        let title = if input.title.trim().is_empty() {
            format!("{} Session", desc.map(|d| d.name.as_str()).unwrap_or("AI"))
        } else {
            input.title.trim().chars().take(120).collect()
        };
        let mode_str =
            serde_json::to_string(&input.mode).unwrap_or_else(|_| "\"approval_required\"".into());
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        db.execute(
            "INSERT INTO ai_threads (id, title, provider, model, reasoning_effort, mode, created_ms, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, title, input.provider.as_str(), model, effort, mode_str, ts, ts],
        )
        .map_err(|e| format!("insert thread: {e}"))?;
        Ok(AiThread {
            id,
            title,
            provider: input.provider,
            model,
            reasoning_effort: effort,
            mode: input.mode,
            created_ms: ts,
            updated_ms: ts,
            running: false,
        })
    }

    /// Forks an existing thread (copies its full message history into a new independent branch).
    pub fn fork_thread(
        &self,
        source_thread_id: &str,
        new_title: Option<&str>,
    ) -> Result<AiThread, String> {
        let src = self
            .get_thread(source_thread_id)?
            .ok_or_else(|| format!("thread not found: {source_thread_id}"))?;
        let history = self.messages_of(source_thread_id)?;
        let title = new_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} (Branch)", src.title));
        let forked = self.create_thread(CreateThreadInput {
            title,
            provider: src.provider,
            model: Some(src.model),
            reasoning_effort: Some(src.reasoning_effort),
            mode: src.mode,
        })?;
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        for (role, content) in history {
            let _ = db.execute(
                "INSERT INTO ai_messages (thread_id, role, content, created_ms) VALUES (?1, ?2, ?3, ?4)",
                params![forked.id, role, content, ts],
            );
        }
        Ok(forked)
    }

    pub fn list_threads(&self) -> Result<Vec<AiThread>, String> {
        let active = self
            .active_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = db
            .prepare("SELECT id, title, provider, model, reasoning_effort, mode, created_ms, updated_ms FROM ai_threads ORDER BY updated_ms DESC")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                let id: String = r.get(0)?;
                let prov_s: String = r.get(2)?;
                let mode_s: String = r.get(5)?;
                Ok(AiThread {
                    running: active.contains_key(&id),
                    id,
                    title: r.get(1)?,
                    provider: ProviderId::parse(&prov_s).unwrap_or(ProviderId::KedgeLocal),
                    model: r.get(3)?,
                    reasoning_effort: r.get(4)?,
                    mode: serde_json::from_str(&mode_s).unwrap_or(PermissionMode::ApprovalRequired),
                    created_ms: r.get(6)?,
                    updated_ms: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn get_thread(&self, thread_id: &str) -> Result<Option<AiThread>, String> {
        Ok(self.list_threads()?.into_iter().find(|t| t.id == thread_id))
    }

    pub fn messages_of(&self, thread_id: &str) -> Result<Vec<(String, String)>, String> {
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = db
            .prepare("SELECT role, content FROM ai_messages WHERE thread_id = ?1 ORDER BY id ASC")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params![thread_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    fn append_message(&self, thread_id: &str, role: &str, content: &str) {
        let ts = now_ms();
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let _ = db.execute(
            "INSERT INTO ai_messages (thread_id, role, content, created_ms) VALUES (?1, ?2, ?3, ?4)",
            params![thread_id, role, content, ts],
        );
        let _ = db.execute(
            "UPDATE ai_threads SET updated_ms = ?1 WHERE id = ?2",
            params![ts, thread_id],
        );
    }

    fn push_event(&self, thread_id: &str, kind: HarnessEventKind) -> HarnessEvent {
        let ev = HarnessEvent {
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            thread_id: thread_id.to_string(),
            at_ms: now_ms(),
            kind,
        };
        let mut map = self.events.lock().unwrap_or_else(|e| e.into_inner());
        let list = map.entry(thread_id.to_string()).or_default();
        list.push(ev.clone());
        if list.len() > 2000 {
            let drain = list.len() - 2000;
            list.drain(..drain);
        }
        ev
    }

    pub fn poll_events(&self, thread_id: &str, after_seq: i64) -> Vec<HarnessEvent> {
        let map = self.events.lock().unwrap_or_else(|e| e.into_inner());
        map.get(thread_id)
            .map(|list| list.iter().filter(|e| e.seq > after_seq).cloned().collect())
            .unwrap_or_default()
    }

    /// Executes a Kedge tool within a thread, enforcing Plan / ApprovalRequired / Auto gates.
    pub fn request_tool_execution(
        &self,
        thread_id: &str,
        tool_name: &str,
        args: Value,
    ) -> Result<Value, String> {
        let thread = self
            .get_thread(thread_id)?
            .ok_or_else(|| format!("thread not found: {thread_id}"))?;
        let risk = tool_risk(tool_name).ok_or_else(|| format!("unknown tool: {tool_name}"))?;
        if risk == ToolRisk::Mutating {
            match thread.mode {
                PermissionMode::Plan => {
                    return Err(format!(
                        "Tool '{tool_name}' is blocked in Plan (read-only) mode. Switch thread to Approval or Auto."
                    ));
                }
                PermissionMode::ApprovalRequired => {
                    let approval_id = format!("apr-{}", uuid::Uuid::new_v4().simple());
                    self.pending_approvals
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(
                            approval_id.clone(),
                            PendingApproval {
                                thread_id: thread_id.to_string(),
                                tool_name: tool_name.to_string(),
                                args: args.clone(),
                            },
                        );
                    self.push_event(
                        thread_id,
                        HarnessEventKind::ApprovalRequested {
                            approval_id: approval_id.clone(),
                            tool_name: tool_name.to_string(),
                            summary: format!("Approve {tool_name} on Kedge Desktop?"),
                            args,
                        },
                    );
                    return Ok(
                        json!({ "status": "approval_required", "approval_id": approval_id }),
                    );
                }
                PermissionMode::Auto => {}
            }
        }
        let out = execute_tool(tool_name, &args)?;
        self.push_event(
            thread_id,
            HarnessEventKind::ToolResult {
                tool_name: tool_name.to_string(),
                ok: true,
                output: out.clone(),
            },
        );
        Ok(json!({ "status": "executed", "output": out }))
    }

    pub fn respond_approval(
        &self,
        thread_id: &str,
        approval_id: &str,
        approved: bool,
    ) -> Result<Value, String> {
        let pending = self
            .pending_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(approval_id)
            .ok_or_else(|| format!("no pending approval: {approval_id}"))?;
        if pending.thread_id != thread_id {
            return Err("approval belongs to another thread".into());
        }
        self.push_event(
            thread_id,
            HarnessEventKind::ApprovalResolved {
                approval_id: approval_id.to_string(),
                tool_name: pending.tool_name.clone(),
                approved,
            },
        );
        if !approved {
            return Ok(json!({ "status": "rejected", "tool": pending.tool_name }));
        }
        let out = execute_tool(&pending.tool_name, &pending.args)?;
        self.push_event(
            thread_id,
            HarnessEventKind::ToolResult {
                tool_name: pending.tool_name.clone(),
                ok: true,
                output: out.clone(),
            },
        );
        Ok(json!({ "status": "executed", "output": out }))
    }

    /// Starts an asynchronous streaming turn on `runtime` and returns `turn_id` immediately.
    pub fn send_turn(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        thread_id: &str,
        prompt: String,
        context_json: String,
    ) -> Result<String, String> {
        let thread = self
            .get_thread(thread_id)?
            .ok_or_else(|| format!("thread not found: {thread_id}"))?;
        if prompt.trim().is_empty() {
            return Err("prompt cannot be empty".into());
        }
        let history = self.messages_of(thread_id)?;
        self.append_message(thread_id, "user", &prompt);

        let turn_id = format!("trn-{}", uuid::Uuid::new_v4().simple());
        let (tx, rx) = watch::channel(false);
        {
            let mut active = self
                .active_cancels
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(old) = active.insert(thread_id.to_string(), tx) {
                let _ = old.send(true);
            }
        }
        self.push_event(
            thread_id,
            HarnessEventKind::TurnStarted {
                turn_id: turn_id.clone(),
                provider: thread.provider,
                model: thread.model.clone(),
            },
        );

        let api_key = self
            .vault_keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&thread.provider)
            .cloned();
        let api_base_url = self
            .custom_endpoints
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&thread.provider)
            .cloned();

        let req = TurnRequest {
            provider: thread.provider,
            model: thread.model,
            reasoning_effort: thread.reasoning_effort,
            mode: thread.mode,
            prompt,
            system_prompt: build_kedge_system_prompt(&context_json),
            history,
            api_key,
            api_base_url,
            mcp_config_path: None,
        };

        let me = Arc::clone(self);
        let tid = thread_id.to_string();
        let turn_clone = turn_id.clone();
        runtime.spawn(async move {
            let res = run_provider_stream(req, rx, |chunk| match chunk {
                AdapterChunk::TextDelta(delta) => {
                    me.push_event(
                        &tid,
                        HarnessEventKind::TextDelta {
                            turn_id: turn_clone.clone(),
                            delta,
                        },
                    );
                }
                AdapterChunk::ThinkingDelta(delta) => {
                    me.push_event(
                        &tid,
                        HarnessEventKind::ThinkingDelta {
                            turn_id: turn_clone.clone(),
                            delta,
                        },
                    );
                }
                AdapterChunk::ToolNotice { name, summary } => {
                    me.push_event(
                        &tid,
                        HarnessEventKind::ToolNotice {
                            turn_id: turn_clone.clone(),
                            name,
                            summary,
                        },
                    );
                }
                AdapterChunk::Usage {
                    input_tokens,
                    output_tokens,
                } => {
                    me.push_event(
                        &tid,
                        HarnessEventKind::Usage {
                            turn_id: turn_clone.clone(),
                            input_tokens,
                            output_tokens,
                        },
                    );
                }
            })
            .await;

            me.active_cancels
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&tid);
            match res {
                Ok(full_text) => {
                    me.append_message(&tid, "assistant", &full_text);
                    me.push_event(
                        &tid,
                        HarnessEventKind::TurnCompleted {
                            turn_id: turn_clone,
                            text: full_text,
                        },
                    );
                }
                Err(e) if e == "cancelled" => {
                    me.push_event(
                        &tid,
                        HarnessEventKind::TurnCancelled {
                            turn_id: turn_clone,
                        },
                    );
                }
                Err(msg) => {
                    me.push_event(
                        &tid,
                        HarnessEventKind::TurnError {
                            turn_id: turn_clone,
                            message: msg,
                        },
                    );
                }
            }
        });

        Ok(turn_id)
    }

    pub fn cancel_turn(&self, thread_id: &str) -> bool {
        if let Some(tx) = self
            .active_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(thread_id)
        {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }
}
