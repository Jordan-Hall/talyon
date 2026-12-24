using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class ChartStudiesTests
{
    [Fact]
    public void A_scripts_whole_number_is_not_shown_with_a_decimal()
    {
        static string Of(string json) => new ScriptInput("n", "int", System.Text.Json.Nodes.JsonNode.Parse(json), Array.Empty<string>()).Words;
        Assert.Equal(("9", "1.5", "true", "sma"), (Of("9.0"), Of("1.5"), Of("true"), Of("\"sma\"")));
    }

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
        var far = Enum.GetValues<DrawingKind>().Select(k => new Drawing(k, -90_000_000, 1, 90_000_000, 5000) { Words = "A long name for it" }).ToList();
        foreach (var style in Enum.GetValues<CandleStyle>())
        {
            var s = Scene(bars, new ChartView { Style = style, Log = true, Ema20 = true, Ema50 = true, Ema200 = true, Bollinger = true, Rsi = true, Compare = "B" }, far, Closes(5, 6, 7));
            Assert.All(s.Rects, r => Assert.True(r.X >= 0 && r.X + r.W <= 901 && r.Y >= -1 && r.Y + r.H <= 501, r.ToString()));
            Assert.True(s.Rects.Count < 60_000);
        }
    }

    [Fact]
    public void Words_are_written_where_they_were_put_and_picked_by_their_letters()
    {
        var bars = Closes(Enumerable.Range(0, 100).Select(i => 100.0 + i % 7).ToArray());
        var d = new Drawing(DrawingKind.Text, bars[80].Time, 103, bars[80].Time, 103) { Words = "Weekly high" };
        var s = Scene(bars, new ChartView(), new[] { d });
        var said = Assert.Single(s.Texts, t => t.Text == "Weekly high");
        Assert.Equal(s.YOf(103), said.Y, 6);
        Drawing? At(double px, double py) => ChartDrawings.At(new[] { d }, _ => 200, _ => 100, px, py);
        Assert.Same(d, At(240, 104));
        Assert.Null(At(400, 100));
        Assert.Null(At(240, 130));
        // It has one place, so an end moved is all of it moved.
        Assert.Equal((5L, 9.0, 5L, 9.0), d.WithEnd(true, 5, 9) is var m ? (m.Time1, m.Price1, m.Time2, m.Price2) : default);
        var state = new DesktopState();
        state.Drawings["X"] = new() { d };
        Assert.Equal(d, DesktopState.FromJson(state.ToJson()).Drawings["X"][0]);
    }

    [Fact]
    public void A_scripts_candle_colours_leave_the_outline_and_its_table_stays_on_the_chart()
    {
        var bars = Enumerable.Range(0, 60).Select(i => new Bar(1000 + i * 60, 100, 106, 94, i % 2 == 0 ? 104 : 96)).ToList();
        var run = ScriptRun.Read("p", "x", System.Text.Json.Nodes.JsonNode.Parse($$"""
            {"title":"T","overlay":true,"barcolors":[{"time":{{bars[58].Time}},"color":"#112233"},{"time":5,"color":"#112233"}],
             "tables":[{"position":"top_right","cells":[{"row":0,"col":0,"text":"Trend","bg_color":"#FF0000"},{"row":1,"col":1,"text":"Up","bg_color":null}]},{"position":"bottom_left","cells":[{"row":0,"col":0,"text":""}]}]}
            """), bars);
        var study = Assert.Single(run.Drawn);
        Assert.Equal(new[] { 58 }, study.BarColours.Keys);
        var table = Assert.Single(study.Tables);
        Assert.Equal((2, 2, "", "Up"), (table.Rows.Count, table.Rows[0].Count, table.Rows[0][1].Text, table.Rows[1][1].Text));
        var viewport = new ChartViewport();
        viewport.Reset(bars.Count, 800);
        var c = ChartColours.For(true, ChartPalette.ColourBlind);
        var s = ChartScene.Build(new ChartSceneInput
        {
            Bars = bars, Viewport = viewport, Width = 900, Height = 500, Digits = 2, TimeframeSeconds = 60, Colours = c, FontSize = 12, Measure = t => t.Length * 7, NowUnix = 1_000_000,
            View = new ChartView { Levels = false, Volume = "off" }, Studies = new[] { study },
        });
        var own = Assert.Single(s.Rects, r => r.Colour == 0xFF112233);
        // The candle's own body is one pixel larger on every side, in its up colour.
        Assert.Contains(s.Rects, r => r.Colour == c.Up && r.X == own.X - 1 && r.W == own.W + 2);
        Assert.All(new[] { "Trend", "Up" }, w => Assert.InRange(Assert.Single(s.Texts, t => t.Text == w).X, s.PlotWidth / 2, s.PlotWidth));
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
