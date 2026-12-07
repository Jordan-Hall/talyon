using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class WindowLayoutTests
{
    private static readonly ScreenRect Primary = new(0, 0, 1920, 1040);
    private static readonly ScreenRect Second = new(1920, 0, 2560, 1400);

    [Fact]
    public void What_was_open_and_where_comes_back_after_a_save()
    {
        var state = new DesktopState
        {
            Palette = ChartPalette.ColourBlind,
            Theme = ThemeChoice.Light,
            Main = new ChartWindowState("BTCUSD", "H1", new ScreenRect(10, 20, 1200, 800), true),
        };
        state.ChartWindows.Add(new ChartWindowState("XAUUSD", "M5", new ScreenRect(2000, 100, 900, 600), false));
        state.ChartWindows.Add(new ChartWindowState("EURUSD", "D1", null, false));

        var back = DesktopState.FromJson(state.ToJson());

        Assert.Equal(ChartPalette.ColourBlind, back.Palette);
        Assert.Equal(ThemeChoice.Light, back.Theme);
        Assert.Equal(state.Main, back.Main);
        Assert.Equal(state.ChartWindows, back.ChartWindows);
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("not json")]
    [InlineData("[1,2]")]
    public void A_missing_or_damaged_file_is_a_fresh_start(string? json)
    {
        var state = DesktopState.FromJson(json);
        Assert.Null(state.Palette); // not chosen yet: the brand's default applies
        Assert.Equal(ThemeChoice.System, state.Theme);
        Assert.Equal("XAUUSD", state.Main.Symbol);
        Assert.Equal("M15", state.Main.Timeframe);
        Assert.Null(state.Main.Bounds);
        Assert.Empty(state.ChartWindows);
    }

    [Fact]
    public void Damaged_entries_are_dropped_and_the_rest_kept()
    {
        const string json = """
            {"palette":"purple","theme":"dark","main":{"symbol":"","timeframe":"M7"},
             "chartWindows":[{"symbol":"xauusd","timeframe":"h4","bounds":{"x":1,"y":2,"width":800,"height":600}},
                             {"timeframe":"M5"}, 7,
                             {"symbol":"GER40","timeframe":"M5","bounds":{"x":1,"y":2,"width":-5,"height":600}}]}
            """;
        var state = DesktopState.FromJson(json);
        Assert.Null(state.Palette);
        Assert.Equal(ThemeChoice.Dark, state.Theme);
        Assert.Equal(new ChartWindowState("XAUUSD", "M15", null, false), state.Main);
        Assert.Equal(
            new[]
            {
                new ChartWindowState("XAUUSD", "H4", new ScreenRect(1, 2, 800, 600), false),
                new ChartWindowState("GER40", "M5", null, false),
            },
            state.ChartWindows);
    }

    [Fact]
    public void No_more_chart_windows_come_back_than_the_limit()
    {
        var state = new DesktopState();
        for (var i = 0; i < 40; i++) state.ChartWindows.Add(new ChartWindowState("XAUUSD", "M15", null, false));
        Assert.Equal(DesktopState.MaxChartWindows, DesktopState.FromJson(state.ToJson()).ChartWindows.Count);
    }

    [Fact]
    public void A_window_on_the_second_monitor_stays_there()
    {
        var wanted = new ScreenRect(2400, 200, 1000, 700);
        Assert.Equal(wanted, WindowPlacement.Fit(wanted, new[] { Primary, Second }));
    }

    [Fact]
    public void A_window_whose_monitor_has_gone_comes_back_onto_the_main_one()
    {
        var fitted = WindowPlacement.Fit(new ScreenRect(2400, 200, 1000, 700), new[] { Primary });
        Assert.Equal(1000, fitted.Width);
        Assert.Equal(700, fitted.Height);
        Assert.True(fitted.X >= Primary.X && fitted.X + fitted.Width <= Primary.X + Primary.Width);
        Assert.True(fitted.Y >= Primary.Y && fitted.Y + fitted.Height <= Primary.Y + Primary.Height);
    }

    [Fact]
    public void A_window_with_only_a_sliver_on_screen_is_brought_back()
    {
        var fitted = WindowPlacement.Fit(new ScreenRect(1900, 1030, 1000, 700), new[] { Primary });
        Assert.True(fitted.X + fitted.Width <= Primary.Width);
        Assert.True(fitted.Y + fitted.Height <= Primary.Height);
    }

    [Fact]
    public void A_window_bigger_than_the_monitor_is_made_to_fit_and_a_tiny_one_is_made_usable()
    {
        var big = WindowPlacement.Fit(new ScreenRect(0, 0, 5000, 3000), new[] { Primary });
        Assert.Equal(Primary, big);
        var tiny = WindowPlacement.Fit(new ScreenRect(100, 100, 10, 10), new[] { Primary });
        Assert.Equal(WindowPlacement.MinWidth, tiny.Width);
        Assert.Equal(WindowPlacement.MinHeight, tiny.Height);
    }

    [Fact]
    public void A_snapped_window_keeps_its_place_exactly()
    {
        // Snapped to the left half: it must not be nudged when restored.
        var snapped = new ScreenRect(0, 0, 960, 1040);
        Assert.Equal(snapped, WindowPlacement.Fit(snapped, new[] { Primary, Second }));
    }

    [Fact]
    public void With_no_monitors_reported_the_wanted_place_is_used_as_it_is()
    {
        var wanted = new ScreenRect(5, 5, 900, 600);
        Assert.Equal(wanted, WindowPlacement.Fit(wanted, Array.Empty<ScreenRect>()));
    }

    [Fact]
    public void A_new_window_opens_a_step_down_and_right_and_wraps_at_the_edge()
    {
        var first = new ScreenRect(100, 100, 900, 600);
        var next = WindowPlacement.Cascade(first, Primary);
        Assert.Equal(new ScreenRect(100 + WindowPlacement.CascadeStep, 100 + WindowPlacement.CascadeStep, 900, 600), next);

        var atEdge = new ScreenRect(1000, 430, 900, 600);
        var wrapped = WindowPlacement.Cascade(atEdge, Primary);
        Assert.True(wrapped.X + wrapped.Width <= Primary.Width);
        Assert.True(wrapped.Y + wrapped.Height <= Primary.Height);
    }
}
