using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class FrontsTests
{
    private static List<Place> Member => Places.For(new HashSet<string> { "journal", "live_calls", "hubs_and_events", "trader_profiles" }, Array.Empty<string>());

    [Fact]
    public void Every_page_with_settings_is_on_the_front_of_settings_once()
    {
        var rows = SettingsFront.For(Member).SelectMany(g => g.Rows).ToList();
        var pages = rows.Where(r => r.Setting is null).Select(r => r.To).ToList();
        Assert.Equal(pages.Count, pages.Distinct().Count());
        foreach (var to in Places.All.SelectMany(p => p.Views).Select(v => v.To).Where(to => to != "/settings" && Places.HasSettings(to))) Assert.Contains(to, pages);
        foreach (var s in Places.Settings) Assert.Contains(rows, r => r.To == s.To);
        Assert.All(rows, r => Assert.False(string.IsNullOrWhiteSpace(r.Line)));
        Assert.Equal(new[] { "Trading accounts", "You", "Trading", "This PC", "Help" }, SettingsFront.For(Member).Select(g => g.Title));
    }

    [Fact]
    public void A_row_that_opens_at_a_setting_names_one_the_search_knows() =>
        Assert.All(SettingsFront.Groups.SelectMany(g => g.Rows).Where(r => r.Setting is not null), r => Assert.Contains(Places.Settings, s => s.Label == r.Setting && s.To == r.To));

    [Fact]
    public void The_list_beside_an_open_page_has_every_page_of_settings()
    {
        var beside = SettingsFront.Beside(Member).SelectMany(g => g.Rows).Select(r => r.To).OrderBy(x => x);
        Assert.Equal(Places.All.First(p => p.Key == "settings").Views.Select(v => v.To).Where(t => t != "/settings").OrderBy(x => x), beside);
    }

    [Fact]
    public void Settings_opens_on_its_front_and_the_settings_search_finds_only_what_can_be_set()
    {
        Assert.Equal("/settings", Places.All.First(p => p.Key == "settings").To);
        Assert.DoesNotContain(Places.FindSettings("settings", Member), f => f.To == "/settings");
        Assert.Equal("/chart", Places.FindSettings("1-click", Member)[0].To);
        Assert.Contains(Places.FindSettings("grid", Member), f => f.Setting == "Grid");
    }

    [Theory]
    [InlineData("Main", true, false, true, true, "Main, paper in use", "Connected, pretend money")]
    [InlineData("Main", true, false, true, false, "Main, paper in use", "Connected, trading paused")]
    [InlineData("Live", false, false, true, true, "Live, MT5 in use", "Connected, armed")]
    [InlineData("Live", false, true, false, true, "Live, view only in use", "Not connected")]
    [InlineData(null, false, false, false, false, "Add an MT5 or paper account", "No account in use")]
    public void Says_which_account_is_in_use(string? name, bool paper, bool view, bool up, bool armed, string account, string connection)
    {
        Assert.Equal(account, SettingsFront.Account(name, paper, view));
        Assert.Equal(connection, SettingsFront.Connection(name is not null, paper, view, up, armed));
    }

    [Fact]
    public void The_front_has_two_rows_for_accounts_and_the_search_still_finds_adding_one()
    {
        Assert.Equal(new[] { "Accounts", "Connection and arming" }, SettingsFront.Groups[0].Rows.Select(r => r.Label));
        Assert.Contains(Places.FindSettings("add an account", Member), f => f.Setting == "Add an account");
        Assert.Contains(Places.FindSettings("disarm", Member), f => f.Setting == "Connection and arming");
        Assert.Contains(Places.FindSettings("hedging", Member), f => f.To == "/rules/management");
    }

    [Fact]
    public void Says_what_the_rest_is_set_to()
    {
        Assert.Equal("Signed in as a@b.test", SettingsFront.Who(true, " ", "a@b.test"));
        Assert.Equal("Not signed in", SettingsFront.Who(false, "Sam", "a@b.test"));
        Assert.Equal("As Windows is set, green and red", SettingsFront.Appearance("System", false));
        Assert.Equal("Home, Chart", SettingsFront.Bar(new[] { "home", "chart" }));
        Assert.Equal("Buy and Sell at the top, 1-click off", SettingsFront.Chart("", false));
        Assert.Equal("Buy and Sell hidden, 1-click on", SettingsFront.Chart("hidden", true));
    }

    // ---- the menu ------------------------------------------------------------------

    [Fact]
    public void Every_place_and_page_says_what_it_is_for_in_a_few_words()
    {
        Assert.All(Places.All, p => Assert.InRange(p.Line.Length, 10, 48));
        Assert.All(Places.All.SelectMany(p => p.Views), v => Assert.InRange(v.Line.Length, 10, 52));
    }

    [Theory]
    [InlineData("plain english", "/strategies/build")]
    [InlineData("paste pine", "/strategies/build")]
    [InlineData("order ticket", "/trade/new")]
    public void The_search_finds_pages_the_menu_does_not_list(string typed, string to) => Assert.Contains(Places.Search(typed, Member, Array.Empty<string>()), f => f.To == to);

    [Fact]
    public void A_page_inside_a_closed_one_is_not_found() => Assert.DoesNotContain(Places.Search("log a trade", Places.For(new HashSet<string>(), Array.Empty<string>()), Array.Empty<string>()), f => f.To == "/journal/new");

    // ---- the chart's toolbar and menu ----------------------------------------------

    [Theory]
    [InlineData(300)]
    [InlineData(560)]
    [InlineData(600)]
    [InlineData(700)]
    [InlineData(1600)]
    public void Whatever_does_not_fit_on_the_toolbar_is_in_the_menu(double width)
    {
        var (shown, inMenu, _) = ChartMenu.Plan(width);
        Assert.Equal(Enum.GetValues<ChartTool>(), shown.Concat(inMenu).OrderBy(t => t));
        var first = ChartMenu.Front(inMenu)[0];
        if (inMenu.Count > 0) Assert.Equal(inMenu.Count, first.Items.Count); else Assert.Equal("Trade", first.Title);
    }

    [Fact]
    public void The_order_button_stays_longest_and_a_wide_toolbar_uses_words()
    {
        Assert.Equal(new[] { ChartTool.Order }, ChartMenu.Plan(580).Shown);
        Assert.Empty(ChartMenu.Plan(500).Shown);
        Assert.False(ChartMenu.Plan(1039).InWords);
        Assert.True(ChartMenu.Plan(1040).InWords);
    }

    [Fact]
    public void Everything_the_old_toolbar_and_row_did_is_still_there()
    {
        var keys = ChartMenu.Front(Enum.GetValues<ChartTool>()).SelectMany(g => g.Items).Concat(ChartMenu.Folds(false).SelectMany(f => f.Items)).Select(i => i.Key).ToList();
        foreach (var had in new[] { "studies", "draw", "askai", "views", "replay", "window", "layout", "order", "ticket", "trades", "settings", "fit", "latest" }) Assert.Contains(had, keys);
        Assert.Equal(keys.Count, keys.Distinct().Count());
        Assert.Equal(new[] { "trades", "alerts", "drawings", "quotes", "volume", "crosshair" }, ChartMenu.Shows.Select(s => s.Kind));
        Assert.All(ChartMenu.Shows.Where(s => s.Kind != "volume"), s => Assert.Contains(s.Kind, ChartView.Kinds));
        Assert.All(keys.Where(k => k.StartsWith('/')), k => Assert.NotNull(Places.Of(k)));
    }

    [Fact]
    public void The_menu_is_short_and_one_click_is_only_a_setting()
    {
        // Two or three groups and three folded rows; with a wide window two tiles and three rows.
        Assert.Equal(new[] { "Trade" }, ChartMenu.Front(Array.Empty<ChartTool>()).Select(g => g.Title));
        Assert.Equal(new[] { "Look", "Tools", "Go to" }, ChartMenu.Folds(false).Select(f => f.Title));
        Assert.All(ChartMenu.Folds(false), f => Assert.False(string.IsNullOrWhiteSpace(f.Line)));
        Assert.DoesNotContain(ChartMenu.Folds(true).SelectMany(f => f.Items), i => i.Key == "oneclick");
        Assert.Contains(Places.FindSettings("1-click", Member), f => f.To == "/chart");
    }

    // ---- building a strategy ---------------------------------------------------------

    [Fact]
    public void What_was_read_is_told_apart_from_a_usual_setting_and_from_what_was_left()
    {
        var (taken, left, s) = BuildWays.Of(BuildWays.Words, JsonNode.Parse("""{"strategy":{"name":"A"},"read_back":["Gold on M15"," (default) 0.5% at risk. ",""],"unread":["when I feel lucky"]}"""));
        Assert.Equal(new[] { "Gold on M15", "Usual setting: 0.5% at risk" }, taken);
        Assert.Equal(new[] { "when I feel lucky" }, left);
        Assert.NotNull(s);
    }

    [Fact]
    public void A_script_that_cannot_be_converted_says_what_stood_in_the_way()
    {
        var (_, left, s) = BuildWays.Of(BuildWays.Pine, JsonNode.Parse("""{"strategy":null,"notes":[],"not_convertible":["Can't convert: ta.crossover"]}"""));
        Assert.Equal(new[] { "ta.crossover" }, left);
        Assert.Null(s);
        Assert.NotEqual(BuildWays.Nothing(BuildWays.Pine), BuildWays.Nothing(BuildWays.Words));
    }

    [Fact]
    public void A_test_that_runs_out_of_candles_says_so_without_jargon() =>
        Assert.Equal("Older candles for this market are not available right now. Try again later.", EngineWords.Refusal(new EngineAnswer(502, """{"error":"transport unavailable: older candles for this market are not available right now. Try again later"}""")).TrimEnd('.') + ".");
}
