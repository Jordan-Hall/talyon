using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// Where volume or a study sits on the chart, as fractions of the plot, so it
/// keeps its place when the window changes size (web/src/chart/chartBox.ts).
/// </summary>
public readonly record struct ChartBox(double X, double Y, double W, double H)
{
    /// <summary>The strip along the bottom that volume has always had.</summary>
    public static readonly ChartBox Volume = new(0, 0.82, 1, 0.18);

    public const double MinW = 70, MinH = 40;
    private const double Snap = 0.02;

    /// <summary>Where a study lands when it leaves its own pane, clear of <paramref name="others"/> already placed.</summary>
    public static ChartBox First(int others) => new(0.3, Round(0.06 + others % 4 * 0.18), 0.68, 0.24);

    private static double Round(double v) => Math.Round(v * 1e4, MidpointRounding.AwayFromZero) / 1e4;

    /// <summary>A box from saved settings, or null when it is not one that fits on a chart.</summary>
    public static ChartBox? Read(JsonNode? raw)
    {
        if (raw is not JsonObject o || Num(o["x"]) is not { } x || Num(o["y"]) is not { } y || Num(o["w"]) is not { } w || Num(o["h"]) is not { } h) return null;
        return w <= 0 || h <= 0 || x < 0 || y < 0 || x + w > 1.001 || y + h > 1.001 ? null : new ChartBox(x, y, w, h);
    }

    public JsonObject ToJson() => new() { ["x"] = X, ["y"] = Y, ["w"] = W, ["h"] = H };

    internal static double? Num(JsonNode? n) => n is JsonValue v && v.GetValueKind() == JsonValueKind.Number
        && double.TryParse(v.ToJsonString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var d) && double.IsFinite(d) ? d : null;

    /// <summary>
    /// The box after dragging <paramref name="grip"/> ("move", or the edges by
    /// compass point: "n", "se") by a number of pixels. It never leaves the plot.
    /// </summary>
    public ChartBox Drag(string grip, double dx, double dy, double plotW, double plotH)
    {
        if (!(plotW > 0) || !(plotH > 0)) return this;
        var (fx, fy) = (dx / plotW, dy / plotH);
        if (grip == "move")
        {
            var x = Math.Clamp(X + fx, 0, Math.Max(0, 1 - W));
            var y = Math.Clamp(Y + fy, 0, Math.Max(0, 1 - H));
            if (x < Snap) x = 0;
            if (x + W > 1 - Snap) x = 1 - W;
            if (y < Snap) y = 0;
            if (y + H > 1 - Snap) y = 1 - H;
            return new ChartBox(Round(x), Round(y), W, H);
        }
        var (minW, minH) = (Math.Min(1, MinW / plotW), Math.Min(1, MinH / plotH));
        var (left, right, top, bottom) = (X, X + W, Y, Y + H);
        static double Near(double v) => v < Snap ? 0 : v > 1 - Snap ? 1 : v;
        if (grip.Contains('w')) left = Math.Clamp(Near(left + fx), 0, Math.Max(0, right - minW));
        if (grip.Contains('e')) right = Math.Clamp(Near(right + fx), Math.Min(1, left + minW), 1);
        if (grip.Contains('n')) top = Math.Clamp(Near(top + fy), 0, Math.Max(0, bottom - minH));
        if (grip.Contains('s')) bottom = Math.Clamp(Near(bottom + fy), Math.Min(1, top + minH), 1);
        return new ChartBox(Round(left), Round(top), Round(right - left), Round(bottom - top));
    }

    /// <summary>What a pointer at (<paramref name="x"/>, <paramref name="y"/>) in the box's plot would hold: an edge, a corner, the box, or nothing.</summary>
    public string? GripAt(double x, double y, double plotW, double plotH, double reach = 7)
    {
        var (l, t, r, b) = (X * plotW, Y * plotH, (X + W) * plotW, (Y + H) * plotH);
        if (x < l - reach || x > r + reach || y < t - reach || y > b + reach) return null;
        var ns = Math.Abs(y - t) <= reach ? "n" : Math.Abs(y - b) <= reach ? "s" : "";
        var we = Math.Abs(x - l) <= reach ? "w" : Math.Abs(x - r) <= reach ? "e" : "";
        return ns + we is { Length: > 0 } edge ? edge : x >= l && x <= r && y >= t && y <= b ? "move" : null;
    }
}

/// <summary>One setting of a study, as the settings form shows it.</summary>
/// <param name="Kind">"int", "float", "bool" or "string".</param>
public sealed record StudyField(string Name, string Label, string Kind, JsonNode Value, IReadOnlyList<string>? Options = null);

/// <summary>
/// What each study is set to: its lengths and multiples
/// (web/src/chart/studySettings.ts). Only what differs from the usual setting
/// is kept, by the study's key.
/// </summary>
public static class StudySettings
{
    /// <summary>Drawn by this chart itself, with their usual settings.</summary>
    private static readonly Dictionary<string, string> Own = new()
    {
        ["ema20"] = """{"period":20}""", ["ema50"] = """{"period":50}""", ["ema200"] = """{"period":200}""", ["sma20"] = """{"period":20}""",
        ["bollinger"] = """{"period":20,"deviations":2}""", ["supertrend"] = """{"period":10,"multiplier":3}""",
        ["rsi"] = """{"period":14}""", ["macd"] = """{"fast":12,"slow":26,"signal":9}""", ["atr"] = """{"period":14}""",
    };

    private static readonly Dictionary<string, string> Labels = new()
    {
        ["period"] = "Length, in candles", ["multiplier"] = "Distance, in ATRs", ["deviations"] = "Width, in deviations", ["step"] = "Step", ["max_step"] = "Largest step",
        ["fast"] = "Fast length", ["slow"] = "Slow length", ["signal"] = "Signal length", ["tenkan"] = "Conversion line", ["kijun"] = "Base line", ["senkou_b"] = "Second cloud line",
        ["bb_period"] = "Bollinger length", ["bb_mult"] = "Bollinger width", ["kc_period"] = "Keltner length", ["kc_mult"] = "Keltner width",
        ["k_period"] = "Length, in candles", ["d_period"] = "Signal length", ["smooth"] = "Smoothing", ["rsi_period"] = "RSI length", ["stoch_period"] = "Stochastic length",
        ["k_smooth"] = "Smoothing", ["d_smooth"] = "Signal smoothing", ["width"] = "Candles each side of a turn", ["tolerance"] = "How close counts as equal, in ATRs",
        ["mode"] = "How they are worked out", ["weekly"] = "Weekly instead of daily",
    };

    private static readonly string[] Modes = { "classic", "fibonacci", "camarilla" };
    /// <summary>Every other number counts candles.</summary>
    private static readonly HashSet<string> Fractions = new() { "multiplier", "deviations", "step", "max_step", "bb_mult", "kc_mult", "tolerance" };

    public static JsonObject Parse(string? json)
    {
        try { return Clean(string.IsNullOrWhiteSpace(json) ? null : JsonNode.Parse(json)); }
        catch (JsonException) { return new JsonObject(); }
    }

    /// <summary>Only well-formed entries, in one order, so two equal sets read as the same text.</summary>
    public static JsonObject Clean(JsonNode? raw)
    {
        var all = new JsonObject();
        if (raw is not JsonObject o) return all;
        foreach (var (key, values) in o.OrderBy(p => p.Key, StringComparer.Ordinal))
        {
            if (!EngineStudies.IsKey(key) || values is not JsonObject v) continue;
            var own = new JsonObject();
            foreach (var (name, value) in v.OrderBy(p => p.Key, StringComparer.Ordinal))
                if (EngineStudies.IsKey(name) && value is JsonValue && value.GetValueKind() is JsonValueKind.Number or JsonValueKind.String or JsonValueKind.True or JsonValueKind.False)
                    own[name] = value!.DeepClone();
            if (own.Count > 0) all[key] = own;
        }
        return all;
    }

    /// <summary>The usual settings of a study: this chart's own, or the engine's from its catalogue.</summary>
    public static JsonObject Usual(string key)
    {
        if (Own.TryGetValue(key, out var own) && EngineStudies.Catalogue.All(s => s.Key != key || s.Spec.Length == 0)) return (JsonObject)JsonNode.Parse(own)!;
        var spec = EngineStudies.Catalogue.FirstOrDefault(s => s.Key == key)?.Spec;
        return string.IsNullOrEmpty(spec) ? new JsonObject() : JsonNode.Parse(spec) as JsonObject ?? new JsonObject();
    }

    private static JsonNode? Usable(string name, JsonNode usual, JsonNode? value)
    {
        if (value is null) return null;
        static bool Bool(JsonNode n) => n.GetValueKind() is JsonValueKind.True or JsonValueKind.False;
        if (Bool(usual)) return Bool(value) ? value : null;
        if (usual.GetValueKind() == JsonValueKind.String) return value.GetValueKind() == JsonValueKind.String && name == "mode" && Modes.Contains((string)value!) ? value : null;
        if (ChartBox.Num(value) is not { } n || n <= 0) return null;
        if (Fractions.Contains(name)) return n <= 100 ? value : null;
        return n == Math.Floor(n) && n <= 500 ? value : null;
    }

    /// <summary>A spec with the member's own numbers in it; one that cannot be used stays at its usual.</summary>
    public static JsonObject With(JsonObject usual, JsonObject? own)
    {
        var next = (JsonObject)usual.DeepClone();
        if (own is null) return next;
        foreach (var (name, was) in usual)
            if (name != "kind" && was is not null && Usable(name, was, own[name]) is { } good) next[name] = good.DeepClone();
        return next;
    }

    public static JsonObject SpecOf(JsonObject all, string key) => With(Usual(key), all[key] as JsonObject);

    public static IReadOnlyList<StudyField> Fields(JsonObject all, string key) =>
        SpecOf(all, key).Where(p => p.Key != "kind" && p.Value is JsonValue).Select(p =>
        {
            var kind = p.Value!.GetValueKind() switch
            {
                JsonValueKind.True or JsonValueKind.False => "bool",
                JsonValueKind.String => "string",
                _ => Fractions.Contains(p.Key) ? "float" : "int",
            };
            return new StudyField(p.Key, Labels.GetValueOrDefault(p.Key) ?? p.Key.Replace('_', ' '), kind, p.Value!.DeepClone(), p.Key == "mode" ? Modes : null);
        }).ToList();

    /// <summary>With one study's setting changed. Null when that value cannot be used.</summary>
    public static JsonObject? Set(JsonObject all, string key, string name, JsonNode? value)
    {
        if (Usual(key)[name] is not { } usual || Usable(name, usual, value) is not { } good) return null;
        var next = (JsonObject)all.DeepClone();
        var own = next[key] as JsonObject ?? new JsonObject();
        own.Remove(name);
        var same = ChartBox.Num(good) is { } a && ChartBox.Num(usual) is { } b ? a == b : JsonNode.DeepEquals(good, usual);
        if (!same) own[name] = good.DeepClone();
        next.Remove(key);
        if (own.Count > 0) next[key] = own;
        return Clean(next);
    }

    public static int Period(JsonObject all, string key) => (int)(ChartBox.Num(SpecOf(all, key)["period"]) ?? 14);

    public static double Number(JsonObject all, string key, string name) => ChartBox.Num(SpecOf(all, key)[name]) ?? 0;

    /// <summary>Its name with the length it has now: "EMA 34".</summary>
    public static string NameOf(JsonObject all, string key)
    {
        var s = SpecOf(all, key);
        string N(string name) => OrderDraft.Plain(ChartBox.Num(s[name]) ?? 0);
        return key switch
        {
            "volume" => "Volume",
            "ema20" or "ema50" or "ema200" => $"EMA {N("period")}",
            "sma20" => $"SMA {N("period")}",
            "bollinger" => $"Bollinger {N("period")}, {N("deviations")}",
            "supertrend" => $"SuperTrend {N("period")}, {N("multiplier")}",
            "rsi" => $"RSI {N("period")}",
            "atr" => $"ATR {N("period")}",
            "macd" => $"MACD {N("fast")}, {N("slow")}, {N("signal")}",
            _ => EngineStudies.Catalogue.FirstOrDefault(i => i.Key == key) is { } info
                ? info.Name + (s.Count > 1 && s["period"] is not null && all[key] is JsonObject ? $" ({N("period")})" : "") : key,
        };
    }
}
