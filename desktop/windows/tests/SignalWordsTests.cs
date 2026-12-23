using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class SignalWordsTests
{
    private static JsonObject Json(string s) => (JsonObject)JsonNode.Parse(s)!;

    [Fact]
    public void ACallIsSaidInFullWithNothingAdded()
    {
        var s = Json("""{"kind":"call","call":{"symbol":"XAUUSD","side":"buy","entries":[4000.5,4002],"entry_is_range":true,"stop":3990,"targets":[4010,4020],"size_multiple":0.5}}""");
        Assert.Equal("▲ Buy", SignalWords.Kind(s));
        Assert.Equal(new[] { "Buy Gold (XAUUSD) between 4000.5 and 4002.", "Stop 3990.", "Targets 4010 and 4020.", "Use half your usual size." }, SignalWords.Lines(s));
    }

    [Fact]
    public void WhatTheChannelLeftOutIsSaidToBeMissing()
    {
        var s = Json("""{"kind":"call","call":{"symbol":"EURUSD","side":null,"entries":[],"stop":null,"targets":[]},"repeat":true}""");
        Assert.Equal("New trade", SignalWords.Kind(s));
        var lines = SignalWords.Lines(s);
        Assert.Contains("did not say buy or sell", lines[0]);
        Assert.Contains("No stop given.", lines);
        Assert.Contains("No target given.", lines);
        Assert.Contains("last call", lines[^1]);
    }

    [Theory]
    [InlineData("""{"type":"partial_close","fraction":0.333}""", "Close a third of the trade.")]
    [InlineData("""{"type":"close_at","hour":9,"minute":5}""", "Close the trade at 09:05 UK time.")]
    [InlineData("""{"type":"set_targets","targets":[1.1,1.2]}""", "Change the targets to 1.1 and 1.2.")]
    [InlineData("""{"type":"something_new"}""", "Another update from the channel. Read their message below.")]
    public void InstructionsAreSaidPlainly(string action, string words) =>
        Assert.Equal(words, SignalWords.Lines(Json($$"""{"kind":"management","actions":[{{action}}]}""")).Single());

    [Fact]
    public void AnAnswerOfAnotherShapeReadsAsBlank()
    {
        var n = JsonNode.Parse("""{"a":"x","b":true,"c":[1,"2"],"d":null}""");
        Assert.Equal("", J.S(n, "b"));
        Assert.Null(J.N(n, "a"));
        Assert.True(J.B(n, "b"));
        Assert.False(J.B(n, "a"));
        Assert.True(J.B(n, "missing", true));
        Assert.Empty(J.List(n, "a"));
        Assert.Empty(J.List(n, "c"));
        Assert.Equal(0, J.L(n, "d"));
        Assert.Equal("", J.S((JsonNode?)null, "a"));
    }
}
