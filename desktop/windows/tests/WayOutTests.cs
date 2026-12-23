using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class WayOutTests
{
    /// <summary>An engine that, like the real one, closes nothing once it is disarmed.</summary>
    private sealed class Engine
    {
        public int Open = 2, Waiting = 1;
        public bool Armed = true, Paused, Stuck, LoseTheAnswer, CannotRead;
        public readonly List<string> Asked = new();

        public Task<JsonNode?> Ask(HttpMethod method, string path, JsonNode? body)
        {
            Asked.Add(path + (J.S(body, "kind") is { Length: > 0 } k ? $":{k}" : ""));
            switch (path)
            {
                case "/execution": return Now(new JsonObject { ["account"] = new JsonObject { ["paused"] = Paused } });
                case "/execution/pause": Paused = true; return Now(new JsonObject());
                case "/execution/resume": Paused = false; return Now(new JsonObject());
                case "/disarm": Armed = false; return Now(new JsonObject());
                case "/state": return CannotRead ? throw new InvalidOperationException("no") : Now(new JsonObject { ["positions"] = Many(Open), ["orders"] = Many(Waiting) });
            }
            if (J.S(body, "kind") == "cancel_all_pending") Waiting = Armed ? 0 : Waiting;
            else if (Armed && !Stuck) Open = 0;
            if (LoseTheAnswer) throw new HttpRequestException("gone");
            return Now(new JsonObject { ["executed"] = Stuck && J.S(body, "kind") == "close_all" ? new JsonArray(new JsonObject { ["ok"] = false, ["ticket"] = 7, ["error"] = "market closed" }) : new JsonArray() });
        }

        private static JsonArray Many(int n) => new(Enumerable.Range(0, n).Select(i => (JsonNode?)i).ToArray());
        private static Task<JsonNode?> Now(JsonNode n) => Task.FromResult<JsonNode?>(n);
        public Task<(bool Done, string Words)> Run(bool paper = false) => WayOut.RunAsync(Ask, e => e.Message, _ => Task.CompletedTask, paper);
    }

    [Fact]
    public async Task Closes_before_it_disarms_and_leaves_no_pause_behind()
    {
        var e = new Engine();
        var (done, words) = await e.Run();
        Assert.True(done, words);
        Assert.Equal((0, 0, false, false), (e.Open, e.Waiting, e.Armed, e.Paused));
        Assert.True(e.Asked.IndexOf("/orders/batch:close_all") < e.Asked.IndexOf("/disarm"));
    }

    [Fact]
    public async Task A_trade_that_will_not_close_keeps_the_account_armed_and_says_which()
    {
        var e = new Engine { Stuck = true };
        var (done, words) = await e.Run();
        Assert.False(done);
        Assert.True(e.Armed && e.Paused);
        Assert.Contains("2 open trades", words);
        Assert.Contains("#7: market closed", words);
    }

    [Fact]
    public async Task On_paper_new_trades_stay_paused_and_nothing_is_disarmed()
    {
        var e = new Engine();
        var (done, words) = await e.Run(paper: true);
        Assert.True(done, words);
        Assert.Equal((0, 0, true, true), (e.Open, e.Waiting, e.Armed, e.Paused));
        Assert.DoesNotContain("armed", words);
        Assert.Contains("New trades are paused", words);
    }

    [Fact]
    public async Task A_lost_answer_is_settled_by_looking_at_the_account()
    {
        var e = new Engine { LoseTheAnswer = true, Paused = true };
        Assert.True((await e.Run()).Done);
        Assert.True(e.Paused);
        var blind = new Engine { CannotRead = true };
        var (done, words) = await blind.Run();
        Assert.False(done);
        Assert.True(blind.Armed);
        Assert.Contains("not known", words);
    }
}
