using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Native;

namespace Kedge.Desktop.Windows.Services;

internal sealed record LocalAiVerdict(
    string Source,
    long LatencyMs,
    string Symbol,
    string Timeframe,
    string Track,
    string Action,
    double Confidence,
    string PrimaryExpert,
    string MarginStatus,
    string MarginNote,
    string MacroLabel,
    string TiltLabel,
    string TailLabel,
    string ExecLabel,
    string? NewsLabel,
    string Answer,
    List<string> Bullets);

/// <summary>
/// 100% on-device pure-Rust Edge AI runtime for Windows Desktop via `gd_edge_ai`
/// (Nexus-MoE Router, Nexus v9.2/v10 intraday/daily, 5 Non-Decision AI guards, TradeLM INT8).
/// Loads models from the bundled `models/` folder next to the executable (or caches once from the website).
/// </summary>
internal static class LocalEdgeAiService
{
    private static readonly SemaphoreSlim BootLock = new(1, 1);
    private static readonly HttpClient Http = new() { Timeout = TimeSpan.FromSeconds(15) };
    private static bool _booted;
    private static readonly HashSet<string> LoadedMarkets = new(StringComparer.OrdinalIgnoreCase);

    private static string ResolveModelsDir()
    {
        var bundled = Path.Combine(AppContext.BaseDirectory, "models");
        if (File.Exists(Path.Combine(bundled, "manifest.json"))) return bundled;
        var cached = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "Talyon",
            "models");
        Directory.CreateDirectory(cached);
        return cached;
    }

    private static async Task<string?> ReadOrFetchModelAsync(string dir, string relUrl, string fallbackName)
    {
        var trimmed = (relUrl ?? "").Trim().TrimStart('/');
        var rel = trimmed.StartsWith("models/", StringComparison.OrdinalIgnoreCase)
            ? trimmed["models/".Length..]
            : (string.IsNullOrWhiteSpace(trimmed) ? fallbackName : trimmed);
        var localPath = Path.Combine(dir, rel.Replace('/', Path.DirectorySeparatorChar));
        if (File.Exists(localPath)) return await File.ReadAllTextAsync(localPath);

        var siteBase = string.IsNullOrWhiteSpace(DesktopSession.Brand.WebsiteUrl)
            ? "https://talyontrading.com"
            : DesktopSession.Brand.WebsiteUrl.TrimEnd('/');
        try
        {
            var url = $"{siteBase}/models/{rel.Replace('\\', '/')}";
            var text = await Http.GetStringAsync(url);
            if (!string.IsNullOrWhiteSpace(text))
            {
                var parent = Path.GetDirectoryName(localPath);
                if (!string.IsNullOrEmpty(parent)) Directory.CreateDirectory(parent);
                await File.WriteAllTextAsync(localPath, text);
                return text;
            }
        }
        catch
        {
            // Offline or unavailable; continue with whatever models are present.
        }
        return null;
    }

    private static JsonNode? CallEdge(JsonObject req)
    {
        var raw = GdDesktopBridge.TakeString(GdDesktopBridge.gd_edge_ai(req.ToJsonString()));
        if (string.IsNullOrWhiteSpace(raw)) return null;
        var parsed = JsonNode.Parse(raw);
        if (parsed?["ok"]?.GetValue<bool>() != true) return null;
        return parsed["result"];
    }

    public static async Task EnsureBootedAsync(string? symbol = null)
    {
        var dir = ResolveModelsDir();
        await BootLock.WaitAsync();
        try
        {
            if (!_booted)
            {
                var manifestRaw = await ReadOrFetchModelAsync(dir, "manifest.json", "manifest.json");
                var manifest = string.IsNullOrWhiteSpace(manifestRaw) ? null : JsonNode.Parse(manifestRaw);

                var routerRaw = await ReadOrFetchModelAsync(dir, manifest?["router"]?.GetValue<string>() ?? "nexus_router.json", "nexus_router.json");
                if (routerRaw is not null) CallEdge(new JsonObject { ["op"] = "load_router", ["router_json"] = routerRaw });

                var lmRaw = await ReadOrFetchModelAsync(dir, manifest?["trade_lm"]?.GetValue<string>() ?? "trade_lm.json", "trade_lm.json");
                if (lmRaw is not null) CallEdge(new JsonObject { ["op"] = "load_trade_lm", ["model_json"] = lmRaw });

                var intradayUrl = manifest?["nexus_edge"]?["intraday"]?["url"]?.GetValue<string>()
                    ?? manifest?["nexus_v92"]?["intraday"]?.GetValue<string>()
                    ?? "nexus_v92_intraday.json";
                var dailyUrl = manifest?["nexus_edge"]?["daily"]?["url"]?.GetValue<string>()
                    ?? manifest?["nexus_v92"]?["daily"]?.GetValue<string>()
                    ?? "nexus_v92_daily.json";

                var intraRaw = await ReadOrFetchModelAsync(dir, intradayUrl, "nexus_v92_intraday.json");
                if (intraRaw is not null) CallEdge(new JsonObject { ["op"] = "load_v9_model", ["track"] = "intraday", ["model_json"] = intraRaw });

                var dailyRaw = await ReadOrFetchModelAsync(dir, dailyUrl, "nexus_v92_daily.json");
                if (dailyRaw is not null) CallEdge(new JsonObject { ["op"] = "load_v9_model", ["track"] = "daily", ["model_json"] = dailyRaw });

                foreach (var kind in new[] { "macro_regime", "tilt_guard", "tail_risk", "exec_cost", "news_pulse" })
                {
                    var auxUrl = manifest?["non_decision_ai"]?[kind]?.GetValue<string>() ?? $"{kind}.json";
                    var auxRaw = await ReadOrFetchModelAsync(dir, auxUrl, $"{kind}.json");
                    if (auxRaw is not null) CallEdge(new JsonObject { ["op"] = "load_aux_model", ["kind"] = kind, ["model_json"] = auxRaw });
                }
                _booted = true;
            }

            if (!string.IsNullOrWhiteSpace(symbol))
            {
                var norm = symbol.Trim().ToUpperInvariant();
                if (!LoadedMarkets.Contains(norm))
                {
                    var mRaw = await ReadOrFetchModelAsync(dir, $"markets/{norm}.json", $"markets/{norm}.json");
                    if (mRaw is not null) CallEdge(new JsonObject { ["op"] = "load_market_model", ["symbol"] = norm, ["model_json"] = mRaw });
                    LoadedMarkets.Add(norm);
                }
            }
        }
        finally
        {
            BootLock.Release();
        }
    }

    private static async Task<JsonArray> FetchBarsAsync(string symbol, string tf)
    {
        var hubBase = string.IsNullOrWhiteSpace(DesktopSession.Brand.HubUrl)
            ? "https://api.talyontrading.com"
            : DesktopSession.Brand.HubUrl.TrimEnd('/');
        try
        {
            if (DesktopSession.Account.Auth.SignedIn)
            {
                var node = await DesktopSession.Account.Hub.AskAsync(
                    HttpMethod.Get,
                    $"/v1/market/bars?symbol={Uri.EscapeDataString(symbol)}&tf={Uri.EscapeDataString(tf)}&count=240");
                if (node is JsonArray arr && arr.Count >= 60) return ToEdgeBars(arr);
            }
        }
        catch { /* try public bars below */ }

        try
        {
            var text = await Http.GetStringAsync($"{hubBase}/v1/public/market/bars?symbol={Uri.EscapeDataString(symbol)}&tf={Uri.EscapeDataString(tf)}&count=240");
            if (JsonNode.Parse(text) is JsonArray arr && arr.Count >= 60) return ToEdgeBars(arr);
        }
        catch { /* continue offline without bars */ }

        return new JsonArray();
    }

    private static JsonArray ToEdgeBars(JsonArray raw)
    {
        var outArr = new JsonArray();
        foreach (var item in raw)
        {
            if (item is not JsonObject o) continue;
            outArr.Add(new JsonObject
            {
                ["time"] = (long)J.D(o, "time"),
                ["open"] = J.D(o, "open"),
                ["high"] = J.D(o, "high"),
                ["low"] = J.D(o, "low"),
                ["close"] = J.D(o, "close"),
                ["volume"] = J.D(o, "volume"),
            });
        }
        return outArr;
    }

    private static JsonArray FromChartBars(IReadOnlyList<Bar> raw)
    {
        var outArr = new JsonArray();
        var start = Math.Max(0, raw.Count - 240);
        for (var i = start; i < raw.Count; i++)
        {
            var b = raw[i];
            outArr.Add(new JsonObject
            {
                ["time"] = b.Time,
                ["open"] = b.Open,
                ["high"] = b.High,
                ["low"] = b.Low,
                ["close"] = b.Close,
                ["volume"] = b.Volume,
            });
        }
        return outArr;
    }

    public static async Task<LocalAiVerdict> RouteLocalAsync(
        string symbol,
        string timeframe,
        string prompt,
        EngineSnapshot? snap,
        IReadOnlyList<Bar>? preloadedBars = null)
    {
        var sw = Stopwatch.StartNew();
        var sym = string.IsNullOrWhiteSpace(symbol) ? "XAUUSD" : symbol.Trim().ToUpperInvariant();
        var tf = string.IsNullOrWhiteSpace(timeframe) ? "M15" : timeframe.Trim().ToUpperInvariant();
        var track = (tf is "D1" or "W1") ? "daily" : "intraday";

        await EnsureBootedAsync(sym);
        var usedChartBars = preloadedBars is { Count: >= 60 };
        var bars = usedChartBars ? FromChartBars(preloadedBars!) : await FetchBarsAsync(sym, tf);

        var hourUtc = DateTime.UtcNow.Hour + DateTime.UtcNow.Minute / 60.0;
        var macro = CallEdge(new JsonObject
        {
            ["op"] = "evaluate_macro_regime",
            ["input"] = new JsonObject
            {
                ["vix_level"] = 17.0, ["vix_z60"] = 0.0, ["vix_chg5"] = 0.0,
                ["yield_curve_10y2y"] = 0.25, ["dgs10_chg20"] = 0.0, ["dgs2_chg20"] = 0.0,
                ["fed_minus_10y"] = 0.1, ["unemp_chg60"] = 0.0,
            }
        });
        var tilt = CallEdge(new JsonObject
        {
            ["op"] = "evaluate_tilt",
            ["input"] = new JsonObject
            {
                ["loss_streak"] = 0, ["mins_since_last_loss"] = 180.0, ["lot_escalation_ratio"] = 1.0,
                ["sl_widened_count"] = 0, ["trades_last_2h"] = 1, ["daily_dd_pct"] = 0.0,
                ["off_session"] = hourUtc >= 21.5 && hourUtc <= 22.5, ["recent_wr_10"] = 0.5,
            }
        });
        var tail = CallEdge(new JsonObject
        {
            ["op"] = "evaluate_tail_risk",
            ["input"] = new JsonObject
            {
                ["rv5"] = 0.14, ["rv20"] = 0.15, ["rv60"] = 0.15,
                ["corr_spy_qqq"] = 0.85, ["corr_spy_gld"] = 0.05, ["vix_level"] = 17.0,
                ["vix_chg5"] = 0.0, ["yield_curve_10y2y"] = 0.25, ["dd20_pct"] = 0.0,
            }
        });
        var exec = CallEdge(new JsonObject
        {
            ["op"] = "evaluate_exec_cost",
            ["input"] = new JsonObject
            {
                ["hour_utc"] = hourUtc, ["spread_to_atr"] = 0.08, ["bar_range_z"] = 0.0,
                ["vol_z"] = 0.0, ["tick_rate_z"] = 0.0, ["spread_z"] = 0.0, ["h1_range_z"] = 0.0,
            }
        });

        var pTrim = (prompt ?? "").Trim();
        var isHeadline = pTrim.Length >= 24 && (
            pTrim.Contains("fed", StringComparison.OrdinalIgnoreCase) ||
            pTrim.Contains("cpi", StringComparison.OrdinalIgnoreCase) ||
            pTrim.Contains("eps", StringComparison.OrdinalIgnoreCase) ||
            pTrim.Contains("fomc", StringComparison.OrdinalIgnoreCase) ||
            pTrim.Contains("rate", StringComparison.OrdinalIgnoreCase) ||
            pTrim.Contains("inflation", StringComparison.OrdinalIgnoreCase));
        var news = isHeadline ? CallEdge(new JsonObject { ["op"] = "score_news_pulse", ["headline"] = pTrim }) : null;

        // Symmetric Pre-Trade Margin Shield
        var eq = snap?.Equity is > 0 ? snap.Equity : (double?)null;
        var fm = snap?.MarginFree is >= 0 ? snap.MarginFree : (double?)null;
        var headroom = (eq is > 0 && fm is >= 0) ? Math.Clamp(fm.Value / eq.Value * 100.0, 0.0, 100.0) : (double?)null;
        var baseCap = eq is < 1000.0 ? 0.5 : eq is < 5000.0 ? 0.75 : 1.0;
        var mult = Math.Clamp(
            (J.D(tilt, "size_cap_mult") is > 0 ? J.D(tilt, "size_cap_mult") : 1.0) *
            (J.D(macro, "heat_multiplier") is > 0 ? J.D(macro, "heat_multiplier") : 1.0) *
            (J.D(tail, "portfolio_heat_scale") is > 0 ? J.D(tail, "portfolio_heat_scale") : 1.0),
            0.15, 1.25);
        var maxSafe = Math.Round(baseCap * mult, 2);
        string marginStatus, marginNote;
        if (headroom is < 35.0)
        {
            marginStatus = "BLOCKED";
            marginNote = $"Free margin headroom {headroom:F1}% (< 35%). Pre-trade Margin Shield blocks new risk.";
        }
        else if (headroom is < 60.0)
        {
            marginStatus = "CAUTION";
            marginNote = $"Margin headroom {headroom:F1}%. Cap risk at {maxSafe:F2}% per trade.";
        }
        else
        {
            marginStatus = "PASS";
            marginNote = headroom.HasValue
                ? $"Margin headroom {headroom:F1}% healthy. Safe risk cap: {maxSafe:F2}%."
                : $"Pre-trade Margin Shield active. Safe risk cap: {maxSafe:F2}%.";
        }

        var action = "WAIT";
        var conf = 0.5;
        var expert = "trade_lm_edge";
        if (bars.Count >= 60)
        {
            var v9 = CallEdge(new JsonObject
            {
                ["op"] = "decide_v9_bars",
                ["symbol"] = sym,
                ["track"] = track,
                ["bars"] = bars.DeepClone(),
            });
            var routed = CallEdge(new JsonObject
            {
                ["op"] = "route_decide",
                ["symbol"] = sym,
                ["bars"] = bars,
                ["context"] = new JsonObject { ["equity"] = eq ?? 10000.0, ["lot_step"] = 0.01 },
            });
            var rExpert = J.S(routed, "primary_expert");
            if (rExpert == "abstain_cash" && J.D(routed, "abstain_weight") >= 0.55)
            {
                action = "WAIT";
                conf = J.D(routed, "confidence");
                expert = "abstain_cash";
            }
            else if (v9 is not null)
            {
                action = J.S(v9, "action");
                conf = J.D(v9, "confidence");
                expert = J.S(v9, "model_name");
            }
            else if (routed is not null)
            {
                action = J.S(routed, "action");
                conf = J.D(routed, "confidence");
                expert = rExpert;
            }
        }
        if (marginStatus == "BLOCKED" || string.Equals(J.S(tilt, "level"), "block", StringComparison.OrdinalIgnoreCase))
            action = "WAIT";

        var macroLabel = macro is not null ? $"{J.S(macro, "regime")} (×{J.D(macro, "heat_multiplier"):F2})" : "—";
        var tiltLabel = tilt is not null ? $"{J.S(tilt, "level")} ({Math.Round(J.D(tilt, "tilt_prob") * 100)}%)" : "—";
        var tailLabel = tail is not null ? $"{Math.Round(J.D(tail, "tail_stress_prob") * 100)}% stress" : "—";
        var execLabel = exec is not null ? J.S(exec, "style") : "—";
        var newsLabel = news is not null ? $"{J.S(news, "sentiment")} · shock {Math.Round(J.D(news, "vol_shock_prob") * 100)}%" : null;

        var lmCtx = $"symbol {sym.ToLowerInvariant()} tf {tf.ToLowerInvariant()} track {track} action {action.ToLowerInvariant()} conf {Math.Round(conf * 100)}% expert {expert.ToLowerInvariant()} margin {marginStatus.ToLowerInvariant()}";
        var lmRes = CallEdge(new JsonObject
        {
            ["op"] = "chat_lm",
            ["prompt"] = string.IsNullOrWhiteSpace(pTrim) ? $"summarize {sym} {tf} setup and risk" : pTrim,
            ["context"] = lmCtx,
            ["max_tokens"] = 48,
        });
        var answer = J.S(lmRes, "reply");
        if (string.IsNullOrWhiteSpace(answer))
            answer = $"{action} on {sym} ({tf}) via {expert}. {marginNote}";

        var bullets = new List<string>
        {
            $"On-device verdict: {action} on {sym} ({tf} · {track}) at {Math.Round(conf * 100)}% via {expert}.",
            $"Guards: Macro {macroLabel} · Tilt {tiltLabel} · Tail {tailLabel} · Exec {execLabel}.",
        };
        if (newsLabel is not null) bullets.Add($"NewsPulse v2: {newsLabel}.");

        sw.Stop();
        return new LocalAiVerdict(
            Source: usedChartBars ? $"On-device Local · {bars.Count} live chart bars" : "On-device Local",
            LatencyMs: Math.Max(1, sw.ElapsedMilliseconds),
            Symbol: sym,
            Timeframe: tf,
            Track: track,
            Action: action,
            Confidence: conf,
            PrimaryExpert: expert,
            MarginStatus: marginStatus,
            MarginNote: marginNote,
            MacroLabel: macroLabel,
            TiltLabel: tiltLabel,
            TailLabel: tailLabel,
            ExecLabel: execLabel,
            NewsLabel: newsLabel,
            Answer: answer,
            Bullets: bullets);
    }
}
