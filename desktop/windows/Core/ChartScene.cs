using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>A filled rectangle in chart coordinates (device-independent pixels), colour 0xAARRGGBB.</summary>
public readonly record struct SceneRect(double X, double Y, double W, double H, uint Colour);

public enum SceneTextKind
{
    /// <summary>X is the left edge; Y is the vertical centre.</summary>
    PriceAxis,
    /// <summary>X is the left edge; Y is the vertical centre of the time strip.</summary>
    TimeAxis,
}

public sealed record SceneText(string Text, double X, double Y, SceneTextKind Kind);

/// <summary>A level's tag: its name and price, right-aligned at <see cref="Right"/>, centred on <see cref="Y"/>.</summary>
public sealed record ScenePill(string Text, double Right, double Y, uint Accent, bool Taken);

/// <summary>The current-price tag in the price strip: the price and, under it, the time to the candle's close.</summary>
public sealed record SceneTag(string Price, string? Countdown, double Y, double Top, double Height);

public sealed class ChartSceneInput
{
    public required IReadOnlyList<Bar> Bars { get; init; }
    public required ChartViewport Viewport { get; init; }
    public required double Width { get; init; }
    public required double Height { get; init; }
    /// <summary>The market's decimals.</summary>
    public required int Digits { get; init; }
    public required long TimeframeSeconds { get; init; }
    /// <summary>The live price, or 0 to use the last candle's close.</summary>
    public double LastPrice { get; init; }
    public DayLevels? Levels { get; init; }
    public required ChartColours Colours { get; set; }
    /// <summary>The axis text size, in pixels.</summary>
    public required double FontSize { get; init; }
    /// <summary>The width of a piece of axis text, in pixels.</summary>
    public required Func<string, double> Measure { get; init; }
    public required long NowUnix { get; init; }
    public TimeZoneInfo TimeZone { get; init; } = TimeZoneInfo.Local;
    public ChartView View { get; init; } = new();
    public IReadOnlyList<Drawing> Drawings { get; init; } = Array.Empty<Drawing>();
    /// <summary>Candles of the market in <see cref="ChartView.Compare"/>, on the same candle length.</summary>
    public IReadOnlyList<Bar> CompareBars { get; init; } = Array.Empty<Bar>();
    /// <summary>The engine's studies, worked out for exactly these candles.</summary>
    public IReadOnlyList<DrawnStudy> Studies { get; init; } = Array.Empty<DrawnStudy>();
}

/// <summary>
/// Everything one chart frame draws, worked out without touching the screen:
/// rectangles to paint (ground, grid, candles, lines), the axis text, the level
/// tags and the current-price tag. It follows the Android chart
/// (chart/ChartCanvas.kt): labels on round steps with the market's digits, a
/// label every line and a half, a dashed current-price line with its tag and
/// candle countdown, and the previous day's high and low as tagged lines.
/// </summary>
public sealed class ChartScene
{
    public List<SceneRect> Rects { get; } = new();
    public List<SceneText> Texts { get; } = new();
    public List<ScenePill> Pills { get; } = new();
    public SceneTag? LastTag { get; private set; }

    public double PlotWidth { get; private set; }
    public double PlotHeight { get; private set; }
    /// <summary>The height of the indicator strip under the candles, or 0.</summary>
    public double PaneHeight { get; private set; }
    /// <summary>Where the time strip starts.</summary>
    public double AxisTop => PlotHeight + PaneHeight;
    public bool Log { get; private set; }
    public double PriceAxisWidth { get; private set; }
    public double TimeAxisHeight { get; private set; }
    public double PriceMin { get; private set; }
    public double PriceMax { get; private set; }
    public bool HasPrices => PriceMax > PriceMin;

    public double YOf(double price)
    {
        if (!HasPrices) return 0;
        if (!Log) return (PriceMax - price) / (PriceMax - PriceMin) * PlotHeight;
        return Math.Log(PriceMax / Math.Max(price, 1e-12)) / Math.Log(PriceMax / PriceMin) * PlotHeight;
    }

    public double PriceOf(double y)
    {
        if (!HasPrices) return 0;
        return Log ? PriceMax * Math.Pow(PriceMin / PriceMax, y / PlotHeight) : PriceMax - y / PlotHeight * (PriceMax - PriceMin);
    }

    /// <summary>Clock steps a time axis may use, as Android's TIME_STEPS.</summary>
    private static readonly long[] TimeSteps =
    {
        60, 5 * 60, 15 * 60, 30 * 60,
        3600, 2 * 3600, 4 * 3600, 6 * 3600, 12 * 3600,
        86_400, 2 * 86_400, 7 * 86_400, 14 * 86_400,
        30 * 86_400, 90 * 86_400, 180 * 86_400, 365 * 86_400,
    };

    public static long NiceTimeStep(double wantedSeconds, long barSeconds)
    {
        var floor = Math.Max(1, barSeconds);
        foreach (var s in TimeSteps)
        {
            if (s >= wantedSeconds && s >= floor) return s;
        }
        return Math.Max(TimeSteps[^1], floor);
    }

    public static ChartScene Build(ChartSceneInput input)
    {
        var scene = new ChartScene();
        var c = input.Colours;
        var font = input.FontSize;
        var digits = Math.Clamp(input.Digits, 0, 8);

        // The axes are as wide as their own text.
        scene.PriceAxisWidth = Math.Ceiling(input.Measure(new string('0', 6 + digits) + ".")) + 12;
        scene.TimeAxisHeight = font + 12;
        scene.PlotWidth = Math.Max(1, input.Width - scene.PriceAxisWidth);
        var chartHeight = Math.Max(1, input.Height - scene.TimeAxisHeight);
        var wantedPanes = (input.View.Rsi ? 1 : 0) + input.Studies.Count(s => s.OwnPane);
        var (paneCount, paneEach) = EngineStudies.Panes(wantedPanes, chartHeight);
        scene.PaneHeight = paneCount * paneEach;
        scene.PlotHeight = chartHeight - scene.PaneHeight;
        var plotW = scene.PlotWidth;
        var plotH = scene.PlotHeight;

        scene.Rects.Add(new SceneRect(0, 0, input.Width, input.Height, c.Background));

        var bars = input.View.Style == CandleStyle.HeikinAshi ? ChartStudies.HeikinAshi(input.Bars) : input.Bars;
        var view = input.Viewport;
        var real = input.Bars;
        var last = input.LastPrice > 0 && double.IsFinite(input.LastPrice) ? input.LastPrice : real.Count > 0 ? real[^1].Close : 0;
        var range = view.PriceRange(bars, last);
        if (range is null) return scene;
        (scene.PriceMin, scene.PriceMax) = range.Value;
        var (firstShown, lastShown) = view.VisibleRange(bars.Count);
        var compare = input.View.Compare.Length > 0 && input.CompareBars.Count > 0
            ? ChartStudies.Compare(real, input.CompareBars, firstShown, lastShown) : null;
        if (compare is { } shown)
        {
            var seen = shown.Values.Where(double.IsFinite).ToList();
            var pad = (Math.Max(scene.PriceMax, seen.Max()) - Math.Min(scene.PriceMin, seen.Min())) * 0.02;
            if (seen.Max() + pad > scene.PriceMax) scene.PriceMax = seen.Max() + pad;
            if (seen.Min() - pad < scene.PriceMin) scene.PriceMin = seen.Min() - pad;
        }
        // The margin below the lowest price can reach zero, which a log scale does not have.
        if (input.View.Log && scene.PriceMin <= 0)
            scene.PriceMin = Enumerable.Range(firstShown, lastShown - firstShown + 1).Min(i => bars[i].Low) * 0.9;
        scene.Log = input.View.Log && scene.PriceMin > 0;

        var lineHeight = font * PriceAxis.AxisLineHeight;
        var lastY = scene.YOf(last);
        var lastOnPlot = last > 0 && lastY >= 0 && lastY <= plotH;
        // The current-price tag, sized from the type: the countdown sits a full line under the price.
        var countdown = lastOnPlot ? Countdown(bars, input.TimeframeSeconds, input.NowUnix) : null;
        var tagLine = font * 1.15;
        var tagTop = lastY - tagLine * 0.75;
        var tagHeight = countdown is null ? tagLine * 1.25 : tagLine * 2.25;

        // Price grid and labels: round steps, a label every line and a half.
        var wanted = PriceAxis.WantedLabels(plotH, lineHeight);
        foreach (var tick in PriceAxis.Ticks(scene.PriceMin, scene.PriceMax, wanted, digits))
        {
            var y = scene.YOf(tick.Value);
            if (y < 0 || y > plotH) continue;
            scene.Rects.Add(new SceneRect(0, y, plotW, 1, c.Grid));
            // The current-price tag draws over the axis: no label under it or touching it.
            if (lastOnPlot && (Math.Abs(y - lastY) < lineHeight * 0.8 || (y + font * 0.6 > tagTop && y - font * 0.6 < tagTop + tagHeight))) continue;
            // Keep a label whole: not half off the top, not sitting on the time strip.
            if (y < font * 0.6 || y > plotH - font * 0.6) continue;
            scene.Texts.Add(new SceneText(tick.Text, plotW + 8, y, SceneTextKind.PriceAxis));
        }

        BuildTimeAxis(scene, input);
        if (input.View.Style == CandleStyle.Line) BuildLine(scene, input, real.Select(b => b.Close).ToArray(), c.Text);
        else BuildCandles(scene, input, bars);
        BuildStudies(scene, input, paneCount, paneEach, wantedPanes - paneCount);
        BuildDrawings(scene, input, digits);
        if (compare is { } laid)
        {
            BuildLine(scene, input, laid.Values, CompareColour);
            var sign = laid.Percent >= 0 ? "+" : "−";
            var percent = Math.Abs(laid.Percent).ToString("F2", CultureInfo.InvariantCulture);
            scene.Pills.Add(new ScenePill($"{input.View.Compare} {sign}{percent}%", plotW - 6, input.FontSize * 1.4, CompareColour, false));
        }
        BuildLevels(scene, input, digits);

        // The current price: a dashed line across the plot and a tag in the strip.
        if (lastOnPlot)
        {
            for (var x = 0.0; x < plotW; x += 12)
                scene.Rects.Add(new SceneRect(x, lastY, Math.Min(6, plotW - x), 1, c.LastPrice));
        }

        // The strips the axis labels sit on, and the rules that edge them.
        scene.Rects.Add(new SceneRect(plotW, 0, scene.PriceAxisWidth, input.Height, c.AxisBackground));
        scene.Rects.Add(new SceneRect(0, scene.AxisTop, input.Width, scene.TimeAxisHeight, c.AxisBackground));
        scene.Rects.Add(new SceneRect(plotW, 0, 1, scene.AxisTop, c.Grid));
        scene.Rects.Add(new SceneRect(0, plotH, input.Width, 1, c.Grid));
        for (var pane = 1; pane <= paneCount; pane++) scene.Rects.Add(new SceneRect(0, plotH + pane * paneEach, input.Width, 1, c.Grid));

        if (lastOnPlot)
        {
            scene.Rects.Add(new SceneRect(plotW, tagTop, scene.PriceAxisWidth, tagHeight, c.LastPrice));
            scene.LastTag = new SceneTag(PriceAxis.FormatPrice(last, digits), countdown, lastY, tagTop, tagHeight);
        }
        return scene;
    }

    /// <summary>"12:04" or "1:02:03" until the forming candle closes; null once it has run over.</summary>
    public static string? Countdown(IReadOnlyList<Bar> bars, long timeframeSeconds, long nowUnix)
    {
        if (bars.Count == 0 || timeframeSeconds <= 0) return null;
        var left = bars[^1].Time + timeframeSeconds - nowUnix;
        if (left <= 0 || left > timeframeSeconds) return null;
        return left >= 3600
            ? string.Create(CultureInfo.InvariantCulture, $"{left / 3600}:{left % 3600 / 60:00}:{left % 60:00}")
            : string.Create(CultureInfo.InvariantCulture, $"{left / 60}:{left % 60:00}");
    }

    private const uint Ema20Colour = 0xFF38BDF8u;
    private const uint Ema50Colour = 0xFFF59E0Bu;
    private const uint Ema200Colour = 0xFFA78BFAu;
    private const uint BandColour = 0xFF94A3B8u;
    private const uint CompareColour = 0xFFE879C6u;
    private const uint DrawingColour = 0xFF60A5FAu;

    private static void BuildStudies(ChartScene scene, ChartSceneInput input, int paneCount, double paneEach, int leftOut)
    {
        var v = input.View;
        var bars = input.Bars;
        if (v.Ema20) BuildLine(scene, input, ChartStudies.Ema(bars, 20), Ema20Colour);
        if (v.Ema50) BuildLine(scene, input, ChartStudies.Ema(bars, 50), Ema50Colour);
        if (v.Ema200) BuildLine(scene, input, ChartStudies.Ema(bars, 200), Ema200Colour);
        if (v.Bollinger)
        {
            var (mid, up, low) = ChartStudies.Bollinger(bars);
            BuildLine(scene, input, mid, Argb.WithAlpha(BandColour, 0.6));
            BuildLine(scene, input, up, BandColour);
            BuildLine(scene, input, low, BandColour);
        }
        foreach (var s in input.Studies.Where(s => !s.OwnPane)) ChartSceneStudies.OnPrice(scene, input, s);

        // Never a pane missing without a word.
        string After(int pane) => pane == paneCount - 1 && leftOut > 0 ? $"   (a taller window shows {leftOut} more)" : "";
        var at = v.Rsi ? 1 : 0;
        foreach (var s in input.Studies.Where(s => s.OwnPane).Take(Math.Max(0, paneCount - at)))
        {
            ChartSceneStudies.InPane(scene, input, s, scene.PlotHeight + at * paneEach, paneEach, After(at));
            at++;
        }
        if (!v.Rsi || paneCount == 0) return;
        var top = scene.PlotHeight;
        double Y(double value) => top + 4 + (100 - value) / 100 * (paneEach - 8);
        foreach (var level in new[] { 70, 30 })
        {
            scene.Rects.Add(new SceneRect(0, Y(level), scene.PlotWidth, 1, input.Colours.Grid));
            scene.Texts.Add(new SceneText(level.ToString(CultureInfo.InvariantCulture), scene.PlotWidth + 8, Y(level), SceneTextKind.PriceAxis));
        }
        var rsi = ChartStudies.Rsi(bars);
        BuildLine(scene, input, rsi, Ema200Colour, Y, top, top + paneEach);
        if (rsi.Length > 0 && double.IsFinite(rsi[^1]))
            scene.Texts.Add(new SceneText("RSI 14  " + rsi[^1].ToString("F1", CultureInfo.InvariantCulture) + After(0), 8, top + input.FontSize, SceneTextKind.PriceAxis));
    }

    /// <summary>A line through one value per candle, broken where there is none.</summary>
    private static void BuildLine(ChartScene scene, ChartSceneInput input, double[] values, uint colour,
        Func<double, double>? y = null, double top = 0, double bottom = -1)
    {
        y ??= scene.YOf;
        if (bottom < 0) bottom = scene.PlotHeight;
        var half = input.Viewport.BarWidth(scene.PlotWidth) / 2;
        var (first, last) = input.Viewport.VisibleRange(values.Length);
        for (var i = Math.Max(1, first); i <= last; i++)
        {
            if (!double.IsFinite(values[i]) || !double.IsFinite(values[i - 1])) continue;
            AddLine(scene, input.Viewport.XOf(i - 1, scene.PlotWidth) + half, y(values[i - 1]),
                input.Viewport.XOf(i, scene.PlotWidth) + half, y(values[i]), colour, top, bottom);
        }
    }

    /// <summary>A straight line, one upright piece per pixel across, kept inside the plot.</summary>
    internal static void AddLine(ChartScene scene, double x1, double y1, double x2, double y2, uint colour, double top, double bottom)
    {
        if (x2 < x1) (x1, y1, x2, y2) = (x2, y2, x1, y1);
        var from = Math.Max(0, Math.Floor(x1));
        var to = Math.Min(scene.PlotWidth - 1, Math.Floor(x2));
        for (var x = from; x <= to; x++)
        {
            double At(double px) => x2 - x1 < 1e-9 ? y1 : y1 + (y2 - y1) * Math.Clamp((px - x1) / (x2 - x1), 0, 1);
            var (a, b) = x2 - x1 < 1 ? (y1, y2) : (At(x), At(x + 1));
            if (a > b) (a, b) = (b, a);
            (a, b) = (Math.Max(top, a - 0.75), Math.Min(bottom, b + 0.75));
            if (b > a) scene.Rects.Add(new SceneRect(x, a, 1, b - a, colour));
        }
    }

    public double XOfTime(ChartSceneInput input, long time) =>
        input.Viewport.XOf(ChartDrawings.IndexOf(input.Bars, time, input.TimeframeSeconds) + 0.5, PlotWidth);

    private static void BuildDrawings(ChartScene scene, ChartSceneInput input, int digits)
    {
        var (w, h) = (scene.PlotWidth, scene.PlotHeight);
        void Across(double price, double x1, double x2, uint colour)
        {
            var y = scene.YOf(price);
            (x1, x2) = (Math.Clamp(x1, 0, w), Math.Clamp(x2, 0, w));
            if (y >= 0 && y <= h && x2 > x1) scene.Rects.Add(new SceneRect(x1, y, x2 - x1, 1, colour));
        }
        foreach (var d in input.Drawings)
        {
            var (x1, x2) = (scene.XOfTime(input, d.Time1), scene.XOfTime(input, d.Time2));
            var (left, right) = (Math.Min(x1, x2), Math.Max(x1, x2));
            switch (d.Kind)
            {
                case DrawingKind.Trend:
                    AddLine(scene, x1, scene.YOf(d.Price1), x2, scene.YOf(d.Price2), DrawingColour, 0, h);
                    break;
                case DrawingKind.Horizontal:
                    Across(d.Price1, 0, w, DrawingColour);
                    var y = scene.YOf(d.Price1);
                    if (y >= 0 && y <= h) scene.Pills.Add(new ScenePill(PriceAxis.FormatPrice(d.Price1, digits), w - 6, y, DrawingColour, false));
                    break;
                case DrawingKind.Rectangle:
                    var t = Math.Clamp(Math.Min(scene.YOf(d.Price1), scene.YOf(d.Price2)), 0, h);
                    var b = Math.Clamp(Math.Max(scene.YOf(d.Price1), scene.YOf(d.Price2)), 0, h);
                    var (l, r) = (Math.Clamp(left, 0, w), Math.Clamp(right, 0, w));
                    if (b > t && r > l) scene.Rects.Add(new SceneRect(l, t, r - l, b - t, Argb.WithAlpha(DrawingColour, 0.15)));
                    Across(d.Price1, left, right, DrawingColour);
                    Across(d.Price2, left, right, DrawingColour);
                    foreach (var side in new[] { left, right })
                        if (side >= 0 && side <= w - 1 && b > t) scene.Rects.Add(new SceneRect(side, t, 1, b - t, DrawingColour));
                    break;
                case DrawingKind.Fibonacci:
                    foreach (var level in Drawing.FibLevels)
                    {
                        var price = d.FibPrice(level);
                        Across(price, left, right, DrawingColour);
                        var ly = scene.YOf(price);
                        if (ly >= 0 && ly <= h && right > 0 && left < w)
                            scene.Pills.Add(new ScenePill(ChartDrawings.FibLabel(level, price, digits), Math.Clamp(right, 0, w) - 4, ly, DrawingColour, false));
                    }
                    break;
            }
        }
    }

    private static void BuildCandles(ChartScene scene, ChartSceneInput input, IReadOnlyList<Bar> bars)
    {
        var view = input.Viewport;
        var plotW = scene.PlotWidth;
        var plotH = scene.PlotHeight;
        var bw = view.BarWidth(plotW);
        var bodyW = Math.Max(1, Math.Floor(bw * 0.7));
        var thin = bw < 3;
        var (first, last) = view.VisibleRange(bars.Count);
        for (var i = first; i <= last; i++)
        {
            var bar = bars[i];
            var centre = Math.Floor(view.XOf(i, plotW) + bw / 2);
            var half = thin ? 0 : bodyW / 2;
            if (centre - half < 0 || centre + half + 1 > plotW) continue;
            var colour = bar.Close >= bar.Open ? input.Colours.Up : input.Colours.Down;
            AddClipped(scene, centre, scene.YOf(bar.High), 1, Math.Max(1, scene.YOf(bar.Low) - scene.YOf(bar.High)), colour, plotH);
            if (thin) continue;
            var top = Math.Min(scene.YOf(bar.Open), scene.YOf(bar.Close));
            var bottom = Math.Max(scene.YOf(bar.Open), scene.YOf(bar.Close));
            var bodyX = centre - Math.Floor(bodyW / 2);
            AddClipped(scene, bodyX, top, bodyW, Math.Max(1, bottom - top), colour, plotH);
            // A hollow candle closed above its open: only its outline keeps the colour.
            if (input.View.Style == CandleStyle.Hollow && bar.Close >= bar.Open && bodyW >= 4 && bottom - top >= 3)
                AddClipped(scene, bodyX + 1, top + 1, bodyW - 2, bottom - top - 2, input.Colours.Background, plotH);
        }
    }

    private static void AddClipped(ChartScene scene, double x, double y, double w, double h, uint colour, double plotH)
    {
        var top = Math.Max(0, y);
        var bottom = Math.Min(plotH, y + h);
        if (bottom - top < 1)
        {
            if (top > plotH - 1 || bottom < 1) return;
            bottom = top + 1;
        }
        scene.Rects.Add(new SceneRect(x, top, w, bottom - top, colour));
    }

    private static void BuildLevels(ChartScene scene, ChartSceneInput input, int digits)
    {
        if (input.Levels is not { } levels) return;
        var c = input.Colours;
        var lastLabelY = double.NaN;
        // Lowest price first, as Android sorts them; where two tags would collide the first wins.
        foreach (var (name, price, taken) in new[] { ("PDL", levels.Low, levels.LowTaken), ("PDH", levels.High, levels.HighTaken) }.OrderBy(l => l.Item2))
        {
            var y = scene.YOf(price);
            if (!(price > 0) || y < 0 || y > scene.PlotHeight) continue;
            scene.Rects.Add(new SceneRect(0, y, scene.PlotWidth, 1, Argb.WithAlpha(c.LevelDay, taken ? 0.4 : 0.9)));
            if (!double.IsNaN(lastLabelY) && Math.Abs(lastLabelY - y) < input.FontSize * 1.4) continue;
            lastLabelY = y;
            var text = $"{name} {PriceAxis.FormatPrice(price, digits)}" + (taken ? " · taken" : "");
            scene.Pills.Add(new ScenePill(text, scene.PlotWidth - 6, y, c.LevelDay, taken));
        }
    }

    /// <summary>
    /// Vertical grid lines and labels on round clock times. The date marks the
    /// candle that starts a day; everything inside a day is a clock time.
    /// </summary>
    private static void BuildTimeAxis(ChartScene scene, ChartSceneInput input)
    {
        var bars = input.Bars;
        var view = input.Viewport;
        var plotW = scene.PlotWidth;
        var tf = Math.Max(1, input.TimeframeSeconds);
        var span = view.BarsVisible * tf;
        int SlotsFor(string sample) => Math.Max(2, (int)(plotW / (input.Measure(sample) * 1.35)));
        var step = NiceTimeStep(span / SlotsFor("00:00"), tf);
        // Size the spacing to the label that will really be drawn: a date is wider than a time.
        var sample = step >= 86_400 ? "00 MMM" : "00:00";
        step = NiceTimeStep(span / SlotsFor(sample), tf);

        var bw = view.BarWidth(plotW);
        var (first, last) = view.VisibleRange(bars.Count);
        var lastRight = double.NegativeInfinity;
        var labelY = scene.AxisTop + scene.TimeAxisHeight / 2;
        for (var i = first; i <= last; i++)
        {
            var local = LocalSeconds(bars[i].Time, input.TimeZone);
            long? previous = i > 0 ? LocalSeconds(bars[i - 1].Time, input.TimeZone) : null;
            var startsDay = previous is { } p ? Math.Floor(p / 86_400.0) != Math.Floor(local / 86_400.0) : local % 86_400 == 0;
            var onStep = previous is { } q ? Math.Floor(q / (double)step) != Math.Floor(local / (double)step) : local % step == 0;
            if (!onStep && !(startsDay && step < 86_400)) continue;
            var x = Math.Floor(view.XOf(i, plotW) + bw / 2);
            if (x < 0 || x > plotW) continue;
            scene.Rects.Add(new SceneRect(x, 0, 1, scene.AxisTop, input.Colours.Grid));
            var when = DateTimeOffset.FromUnixTimeSeconds(local).UtcDateTime;
            var label = step >= 86_400 || startsDay
                ? when.ToString("d MMM", CultureInfo.InvariantCulture)
                : when.ToString("HH:mm", CultureInfo.InvariantCulture);
            var width = input.Measure(label);
            var left = x - width / 2;
            // Off either end, or on top of its neighbour: leave it out instead of squashing it in.
            if (left < 2 || left + width > plotW - 2) continue;
            if (left < lastRight + 10) continue;
            scene.Texts.Add(new SceneText(label, left, labelY, SceneTextKind.TimeAxis));
            lastRight = left + width;
        }
    }

    /// <summary>Unix seconds shifted so that dividing by a day gives the local calendar day.</summary>
    private static long LocalSeconds(long unix, TimeZoneInfo zone) =>
        unix + (long)zone.GetUtcOffset(DateTimeOffset.FromUnixTimeSeconds(unix)).TotalSeconds;
}

/// <summary>Paints a scene's rectangles into a pixel buffer (0xAARRGGBB, top row first).</summary>
public static class ChartRaster
{
    /// <summary>
    /// <paramref name="scale"/> is device pixels per chart pixel. Edges snap to
    /// whole pixels so lines stay crisp, and nothing is thinner than one pixel.
    /// </summary>
    public static void Paint(IReadOnlyList<SceneRect> rects, uint[] pixels, int width, int height, double scale)
    {
        if (width <= 0 || height <= 0 || pixels.Length < width * height) return;
        foreach (var r in rects)
        {
            var x0 = Snap(r.X * scale);
            var y0 = Snap(r.Y * scale);
            var x1 = Snap((r.X + r.W) * scale);
            var y1 = Snap((r.Y + r.H) * scale);
            if (x1 <= x0) x1 = x0 + 1;
            if (y1 <= y0) y1 = y0 + 1;
            x0 = Math.Max(0, x0);
            y0 = Math.Max(0, y0);
            x1 = Math.Min(width, x1);
            y1 = Math.Min(height, y1);
            if (x1 <= x0 || y1 <= y0) continue;
            var alpha = Argb.A(r.Colour);
            if (alpha == 0) continue;
            for (var y = y0; y < y1; y++)
            {
                var row = pixels.AsSpan(y * width + x0, x1 - x0);
                if (alpha == 255)
                {
                    row.Fill(r.Colour);
                }
                else
                {
                    for (var i = 0; i < row.Length; i++) row[i] = Argb.Over(r.Colour, row[i]);
                }
            }
        }
    }

    private static int Snap(double v) => (int)Math.Floor(Math.Clamp(v, -1e7, 1e7) + 0.5);
}
