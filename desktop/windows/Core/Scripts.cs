using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One of the member's own Pine scripts, as every app keeps it with the chart (web/src/chart/workspace.ts).</summary>
public sealed record ChartScript(string Id, string Title, string Source, JsonObject Inputs, bool Enabled = true, bool Overlay = true)
{
    public static ChartScript? Read(JsonNode? raw)
    {
        var (id, source) = (J.S(raw, "id").Trim(), J.S(raw, "source"));
        if (id.Length == 0 || source.Trim().Length == 0) return null;
        return new ChartScript(id, J.S(raw, "title").Trim() is { Length: > 0 } t ? t : "Pine Script", source,
            (JsonObject?)J.O(raw, "inputs")?.DeepClone() ?? new JsonObject(), J.B(raw, "enabled", true), J.B(raw, "overlay", true));
    }

    public JsonObject ToJson() => new() { ["id"] = Id, ["title"] = Title, ["source"] = Source, ["inputs"] = Inputs.DeepClone(), ["enabled"] = Enabled, ["overlay"] = Overlay };

    /// <summary>The name every app gives a new script, so the same one saved twice is one script.</summary>
    public static string IdFor(string title)
    {
        var words = string.Join('-', new string(title.ToLowerInvariant().Select(c => char.IsAsciiLetterOrDigit(c) ? c : ' ').ToArray()).Split(' ', StringSplitOptions.RemoveEmptyEntries));
        return "pine-" + (words.Length > 0 ? words : Guid.NewGuid().ToString("N")[..8]);
    }
}

/// <summary>The scripts on the chart and those taken off it, which stay with the member (web/src/chart/chartScripts.ts).</summary>
public static class ScriptShelf
{
    public const int Most = 24;
    public const string On = "pine_scripts";
    public const string Off = "pine_off";
    private const string OfHub = "hub-";

    /// <summary>The number the hub knows an installed script by, or null for one of the member's own.</summary>
    public static long? HubId(string id) => id.StartsWith(OfHub, StringComparison.Ordinal) && long.TryParse(id[OfHub.Length..], NumberStyles.None, CultureInfo.InvariantCulture, out var n) ? n : null;
    public static string IdOf(long hub) => OfHub + hub.ToString(CultureInfo.InvariantCulture);

    public static List<ChartScript> Read(JsonNode? list) => (list as JsonArray ?? new JsonArray()).Select(ChartScript.Read).OfType<ChartScript>().DistinctBy(s => s.Id).Take(Most).ToList();
    public static JsonArray Write(IEnumerable<ChartScript> scripts) => new(scripts.Take(Most).Select(s => (JsonNode?)s.ToJson()).ToArray());

    /// <summary>
    /// Both sides put together, script by script: what changed here goes there, and the
    /// other way round. Nothing is deleted by a side that never had it.
    /// </summary>
    /// <param name="was">The list as of the last sync, or null when there has been none.</param>
    public static JsonArray Merge(JsonNode? theirs, JsonNode? was, JsonNode? mine)
    {
        static Dictionary<string, JsonNode> Index(JsonNode? n) => (n as JsonArray ?? new JsonArray()).OfType<JsonObject>().Where(o => J.S(o, "id").Length > 0).DistinctBy(o => J.S(o, "id")).ToDictionary(o => J.S(o, "id"), o => (JsonNode)o);
        var (there, before, here) = (Index(theirs), Index(was), Index(mine));
        var merged = new List<JsonNode?>();
        foreach (var (id, other) in there)
        {
            if (before.ContainsKey(id) && !here.ContainsKey(id)) continue;
            var changed = here.TryGetValue(id, out var ours) && (!before.TryGetValue(id, out var old) || !JsonNode.DeepEquals(old, ours));
            merged.Add((changed ? ours! : other).DeepClone());
        }
        foreach (var (id, ours) in here)
            if (!there.ContainsKey(id) && !(before.TryGetValue(id, out var old) && JsonNode.DeepEquals(old, ours))) merged.Add(ours.DeepClone());
        return new JsonArray(merged.Take(Most).ToArray());
    }

    /// <summary>The scripts of a saved view put on the chart. Those it takes off are kept, off the chart.</summary>
    public static void Open(JsonObject saved, JsonArray view)
    {
        var next = Read(view);
        var on = next.Select(s => s.Id).ToHashSet();
        var off = Read(saved[On]).Concat(Read(saved[Off])).Where(s => !on.Contains(s.Id)).DistinctBy(s => s.Id).ToList();
        saved[On] = view.DeepClone();
        if (off.Count > 0 || saved[Off] is not null) saved[Off] = Write(off);
    }
}

/// <summary>A value a script asks for: a length, a switch, a choice.</summary>
public sealed record ScriptInput(string Name, string Kind, JsonNode? Value, IReadOnlyList<string> Options)
{
    public bool IsNumber => Kind is "int" or "float";

    /// <summary>What was typed as this input takes it, or null when it cannot be that.</summary>
    public JsonNode? Typed(string text)
    {
        if (!IsNumber) return JsonValue.Create(text);
        if (OrderDraft.Typed(text) is not { } v) return null;
        return Kind == "int" ? v == Math.Floor(v) && Math.Abs(v) < 1e15 ? JsonValue.Create((long)v) : null : JsonValue.Create(v);
    }

    public string Words => Value is JsonValue v ? v.GetValueKind() switch { JsonValueKind.String => J.S(Value), JsonValueKind.Number when v.TryGetValue<double>(out var n) => OrderDraft.Plain(n), _ => v.ToJsonString() } : "";
}

/// <summary>What the script engine (talyon-pine) answered for one script and one set of candles.</summary>
public sealed record ScriptRun(string Title, bool Overlay, bool Strategy, IReadOnlyList<ScriptInput> Inputs, IReadOnlyList<string> Repaints, string? Problem, IReadOnlyList<DrawnStudy> Drawn)
{
    public static readonly ScriptRun None = new("", true, false, Array.Empty<ScriptInput>(), Array.Empty<string>(), null, Array.Empty<DrawnStudy>());

    public static ScriptRun Failed(string why, IReadOnlyList<ScriptInput>? inputs = null) => None with { Problem = why, Inputs = inputs ?? None.Inputs };

    public static string Request(string source, JsonObject inputs, string symbol, string timeframe, IReadOnlyList<Bar> bars) =>
        Body(symbol, timeframe, bars, inputs, source).ToJsonString();

    public static JsonObject Body(string symbol, string timeframe, IReadOnlyList<Bar> bars, JsonObject inputs, string? source = null)
    {
        var o = new JsonObject
        {
            ["symbol"] = symbol, ["tf"] = timeframe, ["inputs"] = inputs.DeepClone(),
            ["bars"] = new JsonArray(bars.Select(b => (JsonNode?)new JsonObject { ["time"] = b.Time, ["open"] = b.Open, ["high"] = b.High, ["low"] = b.Low, ["close"] = b.Close, ["volume"] = b.Volume }).ToArray()),
        };
        if (source is not null) o["source"] = source;
        return o;
    }

    public static string? ProblemIn(JsonNode? chart) => J.O(chart, "error") is not { } e ? null
        : (J.L(e, "line") is > 0 and var line ? $"Line {line}: " : "") + (J.S(e, "message") is { Length: > 0 } m ? m : "It could not be run.");

    public static ScriptRun Read(string id, string title, JsonNode? chart, IReadOnlyList<Bar> bars)
    {
        if (chart is not JsonObject) return Failed("The answer could not be read.");
        var inputs = J.List(chart, "inputs").Where(i => J.S(i, "name").Length > 0).Select(i => new ScriptInput(J.S(i, "name"), J.S(i, "kind"), (i["value"] ?? i["default"])?.DeepClone(), J.Words(i, "options"))).ToList();
        if (ProblemIn(chart) is { } why) return Failed(why, inputs);
        var overlay = J.B(chart, "overlay", true);
        var name = J.S(chart, "title") is { Length: > 0 } t ? t : title;
        var at = new Dictionary<long, int>();
        for (var i = 0; i < bars.Count; i++) at[bars[i].Time] = i;

        var plots = J.List(chart, "plots").Select(p => (Own: !J.B(p, "overlay", overlay), Role: RoleOf(J.S(p, "style")), Colour: ColourOf(J.S(p, "color")), Wide: (int)Math.Clamp(J.N(p, "width") ?? 1, 1, 6), Values: Values(p["points"] as JsonArray, at, bars.Count))).ToList();
        var levels = J.List(chart, "hlines").Where(h => J.N(h, "price") is not null).Select(h => new ScriptLevel(J.D(h, "price"), J.S(h, "title"), ColourOf(J.S(h, "color")))).ToList();
        var drawn = new List<DrawnStudy>();
        DrawnStudy Part(bool own)
        {
            var mine = plots.Where(p => p.Own == own).ToList();
            var main = own != overlay;
            return new DrawnStudy
            {
                Key = "script:" + id, Name = name, OwnPane = own,
                Lines = mine.Select(p => p.Values).ToList(), Roles = mine.Select(p => p.Role).ToList(), Colours = mine.Select(p => p.Colour).ToList(), Widths = mine.Select(p => p.Wide).ToList(),
                Levels = own && main ? levels.Select(l => l.Price).ToList() : Array.Empty<double>(),
                PriceLevels = !own && main ? levels : Array.Empty<ScriptLevel>(),
                Marks = !own ? Marks(chart, bars, at) : Array.Empty<ScriptMark>(),
                Segments = !own ? J.List(chart, "lines").Select(l => new ScriptSegment(J.L(l, "t1"), J.D(l, "p1"), J.L(l, "t2"), J.D(l, "p2"), ColourOf(J.S(l, "color")), (int)Math.Clamp(J.N(l, "width") ?? 1, 1, 6))).ToList() : Array.Empty<ScriptSegment>(),
                Boxes = !own ? J.List(chart, "boxes").Select(b => new StudyBox(J.S(b, "text"), J.L(b, "t1"), J.L(b, "t2"), J.D(b, "top"), J.D(b, "bottom"))).Where(b => b.High >= b.Low).ToList() : Array.Empty<StudyBox>(),
                Backs = own != overlay ? J.List(chart, "bgcolors").Where(b => at.ContainsKey(J.L(b, "time")) && ColourOf(J.S(b, "color")) is not null).Select(b => (at[J.L(b, "time")], ColourOf(J.S(b, "color"))!.Value)).ToList() : Array.Empty<(int, uint)>(),
                BarColours = !own ? Painted(chart, at) : new Dictionary<int, uint>(),
                Tables = !own ? J.List(chart, "tables").Select(ScriptTable.Read).OfType<ScriptTable>().Take(8).ToList() : Array.Empty<ScriptTable>(),
            };
        }
        var onPrice = Part(false);
        if (onPrice.Lines.Count + onPrice.PriceLevels.Count + onPrice.Marks.Count + onPrice.Segments.Count + onPrice.Boxes.Count + onPrice.Backs.Count + onPrice.BarColours.Count + onPrice.Tables.Count > 0) drawn.Add(onPrice);
        if (!overlay || plots.Any(p => p.Own)) drawn.Add(Part(true));
        return new ScriptRun(name, overlay, J.B(chart, "is_strategy"), inputs, J.Words(chart, "repaint_warnings"), null, drawn);
    }

    private static Dictionary<int, uint> Painted(JsonNode chart, Dictionary<long, int> at)
    {
        var painted = new Dictionary<int, uint>();
        foreach (var b in J.List(chart, "barcolors"))
            if (at.TryGetValue(J.L(b, "time"), out var i) && ColourOf(J.S(b, "color")) is { } c && c >> 24 > 0) painted[i] = c;
        return painted;
    }

    private static string RoleOf(string style) => style.ToLowerInvariant() switch
    {
        var s when s.Contains("histogram") || s.Contains("columns") => "histogram",
        var s when s.Contains("circles") || s.Contains("cross") => "dots",
        _ => "main",
    };

    private static double[] Values(JsonArray? points, Dictionary<long, int> at, int count)
    {
        var values = new double[count];
        Array.Fill(values, double.NaN);
        foreach (var p in points ?? new JsonArray())
            if (p is JsonArray { Count: >= 2 } pair && ChartBox.Num(pair[0]) is { } time && ChartBox.Num(pair[1]) is { } v && at.TryGetValue((long)time, out var i)) values[i] = v;
        return values;
    }

    private static List<ScriptMark> Marks(JsonNode chart, IReadOnlyList<Bar> bars, Dictionary<long, int> at)
    {
        var marks = new List<ScriptMark>();
        foreach (var s in J.List(chart, "shapes"))
        {
            if (!at.TryGetValue(J.L(s, "time"), out var i)) continue;
            var (shape, place) = (J.S(s, "shape").ToLowerInvariant(), J.S(s, "location").ToLowerInvariant());
            var below = place.Contains("below") || place.Contains("bottom");
            // A shape's own direction first; one that has none goes by where it was put.
            var up = shape.Contains("up") || !shape.Contains("down") && below;
            var price = place.Contains("above") || place.Contains("top") ? bars[i].High : below ? bars[i].Low : J.N(s, "price") ?? bars[i].Close;
            marks.Add(new ScriptMark(i, price, up, !below && !place.Contains("absolute") ? -1 : 1, J.S(s, "text"), ColourOf(J.S(s, "color"))));
        }
        foreach (var l in J.List(chart, "labels"))
            if (at.TryGetValue(J.L(l, "time"), out var i) && J.N(l, "price") is { } price) marks.Add(new ScriptMark(i, price, null, -1, J.S(l, "text"), ColourOf(J.S(l, "color"))));
        return marks;
    }

    /// <summary>#RRGGBB, or #RRGGBBAA as Pine gives it, as this chart's own ARGB.</summary>
    public static uint? ColourOf(string text)
    {
        if (text.Length is not (7 or 9) || text[0] != '#' || !uint.TryParse(text[1..], NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out var v)) return null;
        return text.Length == 7 ? 0xFF000000u | v : v << 24 | v >> 8;
    }
}

/// <summary>A table a script writes on the chart. Row by row; a cell nothing was written in is empty.</summary>
public sealed record ScriptTable(string Place, IReadOnlyList<IReadOnlyList<(string Text, uint? Ground)>> Rows)
{
    private const int MostRows = 40, MostColumns = 12;

    public static ScriptTable? Read(JsonNode t)
    {
        var cells = J.List(t, "cells").Select(c => (Row: J.L(c, "row"), Col: J.L(c, "col"), Text: J.S(c, "text").Replace('\n', ' ').Trim(), Ground: ScriptRun.ColourOf(J.S(c, "bg_color"))))
            .Where(c => c.Row is >= 0 and < MostRows && c.Col is >= 0 and < MostColumns).ToList();
        if (cells.All(c => c.Text.Length == 0)) return null;
        var rows = Enumerable.Range(0, (int)cells.Max(c => c.Row) + 1).Select(_ => new (string, uint?)[cells.Max(c => c.Col) + 1]).ToList();
        foreach (var row in rows) Array.Fill(row, ("", null));
        foreach (var c in cells) rows[(int)c.Row][c.Col] = (c.Text.Length > 60 ? c.Text[..59] + "…" : c.Text, c.Ground);
        return new(J.S(t, "position").ToLowerInvariant(), rows);
    }
}

public sealed record ScriptLevel(double Price, string Title, uint? Colour);
/// <summary>A sign or words at a candle. <paramref name="Side"/>: 1 under its price, −1 over it.</summary>
/// <param name="Along">The candles its line runs over: the name stays on the part of it that is in view.</param>
public sealed record ScriptMark(int At, double Price, bool? Up, int Side, string Text, uint? Colour, (int From, int To)? Along = null);
public sealed record ScriptSegment(long T1, double P1, long T2, double P2, uint? Colour, int Width);
