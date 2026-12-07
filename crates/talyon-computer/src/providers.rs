//! Multi-provider AI harness adapter for `gd-computer` (T3-Mobile style).
//!
//! Discovers every subscription CLI and local model installed on this computer
//! via `gd-ai-harness` (Claude Code, OpenAI Codex, Google Gemini / Antigravity,
//! GitHub Copilot, Cursor Agent, xAI Grok, and Ollama), advertises them over
//! the outbound hub WebSocket, and executes turns with live streaming deltas.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};
use talyon_ai_harness::adapters::{run_provider_stream, AdapterChunk, PermissionMode, TurnRequest};
use talyon_ai_harness::providers::{discover_providers, ProviderId, ProviderStatus};
use tokio::sync::watch;

use crate::claude::{self, Step};
use crate::{bridge, config};

pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh"];

const SYSTEM_PROMPT: &str = "You help a trader with their charts inside a trading app. \
You can read their account and chart data and suggest chart actions or Pine Script v5/v6 indicators. \
Work only from the chart data, account data, and what the trader says; never invent numbers or promise profits. \
Every trade idea must have a stop and a target. When writing a Pine Script indicator or strategy, put the full \
compile-ready Pine v5/v6 script in a ```pine fenced code block with indicator(...) or strategy(...). \
Answer concisely in plain English.";

fn status_str(s: ProviderStatus) -> &'static str {
    match s {
        ProviderStatus::ReadySubscription
        | ProviderStatus::ReadyApiKey
        | ProviderStatus::ReadyLocal => "ready",
        ProviderStatus::NeedsLogin => "signed_out",
        ProviderStatus::NotInstalled => "missing",
    }
}

/// Canonical wire id shared across `gd-computer`, `gd-hub`, Android, Web, and Desktop.
pub fn wire_id(p: ProviderId) -> &'static str {
    match p {
        ProviderId::ClaudeCode => "claude",
        ProviderId::Codex => "codex",
        ProviderId::Gemini => "gemini",
        ProviderId::Copilot => "copilot",
        ProviderId::Cursor => "cursor",
        ProviderId::Grok => "grok",
        ProviderId::Ollama => "ollama",
        ProviderId::OpenAiCompat => "openai_compat",
        ProviderId::KedgeLocal => "kedge_local",
    }
}

/// Discovers all AI providers installed on this computer (Claude Code first for
/// full backward compatibility, followed by Codex, Gemini, Copilot, Cursor, Grok, Ollama).
pub async fn all_tools() -> Vec<Value> {
    let mut out = vec![claude::status().await];
    let discovered = tokio::task::spawn_blocking(|| discover_providers(&HashMap::new()))
        .await
        .unwrap_or_default();
    for p in discovered {
        if matches!(
            p.id,
            ProviderId::ClaudeCode | ProviderId::KedgeLocal | ProviderId::OpenAiCompat
        ) {
            continue;
        }
        let models: Vec<String> = p.models.iter().map(|m| m.id.clone()).collect();
        out.push(json!({
            "id": wire_id(p.id),
            "name": p.name,
            "state": status_str(p.status),
            "models": models,
            "efforts": p.reasoning_efforts,
        }));
    }
    out
}

/// Validates a `(provider, model)` choice strictly against known providers and
/// safe model identifiers (never allowing shell metacharacters or flags).
pub fn validate_provider_model(
    provider_raw: Option<&str>,
    model_raw: Option<&str>,
) -> Result<(String, Option<String>), String> {
    let prov = provider_raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("claude");
    if prov.eq_ignore_ascii_case("claude") || prov.eq_ignore_ascii_case("claude_code") {
        let model = match model_raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some(m) if claude::MODELS.contains(&m) => Some(m.to_string()),
            Some(_) => return Err("that model is not offered here".into()),
            None => None,
        };
        return Ok(("claude".into(), model));
    }
    let pid = ProviderId::parse(prov)
        .ok_or_else(|| "that AI provider is not supported here".to_string())?;
    let id = wire_id(pid).to_string();
    let model = match model_raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(m) => {
            let safe = m.len() <= 80
                && !m.starts_with('-')
                && m.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'));
            if !safe {
                return Err("that model name is not valid".into());
            }
            Some(m.to_string())
        }
        None => None,
    };
    Ok((id, model))
}

pub fn validate_effort(raw: Option<&str>) -> Result<Option<String>, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(e) if EFFORTS.contains(&e) => Ok(Some(e.to_string())),
        Some(_) => Err("reasoning effort must be low, medium, high, or xhigh".into()),
    }
}

/// Extracts a fenced ```pine ... ``` block so even non-MCP providers (like Ollama
/// or Copilot) produce a 1-tap "Add to chart" proposal card on phone and web.
pub fn extract_pine_proposal(reply: &str) -> Option<(String, String, bool)> {
    let start_fence = reply
        .find("```pine")
        .or_else(|| reply.find("```pinescript"))?;
    let after_fence = &reply[start_fence..];
    let body_start = after_fence.find('\n')? + 1;
    let body = &after_fence[body_start..];
    let end_fence = body.find("```")?;
    let code = body[..end_fence].trim();
    if code.is_empty() || code.len() > 24_000 {
        return None;
    }
    let has_decl =
        code.contains("indicator(") || code.contains("strategy(") || code.contains("plot(");
    if !has_decl {
        return None;
    }
    let overlay = !code.contains("overlay=false") && !code.contains("overlay = false");
    let title = extract_pine_title(code).unwrap_or_else(|| "AI Pine Script".into());
    Some((title, code.to_string(), overlay))
}

fn extract_pine_title(code: &str) -> Option<String> {
    for kw in ["indicator(", "strategy("] {
        if let Some(pos) = code.find(kw) {
            let rest = &code[pos + kw.len()..];
            let trimmed = rest.trim_start();
            let quote = trimmed.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &trimmed[1..];
                let end = inner.find(quote)?;
                let title = inner[..end].trim();
                if !title.is_empty() {
                    return Some(title.chars().take(60).collect());
                }
            }
        }
    }
    None
}

/// Runs a non-Claude provider (Codex, Gemini, Copilot, Cursor, Grok, Ollama)
/// through `gd-ai-harness`, streaming live deltas and attaching the local stdio MCP bridge.
pub async fn run_harness_provider(
    provider_id: &str,
    home: &Path,
    dir: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: &str,
    cancel_rx: watch::Receiver<bool>,
    mut on: impl FnMut(Step) + Send,
) -> Result<(), String> {
    let pid =
        ProviderId::parse(provider_id).ok_or_else(|| format!("unknown provider {provider_id}"))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mcp = dir.join("mcp.json");
    let proposals_path = dir.join("proposals.jsonl");
    if let Ok(me) = std::env::current_exe() {
        let _ = config::write(
            &mcp,
            &json!({
                "mcpServers": {
                    "trading": {
                        "type": "stdio",
                        "command": me,
                        "args": ["mcp"],
                        "env": {
                            config::HOME_ENV: home,
                            bridge::PROPOSALS_ENV: &proposals_path,
                        }
                    }
                }
            })
            .to_string(),
        );
    }
    let resolved_model = model.map(str::to_string).unwrap_or_else(|| {
        discover_providers(&HashMap::new())
            .into_iter()
            .find(|p| p.id == pid)
            .map(|p| p.default_model)
            .unwrap_or_default()
    });
    let req = TurnRequest {
        provider: pid,
        model: resolved_model,
        reasoning_effort: effort.unwrap_or("medium").to_string(),
        mode: PermissionMode::ApprovalRequired,
        prompt: prompt.to_string(),
        system_prompt: SYSTEM_PROMPT.to_string(),
        history: Vec::new(),
        api_key: None,
        api_base_url: None,
        mcp_config_path: Some(mcp.to_string_lossy().to_string()),
    };
    let final_text = run_provider_stream(req, cancel_rx, |chunk| match chunk {
        AdapterChunk::TextDelta(d) => on(Step::Delta(d)),
        AdapterChunk::ThinkingDelta(_) => {}
        AdapterChunk::ToolNotice { name, .. } => on(Step::Tool(name)),
        AdapterChunk::Usage { .. } => {}
    })
    .await?;

    // If the provider emitted a fenced Pine script and didn't already invoke propose_pine_script via MCP,
    // emit a reviewable propose_pine_script card so the user gets 1-tap "Add to chart".
    if !proposals_path.exists() {
        if let Some((title, source, overlay)) = extract_pine_proposal(&final_text) {
            let line = json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "name": "propose_pine_script",
                "args": {"title": title, "source": source, "overlay": overlay},
            })
            .to_string();
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&proposals_path)
            {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    if !final_text.trim().is_empty() {
        on(Step::Text(final_text));
    }
    on(Step::Done);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_providers_and_rejects_shell_injection() {
        assert_eq!(
            validate_provider_model(None, Some("opus")).unwrap(),
            ("claude".into(), Some("opus".into()))
        );
        assert!(validate_provider_model(None, Some("x --tools default")).is_err());
        assert_eq!(
            validate_provider_model(Some("codex"), Some("gpt-5.3-codex")).unwrap(),
            ("codex".into(), Some("gpt-5.3-codex".into()))
        );
        assert!(validate_provider_model(Some("codex"), Some("--bad-flag")).is_err());
        assert!(validate_provider_model(Some("unknown_cli"), None).is_err());
    }

    #[test]
    fn extracts_fenced_pine_script_into_proposal() {
        let reply = "Here is your RSI(2) indicator:\n```pine\n//@version=5\nindicator(\"Connors RSI 2\", overlay=false)\nplot(ta.rsi(close, 2))\n```\nTap Add to chart to apply it.";
        let (title, src, overlay) = extract_pine_proposal(reply).expect("should extract");
        assert_eq!(title, "Connors RSI 2");
        assert!(!overlay);
        assert!(src.contains("ta.rsi(close, 2)"));
    }
}
