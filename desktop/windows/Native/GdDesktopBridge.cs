using System;
using System.Runtime.InteropServices;

namespace Kedge.Desktop.Windows.Native;

/// <summary>
/// 32-byte 16-byte-aligned instanced GPU primitive shared verbatim with Rust and `ChartShader.hlsl`.
/// </summary>
[StructLayout(LayoutKind.Sequential)]
internal struct GpuQuad
{
    public float X0;
    public float Y0;
    public float X1;
    public float Y1;
    public uint ColorRgba;
    public uint Kind;
    public float Thickness;
    public float Pad;
}

internal static partial class GdDesktopBridge
{
    private const string Lib = "talyon_desktop_ffi";

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    internal delegate void EventCallback(IntPtr eventJsonUtf8, IntPtr userData);

    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_info_json();
    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_brand_json();
    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_set_brand_json(string brandJson);
    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_last_error();
    [LibraryImport(Lib)] internal static partial void gd_desktop_string_free(IntPtr ptr);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_start(string configJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_start_demo(string dataDir);

    /// <summary>Everything the engine asks of an account this app speaks to: a request number and its JSON. Must return at once.</summary>
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    internal delegate void AskCallback(long id, IntPtr requestJsonUtf8);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gd_desktop_start_hosted([MarshalAs(UnmanagedType.LPUTF8Str)] string configJson, AskCallback ask);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_hosted_answer(long id, string replyJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_hosted_tick(string symbol, double bid, double ask, long timeMs);

    [LibraryImport(Lib)] internal static partial void gd_desktop_stop();
    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_status();

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_arm_with_biometric(int biometricVerified, string reason);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_disarm(string reason);

    [DllImport(Lib, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gd_desktop_subscribe_events(EventCallback? callback, IntPtr userData);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_compute_studies(string requestJson);

    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_study_catalogue();

    /// <summary>The Pine engine, in this process: what a script draws, and how it would have traded.</summary>
    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_pine_run(string requestJson);

    /// <summary>The market structure of a finished trade's candles, and the few marks that explain it.</summary>
    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_trade_review(string requestJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_pine_backtest(string requestJson);

    /// <summary>Pure-Rust on-device Edge AI (Nexus-MoE Router, Nexus v9.2/v10, 5 Non-Decision AI guards, TradeLM INT8).</summary>
    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_edge_ai(string requestJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_trade_preview(string requestJson);

    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_propguard_presets();
    [LibraryImport(Lib)] internal static partial IntPtr gd_desktop_atm_defaults_json();

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_scan_matrix_json(string inputsJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_eval_hotkey(string chordJson, int armed);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_workspace_link_update(string linkJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_workspace_link_get(string groupName);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial long gd_chart_create(string symbol, string timeframe, float widthPx, float heightPx, float dpiScale);

    [LibraryImport(Lib)] internal static partial void gd_chart_destroy(long chartId);

    [LibraryImport(Lib)]
    internal static partial int gd_chart_resize(long chartId, float widthPx, float heightPx, float dpiScale);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_chart_set_bars_json(long chartId, string barsJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_chart_set_studies_json(long chartId, string specsJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_chart_set_trade_lines_json(long chartId, string tradeLinesJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_chart_set_drawings_json(long chartId, string drawingsJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_chart_set_dom_json(long chartId, string domRowsJson, int showDock);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_chart_pointer_event(long chartId, string eventJson);

    /// <summary>Zero-readback Direct3D fast path: copies 32-byte GpuQuad instances straight into a mapped StructuredBuffer.</summary>
    [LibraryImport(Lib)]
    internal static unsafe partial int gd_chart_copy_quads(long chartId, GpuQuad* outQuads, nuint maxQuads);

    [LibraryImport(Lib)]
    internal static unsafe partial int gd_chart_render_rgba8(long chartId, byte* outBuf, nuint outCapacity);

    // ── Multi-Provider AI Subscription Harness (Claude Code, Codex, Grok, Gemini, Copilot, Cursor, Ollama) ──

    [LibraryImport(Lib)] internal static partial IntPtr gd_ai_discover_providers();
    [LibraryImport(Lib)] internal static partial IntPtr gd_ai_list_tools();
    [LibraryImport(Lib)] internal static partial IntPtr gd_ai_list_threads();

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_ai_set_api_key(string providerId, string apiKey, string customEndpoint);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_ai_create_thread(string reqJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_ai_fork_thread(string sourceThreadId, string newTitle);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_ai_send_turn(string threadId, string prompt, string contextJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_ai_poll_events(string threadId, long afterSeq);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_ai_run_tool(string threadId, string toolName, string argsJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_ai_respond_approval(string threadId, string approvalId, int approved);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_ai_cancel_turn(string threadId);

    // ── Structured Training Syllabus, Step 0 Safeguarding Gate & Position Sizing ──

    [LibraryImport(Lib)] internal static partial IntPtr gd_training_catalogue_json();

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_training_position_size_json(string requestJson);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_training_evaluate_risk_gate_json(string answersJson);

    // ── Cross-Platform Native Auto-Updater ──

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_check_update_json(string feedUrl, string currentVersion, ulong currentVersionCode);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr gd_desktop_download_update_json(string manifestJson, string destDir);

    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int gd_desktop_apply_update(string filePath, string installerType);

    internal static string TakeString(IntPtr ptr)
    {
        if (ptr == IntPtr.Zero) return string.Empty;
        try { return Marshal.PtrToStringUTF8(ptr) ?? string.Empty; }
        finally { gd_desktop_string_free(ptr); }
    }

    /// <summary>Whether this engine library was built to refuse every trade on a broker account.</summary>
    internal static bool BrokersViewOnly() =>
        System.Text.Json.Nodes.JsonNode.Parse(TakeString(gd_desktop_info_json()))?["brokers_view_only"]?.GetValue<bool>() == true;

    internal static string LastError() => TakeString(gd_desktop_last_error());
}
