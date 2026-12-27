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

internal sealed record LocalChartAction(
    string Type,
    string Id,
    double Price,
    string Label,
    string ColorHex,
    bool Dashed = true);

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
    string Intent,
    List<LocalChartAction> ChartActions,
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
    private static JsonNode? _manifest;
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

                var loaded = 0;
                var routerRaw = await ReadOrFetchModelAsync(dir, manifest?["router"]?.GetValue<string>() ?? "nexus_router.json", "nexus_router.json");
                if (routerRaw is not null && CallEdge(new JsonObject { ["op"] = "load_router", ["router_json"] = routerRaw }) is not null) loaded++;

                var lmRaw = await ReadOrFetchModelAsync(dir, manifest?["trade_lm"]?.GetValue<string>() ?? "trade_lm.json", "trade_lm.json");
                if (lmRaw is not null) CallEdge(new JsonObject { ["op"] = "load_trade_lm", ["model_json"] = lmRaw });

                var intradayUrl = manifest?["nexus_edge"]?["intraday"]?["url"]?.GetValue<string>()
                    ?? manifest?["nexus_v92"]?["intraday"]?.GetValue<string>()
                    ?? "nexus_v92_intraday.json";
                var dailyUrl = manifest?["nexus_edge"]?["daily"]?["url"]?.GetValue<string>()
                    ?? manifest?["nexus_v92"]?["daily"]?.GetValue<string>()
                    ?? "nexus_v92_daily.json";

                var intraRaw = await ReadOrFetchModelAsync(dir, intradayUrl, "nexus_v92_intraday.json");
                if (intraRaw is not null && CallEdge(new JsonObject { ["op"] = "load_v9_model", ["track"] = "intraday", ["model_json"] = intraRaw }) is not null) loaded++;

                var dailyRaw = await ReadOrFetchModelAsync(dir, dailyUrl, "nexus_v92_daily.json");
                if (dailyRaw is not null && CallEdge(new JsonObject { ["op"] = "load_v9_model", ["track"] = "daily", ["model_json"] = dailyRaw }) is not null) loaded++;

                foreach (var kind in new[] { "macro_regime", "tilt_guard", "tail_risk", "exec_cost", "news_pulse" })
                {
                    var auxUrl = manifest?["non_decision_ai"]?[kind]?.GetValue<string>() ?? $"{kind}.json";
                    var auxRaw = await ReadOrFetchModelAsync(dir, auxUrl, $"{kind}.json");
                    if (auxRaw is not null) CallEdge(new JsonObject { ["op"] = "load_aux_model", ["kind"] = kind, ["model_json"] = auxRaw });
                }
                // Started offline: the next question tries again.
                _booted = loaded == 3;
                _manifest = manifest;
            }

            if (!string.IsNullOrWhiteSpace(symbol))
            {
                var norm = symbol.Trim().ToUpperInvariant();
                if (!LoadedMarkets.Contains(norm))
                {
                    var listed = AiCandles.Listed(_manifest, norm);
                    var done = listed == false;
                    if (listed == true)
                    {
                        var mRaw = await ReadOrFetchModelAsync(dir, $"markets/{norm}.json", $"markets/{norm}.json");
                        done = mRaw is not null && CallEdge(new JsonObject { ["op"] = "load_market_model", ["symbol"] = norm, ["model_json"] = mRaw }) is not null;
                    }
                    if (done) LoadedMarkets.Add(norm);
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
        var track = (tf is "D1" or "W1" or "MN1") ? "daily" : "intraday";

        await EnsureBootedAsync(sym);
        var usedChartBars = preloadedBars is { Count: >= 60 };
        var bars = usedChartBars ? FromChartBars(preloadedBars!) : await FetchBarsAsync(sym, tf);

        var hourUtc = DateTime.UtcNow.Hour + DateTime.UtcNow.Minute / 60.0;
        // No live VIX, yields, spread or trade history reach this: these are ordinary values that
        // keep the risk cap steady. They describe no real day, so they are never shown as a reading.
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
        var pTrim = (prompt ?? "").Trim();
        var isHeadline = AiCandles.IsHeadline(pTrim);
        var news = isHeadline ? CallEdge(new JsonObject { ["op"] = "score_news_pulse", ["headline"] = pTrim }) : null;

        // Symmetric Pre-Trade Margin Shield
        var eq = snap?.Equity is > 0 ? snap.Equity : (double?)null;
        var fm = snap?.MarginFree is >= 0 ? snap.MarginFree : (double?)null;
        var headroom = (eq is > 0 && fm is >= 0) ? Math.Clamp(fm.Value / eq.Value * 100.0, 0.0, 100.0) : (double?)null;
        var baseCap = eq is < 1000.0 ? 0.5 : eq is < 5000.0 ? 0.75 : 1.0;
        var mult = Math.Clamp(
            (tilt is not null ? J.D(tilt, "size_cap_mult") : 1.0) *
            (J.D(macro, "heat_multiplier") is > 0 ? J.D(macro, "heat_multiplier") : 1.0) *
            (J.D(tail, "portfolio_heat_scale") is > 0 ? J.D(tail, "portfolio_heat_scale") : 1.0),
            0.15, 1.25);
        var tiltLocked = tilt is not null && J.D(tilt, "size_cap_mult") <= 0;
        var maxSafe = tiltLocked || headroom is < 35.0 ? 0.0 : Math.Round(baseCap * mult, 2);
        string marginStatus, marginNote;
        if (tiltLocked)
        {
            marginStatus = "BLOCKED";
            marginNote = "Recent losses look like revenge trading. Take a break before any new trade.";
        }
        else if (headroom is < 35.0)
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
        var conf = 0.0;
        var expert = "trade_lm_edge";
        var testedModel = false;
        var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var closed = AiCandles.Closed(bars, tf, nowSec);
        var closedCount = closed.Count;
        if (closedCount >= 60)
        {
            var v9 = CallEdge(new JsonObject
            {
                ["op"] = "decide_v9_bars",
                ["symbol"] = sym,
                ["track"] = track,
                ["bars"] = closed.DeepClone(),
            });
            var routed = CallEdge(new JsonObject
            {
                ["op"] = "route_decide",
                ["symbol"] = sym,
                ["bars"] = closed,
                ["context"] = new JsonObject { ["equity"] = eq ?? 10000.0, ["lot_step"] = 0.01 },
            });
            testedModel = routed?["specialists"] is JsonArray votes && votes.Any(v =>
                v?["available"]?.GetValue<bool>() == true && J.S(v, "expert_name") != "abstain_cash");
            var rExpert = J.S(routed, "primary_expert");
            // The daily model speaks for a market whose own model is tested, on other candles.
            var provenElsewhere = !testedModel && routed?["specialists"] is JsonArray all && all.Any(v =>
                v?["evidence_pass"]?.GetValue<bool>() == true && J.S(v, "expert_name") != "abstain_cash");
            if (rExpert == "abstain_cash" && J.D(routed, "abstain_weight") >= 0.55 && !(v9 is not null && provenElsewhere))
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
        var held = AiCandles.OldPrices(bars, tf, nowSec) ?? (marginStatus == "BLOCKED" ? marginNote : null);
        var noView = closedCount < 60 ? $"I have only {closedCount} finished candles and need 60 to judge it."
            : expert == "abstain_cash" && testedModel ? "conditions are too poor for the tested models to call a direction."
            : expert == "abstain_cash" ? "no tested model covers this market or timeframe, so I can't call a direction."
            : conf <= 0 ? "the models could not run, so I can't call a direction."
            : null;
        if (held is not null || noView is not null) action = "WAIT";

        const string macroLabel = "not checked", tiltLabel = "not checked", tailLabel = "not checked", execLabel = "not checked";
        var newsLabel = news is not null ? $"{J.S(news, "sentiment")} · shock {Math.Round(J.D(news, "vol_shock_prob") * 100)}%" : null;

        var intent = ClassifyIntent(pTrim);
        var causal = ComputeCausalLevels(bars);
        var actions = new List<LocalChartAction>();
        if (intent == "clear_drawings")
        {
            actions.Add(new LocalChartAction("clear_ai_drawings", "ai-clear", 0, "", ""));
        }
        else if (intent == "draw_entry" && causal is not null && held is null)
        {
            actions.Add(new LocalChartAction("clear_ai_drawings", "ai-clear", 0, "", ""));
            if (action is "BUY" or "SELL")
            {
                var stopDist = causal.Atr14 * 1.25;
                var e = causal.LastClose;
                var sl = action == "BUY" ? e - stopDist : e + stopDist;
                var tp1 = action == "BUY" ? e + stopDist * 1.8 : e - stopDist * 1.8;
                var tp2 = action == "BUY" ? e + stopDist * 2.5 : e - stopDist * 2.5;
                actions.Add(new LocalChartAction("draw_hline", "ai-entry", e, $"AI {action} Entry {FmtPx(e)}", "#D9A441", false));
                actions.Add(new LocalChartAction("draw_hline", "ai-sl", sl, $"AI SL {FmtPx(sl)}", "#EC635E", true));
                actions.Add(new LocalChartAction("draw_hline", "ai-tp1", tp1, $"AI TP1 (1.8R) {FmtPx(tp1)}", "#3FBF7F", true));
                actions.Add(new LocalChartAction("draw_hline", "ai-tp2", tp2, $"AI TP2 (2.5R) {FmtPx(tp2)}", "#3FBF7F", true));
            }
            else
            {
                actions.Add(new LocalChartAction("draw_hline", "ai-long-trigger", causal.LongEntry, $"AI Long > {FmtPx(causal.LongEntry)} (TP {FmtPx(causal.LongTp1)})", "#3FBF7F", true));
                actions.Add(new LocalChartAction("draw_hline", "ai-long-sl", causal.LongSl, $"AI Long SL {FmtPx(causal.LongSl)}", "#D9A441", true));
                actions.Add(new LocalChartAction("draw_hline", "ai-short-trigger", causal.ShortEntry, $"AI Short < {FmtPx(causal.ShortEntry)} (TP {FmtPx(causal.ShortTp1)})", "#EC635E", true));
                actions.Add(new LocalChartAction("draw_hline", "ai-short-sl", causal.ShortSl, $"AI Short SL {FmtPx(causal.ShortSl)}", "#D9A441", true));
            }
        }
        else if (intent == "support_resistance" && causal is not null)
        {
            var res2 = Math.Max(causal.SwingHigh60, causal.SwingHigh20 + causal.Atr14 * 0.5);
            var sup2 = Math.Min(causal.SwingLow60, causal.SwingLow20 - causal.Atr14 * 0.5);
            actions.Add(new LocalChartAction("clear_ai_drawings", "ai-clear", 0, "", ""));
            actions.Add(new LocalChartAction("draw_hline", "ai-res-2", res2, $"AI Res 2 {FmtPx(res2)}", "#EC635E", true));
            actions.Add(new LocalChartAction("draw_hline", "ai-res-1", causal.SwingHigh20, $"AI Res 1 {FmtPx(causal.SwingHigh20)}", "#EC635E", false));
            actions.Add(new LocalChartAction("draw_hline", "ai-ema20", causal.Ema20, $"AI EMA20 {FmtPx(causal.Ema20)}", "#D9A441", true));
            actions.Add(new LocalChartAction("draw_hline", "ai-sup-1", causal.SwingLow20, $"AI Sup 1 {FmtPx(causal.SwingLow20)}", "#3FBF7F", false));
            actions.Add(new LocalChartAction("draw_hline", "ai-sup-2", sup2, $"AI Sup 2 {FmtPx(sup2)}", "#3FBF7F", true));
        }

        var confPct = (int)Math.Round(conf * 100);
        var waitWhy = noView is not null ? $": {noView.TrimEnd('.')}" : " (no direction is likely enough)";
        var trendDir = causal is not null && causal.LastClose >= causal.Ema20 ? "above" : "below";
        string groundedAnswer;
        if (intent == "clear_drawings")
        {
            groundedAnswer = $"Cleared all AI lines from your {sym} {tf} chart.";
        }
        else if (held is not null && (intent is "draw_entry" or "why_signal"))
        {
            groundedAnswer = $"WAIT on {sym} {tf}. {held}" + (intent == "draw_entry" ? " I have not drawn an entry." : "");
        }
        else if (intent == "draw_entry" && causal is not null)
        {
            if (action is "BUY" or "SELL")
            {
                var stopDist = causal.Atr14 * 1.25;
                var sl = action == "BUY" ? causal.LastClose - stopDist : causal.LastClose + stopDist;
                var tp1 = action == "BUY" ? causal.LastClose + stopDist * 1.8 : causal.LastClose - stopDist * 1.8;
                var tp2 = action == "BUY" ? causal.LastClose + stopDist * 2.5 : causal.LastClose - stopDist * 2.5;
                groundedAnswer = $"Drawn {action} plan on {sym} {tf}: Entry {FmtPx(causal.LastClose)}, SL {FmtPx(sl)} (1.25×ATR), TP1 {FmtPx(tp1)} (1.8R), TP2 {FmtPx(tp2)} (2.5R). Confidence {confPct}% via {expert}.";
            }
            else
            {
                groundedAnswer = $"Drawn conditional triggers on {sym} {tf}. Current signal is WAIT{waitWhy}. Watch Long breakout above {FmtPx(causal.LongEntry)} (SL {FmtPx(causal.LongSl)} · TP {FmtPx(causal.LongTp1)}) or Short breakdown below {FmtPx(causal.ShortEntry)} (SL {FmtPx(causal.ShortSl)} · TP {FmtPx(causal.ShortTp1)}).";
            }
        }
        else if (intent == "support_resistance" && causal is not null)
        {
            var res2 = Math.Max(causal.SwingHigh60, causal.SwingHigh20 + causal.Atr14 * 0.5);
            var sup2 = Math.Min(causal.SwingLow60, causal.SwingLow20 - causal.Atr14 * 0.5);
            groundedAnswer = $"Marked key {sym} {tf} structure on your chart: Resistance {FmtPx(causal.SwingHigh20)} & {FmtPx(res2)}, Support {FmtPx(causal.SwingLow20)} & {FmtPx(sup2)}. Price ({FmtPx(causal.LastClose)}) is {trendDir} EMA20 ({FmtPx(causal.Ema20)}).";
        }
        else if (intent == "sizing_risk")
        {
            var stopNote = causal is not null ? $" Current 1.25×ATR stop distance is {FmtPx(causal.Atr14 * 1.25)}." : "";
            groundedAnswer = eq.HasValue
                ? $"Margin Shield is {marginStatus} (safe cap {maxSafe:F2}% = ${eq.Value * (maxSafe / 100.0):F2} max risk on ${eq.Value:F0} equity).{stopNote}{AiCandles.SizeNote}"
                : $"Margin Shield is {marginStatus} with safe risk cap {maxSafe:F2}% per trade ({marginNote}).{stopNote}{AiCandles.SizeNote}";
        }
        else if (causal is not null && action == "WAIT")
        {
            groundedAnswer = $"{sym} {tf} is WAIT{waitWhy}. Price ({FmtPx(causal.LastClose)}) sits {trendDir} EMA20 ({FmtPx(causal.Ema20)}). Watch a break above {FmtPx(causal.LongEntry)} (Long) or below {FmtPx(causal.ShortEntry)} (Short) — click Draw levels to plot them.";
        }
        else if (causal is not null)
        {
            groundedAnswer = $"{action} bias on {sym} {tf} at {confPct}% via {expert}. Price is {trendDir} EMA20 ({FmtPx(causal.Ema20)}) with ATR14 {FmtPx(causal.Atr14)}.";
        }
        else
        {
            groundedAnswer = $"WAIT on {sym} {tf}: {noView ?? "I don't have enough price history to judge it."}";
        }

        // TradeLM is not asked for words here: on real headlines it wrote broken text such as
        // "ons and eng5 eng and engers", and no check on the words can make its claims true.
        var answer = groundedAnswer;

        var bullets = new List<string>
        {
            action == "WAIT"
                ? $"On-device verdict: WAIT on {sym} ({tf} · {track})."
                : $"On-device verdict: {action} on {sym} ({tf} · {track}) at {confPct}% via {expert}.",
            "Guards: Macro, Tilt, Tail, Exec and the news calendar not checked.",
        };
        if (causal is not null)
            bullets.Add($"Structure: Last {FmtPx(causal.LastClose)} · EMA20 {FmtPx(causal.Ema20)} · ATR14 {FmtPx(causal.Atr14)} · 20-bar range {FmtPx(causal.SwingLow20)}–{FmtPx(causal.SwingHigh20)}.");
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
            Intent: intent,
            ChartActions: actions,
            Answer: answer,
            Bullets: bullets);
    }

    private sealed record CausalBarLevels(
        double LastClose, double Atr14, double Ema20,
        double SwingHigh20, double SwingLow20, double SwingHigh60, double SwingLow60,
        double LongEntry, double LongSl, double LongTp1, double LongTp2,
        double ShortEntry, double ShortSl, double ShortTp1, double ShortTp2);

    private static string ClassifyIntent(string prompt)
    {
        // Whole words only: "plot" is not "lot", and "market" is not "mark".
        var chars = (prompt ?? "").ToLowerInvariant().Select(c => char.IsLetterOrDigit(c) || c is '&' or '/' ? c : ' ').ToArray();
        var p = " " + string.Join(' ', new string(chars).Split(' ', StringSplitOptions.RemoveEmptyEntries)) + " ";
        bool Has(params string[] keys) => keys.Any(k => p.Contains($" {k} ", StringComparison.Ordinal));
        if (Has("clear", "remove", "delete", "erase", "hide", "wipe") &&
            Has("line", "lines", "drawing", "drawings", "level", "levels", "zone", "zones", "ai", "clear chart", "clear the chart", "clear my chart"))
            return "clear_drawings";
        if (Has("support", "supports", "resistance", "resistances", "s&r", "s/r", "supply", "demand", "fvg", "fvgs", "key zone", "key zones", "key level", "key levels", "swing high", "swing highs", "swing low", "swing lows"))
            return "support_resistance";
        if (Has("draw", "mark", "plot", "put a line", "add a line")) return "draw_entry";
        if (Has("lot", "lots", "size", "sizing", "margin", "leverage", "how much", "risk per trade", "tilt")) return "sizing_risk";
        if (Has("go into", "go in", "get in", "where should i enter", "where to enter", "where do i enter", "entry", "entries", "trigger", "triggers", "stop loss", "take profit", "sl", "tp", "trade plan", "level", "levels"))
            return "draw_entry";
        var where = p.IndexOf(" where ", StringComparison.Ordinal);
        if (where >= 0 && p[(where + 7)..].Split(' ').Any(w => w is "enter" or "buy" or "sell" or "trade")) return "draw_entry";
        return "why_signal";
    }

    private static CausalBarLevels? ComputeCausalLevels(JsonArray bars)
    {
        if (bars.Count < 15) return null;
        var list = new List<(double H, double L, double C)>(bars.Count);
        foreach (var node in bars)
        {
            if (node is not JsonObject o) continue;
            var h = J.D(o, "high");
            var l = J.D(o, "low");
            var c = J.D(o, "close");
            if (c > 0 && double.IsFinite(c)) list.Add((h, l, c));
        }
        if (list.Count < 15) return null;
        var n = list.Count;
        var lastClose = list[^1].C;
        double trSum = 0; int trCnt = 0;
        for (var i = Math.Max(1, n - 14); i < n; i++)
        {
            var tr = Math.Max(list[i].H - list[i].L, Math.Max(Math.Abs(list[i].H - list[i - 1].C), Math.Abs(list[i].L - list[i - 1].C)));
            if (tr > 0 && double.IsFinite(tr)) { trSum += tr; trCnt++; }
        }
        var atr14 = trCnt > 0 ? trSum / trCnt : lastClose * 0.0025;
        var start60 = Math.Max(0, n - 60);
        const double alpha = 2.0 / 21.0;
        var ema20 = list[start60].C;
        for (var i = start60 + 1; i < n; i++) ema20 = alpha * list[i].C + (1.0 - alpha) * ema20;
        var start20 = Math.Max(0, n - 20);
        double sh20 = double.NegativeInfinity, sl20 = double.PositiveInfinity;
        for (var i = start20; i < n; i++) { sh20 = Math.Max(sh20, list[i].H); sl20 = Math.Min(sl20, list[i].L); }
        double sh60 = sh20, sl60 = sl20;
        for (var i = start60; i < n; i++) { sh60 = Math.Max(sh60, list[i].H); sl60 = Math.Min(sl60, list[i].L); }
        var stopDist = atr14 * 1.25;
        var longEntry = Math.Max(sh20, lastClose + atr14 * 0.35);
        var shortEntry = Math.Min(sl20, lastClose - atr14 * 0.35);
        return new CausalBarLevels(
            lastClose, atr14, ema20, sh20, sl20, sh60, sl60,
            longEntry, longEntry - stopDist, longEntry + stopDist * 1.8, longEntry + stopDist * 2.5,
            shortEntry, shortEntry + stopDist, shortEntry - stopDist * 1.8, shortEntry - stopDist * 2.5);
    }

    private static string FmtPx(double v) => AiCandles.Price(v);
}
