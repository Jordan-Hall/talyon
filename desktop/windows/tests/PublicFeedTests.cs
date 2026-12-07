using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class PublicFeedTests
{
    [Fact]
    public void Bars_parse_from_the_public_endpoint_shape()
    {
        const string json = """
            [{"close":3644.96,"high":3651.33,"low":3643.25,"open":3647.38,"time":1795991400,"volume":9.88},
             {"close":3650.58,"high":3650.58,"low":3646.97,"open":3646.97,"time":1795992300,"volume":0.17}]
            """;
        var bars = PublicFeedParser.ParseBars(json);
        Assert.Equal(2, bars.Count);
        Assert.Equal(new Bar(1795991400, 3647.38, 3651.33, 3643.25, 3644.96, 9.88), bars[0]);
    }

    [Fact]
    public void Bars_come_back_oldest_first_without_repeats_or_broken_rows()
    {
        const string json = """
            [{"time":300,"open":2,"high":3,"low":1,"close":2},
             {"time":100,"open":1,"high":2,"low":1,"close":2},
             {"time":300,"open":2,"high":4,"low":1,"close":3},
             {"time":200,"open":"x"},
             {"time":400,"open":1,"high":0,"low":0,"close":null},
             "nonsense"]
            """;
        var bars = PublicFeedParser.ParseBars(json);
        Assert.Equal(new long[] { 100, 300 }, bars.Select(b => b.Time).ToArray());
        Assert.Equal(4, bars[1].High); // the later copy of a repeated candle wins
    }

    [Fact]
    public void Bars_inside_an_object_are_read_too() =>
        Assert.Single(PublicFeedParser.ParseBars("""{"bars":[{"time":1,"open":1,"high":1,"low":1,"close":1}]}"""));

    [Theory]
    [InlineData("")]
    [InlineData("not json")]
    [InlineData("{}")]
    [InlineData("null")]
    public void Anything_unreadable_is_no_bars_not_a_crash(string body) =>
        Assert.Empty(PublicFeedParser.ParseBars(body));

    [Fact]
    public void Quotes_parse_from_the_snapshot_shape()
    {
        const string json = """
            {"server_ms":1795993788142,"symbols":[
              {"ask":3668.625,"bid":3668.375,"contract_size":100.0,"price":3668.5,"source":"public_market_feed","spread":0.25,"symbol":"XAUUSD","updated_ms":1795993784576},
              {"ask":1.09384,"bid":1.09383,"symbol":"eurusd","updated_ms":1},
              {"symbol":"BROKEN"}]}
            """;
        var quotes = PublicFeedParser.ParseQuotes(json);
        Assert.Equal(new[] { "XAUUSD", "EURUSD" }, quotes.Select(q => q.Symbol).ToArray());
        Assert.Equal(3668.5, quotes[0].Mid, 6);
        Assert.Equal(1795993784576, quotes[0].UpdatedMs);
    }

    [Fact]
    public void One_tick_parses_and_a_broken_one_is_ignored()
    {
        var tick = PublicFeedParser.ParseTick("""{"symbol":"BTCUSD","bid":50773.94,"ask":50775.94,"updated_ms":5}""");
        Assert.Equal(new Quote("BTCUSD", 50773.94, 50775.94, 5), tick);
        Assert.Null(PublicFeedParser.ParseTick("""{"symbol":"BTCUSD","bid":0,"ask":1,"updated_ms":5}"""));
        Assert.Null(PublicFeedParser.ParseTick("""{"symbol":"BTCUSD","bid":1,"ask":2}""")); // made when?
        Assert.Equal("Gold futures", PublicFeedParser.ParseTick("""{"symbol":"XAUUSD","bid":1,"ask":2,"updated_ms":5,"note":"Gold futures"}""")!.Value.Note);
        Assert.True(tick!.Value.IsLive(5 + Quote.LiveForMs));
        Assert.False(tick.Value.IsLive(6 + Quote.LiveForMs));
        Assert.Null(PublicFeedParser.ParseTick("{"));
    }

    [Fact]
    public void The_stream_reader_joins_lines_into_events()
    {
        var reader = new SseReader();
        Assert.Null(reader.PushLine(": keep-alive"));
        Assert.Null(reader.PushLine("event: tick"));
        Assert.Null(reader.PushLine("data: {\"a\":1,"));
        Assert.Null(reader.PushLine("data:\"b\":2}"));
        Assert.Equal(new SseEvent("tick", "{\"a\":1,\n\"b\":2}"), reader.PushLine(""));
        // A blank line with nothing gathered is not an event; an unnamed one is a "message".
        Assert.Null(reader.PushLine(""));
        Assert.Null(reader.PushLine("data: x"));
        Assert.Equal(new SseEvent("message", "x"), reader.PushLine(""));
    }

    [Theory]
    [InlineData("M1", 60)]
    [InlineData("M15", 900)]
    [InlineData("H4", 14400)]
    [InlineData("D1", 86400)]
    [InlineData("nonsense", 900)]
    public void Timeframes_know_their_length(string tf, long seconds) => Assert.Equal(seconds, Timeframes.Seconds(tf));

    [Fact]
    public void Timeframes_have_spoken_names()
    {
        Assert.Equal("15 minutes", Timeframes.Spoken("M15"));
        Assert.Equal("1 minute", Timeframes.Spoken("M1"));
        Assert.Equal("4 hours", Timeframes.Spoken("H4"));
        Assert.Equal("1 day", Timeframes.Spoken("D1"));
    }

    [Fact]
    public void A_tick_inside_the_forming_candle_moves_its_high_low_and_close()
    {
        var bars = new List<Bar> { new(900, 10, 12, 9, 11) };
        LiveBars.ApplyTick(bars, 900, 13, 1_000_000);
        Assert.Equal(new Bar(900, 10, 13, 9, 13), Assert.Single(bars));
        LiveBars.ApplyTick(bars, 900, 8, 1_700_000);
        Assert.Equal(new Bar(900, 10, 13, 8, 8), Assert.Single(bars));
    }

    [Fact]
    public void A_tick_in_the_next_period_opens_a_new_candle()
    {
        var bars = new List<Bar> { new(900, 10, 12, 9, 11) };
        LiveBars.ApplyTick(bars, 900, 11.5, 1_805_000);
        Assert.Equal(2, bars.Count);
        Assert.Equal(new Bar(1800, 11.5, 11.5, 11.5, 11.5), bars[1]);
    }

    [Fact]
    public void A_late_or_broken_tick_never_makes_a_candle_in_the_past()
    {
        var bars = new List<Bar> { new(900, 10, 12, 9, 11) };
        LiveBars.ApplyTick(bars, 900, 11.5, 100_000); // older than the last candle: still the latest price
        Assert.Equal(new Bar(900, 10, 12, 9, 11.5), Assert.Single(bars));
        LiveBars.ApplyTick(bars, 900, double.NaN, 1_000_000);
        LiveBars.ApplyTick(bars, 900, -1, 1_000_000);
        Assert.Equal(11.5, bars[0].Close);
        var none = new List<Bar>();
        LiveBars.ApplyTick(none, 900, 5, 1_000_000);
        Assert.Empty(none); // no history yet: wait for it instead of drawing one lonely candle
    }
}
