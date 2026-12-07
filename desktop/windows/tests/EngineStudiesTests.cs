using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class EngineStudiesTests
{
    private static JsonObject Obj(string json) => (JsonObject)JsonNode.Parse(json)!;
    private static bool Same(string json, JsonObject o) => JsonNode.DeepEquals(Obj(json), o);

    private static DrawnStudy Pane(string key, params double[] values) => new() { Key = key, Name = key, OwnPane = true, Lines = new[] { values }, Roles = new[] { "main" } };

    [Fact]
    public void Reads_what_the_engine_answers()
    {
        var s = Assert.Single(EngineStudies.Read("""{"studies":[{"key":"k","name":"K","pane":"sub","volume":true,"lines":[{"name":"a","values":[null,5,7]}],"boxes":[{"name":"London","start_time":1,"end_time":2,"high":4,"low":3}],"flags":[true,false,null],"roles":["main"],"levels":[6,9],"range":[0,100]}]}"""));
        Assert.True(s.OwnPane && s.Volume);
        Assert.Equal(new[] { double.NaN, 5, 7 }, s.Lines[0]);
        Assert.Equal(new StudyBox("London", 1, 2, 4, 3), Assert.Single(s.Boxes));
        Assert.Equal(new bool?[] { true, false, null }, s.Flags);
        Assert.Equal((0.0, 100.0), s.Scale(0, 2));
        Assert.Null(s.Scale(0, 0));
        Assert.Empty(EngineStudies.Read("not json"));
        Assert.Empty(EngineStudies.Read("""{"error":"no"}"""));
        Assert.Empty(EngineStudies.ReadCatalogue(""));
    }

    [Fact]
    public void Panes_leave_the_candles_room_and_values_can_be_read()
    {
        Assert.Equal((0, 0.0), EngineStudies.Panes(0, 600));
        Assert.Equal((0, 0.0), EngineStudies.Panes(3, 100));
        foreach (var h in new[] { 400.0, 600, 900 })
        {
            var (count, each) = EngineStudies.Panes(12, h);
            Assert.True(h - count * each >= 160 && count is > 0 and <= 12);
        }
        Assert.Equal(new[] { "54,000", "43.2", "0.50", "0.00123" }, new[] { 54000.4, 43.21, 0.5, 0.00123 }.Select(EngineStudies.Value));
    }

    [Fact]
    public void The_shared_chart_keeps_what_this_app_does_not_show()
    {
        var saved = Obj("""{"rust_studies":["tpo","mfi"],"sub_charts":"rsi:14,stoch:14,volume:14"}""");
        var was = ChartSync.ReadView(saved, new ChartView());
        Assert.Equal(new[] { "mfi", "stoch" }, was.StudyKeys);
        ChartSync.WriteView(saved, was, was.WithStudies(new[] { "adx", "hma" }));
        Assert.True(Same("""{"rust_studies":["tpo","hma"],"sub_charts":"rsi:14,volume:14,adx:14"}""", saved), saved.ToJsonString());
        ChartSync.WriteView(saved, new ChartView(), new ChartView());
        Assert.True(Same("""{"rust_studies":["tpo","hma"],"sub_charts":"rsi:14,volume:14,adx:14"}""", saved));
    }

    [Fact]
    public void Saved_views_carry_the_studies()
    {
        var saved = new JsonObject();
        var view = new ChartView { Rsi = true }.WithStudies(new[] { "supertrend", "atr", "mfi" });
        var id = SavedViews.Save(saved, null, "n", "XAUUSD", "H1", view, null, 5)!;
        Assert.Equal(view, SavedViews.Open(saved, id)!.View);
        Assert.True((bool)saved["views"]![0]!["overlays"]!["supertrend"]!);
        Assert.Equal("""["atr","mfi"]""", saved["views"]![0]!["studies"]!.ToJsonString());

        var atr = new ChartView().With("atr", true);
        SavedViews.Save(saved, id, "n", "XAUUSD", "H1", atr, null, 6);
        Assert.Equal("atr", (string)saved["views"]![0]!["oscPane"]!);
        Assert.Equal(atr, SavedViews.Open(saved, id)!.View);
    }

    [Fact]
    public void A_window_comes_back_with_its_studies()
    {
        var state = new DesktopState { Main = new ChartWindowState("BTCUSD", "H1", null, false) { View = new ChartView().WithStudies(new[] { "mfi", "hma", "mfi", "a b" }) } };
        Assert.Equal(new[] { "hma", "mfi" }, DesktopState.FromJson(state.ToJson()).Main!.View.StudyKeys);
    }

    [Fact]
    public void Panes_that_do_not_fit_are_counted_and_an_empty_one_says_why()
    {
        var bars = Enumerable.Range(0, 60).Select(i => new Bar(1_750_000_000 + i * 3600, 100, 102, 98, 101)).ToList();
        var values = Enumerable.Range(0, 60).Select(i => (double)i).ToArray();
        ChartScene Build(double height, params DrawnStudy[] studies)
        {
            var viewport = new ChartViewport();
            viewport.Reset(bars.Count, 740);
            return ChartScene.Build(new ChartSceneInput
            {
                Bars = bars, Viewport = viewport, Digits = 2, TimeframeSeconds = 3600, LastPrice = 101, TimeZone = TimeZoneInfo.Utc, Width = 800, Height = height, FontSize = 12,
                Colours = ChartColours.For(dark: true, ChartPalette.Standard), Measure = t => t.Length * 6.0, NowUnix = bars[^1].Time, Studies = studies,
            });
        }
        Assert.DoesNotContain(Build(700, Pane("one", values)).Texts, t => t.Text.Contains("taller"));
        var many = Enumerable.Range(0, 12).Select(i => Pane("p" + i, values)).ToArray();
        Assert.Single(Build(420, many).Texts, t => t.Text.Contains("a taller window shows"));
        var none = values.Select(_ => double.NaN).ToArray();
        Assert.Contains(Build(700, Pane("one", none)).Texts, t => t.Text == "one: needs more candles");
        Assert.True(Build(700, Pane("one", values)).PlotHeight < Build(700).PlotHeight);
    }
}
