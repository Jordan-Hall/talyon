//! Built-in Kedge trading, charting, Pine Script, and risk tools + JSON-RPC 2.0 MCP bridge.
//!
//! Exposed BOTH directly in-process to the harness orchestrator AND over stdio JSON-RPC
//! (`kedge-mcp`) so Claude Code, OpenAI Codex, Gemini CLI, and Grok can invoke Kedge's
//! real Rust study engine, Pine Script compiler/backtester, and PropGuard position sizer.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolRisk {
    /// Pure read-only computation (chart studies, Pine compile/backtest, sizing math).
    ReadOnly,
    /// Mutates desktop workspace or prepares an order ticket — gated in ApprovalRequired / blocked in Plan.
    Mutating,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub risk: ToolRisk,
    pub input_schema: Value,
}

pub fn builtin_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "kedge_study_snapshot".into(),
            description: "Computes technical studies (SuperTrend, Ichimoku, Keltner, Donchian, ATR, EMA) over OHLCV bars using Kedge's native Rust gd-studies engine.".into(),
            risk: ToolRisk::ReadOnly,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "bars": { "type": "array", "description": "Array of {time, open, high, low, close, volume}" },
                    "specs": { "type": "array", "description": "Optional array of StudySpec objects; defaults to SuperTrend(10,3) + ATR(14)" }
                },
                "required": ["bars"]
            }),
        },
        ToolSpec {
            name: "kedge_volume_profile".into(),
            description: "Computes Fixed-Range Volume Profile (POC, VAH, VAL), TPO Market Profile, and Cumulative Volume Delta (CVD) on bars.".into(),
            risk: ToolRisk::ReadOnly,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "bars": { "type": "array" },
                    "bins": { "type": "integer", "default": 32 }
                },
                "required": ["bars"]
            }),
        },
        ToolSpec {
            name: "kedge_pine_compile".into(),
            description: "Compiles Pine Script v4/v5/v6 source using Kedge's native gd-pine compiler and returns syntax/type diagnostics and metadata.".into(),
            risk: ToolRisk::ReadOnly,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "Pine Script v4/v5/v6 source code" }
                },
                "required": ["source"]
            }),
        },
        ToolSpec {
            name: "kedge_size_position".into(),
            description: "Calculates risk-accurate position size, stop distance, R-multiple, and PropGuard daily-drawdown compliance.".into(),
            risk: ToolRisk::ReadOnly,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "input": { "type": "object" },
                    "terms": { "type": "object" },
                    "quote": { "type": "object" },
                    "prop_preset": { "type": "string", "description": "Optional: ftmo | fundednext | alphacapital | the5ers" }
                },
                "required": ["input", "terms", "quote"]
            }),
        },
        ToolSpec {
            name: "kedge_apply_chart_studies".into(),
            description: "Applies technical indicator overlays to the active Kedge Desktop native GPU chart.".into(),
            risk: ToolRisk::Mutating,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "specs": { "type": "array" }
                },
                "required": ["specs"]
            }),
        },
        ToolSpec {
            name: "kedge_draft_order_ticket".into(),
            description: "Pre-fills the Kedge Desktop Order Ticket with Entry, Stop Loss, Take Profit, and Risk % for explicit user review (never sends an unapproved live broker order).".into(),
            risk: ToolRisk::Mutating,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "side": { "type": "string", "enum": ["buy", "sell"] },
                    "risk_pct": { "type": "number" },
                    "stop_pips": { "type": "number" },
                    "rr_multiple": { "type": "number" },
                    "rationale": { "type": "string" }
                },
                "required": ["symbol", "side", "risk_pct", "stop_pips"]
            }),
        },
    ]
}

pub fn tool_risk(name: &str) -> Option<ToolRisk> {
    builtin_tools()
        .into_iter()
        .find(|t| t.name == name)
        .map(|t| t.risk)
}

/// Executes a Kedge built-in tool in-process and returns structured JSON output.
pub fn execute_tool(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "kedge_study_snapshot" => {
            let bars: Vec<talyon_studies::Bar> =
                serde_json::from_value(args.get("bars").cloned().unwrap_or_else(|| json!([])))
                    .map_err(|e| format!("invalid bars: {e}"))?;
            let specs: Vec<talyon_studies::StudySpec> = match args.get("specs") {
                Some(v) if !v.is_null() => {
                    serde_json::from_value(v.clone()).map_err(|e| format!("invalid specs: {e}"))?
                }
                _ => serde_json::from_value(json!([
                    { "kind": "supertrend", "period": 10, "multiplier": 3.0 },
                    { "kind": "atr", "period": 14 }
                ]))
                .unwrap_or_default(),
            };
            let out = talyon_studies::compute_bundle(&bars, &specs)?;
            Ok(json!({ "bar_count": bars.len(), "studies": out }))
        }
        "kedge_volume_profile" => {
            let bars: Vec<talyon_studies::Bar> =
                serde_json::from_value(args.get("bars").cloned().unwrap_or_else(|| json!([])))
                    .map_err(|e| format!("invalid bars: {e}"))?;
            let bins = args
                .get("bins")
                .and_then(Value::as_u64)
                .unwrap_or(32)
                .clamp(8, 128) as usize;
            let from = bars.first().map(|b| b.time).unwrap_or(0);
            let to = bars.last().map(|b| b.time).unwrap_or(i64::MAX);
            let vp = talyon_studies::profile::fixed_range_volume_profile(&bars, from, to, bins);
            let tpo = talyon_studies::profile::tpo_profile(&bars, bins.clamp(12, 64), 4);
            let cvd = talyon_studies::finite_opt(&talyon_studies::profile::cvd(&bars));
            Ok(json!({ "volume_profile": vp, "tpo_profile": tpo, "cvd_points": cvd.len() }))
        }
        "kedge_pine_compile" => {
            let src = args
                .get("source")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing Pine Script 'source'".to_string())?;
            let limits = talyon_pine::Limits::default();
            match talyon_pine::compile(src, &limits) {
                Ok(prog) => {
                    let out = talyon_pine::run(
                        &talyon_pine::RunRequest {
                            source: src.to_string(),
                            symbol: "XAUUSD".into(),
                            tf: "M15".into(),
                            ..Default::default()
                        },
                        &limits,
                    );
                    Ok(json!({
                        "ok": out.error.is_none(),
                        "title": out.title,
                        "version": prog.version,
                        "overlay": out.overlay,
                        "is_strategy": out.is_strategy,
                        "statements": prog.stmts.len(),
                        "inputs": out.inputs.len(),
                        "error": out.error.map(|e| e.to_string()),
                    }))
                }
                Err(err) => Ok(json!({
                    "ok": false,
                    "error": err.to_string(),
                })),
            }
        }
        "kedge_size_position" => {
            let input: talyon_sizing::TicketInput =
                serde_json::from_value(args.get("input").cloned().ok_or("missing input")?)
                    .map_err(|e| format!("invalid input: {e}"))?;
            let terms: talyon_sizing::SymbolTerms =
                serde_json::from_value(args.get("terms").cloned().ok_or("missing terms")?)
                    .map_err(|e| format!("invalid terms: {e}"))?;
            let quote: talyon_sizing::Quote =
                serde_json::from_value(args.get("quote").cloned().ok_or("missing quote")?)
                    .map_err(|e| format!("invalid quote: {e}"))?;
            let preview = talyon_sizing::preview_ticket(&input, &terms, quote)?;
            let preset = args
                .get("prop_preset")
                .and_then(Value::as_str)
                .map(|p| talyon_propguard::preset(p, 100_000.0));
            Ok(json!({ "preview": preview, "prop_guard": preset }))
        }
        "kedge_apply_chart_studies" => {
            let specs = args.get("specs").cloned().unwrap_or_else(|| json!([]));
            let symbol = args
                .get("symbol")
                .and_then(Value::as_str)
                .unwrap_or("active");
            Ok(json!({
                "applied": true,
                "symbol": symbol,
                "specs": specs,
            }))
        }
        "kedge_draft_order_ticket" => {
            let symbol = args
                .get("symbol")
                .and_then(Value::as_str)
                .unwrap_or("XAUUSD");
            let side = args.get("side").and_then(Value::as_str).unwrap_or("buy");
            let risk_pct = args.get("risk_pct").and_then(Value::as_f64).unwrap_or(1.0);
            let stop_pips = args
                .get("stop_pips")
                .and_then(Value::as_f64)
                .unwrap_or(25.0);
            let rr = args
                .get("rr_multiple")
                .and_then(Value::as_f64)
                .unwrap_or(2.0);
            let rationale = args.get("rationale").and_then(Value::as_str).unwrap_or("");
            Ok(json!({
                "drafted": true,
                "live_order_sent": false,
                "ticket": {
                    "symbol": symbol,
                    "side": side,
                    "risk_pct": risk_pct,
                    "stop_pips": stop_pips,
                    "rr_multiple": rr,
                    "rationale": rationale,
                }
            }))
        }
        other => Err(format!("unknown Kedge tool: {other}")),
    }
}

/// Nobody approves calls made through MCP, so only tools that change nothing are offered there.
fn mcp_tools() -> impl Iterator<Item = ToolSpec> {
    builtin_tools()
        .into_iter()
        .filter(|t| t.risk == ToolRisk::ReadOnly)
}

/// Handles a single JSON-RPC 2.0 MCP request (`initialize`, `tools/list`, `tools/call`).
pub fn handle_mcp_jsonrpc(req: &Value) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "kedge-mcp", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        "tools/list" => {
            let tools: Vec<Value> = mcp_tools()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.input_schema,
                    })
                })
                .collect();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let name = req
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = req
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let done = if mcp_tools().any(|t| t.name == name) {
                execute_tool(name, &args)
            } else {
                Err(format!("unknown tool: {name}"))
            };
            match done {
                Ok(out) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": out.to_string() }],
                        "isError": false
                    }
                }),
                Err(e) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": e }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {method}") }
        }),
    }
}

/// Builds a temporary MCP config JSON compatible with Claude Code (`--mcp-config`) and Codex/Gemini.
pub fn mcp_config_json(kedge_mcp_binary: &str) -> Value {
    json!({
        "mcpServers": {
            "kedge": {
                "command": kedge_mcp_binary,
                "args": []
            }
        }
    })
}
