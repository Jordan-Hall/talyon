using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Windows.Tests;

public class ChartSyncTests
{
    private static JsonObject Obj(string json) => (JsonObject)JsonNode.Parse(json)!;
    private static Drawing Line(string id, double price = 1) => new(DrawingKind.Horizontal, 10, price, 10, price) { Id = id };

    [Fact]
    public void ReadsWhatTheOtherAppsSaved()
    {
        var view = ChartSync.ReadView(Obj("""{"indicators":"ema:21,ema:50,bb:20","sub_charts":"volume:14,rsi:9","chart_style":"hollow","line_chart":false,"chart_scale":"log","chart_compare":"BTCUSD"}"""), new ChartView { Ema20 = true });
        Assert.Equal(new ChartView { Ema50 = true, Bollinger = true, Rsi = true, Style = CandleStyle.Hollow, Log = true, Compare = "BTCUSD", Settings = """{"rsi":{"period":9}}""" }, view);
    }

    [Fact]
    public void ReadsLengthsPlacesAndSwitchesAsEveryAppSavesThem()
    {
        var saved = Obj("""{"indicators":"ema:34,vwap:1","sub_charts":"macd:14,atr:21","chart_study_settings":{"ema20":{"period":34},"later":{"x":1}},"volume_placement":"BOTTOM","chart_volume_box":{"x":0.1,"y":0.2,"w":0.5,"h":0.3},"chart_study_boxes":{"macd":{"x":0,"y":0,"w":1,"h":0.2},"bad":{"x":2,"y":0,"w":1,"h":1}},"chart_trade_bar":"bottom","chart_hidden":["rsi","ema20","script:7"],"chart_show":{"grid":false,"later":false},"chart_levels":false}""");
        var view = ChartSync.ReadView(saved, new ChartView());
        Assert.True(view is { Ema20: true, Vwap: true, Macd: true, Rsi: false, Levels: false, Volume: "bottom", TradeBar: "bottom" });
        Assert.Equal("EMA 34", StudySettings.NameOf(view.StudySet, "ema20"));
        Assert.Equal(21, StudySettings.Period(view.StudySet, "atr"));
        Assert.True(view.Has("atr"));
        Assert.Equal(new ChartBox(0.1, 0.2, 0.5, 0.3), view.VolumeBox);
        Assert.Equal(new[] { "macd" }, view.StudyBoxes.Keys);
        Assert.Equal(new[] { "ema20", "rsi", "script:7" }, view.HiddenKeys);
        Assert.False(view.Shows("grid"));
        Assert.True(view.Shows("trades"));
        Assert.False(view.Drawn().Ema20);

        // Changed here: one length, one box taken off, one kind back on. Everything another app keeps stays.
        var now = view.WithSettings(StudySettings.Set(view.StudySet, "ema20", "period", 55)).Place("macd", null).Show("grid", true).Hide("rsi", false) with { VolumeBox = null };
        ChartSync.WriteView(saved, view, now);
        Assert.Equal("vwap:1,ema:55", (string)saved["indicators"]!);
        Assert.Equal("""{"ema20":{"period":55},"later":{"x":1}}""", Sorted(saved["chart_study_settings"]!, "atr"));
        Assert.True(saved.ContainsKey("chart_volume_box") && saved["chart_volume_box"] is null);
        Assert.False(((JsonObject)saved["chart_study_boxes"]!).ContainsKey("macd"));
        Assert.Equal("""["ema20","script:7"]""", saved["chart_hidden"]!.ToJsonString());
        Assert.Equal("""{"grid":true,"later":false}""", saved["chart_show"]!.ToJsonString());
        Assert.Equal(now, ChartSync.ReadView(saved, new ChartView()));
    }

    private static string Sorted(JsonNode o, string without) =>
        new JsonObject(((JsonObject)o).Where(p => p.Key != without).OrderBy(p => p.Key).Select(p => KeyValuePair.Create(p.Key, p.Value?.DeepClone()))).ToJsonString();

    [Fact]
    public void AChangedPaneLengthReachesThePhone()
    {
        var saved = Obj("""{"sub_charts":"rsi:14,macd:14"}""");
        var was = ChartSync.ReadView(saved, new ChartView());
        ChartSync.WriteView(saved, was, was.WithSettings(StudySettings.Set(was.StudySet, "rsi", "period", 9)));
        Assert.Equal("rsi:9,macd:14", (string)saved["sub_charts"]!);
    }

    [Fact]
    public void WhatWasNeverSavedStaysAsItIsHere()
    {
        var mine = new ChartView { Ema20 = true, Style = CandleStyle.HeikinAshi, Compare = "EURUSD" };
        Assert.Equal(mine, ChartSync.ReadView(new JsonObject(), mine));
    }

    [Fact]
    public void WritesOnlyWhatChangedHere()
    {
        var saved = Obj("""{"indicators":"ema:20,vwap:1","sub_charts":"macd:14","chart_scale":"percent","views":[1]}""");
        ChartSync.WriteView(saved, new ChartView { Ema20 = true }, new ChartView { Bollinger = true, Rsi = true, Style = CandleStyle.Line });
        Assert.True(JsonNode.DeepEquals(Obj("""{"indicators":"vwap:1,bb:20","sub_charts":"rsi:14,macd:14","chart_scale":"percent","views":[1],"chart_style":"line","line_chart":true}"""), saved), saved.ToJsonString());
    }

    [Fact]
    public void DrawingsAddedMovedAndDeletedOnEitherSide()
    {
        var saved = Obj("""{"drawings":{"BTCUSD":[],"XAUUSD":[{"id":"a","tool":"hline","points":[{"time":10,"price":1}],"color":"#123456","width":3},{"id":"gone","tool":"hline","points":[{"time":10,"price":1}]},{"id":"ray","tool":"ray","points":[]},{"id":"web","tool":"hline","points":[{"time":10.5,"price":7}]}]}}""");
        var words = new JsonObject { ["drawings"] = new JsonObject { ["EURUSD"] = JsonNode.Parse("""[{"id":"t","tool":"text","points":[{"time":10,"price":1}],"color":"#e0b25c","text":"From the phone","locked":true}]""") } };
        var said = Assert.Single(ChartSync.MergeDrawings(words, "EURUSD", null, Array.Empty<Drawing>()));
        Assert.Equal((DrawingKind.Text, "From the phone"), (said.Kind, said.Words));
        var put = Assert.Single(ChartSync.MergeDrawings(words, "EURUSD", new[] { said }, new[] { said with { Words = "From this PC" } }));
        Assert.Equal("From this PC", put.Words);
        var kept = words["drawings"]!["EURUSD"]![0]!;
        Assert.Equal(("From this PC", true, 1), ((string)kept["text"]!, (bool)kept["locked"]!, kept["points"]!.AsArray().Count));

        var shown = ChartSync.MergeDrawings(saved, "XAUUSD", new[] { Line("a"), Line("gone"), Line("goneThere") }, new[] { Line("a", 2), Line("goneThere"), Line("new") });
        Assert.Equal(new List<Drawing> { Line("a", 2) with { Colour = "#123456", Width = 3 }, Line("web", 7), Line("new") }, shown);
        var list = (JsonArray)saved["drawings"]!["XAUUSD"]!;
        Assert.Equal(new[] { "a", "ray", "web", "new" }, list.Select(n => (string)n!["id"]!));
        Assert.Equal(3, (int)list[0]!["width"]!);
        Assert.Equal(2, (double)list[0]!["points"]![0]!["price"]!);
    }

    [Fact]
    public void FirstSyncJoinsBothSides()
    {
        var saved = Obj("""{"drawings":{"XAUUSD":[{"id":"web","tool":"hline","points":[{"time":10,"price":1}]}]}}""");
        Assert.Equal(new List<Drawing> { Line("web"), Line("pc") }, ChartSync.MergeDrawings(saved, "XAUUSD", null, new[] { Line("pc") }));
    }

    [Fact]
    public void ReadsWhatTradesForTheMember()
    {
        var armed = Assert.Single(HubClient.ReadArmed("""{"leases":[{"login":10000001,"server":"demo-server","device_name":"Pixel 7","mine":false,"disarming":false,"taken_ms":1}],"now_ms":2}"""));
        Assert.Equal(new ArmedAccount(10000001, "demo-server", "Pixel 7", false), armed);
        Assert.StartsWith("Armed on Pixel 7.", armed.Words);
        Assert.StartsWith("Waiting for another device", new ArmedAccount(1, "s", "", true).Words);
        Assert.Throws<HubError>(() => HubClient.ReadArmed("{}"));
    }

    [Fact]
    public void TheLastSyncIsRememberedBetweenRuns()
    {
        var state = new DesktopState { SyncedUser = 7, SyncedView = new ChartView { Rsi = true } };
        state.Drawings["XAUUSD"] = new List<Drawing> { Line("a") };
        state.SyncedDrawings["XAUUSD"] = new List<Drawing> { Line("a"), Line("b") };
        var read = DesktopState.FromJson(state.ToJson());
        Assert.Equal(7, read.SyncedUser);
        Assert.Equal(state.SyncedView, read.SyncedView);
        Assert.Equal(state.Drawings["XAUUSD"], read.Drawings["XAUUSD"]);
        Assert.Equal(state.SyncedDrawings["XAUUSD"], read.SyncedDrawings["XAUUSD"]);
    }
}
