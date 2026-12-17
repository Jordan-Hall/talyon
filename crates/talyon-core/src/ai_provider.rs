//! Provider-agnostic AI engine for Pine Script v5 generation/editing and
//! composable strategy authoring:
//!
//! - **Built-in offline** (`builtin`): instant deterministic composer
//!   (`gd-pine::generator` + `strategy_english::read`), $0/mo, zero network.
//! - **Bring Your Own Subscription / API Key (BYOK)**: OpenAI, Anthropic Claude,
//!   Google Gemini, or any Custom OpenAI-compatible endpoint (OpenRouter,
//!   DeepSeek, Groq, Ollama, LM Studio, or a local `llama-server` hosting
//!   open-weight models like Thinking Machines Lab's Inkling 2 Mini or Gemma 4).
//!
//! Every LLM-produced Pine script is compiled through `talyon_pine::check` and
//! every LLM-produced strategy is checked through `Strategy::validate`, with
//! up to two automatic error-feedback repair passes and a guaranteed verified
//! offline fallback so the user never receives broken code or invalid rules.

use std::fmt;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::rules::strategy::Strategy;

const MAX_REPAIR_ATTEMPTS: u8 = 2;
const REQUEST_TIMEOUT_SECS: u64 = 45;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    #[default]
    Builtin,
    OpenAi,
    Anthropic,
    Gemini,
    Custom,
}

impl AiProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AiProviderKind::Builtin => "builtin",
            AiProviderKind::OpenAi => "openai",
            AiProviderKind::Anthropic => "anthropic",
            AiProviderKind::Gemini => "gemini",
            AiProviderKind::Custom => "custom",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            AiProviderKind::Builtin => "offline-composer",
            AiProviderKind::OpenAi => "gpt-4.1-mini",
            AiProviderKind::Anthropic => "claude-sonnet-4-20250514",
            AiProviderKind::Gemini => "gemini-2.5-flash",
            AiProviderKind::Custom => "inkling-2-mini",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            AiProviderKind::Builtin => "",
            AiProviderKind::OpenAi => "https://api.openai.com/v1",
            AiProviderKind::Anthropic => "https://api.anthropic.com/v1",
            AiProviderKind::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            AiProviderKind::Custom => "http://127.0.0.1:11434/v1",
        }
    }
}

/// Caller-supplied BYOK settings. `api_key` is redacted in `Debug` output so
/// secrets never leak into logs.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AiProviderConfig {
    pub provider: AiProviderKind,
    pub model: String,
    pub base_url: String,
    pub api_key: String,
}

impl fmt::Debug for AiProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiProviderConfig")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field(
                "api_key",
                &if self.api_key.is_empty() {
                    "<empty>"
                } else {
                    "<redacted>"
                },
            )
            .finish()
    }
}

impl AiProviderConfig {
    pub fn resolved_model(&self) -> String {
        let m = self.model.trim();
        if m.is_empty() {
            self.provider.default_model().to_string()
        } else {
            m.to_string()
        }
    }

    pub fn resolved_base_url(&self) -> String {
        let u = self.base_url.trim().trim_end_matches('/');
        if u.is_empty() {
            self.provider.default_base_url().to_string()
        } else {
            u.to_string()
        }
    }

    pub fn is_external(&self) -> bool {
        match self.provider {
            AiProviderKind::Builtin => false,
            AiProviderKind::OpenAi | AiProviderKind::Anthropic | AiProviderKind::Gemini => {
                !self.api_key.trim().is_empty()
            }
            AiProviderKind::Custom => !self.resolved_base_url().is_empty(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.provider == AiProviderKind::Builtin {
            return Ok(());
        }
        let url = self.resolved_base_url();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("AI base URL must start with https:// or http://".into());
        }
        if matches!(
            self.provider,
            AiProviderKind::OpenAi | AiProviderKind::Anthropic | AiProviderKind::Gemini
        ) && self.api_key.trim().is_empty()
        {
            return Err(format!(
                "an API key is required for {}",
                self.provider.as_str()
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PineGenerateResponse {
    pub title: String,
    pub kind: String,
    pub summary: Vec<String>,
    pub notes: Vec<String>,
    pub source: String,
    pub verified: bool,
    pub engine: String,
    pub repair_attempts: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StrategyGenerateResponse {
    pub strategy: Option<Strategy>,
    pub summary: String,
    pub engine: String,
    pub repair_attempts: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiTestResponse {
    pub ok: bool,
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnDeviceModelOption {
    pub id: &'static str,
    pub name: &'static str,
    pub file_name: &'static str,
    pub approx_mb: u32,
    pub licence: &'static str,
    pub best_for: &'static str,
    pub runtime: &'static str,
}

/// Curated catalog of open-weight models for on-device phones (`llama.cpp` GGUF)
/// and local desktop/workstation servers (e.g. Inkling 2 Mini).
pub fn model_catalog() -> Value {
    let on_device = vec![
        OnDeviceModelOption {
            id: "gemma4-e2b",
            name: "Google Gemma 4 E2B (QAT Q4_K_M)",
            file_name: "gemma-4-E2B-it-Q4_K_M.gguf",
            approx_mb: 1450,
            licence: "Apache 2.0",
            best_for: "Balanced on-device coding, Pine Script & strict JSON (128K context)",
            runtime: "phone_llamacpp",
        },
        OnDeviceModelOption {
            id: "qwen25-coder-1.5b",
            name: "Qwen2.5-Coder 1.5B Instruct (Q4_K_M)",
            file_name: "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
            approx_mb: 986,
            licence: "Apache 2.0",
            best_for: "Fast Pine Script v5 generation on 4-6 GB RAM phones",
            runtime: "phone_llamacpp",
        },
        OnDeviceModelOption {
            id: "qwen25-coder-3b",
            name: "Qwen2.5-Coder 3B Instruct (Q4_K_M)",
            file_name: "qwen2.5-coder-3b-instruct-q4_k_m.gguf",
            approx_mb: 1930,
            licence: "Apache 2.0",
            best_for: "Highest-accuracy mobile Pine Script & strategy builder",
            runtime: "phone_llamacpp",
        },
        OnDeviceModelOption {
            id: "phi4-mini",
            name: "Microsoft Phi-4-mini 3.8B (Q4_K_M)",
            file_name: "Phi-4-mini-instruct-Q4_K_M.gguf",
            approx_mb: 2490,
            licence: "MIT",
            best_for: "Strong multi-step rule logic & JSON adherence (128K context)",
            runtime: "phone_llamacpp",
        },
        OnDeviceModelOption {
            id: "lfm25-350m",
            name: "Liquid LFM2.5 350M (Q4_K_M)",
            file_name: "LFM2.5-350M-Q4_K_M.gguf",
            approx_mb: 229,
            licence: "LFM Open License v1.0",
            best_for: "Ultra-lightweight legacy model for low-memory devices",
            runtime: "phone_llamacpp",
        },
        OnDeviceModelOption {
            id: "inkling-2-mini",
            name: "Thinking Machines Lab — Inkling 2 Mini",
            file_name: "inkling-2-mini-Q4_K_M.gguf",
            approx_mb: 20480,
            licence: "Apache 2.0",
            best_for: "Local desktop / 32 GB Mac server via Custom OpenAI-compatible URL",
            runtime: "local_server",
        },
    ];
    json!({
        "providers": [
            {"id": "builtin", "name": "Built-in Offline Composer", "default_model": "offline-composer", "needs_key": false, "needs_url": false},
            {"id": "openai", "name": "OpenAI (BYOK)", "default_model": "gpt-4.1-mini", "suggested_models": ["gpt-4.1-mini", "gpt-4.1", "o4-mini"], "needs_key": true, "needs_url": false},
            {"id": "anthropic", "name": "Anthropic Claude (BYOK)", "default_model": "claude-sonnet-4-20250514", "suggested_models": ["claude-sonnet-4-20250514", "claude-3-5-haiku-latest"], "needs_key": true, "needs_url": false},
            {"id": "gemini", "name": "Google Gemini (BYOK)", "default_model": "gemini-2.5-flash", "suggested_models": ["gemini-2.5-flash", "gemini-2.5-pro"], "needs_key": true, "needs_url": false},
            {"id": "custom", "name": "Custom / Local Server (OpenAI-compatible)", "default_model": "inkling-2-mini", "default_base_url": "http://127.0.0.1:11434/v1", "suggested_models": ["inkling-2-mini", "gemma4:e4b", "qwen2.5-coder:7b", "deepseek-chat"], "needs_key": false, "needs_url": true},
        ],
        "on_device_models": on_device,
    })
}

/// Extract clean Pine Script or JSON from an LLM response that may include
/// markdown fences or brief preamble.
pub fn extract_code_block(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        let body = after
            .split_once('\n')
            .map(|(_, rest)| rest)
            .unwrap_or(after);
        if let Some(end) = body.find("```") {
            return body[..end].trim().to_string();
        }
    }
    trimmed.to_string()
}

fn pine_system_prompt() -> &'static str {
    "You are an expert TradingView Pine Script v5 engineer for Gold Desk's built-in Pine compiler (gd-pine).
Output ONLY valid Pine Script v5 code (no markdown fences, no commentary).
Rules:
1. Always start with `//@version=5` followed by `strategy(\"...\", overlay=true)` or `indicator(\"...\", overlay=true)` (or `overlay=false` for oscillators).
2. Supported built-ins: `input.int`, `input.float`, `input.bool`, `input.timeframe`, `ta.ema`, `ta.sma`, `ta.wma`, `ta.rma`, `ta.atr`, `ta.rsi`, `ta.macd`, `ta.bb`, `ta.kc`, `ta.supertrend`, `ta.dmi`, `ta.vwap`, `ta.highest`, `ta.lowest`, `ta.crossover`, `ta.crossunder`, `ta.change`, `ta.stdev`, `ta.pivothigh`, `ta.pivotlow`, `request.security`, `math.abs`, `math.min`, `math.max`, `hour`, `plot`, `plotshape`, `hline`, `bgcolor`, `color.new`, `strategy.entry`, `strategy.exit`, `strategy.close`, `strategy.position_size`.
3. Avoid unsupported TradingView v6-only syntax, `array.new_*`, `table.new`, or `box.new` unless strictly needed; prefer `plot`, `plotshape`, `hline`, and `bgcolor` so every visual renders cleanly on mobile and web charts.
4. Use non-repainting higher-timeframe references (`[1]` shift when reading prior period highs/lows) and explicit stop/target management when writing strategies."
}

fn strategy_system_prompt() -> &'static str {
    "You convert a trader's plain-English strategy idea into a single JSON object matching Gold Desk's `Strategy` schema.
Output ONLY raw JSON (no markdown fences, no commentary).
Schema overview:
{
  \"name\": \"Short clear title\",
  \"timeframe\": \"M5\"|\"M15\"|\"M30\"|\"H1\"|\"H4\"|\"D1\",
  \"entry\":
    {\"kind\": \"structure_break\", \"kinds\": [\"bos\"|\"choch\"]}
    | {\"kind\": \"research\", \"model\": {\"setup\": \"liquidity_sweep\"|\"fvg_retest\"|\"trend_pullback\"|\"donchian_breakout\"|\"session_retest\"}}
    | {\"kind\": \"order_block\", \"fresh\": true}
    | {\"kind\": \"level_bounce\", \"min_touches\": 2}
    | {\"kind\": \"failed_break\"}
    | {\"kind\": \"level_cluster\"}
    | {\"kind\": \"ma_cross\", \"fast\": 9, \"slow\": 21},
  \"with_bias_only\": false,
  \"confirmations\": [
    {\"kind\": \"htf_bias\", \"timeframe\": \"H1\"|\"H4\"|\"D1\"},
    {\"kind\": \"candle\", \"pattern\": \"strong_close\"|\"pin_bar\"|\"engulfing\"},
    {\"kind\": \"away_from_level\", \"max_atr\": 0.5},
    {\"kind\": \"near_level\", \"max_atr\": 1.0, \"kinds\": [\"fvg\",\"period_levels\",\"sr_levels\",\"session\"]},
    {\"kind\": \"when_near\", \"zones\": [\"fvg\",\"period_levels\",\"sr_levels\",\"session\"], \"max_atr\": 1.0, \"require\": {\"kind\": \"candle\", \"pattern\": \"strong_close\"}},
    {\"kind\": \"any_of\", \"min_pass\": 1, \"checks\": [ ... ]}
  ],
  \"stop\": {\"mode\": \"structure_break\"|\"swing\"|\"last_swing\"|\"atr\"|\"pips\", \"pad_atr\": 0.25} (use {\"mode\":\"pips\",\"pips\":60.0} for fixed pip stops),
  \"tp_r\": 3.0,
  \"session\": {\"start_minute\": 480, \"end_minute\": 1020, \"days\": [true,true,true,true,true,false,false]},
  \"exits\": {\"breakeven_r\": 1.0, \"lock_r\": 0.05, \"trail_after_r\": 2.0, \"trail_atr\": 1.5, \"partials\": [{\"at_r\": 1.0, \"close_pct\": 50.0}], \"target_at_level\": false}
}
Never fabricate metrics. Keep nesting of when_near/any_of at most depth 2."
}

async fn call_llm(cfg: &AiProviderConfig, system: &str, user: &str) -> Result<String, String> {
    static LLM_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    cfg.validate()?;
    let client = LLM_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    });
    let model = cfg.resolved_model();
    let base = cfg.resolved_base_url();

    match cfg.provider {
        AiProviderKind::Builtin => Err("builtin provider does not call external HTTP".into()),
        AiProviderKind::OpenAi | AiProviderKind::Custom => {
            let url = format!("{base}/chat/completions");
            let mut req = client.post(&url).json(&json!({
                "model": model,
                "temperature": 0.15,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user}
                ]
            }));
            if !cfg.api_key.trim().is_empty() {
                req = req.bearer_auth(cfg.api_key.trim());
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("request failed: {e}"))?;
            let status = resp.status();
            let val: Value = resp
                .json()
                .await
                .map_err(|e| format!("invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                let msg = val
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("provider returned an error");
                return Err(format!("HTTP {status}: {msg}"));
            }
            val.pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| "empty completion from provider".into())
        }
        AiProviderKind::Anthropic => {
            let url = format!("{base}/messages");
            let resp = client
                .post(&url)
                .header("x-api-key", cfg.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": model,
                    "max_tokens": 2048,
                    "temperature": 0.15,
                    "system": system,
                    "messages": [{"role": "user", "content": user}]
                }))
                .send()
                .await
                .map_err(|e| format!("request failed: {e}"))?;
            let status = resp.status();
            let val: Value = resp
                .json()
                .await
                .map_err(|e| format!("invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                let msg = val
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Anthropic returned an error");
                return Err(format!("HTTP {status}: {msg}"));
            }
            val.pointer("/content/0/text")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| "empty completion from Anthropic".into())
        }
        AiProviderKind::Gemini => {
            let url = format!("{base}/models/{model}:generateContent");
            let resp = client
                .post(&url)
                .header("x-goog-api-key", cfg.api_key.trim())
                .json(&json!({
                    "systemInstruction": {"parts": [{"text": system}]},
                    "contents": [{"role": "user", "parts": [{"text": user}]}],
                    "generationConfig": {"temperature": 0.15, "maxOutputTokens": 2048}
                }))
                .send()
                .await
                .map_err(|e| format!("request failed: {e}"))?;
            let status = resp.status();
            let val: Value = resp
                .json()
                .await
                .map_err(|e| format!("invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                let msg = val
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Gemini returned an error");
                return Err(format!("HTTP {status}: {msg}"));
            }
            val.pointer("/candidates/0/content/parts/0/text")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| "empty completion from Gemini".into())
        }
    }
}

fn infer_pine_meta(source: &str, prompt: &str) -> (String, String) {
    let kind = if source.contains("strategy(") || source.contains("strategy.entry(") {
        "strategy".to_string()
    } else {
        "indicator".to_string()
    };
    let title = source
        .lines()
        .find_map(|l| {
            let t = l.trim();
            if t.starts_with("strategy(") || t.starts_with("indicator(") {
                let q1 = t.find('"')?;
                let rest = &t[q1 + 1..];
                let q2 = rest.find('"')?;
                let s = rest[..q2].trim();
                (!s.is_empty()).then(|| s.to_string())
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            let clean: String = prompt.trim().chars().take(48).collect();
            if clean.is_empty() {
                "Custom Pine Script".into()
            } else {
                clean
            }
        });
    (title, kind)
}

/// Generate or iteratively edit Pine Script v5 with BYOK + compiler-verified
/// auto-repair loop, falling back cleanly to the offline composer.
pub async fn generate_pine_with_ai(
    prompt: &str,
    current_source: Option<&str>,
    cfg: Option<&AiProviderConfig>,
) -> PineGenerateResponse {
    let prompt: String = prompt.chars().take(2_000).collect();
    if let Some(c) = cfg.filter(|c| c.is_external()) {
        let model = c.resolved_model();
        let engine = format!("byok:{}/{}", c.provider.as_str(), model);
        let mut user_msg = match current_source.map(str::trim).filter(|s| !s.is_empty()) {
            Some(existing) => format!(
                "Modify this existing Pine Script v5 according to the request.\n\nRequest:\n{prompt}\n\nExisting script:\n{existing}"
            ),
            None => format!("Write a complete Pine Script v5 script for:\n{prompt}"),
        };
        let mut last_err = String::new();
        for attempt in 0..=MAX_REPAIR_ATTEMPTS {
            match call_llm(c, pine_system_prompt(), &user_msg).await {
                Ok(raw) => {
                    let code = extract_code_block(&raw);
                    match talyon_pine::check(&code) {
                        Ok(()) => {
                            let (title, kind) = infer_pine_meta(&code, &prompt);
                            return PineGenerateResponse {
                                title,
                                kind,
                                summary: vec![format!(
                                    "Generated and compile-verified via {} ({} repair pass{}).",
                                    engine,
                                    attempt,
                                    if attempt == 1 { "" } else { "es" }
                                )],
                                notes: Vec::new(),
                                source: code,
                                verified: true,
                                engine,
                                repair_attempts: attempt,
                                fallback_reason: None,
                            };
                        }
                        Err(e) => {
                            last_err = format!("compiler error: {e}");
                            user_msg = format!(
                                "The Pine Script you produced failed gd-pine compilation with:\n{e}\n\nOriginal request:\n{prompt}\n\nPrevious script:\n{code}\n\nReturn ONLY the corrected, complete Pine Script v5 code."
                            );
                        }
                    }
                }
                Err(e) => {
                    last_err = e;
                    break;
                }
            }
        }
        let offline = talyon_pine::generate_pine(&prompt);
        return PineGenerateResponse {
            title: offline.title,
            kind: offline.kind,
            summary: offline.summary,
            notes: offline.notes,
            source: offline.source,
            verified: true,
            engine: "builtin:offline".into(),
            repair_attempts: MAX_REPAIR_ATTEMPTS,
            fallback_reason: Some(last_err),
        };
    }

    let offline = talyon_pine::generate_pine(&prompt);
    PineGenerateResponse {
        title: offline.title,
        kind: offline.kind,
        summary: offline.summary,
        notes: offline.notes,
        source: offline.source,
        verified: true,
        engine: "builtin:offline".into(),
        repair_attempts: 0,
        fallback_reason: None,
    }
}

/// Convert natural English into a validated `Strategy` via BYOK LLM + schema
/// auto-repair loop, falling back to the deterministic `strategy_english` reader.
pub async fn generate_strategy_with_ai(
    prompt: &str,
    cfg: Option<&AiProviderConfig>,
) -> StrategyGenerateResponse {
    let prompt: String = prompt.chars().take(2_000).collect();
    if let Some(c) = cfg.filter(|c| c.is_external()) {
        let model = c.resolved_model();
        let engine = format!("byok:{}/{}", c.provider.as_str(), model);
        let mut user_msg =
            format!("Convert this strategy description into valid Strategy JSON:\n{prompt}");
        let mut last_err = String::new();
        for attempt in 0..=MAX_REPAIR_ATTEMPTS {
            match call_llm(c, strategy_system_prompt(), &user_msg).await {
                Ok(raw) => {
                    let body = extract_code_block(&raw);
                    match serde_json::from_str::<Strategy>(&body) {
                        Ok(mut strat) => {
                            if strat.name.trim().is_empty() {
                                strat.name = prompt.chars().take(48).collect();
                            }
                            match strat.validate_plan() {
                                Ok(()) => {
                                    return StrategyGenerateResponse {
                                        summary: format!("Built and validated via {engine}."),
                                        strategy: Some(strat),
                                        engine,
                                        repair_attempts: attempt,
                                        fallback_reason: None,
                                    };
                                }
                                Err(e) => {
                                    last_err = format!("strategy validation: {e}");
                                    user_msg = format!(
                                        "That Strategy JSON failed validation: {e}\n\nOriginal request:\n{prompt}\n\nPrevious JSON:\n{body}\n\nReturn ONLY corrected Strategy JSON."
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            last_err = format!("invalid JSON: {e}");
                            user_msg = format!(
                                "That output could not be parsed as Strategy JSON: {e}\n\nOriginal request:\n{prompt}\n\nReturn ONLY valid Strategy JSON."
                            );
                        }
                    }
                }
                Err(e) => {
                    last_err = e;
                    break;
                }
            }
        }
        let offline = crate::strategy_english::read_strategy(&prompt);
        let summary = if !offline.read_back.is_empty() {
            offline.read_back.join(" · ")
        } else {
            "Could not build strategy; check your AI provider settings.".into()
        };
        return StrategyGenerateResponse {
            summary,
            strategy: offline.strategy,
            engine: "builtin:offline".into(),
            repair_attempts: MAX_REPAIR_ATTEMPTS,
            fallback_reason: Some(last_err),
        };
    }

    let offline = crate::strategy_english::read_strategy(&prompt);
    let summary = if !offline.read_back.is_empty() {
        offline.read_back.join(" · ")
    } else {
        "Try describing the entry, confirmation, and stop, or connect your own AI key in Settings."
            .into()
    };
    StrategyGenerateResponse {
        summary,
        strategy: offline.strategy,
        engine: "builtin:offline".into(),
        repair_attempts: 0,
        fallback_reason: None,
    }
}

/// Verify a BYOK provider configuration with a minimal ping.
pub async fn test_connection(cfg: &AiProviderConfig) -> AiTestResponse {
    let started = Instant::now();
    let provider = cfg.provider.as_str().to_string();
    let model = cfg.resolved_model();
    if cfg.provider == AiProviderKind::Builtin {
        return AiTestResponse {
            ok: true,
            provider,
            model,
            latency_ms: 0,
            error: None,
        };
    }
    match call_llm(cfg, "Reply with the single word OK.", "Ping").await {
        Ok(_) => AiTestResponse {
            ok: true,
            provider,
            model,
            latency_ms: started.elapsed().as_millis() as u64,
            error: None,
        },
        Err(e) => AiTestResponse {
            ok: false,
            provider,
            model,
            latency_ms: started.elapsed().as_millis() as u64,
            error: Some(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_api_key() {
        let cfg = AiProviderConfig {
            provider: AiProviderKind::OpenAi,
            model: "gpt-4.1-mini".into(),
            base_url: String::new(),
            api_key: "sk-super-secret-value".into(),
        };
        let s = format!("{cfg:?}");
        assert!(!s.contains("sk-super-secret-value"));
        assert!(s.contains("<redacted>"));
    }

    #[test]
    fn extract_code_block_strips_fences() {
        let fenced = "Here is your script:\n```pinescript\n//@version=5\nindicator(\"X\")\nplot(close)\n```\n";
        assert_eq!(
            extract_code_block(fenced),
            "//@version=5\nindicator(\"X\")\nplot(close)"
        );
    }

    #[test]
    fn validates_provider_urls_and_keys() {
        assert!(AiProviderConfig::default().validate().is_ok());
        assert!(
            AiProviderConfig {
                provider: AiProviderKind::OpenAi,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            AiProviderConfig {
                provider: AiProviderKind::Custom,
                base_url: "ftp://bad".into(),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            AiProviderConfig {
                provider: AiProviderKind::Custom,
                base_url: "http://127.0.0.1:8080/v1".into(),
                model: "inkling-2-mini".into(),
                api_key: String::new(),
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn catalog_contains_gemma4_qwen_phi4_and_inkling() {
        let cat = model_catalog();
        let ids: Vec<&str> = cat["on_device_models"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["id"].as_str())
            .collect();
        for expected in [
            "gemma4-e2b",
            "qwen25-coder-1.5b",
            "qwen25-coder-3b",
            "phi4-mini",
            "lfm25-350m",
            "inkling-2-mini",
        ] {
            assert!(ids.contains(&expected), "missing {expected}");
        }
    }

    #[tokio::test]
    async fn builtin_pine_and_strategy_generate_offline() {
        let pine = generate_pine_with_ai("Gold BOS with trend and 200 EMA", None, None).await;
        assert!(pine.verified);
        assert_eq!(pine.engine, "builtin:offline");
        assert!(talyon_pine::check(&pine.source).is_ok());

        let strat = generate_strategy_with_ai(
            "gold bos with trend wait for confirmation when near fvg or daily high",
            None,
        )
        .await;
        assert!(strat.strategy.is_some());
        assert_eq!(strat.engine, "builtin:offline");
    }
}
