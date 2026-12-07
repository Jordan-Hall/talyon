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
        Assert.Equal(new ChartView { Ema50 = true, Bollinger = true, Rsi = true, Style = CandleStyle.Hollow, Log = true, Compare = "BTCUSD" }, view);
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
        var shown = ChartSync.MergeDrawings(saved, "XAUUSD", new[] { Line("a"), Line("gone"), Line("goneThere") }, new[] { Line("a", 2), Line("goneThere"), Line("new") });
        Assert.Equal(new List<Drawing> { Line("a", 2), Line("web", 7), Line("new") }, shown);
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
