using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>A paper account behind the engine. The hub here is a fake one: nothing leaves this PC.</summary>
public class PaperDeskTests
{
    private const string Account = """
        {"id":7,"name":"Practice","currency":"GBP","starting_balance":10000,"balance":10000,"equity":10000,"leverage":100,"status":"active","trades_since_ms":0,
         "positions":[{"id":3,"symbol":"XAUUSD","side":"buy","volume":0.2,"entry_price":2600,"sl":2590,"tp":0,"opened_ms":1000000,"comment":"kc abc"}],
         "orders":[{"id":4,"symbol":"XAUUSD","kind":"buy_limit","volume":0.1,"price":2500,"sl":0,"tp":0,"created_ms":1000000,"comment":""}],
         "markets":[{"symbol":"XAUUSD","digits":2,"contract_size":100,"per_unit":80}],
         "recent_trades":[]}
        """;

    private readonly List<(HttpMethod Method, string Path, JsonObject? Body)> _calls = new();
    private JsonObject _account = (JsonObject)JsonNode.Parse(Account)!;
    private Func<HttpMethod, string, string>? _answer;
    private long _now = 5_000_000;

    private string List() => new JsonObject
    {
        ["accounts"] = new JsonArray(_account.DeepClone()),
        ["symbols"] = new JsonArray(new JsonObject { ["symbol"] = "XAUUSD", ["bid"] = 2610, ["ask"] = 2611 }),
    }.ToJsonString();

    private PaperDesk Desk() => new(7, new PaperApi((method, path, body) =>
    {
        _calls.Add((method, path, body is null ? null : JsonNode.Parse(body) as JsonObject));
        return Task.FromResult(_answer is null ? List() : _answer(method, path));
    }), (_, _, _, _) => Task.FromResult(new List<Bar>()), () => _now, _ => Task.CompletedTask);

    private static async Task<JsonObject> Ask(PaperDesk desk, string json) => (JsonObject)JsonNode.Parse(await desk.AnswerAsync(json))!;

    private static string Send(string command, string id = "desktop:0123456789") => $$"""{"ask":"send","mutation_id":"{{id}}","command":{{command}}}""";

    [Fact]
    public void Rules_are_kept_as_rules_not_as_they_are_shown()
    {
        var (rules, pending) = PaperApi.Book(JsonNode.Parse("""
            {"rules":[{"rule":{"id":"r1","when":{"event":"entry"}},"text":"Every trade carries a stop","free_until_ms":5,"links":[],"progress":null}],
             "pending":[{"id":"r1","requested_ms":1,"effective_ms":2,"to":null,"text":null,"links":null}],"now_ms":9}
            """))!.Value;
        Assert.Equal("""[{"id":"r1","when":{"event":"entry"}}]""", rules.ToJsonString());
        Assert.Equal("""[{"id":"r1","to":null,"requested_ms":1,"effective_ms":2}]""", pending.ToJsonString());
        Assert.Null(PaperApi.Book(JsonNode.Parse("""{"error":"not_ready"}""")));
    }

    [Fact]
    public async Task The_account_moves_with_live_prices_and_is_named_paper()
    {
        var desk = Desk();
        var s = (JsonObject)(await Ask(desk, """{"ask":"snapshot"}"""))["ok"]!;
        Assert.Equal("Paper", (string)s["server"]!);
        Assert.Equal(7, (long)s["login"]!);
        Assert.Equal(160, (double)s["positions"]![0]!["profit"]!, 6); // (2610 − 2600) × 80 × 0.2
        Assert.Equal(10160, (double)s["equity"]!, 6);
        Assert.Equal(PaperDesk.OrderBase + 4, (long)s["orders"]![0]!["ticket"]!);
        Assert.Equal(0.8, (double)s["specs"]!["XAUUSD"]!["tick_value"]!, 9);
        desk.Price(new Quote("XAUUSD", 2620, 2621, 1));
        desk.Price(new Quote("DOGE", 1, 2, 1)); // the hub does not fill it, so it is not a price here
        s = (JsonObject)(await Ask(desk, """{"ask":"snapshot"}"""))["ok"]!;
        Assert.Equal(320, (double)s["positions"]![0]!["profit"]!, 6);
        Assert.Single((JsonObject)s["quotes"]!);
        Assert.Single(_calls); // read once, not at every look
    }

    [Fact]
    public async Task An_order_has_only_the_levels_given_and_a_lost_answer_is_asked_again_with_the_same_number()
    {
        var desk = Desk();
        await Ask(desk, """{"ask":"snapshot"}""");
        var tries = 0;
        _answer = (m, _) =>
        {
            if (m != HttpMethod.Post) return List();
            if (++tries < 3) throw new HubError(0, "could not reach the server");
            ((JsonArray)_account["positions"]!).Add(JsonNode.Parse("""{"id":9,"symbol":"XAUUSD","side":"sell","volume":0.1,"entry_price":2610,"sl":0,"tp":0,"opened_ms":5000000,"comment":"kc 77"}"""));
            return List();
        };
        var r = await Ask(desk, Send("""{"type":"market","symbol":"XAUUSD","side":"sell","volume":0.1,"sl":0,"tp":0,"comment":"kc 77"}"""));
        Assert.Equal(9, (long)r["ok"]!["position"]!);
        var sent = _calls.Where(c => c.Method == HttpMethod.Post).ToList();
        Assert.Equal(3, sent.Count);
        Assert.All(sent, c => Assert.Equal("desktop:0123456789", (string)c.Body!["client_mutation_id"]!));
        Assert.False(sent[0].Body!.ContainsKey("sl"));
        Assert.False(sent[0].Body!.ContainsKey("tp"));
        Assert.Equal("/v1/paper/accounts/7/orders", sent[0].Path);
    }

    [Fact]
    public async Task No_answer_is_unknown_and_a_refusal_is_a_refusal()
    {
        var desk = Desk();
        await Ask(desk, """{"ask":"snapshot"}""");
        const string close = """{"type":"close_position","ticket":3,"volume":0.05}""";
        _answer = (_, _) => throw new HubError(502, "the server had a problem");
        Assert.True(((await Ask(desk, Send(close))).ContainsKey("unknown")));
        Assert.Equal(1, _calls.Count(c => c.Path.EndsWith("/close"))); // a close is never repeated by itself
        Assert.Equal(25, (double)_calls.Last().Body!["close_pct"]!, 6);
        // In doubt, so an old copy will not do.
        Assert.True((await Ask(desk, """{"ask":"snapshot"}""")).ContainsKey("unavailable"));
        _answer = (_, _) => throw new HubError(401, "the session changed");
        Assert.True((await Ask(desk, Send(close))).ContainsKey("unknown"));
        _answer = (_, _) => throw new HubError(400, "not enough free margin");
        Assert.Equal("Not enough free margin", (string)(await Ask(desk, Send(close)))["rejected"]!);
        Assert.True((await Ask(desk, Send("""{"type":"pending","kind":"buy_stop_limit","symbol":"XAUUSD","volume":0.1,"price":1}"""))).ContainsKey("rejected"));
    }

    [Fact]
    public async Task Only_a_whole_history_can_prove_an_order_was_not_placed()
    {
        var desk = Desk();
        var deals = (JsonArray)(await Ask(desk, """{"ask":"deals","from":900,"to":6000}"""))["ok"]!;
        Assert.Equal("kc abc", (string)deals[0]![0]!["comment"]!);
        Assert.Equal(5_000_000, (long)deals[1]!);
        ((JsonArray)_account["recent_trades"]!).Add(JsonNode.Parse("""{"id":2,"symbol":"XAUUSD","side":"buy","volume":0.1,"entry_price":2600,"exit_price":2610,"pnl":80,"reason":"Closed by you","opened_ms":4000000,"closed_ms":4500000}"""));
        _now += 60_000;
        deals = (JsonArray)(await Ask(desk, """{"ask":"deals","from":900,"to":6000}"""))["ok"]!;
        Assert.NotNull(deals[1]); // opened before the send, which is an hour after "from"
        ((JsonArray)_account["recent_trades"]!).Add(JsonNode.Parse("""{"id":3,"symbol":"XAUUSD","side":"buy","volume":0.1,"entry_price":2600,"exit_price":2610,"pnl":80,"reason":"Closed by you","opened_ms":4600000,"closed_ms":4700000}"""));
        _now += 60_000;
        deals = (JsonArray)(await Ask(desk, """{"ask":"deals","from":900,"to":6000}"""))["ok"]!;
        Assert.Equal(5, ((JsonArray)deals[0]!).Count);
        Assert.Null(deals[1]);
    }

    [Fact]
    public async Task A_deleted_account_and_a_signed_out_member_are_said_plainly()
    {
        var desk = Desk();
        _account["id"] = 8;
        Assert.Equal("This paper account no longer exists", (string)(await Ask(desk, """{"ask":"snapshot"}"""))["unavailable"]!);
        _answer = (_, _) => throw HubError.SignedOut("x");
        Assert.Equal("Sign in to use this paper account", (string)(await Ask(desk, """{"ask":"snapshot"}"""))["unavailable"]!);
    }

    [Theory]
    [InlineData("/settings", true)]
    [InlineData("/propguard", true)]
    [InlineData("/standings/hold", true)]
    [InlineData("/rulebook/rules/r1", true)]
    [InlineData("/rulebook/pending/r1", true)]
    [InlineData("/strategies/s1/split", true)]
    [InlineData("/trade-groups/split", false)]
    [InlineData("/rulebook/read", false)]
    [InlineData("/strategies/test", false)]
    [InlineData("/arm", false)]
    public void The_Guardians_limits_reach_the_other_devices(string path, bool shared) => Assert.Equal(shared, PaperApi.SharedBy(path));

    [Fact]
    public void A_new_paper_account_has_no_limits_unless_they_are_set()
    {
        var a = new NewPaper("Practice", "GBP", 10_000);
        Assert.Null(a.Problem);
        Assert.Equal(0, (double)a.Body()["daily_dd_limit_pct"]!);
        Assert.NotNull((a with { Name = " " }).Problem);
        Assert.NotNull((a with { Balance = 5 }).Problem);
        Assert.NotNull((a with { Currency = "JPY" }).Problem);
    }

    [Fact]
    public void A_paper_account_is_never_real_money_and_never_shares_a_folder()
    {
        var paper = TradingAccount.ForPaper(PaperAccount.Read(JsonNode.Parse(Account))!);
        Assert.Equal("Paper", paper.Kind);
        Assert.False(paper.RealMoney);
        var mt5 = new TradingAccount("a", "Live", 7, "Paper", "", "");
        Assert.NotEqual(mt5.StorageKey, paper.StorageKey);
        var book = new AccountBook { ActiveId = paper.Id };
        book.Accounts.Add(paper);
        Assert.Equal(paper, AccountBook.FromJson(book.ToJson()).Active);
        var config = (JsonObject)JsonNode.Parse(ConnectionConfig.PaperHost(paper, "C:/x", "desktop-1", "t", new[] { "XAUUSD" }, 3,
            (JsonObject)JsonNode.Parse("""{"risk_pct":1,"rulebook_pending":[{"id":"r"}],"transport":{"kind":"mt5_native"}}""")!, new JsonArray(new JsonObject { ["id"] = "r" })))!;
        Assert.True((bool)config["require_fresh_arm"]!);
        Assert.Equal("""{"risk_pct":1}""", config["hosted"]!["settings"]!.ToJsonString());
        Assert.Single((JsonArray)config["hosted"]!["rulebook"]!["pending"]!);
        Assert.False(((JsonObject)JsonNode.Parse(ConnectionConfig.PaperHost(paper, "C:/x", "d", "t", Array.Empty<string>(), 0, new(), new()))!["hosted"]!).ContainsKey("rulebook"));
        Assert.Throws<ArgumentException>(() => ConnectionConfig.PaperHost(mt5, "C:/x", "d", "t", Array.Empty<string>(), 0, new(), new()));
    }
}
