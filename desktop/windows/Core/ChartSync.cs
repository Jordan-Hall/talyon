using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// The chart in the keys every app shares (see web/src/chart/liveChart.ts).
/// Writing changes only what differs from the last sync, so two devices
/// editing at once keep each other's changes.
/// </summary>
public static class ChartSync
{
    private static readonly (string Token, Func<ChartView, bool> On)[] Indicators =
    {
        ("ema:20", v => v.Ema20),
        ("ema:50", v => v.Ema50),
        ("ema:200", v => v.Ema200),
        ("bb:20", v => v.Bollinger),
    };

    /// <summary>Studies the phone keeps as panes in sub_charts rather than in rust_studies.</summary>
    private static readonly Dictionary<string, string> PaneStudies = new() { ["stoch"] = "stoch:14", ["adx"] = "adx:14", ["cvd"] = "cvd:1", ["atr"] = "atr:14" };

    private static readonly (DrawingKind Kind, string Tool)[] Tools =
    {
        (DrawingKind.Trend, "trend_line"),
        (DrawingKind.Horizontal, "hline"),
        (DrawingKind.Rectangle, "rect"),
        (DrawingKind.Fibonacci, "fib"),
    };

    /// <summary>The market without a broker's suffix: XAUUSD.r and XAUUSD+ are XAUUSD on every app.</summary>
    public static string Market(string symbol)
    {
        var s = symbol.Trim().ToUpperInvariant();
        var plain = new string(s.TakeWhile(c => c is >= 'A' and <= 'Z' or >= '0' and <= '9').ToArray());
        return plain.Length >= 3 ? plain : s;
    }

    /// <summary>The saved chart as this app shows it. What was never saved stays as it is here.</summary>
    public static ChartView ReadView(JsonObject saved, ChartView mine)
    {
        var view = mine;
        if (Tokens(saved, "indicators") is { } on)
            view = view with { Ema20 = on.Contains("ema:20"), Ema50 = on.Contains("ema:50"), Ema200 = on.Contains("ema:200"), Bollinger = on.Contains("bb:20") };
        var panes = Tokens(saved, "sub_charts");
        if (panes is not null) view = view with { Rsi = panes.Any(IsRsi) };
        var inPane = panes?.Select(Kind).Where(PaneStudies.ContainsKey) ?? mine.StudyKeys.Where(PaneStudies.ContainsKey);
        // The phone's time-at-price profile is not one of the studies.
        var onPrice = saved["rust_studies"] is JsonArray rust
            ? Texts(rust).Where(k => k != "tpo")
            : mine.StudyKeys.Where(k => !PaneStudies.ContainsKey(k));
        view = view.WithStudies(onPrice.Concat(inPane).ToList());
        var style = Text(saved, "chart_style");
        var line = saved["line_chart"] is JsonValue l && l.TryGetValue<bool>(out var isLine) ? isLine : style is null ? (bool?)null : style is "line" or "area";
        if (line is true) view = view with { Style = CandleStyle.Line };
        else if (line is false) view = view with { Style = style switch { "hollow" => CandleStyle.Hollow, "heikin_ashi" => CandleStyle.HeikinAshi, _ => CandleStyle.Candles } };
        if (Text(saved, "chart_scale") is { } scale) view = view with { Log = scale == "log" };
        if (Text(saved, "chart_compare") is { } compare && compare.Length <= 24 && compare.All(char.IsLetterOrDigit)) view = view with { Compare = compare };
        return view;
    }

    /// <summary>Puts the changes from <paramref name="was"/> to <paramref name="now"/> in the saved chart.</summary>
    public static void WriteView(JsonObject saved, ChartView was, ChartView now)
    {
        if (Indicators.Any(i => i.On(was) != i.On(now)))
        {
            var list = Tokens(saved, "indicators") ?? Indicators.Where(i => i.On(was)).Select(i => i.Token).ToList();
            foreach (var (token, on) in Indicators)
            {
                if (on(was) == on(now)) continue;
                list.Remove(token);
                if (on(now)) list.Add(token);
            }
            saved["indicators"] = string.Join(",", list);
        }
        if (was.Rsi != now.Rsi)
        {
            var list = Tokens(saved, "sub_charts") ?? new List<string>();
            list.RemoveAll(IsRsi);
            if (now.Rsi) list.Insert(0, "rsi:14");
            saved["sub_charts"] = string.Join(",", list);
        }
        var gone = was.StudyKeys.Except(now.StudyKeys).ToList();
        var added = now.StudyKeys.Except(was.StudyKeys).ToList();
        if (gone.Concat(added).Any(PaneStudies.ContainsKey))
        {
            var list = Tokens(saved, "sub_charts") ?? new List<string>();
            list.RemoveAll(t => gone.Contains(Kind(t)) && PaneStudies.ContainsKey(Kind(t)));
            foreach (var k in added.Where(PaneStudies.ContainsKey))
                if (list.All(t => Kind(t) != k)) list.Add(PaneStudies[k]);
            saved["sub_charts"] = string.Join(",", list);
        }
        if (gone.Concat(added).Any(k => !PaneStudies.ContainsKey(k)) || saved["rust_studies"] is JsonArray r && Texts(r).Intersect(gone).Any())
        {
            var list = (saved["rust_studies"] as JsonArray)?.Select(n => n?.DeepClone()).ToList() ?? new List<JsonNode?>();
            list.RemoveAll(n => n is JsonValue v && v.TryGetValue<string>(out var s) && gone.Contains(s));
            var kept = Texts(list).ToList();
            list.AddRange(added.Where(k => !PaneStudies.ContainsKey(k) && !kept.Contains(k)).Select(k => (JsonNode?)JsonValue.Create(k)));
            saved["rust_studies"] = new JsonArray(list.ToArray());
        }
        if (was.Style != now.Style)
        {
            saved["chart_style"] = now.Style switch { CandleStyle.Hollow => "hollow", CandleStyle.HeikinAshi => "heikin_ashi", CandleStyle.Line => "line", _ => "candles" };
            saved["line_chart"] = now.Style == CandleStyle.Line;
        }
        if (was.Log != now.Log) saved["chart_scale"] = now.Log ? "log" : "linear";
        if (was.Compare != now.Compare) saved["chart_compare"] = now.Compare;
    }

    /// <summary>
    /// One market's drawings on both sides put together: <paramref name="saved"/> is brought up to
    /// date and the list this app should now show is returned. A null <paramref name="was"/> (never
    /// synced) deletes nothing.
    /// </summary>
    public static List<Drawing> MergeDrawings(JsonObject saved, string market, IReadOnlyList<Drawing>? was, IReadOnlyList<Drawing> mine)
    {
        var before = (was ?? Array.Empty<Drawing>()).ToDictionary(d => d.Id);
        var here = mine.ToDictionary(d => d.Id);
        var all = saved["drawings"] as JsonObject;
        var theirs = all?[market] as JsonArray ?? new JsonArray();
        var merged = new List<JsonNode?>();
        var ids = new HashSet<string>();
        foreach (var node in theirs)
        {
            var id = (node as JsonObject) is { } o ? Text(o, "id") ?? "" : "";
            // Gone from here since the last sync: the user deleted it on this PC.
            if (before.ContainsKey(id) && !here.ContainsKey(id)) continue;
            var copy = node?.DeepClone();
            ids.Add(id);
            if (here.TryGetValue(id, out var changed) && before.TryGetValue(id, out var old) && !changed.Equals(old)) Put((JsonObject)copy!, changed);
            merged.Add(copy);
        }
        foreach (var d in mine)
        {
            // Unchanged since the last sync and no longer saved: deleted on another device.
            if (ids.Contains(d.Id) || before.TryGetValue(d.Id, out var old) && d.Equals(old)) continue;
            var made = new JsonObject { ["color"] = "#e0b25c", ["text"] = "" };
            Put(made, d);
            merged.Add(made);
        }
        if (merged.Count > 0 || theirs.Count > 0)
        {
            if (all is null) saved["drawings"] = all = new JsonObject();
            all[market] = new JsonArray(merged.ToArray());
        }
        return merged.Select(Read).Where(d => d is not null).Select(d => d!).DistinctBy(d => d.Id).Take(DrawingSet.MaxDrawings).ToList();
    }

    private static void Put(JsonObject o, Drawing d)
    {
        o["id"] = d.Id;
        o["tool"] = Tools.First(t => t.Kind == d.Kind).Tool;
        var points = new JsonArray { Point(d.Time1, d.Price1) };
        if (d.Kind != DrawingKind.Horizontal) points.Add(Point(d.Time2, d.Price2));
        o["points"] = points;
    }

    private static JsonNode Point(long time, double price) => new JsonObject { ["time"] = time, ["price"] = price };

    private static Drawing? Read(JsonNode? node)
    {
        if (node is not JsonObject o || Text(o, "id") is not { Length: > 0 } id) return null;
        var tool = Tools.Where(t => t.Tool == Text(o, "tool")).ToList();
        if (tool.Count == 0 || o["points"] is not JsonArray points) return null;
        var kind = tool[0].Kind;
        var read = new List<(long Time, double Price)>();
        foreach (var p in points)
        {
            if (p is not JsonObject po || Number(po, "time") is not { } time || Number(po, "price") is not { } price || Math.Abs(time) > 1e12) return null;
            read.Add(((long)time, price));
        }
        if (read.Count < (kind == DrawingKind.Horizontal ? 1 : 2)) return null;
        var end = kind == DrawingKind.Horizontal ? read[0] : read[1];
        return new Drawing(kind, read[0].Time, read[0].Price, end.Time, end.Price) { Id = id };
    }

    private static string Kind(string token) => token.Split(':')[0];

    private static bool IsRsi(string token) => Kind(token) == "rsi";

    internal static IEnumerable<string> Texts(IEnumerable<JsonNode?> list) =>
        list.Select(n => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : "").Where(EngineStudies.IsKey);

    private static List<string>? Tokens(JsonObject o, string key) =>
        Text(o, key)?.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries).ToList();

    private static string? Text(JsonObject o, string key) => o[key] is JsonValue v && v.TryGetValue<string>(out var s) ? s : null;

    private static double? Number(JsonObject o, string key)
    {
        if (o[key] is not JsonValue v || v.GetValueKind() != JsonValueKind.Number) return null;
        return double.TryParse(v.ToJsonString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var d) && double.IsFinite(d) ? d : null;
    }
}
