using System.Linq;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Windows.Tests;

public class SavedViewsTests
{
    private static JsonObject Obj(string json) => (JsonObject)JsonNode.Parse(json)!;

    [Fact]
    public void SavedOpenedAndDeleted()
    {
        var saved = Obj("""{"chart_scale":"log","drawings":{"XAUUSD":[{"id":"a"}]}}""");
        var view = new ChartView { Ema50 = true, Rsi = true, Style = CandleStyle.Hollow, Log = true };
        var windows = new[] { new ChartWindowState("BTCUSD", "H1", new ScreenRect(-900, 10, 800, 600), true) { View = new ChartView { Bollinger = true } } };
        var id = SavedViews.Save(saved, null, "  Gold morning ", "XAUUSD.r", "M15", view, windows, 5)!;
        Assert.Equal(new SavedView(id, "Gold morning", "XAUUSD", "M15", 1), Assert.Single(SavedViews.List(saved)));
        Assert.Equal(id, SavedViews.Active(saved));
        Assert.Equal(new ChartWindowState("XAUUSD", "M15", null, false) { View = view }, SavedViews.Open(saved, id));
        Assert.Equal(windows[0], Assert.Single(SavedViews.Windows(saved, id)));
        Assert.Equal("a", (string)saved["views"]![0]!["drawings"]![0]!["id"]!);
        SavedViews.Delete(saved, id);
        Assert.Empty(SavedViews.List(saved));
        Assert.Empty(SavedViews.Windows(saved, id));
        Assert.Null(SavedViews.Active(saved));
        Assert.Null(SavedViews.Open(saved, id));
        Assert.Equal("log", (string)saved["chart_scale"]!);
    }

    [Fact]
    public void AnUpdateKeepsWhatOnlyOtherAppsShow()
    {
        var saved = Obj("""{"views":[{"id":"w","name":"Web","symbol":"XAUUSD","timeframe":"M5","overlays":{"vwap":true,"ema20":true,"later":true},"oscPane":"macd","volumeDock":"left","x":1}]}""");
        var view = SavedViews.Open(saved, "w")!.View;
        Assert.True(view is { Vwap: true, Macd: true, Volume: "left", Ema20: true });
        Assert.Equal("w", SavedViews.Save(saved, "w", "Web", "XAUUSD", "H1", view with { Ema20 = false }, null, 5));
        var o = saved["views"]![0]!;
        Assert.True((bool)o["overlays"]!["vwap"]!);
        Assert.True((bool)o["overlays"]!["later"]!);
        Assert.False((bool)o["overlays"]!["ema20"]!);
        Assert.Equal("macd", (string)o["oscPane"]!);
        Assert.Equal("left", (string)o["volumeDock"]!);
        Assert.Equal(1, (int)o["x"]!);
        Assert.Equal("H1", (string)o["timeframe"]!);
        Assert.Null(SavedViews.Save(saved, "gone", "n", "XAUUSD", "H1", new ChartView(), null, 5));
    }

    [Fact]
    public void DamagedViewsAreLeftOutAndTheLimitHolds()
    {
        Assert.Empty(SavedViews.List(Obj("""{"views":[1,{"id":"x"},{"id":2,"name":"n"}]}""")));
        Assert.Empty(SavedViews.List(Obj("""{"views":{}}""")));
        var saved = new JsonObject();
        for (var i = 0; i < SavedViews.Max; i++) Assert.NotNull(SavedViews.Save(saved, null, "n", "XAUUSD", "H1", new ChartView(), null, 5));
        Assert.Null(SavedViews.Save(saved, null, "n", "XAUUSD", "H1", new ChartView(), null, 5));
        Assert.Null(SavedViews.Save(new JsonObject(), null, " ", "XAUUSD", "H1", new ChartView(), null, 5));
    }

    [Fact]
    public void DrawingsComeBackOnceAndMovedOnesStayMoved()
    {
        var saved = Obj("""{"views":[{"id":"w","name":"W","symbol":"XAUUSD","drawings":[{"id":"a","color":"old"},{"id":"b"}]}],"drawings":{"XAUUSD":[{"id":"a","color":"new"}]}}""");
        SavedViews.RestoreDrawings(saved, "w");
        SavedViews.RestoreDrawings(saved, "w");
        Assert.True(JsonNode.DeepEquals(Obj("""{"XAUUSD":[{"id":"a","color":"new"},{"id":"b"}]}"""), saved["drawings"]));
    }

    [Fact]
    public void ViewsMadeSignedOutJoinTheMembers()
    {
        var local = new JsonObject();
        var id = SavedViews.Save(local, null, "Mine", "BTCUSD", "H4", new ChartView(), new[] { new ChartWindowState("XAUUSD", "M1", null, false) }, 5)!;
        var kept = DesktopState.FromJson("{\"localViews\":" + local.ToJsonString() + "}").ToJson();
        Assert.True(JsonNode.DeepEquals(local, DesktopState.FromJson(kept).LocalViews));
        var saved = Obj("""{"views":[{"id":"w","name":"W"}],"activeViewId":"w"}""");
        Assert.Equal(1, SavedViews.Adopt(saved, local));
        Assert.Equal(1, SavedViews.Adopt(saved, local));
        Assert.Equal(new[] { "w", id }, SavedViews.List(saved).Select(v => v.Id));
        Assert.Single(SavedViews.Windows(saved, id));
        Assert.Equal("w", SavedViews.Active(saved));
    }

    [Fact]
    public void PineScriptsRoundTripWithSavedViews()
    {
        var saved = Obj("""{"pine_scripts":[{"id":"p1","title":"RSI 2","source":"plot(close)","enabled":true,"overlay":false}]}""");
        var id = SavedViews.Save(saved, null, "Gold RSI", "XAUUSD", "D1", new ChartView(), null, 10)!;
        saved["pine_scripts"] = new JsonArray();
        Assert.NotNull(SavedViews.Open(saved, id));
        var restored = Assert.IsType<JsonArray>(saved["pine_scripts"]);
        Assert.Single(restored);
        Assert.Equal("RSI 2", (string)restored[0]!["title"]!);
    }
}
