using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class ChartStudiesTests
{
    private static Bar B(long t, double c) => new(t, c, c, c, c);
    private static List<Bar> Closes(params double[] c) => c.Select((v, i) => B(i * 60, v)).ToList();

    [Fact]
    public void The_average_starts_once_there_is_enough_history()
    {
        var e = ChartStudies.Ema(Closes(1, 2, 3, 5), 3);
        Assert.True(double.IsNaN(e[1]));
        Assert.Equal(2, e[2], 9);
        Assert.Equal(3.5, e[3], 9);
    }

    [Fact]
    public void Rsi_reads_100_rising_0_falling_and_50_flat()
    {
        Assert.Equal(100, ChartStudies.Rsi(Closes(Enumerable.Range(1, 20).Select(i => (double)i).ToArray()))[^1], 9);
        Assert.Equal(0, ChartStudies.Rsi(Closes(Enumerable.Range(1, 20).Select(i => 30.0 - i).ToArray()))[^1], 9);
        Assert.Equal(50, ChartStudies.Rsi(Closes(Enumerable.Repeat(5.0, 20).ToArray()))[^1], 9);
    }

    [Fact]
    public void Bands_sit_two_deviations_either_side()
    {
        var b = ChartStudies.Bollinger(Closes(1, 3), 2);
        Assert.Equal((2.0, 4.0, 0.0), (b.Middle[1], b.Upper[1], b.Lower[1]));
    }

    [Fact]
    public void Heikin_ashi_opens_halfway_through_the_candle_before()
    {
        var ha = ChartStudies.HeikinAshi(new[] { new Bar(0, 10, 14, 8, 12), new Bar(60, 12, 13, 11, 12) });
        Assert.Equal(11, ha[0].Open);
        Assert.Equal(11, ha[0].Close);
        Assert.Equal(11, ha[1].Open);
        Assert.Equal(12, ha[1].Close);
    }

    [Fact]
    public void Compared_markets_start_level_and_never_read_a_later_price()
    {
        var c = ChartStudies.Compare(new[] { B(1, 90), B(2, 100), B(3, 101) }, new[] { B(1, 10), B(2, 20), B(3, 22), B(4, 99) }, 1, 2)!.Value;
        Assert.Equal(100, c.Values[1], 9);
        Assert.Equal(110, c.Values[2], 9);
        Assert.Equal(10, c.Percent, 9);
        Assert.Null(ChartStudies.Compare(new[] { B(1, 90) }, new[] { B(2, 10) }, 0, 0));
    }

    [Fact]
    public void Drawings_undo_and_redo()
    {
        var set = new DrawingSet();
        var d = new Drawing(DrawingKind.Trend, 0, 1, 60, 2);
        set.Add(d);
        set.Remove(d);
        Assert.Empty(set.Items);
        set.Undo();
        Assert.Single(set.Items);
        set.Undo();
        Assert.False(set.CanUndo);
        set.Redo();
        Assert.Single(set.Items);
        set.Add(d with { Price1 = 5 });
        Assert.True(set.CanUndo);
        Assert.False(new DrawingSet().CanRedo);
    }

    [Fact]
    public void A_drawing_keeps_its_place_across_gaps_and_past_the_last_candle()
    {
        var bars = new[] { B(0, 1), B(60, 1), B(6000, 1) };
        foreach (var index in new[] { -2.0, 0.5, 1.25, 2.0, 7.5 })
            Assert.Equal(index, ChartDrawings.IndexOf(bars, ChartDrawings.TimeAt(bars, index, 60), 60), 2);
    }

    [Fact]
    public void Only_a_drawing_under_the_pointer_is_picked()
    {
        var d = new Drawing(DrawingKind.Trend, 0, 0, 100, 100);
        Assert.Same(d, ChartDrawings.At(new[] { d }, t => t, p => p, 50, 53));
        Assert.Null(ChartDrawings.At(new[] { d }, t => t, p => p, 50, 80));
        var fib = new Drawing(DrawingKind.Fibonacci, 0, 100, 100, 200);
        Assert.Equal(150, fib.FibPrice(0.5));
        Assert.Equal(200, fib.FibPrice(0));
    }

    private static ChartScene Scene(List<Bar> bars, ChartView view, IReadOnlyList<Drawing>? drawings = null, List<Bar>? compare = null)
    {
        var viewport = new ChartViewport();
        viewport.Reset(bars.Count, 800);
        return ChartScene.Build(new ChartSceneInput
        {
            Bars = bars, Viewport = viewport, Width = 900, Height = 500, Digits = 2, TimeframeSeconds = 60,
            Colours = ChartColours.For(true, ChartPalette.Standard), FontSize = 12, Measure = s => s.Length * 7, NowUnix = 1_000_000,
            View = view, Drawings = drawings ?? Array.Empty<Drawing>(), CompareBars = compare ?? new List<Bar>(),
        });
    }

    [Fact]
    public void A_log_scale_reads_prices_back_exactly_and_gives_equal_moves_equal_room()
    {
        var s = Scene(Closes(Enumerable.Range(0, 100).Select(i => 10.0 + i * 9).ToArray()), new ChartView { Log = true });
        Assert.Equal(200, s.PriceOf(s.YOf(200)), 6);
        Assert.Equal(s.YOf(100) - s.YOf(200), s.YOf(200) - s.YOf(400), 6);
    }

    [Fact]
    public void Rsi_takes_its_own_strip_below_the_candles()
    {
        var bars = Closes(Enumerable.Range(0, 100).Select(i => 100.0 + i % 7).ToArray());
        var plain = Scene(bars, new ChartView());
        var with = Scene(bars, new ChartView { Rsi = true });
        Assert.True(with.PlotHeight < plain.PlotHeight);
        Assert.Equal(plain.AxisTop, with.AxisTop);
        Assert.True(with.PaneHeight > 0);
    }

    [Fact]
    public void Everything_together_stays_inside_the_chart()
    {
        var bars = Closes(Enumerable.Range(0, 300).Select(i => 100 + 10 * Math.Sin(i / 9.0)).ToArray());
        var far = Enum.GetValues<DrawingKind>().Select(k => new Drawing(k, -90_000_000, 1, 90_000_000, 5000)).ToList();
        foreach (var style in Enum.GetValues<CandleStyle>())
        {
            var s = Scene(bars, new ChartView { Style = style, Log = true, Ema20 = true, Ema50 = true, Ema200 = true, Bollinger = true, Rsi = true, Compare = "B" }, far, Closes(5, 6, 7));
            Assert.All(s.Rects, r => Assert.True(r.X >= 0 && r.X + r.W <= 901 && r.Y >= -1 && r.Y + r.H <= 501, r.ToString()));
            Assert.True(s.Rects.Count < 60_000);
        }
    }

    [Fact]
    public void A_comparison_is_named_with_its_move()
    {
        var bars = Closes(Enumerable.Repeat(100.0, 50).ToArray());
        var s = Scene(bars, new ChartView { Compare = "BTCUSD" }, compare: bars.Select((b, i) => B(b.Time, i == 49 ? 110 : 100)).ToList());
        Assert.Contains(s.Pills, p => p.Text == "BTCUSD +10.00%");
        Assert.True(s.PriceMax > 110);
    }

    [Fact]
    public void A_chart_remembers_how_it_was_drawn_and_its_drawings()
    {
        var state = new DesktopState();
        var view = new ChartView { Style = CandleStyle.HeikinAshi, Log = true, Ema50 = true, Rsi = true, Compare = "BTCUSD" };
        state.Main = state.Main with { View = view };
        state.Drawings["XAUUSD"] = new List<Drawing> { new(DrawingKind.Fibonacci, 1, 2.5, 3, 4.5) };
        var back = DesktopState.FromJson(state.ToJson());
        Assert.Equal(view, back.Main.View);
        Assert.Equal(state.Drawings["XAUUSD"], back.Drawings["XAUUSD"]);
        var damaged = DesktopState.FromJson("{\"main\":{\"symbol\":\"XAUUSD\",\"view\":7},\"drawings\":{\"XAUUSD\":[3,{\"kind\":\"x\"}]}}");
        Assert.Equal(new ChartView(), damaged.Main.View);
        Assert.Empty(damaged.Drawings);
    }
}
