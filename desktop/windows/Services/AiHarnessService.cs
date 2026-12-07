using System;
using System.Collections.Generic;
using System.Text.Json;
using Kedge.Desktop.Windows.Native;

namespace Kedge.Desktop.Windows.Services;

internal sealed record AiProviderInfo(
    string Id,
    string Name,
    string Subtitle,
    string Status,
    string DefaultModel,
    string LoginCommand,
    string InstallHint,
    List<string> Models);

/// <summary>
/// Native WinUI 3 service wrapper over Rust `gd-ai-harness` (subscription CLIs:
/// Claude Code, OpenAI Codex, Grok, Gemini CLI, GitHub Copilot, Cursor Agent, Ollama, BYOK).
/// </summary>
internal sealed class AiHarnessService
{
    public string ActiveThreadId { get; private set; } = string.Empty;
    public long LastEventSeq { get; private set; }

    public List<AiProviderInfo> DiscoverProviders()
    {
        var raw = GdDesktopBridge.TakeString(GdDesktopBridge.gd_ai_discover_providers());
        var list = new List<AiProviderInfo>();
        if (string.IsNullOrWhiteSpace(raw)) return list;
        using var doc = JsonDocument.Parse(raw);
        if (!doc.RootElement.TryGetProperty("providers", out var arr)) return list;
        foreach (var el in arr.EnumerateArray())
        {
            var models = new List<string>();
            if (el.TryGetProperty("models", out var mArr))
            {
                foreach (var m in mArr.EnumerateArray())
                {
                    if (m.TryGetProperty("id", out var idEl)) models.Add(idEl.GetString() ?? "");
                }
            }
            list.Add(new AiProviderInfo(
                Id: el.GetProperty("id").GetString() ?? "kedge_local",
                Name: el.GetProperty("name").GetString() ?? "AI",
                Subtitle: el.TryGetProperty("subtitle", out var s) ? s.GetString() ?? "" : "",
                Status: el.TryGetProperty("status", out var st) ? st.GetString() ?? "not_installed" : "not_installed",
                DefaultModel: el.TryGetProperty("default_model", out var dm) ? dm.GetString() ?? "" : "",
                LoginCommand: el.TryGetProperty("login_command", out var lc) && lc.ValueKind == JsonValueKind.String ? lc.GetString() ?? "" : "",
                InstallHint: el.TryGetProperty("install_hint", out var ih) ? ih.GetString() ?? "" : "",
                Models: models));
        }
        return list;
    }

    public string EnsureThread(string title, string providerId, string model, string mode)
    {
        var req = JsonSerializer.Serialize(new
        {
            title,
            provider = providerId,
            model,
            reasoning_effort = "high",
            mode
        });
        var raw = GdDesktopBridge.TakeString(GdDesktopBridge.gd_ai_create_thread(req));
        using var doc = JsonDocument.Parse(raw);
        if (doc.RootElement.TryGetProperty("id", out var idEl))
        {
            ActiveThreadId = idEl.GetString() ?? string.Empty;
            LastEventSeq = 0;
        }
        return ActiveThreadId;
    }

    public string ForkActiveThread(string branchTitle)
    {
        if (string.IsNullOrEmpty(ActiveThreadId)) return string.Empty;
        var raw = GdDesktopBridge.TakeString(GdDesktopBridge.gd_ai_fork_thread(ActiveThreadId, branchTitle));
        using var doc = JsonDocument.Parse(raw);
        if (doc.RootElement.TryGetProperty("id", out var idEl))
        {
            ActiveThreadId = idEl.GetString() ?? ActiveThreadId;
            LastEventSeq = 0;
        }
        return ActiveThreadId;
    }

    public string SendTurn(string prompt, string contextJson)
    {
        if (string.IsNullOrEmpty(ActiveThreadId)) return string.Empty;
        return GdDesktopBridge.TakeString(GdDesktopBridge.gd_ai_send_turn(ActiveThreadId, prompt, contextJson));
    }

    public string PollEventsJson()
    {
        if (string.IsNullOrEmpty(ActiveThreadId)) return "{\"events\":[]}";
        var raw = GdDesktopBridge.TakeString(GdDesktopBridge.gd_ai_poll_events(ActiveThreadId, LastEventSeq));
        if (string.IsNullOrWhiteSpace(raw)) return "{\"events\":[]}";
        using var doc = JsonDocument.Parse(raw);
        if (doc.RootElement.TryGetProperty("events", out var arr))
        {
            foreach (var ev in arr.EnumerateArray())
            {
                if (ev.TryGetProperty("seq", out var seqEl))
                {
                    var s = seqEl.GetInt64();
                    if (s > LastEventSeq) LastEventSeq = s;
                }
            }
        }
        return raw;
    }

    public string RespondApproval(string approvalId, bool approved) =>
        string.IsNullOrEmpty(ActiveThreadId)
            ? "{}"
            : GdDesktopBridge.TakeString(GdDesktopBridge.gd_ai_respond_approval(ActiveThreadId, approvalId, approved ? 1 : 0));

    public bool CancelActiveTurn() =>
        !string.IsNullOrEmpty(ActiveThreadId) && GdDesktopBridge.gd_ai_cancel_turn(ActiveThreadId) == 1;

    public bool SetApiKey(string providerId, string apiKey, string customEndpoint = "") =>
        GdDesktopBridge.gd_ai_set_api_key(providerId, apiKey, customEndpoint) == 1;
}
