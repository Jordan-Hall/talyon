using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

public class ScriptsTests
{
    private static readonly List<Bar> Bars = Enumerable.Range(0, 5).Select(i => new Bar(1000 + i * 60, 10 + i, 12 + i, 9 + i, 11 + i, 1)).ToList();
    private static JsonNode N(string json) => JsonNode.Parse(json)!;
    private static ChartScript S(string id, bool on = true, string source = "plot(close)") => new(id, id.ToUpperInvariant(), source, new JsonObject(), on);
    private static string Ids(JsonNode? list) => string.Join(',', ScriptShelf.Read(list).Select(s => s.Id));

    [Fact]
    public void AScriptIsReadAsTheOtherAppsWriteIt()
    {
        var s = ChartScript.Read(N("""{"id":" p1 ","title":"","source":"plot(close)","inputs":{"Length":9}}"""))!;
        Assert.Equal(("p1", "Pine Script", true, true), (s.Id, s.Title, s.Enabled, s.Overlay));
        Assert.Equal(9, (int)s.Inputs["Length"]!);
        Assert.Null(ChartScript.Read(N("""{"id":"p1","source":"  "}""")));
        Assert.Equal("pine-ema-9-21", ChartScript.IdFor("EMA 9/21"));
        Assert.Equal(7, ScriptShelf.HubId("hub-7"));
        Assert.Null(ScriptShelf.HubId("pine-7"));
    }

    [Fact]
    public void TwoDevicesKeepEachOthersScripts()
    {
        var was = ScriptShelf.Write(new[] { S("a"), S("b"), S("c") });
        // There: b gone, d added. Here: a hidden, c gone, e added.
        var merged = ScriptShelf.Merge(ScriptShelf.Write(new[] { S("a"), S("c"), S("d") }), was, ScriptShelf.Write(new[] { S("a", false), S("b"), S("e") }));
        Assert.Equal("a,d,e", Ids(merged));
        Assert.False(ScriptShelf.Read(merged)[0].Enabled);
        Assert.Equal("a,b", Ids(ScriptShelf.Merge(ScriptShelf.Write(new[] { S("a") }), null, ScriptShelf.Write(new[] { S("b") }))));
    }

    [Fact]
    public void OpeningAViewKeepsTheScriptsItTakesOff()
    {
        var saved = new JsonObject { [ScriptShelf.On] = ScriptShelf.Write(new[] { S("a"), S("b") }) };
        ScriptShelf.Open(saved, ScriptShelf.Write(new[] { S("b"), S("c") }));
        Assert.Equal(("b,c", "a"), (Ids(saved[ScriptShelf.On]), Ids(saved[ScriptShelf.Off])));
    }

    [Fact]
    public void WhatAScriptDrawsGoesOnTheCandlesOrInItsOwnPane()
    {
        var on = ScriptRun.Read("p", "x", N("""
            {"title":"EMA","overlay":true,"plots":[{"title":"Fast","color":"#2962FF80","width":2,"style":"line","overlay":true,"points":[[1000,1.5],[1120,2.5],[9999,7]]}],
             "hlines":[{"price":12,"title":"Top","color":"#FF0000"}],"shapes":[{"time":1060,"price":1,"shape":"shape.triangleup","location":"location.belowbar","text":"Buy"}],
             "inputs":[{"name":"Length","kind":"int","default":9,"value":9},{"name":"Side","kind":"string","value":"Up","options":["Up","Down"]}],"repaint_warnings":["looks ahead"]}
            """), Bars);
        var d = Assert.Single(on.Drawn);
        Assert.False(d.OwnPane);
        Assert.Equal((1.5, double.NaN, 2.5), (d.At(0, 0), d.At(0, 1), d.At(0, 2)));
        Assert.Equal((0x802962FFu, 2), (d.Colour(0)!.Value, d.Wide(0)));
        Assert.Equal(12, Assert.Single(d.PriceLevels).Price);
        var m = Assert.Single(d.Marks);
        Assert.Equal((1, 10.0, true, 1, "Buy"), (m.At, m.Price, m.Up!.Value, m.Side, m.Text));
        Assert.Equal("looks ahead", Assert.Single(on.Repaints));
        Assert.Equal("20", on.Inputs[0].Typed("20")!.ToJsonString());
        Assert.Null(on.Inputs[0].Typed("2.5"));

        var below = ScriptRun.Read("p", "x", N("""{"title":"RSI","overlay":false,"plots":[{"style":"histogram","overlay":false,"points":[[1000,50]]}],"hlines":[{"price":70}]}"""), Bars);
        d = Assert.Single(below.Drawn);
        Assert.True(d.OwnPane);
        Assert.Equal((70, "histogram"), (Assert.Single(d.Levels), d.Role(0)));
    }

    [Fact]
    public void AScriptThatCannotRunSaysWhereAndWhy()
    {
        var run = ScriptRun.Read("p", "x", N("""{"error":{"line":3,"message":"unknown function"}}"""), Bars);
        Assert.Equal("Line 3: unknown function", run.Problem);
        Assert.Empty(run.Drawn);
        Assert.NotNull(ScriptRun.Read("p", "x", null, Bars).Problem);
    }

    [Fact]
    public void ScriptsAreKeptBetweenRuns()
    {
        var state = new DesktopState { Scripts = ScriptShelf.Write(new[] { S("a") }), SyncedScriptsOff = ScriptShelf.Write(new[] { S("b") }) };
        var back = DesktopState.FromJson(state.ToJson());
        Assert.Equal(("a", "", "", "b"), (Ids(back.Scripts), Ids(back.ScriptsOff), Ids(back.SyncedScripts), Ids(back.SyncedScriptsOff)));
    }
}
