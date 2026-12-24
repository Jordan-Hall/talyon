using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One of the engine's studies, as the picker lists it.</summary>
public sealed record StudyInfo(string Key, string Name, string About, string Group, bool OwnPane, bool Volume, bool Listed)
{
    /// <summary>Its usual settings, as the engine takes them.</summary>
    public string Spec { get; init; } = "";
}

public sealed record StudyBox(string Name, long Start, long End, double High, double Low);

/// <summary>A study worked out for one set of candles: a value per candle and line, NaN where there is none.</summary>
public sealed class DrawnStudy
{
    public string Key { get; init; } = "";
    public string Name { get; init; } = "";
    public bool OwnPane { get; init; }
    public bool Volume { get; init; }
    public IReadOnlyList<double[]> Lines { get; init; } = Array.Empty<double[]>();
    public IReadOnlyList<StudyBox> Boxes { get; init; } = Array.Empty<StudyBox>();
    /// <summary>Whether the trend is up at each candle.</summary>
    public IReadOnlyList<bool?> Flags { get; init; } = Array.Empty<bool?>();
    public IReadOnlyList<string> Roles { get; init; } = Array.Empty<string>();
    public IReadOnlyList<double> Levels { get; init; } = Array.Empty<double>();
    public (double Low, double High)? Range { get; init; }
    /// <summary>What a script adds: its own colours and widths, levels at a price, signs, lines and shaded candles.</summary>
    public IReadOnlyList<uint?> Colours { get; init; } = Array.Empty<uint?>();
    public IReadOnlyList<int> Widths { get; init; } = Array.Empty<int>();
    public IReadOnlyList<ScriptLevel> PriceLevels { get; init; } = Array.Empty<ScriptLevel>();
    public IReadOnlyList<ScriptMark> Marks { get; init; } = Array.Empty<ScriptMark>();
    public IReadOnlyList<ScriptSegment> Segments { get; init; } = Array.Empty<ScriptSegment>();
    public IReadOnlyList<(int At, uint Colour)> Backs { get; init; } = Array.Empty<(int, uint)>();
    /// <summary>Candles a script paints, by their place.</summary>
    public IReadOnlyDictionary<int, uint> BarColours { get; init; } = new Dictionary<int, uint>();
    public IReadOnlyList<ScriptTable> Tables { get; init; } = Array.Empty<ScriptTable>();

    /// <summary>The same drawing under another key, so it can be moved with what is kept for that one.</summary>
    public DrawnStudy As(string key) => new()
    {
        Key = key, Name = Name, OwnPane = OwnPane, Volume = Volume, Lines = Lines, Boxes = Boxes, Flags = Flags, Roles = Roles, Levels = Levels, Range = Range,
        Colours = Colours, Widths = Widths, PriceLevels = PriceLevels, Marks = Marks, Segments = Segments, Backs = Backs, BarColours = BarColours, Tables = Tables,
    };

    public uint? Colour(int line) => line < Colours.Count ? Colours[line] : null;
    public int Wide(int line) => line < Widths.Count ? Widths[line] : 1;

    public string Role(int line) => line < Roles.Count ? Roles[line] : "main";

    public double At(int line, int i) =>
        line >= 0 && line < Lines.Count && i >= 0 && i < Lines[line].Length ? Lines[line][i] : double.NaN;

    public bool? Flag(int i) => i >= 0 && i < Flags.Count ? Flags[i] : null;

    public string PaneName => (Name.Length > 0 ? Name : Key) + (Key == "cvd" ? ", estimated from candles" : Volume ? ", tick volume" : "");

    /// <summary>The fixed scale, or what is on screen with the levels that belong to it. Null when there is nothing to draw.</summary>
    public (double Low, double High)? Scale(int from, int to)
    {
        var (lo, hi) = (double.PositiveInfinity, double.NegativeInfinity);
        for (var n = 0; n < Lines.Count; n++)
            for (var i = from; i <= to; i++)
                if (At(n, i) is var v && double.IsFinite(v)) (lo, hi) = (Math.Min(lo, v), Math.Max(hi, v));
        if (lo > hi) return null;
        if (Range is { } r && r.High > r.Low) return r;
        foreach (var v in Roles.Contains("histogram") ? Levels.Append(0) : Levels) (lo, hi) = (Math.Min(lo, v), Math.Max(hi, v));
        if (hi > lo) return (lo, hi);
        var pad = lo == 0 ? 1 : Math.Abs(lo) * 0.01;
        return (lo - pad, hi + pad);
    }
}

/// <summary>What the engine (gd-studies) is asked and answers. Every app draws the same numbers.</summary>
public static class EngineStudies
{
    /// <summary>Every study this build's engine draws. Empty until it has loaded.</summary>
    public static IReadOnlyList<StudyInfo> Catalogue { get; set; } = Array.Empty<StudyInfo>();

    public static bool IsKey(string key) => key.Length is > 0 and <= 40 && key.All(c => char.IsAsciiLetterOrDigit(c) || c == '_');

    public static List<StudyInfo> ReadCatalogue(string json)
    {
        var list = new List<StudyInfo>();
        try
        {
            using var doc = JsonDocument.Parse(json);
            foreach (var s in doc.RootElement.GetProperty("studies").EnumerateArray())
                list.Add(new StudyInfo(Text(s, "key"), Text(s, "name"), Text(s, "about"), Text(s, "group"), Text(s, "pane") == "sub", True(s, "volume"), True(s, "listed"))
                {
                    Spec = s.TryGetProperty("spec", out var spec) && spec.ValueKind == JsonValueKind.Object ? spec.GetRawText() : "",
                });
        }
        catch (Exception e) when (e is JsonException or KeyNotFoundException or InvalidOperationException)
        {
            list.Clear();
        }
        return list;
    }

    /// <param name="settings">Each study's own settings; one that has none is drawn at its usual.</param>
    public static string Request(IReadOnlyList<Bar> bars, IEnumerable<string> keys, JsonObject? settings = null) => JsonSerializer.Serialize(new
    {
        bars = bars.Select(b => new { time = b.Time, open = b.Open, high = b.High, low = b.Low, close = b.Close, volume = b.Volume }),
        specs = keys.Select(key =>
        {
            // The engine draws a study named by its key at its usual settings, and one given in full as it is given.
            return settings?[key] is JsonObject && StudySettings.SpecOf(settings, key) is { Count: > 0 } full && full["kind"] is not null
                ? full : new JsonObject { ["key"] = key };
        }),
    });

    public static List<DrawnStudy> Read(string json)
    {
        var list = new List<DrawnStudy>();
        try
        {
            using var doc = JsonDocument.Parse(json);
            foreach (var s in doc.RootElement.GetProperty("studies").EnumerateArray())
            {
                list.Add(new DrawnStudy
                {
                    Key = Text(s, "key"),
                    Name = Text(s, "name"),
                    OwnPane = Text(s, "pane") == "sub",
                    Volume = True(s, "volume"),
                    Lines = Items(s, "lines").Select(l => Items(l, "values").Select(Number).ToArray()).ToList(),
                    Boxes = Items(s, "boxes").Select(b => new StudyBox(Text(b, "name"), b.GetProperty("start_time").GetInt64(), b.GetProperty("end_time").GetInt64(), b.GetProperty("high").GetDouble(), b.GetProperty("low").GetDouble())).ToList(),
                    Flags = Items(s, "flags").Select(f => f.ValueKind switch { JsonValueKind.True => true, JsonValueKind.False => false, _ => (bool?)null }).ToList(),
                    Roles = Items(s, "roles").Select(r => r.GetString() ?? "").ToList(),
                    Levels = Items(s, "levels").Select(Number).Where(double.IsFinite).ToList(),
                    Range = Items(s, "range").Select(Number).ToList() is { Count: 2 } r ? (r[0], r[1]) : null,
                });
            }
        }
        catch (Exception e) when (e is JsonException or KeyNotFoundException or InvalidOperationException or FormatException)
        {
            list.Clear();
        }
        return list;
    }

    /// <summary>Enough figures to read whether the value is 1.0842 or 54,000.</summary>
    public static string Value(double v)
    {
        var size = Math.Abs(v);
        var format = size >= 1000 ? "#,0" : size >= 10 ? "F1" : size >= 0.1 ? "F2" : size == 0 ? "F0" : "F5";
        return v.ToString(format, CultureInfo.InvariantCulture);
    }

    /// <summary>How many panes fit under the candles, and how tall each is. The candles keep at least 160 px, except that one pane always shows.</summary>
    public static (int Count, double Each) Panes(int wanted, double height)
    {
        // A window too short for both keeps the candles.
        if (wanted <= 0 || height < 160) return (0, 0);
        var best = Math.Round(Math.Clamp(height * 0.22, 60, 160));
        if (wanted == 1) return (1, best);
        var room = height - 160;
        var count = (int)Math.Clamp(Math.Floor(room / 48), 1, wanted);
        return count == 1 ? (1, best) : (count, Math.Floor(Math.Min(Math.Min(120, best), room / count)));
    }

    private static IEnumerable<JsonElement> Items(JsonElement e, string name) =>
        e.TryGetProperty(name, out var a) && a.ValueKind == JsonValueKind.Array ? a.EnumerateArray() : Enumerable.Empty<JsonElement>();

    private static string Text(JsonElement e, string name) => e.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString()! : "";
    private static bool True(JsonElement e, string name) => e.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.True;
    private static double Number(JsonElement e) => e.ValueKind == JsonValueKind.Number ? e.GetDouble() : double.NaN;
}
