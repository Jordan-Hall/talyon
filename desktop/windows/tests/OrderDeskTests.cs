using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class OrderDraftTests
{
    private static readonly Quote Q = new("XAUUSD", 4000.0, 4000.5, 1);
    private static readonly EngineSpec Gold = new("XAUUSD+", 2, 0.01, 0.01, 1, 0.01, 0.01, 50);

    [Fact]
    public void A_new_order_has_no_stop_and_no_target()
    {
        var d = OrderDraft.New("XAUUSD+", true, null, Q, 0.1, 2);
        Assert.Equal((OrderDraft.Market, 0.0, 0.0), (d.Kind, d.Sl, d.Tp));
        Assert.Null(d.Problem(Q, Gold));
        Assert.Equal("/one-click", d.Endpoint);
        Assert.Equal("/mutate", (d with { Sl = 3990 }).Endpoint);
    }

    [Theory]
    [InlineData(true, 3990, "limit")]
    [InlineData(true, 4010, "stop")]
    [InlineData(false, 4010, "limit")]
    [InlineData(false, 3990, "stop")]
    public void Where_it_is_dropped_says_what_it_is(bool buy, double price, string kind)
    {
        var d = OrderDraft.New("XAUUSD+", buy, price, Q, 0.1, 2);
        Assert.Equal(kind, d.Kind);
        Assert.Equal($"{(buy ? "buy" : "sell")}_{kind}", (string?)d.Command()["kind"]);
    }

    [Fact]
    public void Only_the_traders_own_rule_asks_for_a_stop()
    {
        var d = OrderDraft.New("XAUUSD+", true, null, Q, 0.1, 2);
        Assert.Contains("Your rule: Every trade must carry a stop", d.Problem(Q, Gold, "Every trade must carry a stop"));
        Assert.Null((d with { Sl = 3990 }).Problem(Q, Gold, "Every trade must carry a stop"));
    }

    [Fact]
    public void Levels_on_the_wrong_side_and_sizes_off_the_step_are_said_in_words()
    {
        var d = OrderDraft.New("XAUUSD+", true, null, Q, 0.1, 2);
        Assert.Equal("The stop must be below the entry.", (d with { Sl = 4100 }).Problem(Q, Gold));
        Assert.Equal("The target must be above the entry.", (d with { Tp = 3900 }).Problem(Q, Gold));
        string? Size(string typed) => (d with { Lots = OrderDraft.Typed(typed) ?? double.NaN }).Problem(Q, Gold);
        Assert.Equal("The size must go up in steps of 0.01 lots.", Size("0.015"));
        Assert.Equal("The most you can enter is 50 lots.", Size("59990.29"));
        Assert.Equal("The most you can enter is 50 lots.", Size("500"));
        Assert.Equal("The least you can enter is 0.01 lots.", Size("0.001"));
        Assert.Equal("Enter a size in lots.", Size(""));
        foreach (var fine in new[] { "0,1", "0.10", "0.07", "0.29", "50" }) Assert.Null(Size(fine));
        Assert.Equal("That risk works out at 100 lots. The most you can enter is 50 lots.", OrderDraft.Sized("cash", 100_000, 10_000, 4000.5, 3990.5, Gold).Error);
        // A size kept from another market starts again at the smallest: it never lands on the largest.
        Assert.Equal((0.01, 0.01, 0.11, 50.0), (OrderDraft.Stepped(59990.29, -1, Gold), OrderDraft.Stepped(0.015, 1, Gold), OrderDraft.Stepped(0.1, 1, Gold), OrderDraft.Stepped(50, 1, Gold)));
        Assert.Contains("passed your entry", (OrderDraft.New("X", true, 3990, Q, 0.1, 2)).Problem(new Quote("X", 3980, 3980.5, 1), Gold));
        Assert.Equal("Enter the stop, or remove it.", (d with { Sl = double.NaN }).Problem(Q, Gold));
    }

    [Fact]
    public void Moving_the_entry_takes_the_stop_and_target_along()
    {
        var d = OrderDraft.New("X", true, 3990, Q, 0.1, 2) with { Sl = 3980, Tp = 4020 };
        var moved = d.MoveLine("entry", 4010, 2, Q);
        Assert.Equal(("stop", 4010.0, 4000.0, 4040.0), (moved.Kind, moved.Entry, moved.Sl, moved.Tp));
        Assert.Equal(0, OrderDraft.New("X", true, 3990, Q, 0.1, 2).MoveLine("entry", 4010, 2, Q).Sl);
    }

    [Fact]
    public void Money_at_a_level_and_size_from_risk()
    {
        var d = OrderDraft.New("X", true, null, Q, 0.1, 2) with { Sl = 3990.5 };
        Assert.Equal(-100, d.MoneyAt(d.Sl, Q, Gold)!.Value, 6);
        Assert.Null(d.MoneyAt(0, Q, Gold));
        Assert.Equal((0.1, 100.0, null), OrderDraft.Sized("percent", 1, 10_000, 4000.5, 3990.5, Gold));
        Assert.Equal(0.09, OrderDraft.Sized("cash", 99, 10_000, 4000.5, 3990.5, Gold).Lots, 8); // never past the risk asked for
        Assert.NotNull(OrderDraft.Sized("cash", 1, 10_000, 4000.5, 3990.5, Gold).Error);
        Assert.NotNull(OrderDraft.Sized("percent", 1, 10_000, 4000.5, 0, Gold).Error);
        Assert.Equal(0.05, OrderDraft.Part(0.1, 50, Gold));
        Assert.Null(OrderDraft.Part(0.01, 50, Gold));
    }

    [Theory]
    [InlineData("0,5", 0.5)]
    [InlineData(" 4000.25 ", 4000.25)]
    [InlineData("1.2.3", null)]
    [InlineData("-1", null)]
    [InlineData("", null)]
    public void Reads_what_is_typed(string text, double? value) => Assert.Equal(value, OrderDraft.Typed(text));
}

public sealed class OrderDeskTests : IDisposable
{
    private readonly string _folder = Path.Combine(Path.GetTempPath(), "orders-" + Guid.NewGuid().ToString("N"));
    private readonly List<(string Path, string Body)> _sent = new();
    private OrderDesk Desk => new(new HeldOrders(_folder));

    public void Dispose() { if (Directory.Exists(_folder)) Directory.Delete(_folder, true); }

    private static HeldOrder NewOrder(string account = "a") =>
        OrderDesk.Order(account, OrderDraft.New("XAUUSD+", true, null, new Quote("XAUUSD", 4000, 4000.5, 1), 0.1, 2), "Buy 0.10");

    private Func<string, JsonObject, Task<EngineAnswer>> Answer(int status, string body) => (path, o) =>
    {
        _sent.Add((path, o.ToJsonString()));
        return Task.FromResult(new EngineAnswer(status, body));
    };

    private Func<string, JsonObject, Task<EngineAnswer>> Silence => (path, o) =>
    {
        _sent.Add((path, o.ToJsonString()));
        throw new HttpRequestException("gone");
    };

    private static EngineSnapshot State(string uncertain = "", bool up = true) => EngineSnapshot.Parse(
        """{"login":5,"server":"S","currency":"USD","balance":1,"equity":1,"positions":[],"orders":[],"specs":{},"quotes":{},"engine":{"transport_up":UP,"armed":true,"uncertain":[ID]}}"""
            .Replace("UP", up ? "true" : "false").Replace("ID", uncertain.Length > 0 ? $"\"{uncertain}\"" : ""))!;

    [Fact]
    public async Task A_confirmed_order_is_let_go()
    {
        var result = await Desk.SendAsync(NewOrder(), Answer(200, """{"ok":true}"""));
        Assert.Equal(OrderState.Placed, result.State);
        Assert.Null(Desk.Waiting("a"));
    }

    [Fact]
    public async Task A_broker_refusal_is_said_in_its_words()
    {
        var result = await Desk.SendAsync(NewOrder(), Answer(200, """{"ok":false,"error":"not enough money"}"""));
        Assert.Equal(new OrderOutcome(OrderState.Refused, "Refused: not enough money"), result);
    }

    [Theory]
    [InlineData(400, """{"error":"invalid","detail":"Your rule: at most 3 trades a day"}""", "Your rule: at most 3 trades a day.")]
    [InlineData(409, """{"error":"not_armed"}""", "This account is disarmed.")]
    [InlineData(409, """{"error":"stale_quote","quote_age_ms":9000}""", "out of date")]
    public async Task What_the_engine_refuses_was_not_placed(int status, string body, string words)
    {
        var result = await Desk.SendAsync(NewOrder(), Answer(status, body));
        Assert.Equal(OrderState.Refused, result.State);
        Assert.Contains(words, result.Words);
        Assert.Null(Desk.Waiting("a"));
    }

    [Theory]
    [InlineData(409, """{"error":"uncertain","reason":"in_flight"}""")]
    [InlineData(502, """{"error":"transport","detail":"timeout"}""")]
    [InlineData(500, "")]
    [InlineData(200, "not json")]
    public async Task Any_other_answer_is_unknown_and_kept(int status, string body)
    {
        var order = NewOrder();
        Assert.Equal(OrderState.Unknown, (await Desk.SendAsync(order, Answer(status, body))).State);
        Assert.Equal(order.Id, Desk.Waiting("a")!.Id);
    }

    [Fact]
    public async Task What_was_done_is_said_and_not_only_that_something_was()
    {
        var t = new TradeRow(7, "XAUUSD", "buy", 0.03, 4000, 0, 0, 0, 0);
        foreach (var (operation, words) in new[] { (TradeRow.Close, "The trade is closed."), (TradeRow.PartOf(0.01), "0.01 lots are closed. The rest stays open."), (TradeRow.Cancel, "The order is cancelled."), (t.Breakeven, "The change is confirmed.") })
            Assert.Contains(words, (await Desk.SendAsync(OrderDesk.Change("a", State(), t, operation, ""), Answer(200, """{"ok":true}"""))).Words);
    }

    [Fact]
    public async Task An_unanswered_order_survives_a_restart_stops_a_second_one_and_is_asked_about_with_the_same_words()
    {
        var order = NewOrder();
        Assert.Equal(OrderState.Unknown, (await Desk.SendAsync(order, Silence)).State);
        var second = await Desk.SendAsync(NewOrder(), Answer(200, """{"ok":true}"""));
        Assert.Equal(OrderState.Refused, second.State);
        Assert.Single(_sent);
        Assert.Equal(OrderState.Placed, (await Desk.AgainAsync("a", Answer(200, """{"ok":true}"""))).State);
        Assert.Equal(_sent[0], _sent[1]);
        // Another account is not held up by it.
        await Desk.SendAsync(order, Silence);
        Assert.Equal(OrderState.Placed, (await Desk.SendAsync(NewOrder("b"), Answer(200, """{"ok":true}"""))).State);
    }

    [Fact]
    public async Task An_order_the_engine_settled_as_never_placed_says_so_plainly_and_frees_the_account()
    {
        await Desk.SendAsync(NewOrder(), Silence);
        var result = await Desk.AgainAsync("a", Answer(200, """{"ok":false,"error":"not at the broker: no order, position or deal carried its tag 10 minutes after the send"}"""));
        Assert.Equal(new OrderOutcome(OrderState.Refused, "That order was never placed. Place a new one if you still want it."), result);
        Assert.Null(Desk.Waiting("a"));
    }

    [Fact]
    public async Task Trading_being_off_later_does_not_settle_an_order_that_may_have_been_placed()
    {
        await Desk.SendAsync(NewOrder(), Silence);
        Assert.Equal(OrderState.Unknown, (await Desk.AgainAsync("a", Answer(409, """{"error":"not_armed"}"""))).State);
        Assert.NotNull(Desk.Waiting("a"));
    }

    [Fact]
    public async Task Looking_finds_the_order_by_its_mark_and_never_sends()
    {
        var order = NewOrder();
        await Desk.SendAsync(order, Silence);
        Assert.Equal(Lookup.CannotTell, Desk.Look("a", null, Array.Empty<string>()).State);
        Assert.Equal(Lookup.CannotTell, Desk.Look("a", State(up: false), Array.Empty<string>()).State);
        Assert.Equal(Lookup.CannotTell, Desk.Look("a", State(order.Id), Array.Empty<string>()).State);
        Assert.Equal(Lookup.NotFound, Desk.Look("a", State(), new[] { "someone else" }).State);
        Assert.Equal(Lookup.Settled, Desk.Look("a", State(), new[] { "chart#" + order.Tag }).State);
        Assert.Null(Desk.Waiting("a"));
        Assert.Single(_sent);
    }

    [Fact]
    public async Task An_order_that_cannot_be_saved_first_is_not_sent()
    {
        File.WriteAllText(_folder, "a file where the folder should be");
        try
        {
            Assert.Equal(OrderState.Refused, (await Desk.SendAsync(NewOrder(), Answer(200, """{"ok":true}"""))).State);
            Assert.Empty(_sent);
        }
        finally { File.Delete(_folder); }
    }

    [Fact]
    public void A_change_carries_the_trade_as_it_was_seen()
    {
        var t = new TradeRow(88, "XAUUSD+", "buy_stop_limit", 0.1, 4400, 4380, 4420, 4395, 1790900000);
        var o = OrderDesk.Change("a", State(), t, t.Edit(4380, 0, 4405), "").Body;
        Assert.Equal(5, (long)o["account"]!["login"]!);
        Assert.Equal(4395, (double)o["expected"]!["stop_limit"]!);
        Assert.Equal(1790900000, (long)o["expected"]!["expiry"]!);
        Assert.Equal(4405, (double)o["operation"]!["entry"]!);
        Assert.Null((t with { Direction = "buy" }).Edit(1, 2)["entry"]);
        Assert.Equal(4400, (double)(t with { Direction = "buy" }).Breakeven["price"]!);
    }

    [Fact]
    public void A_change_carries_an_id_the_engine_takes()
    {
        var t = new TradeRow(1, "X", "buy", 0.1, 4000, 3990, 0, 0, 0);
        var change = OrderDesk.Change("a", State(), t, t.Edit(3995, 0), "");
        // mobile_trades.rs: "mobile:" and then a uuid, or it is refused.
        Assert.StartsWith("mobile:", change.Id);
        Assert.True(Guid.TryParse(change.Id["mobile:".Length..], out _));
        Assert.Equal(change.Id, (string)change.Body["mutation_id"]!);
    }

    [Theory]
    [InlineData("review_required", "invalid:trade_changed_refresh_and_review", "The trade has changed since you looked. Look at it again.")]
    [InlineData("review_required", "invalid:position_already_closed", "That trade is already closed.")]
    [InlineData("review_required", "invalid:entry_not_on_broker_tick_grid", "Entry not on broker tick grid.")]
    [InlineData("invalid", "invalid:non-negotiable: Every trade needs a stop", "Every trade needs a stop.")]
    [InlineData("invalid", "hedging_not_allowed: a sell on XAUUSD is open (#2). Close it first, or turn on hedging in Settings, Risk and safety.", "A sell on XAUUSD is open (#2). Close it first, or allow hedging in Settings.")]
    [InlineData("invalid", "hedging_not_allowed: a buy on EURUSD is open (#7). Close it first, or allow hedging in Settings.", "A buy on EURUSD is open (#7). Close it first, or allow hedging in Settings.")]
    public void A_refusal_is_said_in_plain_words(string code, string detail, string words) => Assert.Equal(words, OrderDesk.RefusalWords(code, detail));

    [Fact]
    public void The_mark_is_the_engines_own()
    {
        // engine.rs short_hash: FNV-1a folded to 32 bits. The empty text is the offset basis folded.
        Assert.Equal("4fd0bfc1", HeldOrder.ShortHash("")); // 0xcbf29ce4 ^ 0x84222325
        Assert.Matches("^[0-9a-f]{8}$", NewOrder().Tag);
    }

    [Fact]
    public void Moved_stops_are_judged_from_the_price_now()
    {
        var open = new TradeRow(1, "X", "buy", 0.1, 4000, 3990, 0, 0, 0);
        var q = new Quote("X", 4050, 4050.5, 1);
        Assert.Null(open.EditProblem(4010, 0, 0, q)); // locks in profit
        Assert.Equal("The stop must be below the price now.", open.EditProblem(4060, 0, 0, q));
        Assert.Equal("The target must be above the price now.", open.EditProblem(0, 4000, 0, q));
    }
}
