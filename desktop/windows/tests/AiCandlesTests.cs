using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class AiCandlesTests
{
    private static JsonArray Candles(int n, long lastOpen)
    {
        var a = new JsonArray();
        for (var i = 0; i < n; i++) a.Add(new JsonObject { ["time"] = lastOpen - (n - 1 - i) * 900L, ["close"] = 1.0 });
        return a;
    }

    [Fact]
    public void The_candle_still_being_drawn_is_not_given_to_the_models()
    {
        Assert.Equal(69, AiCandles.Closed(Candles(70, 900_000), "M15", 900_020).Count);
        Assert.Equal(70, AiCandles.Closed(Candles(70, 900_000), "M15", 900_900).Count);
        Assert.Empty(AiCandles.Closed(new JsonArray(), "M15", 900_020));
    }

    [Fact]
    public void Old_candles_stop_a_trade_call()
    {
        Assert.Null(AiCandles.OldPrices(Candles(70, 900_000), "M15", 900_600));
        Assert.NotNull(AiCandles.OldPrices(Candles(70, 900_000), "M15", 986_400));
    }

    [Fact]
    public void A_model_that_could_not_be_read_is_not_taken_as_missing()
    {
        Assert.Null(AiCandles.Listed(null, "BTCUSD"));
        var m = JsonNode.Parse("""{"verified_markets":["BTCUSD"]}""");
        Assert.True(AiCandles.Listed(m, "BTCUSD"));
        Assert.False(AiCandles.Listed(m, "XAUUSD"));
    }

    [Fact]
    public void Rate_inside_a_word_is_not_a_headline()
    {
        Assert.False(AiCandles.IsHeadline("Which strategy should I use for this market?"));
        Assert.True(AiCandles.IsHeadline("Fed cuts rates by 25 bps as core CPI cools"));
    }

    [Fact]
    public void Small_and_large_prices_keep_their_figures()
    {
        Assert.Equal("0.00001234", AiCandles.Price(0.00001234));
        Assert.Equal("157.123", AiCandles.Price(157.123));
        Assert.Equal("90,000.50", AiCandles.Price(90000.5));
    }

    [Fact]
    public void Ask_AI_is_told_the_open_trades_and_the_owners_own_daily_limit()
    {
        var now = EngineSnapshot.Parse("""
            {"login":1,"server":"s","currency":"GBP","equity":980,
             "positions":[{"ticket":7,"symbol":"XAUUSD.r","side":"sell","volume":0.1,"price_open":4069,"sl":4089,"tp":0,"profit":-9,"swap":-1,"commission":0}],
             "today":{"start_equity":1000,"loss_limit_pct":2,"losses":3,"loss_streak":3}}
            """)!;
        var ask = new JsonObject();
        AiCandles.AddAccount(ask, now);
        var t = ask["trades"]![0]!;
        Assert.Equal(("XAUUSD.r", "sell", 4069.0, 4089.0, -10.0), (J.S(t, "symbol"), J.S(t, "side"), J.D(t, "price_open"), J.D(t, "sl"), J.D(t, "profit")));
        Assert.Equal("GBP", J.S(ask, "currency"));
        Assert.Equal((3.0, 2.0, 2.0), (J.D(ask["limits"], "losses_in_a_row"), J.D(ask["limits"], "max_daily_loss_pct"), J.D(ask["limits"], "daily_loss_pct")));
        var none = new JsonObject();
        AiCandles.AddAccount(none, null);
        Assert.Null(none["trades"]);
    }

    [Fact]
    public void Ask_AI_is_told_how_old_the_newest_known_price_is()
    {
        var ask = new JsonObject();
        AiCandles.AddPriceAge(ask, 10_000_000, 1_000_000, 9_940_000, null);
        Assert.Equal(10_000, ask["now"]!.GetValue<long>());
        Assert.Equal(60, ask["price_age_secs"]!.GetValue<long>());
        var unknown = new JsonObject();
        AiCandles.AddPriceAge(unknown, 10_000_000, null, 0);
        Assert.False(unknown.ContainsKey("price_age_secs"));
    }
}
