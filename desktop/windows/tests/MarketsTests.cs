using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class MarketsTests
{
    [Theory]
    [InlineData("XAUUSD", "Metals")] [InlineData("EURUSD.r", "Forex")] [InlineData("NAS100", "Indices")] [InlineData("BTCUSD", "Crypto")] [InlineData("USOIL", "Energy")] [InlineData("AAPL", "Other")]
    public void A_market_is_of_one_kind(string symbol, string kind) => Assert.Equal(kind, Markets.Kind(symbol));

    [Fact]
    public void A_market_with_a_trade_is_always_listed_once_and_the_last_one_stays()
    {
        Assert.Equal(new[] { "EURUSD", "XAUUSD" }, Markets.With(new[] { "EURUSD" }, new[] { "XAUUSD", "EURUSD" }));
        Assert.Equal(new[] { "EURUSD" }, Markets.Toggle(new[] { "EURUSD" }, "EURUSD"));
    }

    private static JsonObject Settings() => (JsonObject)JsonNode.Parse("""{"risk_pct":1,"signal_channels":[{"id":7,"name":"Gold","mode":"notify","max_layers":2,"other":5,"exit":{"keep":1,"broker_target":1}}]}""")!;

    [Fact]
    public void Channel_rules_change_only_what_the_form_shows()
    {
        var s = Settings();
        ChannelRules.Save(s, (JsonObject)JsonNode.Parse("""{"id":7,"mode":"auto","max_layers":4,"exit":{"broker_target":3}}""")!);
        var c = J.List(s, "signal_channels")[0];
        Assert.Equal(("notify", 4.0, 5.0, 3.0, 1.0), (J.S(c, "mode"), J.D(c, "max_layers"), J.D(c, "other"), J.D(J.O(c, "exit"), "broker_target"), J.D(J.O(c, "exit"), "keep")));
        Assert.Equal(1, J.D(s, "risk_pct"));
    }

    [Fact]
    public void The_brands_setup_never_turns_a_channel_on()
    {
        var s = Settings();
        ChannelRules.UseSetup(s, (JsonObject)JsonNode.Parse("""{"id":7,"name":"Gold","setup":{"mode":"auto","max_layers":9}}""")!);
        ChannelRules.UseSetup(s, (JsonObject)JsonNode.Parse("""{"id":8,"name":"New","setup":{"mode":"auto"}}""")!);
        var all = J.List(s, "signal_channels");
        Assert.Equal(new[] { "notify", "off" }, all.Select(c => J.S(c, "mode")));
        Assert.Equal(9, J.D(all[0], "max_layers"));
    }

    [Fact]
    public void Target_steps_cannot_close_more_than_the_trade()
    {
        Assert.NotNull(ChannelRules.Problem((JsonObject)JsonNode.Parse("""{"take_profit_plan":[{"target":1,"close_pct":60},{"target":2,"close_pct":50}]}""")!));
        Assert.Null(ChannelRules.Problem((JsonObject)JsonNode.Parse("""{"take_profit_plan":[{"target":1,"close_pct":60},{"target":2,"close_pct":40}]}""")!));
    }
}
