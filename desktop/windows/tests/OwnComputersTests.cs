using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class OwnComputersTests
{
    [Fact]
    public void Install_commands_name_the_hub() => Assert.Equal(
        new[]
        {
            "$hub='https://h.example'; irm \"$hub/pkg/computer/install.ps1\" | iex",
            "curl -fsSL https://h.example/pkg/computer/install.sh | sh -s -- https://h.example",
        },
        OwnComputers.InstallCommands("https://h.example").Select(c => c.Command));

    private static readonly string[] Symbols = { "XAUUSD.R", "BTCUSD" };

    private static Suggestion? Read(string name, string args) => Suggestions.Read(name, (JsonObject)JsonNode.Parse(args)!, Symbols, 1_000_000);

    private static Suggestion? Order(string side, int entry, int stop, int target) =>
        Read("propose_order", $$"""{"symbol":"XAUUSD","side":"{{side}}","entry":{{entry}},"stop":{{stop}},"target":{{target}}}""");

    [Fact]
    public void An_order_needs_its_stop_and_target_on_the_right_sides_and_only_draws()
    {
        var buy = Assert.IsType<Suggestion.Order>(Order("buy", 10, 9, 12));
        Assert.Equal(("XAUUSD.R", true), (buy.Symbol, buy.Buy));
        Assert.Equal(new double[] { 10, 9, 12 }, Suggestions.Levels(buy, 5).Select(d => d.Price1));
        Assert.False(Assert.IsType<Suggestion.Order>(Order("sell", 10, 11, 8)).Buy);
        Assert.Null(Order("buy", 10, 11, 12));
        Assert.Null(Order("hold", 10, 9, 12));
        Assert.Null(Read("propose_order", """{"symbol":"XAUUSD","side":"buy","entry":10,"stop":9}"""));
    }

    [Theory]
    [InlineData("propose_study", """{"study":"magic"}""")]
    [InlineData("propose_chart", """{"symbol":"NVDA","timeframe":"H1"}""")]
    [InlineData("propose_chart", """{"symbol":"BTCUSD","timeframe":"H3"}""")]
    [InlineData("propose_drawing", """{"symbol":"BTCUSD","kind":"trend","price":1,"price2":2,"time":5,"time2":5}""")]
    [InlineData("propose_drawing", """{"symbol":"BTCUSD","kind":"level","price":"5"}""")]
    [InlineData("propose_alert", """{"symbol":"BTCUSD","price":-1}""")]
    [InlineData("close_trade", """{"symbol":"BTCUSD","ticket":1}""")]
    public void What_this_app_cannot_do_is_not_offered(string name, string args) => Assert.Null(Read(name, args));

    [Fact]
    public void The_words_come_from_the_checked_fields()
    {
        string Price(string s, double v) => v.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture);
        Assert.Equal("Draw a level on BTCUSD at 5.00: High",
            Suggestions.Words(Read("propose_drawing", """{"symbol":"BTCUSD","kind":"level","price":5,"label":"Hi\ngh"}""")!, Price));
        Assert.Equal(new Suggestion.Study("rsi", "RSI 14"), Read("propose_study", """{"study":"RSI"}"""));
    }

    [Fact]
    public void A_computer_says_what_to_do_when_it_cannot_answer()
    {
        var c = new OwnComputer(1, "Study PC", true, new[] { new ComputerTool("claude", "Claude Code", "signed_out", Array.Empty<string>()) });
        Assert.Null(c.Ready);
        Assert.Equal("Connected. Sign in to Claude Code on it.", c.Words);
        Assert.StartsWith("Not connected.", (c with { Online = false }).Words);
        var multi = new OwnComputer(2, "Desk PC", true, new[]
        {
            new ComputerTool("claude", "Claude Code", "ready", new[] { "sonnet" }),
            new ComputerTool("codex", "OpenAI Codex", "ready", new[] { "gpt-5.3-codex" }),
        });
        Assert.Equal(2, multi.ReadyTools.Count);
        Assert.Equal("Ready with Claude Code, OpenAI Codex.", multi.Words);
    }

    [Fact]
    public async Task Calls_carry_what_the_computer_expects_and_answers_are_read()
    {
        string? sent = null;
        var api = new OwnComputers((m, path, body) =>
        {
            sent = $"{m} {path} {body}";
            return Task.FromResult("""{"seq":3,"running":true,"live":"Hi","live_len":2,"events":[{"seq":3,"kind":"proposal","id":"p","name":"propose_alert","args":{"price":1}}]}""");
        });
        var e = await api.EventsAsync(5, "t", 2, 0, true, 10);
        Assert.Equal("""POST /v1/me/computers/5/ask {"op":"events","args":{"thread":"t","after_seq":2,"live_len":0,"running":true,"wait":10}}""", sent);
        Assert.Equal((3, "Hi", "p"), ((int)e.Seq, e.Live, e.Events[0].Id));
        var broken = new OwnComputers((_, _, _) => Task.FromResult("[]"));
        await Assert.ThrowsAsync<HubError>(() => broken.ThreadsAsync(1));
    }

    [Fact]
    public void The_chart_is_sent_as_data()
    {
        var c = Suggestions.Context("BTCUSD", "H1", true, new[] { new Bar(1764547200, 1, 2, 0.5, 1.5) }, new ChartView { Rsi = true });
        Assert.Equal("[1764547200,1,2,0.5,1.5]", c["candles"]![0]!.ToJsonString());
        Assert.Equal("""["rsi"]""", c["indicators_showing"]!.ToJsonString());
        Assert.Contains("not current prices", (string)c["note"]!);
    }
}
