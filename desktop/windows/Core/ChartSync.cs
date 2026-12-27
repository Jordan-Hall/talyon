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
    private static readonly (string Key, string Kind, Func<ChartView, bool> On)[] Indicators =
    {
        ("ema20", "ema", v => v.Ema20),
        ("ema50", "ema", v => v.Ema50),
        ("ema200", "ema", v => v.Ema200),
        ("sma20", "sma", v => v.Sma20),
        ("bollinger", "bb", v => v.Bollinger),
        ("vwap", "vwap", v => v.Vwap),
    };

    /// <summary>As the phone writes it, with the length it is set to: ema:34.</summary>
    private static string Token(string key, string kind, JsonObject settings) => $"{kind}:{(key == "vwap" ? 1 : StudySettings.Period(settings, key))}";

    private static List<string> Averages(ChartView v)
    {
        var settings = v.StudySet;
        return Indicators.Where(i => i.On(v)).Select(i => Token(i.Key, i.Kind, settings)).Distinct().ToList();
    }

    /// <summary>Studies the phone keeps as panes in sub_charts rather than in rust_studies.</summary>
    private static readonly Dictionary<string, string> PaneStudies = new() { ["stoch"] = "stoch:14", ["adx"] = "adx:14", ["cvd"] = "cvd:1", ["atr"] = "atr:14" };

    private static readonly (DrawingKind Kind, string Tool)[] Tools =
    {
        (DrawingKind.Trend, "trend_line"),
        (DrawingKind.Horizontal, "hline"),
        (DrawingKind.Rectangle, "rect"),
        (DrawingKind.Fibonacci, "fib"),
        (DrawingKind.Text, "text"),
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
        var settings = saved["chart_study_settings"] is JsonObject set ? StudySettings.Clean(set) : mine.StudySet;
        var panes = Tokens(saved, "sub_charts");
        // The phone gives a pane's length in its token.
        foreach (var pane in panes ?? new())
        {
            if (Kind(pane) is not ("rsi" or "atr") || !int.TryParse(pane.Split(':').ElementAtOrDefault(1), NumberStyles.None, CultureInfo.InvariantCulture, out var length) || length is < 1 or > 500) continue;
            settings = StudySettings.Set(settings, Kind(pane), "period", length) ?? settings;
        }
        view = view.WithSettings(settings);
        if (Tokens(saved, "indicators") is { } on)
        {
            bool Has(string key) => on.Contains(Token(key, Indicators.First(i => i.Key == key).Kind, settings));
            view = view with { Ema20 = Has("ema20"), Ema50 = Has("ema50"), Ema200 = Has("ema200"), Sma20 = Has("sma20"), Bollinger = Has("bollinger"), Vwap = Has("vwap") };
        }
        if (panes is not null) view = view with { Rsi = panes.Any(IsRsi), Macd = panes.Any(p => Kind(p) == "macd") };
        if (saved["chart_levels"] is JsonValue lv && lv.TryGetValue<bool>(out var levels)) view = view with { Levels = levels };
        if (Text(saved, "volume_placement")?.ToLowerInvariant() is { } dock && ChartView.VolumePlaces.Contains(dock)) view = view with { Volume = dock };
        if (saved.ContainsKey("chart_volume_box")) view = view with { VolumeBox = ChartBox.Read(saved["chart_volume_box"]) };
        if (saved["chart_study_boxes"] is JsonObject boxes) view = view.WithBoxes(ChartView.ReadBoxes(boxes));
        if (saved.ContainsKey("chart_trade_bar")) view = view with { TradeBar = Text(saved, "chart_trade_bar") is { } bar && ChartView.TradeBarPlaces.Contains(bar) ? bar : "" };
        if (saved["chart_hidden"] is JsonArray hidden) view = view.WithHidden(Strings(hidden));
        if (saved["chart_show"] is JsonObject show)
            view = ChartView.Kinds.Aggregate(view, (v, k) => v.Show(k, show[k] is JsonValue s && s.TryGetValue<bool>(out var yes) ? yes : !ChartView.OptIn.Contains(k)));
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
        var (were, are) = (Averages(was), Averages(now));
        if (!were.SequenceEqual(are))
        {
            var list = (Tokens(saved, "indicators") ?? were).Where(t => !were.Contains(t) || are.Contains(t)).ToList();
            saved["indicators"] = string.Join(",", list.Concat(are.Where(t => !list.Contains(t))));
        }
        var (setWas, setNow) = (was.StudySet, now.StudySet);
        if (was.Settings != now.Settings) saved["chart_study_settings"] = Merged(saved["chart_study_settings"], setWas, setNow);
        if (was.Boxes != now.Boxes)
        {
            static JsonObject Of(ChartView v) => v.Boxes.Length == 0 ? new JsonObject() : (JsonObject)JsonNode.Parse(v.Boxes)!;
            saved["chart_study_boxes"] = Merged(saved["chart_study_boxes"], Of(was), Of(now));
        }
        if (was.VolumeBox != now.VolumeBox) saved["chart_volume_box"] = now.VolumeBox?.ToJson();
        if (was.Volume != now.Volume) saved["volume_placement"] = now.Volume;
        if (was.Levels != now.Levels) saved["chart_levels"] = now.Levels;
        if (was.TradeBar != now.TradeBar) saved["chart_trade_bar"] = now.TradeBar.Length > 0 ? now.TradeBar : null;
        if (was.Hidden != now.Hidden)
        {
            var kept = Strings(saved["chart_hidden"] as JsonArray).Where(k => !was.IsHidden(k) || now.IsHidden(k));
            saved["chart_hidden"] = new JsonArray(kept.Concat(now.HiddenKeys.Where(k => !was.IsHidden(k))).Distinct().Select(k => (JsonNode?)k).ToArray());
        }
        if (was.Off != now.Off)
        {
            var show = saved["chart_show"] as JsonObject ?? new JsonObject();
            foreach (var k in ChartView.Kinds.Where(k => was.Shows(k) != now.Shows(k))) show[k] = now.Shows(k);
            if (show.Parent is null) saved["chart_show"] = show;
        }
        // One pane of these first, so it is the one every single-pane app shows.
        foreach (var (kind, on, off, token) in new[]
                 {
                     ("macd", now.Macd, was.Macd, "macd:14"), ("rsi", now.Rsi, was.Rsi, $"rsi:{StudySettings.Period(setNow, "rsi")}"),
                 })
        {
            var tokenWas = kind == "macd" ? token : $"rsi:{StudySettings.Period(setWas, "rsi")}";
            if (on == off && (!on || token == tokenWas)) continue;
            var list = Tokens(saved, "sub_charts") ?? new List<string>();
            list.RemoveAll(t => Kind(t) == kind);
            if (on) list.Insert(0, token);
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
        if (now.Has("atr") && Tokens(saved, "sub_charts") is { } sub && sub.FindIndex(t => Kind(t) == "atr") is >= 0 and var at)
        {
            var token = $"atr:{StudySettings.Period(setNow, "atr")}";
            if (sub[at] != token && (added.Contains("atr") || StudySettings.Period(setWas, "atr") != StudySettings.Period(setNow, "atr")))
            {
                sub[at] = token;
                saved["sub_charts"] = string.Join(",", sub);
            }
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
            if (here.TryGetValue(id, out var changed) && before.TryGetValue(id, out var old) && !changed.Equals(old)) Put((JsonObject)copy!, changed, old);
            merged.Add(copy);
        }
        foreach (var d in mine)
        {
            // Unchanged since the last sync and no longer saved: deleted on another device.
            if (ids.Contains(d.Id) || before.TryGetValue(d.Id, out var old) && d.Equals(old)) continue;
            var made = new JsonObject { ["text"] = "" };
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

    /// <summary>What every app gives a drawing nobody has coloured.</summary>
    private const string UsualColour = "#e0b25c";

    private static void Put(JsonObject o, Drawing d, Drawing? was = null)
    {
        o["id"] = d.Id;
        o["tool"] = Tools.First(t => t.Kind == d.Kind).Tool;
        var points = new JsonArray { Point(d.Time1, d.Price1) };
        if (!d.OnePoint) points.Add(Point(d.Time2, d.Price2));
        o["points"] = points;
        // The other apps' own look stays unless it was changed here.
        if (o["color"] is null || d.Colour != (was?.Colour ?? "")) o["color"] = d.Colour.Length > 0 ? d.Colour : UsualColour;
        if (d.Width != (was?.Width ?? 1)) o["width"] = d.Width;
        if (d.Words != (was?.Words ?? "")) o["text"] = d.Words;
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
        if (read.Count < (kind is DrawingKind.Horizontal or DrawingKind.Text ? 1 : 2)) return null;
        var end = kind is DrawingKind.Horizontal or DrawingKind.Text ? read[0] : read[1];
        var colour = Text(o, "color") ?? "";
        return new Drawing(kind, read[0].Time, read[0].Price, end.Time, end.Price)
        {
            Id = id, Colour = Drawing.IsColour(colour) && !string.Equals(colour, UsualColour, StringComparison.OrdinalIgnoreCase) ? colour : "",
            Width = (int)Math.Clamp(Number(o, "width") ?? 1, 1, 6), Words = Drawing.Plain(Text(o, "text") ?? ""),
        };
    }

    /// <summary>What another device saved, with only the entries that changed here put over it.</summary>
    private static JsonObject Merged(JsonNode? saved, JsonObject was, JsonObject now)
    {
        var all = (JsonObject?)(saved as JsonObject)?.DeepClone() ?? new JsonObject();
        foreach (var key in was.Select(p => p.Key).Union(now.Select(p => p.Key)).ToList())
        {
            if (JsonNode.DeepEquals(was[key], now[key])) continue;
            if (now[key] is { } changed) all[key] = changed.DeepClone();
            else all.Remove(key);
        }
        return all;
    }

    private static IEnumerable<string> Strings(JsonArray? list) =>
        (list ?? new JsonArray()).Select(n => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : "").Where(s => s.Length > 0).ToList();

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
