using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

public enum DrawingKind
{
    Trend,
    Horizontal,
    Rectangle,
    Fibonacci,
    Text,
}

/// <summary>One drawing, held by time and price so it stays put on every timeframe.</summary>
public sealed record Drawing(DrawingKind Kind, long Time1, double Price1, long Time2, double Price2)
{
    /// <summary>The same on every app that shows it.</summary>
    public string Id { get; init; } = Guid.NewGuid().ToString();

    /// <summary>"#38bdf8", or empty for the usual colour.</summary>
    public string Colour { get; init; } = "";
    public int Width { get; init; } = 1;
    /// <summary>What it says on the chart. For <see cref="DrawingKind.Text"/> that is all there is of it.</summary>
    public string Words { get; init; } = "";
    /// <summary>It is put down with one click and has no second end.</summary>
    public bool OnePoint => Kind is DrawingKind.Horizontal or DrawingKind.Text;
    public const int MostWords = 200;

    /// <summary>Words as the chart and every other app can hold them: one line, no control signs.</summary>
    public static string Plain(string typed)
    {
        var s = string.Join(' ', new string(typed.Select(c => char.IsControl(c) ? ' ' : c).ToArray()).Split(' ', StringSplitOptions.RemoveEmptyEntries));
        return s.EnumerateRunes().Count() <= MostWords ? s : string.Concat(s.EnumerateRunes().Take(MostWords));
    }

    public static bool IsColour(string s) => s.Length == 7 && s[0] == '#' && s.Skip(1).All(char.IsAsciiHexDigit);

    /// <summary>The whole drawing taken along by a drag.</summary>
    public Drawing Moved(long seconds, double price) => this with
    {
        Time1 = Time1 + seconds, Time2 = Time2 + seconds, Price1 = Math.Max(1e-9, Price1 + price), Price2 = Math.Max(1e-9, Price2 + price),
    };

    /// <summary>One end put somewhere else.</summary>
    public Drawing WithEnd(bool first, long time, double price) => first
        ? this with { Time1 = time, Price1 = price, Time2 = OnePoint ? time : Time2, Price2 = OnePoint ? price : Price2 }
        : this with { Time2 = time, Price2 = price };

    public static readonly double[] FibLevels = { 0, 0.236, 0.382, 0.5, 0.618, 0.786, 1 };

    /// <summary>The price of a Fibonacci level: 0% is where the drag ended, 100% where it began.</summary>
    public double FibPrice(double level) => Price2 + (Price1 - Price2) * level;
}

/// <summary>A market's drawings, with undo and redo.</summary>
public sealed class DrawingSet
{
    public const int MaxDrawings = 200;
    private const int MaxSteps = 100;
    private readonly List<IReadOnlyList<Drawing>> _undo = new();
    private readonly List<IReadOnlyList<Drawing>> _redo = new();

    public IReadOnlyList<Drawing> Items { get; private set; } = Array.Empty<Drawing>();
    public bool CanUndo => _undo.Count > 0;
    public bool CanRedo => _redo.Count > 0;

    public void Load(IEnumerable<Drawing> items)
    {
        Items = items.Take(MaxDrawings).ToArray();
        _undo.Clear();
        _redo.Clear();
    }

    public bool Add(Drawing drawing)
    {
        if (Items.Count >= MaxDrawings) return false;
        Change(Items.Append(drawing).ToArray());
        return true;
    }

    public void Remove(Drawing drawing)
    {
        var next = Items.Where(d => !ReferenceEquals(d, drawing)).ToArray();
        if (next.Length != Items.Count) Change(next);
    }

    /// <summary>A drawing moved or restyled, in its own place in the list.</summary>
    public void Replace(Drawing was, Drawing now)
    {
        if (was == now || !Items.Any(d => ReferenceEquals(d, was))) return;
        Change(Items.Select(d => ReferenceEquals(d, was) ? now : d).ToArray());
    }

    public void Clear()
    {
        if (Items.Count > 0) Change(Array.Empty<Drawing>());
    }

    public void Undo() => Step(_undo, _redo);

    public void Redo() => Step(_redo, _undo);

    private void Change(IReadOnlyList<Drawing> next)
    {
        _undo.Add(Items);
        if (_undo.Count > MaxSteps) _undo.RemoveAt(0);
        _redo.Clear();
        Items = next;
    }

    private void Step(List<IReadOnlyList<Drawing>> from, List<IReadOnlyList<Drawing>> to)
    {
        if (from.Count == 0) return;
        to.Add(Items);
        Items = from[^1];
        from.RemoveAt(from.Count - 1);
    }
}

public static class ChartDrawings
{
    /// <summary>The (fractional) candle index of a time, continuing past either end of the history.</summary>
    public static double IndexOf(IReadOnlyList<Bar> bars, long time, long timeframeSeconds)
    {
        if (bars.Count == 0) return 0;
        var tf = (double)Math.Max(1, timeframeSeconds);
        if (time <= bars[0].Time) return (time - bars[0].Time) / tf;
        if (time >= bars[^1].Time) return bars.Count - 1 + (time - bars[^1].Time) / tf;
        int lo = 0, hi = bars.Count - 1;
        while (hi - lo > 1)
        {
            var mid = (lo + hi) / 2;
            if (bars[mid].Time <= time) lo = mid;
            else hi = mid;
        }
        // A time inside a market closure belongs at the end of the candle before it.
        return lo + Math.Min(1, (time - bars[lo].Time) / Math.Min(tf, bars[hi].Time - bars[lo].Time));
    }

    public static long TimeAt(IReadOnlyList<Bar> bars, double index, long timeframeSeconds)
    {
        if (bars.Count == 0) return 0;
        var tf = Math.Max(1, timeframeSeconds);
        var i = Math.Clamp((int)Math.Floor(index), 0, bars.Count - 1);
        var part = index - i;
        // Inside the history a candle's share of its own length, so it never strays into the next one.
        return bars[i].Time + (long)Math.Round(part * tf);
    }

    /// <summary>The topmost drawing within <paramref name="reach"/> pixels of a point, or null.</summary>
    public static Drawing? At(IReadOnlyList<Drawing> drawings, Func<long, double> x, Func<double, double> y, double px, double py, double reach = 6)
    {
        for (var i = drawings.Count - 1; i >= 0; i--)
        {
            var d = drawings[i];
            var (x1, y1, x2, y2) = (x(d.Time1), y(d.Price1), x(d.Time2), y(d.Price2));
            var (left, right) = (Math.Min(x1, x2), Math.Max(x1, x2));
            var across = px >= left - reach && px <= right + reach;
            var hit = d.Kind switch
            {
                DrawingKind.Horizontal => Math.Abs(py - y1) <= reach,
                // About as wide as its letters.
                DrawingKind.Text => Math.Abs(py - y1) <= 9 && px >= x1 - reach && px <= x1 + 12 + Math.Max(3, d.Words.Length) * 6.5,
                DrawingKind.Trend => Distance(px, py, x1, y1, x2, y2) <= reach,
                DrawingKind.Fibonacci => across && Drawing.FibLevels.Any(l => Math.Abs(py - y(d.FibPrice(l))) <= reach),
                _ => new[] { (x1, y1, x2, y1), (x1, y2, x2, y2), (x1, y1, x1, y2), (x2, y1, x2, y2) }
                    .Any(e => Distance(px, py, e.Item1, e.Item2, e.Item3, e.Item4) <= reach),
            };
            if (hit) return d;
        }
        return null;
    }

    private static double Distance(double px, double py, double x1, double y1, double x2, double y2)
    {
        var (dx, dy) = (x2 - x1, y2 - y1);
        var len = dx * dx + dy * dy;
        var t = len <= 0 ? 0 : Math.Clamp(((px - x1) * dx + (py - y1) * dy) / len, 0, 1);
        return Math.Sqrt(Math.Pow(px - x1 - t * dx, 2) + Math.Pow(py - y1 - t * dy, 2));
    }

    public static string FibLabel(double level, double price, int digits) =>
        (level * 100).ToString("0.#", CultureInfo.InvariantCulture) + "%  " + PriceAxis.FormatPrice(price, digits);
}
