using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class JournalSyncTests
{
    private const long T = 1_790_000_000;
    private static readonly (long, string)[] Channels = { (-1001234, "Gold Scalps VIP Signals"), (77, "Gold") };

    private static Deal D(long time, string entry, double volume, double price, double profit = 0, string comment = "", string side = "buy") =>
        new(time, 42, time, "XAUUSD", side, entry, volume, price, profit, 0, -0.5, comment);

    private static ClosedTrade Trade(params Deal[] deals) => ClosedTrade.From(deals).Single();

    [Fact]
    public void A_trade_goes_as_the_hub_takes_it()
    {
        var t = JournalSync.Trade(Trade(D(T, "in", 0.2, 4000, comment: "mobile"), D(T + 60, "out", 0.1, 4010, 100.004), D(T + 90, "out", 0.1, 3990, -100, "[sl 3990.50]")), Channels, new SeenLevels(3980, 4100))!;
        Assert.Equal(42, J.L(t, "ticket"));
        Assert.Equal("buy", J.S(t, "side"));
        Assert.Equal(-1.5, J.D(t, "profit"));
        Assert.Equal((T * 1000, (T + 90) * 1000), (J.L(t, "opened_ms"), J.L(t, "closed_ms")));
        Assert.Equal("manual", J.S(t, "origin"));
        // The level it closed at is newer than the one last seen.
        Assert.Equal((3990.5, 4100), (J.D(t, "stop_loss"), J.D(t, "take_profit")));
        Assert.Equal(new[] { "in", "partial", "out" }, J.List(t, "deals").Select(d => J.S(d, "type")));
    }

    [Fact]
    public void An_unknown_stop_is_left_out_not_sent_as_nought()
    {
        var t = JournalSync.Trade(Trade(D(T, "in", 1, 4000), D(T + 60, "out", 1, 4010)), Channels, new SeenLevels(0, 4100))!;
        Assert.Null(t["stop_loss"]);
        Assert.Equal(4100, J.D(t, "take_profit"));
    }

    [Theory]
    [InlineData("AUTO st5", "auto")]
    [InlineData("", "manual")]
    [InlineData("gold scalps vip 812", "Gold Scalps VIP Signals")]
    [InlineData("bkt-1001234 1", "Gold Scalps VIP Signals")]
    [InlineData("Other room 812", "")]
    [InlineData("some robot", "")]
    public void Where_it_came_from(string comment, string origin) => Assert.Equal(origin, JournalSync.Origin(comment, Channels));

    [Fact]
    public void Hidden_and_reordering_characters_are_taken_out()
    {
        Assert.Equal("ab c", JournalSync.Clean(" a\u202Eb\u0007 c\n", 200));
        Assert.Equal("a", JournalSync.Clean("a\U0001F600", 2));
    }

    [Fact]
    public void Deals_are_limited_and_keep_the_final_close()
    {
        var deals = Enumerable.Range(0, 300).Select(i => D(T + i, "in", 0.01, 4000)).Append(D(T + 900, "out", 3, 4010)).ToArray();
        var sent = J.List(JournalSync.Trade(Trade(deals), Channels), "deals");
        Assert.Equal((JournalSync.MaxDeals, "out"), (sent.Count, J.S(sent[^1], "type")));
    }

    [Fact]
    public void Only_what_changed_is_sent_oldest_first()
    {
        JsonObject One(long id, double profit) => new() { ["ticket"] = id, ["closed_ms"] = 1000 - id, ["profit"] = profit };
        var sent = new Dictionary<long, string> { [1] = JournalSync.Fingerprint(One(1, 5)), [2] = JournalSync.Fingerprint(One(2, 5)) };
        var batch = Assert.Single(JournalSync.Batches(new[] { One(1, 5), One(2, 6), One(3, 5) }, sent));
        Assert.Equal(new long[] { 3, 2 }, batch.Select(t => J.L(t, "ticket")));
        Assert.Equal(new[] { 500, 101 }, JournalSync.Batches(Enumerable.Range(1, 601).Select(i => One(i, 1)), new Dictionary<long, string>()).Select(b => b.Count));
    }

    [Fact]
    public void Memory_keeps_the_last_stop_and_survives_a_restart()
    {
        static EnginePosition P(long ticket, double sl) => new(ticket, "XAUUSD", true, 1, 4000, sl, 0, 0, 0, 0, T);
        var m = new JournalMemory();
        Assert.True(m.See(9, new[] { P(1, 3990) }));
        Assert.False(m.See(9, new[] { P(1, 3990) }));
        // Taken off just before it closed: the last one it had is kept.
        Assert.False(m.See(9, new[] { P(1, 0) }));
        m.SentFor("a")[1] = "x";
        var back = JournalMemory.FromJson(m.ToJson());
        Assert.Equal((new SeenLevels(3990, 0), "x"), (back.Levels[9][1], back.SentFor("a")[1]));
        Assert.Empty(JournalMemory.FromJson("not json").Sent);
        back.See(9, Enumerable.Range(2, JournalMemory.MaxLevels + 5).Select(i => P(i, 1)));
        Assert.Equal((JournalMemory.MaxLevels, false), (back.Levels[9].Count, back.Levels[9].ContainsKey(1)));
    }

    [Fact]
    public void Closes_are_gathered_before_a_look()
    {
        var (w, t) = (new CloseWatch(), new DateTime(2026, 12, 23, 9, 0, 0, DateTimeKind.Utc));
        w.See(9, new long[] { 1, 2 }, t);
        Assert.True(w.Due(t));
        w.Ran(t);
        Assert.False(w.Due(t.AddMinutes(29)));
        w.See(9, new long[] { 2 }, t.AddSeconds(5));
        Assert.False(w.Due(t.AddSeconds(15)));
        Assert.True(w.Due(t.AddSeconds(20)));
        w.Ran(t.AddSeconds(20));
        Assert.False(w.Due(t.AddSeconds(40)));
        // Another account's positions are not closes of this one.
        w.See(8, new long[] { 5 }, t.AddSeconds(41));
        Assert.True(w.Due(t.AddSeconds(41)));
    }
}
