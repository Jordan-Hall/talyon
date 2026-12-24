using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class SharedChartsTests
{
    private static JsonObject Shared(string shape, string points, string more = "") => (JsonObject)JsonNode.Parse($$"""{"id":"a","shape":"{{shape}}","points":{{points}},"text":"","colour":"#112233","width":1.5{{more}}}""")!;

    [Fact]
    public void AZoneIsDrawnWhereItWasShared()
    {
        var d = SharedCharts.Read(Shared("rect", "[[1700000000,10],[1700003600,12]]"))!;
        Assert.Equal((DrawingKind.Rectangle, 1700000000L, 10.0, 1700003600L, 12.0), (d.Kind, d.Time1, d.Price1, d.Time2, d.Price2));
        Assert.Equal(("#112233", 2), (d.Colour, d.Width));
    }

    [Fact]
    public void ARayCarriesOnButNeverBelowZero()
    {
        Assert.Equal(1700000000 + 20 * 60, SharedCharts.Read(Shared("ray", "[[1700000000,10],[1700000060,10.1]]"))!.Time2);
        Assert.Equal(1700000060, SharedCharts.Read(Shared("ray", "[[1700000000,10],[1700000060,9]]"))!.Time2);
    }

    [Fact]
    public void WordsAreDrawnAndBrokenShapesAreNot()
    {
        var words = Shared("text", "[[1700000000,10]]");
        Assert.Null(SharedCharts.Read(words));
        words["text"] = "Weekly\nhigh";
        var d = SharedCharts.Read(words)!;
        Assert.Equal((DrawingKind.Text, "Weekly high", 1700000000L, 10.0), (d.Kind, d.Words, d.Time1, d.Price1));
        var body = SharedCharts.Body(d, "", "")!;
        Assert.Equal(("text", 1), (J.S(body, "shape"), body["points"]!.AsArray().Count));
        Assert.Null(SharedCharts.Problem(body));
        Assert.Equal(d, SharedCharts.Read(body)! with { Id = d.Id });
        var line = Shared("hline", "[[1700000000,10]]");
        line["text"] = "Day low";
        Assert.Equal("Day low", SharedCharts.Read(line)!.Words);
        Assert.Equal(("Day low (line at a price)", "Weekly high (words)"), (SharedCharts.Name(line), SharedCharts.Name(body)));
        Assert.Equal(200, Drawing.Plain(new string('a', 300)).Length);
        Assert.Null(SharedCharts.Read(Shared("trend_line", "[[1700000000,10]]")));
        Assert.Null(SharedCharts.Read(null));
    }

    [Fact]
    public void WhatIsSharedReadsBackTheSame()
    {
        var mine = new Drawing(DrawingKind.Trend, 1700000000, 1.1, 1700003600, 1.2) { Colour = "#38bdf8", Width = 2 };
        var body = SharedCharts.Body(mine, "Trend", "M15")!;
        Assert.Null(SharedCharts.Problem(body));
        var back = SharedCharts.Read(body)! with { Id = mine.Id };
        // The label given when it is shared is what the line then says.
        Assert.Equal(mine with { Words = "Trend" }, back);
        Assert.Equal(mine, SharedCharts.Read(SharedCharts.Body(mine, "", "M15")!)! with { Id = mine.Id });
        Assert.Null(SharedCharts.Body(mine with { Kind = DrawingKind.Fibonacci }, "", "M15"));
    }

    [Fact]
    public void AZoneNeverAlerts()
    {
        Assert.False(J.B(SharedCharts.Edited(Shared("rect", "[[1700000000,10],[1700003600,12]]"), "", "#112233", 1, "", true), "alert"));
        Assert.True(J.B(SharedCharts.Edited(Shared("hline", "[[1700000000,10]]"), "", "#112233", 1, "", true), "alert"));
    }

    [Fact]
    public void ADrawingWithNoTimeframeIsOnThemAll()
    {
        Assert.True(SharedCharts.On(Shared("hline", "[[1,1]]"), "H1"));
        Assert.False(SharedCharts.On(Shared("hline", "[[1,1]]", ",\"timeframe\":\"M15\""), "H1"));
    }

    [Theory]
    [InlineData("a\r\nb\rc", "a\nb\nc")]
    public void CodeKeepsPlainLineEnds(string typed, string code) => Assert.Equal(code, ScriptWords.Code(typed));

    [Fact]
    public void AScriptUsedAsAStrategyOnlyTellsAndKeepsTheRest()
    {
        var settings = (JsonObject)JsonNode.Parse("""{"other":1,"symbols":["EURUSD"],"strategies":[{"id":"x"}]}""")!;
        ScriptWords.AddStrategy(settings, ScriptWords.AsStrategy("p", "Mine", "code", new JsonObject(), "XAUUSD", "H1"));
        Assert.Equal(2, J.List(settings, "strategies").Count);
        Assert.True(J.B(J.List(settings, "strategies")[1], "alert"));
        Assert.Equal(new[] { "EURUSD", "XAUUSD" }, J.Words(settings, "symbols"));
        Assert.Equal(1, J.D(settings, "other"));
    }
}
