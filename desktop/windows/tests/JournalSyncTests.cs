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
        w.See("9", new long[] { 1, 2 }, t);
        Assert.True(w.Due(t));
        w.Ran(t);
        Assert.False(w.Due(t.AddMinutes(29)));
        Assert.True(w.Due(t.AddMinutes(30)));
        w.See("9", new long[] { 2 }, t.AddSeconds(5));
        Assert.False(w.Due(t.AddSeconds(15)));
        Assert.True(w.Due(t.AddSeconds(20)));
        w.Ran(t.AddSeconds(20));
        Assert.False(w.Due(t.AddSeconds(40)));
        // Another account's positions are not closes of this one.
        w.See("8", new long[] { 5 }, t.AddSeconds(41));
        Assert.True(w.Due(t.AddSeconds(41)));
    }

    [Fact]
    public void A_failed_look_waits_even_when_more_closes()
    {
        var (w, t) = (new CloseWatch(), new DateTime(2026, 12, 23, 9, 0, 0, DateTimeKind.Utc));
        w.See("9", new long[] { 1 }, t);
        w.Failed(t);
        w.See("9", Array.Empty<long>(), t.AddSeconds(5));
        Assert.False(w.Due(t.AddMinutes(9)));
        Assert.True(w.Due(t.AddMinutes(10)));
    }

    private static ClosedTrade[] Three() => new[] { 1L, 2, 3 }.Select(id => Trade(D(T + id, "in", 1, 4000), D(T + 60 + id, "out", 1, 4010, 10)) with { Position = id }).ToArray();

    [Fact]
    public async Task A_second_look_sends_nothing_and_a_restart_remembers()
    {
        var (m, posts, saves) = (new JournalMemory(), new List<JsonObject>(), 0);
        Task<bool> Look(JournalMemory memory) => new JournalRun(memory, () => saves++).SendAsync("k", 9, "GBP", Three(), Channels, b => { posts.Add(b); return Task.CompletedTask; }, () => true);
        Assert.True(await Look(m));
        Assert.True(await Look(m));
        Assert.True(await Look(JournalMemory.FromJson(m.ToJson())));
        Assert.Equal((1, 1), (posts.Count, saves));
        Assert.Equal((9, "GBP", 3), (J.L(posts[0], "account"), J.S(posts[0], "currency"), J.List(posts[0], "trades").Count));
    }

    [Fact]
    public async Task One_refused_trade_does_not_hold_back_the_rest()
    {
        var (m, took) = (new JournalMemory(), new List<long>());
        Task Send(JsonObject b)
        {
            var ids = J.List(b, "trades").Select(t => J.L(t, "ticket")).ToList();
            if (ids.Contains(2)) throw new HubError(400, "ticket 2: lots must be between 0 and 10000");
            took.AddRange(ids);
            return Task.CompletedTask;
        }
        Assert.True(await new JournalRun(m, () => { }).SendAsync("k", 9, "GBP", Three(), Channels, Send, () => true));
        Assert.Equal(new long[] { 1, 3 }, took);
        await new JournalRun(m, () => { }).SendAsync("k", 9, "GBP", Three(), Channels, Send, () => true);
        Assert.Equal(2, took.Count);
    }

    [Fact]
    public async Task Nothing_counts_as_sent_until_the_hub_has_it_or_once_somebody_else_signs_in()
    {
        var m = new JournalMemory();
        await Assert.ThrowsAsync<HubError>(() => new JournalRun(m, () => { }).SendAsync("k", 9, "GBP", Three(), Channels, _ => throw new HubError(503, "busy"), () => true));
        Assert.False(await new JournalRun(m, () => { }).SendAsync("k", 9, "GBP", Three(), Channels, _ => throw new InvalidOperationException("sent"), () => false));
        Assert.Empty(m.SentFor("k"));
    }

    /// <summary>Against a hub of its own, never a live one: set JOURNAL_TEST_HUB, _TENANT, _EMAIL and _PASSWORD.</summary>
    [Fact]
    public async Task A_real_hub_takes_it_once()
    {
        if (Environment.GetEnvironmentVariable("JOURNAL_TEST_HUB") is not { Length: > 0 } url) return;
        string Env(string k) => Environment.GetEnvironmentVariable("JOURNAL_TEST_" + k)!;
        var client = new HubClient(url);
        var tokens = (await client.LoginAsync(Env("TENANT"), Env("EMAIL"), Env("PASSWORD"), "test")).Tokens!;
        using var http = new HttpClient();
        http.DefaultRequestHeaders.Authorization = new("Bearer", tokens.AccessToken);
        async Task Send(JsonObject b)
        {
            var r = await http.PostAsync(url + "/v1/me/journal/sync", new StringContent(b.ToJsonString(), System.Text.Encoding.UTF8, "application/json"));
            var text = await r.Content.ReadAsStringAsync();
            if (!r.IsSuccessStatusCode) throw new HubError((int)r.StatusCode, HubClient.ErrorText(text, (int)r.StatusCode));
        }
        var bad = Three()[0] with { Position = 7, Symbol = new string('X', 80) };
        for (var i = 0; i < 2; i++) // a second device with no memory of the first
            Assert.True(await new JournalRun(new JournalMemory(), () => { }).SendAsync("k", 9, "GBP", Three().Append(bad), Channels, Send, () => true));
        var list = J.List(JsonNode.Parse(await http.GetStringAsync(url + "/v1/me/journal")), "entries");
        Assert.Equal(new long[] { 1, 2, 3 }, list.Select(e => J.L(e, "ticket")).Order());
        Assert.All(list, e => Assert.Equal((9.0, "manual"), (J.D(e, "profit"), J.S(e, "origin"))));
    }
}
