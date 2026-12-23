using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class ChartViewportTests
{
    [Fact]
    public void A_fresh_chart_shows_the_latest_candles_with_room_on_the_right()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        Assert.Equal(100, view.BarsVisible); // about 8 px a candle
        Assert.True(view.FollowLatest);
        Assert.Equal(300 - 100 + ChartViewport.RightMarginBars, view.FirstVisible);
    }

    [Fact]
    public void A_short_history_is_not_stretched_into_fat_candles_past_the_limit()
    {
        var view = new ChartViewport();
        view.Reset(5, 8000);
        Assert.True(view.BarsVisible >= ChartViewport.MinBars);
    }

    [Fact]
    public void Dragging_right_goes_back_in_time_and_stops_following()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        var before = view.FirstVisible;
        view.Pan(80, 800, 300); // 10 candles
        Assert.Equal(before - 10, view.FirstVisible, 6);
        Assert.False(view.FollowLatest);
        view.GoToLatest(300);
        Assert.True(view.FollowLatest);
        Assert.Equal(before, view.FirstVisible, 6);
    }

    [Fact]
    public void A_new_candle_scrolls_the_chart_only_while_it_follows_the_latest()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        view.OnBarsChanged(301);
        Assert.Equal(301 - 100 + ChartViewport.RightMarginBars, view.FirstVisible);

        view.Pan(400, 800, 301);
        var held = view.FirstVisible;
        view.OnBarsChanged(302);
        Assert.Equal(held, view.FirstVisible);
    }

    [Fact]
    public void The_chart_cannot_be_dragged_off_its_candles()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        view.Pan(1_000_000, 800, 300);
        Assert.Equal(-view.BarsVisible + 1, view.FirstVisible, 6);
        view.Pan(-1_000_000, 800, 300);
        Assert.Equal(299, view.FirstVisible, 6);
    }

    [Fact]
    public void Zooming_a_chart_that_is_scrolled_back_keeps_the_candle_under_the_pointer()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        view.Pan(400, 800, 300);
        const double anchorX = 300;
        var indexBefore = view.IndexAt(anchorX, 800);
        view.Zoom(2.0, anchorX, 800, 300);
        Assert.Equal(50, view.BarsVisible, 6);
        Assert.Equal(indexBefore, view.IndexAt(anchorX, 800), 6);
        Assert.False(view.FollowLatest);
    }

    [Fact]
    public void Zooming_a_chart_that_follows_the_latest_keeps_the_latest_candle_in_place()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        view.Zoom(2.0, 100, 800, 300);
        Assert.True(view.FollowLatest);
        Assert.Equal(300 - 50 + ChartViewport.RightMarginBars, view.FirstVisible, 6);
    }

    [Fact]
    public void Zoom_stops_at_its_limits()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        for (var i = 0; i < 50; i++) view.Zoom(2.0, 400, 800, 300);
        Assert.Equal(ChartViewport.MinBars, view.BarsVisible);
        for (var i = 0; i < 50; i++) view.Zoom(0.5, 400, 800, 300);
        Assert.Equal(ChartViewport.MaxBars, view.BarsVisible);
    }

    [Fact]
    public void The_price_window_is_the_visible_candles_plus_a_margin()
    {
        var bars = new List<Bar>();
        for (var i = 0; i < 200; i++) bars.Add(new Bar(i * 900, 100, 110, 90, 105));
        bars[0] = new Bar(0, 100, 5000, 1, 100); // far off screen: must not stretch the window
        var view = new ChartViewport();
        view.Reset(bars.Count, 400);
        var range = view.PriceRange(bars, 105);
        Assert.NotNull(range);
        Assert.Equal(90 - 20 * 0.08, range!.Value.Min, 6);
        Assert.Equal(110 + 20 * 0.08, range.Value.Max, 6);
        Assert.Null(view.PriceRange(new List<Bar>(), 0));
    }
}

public class ChartSceneTests
{
    private static readonly ChartColours Colours = ChartColours.For(dark: true, ChartPalette.Standard);

    /// 300 fifteen-minute candles climbing a penny at a time from 4200.00, each an up candle
    /// except every fifth, which closes down.
    private static List<Bar> Gold(int count = 300, long start = 1_795_000_500)
    {
        var bars = new List<Bar>();
        var price = 4200.0;
        for (var i = 0; i < count; i++)
        {
            var down = i % 5 == 4;
            var open = price;
            var close = down ? price - 0.4 : price + 0.6;
            bars.Add(new Bar(start + i * 900L, open, Math.Max(open, close) + 0.3, Math.Min(open, close) - 0.3, Math.Round(close, 2)));
            price = Math.Round(close, 2);
        }
        return bars;
    }

    [Fact]
    public void A_past_trades_prices_are_kept_in_view_unless_one_is_far_away()
    {
        var plain = ChartScene.Build(Input(Gold()));
        var (near, far) = (plain.PriceMax + (plain.PriceMax - plain.PriceMin) * 0.3, plain.PriceMax * 3);
        var lines = new List<ChartLine> { new("t", "tp", far, "Target", LineLook.Target), new("e", "entry", near, "Entry", LineLook.Entry) };
        var fitted = ChartScene.Build(Input(Gold(), lines: lines, fit: true));
        Assert.InRange(near, fitted.PriceMin, fitted.PriceMax);
        Assert.True(fitted.PriceMax < far);
        Assert.True(fitted.PriceMin < plain.PriceMin && fitted.PriceMin > plain.PriceMin - (plain.PriceMax - plain.PriceMin));
        Assert.Equal(plain.PriceMax, ChartScene.Build(Input(Gold(), lines: lines)).PriceMax);
    }

    [Fact]
    public void Names_at_one_place_on_the_chart_do_not_cover_each_other()
    {
        var bars = Gold();
        var at = bars.Count - 5;
        var marks = new List<ScriptMark> { new(at, bars[at].Low, true, 1, "Entry 10", null), new(at, bars[at].Low, null, 1, "Support", null), new(at, bars[at].Low, null, 1, "Liquidity", null) };
        var texts = ChartScene.Build(Input(bars, studies: new[] { new DrawnStudy { Key = "review", Name = "Trade", Marks = marks } })).Texts.Where(t => t.Text is "Entry 10" or "Support" or "Liquidity").Select(t => t.Y).Order().ToList();
        Assert.Equal(3, texts.Count);
        Assert.True(texts[1] - texts[0] >= 12 && texts[2] - texts[1] >= 12);
    }

    [Fact]
    public void A_level_at_the_edge_of_the_chart_keeps_its_name_on_the_other_side()
    {
        var plain = ChartScene.Build(Input(Gold()));
        var at = Gold().Count - 5;
        var top = plain.PriceMax - (plain.PriceMax - plain.PriceMin) * 0.01;
        var low = plain.PriceMin + (plain.PriceMax - plain.PriceMin) * 0.01;
        var marks = new List<ScriptMark> { new(at, top, null, -1, "Resistance", null), new(at, low, null, 1, "Support", null) };
        var scene = ChartScene.Build(Input(Gold(), studies: new[] { new DrawnStudy { Key = "review", Name = "Trade", Marks = marks } }));
        Assert.True(Assert.Single(scene.Texts, t => t.Text == "Resistance").Y > scene.YOf(top));
        Assert.True(Assert.Single(scene.Texts, t => t.Text == "Support").Y < scene.YOf(low));
    }

    [Fact]
    public void A_level_that_runs_past_the_view_is_named_where_it_can_be_seen()
    {
        var bars = Gold();
        var plain = ChartScene.Build(Input(bars));
        var middle = (plain.PriceMax + plain.PriceMin) / 2;
        List<ScriptMark> Marks((int, int)? along) => new() { new(bars.Count + 40, middle, null, -1, "Resistance", null, along) };
        ChartScene With((int, int)? along) => ChartScene.Build(Input(bars, studies: new[] { new DrawnStudy { Key = "review", Name = "Trade", Marks = Marks(along) } }));
        Assert.DoesNotContain(With(null).Texts, t => t.Text == "Resistance");
        Assert.InRange(Assert.Single(With((0, bars.Count + 40)).Texts, t => t.Text == "Resistance").X, 0, plain.PlotWidth);
        Assert.DoesNotContain(With((bars.Count + 30, bars.Count + 40)).Texts, t => t.Text == "Resistance");
    }

    [Fact]
    public void The_replay_names_a_level_that_is_still_open_when_the_view_ends_before_the_last_candle()
    {
        var bars = Gold();
        var known = bars.Count - 30;
        var structure = new ReviewStructure(Array.Empty<StructureEvent>(), new[] { new FocusMark("resistance", true, known - 5, known, null, bars[known].Close, "Resistance", "") });
        var trade = new TradeReview("XAUUSD", true, bars[known].Time, bars[known + 2].Time, bars[known].Close, bars[known + 2].Close, null, Array.Empty<double>(), Array.Empty<TradeMark>(), 0);
        var input = Input(bars, studies: ReplayMarks.Draw(bars, bars.Count, trade, Array.Empty<PlacedMark>(), structure, 2, Colours));
        input.Viewport.Show(known - 20, known + 10);
        Assert.True(input.Viewport.VisibleRange(bars.Count).Item2 < bars.Count - 1);
        Assert.InRange(Assert.Single(ChartScene.Build(input).Texts, t => t.Text == "Resistance").X, 0, 800 - 80);
    }

    private static ChartSceneInput Input(List<Bar> bars, DayLevels? levels = null, long? now = null, IReadOnlyList<ChartLine>? lines = null, bool fit = false, IReadOnlyList<DrawnStudy>? studies = null)
    {
        var view = new ChartViewport();
        view.Reset(bars.Count, 800 - 80);
        return new ChartSceneInput
        {
            Lines = lines ?? Array.Empty<ChartLine>(), FitLines = fit, Studies = studies ?? Array.Empty<DrawnStudy>(),
            Bars = bars,
            Viewport = view,
            Width = 800,
            Height = 500,
            Digits = 2,
            TimeframeSeconds = 900,
            LastPrice = bars.Count > 0 ? bars[^1].Close : 0,
            Levels = levels,
            Colours = Colours,
            FontSize = 12,
            Measure = text => text.Length * 7.0,
            NowUnix = now ?? (bars.Count > 0 ? bars[^1].Time + 176 : 0),
            TimeZone = TimeZoneInfo.Utc,
        };
    }

    [Fact]
    public void With_no_candles_there_is_a_ground_and_nothing_else()
    {
        var scene = ChartScene.Build(Input(new List<Bar>()));
        Assert.Equal(Colours.Background, scene.Rects[0].Colour);
        Assert.Empty(scene.Texts);
        Assert.Empty(scene.Pills);
        Assert.Null(scene.LastTag);
    }

    [Fact]
    public void The_price_axis_is_as_wide_as_its_own_text()
    {
        var scene = ChartScene.Build(Input(Gold()));
        // Android: six whole digits, the decimals and the point, plus 12.
        Assert.Equal(9 * 7.0 + 12, scene.PriceAxisWidth);
        Assert.Equal(800 - scene.PriceAxisWidth, scene.PlotWidth);
        Assert.Equal(500 - (12 + 12), scene.PlotHeight);
    }

    [Fact]
    public void Price_labels_sit_on_round_steps_with_the_digits_of_the_market()
    {
        var scene = ChartScene.Build(Input(Gold()));
        var labels = scene.Texts.Where(t => t.Kind == SceneTextKind.PriceAxis).ToList();
        Assert.True(labels.Count >= 5, $"only {labels.Count} labels");
        var step = PriceAxis.NiceStep(scene.PriceMax - scene.PriceMin, PriceAxis.WantedLabels(scene.PlotHeight, 12 * 1.5));
        foreach (var label in labels)
        {
            Assert.Matches(@"^\d+\.\d{2}$", label.Text);
            var value = double.Parse(label.Text, System.Globalization.CultureInfo.InvariantCulture);
            Assert.Equal(Math.Round(value / step) * step, value, 6);
            Assert.Equal(scene.YOf(value), label.Y, 3);
            Assert.True(label.X > scene.PlotWidth);
        }
    }

    [Fact]
    public void Candles_take_the_up_and_down_colours_and_stay_inside_the_plot()
    {
        var scene = ChartScene.Build(Input(Gold()));
        var up = scene.Rects.Count(r => r.Colour == Colours.Up);
        var down = scene.Rects.Count(r => r.Colour == Colours.Down);
        Assert.True(up > down && down > 0, $"up {up}, down {down}");
        foreach (var r in scene.Rects.Where(r => r.Colour == Colours.Up || r.Colour == Colours.Down))
        {
            Assert.True(r.X >= 0 && r.X + r.W <= scene.PlotWidth + 1e-6);
            Assert.True(r.Y >= 0 && r.Y + r.H <= scene.PlotHeight + 1e-6);
            Assert.True(r.W >= 1 && r.H >= 1);
        }
    }

    [Fact]
    public void The_palette_changes_the_candles()
    {
        var input = Input(Gold());
        input.Colours = ChartColours.For(dark: true, ChartPalette.ColourBlind);
        var scene = ChartScene.Build(input);
        Assert.Contains(scene.Rects, r => r.Colour == 0xFF4C92F2u);
        Assert.Contains(scene.Rects, r => r.Colour == 0xFFF0902Fu);
        Assert.DoesNotContain(scene.Rects, r => r.Colour == Colours.Up || r.Colour == Colours.Down);
    }

    [Fact]
    public void The_last_price_has_a_dashed_line_and_a_tag_with_the_countdown()
    {
        var bars = Gold();
        var scene = ChartScene.Build(Input(bars)); // 176 s into a 900 s candle
        Assert.NotNull(scene.LastTag);
        Assert.Equal(PriceAxis.FormatPrice(bars[^1].Close, 2), scene.LastTag!.Price);
        Assert.Equal("12:04", scene.LastTag.Countdown);
        Assert.Equal(scene.YOf(bars[^1].Close), scene.LastTag.Y, 3);
        var dashes = scene.Rects.Where(r => r.Colour == Colours.LastPrice && r.H <= 1.01 && r.X < scene.PlotWidth).ToList();
        Assert.True(dashes.Count > 20, "the last-price line is dashed across the plot");
        // The tag itself is a block of the same colour in the price strip.
        Assert.Contains(scene.Rects, r => r.Colour == Colours.LastPrice && r.X >= scene.PlotWidth && r.H > 10);
    }

    [Fact]
    public void No_axis_label_sits_under_the_last_price_tag()
    {
        var scene = ChartScene.Build(Input(Gold()));
        var lineHeight = 12 * PriceAxis.AxisLineHeight;
        var tag = scene.LastTag!;
        Assert.NotNull(tag.Countdown); // the tag is two lines tall here
        foreach (var label in scene.Texts.Where(t => t.Kind == SceneTextKind.PriceAxis))
        {
            Assert.True(Math.Abs(label.Y - tag.Y) >= lineHeight * 0.8);
            // The label's own text (half a line either side of its centre) clears the whole tag.
            Assert.True(label.Y + 6 <= tag.Top || label.Y - 6 >= tag.Top + tag.Height, $"label at {label.Y} is under the tag {tag.Top}..{tag.Top + tag.Height}");
        }
    }

    [Fact]
    public void A_candle_that_has_run_over_shows_no_countdown()
    {
        var bars = Gold();
        var scene = ChartScene.Build(Input(bars, now: bars[^1].Time + 5000));
        Assert.Null(scene.LastTag!.Countdown);
    }

    [Fact]
    public void The_previous_day_levels_are_lines_with_named_price_tags()
    {
        var bars = Gold();
        var last = bars[^1].Close;
        var scene = ChartScene.Build(Input(bars, new DayLevels(last + 2, last - 6, last - 1, HighTaken: false, LowTaken: true)));
        Assert.Equal(2, scene.Pills.Count);
        var low = scene.Pills[0];
        var high = scene.Pills[1];
        Assert.Equal($"PDL {PriceAxis.FormatPrice(last - 6, 2)} · taken", low.Text);
        Assert.Equal($"PDH {PriceAxis.FormatPrice(last + 2, 2)}", high.Text);
        Assert.True(low.Taken);
        Assert.False(high.Taken);
        Assert.Equal(scene.YOf(last + 2), high.Y, 3);
        Assert.Equal(scene.PlotWidth - 6, high.Right, 3);
        // Each has a line right across the plot, dimmer once taken.
        Assert.Contains(scene.Rects, r => r.Colour == Argb.WithAlpha(Colours.LevelDay, 0.9) && r.W >= scene.PlotWidth - 1);
        Assert.Contains(scene.Rects, r => r.Colour == Argb.WithAlpha(Colours.LevelDay, 0.4) && r.W >= scene.PlotWidth - 1);
    }

    [Fact]
    public void A_level_outside_the_price_window_is_not_drawn()
    {
        var bars = Gold();
        var scene = ChartScene.Build(Input(bars, new DayLevels(9000, 1, 4000, false, false)));
        Assert.Empty(scene.Pills);
    }

    [Fact]
    public void Time_labels_are_clock_times_and_a_new_day_is_named()
    {
        var scene = ChartScene.Build(Input(Gold()));
        var labels = scene.Texts.Where(t => t.Kind == SceneTextKind.TimeAxis).ToList();
        Assert.True(labels.Count >= 3, $"only {labels.Count} time labels");
        Assert.Contains(labels, l => System.Text.RegularExpressions.Regex.IsMatch(l.Text, @"^\d{2}:00$"));
        Assert.Contains(labels, l => System.Text.RegularExpressions.Regex.IsMatch(l.Text, @"^\d{1,2} [A-Z][a-z]{2}$"));
        // Left to right, never overlapping.
        for (var i = 1; i < labels.Count; i++)
            Assert.True(labels[i].X >= labels[i - 1].X + labels[i - 1].Text.Length * 7.0 + 10 - 1e-6);
    }

    [Fact]
    public void Price_and_position_convert_both_ways()
    {
        var scene = ChartScene.Build(Input(Gold()));
        Assert.Equal(4250.0, scene.PriceOf(scene.YOf(4250.0)), 6);
        Assert.Equal(0, scene.YOf(scene.PriceMax), 6);
        Assert.Equal(scene.PlotHeight, scene.YOf(scene.PriceMin), 6);
    }
}

public class ChartRasterTests
{
    [Fact]
    public void Rectangles_are_painted_in_order_scaled_and_clipped()
    {
        var rects = new List<SceneRect>
        {
            new(0, 0, 4, 4, 0xFF000000u),
            new(1, 1, 2, 2, 0xFF3FBF7Fu),
            new(3, 3, 50, 50, 0x80FFFFFFu), // half-white over black, running off the edge
            new(-5, -5, 5.5, 5.5, 0xFFE0524Fu), // only its corner is on the surface
        };
        var pixels = new uint[8 * 8];
        ChartRaster.Paint(rects, pixels, 8, 8, scale: 2.0);

        uint At(int x, int y) => pixels[y * 8 + x];
        Assert.Equal(0xFFE0524Fu, At(0, 0));
        Assert.Equal(0xFF000000u, At(1, 1));
        Assert.Equal(0xFF3FBF7Fu, At(2, 2));
        Assert.Equal(0xFF3FBF7Fu, At(5, 5));
        Assert.Equal(0xFF808080u, At(6, 6));
        Assert.Equal(0xFF808080u, At(7, 7));
    }

    [Fact]
    public void A_hairline_is_never_thinner_than_one_pixel()
    {
        var pixels = new uint[4 * 4];
        ChartRaster.Paint(new List<SceneRect> { new(0, 1.3, 4, 0.2, 0xFFFFFFFFu) }, pixels, 4, 4, scale: 1.0);
        Assert.Equal(4, pixels.Count(p => p == 0xFFFFFFFFu));
    }
}
