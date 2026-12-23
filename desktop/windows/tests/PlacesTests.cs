using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class PlacesTests
{
    private static readonly HashSet<string> Every = new() { "journal", "live_calls", "hubs_and_events", "trader_profiles" };
    private static List<Place> Member => Places.For(Every, Array.Empty<string>());
    private static readonly string[] Markets = { "XAUUSD", "BTCUSD", "EURUSD" };

    [Fact]
    public void No_page_is_listed_twice()
    {
        var to = Places.All.SelectMany(p => p.Views).Select(v => v.To).ToList();
        Assert.Equal(to.Count, to.Distinct().Count());
        Assert.All(Places.Settings, s => Assert.NotNull(Places.Of(s.To)));
        Assert.Equal(new[] { "Home", "Signals", "Chart", "Trades", "History" }, Places.UsualTabs.Select(k => Places.All.First(p => p.Key == k).Label));
    }

    [Fact]
    public void Hides_what_the_brand_has_not_opened_and_shows_admin_only_to_staff()
    {
        Assert.Equal(new[] { "Training" }, Places.For(null, Array.Empty<string>()).First(p => p.Key == "learn").Views.Select(v => v.Label));
        Assert.Equal(4, Member.First(p => p.Key == "learn").Views.Count);
        Assert.DoesNotContain(Member, p => p.Key == "admin");
        Assert.Equal(new[] { "Brand admin" }, Places.For(Every, new[] { "users.view" }).First(p => p.Key == "admin").Views.Select(v => v.Label));
    }

    [Fact]
    public void Keeps_the_bar_as_chosen_and_never_hides_the_way_back()
    {
        Assert.Equal(Places.UsualTabs, Places.Tabs(null));
        Assert.Equal(Places.UsualTabs, Places.Tabs(Array.Empty<string>()));
        Assert.Equal(new[] { "chart", "rules" }, Places.Tabs(new[] { "rules", "chart" }));
        Assert.Equal(new[] { "chart" }, Places.Tabs(new[] { "settings", "admin", "nonsense", "chart" }));
        Assert.Equal(5, Places.Tabs(Places.All.Select(p => p.Key)).Count);
    }

    [Theory]
    [InlineData("breakeven", "/trade")]
    [InlineData("trailing", "/rules/management")]
    [InlineData("pine", "/scripts/studio")]
    [InlineData("non-neg", "/rules")]
    [InlineData("prop firm", "/rules/guardian")]
    [InlineData("paper", "/settings/accounts")]
    public void Finds_a_page_by_the_words_people_use(string typed, string to) => Assert.Equal(to, Places.Search(typed, Member, Markets)[0].To);

    [Fact]
    public void Finds_markets_and_single_settings()
    {
        Assert.Equal("XAUUSD", Places.Search("xauusd", Member, Markets)[0].Market);
        Assert.Contains(Places.Search("gold", Member, Markets), f => f.Market == "XAUUSD");
        Assert.Contains(Places.Search("theme", Member, Markets), f => f.Setting == "Theme");
        Assert.Empty(Places.Search("zzzz", Member, Markets));
        Assert.Empty(Places.Search("crm", Member, Array.Empty<string>()));
        Assert.Equal("Password", Places.FindSettings("password", Member)[0].Setting);
        Assert.Empty(Places.FindSettings("", Member));
    }
}
