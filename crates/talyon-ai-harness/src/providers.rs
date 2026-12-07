//! Multi-provider discovery and subscription catalog for desktop AI agents.
//!
//! Supports subscription-backed local CLIs (Claude Code, OpenAI Codex, Gemini CLI,
//! Grok CLI, GitHub Copilot, Cursor Agent), direct streaming APIs (xAI Grok,
//! OpenAI-compatible BYOK), and local zero-cost Ollama models.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    ClaudeCode,
    Codex,
    Grok,
    Gemini,
    Copilot,
    Cursor,
    Ollama,
    OpenAiCompat,
    KedgeLocal,
}

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::ClaudeCode => "claude_code",
            ProviderId::Codex => "codex",
            ProviderId::Grok => "grok",
            ProviderId::Gemini => "gemini",
            ProviderId::Copilot => "copilot",
            ProviderId::Cursor => "cursor",
            ProviderId::Ollama => "ollama",
            ProviderId::OpenAiCompat => "openai_compat",
            ProviderId::KedgeLocal => "kedge_local",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" | "claude-code" | "anthropic" => Some(Self::ClaudeCode),
            "codex" | "openai_codex" | "openai-codex" | "chatgpt" => Some(Self::Codex),
            "grok" | "xai" | "grok_xai" => Some(Self::Grok),
            "gemini" | "google" | "antigravity" => Some(Self::Gemini),
            "copilot" | "github_copilot" | "gh_copilot" => Some(Self::Copilot),
            "cursor" | "cursor_agent" | "cursor-agent" => Some(Self::Cursor),
            "ollama" | "local_llm" => Some(Self::Ollama),
            "openai_compat" | "openai" | "openrouter" | "byok" => Some(Self::OpenAiCompat),
            "kedge_local" | "local" => Some(Self::KedgeLocal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    SubscriptionCli,
    SubscriptionOrApiKey,
    ApiKey,
    LocalServer,
    BuiltIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    ReadySubscription,
    ReadyApiKey,
    ReadyLocal,
    NeedsLogin,
    NotInstalled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub context_window: u32,
    pub supports_reasoning: bool,
    pub supports_mcp: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub id: ProviderId,
    pub name: String,
    pub subtitle: String,
    pub auth_kind: AuthKind,
    pub status: ProviderStatus,
    pub cli_binary: Option<String>,
    pub detected_path: Option<String>,
    pub login_command: Option<String>,
    pub install_hint: String,
    pub api_base_url: Option<String>,
    pub default_model: String,
    pub models: Vec<ModelOption>,
    pub reasoning_efforts: Vec<String>,
    pub supports_mcp: bool,
    pub supports_streaming: bool,
}

/// Locates an executable in PATH or OS-standard user CLI folders (npm global, cargo, homebrew, ~/.local/bin).
pub fn find_cli(candidates: &[&str]) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();

    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        let h = PathBuf::from(home);
        dirs.push(h.join(".local").join("bin"));
        dirs.push(h.join(".cargo").join("bin"));
        dirs.push(h.join(".npm-global").join("bin"));
        dirs.push(h.join("AppData").join("Roaming").join("npm"));
        dirs.push(h.join("AppData").join("Local").join("Programs"));
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/usr/bin"));
    }

    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };

    for dir in dirs {
        for name in candidates {
            for ext in exts {
                let candidate = dir.join(format!("{name}{ext}"));
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn is_executable_file(p: &Path) -> bool {
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

fn has_nonempty_env(keys: &[&str]) -> bool {
    keys.iter()
        .any(|k| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty()))
}

fn has_file_in_home(rel_parts: &[&str]) -> bool {
    let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) else {
        return false;
    };
    let mut p = PathBuf::from(home);
    for part in rel_parts {
        p.push(part);
    }
    p.exists()
}

/// Discovers all installed subscription CLIs, API keys, and local engines.
pub fn discover_providers(vault_keys: &HashMap<ProviderId, String>) -> Vec<ProviderDescriptor> {
    let has_key = |id: ProviderId, env_keys: &[&str]| {
        vault_keys.get(&id).is_some_and(|v| !v.trim().is_empty()) || has_nonempty_env(env_keys)
    };

    let claude_path = find_cli(&["claude"]);
    let claude_has_creds = has_file_in_home(&[".claude", ".credentials.json"])
        || has_file_in_home(&[".claude.json"])
        || has_key(ProviderId::ClaudeCode, &["ANTHROPIC_API_KEY"]);
    let claude_status = match (&claude_path, claude_has_creds) {
        (Some(_), true) => ProviderStatus::ReadySubscription,
        (Some(_), false) => ProviderStatus::NeedsLogin,
        (None, _) => ProviderStatus::NotInstalled,
    };

    let codex_path = find_cli(&["codex"]);
    let codex_has_creds = has_file_in_home(&[".codex", "auth.json"])
        || has_key(ProviderId::Codex, &["OPENAI_API_KEY"]);
    let codex_status = match (&codex_path, codex_has_creds) {
        (Some(_), true) => ProviderStatus::ReadySubscription,
        (Some(_), false) => ProviderStatus::NeedsLogin,
        (None, _) => ProviderStatus::NotInstalled,
    };

    let grok_cli = find_cli(&["grok"]);
    let grok_has_key = has_key(ProviderId::Grok, &["XAI_API_KEY", "GROK_API_KEY"]);
    let grok_status = if grok_has_key {
        ProviderStatus::ReadyApiKey
    } else if grok_cli.is_some() {
        ProviderStatus::ReadySubscription
    } else {
        ProviderStatus::NeedsLogin
    };

    let gemini_path = find_cli(&["gemini"]);
    let gemini_has_creds = has_file_in_home(&[".gemini", "oauth_creds.json"])
        || has_file_in_home(&[".gemini", "settings.json"])
        || has_key(ProviderId::Gemini, &["GEMINI_API_KEY", "GOOGLE_API_KEY"]);
    let gemini_status = match (&gemini_path, gemini_has_creds) {
        (Some(_), true) => ProviderStatus::ReadySubscription,
        (Some(_), false) => ProviderStatus::NeedsLogin,
        (None, _) => ProviderStatus::NotInstalled,
    };

    let copilot_path = find_cli(&["copilot", "gh"]);
    let copilot_status = if copilot_path.is_some() {
        if has_file_in_home(&[".config", "gh", "hosts.yml"])
            || has_file_in_home(&["AppData", "Roaming", "GitHub CLI", "hosts.yml"])
            || has_nonempty_env(&["GITHUB_TOKEN", "GH_TOKEN"])
        {
            ProviderStatus::ReadySubscription
        } else {
            ProviderStatus::NeedsLogin
        }
    } else {
        ProviderStatus::NotInstalled
    };

    let cursor_path = find_cli(&["cursor-agent", "agent"]);
    let cursor_status = if cursor_path.is_some() {
        ProviderStatus::ReadySubscription
    } else {
        ProviderStatus::NotInstalled
    };

    let ollama_path = find_cli(&["ollama"]);
    let ollama_status = if ollama_path.is_some() {
        ProviderStatus::ReadyLocal
    } else {
        ProviderStatus::NotInstalled
    };

    let compat_status = if has_key(
        ProviderId::OpenAiCompat,
        &["OPENROUTER_API_KEY", "OPENAI_API_KEY"],
    ) {
        ProviderStatus::ReadyApiKey
    } else {
        ProviderStatus::NeedsLogin
    };

    vec![
        ProviderDescriptor {
            id: ProviderId::ClaudeCode,
            name: "Claude Code".into(),
            subtitle: "Uses your Anthropic Claude subscription via local CLI + MCP bridge".into(),
            auth_kind: AuthKind::SubscriptionCli,
            status: claude_status,
            cli_binary: Some("claude".into()),
            detected_path: claude_path.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("claude login".into()),
            install_hint: "npm install -g @anthropic-ai/claude-code && claude login".into(),
            api_base_url: None,
            default_model: "claude-sonnet-4-6".into(),
            models: vec![
                ModelOption {
                    id: "claude-opus-4-6".into(),
                    label: "Claude Opus 4.6".into(),
                    context_window: 1_000_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "claude-sonnet-4-6".into(),
                    label: "Claude Sonnet 4.6".into(),
                    context_window: 1_000_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "claude-haiku-4-5".into(),
                    label: "Claude Haiku 4.5".into(),
                    context_window: 200_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
            ],
            reasoning_efforts: vec!["low".into(), "medium".into(), "high".into(), "max".into()],
            supports_mcp: true,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::Codex,
            name: "OpenAI Codex".into(),
            subtitle: "Uses your ChatGPT Plus / Max subscription via local Codex CLI + MCP".into(),
            auth_kind: AuthKind::SubscriptionCli,
            status: codex_status,
            cli_binary: Some("codex".into()),
            detected_path: codex_path.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("codex login".into()),
            install_hint: "npm install -g @openai/codex && codex login".into(),
            api_base_url: None,
            default_model: "gpt-5.3-codex".into(),
            models: vec![
                ModelOption {
                    id: "gpt-5.3-codex".into(),
                    label: "GPT-5.3 Codex".into(),
                    context_window: 400_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "gpt-5.2-codex".into(),
                    label: "GPT-5.2 Codex".into(),
                    context_window: 256_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "o3".into(),
                    label: "OpenAI o3".into(),
                    context_window: 200_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "o4-mini".into(),
                    label: "OpenAI o4-mini".into(),
                    context_window: 200_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
            ],
            reasoning_efforts: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
            supports_mcp: true,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::Grok,
            name: "Grok (xAI)".into(),
            subtitle: "Direct xAI streaming API or local Grok CLI with Kedge trading tools".into(),
            auth_kind: AuthKind::SubscriptionOrApiKey,
            status: grok_status,
            cli_binary: Some("grok".into()),
            detected_path: grok_cli.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("Set XAI_API_KEY in Kedge Vault (console.x.ai)".into()),
            install_hint: "Add your xAI key in Kedge Settings or install grok CLI".into(),
            api_base_url: Some("https://api.x.ai/v1/chat/completions".into()),
            default_model: "grok-4".into(),
            models: vec![
                ModelOption {
                    id: "grok-4".into(),
                    label: "Grok 4".into(),
                    context_window: 256_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "grok-3".into(),
                    label: "Grok 3".into(),
                    context_window: 131_072,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "grok-3-mini".into(),
                    label: "Grok 3 Mini".into(),
                    context_window: 131_072,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "grok-code-fast-1".into(),
                    label: "Grok Code Fast".into(),
                    context_window: 256_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
            ],
            reasoning_efforts: vec!["low".into(), "high".into()],
            supports_mcp: true,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::Gemini,
            name: "Gemini CLI".into(),
            subtitle: "Uses your Google AI subscription via local Gemini CLI + MCP".into(),
            auth_kind: AuthKind::SubscriptionCli,
            status: gemini_status,
            cli_binary: Some("gemini".into()),
            detected_path: gemini_path.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("gemini".into()),
            install_hint: "npm install -g @google/gemini-cli && gemini".into(),
            api_base_url: None,
            default_model: "gemini-2.5-flash".into(),
            models: vec![
                ModelOption {
                    id: "gemini-2.5-exp".into(),
                    label: "Gemini 2.5 Flagship".into(),
                    context_window: 1_000_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "gemini-2.5-flash".into(),
                    label: "Gemini 2.5 Flash".into(),
                    context_window: 1_000_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
            ],
            reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
            supports_mcp: true,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::Copilot,
            name: "GitHub Copilot".into(),
            subtitle: "Uses your GitHub Copilot subscription via CLI".into(),
            auth_kind: AuthKind::SubscriptionCli,
            status: copilot_status,
            cli_binary: Some("copilot".into()),
            detected_path: copilot_path.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("gh auth login".into()),
            install_hint: "Install GitHub CLI (gh) & Copilot CLI, then run gh auth login".into(),
            api_base_url: None,
            default_model: "claude-sonnet-4.5".into(),
            models: vec![
                ModelOption {
                    id: "claude-sonnet-4.5".into(),
                    label: "Copilot · Sonnet 4.5".into(),
                    context_window: 200_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
                ModelOption {
                    id: "gpt-5".into(),
                    label: "Copilot · GPT-5".into(),
                    context_window: 256_000,
                    supports_reasoning: true,
                    supports_mcp: true,
                },
            ],
            reasoning_efforts: vec!["medium".into(), "high".into()],
            supports_mcp: true,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::Cursor,
            name: "Cursor Agent".into(),
            subtitle: "Uses your Cursor subscription via cursor-agent CLI".into(),
            auth_kind: AuthKind::SubscriptionCli,
            status: cursor_status,
            cli_binary: Some("cursor-agent".into()),
            detected_path: cursor_path.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("cursor-agent login".into()),
            install_hint: "Install cursor-agent CLI and sign in with your Cursor account".into(),
            api_base_url: None,
            default_model: "auto".into(),
            models: vec![ModelOption {
                id: "auto".into(),
                label: "Cursor Auto".into(),
                context_window: 200_000,
                supports_reasoning: true,
                supports_mcp: true,
            }],
            reasoning_efforts: vec!["medium".into(), "high".into()],
            supports_mcp: true,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::Ollama,
            name: "Ollama (Local)".into(),
            subtitle: "100% private on-device models with zero cloud fees".into(),
            auth_kind: AuthKind::LocalServer,
            status: ollama_status,
            cli_binary: Some("ollama".into()),
            detected_path: ollama_path.map(|p| p.to_string_lossy().into_owned()),
            login_command: Some("ollama pull qwen2.5-coder:14b".into()),
            install_hint: "Install Ollama from ollama.com and pull a local model".into(),
            api_base_url: Some("http://127.0.0.1:11434/api/chat".into()),
            default_model: "qwen2.5-coder:14b".into(),
            models: vec![
                ModelOption {
                    id: "qwen2.5-coder:14b".into(),
                    label: "Qwen 2.5 Coder 14B".into(),
                    context_window: 131_072,
                    supports_reasoning: false,
                    supports_mcp: false,
                },
                ModelOption {
                    id: "deepseek-r1:14b".into(),
                    label: "DeepSeek R1 14B".into(),
                    context_window: 65_536,
                    supports_reasoning: true,
                    supports_mcp: false,
                },
                ModelOption {
                    id: "llama3.3:70b".into(),
                    label: "Llama 3.3 70B".into(),
                    context_window: 131_072,
                    supports_reasoning: false,
                    supports_mcp: false,
                },
            ],
            reasoning_efforts: vec!["medium".into()],
            supports_mcp: false,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::OpenAiCompat,
            name: "OpenRouter / BYOK".into(),
            subtitle: "Any OpenAI-compatible API key (OpenRouter, OpenAI, DeepSeek, LM Studio)"
                .into(),
            auth_kind: AuthKind::ApiKey,
            status: compat_status,
            cli_binary: None,
            detected_path: None,
            login_command: Some("Set API key in Kedge Vault".into()),
            install_hint: "Provide an OpenRouter or OpenAI-compatible API key".into(),
            api_base_url: Some("https://openrouter.ai/api/v1/chat/completions".into()),
            default_model: "anthropic/claude-sonnet-4".into(),
            models: vec![
                ModelOption {
                    id: "anthropic/claude-sonnet-4".into(),
                    label: "OpenRouter · Claude Sonnet 4".into(),
                    context_window: 200_000,
                    supports_reasoning: true,
                    supports_mcp: false,
                },
                ModelOption {
                    id: "x-ai/grok-4".into(),
                    label: "OpenRouter · Grok 4".into(),
                    context_window: 256_000,
                    supports_reasoning: true,
                    supports_mcp: false,
                },
                ModelOption {
                    id: "openai/o3".into(),
                    label: "OpenRouter · o3".into(),
                    context_window: 200_000,
                    supports_reasoning: true,
                    supports_mcp: false,
                },
            ],
            reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
            supports_mcp: false,
            supports_streaming: true,
        },
        ProviderDescriptor {
            id: ProviderId::KedgeLocal,
            name: "Kedge Native Tools".into(),
            subtitle: "Instant zero-latency offline chart studies, Pine backtest & risk sizer"
                .into(),
            auth_kind: AuthKind::BuiltIn,
            status: ProviderStatus::ReadyLocal,
            cli_binary: None,
            detected_path: None,
            login_command: None,
            install_hint: "Always built into Kedge Desktop".into(),
            api_base_url: None,
            default_model: "kedge-tools-v1".into(),
            models: vec![ModelOption {
                id: "kedge-tools-v1".into(),
                label: "Kedge Deterministic Engine".into(),
                context_window: 128_000,
                supports_reasoning: false,
                supports_mcp: true,
            }],
            reasoning_efforts: vec![],
            supports_mcp: true,
            supports_streaming: true,
        },
    ]
}
