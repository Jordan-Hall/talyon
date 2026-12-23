using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One thing to set in a strategy: where it is kept, how it is asked for, and what the engine takes it as when it is left out.</summary>
/// <param name="Omit">The engine leaves it out of its own file at the usual value, so this does too.</param>
public sealed record StrategyField(string Key, string Label, JsonNode Usual, double Min = 0, double Max = 1e9, bool Whole = false, bool Omit = false, (string Key, string Words)[]? Choices = null, string Line = "")
{
    public bool IsSwitch => Usual.GetValueKind() is JsonValueKind.True or JsonValueKind.False;
    public bool IsNumber => Usual.GetValueKind() == JsonValueKind.Number;
    public JsonNode Now(JsonObject doc) => doc[Key] ?? Usual;
    public string Words(JsonObject doc) => IsNumber ? StrategyDraft.Plain(ChartBox.Num(Now(doc)) ?? 0) : J.S(Now(doc));

    public void Set(JsonObject doc, JsonNode value)
    {
        if (Omit && (IsNumber ? ChartBox.Num(value) == ChartBox.Num(Usual) : JsonNode.DeepEquals(value, Usual))) doc.Remove(Key);
        else doc[Key] = value.DeepClone();
    }

    /// <summary>What was typed, or why it cannot be used.</summary>
    public (JsonNode? Value, string? Problem) Typed(string text)
    {
        if (OrderDraft.Typed(text) is not { } v || v < Min || v > Max || Whole && v != Math.Floor(v)) return (null, $"{Label}: {(Whole ? "a whole number" : "a number")}{(Max < 1e9 ? $" from {StrategyDraft.Plain(Min)} to {StrategyDraft.Plain(Max)}" : $" of {StrategyDraft.Plain(Min)} or more")}.");
        return (Whole ? JsonValue.Create((long)v) : JsonValue.Create(v), null);
    }
}

/// <summary>
/// The seven-step strategy builder without the screen: what there is to choose, its
/// words, and the edits (web/src/trading/strategy-builder.ts). An edit changes only its
/// own field, so what this app does not know about a strategy stays as it was. Whether a
/// strategy can run is the engine's to say (/strategies/check).
/// </summary>
public static class StrategyDraft
{
    public static readonly string[] Steps = { "Markets and timeframe", "Entry", "Confirmations", "Stop and target", "Exits", "Hours and risk", "Test and finish" };
    public const int MostTriggers = 5, MostChecks = 10;
    private static readonly (string, string)[] Anchors = { ("day", "Today's VWAP"), ("week", "This week's VWAP") };
    private static readonly (string, string)[] Averages = { ("sma", "Simple"), ("ema", "Exponential") };
    public static readonly (string Key, string Words)[] Frames = Timeframes.All.Select(t => (t, t)).ToArray();

    public static string Plain(double v) => v.ToString("0.#####", CultureInfo.InvariantCulture);
    private static JsonNode N(double v) => v == Math.Floor(v) ? JsonValue.Create((long)v) : JsonValue.Create(v);
    private static StrategyField Num(string key, string label, double usual, double min = 0, double max = 1e9, bool whole = false, bool omit = false, string line = "") => new(key, label, N(usual), min, max, whole, omit, Line: line);
    private static StrategyField Yes(string key, string label, bool usual) => new(key, label, JsonValue.Create(usual));
    private static StrategyField Pick(string key, string label, string usual, (string, string)[] choices, bool omit = false) => new(key, label, JsonValue.Create(usual), Omit: omit, Choices: choices);

    public static JsonObject New(string id, IEnumerable<string> markets) => new()
    {
        ["id"] = id, ["name"] = "New strategy", ["enabled"] = false, ["symbols"] = new JsonArray(markets.Select(m => (JsonNode?)m).ToArray()), ["timeframe"] = "M15", ["entry"] = Entry("structure_break"),
        ["with_bias_only"] = true, ["risk_pct"] = 0.5, ["stop"] = Stop("last_swing"), ["tp_r"] = 2, ["session"] = new JsonObject { ["start_minute"] = 0, ["end_minute"] = 0, ["days"] = new JsonArray(true, true, true, true, true, false, false) },
        ["max_positions"] = 1, ["cooldown_bars"] = 3, ["daily_loss_stop"] = 0,
    };

    // ── Entry ───────────────────────────────────────────────────────────────

    /// <summary>What a new trigger can be. "Main" ones can only come first.</summary>
    private static readonly (string Key, string Words, bool Main)[] Kinds =
    {
        ("structure_break", "Structure break", false), ("level_bounce", "Bounce off a level", false), ("trend_line_break", "Trend line break", false), ("research", "Chart setup", false), ("vwap", "VWAP", true),
        ("order_block", "Order block retest", false), ("ma_cross", "Moving averages cross", false), ("smt", "SMT divergence, forex and gold", false), ("double_pattern", "M and W, double top or bottom", true),
    };

    public static (string Key, string Words)[] Triggers(bool main, string now) => WithNow(Kinds.Where(k => main || !k.Main).Select(k => (k.Key, k.Words)), now, k => EntryName(k));

    public static readonly (string Key, string Words)[] Breaks = { ("bos", "Break of structure (BOS)"), ("choch", "Change of character (CHoCH)"), ("mss", "Market structure shift (MSS)") };
    private static readonly (string Key, string Words)[] Setups =
    {
        ("trend_pullback", "Pullback in a trend"), ("donchian_breakout", "Breakout of the recent range"), ("range_reversion", "Back into the range"), ("session_retest", "Session high or low retest"), ("fvg_retest", "Fair value gap retest"),
        ("ifvg_retest", "Inverse fair value gap retest"), ("rsi_pullback", "Sharp dip in a trend"), ("bollinger_squeeze", "Squeeze breakout"), ("inside_bar_breakout", "Inside bar breakout"), ("session_breakout", "Opening range breakout"),
        ("turn_of_month", "Turn of the month, daily indices"), ("ibs_reversion", "Close near the low, daily indices"),
    };

    /// <summary>The chart setups this strategy may pick. Two were only ever tested on the daily candles of stock indices.</summary>
    public static (string Key, string Words)[] SetupsFor(JsonObject s, string now) =>
        WithNow(Setups.Where(x => x.Key is not ("turn_of_month" or "ibs_reversion") || J.S(s, "timeframe") == "D1" && J.Words(s, "symbols") is { Count: > 0 } m && m.All(y => Markets.Kind(y) == "Indices")), now, SetupName);

    private static string SetupName(string key) => key == "liquidity_sweep" ? "Liquidity sweep" : Setups.FirstOrDefault(x => x.Key == key).Words ?? key.Replace('_', ' ');

    private static (string, string)[] WithNow(IEnumerable<(string Key, string Words)> offered, string now, Func<string, string> name)
    {
        var list = offered.ToList();
        if (now.Length > 0 && list.All(x => x.Key != now)) list.Add((now, name(now)));
        return list.ToArray();
    }

    private static string EntryName(string kind) => kind switch
    {
        "deterministic" => "Fixed model", "h1_breakout" => "Hourly breakout", "failed_break" => "Failed break of a previous high or low", "level_cluster" => "Level cluster reversal", "pine" => "Your Pine script",
        _ => Kinds.FirstOrDefault(k => k.Key == kind).Words ?? kind.Replace('_', ' '),
    };

    public static JsonObject Entry(string kind)
    {
        var e = new JsonObject { ["kind"] = kind };
        if (kind == "structure_break") e["kinds"] = new JsonArray("bos", "choch");
        if (kind == "research") e["model"] = new JsonObject { ["setup"] = "trend_pullback" };
        foreach (var f in EntryFields(kind)) e[f.Key] = f.Usual.DeepClone();
        if (kind == "vwap") { e["mode"] = "fade"; e["band"] = 2; }
        if (kind == "smt") e["inverted"] = true;
        if (kind == "double_pattern") e["pivot"] = 3;
        return e;
    }

    public static StrategyField[] EntryFields(string kind) => kind switch
    {
        "level_bounce" => new[] { Num("min_touches", "Touches the level needs", 2, 1, 50, true) },
        "trend_line_break" => new[] { Num("min_score", "Lowest trend line score", 0.5) },
        "vwap" => new[] { Pick("mode", "How", "pullback", new[] { ("pullback", "Pullback to VWAP, with the trend"), ("fade", "Fade a band, back to VWAP") }), Pick("anchor", "VWAP from", "day", Anchors), Num("band", "Band, in deviations from VWAP", 0, 0, 4) },
        "double_pattern" => new[]
        {
            Pick("way", "Way in", "break", new[] { ("second_top", "At the second top"), ("break", "On the break of the middle line"), ("retest", "On the retest of the middle line") }), Num("tolerance_atr", "Tops this close, in ATR", 0.3, 0.05, 3), Num("depth_atr", "Tops above the line, in ATR", 1, 0.2, 10),
            Num("lookback", "Second top within, candles", 60, 10, 500, true),
        },
        "ma_cross" => new[] { Num("fast", "Fast average, candles", 9, 1, 499, true), Pick("fast_ma", "Fast average", "ema", Averages), Num("slow", "Slow average, candles", 21, 2, 500, true), Pick("slow_ma", "Slow average", "ema", Averages), Yes("buy", "Take buys", true), Yes("sell", "Take sells", true) },
        "order_block" => new[] { Num("max_age", "Oldest block, candles", 120, 5, 2000, true), Num("pivot", "Swing size, candles each side", 2, 1, 20, true), Yes("fresh", "First return only", true) },
        "smt" => new[]
        {
            Pick("peer", "Compared with", "USDJPY", new[] { ("USDJPY", "USD/JPY"), ("GBPUSD", "GBP/USD"), ("USDCAD", "USD/CAD"), ("GBPJPY", "GBP/JPY"), ("DXY", "US dollar index") }), Num("lookback", "Swings within, candles", 20, 5, 200, true), Yes("inverted", "It normally moves the other way", false),
            Yes("require_full_engulfing", "Needs a full engulfing candle", true), Yes("two_swing_stop", "Stop beyond both swings", true), Yes("require_htf_irl", "Needs a gap on a bigger timeframe", true),
        },
        _ => Array.Empty<StrategyField>(),
    };

    public static StrategyField[] SetupFields(string setup) => setup switch
    {
        "rsi_pullback" => new[] { Num("slow", "Trend average, candles", 48, 13, 250, true), Num("rsi_period", "RSI length, candles", 2, 2, 50, true, true), Num("rsi_level", "Buy when RSI is under", 10, 1, 49, true, true, "Sells when it is over 100 minus this.") },
        "bollinger_squeeze" => new[] { Num("lookback", "Band length, candles", 20, 3, 200, true), Num("band_sd", "Band width, deviations", 2, 0.5, 4, omit: true), Num("squeeze_bars", "Narrowest of the last, candles", 120, 10, 250, true, true) },
        "inside_bar_breakout" => new[] { Num("fast", "Fast average, candles", 12, 2, 100, true), Num("slow", "Slow average, candles", 48, 3, 250, true) },
        "session_breakout" => new[] { Num("session_start_utc", "Opens at, minutes after midnight", 420, 0, 1439, true, line: "480 is 08:00."), Pick("session_zone", "On the clock of", "fixed", new[] { ("fixed", "UTC"), ("london", "London"), ("new_york", "New York") }, omit: true), Num("session_range_minutes", "Range length, minutes", 60, 5, 240, true) },
        "turn_of_month" or "ibs_reversion" => new[] { Num("slow", "Buy only above the average of, days", 48, 13, 250, true) },
        _ => Array.Empty<StrategyField>(),
    };

    /// <summary>Another chart setup, at the settings it was tested with. The one it already is stays as it is.</summary>
    public static void ChooseSetup(JsonObject entry, string setup)
    {
        if (entry["model"] is JsonObject had && (J.S(had, "setup") is { Length: > 0 } was ? was : "trend_pullback") == setup) return;
        var m = new JsonObject { ["setup"] = setup };
        void Put(params (string, JsonNode)[] all) { foreach (var (k, v) in all) m[k] = v; }
        if (setup == "rsi_pullback") Put(("slow", 200));
        if (setup == "bollinger_squeeze") Put(("lookback", 20));
        if (setup == "inside_bar_breakout") Put(("fast", 20), ("slow", 50));
        if (setup == "session_breakout") Put(("session_start_utc", 480), ("session_range_minutes", 60), ("session_zone", "london"));
        if (setup is "turn_of_month" or "ibs_reversion") Put(("slow", 200), ("long_only", true));
        entry["model"] = m;
    }

    public static List<JsonObject> AllTriggers(JsonObject s) => new[] { J.O(s, "entry") ?? new JsonObject() }.Concat(J.List(s, "also")).ToList();

    public static void SetTrigger(JsonObject s, int at, JsonObject entry)
    {
        if (at == 0) s["entry"] = entry;
        else ((JsonArray)s["also"]!)[at - 1] = entry;
    }

    public static void AddTrigger(JsonObject s)
    {
        if (s["also"] is not JsonArray also) s["also"] = also = new JsonArray();
        if (also.Count < MostTriggers - 1) also.Add(Entry("structure_break"));
    }

    public static void RemoveTrigger(JsonObject s, int at)
    {
        if (at < 1 || s["also"] is not JsonArray also || at > also.Count) return;
        also.RemoveAt(at - 1);
        if (also.Count > 0) return;
        foreach (var key in new[] { "also", "combine", "within_bars" }) s.Remove(key);
    }

    public static readonly StrategyField Combine = Pick("combine", "With more than one trigger", "all", new[] { ("all", "All of them"), ("any", "Any one of them") }, omit: true);
    public static readonly StrategyField Within = Num("within_bars", "All within, candles", 0, 0, 50, true, true, "0 or 1: all on the same candle.");

    public static string Words(JsonObject e)
    {
        var kind = J.S(e, "kind");
        string F(string key) => (EntryFields(kind).FirstOrDefault(f => f.Key == key) ?? Num(key, "", 0)).Words(e);
        string Chosen(string key) => EntryFields(kind).First(f => f.Key == key) is var f ? f.Choices!.FirstOrDefault(c => c.Key == f.Words(e)).Words ?? f.Words(e) : "";
        return kind switch
        {
            "structure_break" => $"Structure break ({(J.Words(e, "kinds") is { Count: > 0 } k ? string.Join(" or ", k.Select(x => x.ToLowerInvariant() == "choch" ? "CHoCH" : x.ToUpperInvariant())) : "any")})",
            "level_bounce" => $"Bounce off a level touched {F("min_touches")} times or more",
            "trend_line_break" => $"Trend line break (score {F("min_score")} or more)",
            "research" => $"Chart setup: {SetupName(J.S(J.O(e, "model"), "setup") is { Length: > 0 } s ? s : "trend_pullback")}",
            "vwap" => J.S(e, "mode") == "fade" ? $"VWAP fade from the {F("band")} deviation band ({(J.S(e, "anchor") == "week" ? "weekly" : "daily")}), back to VWAP"
                : $"Pullback to {(J.D(e, "band") > 0 ? $"the {F("band")} deviation band" : "VWAP")} ({(J.S(e, "anchor") == "week" ? "weekly" : "daily")}), with the trend",
            "order_block" => $"Order block retest (blocks up to {F("max_age")} candles old{(J.B(e, "fresh", true) ? ", first return only" : "")})",
            "double_pattern" => $"M and W, {Chosen("way").ToLowerInvariant()}",
            "ma_cross" => $"Averages cross: {Chosen("fast_ma").ToLowerInvariant()} {F("fast")} over {Chosen("slow_ma").ToLowerInvariant()} {F("slow")}, {(!J.B(e, "buy", true) ? "sells only" : !J.B(e, "sell", true) ? "buys only" : "buys and sells")}",
            "smt" => $"SMT divergence against {F("peer")} within {F("lookback")} candles",
            "" => "No trigger",
            _ => EntryName(kind),
        };
    }

    // ── Confirmations ───────────────────────────────────────────────────────

    public static readonly (string Key, string Words)[] Checks =
    {
        ("ema_trend", "Trend agrees"), ("rsi", "Momentum agrees"), ("atr_band", "Market moving enough"), ("htf_bias", "Bigger picture agrees"), ("near_level", "Near a zone"), ("away_from_level", "Room to run"), ("away_from_opposing_fvg", "Clear of an opposing gap"),
        ("candle", "Candle pattern"), ("vwap_side", "Right side of VWAP"), ("flow", "Order flow agrees"), ("volume", "Volume spike"), ("in_order_block", "In an order block"), ("rsi_divergence", "RSI divergence"), ("when_near", "Confirm when near a zone"), ("any_of", "Any of these"),
    };
    public static readonly (string Key, string Words)[] Zones = { ("period_levels", "Day, week or month level"), ("fvg", "Fair value gap"), ("sr_levels", "Support or resistance zone"), ("session", "Session high or low") };
    private static readonly (string, string)[] Patterns = { ("engulfing", "Engulfing"), ("full_engulfing", "Full engulfing, body and wick"), ("pin_bar", "Pin bar"), ("inside_bar_break", "Inside bar break"), ("strong_close", "Strong close") };

    /// <summary>Order flow is only read for Bitcoin: no other market here has it live.</summary>
    public static bool FlowAllowed(JsonObject s) => J.Words(s, "symbols") is { Count: > 0 } m && m.All(x => x.Trim().StartsWith("BTC", StringComparison.OrdinalIgnoreCase));
    public static (string Key, string Words)[] ChecksFor(JsonObject s, string now) => Checks.Where(c => c.Key != "flow" || now == "flow" || FlowAllowed(s)).ToArray();

    public static string Bigger(string timeframe)
    {
        var i = Timeframes.All.ToList().IndexOf(timeframe);
        return i < 0 ? "H4" : Timeframes.All[Math.Min(i + 2, Timeframes.All.Count - 1)];
    }

    public static StrategyField[] CheckFields(string kind, string timeframe)
    {
        var own = Frames.Prepend(("", $"The strategy's own ({timeframe})")).ToArray();
        return kind switch
        {
            "ema_trend" => new[] { Num("fast", "Fast average, candles", 20, 1, 499, true), Num("slow", "Slow average, candles", 50, 2, 500, true), Pick("timeframe", "On timeframe", "", own) },
            "rsi" => new[] { Num("period", "RSI length", 14, 2, 200, true), Num("min", "Lowest", 50, 0, 100), Num("max", "Highest", 80, 0, 100), Yes("mirror", "Mirror the band for sells", true) },
            "atr_band" => new[] { Num("period", "ATR length", 14, 1, 200, true), Num("min_pips", "At least, pips", 10), Num("max_pips", "At most, pips", 0, line: "0 is no limit.") },
            "htf_bias" => new[] { Pick("timeframe", "Bigger timeframe", Bigger(timeframe), Frames) },
            "near_level" => new[] { Pick("levels", "Zone", "period_levels", Zones), Num("max_atr", "Within, in ATR", 0.5, 0, 20) },
            "away_from_level" => new[] { Num("max_atr", "No level within, in ATR", 1, 0, 20) },
            "away_from_opposing_fvg" => new[] { Num("max_atr", "No opposing gap within, in ATR", 1.5, 0, 20), Pick("timeframe", "Also look on", Bigger(timeframe), own) },
            "candle" => new[] { Pick("pattern", "Pattern", "engulfing", Patterns) },
            "vwap_side" => new[] { Pick("anchor", "VWAP from", "day", Anchors) },
            "flow" => new[] { Num("bars", "Candles to add up", 3, 1, Math.Clamp(86_400 / Timeframes.Seconds(timeframe), 1, 50), true, line: "Reads live Bitcoin buying and selling. Without it the strategy is switched off and you are told. Tests estimate it from volume.") },
            "volume" => new[] { Num("min", "At least, times the average", 1.5, 1, 10), Num("lookback", "Average of, candles", 20, 5, 200, true) },
            "in_order_block" => new[] { Num("max_age", "Oldest block, candles", 120, 5, 2000, true), Num("pivot", "Swing size, candles each side", 2, 1, 20, true) },
            "rsi_divergence" => new[] { Num("period", "RSI length", 14, 2, 100, true), Num("recent", "Latest high within, candles", 10, 1, 100, true), Num("lookback", "Against the candles before", 40, 10, 300, true) },
            "when_near" => new[] { Num("max_atr", "Counts as near within, in ATR", 0.75, 0.1, 20) },
            "any_of" => new[] { Num("min_pass", "How many must agree", 1, 1, 10, true) },
            _ => Array.Empty<StrategyField>(),
        };
    }

    public static JsonObject Check(string kind, string timeframe)
    {
        var c = new JsonObject { ["kind"] = kind };
        foreach (var f in CheckFields(kind, timeframe)) c[f.Key] = f.Usual.DeepClone();
        if (kind == "when_near") { c["zones"] = new JsonArray("period_levels", "fvg"); c["require"] = new JsonObject { ["kind"] = "candle", ["pattern"] = "strong_close" }; }
        if (kind == "any_of") c["checks"] = new JsonArray(new JsonObject { ["kind"] = "candle", ["pattern"] = "strong_close" }, new JsonObject { ["kind"] = "candle", ["pattern"] = "engulfing" });
        return c;
    }

    public static void SetChecks(JsonObject s, IEnumerable<JsonObject> checks)
    {
        var list = checks.Select(c => (JsonNode?)c.DeepClone()).ToArray();
        if (list.Length == 0) s.Remove("confirmations");
        else s["confirmations"] = new JsonArray(list);
    }

    public static string CheckWords(JsonObject c, string timeframe)
    {
        var kind = J.S(c, "kind");
        var name = Checks.FirstOrDefault(k => k.Key == kind).Words ?? kind.Replace('_', ' ');
        if (kind == "any_of") return $"Any {J.N(c, "min_pass") ?? 1} of: {string.Join(" or ", J.List(c, "checks").Select(x => CheckWords(x, timeframe)))}";
        if (kind == "when_near") return $"When within {Plain(J.N(c, "max_atr") ?? 0.75)} ATR of a {string.Join(" or ", J.Words(c, "zones").Select(z => (Zones.FirstOrDefault(x => x.Key == z).Words ?? z).ToLowerInvariant()))}: {(J.O(c, "require") is { } r ? CheckWords(r, timeframe) : "nothing more")}";
        string F(string key) => CheckFields(kind, timeframe).First(f => f.Key == key).Words(c);
        string Chosen(string key) => CheckFields(kind, timeframe).First(f => f.Key == key).Choices!.FirstOrDefault(x => x.Key == F(key)).Words?.ToLowerInvariant() ?? F(key);
        var more = kind switch
        {
            "ema_trend" => $"EMA {F("fast")} over {F("slow")} on {(F("timeframe") is { Length: > 0 } t ? t : timeframe)}", "rsi" => $"RSI {F("period")} between {F("min")} and {F("max")}{(J.B(c, "mirror", true) ? ", mirrored for sells" : "")}",
            "atr_band" => $"ATR {F("period")}{(J.D(c, "min_pips") > 0 ? $", at least {F("min_pips")} pips" : "")}{(J.D(c, "max_pips") > 0 ? $", at most {F("max_pips")} pips" : "")}", "htf_bias" => F("timeframe"),
            "near_level" => $"a {Chosen("levels")} within {F("max_atr")} ATR", "away_from_level" or "away_from_opposing_fvg" => $"none within {F("max_atr")} ATR", "candle" => Chosen("pattern"), "vwap_side" => J.S(c, "anchor") == "week" ? "weekly" : "daily",
            "flow" => $"last {F("bars")} candles", "volume" => $"{F("min")} times the {F("lookback")}-candle average", "in_order_block" => $"up to {F("max_age")} candles old", "rsi_divergence" => $"RSI {F("period")}", _ => "",
        };
        return more.Length > 0 ? $"{name} ({more})" : name;
    }

    // ── Stop and target ─────────────────────────────────────────────────────

    public static readonly (string Key, string Words)[] Stops = { ("atr", "A number of ATR away"), ("pips", "A number of pips away"), ("last_swing", "Behind the signal candle"), ("swing", "Beyond the last swing"), ("level", "Beyond the nearest level"), ("structure_break", "Beyond the swing before the break") };
    public static readonly (string Key, string Words)[] Levels = { ("sr", "Support and resistance"), ("period", "Day, week and month levels"), ("session", "Session highs and lows"), ("swing", "Swing highs and lows"), ("fvg", "Fair value gaps") };
    public static readonly string[] StopLevels = { "sr", "period", "session" }, TargetLevels = { "sr", "period", "session", "swing" };

    public static StrategyField[] StopFields(string mode)
    {
        var band = new[] { Num("min_stop_atr", "Shortest stop, in ATR", 0.25, 0, 50), Num("max_stop_atr", "Longest stop, in ATR", 6, 0, 50) };
        var pads = new[] { Num("pad_atr", "Room beyond it, in ATR", 0.1, 0, 5), Num("pad_pips", "Room beyond it, in pips", 0) };
        return mode switch
        {
            "atr" => new[] { Num("multiple", "Distance, in ATR", 1.5, 0.01) }, "pips" => new[] { Num("pips", "Distance, in pips", 20, 0.01) }, "level" => pads.Concat(band).ToArray(),
            "swing" or "structure_break" => pads.Append(Num("lookback", "Look back, candles", mode == "swing" ? 48 : 120, 1, 1000, true)).Concat(band).ToArray(), _ => new[] { Num("pad_atr", "Room beyond the candle, in ATR", 0.25) },
        };
    }

    public static JsonObject Stop(string mode)
    {
        var s = new JsonObject { ["mode"] = mode };
        if (mode == "level") s["kinds"] = Strings(StopLevels);
        foreach (var f in StopFields(mode)) s[f.Key] = f.Usual.DeepClone();
        return s;
    }

    public static JsonArray Strings(IEnumerable<string> all) => new(all.Select(x => (JsonNode?)x).ToArray());

    public static bool AtNextLevel(JsonObject s) => J.S(J.O(s, "target"), "mode") == "next_level";
    public static readonly StrategyField[] TargetFields = { Num("min_r", "At least this many times the risk away", 1, 0, 20), Num("buffer_atr", "Short of the level by, in ATR", 0.1, 0, 5), Num("fallback_r", "When no level fits, times the risk", 0, 0, 20, line: "0 skips the trade.") };

    public static void ChooseTarget(JsonObject s, bool nextLevel)
    {
        if (AtNextLevel(s) == nextLevel) return;
        if (nextLevel) s["target"] = new JsonObject { ["mode"] = "next_level", ["kinds"] = Strings(TargetLevels), ["min_r"] = 1, ["buffer_atr"] = 0.1, ["buffer_pips"] = 0, ["fallback_r"] = 0 };
        else s.Remove("target");
    }

    private static bool FixedTarget(JsonObject s) => J.S(J.O(s, "target"), "mode") == "r_multiple";
    public static double TargetR(JsonObject s) => FixedTarget(s) ? J.N(J.O(s, "target"), "r") ?? 2 : J.D(s, "tp_r");
    public static void SetTargetR(JsonObject s, double r)
    {
        if (FixedTarget(s)) J.O(s, "target")!["r"] = N(r);
        else s["tp_r"] = N(r);
    }

    /// <summary>Where an entry aims by itself when no target is set, or null when one has to be.</summary>
    public static string? OwnAim(JsonObject s)
    {
        var e = J.O(s, "entry");
        if (J.O(s, "target") is not null || J.S(s, "combine") == "any" && J.List(s, "also").Count > 0) return null;
        return J.S(e, "kind") switch
        {
            "failed_break" => J.S(e, "aim") == "mid" ? "the middle of the broken range" : "the other end of the broken range", "level_cluster" => J.S(e, "aim") == "next_line" ? "the next line" : "the next cluster, else the next line",
            "double_pattern" => J.S(e, "way") == "second_top" ? "the middle line" : "the pattern’s height", "vwap" when J.S(e, "mode") == "fade" => "VWAP", _ => null,
        };
    }

    private static string LevelWords(JsonNode? on, string[] usual) => string.Join(", ", (J.Words(on, "kinds") is { Count: > 0 } k ? k : usual.ToList()).Select(x => (Levels.FirstOrDefault(l => l.Key == x).Words ?? x).ToLowerInvariant()));

    public static string StopWords(JsonObject s)
    {
        var stop = J.O(s, "stop") ?? new JsonObject();
        var mode = J.S(stop, "mode") is { Length: > 0 } m ? m : "last_swing";
        string F(string key) => StopFields(mode).First(f => f.Key == key).Words(stop);
        string Pad() => $"with {F("pad_atr")} ATR{(J.D(stop, "pad_pips") > 0 ? $" and {F("pad_pips")} pips" : "")} of room";
        return mode switch
        {
            "atr" => $"Stop {F("multiple")} ATR away", "pips" => $"Stop {F("pips")} pips away", "last_swing" => $"Stop behind the signal candle, with {F("pad_atr")} ATR of room", "swing" => $"Stop beyond the last swing within {F("lookback")} candles, {Pad()}",
            "level" => $"Stop beyond the nearest of: {LevelWords(stop, StopLevels)}, {Pad()}", "structure_break" => $"Stop beyond the swing before the break, {Pad()}", _ => $"Stop: {mode.Replace('_', ' ')}",
        };
    }

    public static string TargetWords(JsonObject s)
    {
        if (AtNextLevel(s))
        {
            var t = J.O(s, "target");
            return $"target at the next of: {LevelWords(t, TargetLevels)}, at least {Plain(J.N(t, "min_r") ?? 1)}R away{(J.D(t, "fallback_r") > 0 ? $", else {Plain(J.D(t, "fallback_r"))}R" : ", else no trade")}";
        }
        var r = TargetR(s);
        return r <= 0 && OwnAim(s) is { } own ? $"target {own}" : $"target {Plain(r > 0 ? r : 6)}R";
    }

    // ── Exits ───────────────────────────────────────────────────────────────

    /// <summary>One way a strategy manages its own trades. <paramref name="Key"/> is what turns it on, at <paramref name="On"/>.</summary>
    public sealed record Exit(string Key, string Label, string Line, double On, bool Drop, params StrategyField[] Fields);

    private static readonly (string Key, JsonNode Value)[] ExitUsual = { ("breakeven_r", 0), ("lock_r", 0.05), ("trail_after_r", 0), ("trail_atr", 1), ("target_at_level", false), ("level_min_r", 0.5), ("level_buffer_atr", 0.1) };

    public static readonly Exit[] Exits =
    {
        new("breakeven_r", "Move the stop to breakeven", "Moves the stop to the entry, plus a little, once the trade is ahead.", 1, false, Num("breakeven_r", "At, times the risk", 1, 0.01, 20), Num("lock_r", "Keep, times the risk", 0.05, 0, 20)),
        new("trail_after_r", "Trail the stop", "Follows price once the trade is ahead. It only gets closer.", 1.5, false, Num("trail_after_r", "After, times the risk", 1.5, 0.01, 20), Num("trail_atr", "Behind price by, in ATR", 1, 0.01, 20)),
        new("target_at_level", "Stop the target short of a level", "Brings the target in to just before the first day, week or month level on the way.", 0, false, Num("level_min_r", "Only levels at least, times the risk", 0.5, 0, 20), Num("level_buffer_atr", "Short of it by, in ATR", 0.1, 0, 5)),
        new("pyramid", "Add to a winner", "Adds as the trade moves on, and keeps the risk of the whole within the first trade’s.", 0, true, Num("step_r", "Every, times the risk", 1, 0.01, 20), Num("max_adds", "At most, adds", 2, 1, 10, true)),
        new("trail_bars", "Stop behind recent candles", "Keeps the stop at the lowest low of the last candles, or the highest high for a sell.", 20, true, Num("trail_bars", "Behind the last, candles", 20, 2, 250, true)),
        new("close_past_average", "Close past an average", "Closes once a candle closes past this average, in the trade’s favour.", 5, true, Num("close_past_average", "Average of the last, candles", 5, 2, 250, true)),
        new("exit_after_bars", "Close after some candles", "Closes the trade this many candles after it opened, win or lose.", 5, true, Num("exit_after_bars", "Close after, candles", 5, 1, 250, true)),
    };

    public static bool ExitOn(JsonObject s, Exit x)
    {
        var e = J.O(s, "exits");
        return x.Key switch { "pyramid" => J.O(e, "pyramid") is not null, "target_at_level" => J.B(e, x.Key), _ => J.D(e, x.Key) > 0 };
    }

    /// <summary>What an exit's fields are kept in.</summary>
    public static JsonObject ExitPart(JsonObject s, Exit x) => x.Key == "pyramid" ? J.O(J.O(s, "exits"), "pyramid")! : J.O(s, "exits")!;

    /// <summary>The first one on makes the strategy manage its own trades. The last one off gives them back to the account's settings.</summary>
    public static void SetExit(JsonObject s, Exit x, bool on)
    {
        if (s["exits"] is not JsonObject e)
        {
            if (!on) return;
            s["exits"] = e = new JsonObject();
            foreach (var (k, v) in ExitUsual) e[k] = v.DeepClone();
        }
        if (x.Key == "pyramid") { if (on) e["pyramid"] = new JsonObject { ["step_r"] = 1, ["max_adds"] = 2, ["require_protected"] = true, ["lot_rule"] = new JsonObject { ["rule"] = "same" } }; else e.Remove("pyramid"); }
        else if (x.Key == "target_at_level") e[x.Key] = on;
        else if (on) e[x.Key] = N(x.On);
        else if (x.Drop) e.Remove(x.Key);
        else e[x.Key] = 0;
        if (!on && !Exits.Any(p => ExitOn(s, p))) s.Remove("exits");
    }

    public static string ExitWords(JsonObject s)
    {
        if (J.O(s, "exits") is not { } e) return "Exits: the account’s trade management";
        var parts = Exits.Where(x => ExitOn(s, x)).Select(x => x.Key switch
        {
            "breakeven_r" => $"breakeven at {Plain(J.D(e, x.Key))}R", "trail_after_r" => $"trail after {Plain(J.D(e, x.Key))}R by {Plain(J.N(e, "trail_atr") ?? 1)} ATR", "target_at_level" => "target stops short of a level",
            "pyramid" => $"add every {Plain(J.N(J.O(e, "pyramid"), "step_r") ?? 1)}R, up to {Plain(J.N(J.O(e, "pyramid"), "max_adds") ?? 2)} times", "trail_bars" => $"stop follows the last {Plain(J.D(e, x.Key))} candles",
            "close_past_average" => $"close past the {Plain(J.D(e, x.Key))}-candle average", _ => $"close after {Plain(J.D(e, x.Key))} candles",
        }).ToList();
        return "Exits: " + (parts.Count > 0 ? string.Join(", ", parts) : "none");
    }

    // ── Hours, risk and how it runs ─────────────────────────────────────────

    public static readonly StrategyField[] Risk =
    {
        Num("risk_pct", "Risk a trade, percent", 0.5, 0, 100), Num("max_positions", "Most trades open at once", 1, 1, 100, true), Num("cooldown_bars", "Candles between trades", 0, 0, 10_000, true), Num("daily_loss_stop", "Stop for the day after losing", 0, line: "In the account’s money. 0 is off."),
    };

    public static readonly StrategyField[] Guards =
    {
        Num("spread_guard_k", "Skip when the spread is over, times usual", 0, 0, 20, omit: true), Num("open_guard_minutes", "Wait after the market reopens, minutes", 0, 0, 1440, true, true), Num("gap_guard_atr", "Skip after a reopening gap over, in ATR", 0, 0, 20, omit: true),
        Num("vol_target_pct", "Size to a yearly swing of, percent", 0, 0, 100, omit: true, line: "Sizes trades from recent swings instead of the risk percent."), Num("vol_max_leverage", "Largest trade, times equity", 0, 0, 100, omit: true), Num("tick_vol_guard_k", "Skip a burst of ticks over, times usual", 0, 0, 20, omit: true),
    };
    public static readonly StrategyField Rollover = new("rollover_guard", "Skip the daily rollover", JsonValue.Create(false), Omit: true, Line: "No entries from 16:55 to 17:10 New York time, when spreads widen.");

    public static readonly string[] Days = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" };
    public static bool[] DaysOf(JsonObject s) => (J.O(s, "session")?["days"] as JsonArray)?.Select(d => d?.GetValueKind() == JsonValueKind.True).ToArray() is { Length: 7 } d ? d : new[] { true, true, true, true, true, false, false };
    public static string Clock(int minute) => $"{minute / 60 % 24:00}:{minute % 60:00}";

    /// <summary>"08:30" as minutes after midnight, or null.</summary>
    public static int? Minute(string typed)
    {
        var p = typed.Trim().Split(':');
        return p.Length == 2 && int.TryParse(p[0], NumberStyles.None, CultureInfo.InvariantCulture, out var h) && int.TryParse(p[1], NumberStyles.None, CultureInfo.InvariantCulture, out var m) && p[1].Length == 2 && m < 60 && (h < 24 || h == 24 && m == 0) ? h * 60 + m : null;
    }

    public static readonly (string Key, string Words, string Line)[] Modes =
    {
        ("auto", "Automatic", "Places the trade by itself when the setup appears."), ("alert", "Tell me", "Tells you when the setup appears, with a button to place it. Places nothing by itself."), ("off", "Off", "Not watched."),
    };
    public static string Mode(JsonObject s) => !J.B(s, "enabled") ? "off" : J.B(s, "alert") ? "alert" : "auto";
    public static void SetMode(JsonObject s, string mode)
    {
        s["enabled"] = mode != "off";
        if (mode == "alert") s["alert"] = true;
        if (mode == "auto" && s.ContainsKey("alert")) s["alert"] = false;
    }

    public static List<string> Summary(JsonObject s)
    {
        var (frame, all) = (J.S(s, "timeframe"), AllTriggers(s));
        var checks = J.List(s, "confirmations");
        var session = J.O(s, "session");
        var days = DaysOf(s);
        var (start, end) = ((int)J.D(session, "start_minute"), (int)J.D(session, "end_minute"));
        var hours = session?["uk_hours"] is JsonArray ? "chosen UK hours" : start == end ? "all day" : $"{Clock(start)} to {Clock(end)} broker time";
        return new()
        {
            $"{(J.Words(s, "symbols") is { Count: > 0 } m ? string.Join(", ", m) : "Every market")}, {frame}",
            all.Count == 1 ? $"Enters on: {Words(all[0])}" : J.S(s, "combine") == "any" ? $"Enters on any of: {string.Join("; ", all.Select(Words))}" : $"Enters when all of these happen within {Math.Max(1, J.D(s, "within_bars")):0} candles: {string.Join("; ", all.Select(Words))}",
            checks.Count > 0 ? $"Only when: {string.Join("; ", checks.Select(c => CheckWords(c, frame)))}" : "No confirmations",
            $"{StopWords(s)}. {char.ToUpperInvariant(TargetWords(s)[0])}{TargetWords(s)[1..]}",
            ExitWords(s),
            $"{(days.All(d => d) ? "Every day" : string.Join(" ", Days.Where((_, i) => days[i])))}, {hours}",
            $"Risks {Plain(J.D(s, "risk_pct"))}% a trade, up to {J.D(s, "max_positions"):0} open, {J.D(s, "cooldown_bars"):0} candles between trades{(J.D(s, "daily_loss_stop") > 0 ? $", stops for the day after losing {Plain(J.D(s, "daily_loss_stop"))}" : "")}",
        };
    }

    // ── The list ────────────────────────────────────────────────────────────

    /// <summary>The saved order, with each strategy's session copies straight after it. A copy whose original is gone stands alone.</summary>
    public static List<(JsonObject Strategy, bool Copy)> Order(IReadOnlyList<JsonObject> all)
    {
        var ids = all.Select(s => J.S(s, "id")).ToHashSet();
        bool IsCopy(JsonObject s) => J.S(s, "split_from") is { Length: > 0 } from && from != J.S(s, "id") && ids.Contains(from);
        return all.Where(s => !IsCopy(s)).SelectMany(s => all.Where(c => IsCopy(c) && J.S(c, "split_from") == J.S(s, "id")).Select(c => (c, true)).Prepend((s, false))).ToList();
    }

    /// <summary>Puts one strategy into the settings: over the one with its id, or at the end. Its markets are added to those the engine watches.</summary>
    public static void Put(JsonObject settings, JsonObject strategy)
    {
        if (settings["strategies"] is not JsonArray list) settings["strategies"] = list = new JsonArray();
        var at = list.ToList().FindIndex(s => J.S(s, "id") == J.S(strategy, "id"));
        if (at >= 0) list[at] = strategy.DeepClone();
        else list.Add(strategy.DeepClone());
        if (settings["symbols"] is not JsonArray markets) settings["symbols"] = markets = new JsonArray();
        foreach (var m in J.Words(strategy, "symbols")) if (!markets.Any(x => string.Equals(J.S(x), m, StringComparison.OrdinalIgnoreCase))) markets.Add(m);
    }

    public static void Remove(JsonObject settings, string id)
    {
        if (settings["strategies"] is not JsonArray list) return;
        foreach (var s in list.Where(s => J.S(s, "id") == id).ToList()) list.Remove(s);
    }

    /// <summary>A strategy found or read somewhere, ready to be added: its own id, and off.</summary>
    public static JsonObject Fresh(JsonObject found, string id, string name = "", string market = "")
    {
        var s = (JsonObject)found.DeepClone();
        s["id"] = id;
        if (name.Length > 0) s["name"] = name.Length > 60 ? name[..60] : name;
        if (market.Length > 0) s["symbols"] = new JsonArray(market);
        s["enabled"] = false;
        return s;
    }
}

/// <summary>What the engine found when it replayed a strategy, in words (web/src/trading/backtest-result.tsx).</summary>
public static class TestWords
{
    /// <summary>"▲ +2.40R".</summary>
    public static string R(double v) => v >= 0.005 ? $"▲ +{F(v)}R" : v <= -0.005 ? $"▼ −{F(-v)}R" : "0.00R";
    private static string F(double v) => v.ToString("0.00", CultureInfo.InvariantCulture);
    private static string Percent(double v) => v >= 0.005 ? $"▲ +{F(v)}%" : v <= -0.005 ? $"▼ −{F(-v)}%" : "0.00%";
    private static string Signed(double v) => v < 0 ? $"−{F(-v)}" : F(v);

    public static string Won(JsonNode? r) => J.D(r, "wins") + J.D(r, "losses") is > 0 and var decided ? $"{Math.Round(J.D(r, "wins") * 100 / decided):0}%" : "—";

    public static string Prices(JsonNode? r) => J.S(r, "data_quality") switch { "ticks" => "On real ticks", "m1" => "On one-minute candles", _ => "On whole candles only" };

    public static string Costs(JsonNode? r)
    {
        if (J.O(r, "costs") is not { } costs) return "After an assumed spread and slippage.";
        var charged = J.D(r, "swap_r") - J.D(r, "commission_r");
        return $"After an assumed spread, slippage{(J.D(costs, "commission_per_lot_side") > 0 ? ", swap and commission" : " and swap")}{(Math.Abs(charged) >= 0.005 ? $" ({R(charged)})" : "")}. These are rough figures for the market, not your broker’s.";
    }

    public static string Money(JsonNode? r)
    {
        var m = J.O(r, "money");
        if (J.D(m, "trades_sized") == 0) return "";
        var currency = J.S(m, "currency");
        string Whole(double v) => Core.Money.Format(Math.Round(v), currency, decimals: 0);
        var days = Math.Round(J.D(m, "max_drawdown_days"));
        var drop = J.D(m, "max_drawdown_pct") >= 0.005 ? $", largest drop ▼ −{F(J.D(m, "max_drawdown_pct"))}%{(days >= 1 ? $" (up to {days:0} {(days == 1 ? "day" : "days")} below a high)" : "")}" : "";
        var ratios = J.D(m, "trades_sized") >= 2 ? $" Sharpe {Signed(J.D(m, "sharpe"))}, Sortino {Signed(J.D(m, "sortino"))}, Calmar {Signed(J.D(m, "calmar"))}, SQN {Signed(J.D(m, "sqn"))}." : "";
        return $"From {Whole(J.D(m, "start_balance"))} at {StrategyDraft.Plain(Math.Round(J.D(m, "risk_pct"), 2))}% a trade{(J.B(m, "compounding") ? ", compounding" : "")}: {Whole(J.D(m, "end_balance"))} ({Percent(J.D(m, "return_pct"))}){drop}.{ratios}";
    }

    /// <summary>The balance after each closed trade. Empty when no trade was sized.</summary>
    public static List<double> Balance(JsonNode? r)
    {
        var m = J.O(r, "money");
        var all = new List<double>();
        if (J.D(m, "trades_sized") == 0) return all;
        var balance = J.D(m, "start_balance");
        all.Add(balance);
        foreach (var t in J.List(r, "sample").Where(t => J.S(t, "outcome") != "open")) all.Add(balance += J.D(t, "profit"));
        return all;
    }

    /// <summary>"Lost in Asia and Friday." or that nothing did.</summary>
    public static string Lost(JsonNode? r)
    {
        var split = J.O(r, "by_session");
        var lost = J.List(split, "sessions").Concat(J.List(split, "days")).Where(x => J.D(x, "trades") > 0 && J.D(x, "total_r") < 0).Select(x => J.S(x, "label").Split(" (")[0]).ToList();
        return lost.Count == 0 ? "● Every session made money or broke even." : $"▲ Lost in {(lost.Count == 1 ? lost[0] : $"{string.Join(", ", lost.Take(lost.Count - 1))} and {lost[^1]}")}.";
    }

    public static List<string> Trust(JsonNode? r)
    {
        if (J.O(r, "robustness") is not { } b) return new();
        return J.Words(b, "words").Append(J.B(b, "passes_gate") ? "● It would pass the quality check." : "▲ " + (J.S(b, "gate_reason") is { Length: > 0 } why ? why : "It would not pass the quality check.")).ToList();
    }

    public static string Trade(JsonObject t)
    {
        string P(string key) => J.D(t, key).ToString("#,0.#####", CultureInfo.InvariantCulture);
        var at = J.L(t, "entry_time") is > 0 and var e ? e : J.L(t, "time");
        return $"{(J.S(t, "side").Equals("sell", StringComparison.OrdinalIgnoreCase) ? "▼ Sell" : "▲ Buy")} {(at > 0 ? DateTimeOffset.FromUnixTimeSeconds(at).ToString("d MMM yyyy HH:mm", CultureInfo.InvariantCulture) + " UTC" : "")}: in at {P("entry")}, stop {P("stop")}, target {P("target")}, out at {P("exit")}{(J.S(t, "outcome") == "open" ? ", still open" : "")}";
    }

    /// <summary>The hours worth keeping, as the engine suggests them, or null when none are.</summary>
    public static JsonArray? Hours(JsonNode? r) => J.O(r, "by_session")?["suggested_uk_hours"] is JsonArray { Count: 7 } m && m.All(x => ChartBox.Num(x) is not null) ? m : null;

    /// <summary>A copy that trades only those hours: off, untested, and its own strategy.</summary>
    public static JsonObject HoursCopy(JsonObject strategy, JsonArray hours, string id)
    {
        var s = StrategyDraft.Fresh(strategy, id, $"{(J.S(strategy, "name") is { Length: > 0 } n ? n : "Strategy")}, best hours");
        s.Remove("evidence");
        (s["split_from"], s["alert"]) = ("", false);
        var session = (JsonObject?)J.O(strategy, "session")?.DeepClone() ?? new JsonObject();
        var kept = hours.Select(h => (long)ChartBox.Num(h)! & 31).ToList();
        (session["start_minute"], session["end_minute"]) = (0, 0);
        session["days"] = new JsonArray(kept.Select(h => (JsonNode?)(h != 0)).ToArray());
        session["uk_hours"] = new JsonArray(kept.Select(h => (JsonNode?)h).ToArray());
        s["session"] = session;
        return s;
    }

    /// <summary>One pair of the settings grid: "▲ +4.2", or a dash when it could not be tried.</summary>
    public static string Cell(JsonObject? cell)
    {
        if (cell is null || J.S(cell, "invalid").Length > 0 || J.B(cell, "invalid")) return "—";
        var v = J.D(cell, "total_r");
        return v >= 0.05 ? $"▲ +{v.ToString("0.0", CultureInfo.InvariantCulture)}" : v <= -0.05 ? $"▼ −{(-v).ToString("0.0", CultureInfo.InvariantCulture)}" : "0.0";
    }
}
