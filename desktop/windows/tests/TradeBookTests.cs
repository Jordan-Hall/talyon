using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class TradeBookTests
{
    private const string State = """
    {"login":1,"server":"S","currency":"USD","engine":{"transport_up":true,"armed":true},
     "specs":{"XAUUSD":{"digits":2,"point":0.01,"tick_size":0.01,"tick_value":1,"volume_min":0.01,"volume_step":0.01,"volume_max":50}},
     "positions":[
      {"ticket":11,"symbol":"XAUUSD","side":"buy","volume":0.10,"price_open":2600,"sl":0,"tp":0},
      {"ticket":12,"symbol":"XAUUSD","side":"buy","volume":0.01,"price_open":2610,"sl":2590,"tp":0},
      {"ticket":13,"symbol":"XAUUSD","side":"sell","volume":0.10,"price_open":2610,"sl":0,"tp":0},
      {"ticket":14,"symbol":"XAUUSD","side":"buy","volume":0.10,"price_open":2610,"sl":0,"tp":0}],
     "orders":[{"ticket":21,"symbol":"XAUUSD","kind":"buy_limit","volume":0.10,"price":2500}],
     "trade_groups":[[11,12,13,21,99]]}
    """;
    private static EngineSnapshot Snapshot => EngineSnapshot.Parse(State)!;

    private static JsonObject Rule(string metric, double value, string who = "all", params string[] symbols) => new()
    {
        ["text"] = $"{metric} rule",
        ["rule"] = new JsonObject
        {
            ["when"] = new JsonObject { ["event"] = "entry", ["who"] = who, ["symbols"] = new JsonArray(symbols.Select(s => (JsonNode?)s).ToArray()) },
            ["limit"] = new JsonObject { ["metric"] = metric, ["op"] = "is", ["value"] = value },
        },
    };

    [Fact]
    public void No_stop_is_asked_for_unless_a_rule_says_so()
    {
        Assert.Empty(StopRule.Read(null));
        Assert.Empty(StopRule.Read(new JsonObject { ["rules"] = 4 }));
        Assert.Empty(StopRule.Read(new JsonObject { ["rules"] = new JsonArray(Rule("risk_pct", 1), Rule("has_stop", 1), Rule("has_stop", 0, "auto")) }));
        var gold = StopRule.Read(new JsonObject { ["rules"] = new JsonArray(Rule("has_stop", 0, "own", "xau")) });
        Assert.Equal("has_stop rule", StopRule.For(gold, "XAUUSD+"));
        Assert.Null(StopRule.For(gold, "EURUSD"));
    }

    [Fact]
    public void A_merged_trade_holds_only_its_own_tickets_on_one_side()
    {
        var one = Assert.Single(TradeGroups.Merged(Snapshot));
        Assert.Equal(new long[] { 11, 12, 21 }, one.Trades.Select(t => t.Ticket));
        Assert.Equal(11, one.Id);
        Assert.Equal("Choose all buys or all sells.", TradeGroups.Problem(Snapshot.Positions.Select(TradeRow.Of).ToList()));
    }

    [Fact]
    public async Task A_group_change_stops_at_the_first_one_with_no_answer()
    {
        var s = Snapshot;
        var trades = TradeGroups.Merged(s)[0].Trades;
        var sent = new List<long>();
        var result = await TradeGroups.RunAsync(trades, t => TradeGroups.Operation(s, t, "close"), (t, op) =>
        {
            sent.Add(t.Ticket);
            return Task.FromResult(new OrderOutcome(t.Ticket == 12 ? OrderState.Unknown : OrderState.Placed, ""));
        });
        Assert.Equal(new long[] { 11, 12 }, sent);
        Assert.Equal(12, result.Unconfirmed);
        Assert.Contains("the rest were not sent", result.Words(3));
    }

    [Fact]
    public void A_part_is_left_out_where_the_trade_is_too_small_and_a_waiting_order_is_cancelled()
    {
        var s = Snapshot;
        var t = TradeGroups.Merged(s)[0].Trades;
        Assert.Equal(0.05, (double)TradeGroups.Operation(s, t[0], "partial", 50)!["volume"]!);
        Assert.Null(TradeGroups.Operation(s, t[1], "partial", 50));
        Assert.Equal("cancel", (string)TradeGroups.Operation(s, t[2], "close")!["action"]!);
        // Only what was typed changes: the other level of each trade stays its own.
        Assert.Equal(2590, (double)TradeGroups.Operation(s, t[1], "edit", tp: 2700)!["sl"]!);
        Assert.Equal(0, (double)TradeGroups.Operation(s, t[0], "edit", tp: 2700)!["sl"]!);
    }

    [Fact]
    public void Closed_trades_come_from_their_deals_with_every_cost()
    {
        var deals = Deal.Read("""
        [{"ticket":1,"position_id":7,"time":100,"symbol":"XAUUSD","side":"buy","entry":"in","volume":0.2,"price":2600,"profit":0,"swap":0,"commission":-1,"comment":"x"},
         {"ticket":2,"position_id":7,"time":200,"symbol":"XAUUSD","side":"sell","entry":"out","volume":0.1,"price":2610,"profit":100,"swap":0,"commission":-1,"comment":""},
         {"ticket":3,"position_id":7,"time":300,"symbol":"XAUUSD","side":"sell","entry":"out","volume":0.1,"price":2620,"profit":200,"swap":-2,"commission":0,"comment":""},
         {"ticket":4,"position_id":8,"time":300,"symbol":"XAUUSD","side":"sell","entry":"out","volume":0.1,"price":2620,"profit":5,"swap":0,"commission":0,"comment":""},
         {"ticket":5,"position_id":0,"time":300,"symbol":"","side":"","entry":"","volume":0,"price":0,"profit":1000,"swap":0,"commission":0,"comment":"deposit"}]
        """);
        var t = Assert.Single(ClosedTrade.From(deals));
        Assert.Equal((true, 2600.0, 2615.0, 296.0, 300L), (t.Buy, t.Open, t.Close, t.Net, t.CloseTime));
        Assert.Empty(Deal.Read("{"));
    }

    [Fact]
    public void A_stop_limit_needs_its_limit_and_a_stop()
    {
        var spec = Snapshot.Specs["XAUUSD"];
        var q = new Quote("XAUUSD", 2600, 2600.2, 0);
        var d = new OrderDraft("XAUUSD", true, OrderDraft.StopLimit, 2610, 0, 0, 0.1);
        Assert.Equal("Enter the limit price.", d.Problem(q, spec));
        Assert.Equal("A stop limit order needs a stop.", (d with { LimitPrice = 2605 }).Problem(q, spec));
        var good = d with { LimitPrice = 2605, Sl = 2590, Expiry = 1234 };
        Assert.Null(good.Problem(q, spec));
        Assert.Equal("▲ Buy stop limit", good.Words);
        Assert.Equal("buy_stop_limit", (string)good.Command()["kind"]!);
        Assert.Equal((2605.0, 1234L), ((double)good.Command()["stop_limit"]!, (long)good.Command()["expiry"]!));
    }
}
