//! Streaming provider adapters for subscription CLIs (Claude Code, Codex, Gemini,
//! Grok CLI, Copilot, Cursor) and HTTP streaming APIs (xAI Grok, Ollama, OpenAI-compatible).

use std::process::Stdio;
use std::sync::Arc;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

use crate::providers::{ProviderId, find_cli};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Read-only planning & analysis; zero workspace or order mutations.
    Plan,
    /// Pauses before mutating tools (order ticket drafts, chart overlays) for native OS confirmation.
    #[default]
    ApprovalRequired,
    /// Automatically runs read-only & chart tools; live broker orders still require biometric arm.
    Auto,
}

#[derive(Debug, Clone)]
pub struct TurnRequest {
    pub provider: ProviderId,
    pub model: String,
    pub reasoning_effort: String,
    pub mode: PermissionMode,
    pub prompt: String,
    pub system_prompt: String,
    pub history: Vec<(String, String)>, // (role, content)
    pub api_key: Option<String>,
    pub api_base_url: Option<String>,
    pub mcp_config_path: Option<String>,
}

#[derive(Debug, Clone)]
pub enum AdapterChunk {
    TextDelta(String),
    ThinkingDelta(String),
    ToolNotice {
        name: String,
        summary: String,
    },
    Usage {
        input_tokens: u64,
        output_tokens: u64,
    },
}

pub fn build_kedge_system_prompt(context_json: &str) -> String {
    format!(
        "You are Kedge Desktop's native trading, charting, and Pine Script engineering assistant.\n\
         Rules:\n\
         - Never claim guaranteed profits or give regulated financial advice; provide objective technical, risk, and code analysis.\n\
         - Never emit or echo credentials, passwords, or API keys.\n\
         - When a user asks for trade parameters, calculate exact risk-bounded sizing first and draft a reviewable Order Ticket (never place an unapproved live order).\n\
         Active workspace context:\n{context_json}"
    )
}

/// Runs a streaming turn against the chosen provider, delivering incremental deltas via `emit`.
/// Honors `cancel_rx` immediately by terminating child CLIs or aborting HTTP streams.
pub async fn run_provider_stream<F>(
    req: TurnRequest,
    mut cancel_rx: watch::Receiver<bool>,
    mut emit: F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    match req.provider {
        ProviderId::ClaudeCode => run_claude_cli(&req, &mut cancel_rx, &mut emit).await,
        ProviderId::Codex => run_codex_cli(&req, &mut cancel_rx, &mut emit).await,
        ProviderId::Gemini => run_gemini_cli(&req, &mut cancel_rx, &mut emit).await,
        ProviderId::Copilot => {
            run_generic_cli("copilot", &["-p"], &req, &mut cancel_rx, &mut emit).await
        }
        ProviderId::Cursor => {
            run_generic_cli(
                "cursor-agent",
                &["--print"],
                &req,
                &mut cancel_rx,
                &mut emit,
            )
            .await
        }
        ProviderId::Grok => {
            if req.api_key.as_deref().is_some_and(|k| !k.trim().is_empty())
                || std::env::var("XAI_API_KEY")
                    .ok()
                    .is_some_and(|k| !k.trim().is_empty())
            {
                let key = req
                    .api_key
                    .clone()
                    .filter(|k| !k.trim().is_empty())
                    .or_else(|| std::env::var("XAI_API_KEY").ok())
                    .unwrap_or_default();
                let url = req
                    .api_base_url
                    .clone()
                    .unwrap_or_else(|| "https://api.x.ai/v1/chat/completions".into());
                run_openai_sse(&url, &key, &req, &mut cancel_rx, &mut emit).await
            } else if find_cli(&["grok"]).is_some() {
                run_generic_cli("grok", &["-p"], &req, &mut cancel_rx, &mut emit).await
            } else {
                Err(
                    "Grok (xAI) needs an XAI_API_KEY in Kedge Vault (or local grok CLI installed)."
                        .into(),
                )
            }
        }
        ProviderId::OpenAiCompat => {
            let key = req
                .api_key
                .clone()
                .filter(|k| !k.trim().is_empty())
                .or_else(|| std::env::var("OPENROUTER_API_KEY").ok())
                .or_else(|| std::env::var("OPENAI_API_KEY").ok())
                .ok_or_else(|| {
                    "OpenRouter / BYOK needs an API key set in Kedge Vault.".to_string()
                })?;
            let url = req
                .api_base_url
                .clone()
                .unwrap_or_else(|| "https://openrouter.ai/api/v1/chat/completions".into());
            run_openai_sse(&url, &key, &req, &mut cancel_rx, &mut emit).await
        }
        ProviderId::Ollama => {
            let url = req
                .api_base_url
                .clone()
                .unwrap_or_else(|| "http://127.0.0.1:11434/api/chat".into());
            run_ollama_stream(&url, &req, &mut cancel_rx, &mut emit).await
        }
        ProviderId::KedgeLocal => run_kedge_local(&req, &mut emit),
    }
}

fn composed_cli_prompt(req: &TurnRequest) -> String {
    let mut out = String::new();
    if !req.system_prompt.is_empty() {
        out.push_str(&req.system_prompt);
        out.push_str("\n\n");
    }
    for (role, text) in req.history.iter().rev().take(8).rev() {
        out.push_str(&format!("[{role}]: {text}\n"));
    }
    out.push_str(&format!("[user]: {}", req.prompt));
    out
}

async fn run_claude_cli<F>(
    req: &TurnRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    let bin = find_cli(&["claude"]).ok_or_else(|| {
        "Claude Code CLI not found. Install with: npm install -g @anthropic-ai/claude-code && claude login".to_string()
    })?;
    let mut cmd = Command::new(bin);
    cmd.arg("-p")
        .arg(composed_cli_prompt(req))
        .arg("--output-format")
        .arg("stream-json")
        .arg("--verbose")
        .arg("--model")
        .arg(&req.model)
        .arg("--permission-mode")
        .arg(match req.mode {
            PermissionMode::Plan => "plan",
            PermissionMode::ApprovalRequired => "default",
            PermissionMode::Auto => "acceptEdits",
        });
    if let Some(ref mcp) = req.mcp_config_path {
        cmd.arg("--mcp-config").arg(mcp);
    }
    stream_ndjson_process(cmd, cancel_rx, |line| parse_claude_stream_line(line, emit)).await
}

async fn run_codex_cli<F>(
    req: &TurnRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    let bin = find_cli(&["codex"]).ok_or_else(|| {
        "OpenAI Codex CLI not found. Install with: npm install -g @openai/codex && codex login"
            .to_string()
    })?;
    let mut cmd = Command::new(bin);
    cmd.arg("exec")
        .arg("--json")
        .arg("--model")
        .arg(&req.model)
        .arg("--sandbox")
        .arg(match req.mode {
            PermissionMode::Plan => "read-only",
            PermissionMode::ApprovalRequired | PermissionMode::Auto => "workspace-write",
        })
        .arg(composed_cli_prompt(req));
    stream_ndjson_process(cmd, cancel_rx, |line| parse_codex_stream_line(line, emit)).await
}

async fn run_gemini_cli<F>(
    req: &TurnRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    let bin = find_cli(&["gemini"]).ok_or_else(|| {
        "Gemini CLI not found. Install with: npm install -g @google/gemini-cli && gemini"
            .to_string()
    })?;
    let mut cmd = Command::new(bin);
    cmd.arg("-p")
        .arg(composed_cli_prompt(req))
        .arg("--output-format")
        .arg("stream-json")
        .arg("--model")
        .arg(&req.model);
    stream_ndjson_process(cmd, cancel_rx, |line| {
        parse_generic_json_or_text(line, emit)
    })
    .await
}

async fn run_generic_cli<F>(
    binary: &str,
    prompt_flags: &[&str],
    req: &TurnRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    let bin = find_cli(&[binary])
        .ok_or_else(|| format!("{binary} CLI not installed on this machine."))?;
    let mut cmd = Command::new(bin);
    for f in prompt_flags {
        cmd.arg(f);
    }
    cmd.arg(composed_cli_prompt(req));
    stream_ndjson_process(cmd, cancel_rx, |line| {
        parse_generic_json_or_text(line, emit)
    })
    .await
}

async fn stream_ndjson_process<F>(
    mut cmd: Command,
    cancel_rx: &mut watch::Receiver<bool>,
    mut on_line: F,
) -> Result<String, String>
where
    F: FnMut(&str) -> Option<String> + Send,
{
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch provider CLI: {e}"))?;
    let stdout = child.stdout.take().ok_or("missing stdout pipe")?;
    let stderr = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(se) = stderr {
            let mut r = BufReader::new(se).lines();
            while let Ok(Some(line)) = r.next_line().await {
                if buf.len() < 4096 {
                    buf.push_str(&line);
                    buf.push('\n');
                }
            }
        }
        buf
    });

    let mut lines = BufReader::new(stdout).lines();
    let mut assembled = String::new();
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    let _ = child.kill().await;
                    return Err("cancelled".into());
                }
            }
            next = lines.next_line() => {
                match next {
                    Ok(Some(line)) => {
                        if let Some(piece) = on_line(&line) {
                            assembled.push_str(&piece);
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let _ = child.kill().await;
                        return Err(format!("stream read error: {e}"));
                    }
                }
            }
        }
    }
    let status = child.wait().await.map_err(|e| format!("wait error: {e}"))?;
    let err_out = stderr_task.await.unwrap_or_default();
    if !status.success() && assembled.trim().is_empty() {
        return Err(format!(
            "CLI exited with {}: {}",
            status,
            err_out.trim().chars().take(600).collect::<String>()
        ));
    }
    Ok(assembled)
}

/// Parses Claude Code `--output-format stream-json` NDJSON frames.
pub fn parse_claude_stream_line<F>(line: &str, emit: &mut F) -> Option<String>
where
    F: FnMut(AdapterChunk),
{
    let v: Value = serde_json::from_str(line).ok()?;
    let typ = v.get("type").and_then(Value::as_str).unwrap_or("");
    match typ {
        "stream_event" => {
            if let Some(delta) = v.pointer("/event/delta/text").and_then(Value::as_str) {
                emit(AdapterChunk::TextDelta(delta.to_string()));
                return Some(delta.to_string());
            }
            if let Some(think) = v.pointer("/event/delta/thinking").and_then(Value::as_str) {
                emit(AdapterChunk::ThinkingDelta(think.to_string()));
            }
            None
        }
        "assistant" => {
            let mut joined = String::new();
            if let Some(items) = v.pointer("/message/content").and_then(Value::as_array) {
                for item in items {
                    match item.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(t) = item.get("text").and_then(Value::as_str) {
                                emit(AdapterChunk::TextDelta(t.to_string()));
                                joined.push_str(t);
                            }
                        }
                        Some("thinking") => {
                            if let Some(t) = item.get("thinking").and_then(Value::as_str) {
                                emit(AdapterChunk::ThinkingDelta(t.to_string()));
                            }
                        }
                        Some("tool_use") => {
                            let name = item.get("name").and_then(Value::as_str).unwrap_or("tool");
                            emit(AdapterChunk::ToolNotice {
                                name: name.into(),
                                summary: item
                                    .get("input")
                                    .map(|x| x.to_string())
                                    .unwrap_or_default(),
                            });
                        }
                        _ => {}
                    }
                }
            }
            (!joined.is_empty()).then_some(joined)
        }
        "result" => {
            let in_tok = v
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let out_tok = v
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if in_tok > 0 || out_tok > 0 {
                emit(AdapterChunk::Usage {
                    input_tokens: in_tok,
                    output_tokens: out_tok,
                });
            }
            None
        }
        _ => None,
    }
}

/// Parses OpenAI Codex `codex exec --json` NDJSON frames.
pub fn parse_codex_stream_line<F>(line: &str, emit: &mut F) -> Option<String>
where
    F: FnMut(AdapterChunk),
{
    let v: Value = serde_json::from_str(line).ok()?;
    let typ = v.get("type").and_then(Value::as_str).unwrap_or("");
    if typ == "item.completed" || typ == "item.updated" {
        let kind = v
            .pointer("/item/type")
            .and_then(Value::as_str)
            .unwrap_or("");
        if kind == "agent_message" || kind == "message" {
            if let Some(text) = v.pointer("/item/text").and_then(Value::as_str) {
                emit(AdapterChunk::TextDelta(text.to_string()));
                return Some(text.to_string());
            }
        } else if kind == "reasoning" {
            if let Some(text) = v.pointer("/item/text").and_then(Value::as_str) {
                emit(AdapterChunk::ThinkingDelta(text.to_string()));
            }
        } else if kind == "command_execution" || kind == "mcp_tool_call" {
            let name = v
                .pointer("/item/tool")
                .or_else(|| v.pointer("/item/command"))
                .and_then(Value::as_str)
                .unwrap_or(kind);
            emit(AdapterChunk::ToolNotice {
                name: name.into(),
                summary: kind.into(),
            });
        }
    } else if typ == "turn.completed" {
        let in_tok = v
            .pointer("/usage/input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let out_tok = v
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if in_tok > 0 || out_tok > 0 {
            emit(AdapterChunk::Usage {
                input_tokens: in_tok,
                output_tokens: out_tok,
            });
        }
    }
    None
}

fn parse_generic_json_or_text<F>(line: &str, emit: &mut F) -> Option<String>
where
    F: FnMut(AdapterChunk),
{
    if let Ok(v) = serde_json::from_str::<Value>(line) {
        if let Some(t) = v
            .get("text")
            .or_else(|| v.get("delta"))
            .or_else(|| v.pointer("/message/content"))
            .and_then(Value::as_str)
        {
            emit(AdapterChunk::TextDelta(t.to_string()));
            return Some(t.to_string());
        }
        return None;
    }
    let mut s = line.to_string();
    s.push('\n');
    emit(AdapterChunk::TextDelta(s.clone()));
    Some(s)
}

async fn run_openai_sse<F>(
    endpoint: &str,
    api_key: &str,
    req: &TurnRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    let mut messages = vec![json!({ "role": "system", "content": req.system_prompt })];
    for (role, content) in &req.history {
        messages.push(json!({ "role": role, "content": content }));
    }
    messages.push(json!({ "role": "user", "content": req.prompt }));

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(endpoint)
        .bearer_auth(api_key)
        .header("content-type", "application/json")
        .json(&json!({
            "model": req.model,
            "messages": messages,
            "stream": true,
        }))
        .send()
        .await
        .map_err(|e| format!("API request failed: {e}"))?;
    if !resp.status().is_success() {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!(
            "Provider returned {code}: {}",
            body.chars().take(400).collect::<String>()
        ));
    }
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut assembled = String::new();
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return Err("cancelled".into());
                }
            }
            chunk = stream.next() => {
                let Some(item) = chunk else { break };
                let bytes = item.map_err(|e| format!("SSE read error: {e}"))?;
                buf.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(idx) = buf.find('\n') {
                    let line = buf[..idx].trim().to_string();
                    buf.drain(..=idx);
                    let Some(data) = line.strip_prefix("data:") else { continue };
                    let payload = data.trim();
                    if payload == "[DONE]" {
                        return Ok(assembled);
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(payload) {
                        if let Some(think) = v.pointer("/choices/0/delta/reasoning_content").and_then(Value::as_str) {
                            emit(AdapterChunk::ThinkingDelta(think.to_string()));
                        }
                        if let Some(delta) = v.pointer("/choices/0/delta/content").and_then(Value::as_str) {
                            emit(AdapterChunk::TextDelta(delta.to_string()));
                            assembled.push_str(delta);
                        }
                    }
                }
            }
        }
    }
    Ok(assembled)
}

async fn run_ollama_stream<F>(
    endpoint: &str,
    req: &TurnRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> Result<String, String>
where
    F: FnMut(AdapterChunk) + Send,
{
    let mut messages = vec![json!({ "role": "system", "content": req.system_prompt })];
    for (role, content) in &req.history {
        messages.push(json!({ "role": role, "content": content }));
    }
    messages.push(json!({ "role": "user", "content": req.prompt }));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(endpoint)
        .json(&json!({ "model": req.model, "messages": messages, "stream": true }))
        .send()
        .await
        .map_err(|e| format!("Ollama unreachable ({endpoint}): {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama returned {}", resp.status()));
    }
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut assembled = String::new();
    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return Err("cancelled".into());
                }
            }
            chunk = stream.next() => {
                let Some(item) = chunk else { break };
                let bytes = item.map_err(|e| format!("Ollama stream error: {e}"))?;
                buf.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(idx) = buf.find('\n') {
                    let line = buf[..idx].trim().to_string();
                    buf.drain(..=idx);
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if let Some(delta) = v.pointer("/message/content").and_then(Value::as_str) {
                            emit(AdapterChunk::TextDelta(delta.to_string()));
                            assembled.push_str(delta);
                        }
                    }
                }
            }
        }
    }
    Ok(assembled)
}

fn run_kedge_local<F>(req: &TurnRequest, emit: &mut F) -> Result<String, String>
where
    F: FnMut(AdapterChunk),
{
    let reply = format!(
        "Kedge Native Tools ready ({:?} mode).\n\
         Your prompt: \"{}\"\n\n\
         Built-in tools available immediately via Kedge MCP or tool call:\n\
         - kedge_study_snapshot (SuperTrend, Ichimoku, Keltner, Donchian, ATR, EMA)\n\
         - kedge_volume_profile (FRVP POC/VAH/VAL, TPO, CVD)\n\
         - kedge_pine_compile (Pine Script v4/v5/v6 compiler & diagnostics)\n\
         - kedge_size_position (risk-accurate lot sizing + PropGuard compliance)\n\
         - kedge_draft_order_ticket (approval-gated Order Ticket pre-fill)\n\n\
         Switch the provider dropdown to Claude Code, OpenAI Codex, Grok (xAI), Gemini CLI, GitHub Copilot, Cursor Agent, or Ollama to stream full subscription AI sessions.",
        req.mode,
        req.prompt.trim().chars().take(240).collect::<String>(),
    );
    emit(AdapterChunk::TextDelta(reply.clone()));
    Ok(reply)
}

#[allow(dead_code)]
fn _assert_sync<T: Send + Sync>() {}
#[allow(dead_code)]
fn _check() {
    _assert_sync::<Arc<TurnRequest>>();
}
