using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>A rectangle on the desktop, in screen pixels (monitors to the left or above have negative positions).</summary>
public readonly record struct ScreenRect(int X, int Y, int Width, int Height)
{
    public int Right => X + Width;
    public int Bottom => Y + Height;
}

/// <summary>One window's chart and where the window sat. No bounds means "let Windows place it".</summary>
public sealed record ChartWindowState(string Symbol, string Timeframe, ScreenRect? Bounds, bool Maximised)
{
    public ChartView View { get; init; } = new();
}

/// <summary>Dark and light follow Windows unless the user chooses.</summary>
public enum ThemeChoice
{
    System,
    Dark,
    Light,
}

/// <summary>
/// What the app remembers between runs: the colour choices, the main window and
/// every chart window that was open, each with its market, timeframe and place.
/// Reading is forgiving: a damaged file is a fresh start, a damaged entry is dropped.
/// </summary>
public sealed class DesktopState
{
    public const int MaxChartWindows = 12;
    public const string DefaultSymbol = "XAUUSD";

    /// <summary>Null until the user chooses; the brand's default applies until then.</summary>
    public ChartPalette? Palette { get; set; }

    public ThemeChoice Theme { get; set; } = ThemeChoice.System;

    public ChartWindowState Main { get; set; } = new(DefaultSymbol, Timeframes.Default, null, false);

    public List<ChartWindowState> ChartWindows { get; } = new();

    /// <summary>Each market's drawings, shared by every window that shows it.</summary>
    public Dictionary<string, List<Drawing>> Drawings { get; } = new();

    /// <summary>The member, chart and drawings as of the last sync with the user's other apps.</summary>
    public long SyncedUser { get; set; }
    public ChartView? SyncedView { get; set; }
    public Dictionary<string, List<Drawing>> SyncedDrawings { get; } = new();

    /// <summary>Views saved while signed out, in the form every app shares (SavedViews).</summary>
    public JsonObject LocalViews { get; private set; } = new();

    public string ToJson()
    {
        using var stream = new MemoryStream();
        using (var w = new Utf8JsonWriter(stream, new JsonWriterOptions { Indented = true }))
        {
            w.WriteStartObject();
            w.WriteNumber("version", 1);
            if (Palette is { } palette) w.WriteString("palette", palette == ChartPalette.ColourBlind ? "colourBlind" : "standard");
            w.WriteString("theme", Theme switch { ThemeChoice.Dark => "dark", ThemeChoice.Light => "light", _ => "system" });
            w.WritePropertyName("main");
            WriteWindow(w, Main);
            w.WriteStartArray("chartWindows");
            foreach (var window in ChartWindows.Take(MaxChartWindows)) WriteWindow(w, window);
            w.WriteEndArray();
            WriteDrawings(w, "drawings", Drawings);
            WriteDrawings(w, "syncedDrawings", SyncedDrawings);
            if (LocalViews.Count > 0)
            {
                w.WritePropertyName("localViews");
                LocalViews.WriteTo(w);
            }
            w.WriteNumber("syncedUser", SyncedUser);
            if (SyncedView is { } synced)
            {
                w.WriteStartObject("synced");
                WriteView(w, synced);
                w.WriteEndObject();
            }
            w.WriteEndObject();
        }
        return Encoding.UTF8.GetString(stream.ToArray());
    }

    private static void WriteDrawings(Utf8JsonWriter w, string name, Dictionary<string, List<Drawing>> markets)
    {
        w.WriteStartObject(name);
        foreach (var (symbol, drawings) in markets)
        {
            if (drawings.Count == 0) continue;
            w.WriteStartArray(symbol);
            foreach (var d in drawings.Take(DrawingSet.MaxDrawings))
            {
                w.WriteStartObject();
                w.WriteString("id", d.Id);
                w.WriteString("kind", d.Kind.ToString());
                w.WriteNumber("t1", d.Time1);
                w.WriteNumber("p1", d.Price1);
                w.WriteNumber("t2", d.Time2);
                w.WriteNumber("p2", d.Price2);
                w.WriteEndObject();
            }
            w.WriteEndArray();
        }
        w.WriteEndObject();
    }

    public static DesktopState FromJson(string? json)
    {
        var state = new DesktopState();
        if (string.IsNullOrWhiteSpace(json)) return state;
        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object) return state;
            state.Palette = Text(root, "palette") switch
            {
                "colourBlind" => ChartPalette.ColourBlind,
                "standard" => ChartPalette.Standard,
                _ => null,
            };
            state.Theme = Text(root, "theme") switch
            {
                "dark" => ThemeChoice.Dark,
                "light" => ThemeChoice.Light,
                _ => ThemeChoice.System,
            };
            ReadDrawings(root, "drawings", state.Drawings);
            ReadDrawings(root, "syncedDrawings", state.SyncedDrawings);
            if (root.TryGetProperty("localViews", out var local) && local.ValueKind == JsonValueKind.Object)
                state.LocalViews = (JsonObject)JsonNode.Parse(local.GetRawText())!;
            if (Long(root, "syncedUser", out var user)) state.SyncedUser = user;
            if (root.TryGetProperty("synced", out var synced) && synced.ValueKind == JsonValueKind.Object) state.SyncedView = ReadView(synced);
            if (root.TryGetProperty("main", out var main) && main.ValueKind == JsonValueKind.Object)
            {
                // The main window always opens, so a damaged market falls back instead of dropping it.
                var read = ReadWindow(main, DefaultSymbol);
                if (read is not null) state.Main = read;
            }
            if (root.TryGetProperty("chartWindows", out var windows) && windows.ValueKind == JsonValueKind.Array)
            {
                foreach (var entry in windows.EnumerateArray())
                {
                    if (state.ChartWindows.Count >= MaxChartWindows) break;
                    if (ReadWindow(entry, null) is { } window) state.ChartWindows.Add(window);
                }
            }
        }
        catch (JsonException)
        {
            return new DesktopState();
        }
        return state;
    }

    private static void ReadDrawings(JsonElement root, string name, Dictionary<string, List<Drawing>> into)
    {
        if (!root.TryGetProperty(name, out var markets) || markets.ValueKind != JsonValueKind.Object) return;
        foreach (var market in markets.EnumerateObject())
        {
            if (market.Value.ValueKind != JsonValueKind.Array) continue;
            var list = new List<Drawing>();
            foreach (var e in market.Value.EnumerateArray())
            {
                if (e.ValueKind != JsonValueKind.Object || list.Count >= DrawingSet.MaxDrawings) continue;
                if (!Enum.TryParse<DrawingKind>(Text(e, "kind"), out var kind) || !Enum.IsDefined(kind)) continue;
                if (!Long(e, "t1", out var t1) || !Long(e, "t2", out var t2) || !Number(e, "p1", out var p1) || !Number(e, "p2", out var p2)) continue;
                var made = new Drawing(kind, t1, p1, t2, p2);
                list.Add(Text(e, "id") is { Length: > 0 } id ? made with { Id = id } : made);
            }
            if (list.Count > 0) into[market.Name] = list;
        }
    }

    private static void WriteView(Utf8JsonWriter w, ChartView view)
    {
        w.WriteStartObject("view");
        w.WriteString("style", view.Style.ToString());
        w.WriteBoolean("log", view.Log);
        w.WriteBoolean("ema20", view.Ema20);
        w.WriteBoolean("ema50", view.Ema50);
        w.WriteBoolean("ema200", view.Ema200);
        w.WriteBoolean("bollinger", view.Bollinger);
        w.WriteBoolean("rsi", view.Rsi);
        w.WriteString("compare", view.Compare);
        w.WriteString("studies", view.Studies);
        w.WriteEndObject();
    }

    private static ChartView ReadView(JsonElement entry)
    {
        if (!entry.TryGetProperty("view", out var v) || v.ValueKind != JsonValueKind.Object) return new ChartView();
        bool On(string name) => v.TryGetProperty(name, out var e) && e.ValueKind == JsonValueKind.True;
        var compare = (Text(v, "compare") ?? "").Trim().ToUpperInvariant();
        return new ChartView
        {
            Style = Enum.TryParse<CandleStyle>(Text(v, "style"), out var style) && Enum.IsDefined(style) ? style : CandleStyle.Candles,
            Log = On("log"),
            Ema20 = On("ema20"),
            Ema50 = On("ema50"),
            Ema200 = On("ema200"),
            Bollinger = On("bollinger"),
            Rsi = On("rsi"),
            Compare = compare.Length <= 24 && compare.All(char.IsLetterOrDigit) ? compare : "",
        }.WithStudies((Text(v, "studies") ?? "").Split(','));
    }

    private static bool Long(JsonElement e, string name, out long value)
    {
        value = 0;
        return e.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetInt64(out value);
    }

    private static bool Number(JsonElement e, string name, out double value)
    {
        value = 0;
        return e.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetDouble(out value)
               && double.IsFinite(value) && value > 0;
    }

    private static void WriteWindow(Utf8JsonWriter w, ChartWindowState window)
    {
        w.WriteStartObject();
        w.WriteString("symbol", window.Symbol);
        w.WriteString("timeframe", window.Timeframe);
        if (window.Bounds is { } b)
        {
            w.WriteStartObject("bounds");
            w.WriteNumber("x", b.X);
            w.WriteNumber("y", b.Y);
            w.WriteNumber("width", b.Width);
            w.WriteNumber("height", b.Height);
            w.WriteEndObject();
        }
        w.WriteBoolean("maximised", window.Maximised);
        var view = window.View;
        WriteView(w, view);
        w.WriteEndObject();
    }

    private static ChartWindowState? ReadWindow(JsonElement entry, string? symbolFallback)
    {
        if (entry.ValueKind != JsonValueKind.Object) return null;
        var symbol = (Text(entry, "symbol") ?? "").Trim().ToUpperInvariant();
        if (symbol.Length == 0 || symbol.Length > 24 || !symbol.All(char.IsLetterOrDigit))
        {
            if (symbolFallback is null) return null;
            symbol = symbolFallback;
        }
        var timeframe = (Text(entry, "timeframe") ?? "").Trim().ToUpperInvariant();
        if (!Timeframes.IsKnown(timeframe)) timeframe = Timeframes.Default;
        ScreenRect? bounds = null;
        if (entry.TryGetProperty("bounds", out var b) && b.ValueKind == JsonValueKind.Object
            && Int(b, "x", out var x) && Int(b, "y", out var y) && Int(b, "width", out var width) && Int(b, "height", out var height)
            && width > 0 && height > 0)
        {
            bounds = new ScreenRect(x, y, width, height);
        }
        var maximised = entry.TryGetProperty("maximised", out var m) && m.ValueKind == JsonValueKind.True;
        return new ChartWindowState(symbol, timeframe, bounds, maximised) { View = ReadView(entry) };
    }

    private static string? Text(JsonElement e, string name) =>
        e.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() : null;

    private static bool Int(JsonElement e, string name, out int value)
    {
        value = 0;
        return e.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetInt32(out value);
    }
}

/// <summary>Puts a remembered window back where it can be seen and used.</summary>
public static class WindowPlacement
{
    public const int MinWidth = 480;
    public const int MinHeight = 320;
    public const int CascadeStep = 32;

    /// <summary>How much of a window must be on a monitor for it to count as reachable.</summary>
    private const int MinVisibleWidth = 160;
    private const int MinVisibleHeight = 80;

    /// <summary>
    /// The remembered place, unchanged when enough of it is still on a monitor
    /// (so a snapped window comes back exactly); otherwise centred on the first
    /// (main) monitor. Never bigger than the monitor it lands on.
    /// </summary>
    public static ScreenRect Fit(ScreenRect wanted, IReadOnlyList<ScreenRect> workAreas)
    {
        if (workAreas.Count == 0) return wanted;
        var width = Math.Max(MinWidth, wanted.Width);
        var height = Math.Max(MinHeight, wanted.Height);
        var sized = new ScreenRect(wanted.X, wanted.Y, width, height);

        foreach (var area in workAreas)
        {
            var overlapW = Math.Min(sized.Right, area.Right) - Math.Max(sized.X, area.X);
            var overlapH = Math.Min(sized.Bottom, area.Bottom) - Math.Max(sized.Y, area.Y);
            // The title bar is at the top: its strip must be on this monitor to be grabbed.
            var titleOnArea = sized.Y >= area.Y - 8 && sized.Y < area.Bottom - MinVisibleHeight / 2;
            if (overlapW < MinVisibleWidth || overlapH < MinVisibleHeight || !titleOnArea) continue;
            if (sized.Width <= area.Width && sized.Height <= area.Height) return sized;
            var w = Math.Min(sized.Width, area.Width);
            var h = Math.Min(sized.Height, area.Height);
            return new ScreenRect(
                Math.Clamp(sized.X, area.X, area.Right - w),
                Math.Clamp(sized.Y, area.Y, area.Bottom - h),
                w, h);
        }

        var main = workAreas[0];
        var fitW = Math.Min(sized.Width, main.Width);
        var fitH = Math.Min(sized.Height, main.Height);
        return new ScreenRect(main.X + (main.Width - fitW) / 2, main.Y + (main.Height - fitH) / 2, fitW, fitH);
    }

    /// <summary>Where a new window opens next to <paramref name="from"/>: a step down and right, back to the top left when it would run off.</summary>
    public static ScreenRect Cascade(ScreenRect from, ScreenRect workArea)
    {
        var w = Math.Min(from.Width, workArea.Width);
        var h = Math.Min(from.Height, workArea.Height);
        var x = from.X + CascadeStep;
        var y = from.Y + CascadeStep;
        if (x + w > workArea.Right || y + h > workArea.Bottom || x < workArea.X || y < workArea.Y)
        {
            x = workArea.X + CascadeStep;
            y = workArea.Y + CascadeStep;
            if (x + w > workArea.Right) x = workArea.X;
            if (y + h > workArea.Bottom) y = workArea.Y;
        }
        return new ScreenRect(x, y, w, h);
    }
}
