//! `kedge-mcp` — Stdio JSON-RPC 2.0 MCP server exposing Kedge's native Rust
//! charting studies, volume profile, Pine Script compiler, and position sizer
//! to Claude Code, OpenAI Codex, Gemini CLI, and Grok.

use std::io::{self, BufRead, Write};

use serde_json::Value;

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        // JSON-RPC notifications (no "id") receive no response.
        if req.get("id").is_none() {
            continue;
        }
        let resp = talyon_ai_harness::handle_mcp_jsonrpc(&req);
        if let Ok(text) = serde_json::to_string(&resp) {
            let _ = writeln!(stdout, "{text}");
            let _ = stdout.flush();
        }
    }
}
