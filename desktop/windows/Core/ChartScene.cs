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

/// <summary>What a line on the chart is, which gives it its colour and dashes. The words always say it too.</summary>
public enum LineLook
{
    Entry,
    Stop,
    Target,
    Alert,
}

/// <summary>A trade's, an order's or an alert's line.</summary>
/// <param name="Id">What it belongs to: a ticket, "draft", an alert.</param>
/// <param name="Part">"entry", "sl" or "tp".</param>
/// <param name="Drag">It can be dragged to a new price. Marked ↕.</param>
/// <param name="Press">Pressing its words opens what it belongs to.</param>
public sealed record ChartLine(string Id, string Part, double Price, string Words, LineLook Look, bool Drag = false, bool Buy = true, bool Firm = false, bool Press = false);

/// <summary>What the pointer is on.</summary>
/// <param name="Kind">"line", "box", "price", "time" or "plot".</param>
/// <param name="Grip">For a box: "move", or the edges by compass point.</param>
public sealed record ChartHit(string Kind, string Key = "", string Part = "", string Grip = "");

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
    /// <summary>Trades, orders, alerts and an order being drawn.</summary>
    public IReadOnlyList<ChartLine> Lines { get; init; } = Array.Empty<ChartLine>();
    /// <summary>Where price is likely to end up, shaded under everything else.</summary>
    public IReadOnlyList<PriceRange> Ranges { get; init; } = Array.Empty<PriceRange>();
    /// <summary>Whether the prices shown stretch to take in <see cref="Lines"/>, as when a past trade is looked at.</summary>
    public bool FitLines { get; init; }
    /// <summary>The live ask and bid, for their own two lines; null leaves them out.</summary>
    public Quote? Quote { get; init; }
    /// <summary>The study box picked to be moved or sized.</summary>
    public string PickedBox { get; init; } = "";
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
    /// <summary>The studies and volume that sit on the candles, by key.</summary>
    public List<(string Key, ChartBox Box, double TitleWidth)> Boxes { get; } = new();
    /// <summary>The lines that are on the plot, where they are, and how wide their words are.</summary>
    public List<(ChartLine Line, double Y, double Width)> Lines { get; } = new();

    /// <summary>
    /// What a pointer at this place would take hold of: the edges of a picked
    /// box, then an order's line, a box's name, the scales, and last the chart.
    /// </summary>
    public ChartHit Hit(double x, double y, string pickedBox = "")
    {
        if (x > PlotWidth) return new ChartHit(y <= AxisTop ? "price" : "time");
        if (y > AxisTop) return new ChartHit("time");
        if (y > PlotHeight) return new ChartHit("plot");
        foreach (var (key, box, _) in Boxes)
            if (key == pickedBox && box.GripAt(x, y, PlotWidth, PlotHeight) is { } grip) return new ChartHit("box", key, Grip: grip);
        // The nearest line; words are easier to hit than the line itself, and only lines that do something are held.
        var near = Lines.Where(l => l.Line.Drag && Math.Abs(l.Y - y) <= (x <= l.Width + 12 ? 11 : 5) || l.Line.Press && x <= l.Width && Math.Abs(l.Y - y) <= 11).OrderBy(l => Math.Abs(l.Y - y)).FirstOrDefault();
        if (near.Line is { } line) return new ChartHit("line", line.Id, line.Part);
        for (var i = Boxes.Count - 1; i >= 0; i--)
        {
            var (key, box, title) = Boxes[i];
            var (left, top) = (box.X * PlotWidth, box.Y * PlotHeight);
            if (x >= left && x <= left + title + 16 && y >= top && y <= top + 20) return new ChartHit("box", key, Grip: "move");
        }
        return new ChartHit("plot");
    }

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
        var boxes = input.View.StudyBoxes;
        var lower = LowerStudies(input);
        var wantedPanes = lower.Count(s => !boxes.ContainsKey(s.Key));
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
        if (input.FitLines && view.HandPrices is null)
        {
            // One far away would press the candles flat, so it is left outside.
            var (lo, hi, most) = (scene.PriceMin, scene.PriceMax, (scene.PriceMax - scene.PriceMin) * 3);
            foreach (var line in input.Lines.OrderBy(l => Math.Abs(l.Price - (scene.PriceMin + scene.PriceMax) / 2)))
                if (Math.Max(hi, line.Price) - Math.Min(lo, line.Price) <= most) (lo, hi) = (Math.Min(lo, line.Price), Math.Max(hi, line.Price));
            // Room above and below for the names of the entry and the exit.
            var room = Math.Clamp(input.FontSize * 3 / Math.Max(1, scene.PlotHeight), 0.1, 0.3);
            var pad = (hi - lo) * room / (1 - 2 * room);
            (scene.PriceMin, scene.PriceMax) = (lo - pad, hi + pad);
        }
        // The margin below the lowest price can reach zero, which a log scale does not have.
        if (input.View.Log && scene.PriceMin <= 0)
            scene.PriceMin = Enumerable.Range(firstShown, lastShown - firstShown + 1).Min(i => bars[i].Low) * 0.9;
        scene.Log = input.View.Log && scene.PriceMin > 0;

        var lineHeight = font * PriceAxis.AxisLineHeight;
        var lastY = scene.YOf(last);
        var lastOnPlot = last > 0 && lastY >= 0 && lastY <= plotH;
        // The current-price tag, sized from the type: the countdown sits a full line under the price.
        var countdown = lastOnPlot && input.View.Shows("countdown") ? Countdown(bars, input.TimeframeSeconds, input.NowUnix) : null;
        var tagLine = font * 1.15;
        var tagTop = lastY - tagLine * 0.75;
        var tagHeight = countdown is null ? tagLine * 1.25 : tagLine * 2.25;

        if (input.View.Shows("range")) BuildRange(scene, input);

        // Price grid and labels: round steps, a label every line and a half.
        var wanted = PriceAxis.WantedLabels(plotH, lineHeight);
        foreach (var tick in PriceAxis.Ticks(scene.PriceMin, scene.PriceMax, wanted, digits))
        {
            var y = scene.YOf(tick.Value);
            if (y < 0 || y > plotH) continue;
            if (input.View.Shows("grid")) scene.Rects.Add(new SceneRect(0, y, plotW, 1, c.Grid));
            // The current-price tag draws over the axis: no label under it or touching it.
            if (lastOnPlot && (Math.Abs(y - lastY) < lineHeight * 0.8 || (y + font * 0.6 > tagTop && y - font * 0.6 < tagTop + tagHeight))) continue;
            // Keep a label whole: not half off the top, not sitting on the time strip.
            if (y < font * 0.6 || y > plotH - font * 0.6) continue;
            scene.Texts.Add(new SceneText(tick.Text, plotW + 8, y, SceneTextKind.PriceAxis));
        }

        BuildTimeAxis(scene, input);
        BuildVolume(scene, input);
        if (input.View.Style == CandleStyle.Line) BuildLine(scene, input, real.Select(b => b.Close).ToArray(), c.Text);
        else BuildCandles(scene, input, bars);
        BuildStudies(scene, input, lower.Where(s => !boxes.ContainsKey(s.Key)).ToList(), paneCount, paneEach, wantedPanes - paneCount);
        if (input.View.Shows("drawings")) BuildDrawings(scene, input, digits);
        foreach (var s in lower)
            if (boxes.TryGetValue(s.Key, out var box))
            {
                var (bx, by, bw, bh) = Frame(scene, input, s.Key, box, $"⠿ {s.PaneName}  00000");
                ChartSceneStudies.InPane(scene, input, s, by, bh, "", bx, bw, "⠿ ");
            }
        if (compare is { } laid)
        {
            BuildLine(scene, input, laid.Values, CompareColour);
            var sign = laid.Percent >= 0 ? "+" : "−";
            var percent = Math.Abs(laid.Percent).ToString("F2", CultureInfo.InvariantCulture);
            scene.Pills.Add(new ScenePill($"{input.View.Compare} {sign}{percent}%", plotW - 6, input.FontSize * 1.4, CompareColour, false));
        }
        if (input.View.Levels) BuildLevels(scene, input, digits);
        if (input.Quote is { } quote && input.View.Shows("quotes"))
            foreach (var price in new[] { quote.Ask, quote.Bid })
                if (scene.YOf(price) is var qy && qy >= 0 && qy <= plotH)
                    for (var x = 0.0; x < plotW; x += 8) scene.Rects.Add(new SceneRect(x, qy, Math.Min(2, plotW - x), 1, Argb.WithAlpha(c.AxisText, 0.6)));
        BuildLines(scene, input, digits);
        ChartSceneStudies.Tables(scene, input);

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
    private const uint SmaColour = 0xFF34D399u;
    private const uint BandColour = 0xFF94A3B8u;
    private const uint CompareColour = 0xFFE879C6u;
    private const uint DrawingColour = 0xFF60A5FAu;

    /// <summary>The studies drawn below the candles unless they were moved: this chart's own two, then the engine's.</summary>
    private static List<DrawnStudy> LowerStudies(ChartSceneInput input)
    {
        var list = new List<DrawnStudy>();
        var set = input.View.StudySet;
        if (input.View.Rsi)
            list.Add(new DrawnStudy
            {
                Key = "rsi", Name = StudySettings.NameOf(set, "rsi"), OwnPane = true, Roles = new[] { "middle" }, Range = (0, 100), Levels = new double[] { 70, 30 },
                Lines = new[] { ChartStudies.Rsi(input.Bars, StudySettings.Period(set, "rsi")) },
            });
        if (input.View.Macd)
        {
            int N(string name) => (int)StudySettings.Number(set, "macd", name);
            var (line, signal, gap) = ChartStudies.Macd(input.Bars, N("fast"), N("slow"), N("signal"));
            list.Add(new DrawnStudy
            {
                Key = "macd", Name = StudySettings.NameOf(set, "macd"), OwnPane = true, Roles = new[] { "main", "signal", "histogram" }, Levels = new double[] { 0 },
                Lines = new[] { line, signal, gap },
            });
        }
        list.AddRange(input.Studies.Where(s => s.OwnPane));
        return list;
    }

    /// <summary>The ground and edge of something that sits on the candles.</summary>
    private static (double X, double Y, double W, double H) Frame(ChartScene scene, ChartSceneInput input, string key, ChartBox box, string title, bool ground = true)
    {
        var (x, y, w, h) = (box.X * scene.PlotWidth, box.Y * scene.PlotHeight, box.W * scene.PlotWidth, box.H * scene.PlotHeight);
        var picked = key == input.PickedBox;
        if (ground) scene.Rects.Add(new SceneRect(x, y, w, h, Argb.WithAlpha(input.Colours.Background, 0.82)));
        if (ground || picked)
        {
            var edge = picked ? input.Colours.LastPrice : input.Colours.Grid;
            var thick = picked ? 2 : 1;
            foreach (var r in new[] { (x, y, w, (double)thick), (x, y + h - thick, w, (double)thick), (x, y, (double)thick, h), (x + w - thick, y, (double)thick, h) })
                scene.Rects.Add(new SceneRect(r.Item1, r.Item2, r.Item3, r.Item4, edge));
        }
        if (picked)
            foreach (var (gx, gy) in new[] { (x, y), (x + w, y), (x, y + h), (x + w, y + h) })
                scene.Rects.Add(new SceneRect(Math.Clamp(gx - 4, 0, scene.PlotWidth - 8), Math.Clamp(gy - 4, 0, scene.PlotHeight - 8), 8, 8, input.Colours.LastPrice));
        scene.Boxes.Add((key, box, input.Measure(title)));
        return (x, y, w, h);
    }

    private static void BuildVolume(ChartScene scene, ChartSceneInput input)
    {
        var (bars, dock, c) = (input.Bars, input.View.Volume, input.Colours);
        if (dock == "off") return;
        var (from, to) = input.Viewport.VisibleRange(bars.Count);
        var most = 0.0;
        for (var i = from; i <= to; i++) most = Math.Max(most, bars[i].Volume);
        if (dock == "bottom")
        {
            var place = input.View.VolumeBox ?? ChartBox.Volume;
            var title = most > 0 ? "⠿ Volume" : "⠿ Volume: none from this market";
            var (x, y, w, h) = Frame(scene, input, "volume", place, title, ground: input.View.VolumeBox is not null && place != ChartBox.Volume);
            scene.Texts.Add(new SceneText(title, x + 8, y + input.FontSize, SceneTextKind.PriceAxis));
            var bw = input.Viewport.BarWidth(w);
            var wide = Math.Max(1, Math.Floor(bw * 0.7));
            for (var i = from; i <= to && most > 0; i++)
            {
                var tall = bars[i].Volume / most * Math.Max(1, h - 20);
                var left = x + input.Viewport.XOf(i, w) + (bw - wide) / 2;
                if (tall < 0.5 || left < x || left + wide > x + w) continue;
                scene.Rects.Add(new SceneRect(left, y + h - tall, wide, tall, Argb.WithAlpha(bars[i].Close >= bars[i].Open ? c.Up : c.Down, 0.4)));
            }
            return;
        }
        if (!(most > 0)) return;
        var rows = (int)Math.Clamp(scene.PlotHeight / 7, 12, 120);
        // On a log scale rows of equal height are not equal steps in price.
        var values = new double[rows];
        var each = scene.PlotHeight / rows;
        for (var i = from; i <= to; i++)
        {
            if (!(bars[i].Volume > 0)) continue;
            var a = Math.Clamp((int)(scene.YOf(bars[i].High) / each), 0, rows - 1);
            var b = Math.Clamp((int)(scene.YOf(bars[i].Low) / each), a, rows - 1);
            for (var k = a; k <= b; k++) values[k] += bars[i].Volume / (b - a + 1);
        }
        var top = values.Max();
        for (var k = 0; k < rows && top > 0; k++)
        {
            var wide = values[k] / top * scene.PlotWidth * 0.16;
            if (wide < 0.5) continue;
            scene.Rects.Add(new SceneRect(dock == "left" ? 0 : scene.PlotWidth - wide, k * each, wide, Math.Max(1, each - 1),
                Argb.WithAlpha(values[k] == top ? c.LastPrice : BandColour, values[k] == top ? 0.32 : 0.2)));
        }
    }

    private static void BuildLines(ChartScene scene, ChartSceneInput input, int digits)
    {
        var c = input.Colours;
        var placed = new List<double>();
        foreach (var line in input.Lines)
        {
            if (!(line.Price > 0) || !input.View.Shows(line.Look == LineLook.Alert ? "alerts" : "trades") && !line.Firm) continue;
            var y = scene.YOf(line.Price);
            if (y < 0 || y > scene.PlotHeight) continue;
            var colour = line.Look switch
            {
                LineLook.Stop => c.Down, LineLook.Target => c.Up, LineLook.Alert => Ema50Colour, _ => line.Buy ? c.Up : c.Down,
            };
            // Each kind has its own dashes, so no line is known by its colour alone.
            var (dash, gap) = line.Look switch { LineLook.Entry => (scene.PlotWidth, 0.0), LineLook.Stop => (10.0, 5.0), LineLook.Target => (3.0, 4.0), _ => (14.0, 4.0) };
            for (var x = 0.0; x < scene.PlotWidth; x += dash + gap)
                scene.Rects.Add(new SceneRect(x, y, Math.Min(dash, scene.PlotWidth - x), line.Firm ? 2 : 1, colour));
            var words = $"{(line.Drag ? "↕ " : "")}{line.Words}  {PriceAxis.FormatPrice(line.Price, digits)}";
            var wide = input.Measure(words) + 20;
            // Words that would sit on others move along to the right.
            var left = 8.0;
            foreach (var other in placed) if (Math.Abs(other - y) < input.FontSize * 1.7) left += 190;
            placed.Add(y);
            scene.Pills.Add(new ScenePill(words, Math.Min(left + wide, scene.PlotWidth - 6), y, colour, false));
            scene.Lines.Add((line, y, left + wide));
        }
    }

    private static void BuildStudies(ChartScene scene, ChartSceneInput input, List<DrawnStudy> lower, int paneCount, double paneEach, int leftOut)
    {
        var v = input.View;
        var bars = input.Bars;
        var set = v.StudySet;
        if (v.Ema20) BuildLine(scene, input, ChartStudies.Ema(bars, StudySettings.Period(set, "ema20")), Ema20Colour);
        if (v.Ema50) BuildLine(scene, input, ChartStudies.Ema(bars, StudySettings.Period(set, "ema50")), Ema50Colour);
        if (v.Ema200) BuildLine(scene, input, ChartStudies.Ema(bars, StudySettings.Period(set, "ema200")), Ema200Colour);
        if (v.Sma20) BuildLine(scene, input, ChartStudies.Sma(bars, StudySettings.Period(set, "sma20")), SmaColour);
        if (v.Vwap) BuildLine(scene, input, ChartStudies.Vwap(bars), CompareColour);
        if (v.Bollinger)
        {
            var (mid, up, low) = ChartStudies.Bollinger(bars, StudySettings.Period(set, "bollinger"), StudySettings.Number(set, "bollinger", "deviations"));
            BuildLine(scene, input, mid, Argb.WithAlpha(BandColour, 0.6));
            BuildLine(scene, input, up, BandColour);
            BuildLine(scene, input, low, BandColour);
        }
        foreach (var s in input.Studies.Where(s => !s.OwnPane)) ChartSceneStudies.OnPrice(scene, input, s);

        // Never a pane missing without a word.
        string After(int pane) => pane == paneCount - 1 && leftOut > 0 ? $"   (a taller window shows {leftOut} more)" : "";
        for (var at = 0; at < Math.Min(paneCount, lower.Count); at++)
            ChartSceneStudies.InPane(scene, input, lower[at], scene.PlotHeight + at * paneEach, paneEach, After(at));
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
    internal static void AddLine(ChartScene scene, double x1, double y1, double x2, double y2, uint colour, double top, double bottom, double left = 0, double right = -1)
    {
        if (x2 < x1) (x1, y1, x2, y2) = (x2, y2, x1, y1);
        var from = Math.Max(left, Math.Floor(x1));
        var to = Math.Min((right < 0 ? scene.PlotWidth : right) - 1, Math.Floor(x2));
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
        var thick = 1;
        void Across(double price, double x1, double x2, uint colour)
        {
            var y = scene.YOf(price);
            (x1, x2) = (Math.Clamp(x1, 0, w), Math.Clamp(x2, 0, w));
            if (y >= 0 && y <= h && x2 > x1) scene.Rects.Add(new SceneRect(x1, y - (thick - 1) / 2.0, x2 - x1, thick, colour));
        }
        foreach (var d in input.Drawings)
        {
            var DrawingColour = d.Colour.Length > 0 ? 0xFF000000u | uint.Parse(d.Colour.AsSpan(1), NumberStyles.HexNumber, CultureInfo.InvariantCulture) : ChartScene.DrawingColour;
            thick = d.Width;
            var (x1, x2) = (scene.XOfTime(input, d.Time1), scene.XOfTime(input, d.Time2));
            var (left, right) = (Math.Min(x1, x2), Math.Max(x1, x2));
            void Label(double x, double y)
            {
                if (d.Words.Length == 0 || y < input.FontSize * 0.5 || y > h - input.FontSize * 0.5 || x > w - 20) return;
                var words = d.Words;
                while (words.Length > 1 && Math.Max(4, x) + input.Measure(words) > w - 4) words = words[..^(words.EndsWith('…') ? 2 : 1)].TrimEnd() + "…";
                scene.Texts.Add(new SceneText(words, Math.Max(4, x), y, SceneTextKind.PriceAxis));
            }
            switch (d.Kind)
            {
                case DrawingKind.Trend:
                    for (var k = 0; k < thick; k++)
                        AddLine(scene, x1, scene.YOf(d.Price1) + k - (thick - 1) / 2.0, x2, scene.YOf(d.Price2) + k - (thick - 1) / 2.0, DrawingColour, 0, h);
                    if (right > 0 && left < w) Label(x1 + 6, scene.YOf(d.Price1) - input.FontSize * 0.8);
                    break;
                case DrawingKind.Horizontal:
                    Across(d.Price1, 0, w, DrawingColour);
                    var y = scene.YOf(d.Price1);
                    if (y >= 0 && y <= h) scene.Pills.Add(new ScenePill(PriceAxis.FormatPrice(d.Price1, digits), w - 6, y, DrawingColour, false));
                    Label(8, y - input.FontSize * 0.8);
                    break;
                case DrawingKind.Text:
                    var ty = scene.YOf(d.Price1);
                    if (d.Words.Length == 0 || x1 < -200 || x1 > w || ty < input.FontSize * 0.6 || ty > h - input.FontSize * 0.6) break;
                    // A bar in its colour, and the words in the chart's own ink so they always read.
                    if (x1 >= 0 && x1 <= w - 3) scene.Rects.Add(new SceneRect(x1, ty - input.FontSize * 0.6, 3, input.FontSize * 1.2, DrawingColour));
                    Label(x1 + 7, ty);
                    break;
                case DrawingKind.Rectangle:
                    var t = Math.Clamp(Math.Min(scene.YOf(d.Price1), scene.YOf(d.Price2)), 0, h);
                    var b = Math.Clamp(Math.Max(scene.YOf(d.Price1), scene.YOf(d.Price2)), 0, h);
                    var (l, r) = (Math.Clamp(left, 0, w), Math.Clamp(right, 0, w));
                    if (b > t && r > l) scene.Rects.Add(new SceneRect(l, t, r - l, b - t, Argb.WithAlpha(DrawingColour, 0.15)));
                    Across(d.Price1, left, right, DrawingColour);
                    Across(d.Price2, left, right, DrawingColour);
                    if (r > l) Label(l + 6, t + input.FontSize * 0.8);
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

    /// <summary>One quiet colour, painted first: it says nothing about up or down, and no label or line is ever behind it.</summary>
    private static void BuildRange(ChartScene scene, ChartSceneInput input)
    {
        foreach (var (from, to, r) in PriceRange.Boxes(input.Ranges, input.TimeframeSeconds))
        {
            // The range starts as its last candle ends, which may be part of the way through this chart's candle.
            var last = input.Bars[^1];
            var start = input.Bars.Count - 1 + (r.At - last.Time) / (double)Math.Max(1, input.TimeframeSeconds);
            var left = Math.Max(0, input.Viewport.XOf(start + from, scene.PlotWidth));
            var right = Math.Min(scene.PlotWidth, input.Viewport.XOf(start + to, scene.PlotWidth));
            if (right <= left) continue;
            foreach (var (half, alpha) in new[] { (r.Half95, 0.07), (r.Half50, 0.10) })
            {
                double top = Math.Max(0, scene.YOf(r.Price + half)), bottom = Math.Min(scene.PlotHeight, scene.YOf(r.Price - half));
                if (bottom > top) scene.Rects.Add(new SceneRect(left, top, right - left, bottom - top, Argb.WithAlpha(input.Colours.Text, alpha)));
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
        var painted = input.Studies.Where(s => s.BarColours.Count > 0).ToList();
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
            // A script's own colour fills the body. The outline and wick stay up or down, so which way it closed is never lost.
            for (var k = painted.Count - 1; k >= 0 && bodyW >= 3 && bottom - top >= 3; k--)
                if (painted[k].BarColours.TryGetValue(i, out var own))
                {
                    AddClipped(scene, bodyX + 1, top + 1, bodyW - 2, bottom - top - 2, own, plotH);
                    break;
                }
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
            if (input.View.Shows("grid")) scene.Rects.Add(new SceneRect(x, 0, 1, scene.AxisTop, input.Colours.Grid));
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
