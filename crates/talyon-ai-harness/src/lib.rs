//! `gd-ai-harness` — T3-Code-class Multi-Provider AI Agent Harness for Kedge Native Desktop.
//!
//! Supports subscription-backed local CLIs (Claude Code, OpenAI Codex, Gemini CLI,
//! Grok CLI, GitHub Copilot, Cursor Agent), direct streaming APIs (xAI Grok,
//! OpenRouter/OpenAI-compatible BYOK), local Ollama, and built-in MCP trading/charting/Pine tools.

pub mod adapters;
pub mod harness;
pub mod providers;
pub mod tools;

pub use adapters::PermissionMode;
pub use harness::{AiHarness, AiThread, CreateThreadInput, HarnessEvent, HarnessEventKind};
pub use providers::{AuthKind, ModelOption, ProviderDescriptor, ProviderId, ProviderStatus};
pub use tools::{
    ToolRisk, ToolSpec, builtin_tools, execute_tool, handle_mcp_jsonrpc, mcp_config_json,
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_catalog_covers_all_major_subscriptions_and_local_engines() {
        let h = AiHarness::open(None).unwrap();
        let list = h.discover_providers();
        let ids: Vec<ProviderId> = list.iter().map(|p| p.id).collect();
        for expected in [
            ProviderId::ClaudeCode,
            ProviderId::Codex,
            ProviderId::Grok,
            ProviderId::Gemini,
            ProviderId::Copilot,
            ProviderId::Cursor,
            ProviderId::Ollama,
            ProviderId::OpenAiCompat,
            ProviderId::KedgeLocal,
        ] {
            assert!(ids.contains(&expected), "missing provider {expected:?}");
        }
        // Setting an xAI key switches Grok status to ReadyApiKey without echoing the key
        h.set_api_key(ProviderId::Grok, "xai-test-secret-key".into(), None);
        let refreshed = h.discover_providers();
        let grok = refreshed.iter().find(|p| p.id == ProviderId::Grok).unwrap();
        assert_eq!(grok.status, ProviderStatus::ReadyApiKey);
        assert!(
            !serde_json::to_string(&refreshed)
                .unwrap()
                .contains("xai-test-secret-key")
        );
    }

    #[test]
    fn permission_modes_gate_mutating_tools_and_support_approvals_and_forking() {
        let h = AiHarness::open(None).unwrap();

        // 1. Plan mode refuses mutating Order Ticket drafts
        let plan_thr = h
            .create_thread(CreateThreadInput {
                title: "Gold Plan".into(),
                provider: ProviderId::KedgeLocal,
                model: None,
                reasoning_effort: None,
                mode: PermissionMode::Plan,
            })
            .unwrap();
        let err = h
            .request_tool_execution(
                &plan_thr.id,
                "kedge_draft_order_ticket",
                json!({"symbol":"XAUUSD","side":"buy","risk_pct":1.0,"stop_pips":25}),
            )
            .unwrap_err();
        assert!(err.contains("Plan"));

        // 2. ApprovalRequired pauses mutating tool and executes only once approved
        let apr_thr = h
            .create_thread(CreateThreadInput {
                title: "Gold Review".into(),
                provider: ProviderId::ClaudeCode,
                model: Some("claude-opus-4-6".into()),
                reasoning_effort: Some("high".into()),
                mode: PermissionMode::ApprovalRequired,
            })
            .unwrap();
        let res = h
            .request_tool_execution(
                &apr_thr.id,
                "kedge_draft_order_ticket",
                json!({"symbol":"XAUUSD","side":"buy","risk_pct":1.0,"stop_pips":25,"rr_multiple":2.5}),
            )
            .unwrap();
        assert_eq!(res["status"], "approval_required");
        let apr_id = res["approval_id"].as_str().unwrap();

        let executed = h.respond_approval(&apr_thr.id, apr_id, true).unwrap();
        assert_eq!(executed["status"], "executed");
        assert_eq!(executed["output"]["drafted"], true);
        assert_eq!(executed["output"]["live_order_sent"], false);

        // 3. Forking creates an independent branch thread
        let forked = h.fork_thread(&apr_thr.id, Some("Alt Scenario")).unwrap();
        assert_ne!(forked.id, apr_thr.id);
        assert_eq!(forked.title, "Alt Scenario");
    }

    #[test]
    fn mcp_jsonrpc_bridge_lists_and_runs_kedge_pine_and_study_tools() {
        let init = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}));
        assert_eq!(init["result"]["serverInfo"]["name"], "kedge-mcp");

        let listed = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        assert!(!tools.is_empty());
        for changes in ["kedge_apply_chart_studies", "kedge_draft_order_ticket"] {
            assert!(tools.iter().all(|t| t["name"] != changes));
            let called = handle_mcp_jsonrpc(
                &json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":changes,"arguments":{"specs":[]}}}),
            );
            assert_eq!(called["result"]["isError"], true);
        }

        let compiled = handle_mcp_jsonrpc(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "kedge_pine_compile",
                "arguments": { "source": "//@version=5\nindicator('Kedge Test', overlay=true)\nplot(ta.ema(close, 20))" }
            }
        }));
        assert_eq!(compiled["result"]["isError"], false);
        assert!(
            compiled["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Kedge Test")
        );
    }

    #[test]
    fn stream_parsers_decode_claude_code_and_codex_ndjson_frames() {
        let mut chunks = Vec::new();
        let claude_line =
            r#"{"type":"stream_event","event":{"delta":{"text":"Breakout above 3620"}}}"#;
        let out = adapters::parse_claude_stream_line(claude_line, &mut |c| chunks.push(c));
        assert_eq!(out.as_deref(), Some("Breakout above 3620"));

        let codex_line = r#"{"type":"item.completed","item":{"type":"agent_message","text":"ATR stop is 18 pips"}}"#;
        let out2 = adapters::parse_codex_stream_line(codex_line, &mut |c| chunks.push(c));
        assert_eq!(out2.as_deref(), Some("ATR stop is 18 pips"));
        assert_eq!(chunks.len(), 2);
    }

    #[tokio::test]
    async fn local_harness_turn_streams_events_and_persists_history() {
        let h = AiHarness::open(None).unwrap();
        let thr = h
            .create_thread(CreateThreadInput {
                title: "Smoke".into(),
                provider: ProviderId::KedgeLocal,
                model: None,
                reasoning_effort: None,
                mode: PermissionMode::Auto,
            })
            .unwrap();
        let _turn_id = h
            .send_turn(
                &tokio::runtime::Handle::current(),
                &thr.id,
                "Check SuperTrend on XAUUSD".into(),
                r#"{"symbol":"XAUUSD","timeframe":"M15"}"#.into(),
            )
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        let evs = h.poll_events(&thr.id, 0);
        assert!(
            evs.iter()
                .any(|e| matches!(e.kind, HarnessEventKind::TurnCompleted { .. }))
        );
        let msgs = h.messages_of(&thr.id).unwrap();
        assert_eq!(msgs.len(), 2);
    }
}
