using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class PriceRangeTests
{
    private static JsonNode Answer(bool on) => JsonNode.Parse($$"""
        {"on":{{(on ? "true" : "false")}},"ranges":[{"hours":24,"at":1000,"price":100,"half_50":5,"half_95":17},{"hours":1,"at":1000,"price":100,"half_50":1,"half_95":3}],"missing":[{"hours":4,"why":"This market shuts within 4 hours."}]}
        """)!;

    [Fact]
    public void Each_range_starts_where_the_shorter_one_ends_and_nothing_is_read_while_it_is_off()
    {
        Assert.Empty(PriceRange.Read(Answer(false)));
        Assert.Empty(PriceRange.Read(null));
        var boxes = PriceRange.Boxes(PriceRange.Read(Answer(true)), 900).ToList();
        Assert.Equal(new[] { (0.0, 4.0, 1), (4.0, 96.0, 24) }, boxes.Select(b => (b.From, b.To, b.Range.Hours)));
    }

    [Fact]
    public void The_range_and_the_noisier_warnings_are_off_until_asked_for()
    {
        var old = new ChartView();
        Assert.True(old.Shows("grid") && old.Shows("warn_shuts") && old.Shows("warn_stuck"));
        foreach (var k in ChartView.OptIn) Assert.False(old.Shows(k), k);
        var on = old.Show("range", true).Show("grid", false);
        Assert.True(on.Shows("range") && !on.Shows("grid"));
        Assert.Equal("grid", on.Show("range", false).Off);
        Assert.Equal("", old.Show("range", true).Show("range", false).Off);
    }

    [Fact]
    public void A_ticket_shows_the_most_serious_warning_that_is_not_turned_off()
    {
        var all = JsonNode.Parse("""{"warnings":[{"id":"stuck","text":"A"},{"id":"shuts","text":"B"},{"id":"range","text":"C"}]}""");
        Assert.Equal("A", StopWarning.First(all, new ChartView()));
        var quiet = new ChartView().Show("warn_stuck", false);
        Assert.Equal("B", StopWarning.First(all, quiet));
        Assert.Equal("", StopWarning.First(all, quiet.Show("warn_shuts", false)));
        Assert.Equal("C", StopWarning.First(all, quiet.Show("warn_shuts", false).Show("warn_range", true)));
        Assert.Equal("", StopWarning.First(null, new ChartView()));
        Assert.Equal("/stop-check?symbol=XAUUSD%2B&stop=0.5&utc_offset_mins=60", StopWarning.Path("XAUUSD+", 0.5, 60));
        Assert.Equal("/stop-check?symbol=XAUUSD&utc_offset_mins=-240", StopWarning.Path("XAUUSD", 0, -240));
        Assert.Single(new[] { 9.99999, 10, 10.00001 }.Select(StopWarning.About).Distinct());
        Assert.NotEqual(StopWarning.About(10), StopWarning.About(12));
    }

    [Fact]
    public void Ask_AI_is_told_the_ranges_and_what_is_missing_only_while_it_is_on()
    {
        var ask = new JsonObject();
        AiCandles.AddRanges(ask, Answer(false));
        Assert.Empty(ask);
        AiCandles.AddRanges(ask, Answer(true));
        Assert.Equal(2, ask["ranges"]!.AsArray().Count);
        Assert.Equal(4, J.L(ask["missing"]![0], "hours"));
    }

    [Fact]
    public void An_unusually_large_order_is_asked_about_unless_that_is_turned_off()
    {
        Assert.Equal("/size-check?symbol=XAGUSD%2B&lots=30.25", SizeQuestion.Path("XAGUSD+", 30.25));
        const string odd = "{\"question\":\"30.25 lots is 3,025 times your usual size on this market, 0.01 lots.\"}";
        var view = new ChartView();
        Assert.StartsWith("30.25 lots is 3,025 times", SizeQuestion.Of(200, odd, view));
        Assert.Null(SizeQuestion.Of(200, odd, view.Show("warn_size", false)));
        foreach (var none in new[] { "{\"question\":null}", "{}", "", "not json" }) Assert.Null(SizeQuestion.Of(200, none, view));
        Assert.Null(SizeQuestion.Of(404, odd, view));
    }
}
