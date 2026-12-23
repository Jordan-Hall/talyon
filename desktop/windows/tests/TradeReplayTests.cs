using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>The website's own cases (web/src/trading/trade-replay.test.ts, replay-learning.test.ts), and distances in each market's decimals.</summary>
public class TradeReplayTests
{
    private static Deal D(long time = 1_000_000, string entry = "in", string side = "buy", double volume = 0.1, double price = 2650, double profit = 0, string comment = "", long position = 7) =>
        new(1, position, time, "XAUUSD", side, entry, volume, price, profit, 0, 0, comment);
    private static List<Bar> At(params long[] times) => times.Select(t => new Bar(t, 1, 1, 1, 1)).ToList();
    private static readonly Replay R = new(10, 4, 4);

    [Fact]
    public void It_plays_one_candle_at_a_time_and_stops_on_the_last()
    {
        var r = R.Play();
        var seen = new List<int>();
        for (var i = 0; i < 20; i++) { r = r.Tick(); seen.Add(r.Cursor); }
        Assert.Equal(new[] { 5, 6, 7, 8, 9, 10 }, seen.Take(6));
        Assert.Equal((10, false), (r.Cursor, r.Playing));
        Assert.Same(r, r.Tick());
        Assert.Same(R, R.Tick());
        Assert.Equal((4, true), (r.Play().Cursor, r.Play().Playing));
        Assert.False(R.Toggle().Toggle().Playing);
    }

    [Fact]
    public void Steps_pause_and_stay_in_range()
    {
        var playing = R with { Playing = true };
        Assert.Equal(R with { Cursor = 5 }, playing.Step(1));
        Assert.Equal(R with { Cursor = 3 }, playing.Step(-1));
        Assert.Equal(1, (R with { Cursor = 1 }).Step(-1).Cursor);
        Assert.Equal(10, (R with { Cursor = 10 }).Step(1).Cursor);
        Assert.Equal((10, 1, 7), (R.Scrub(99).Cursor, R.Scrub(-5).Cursor, R.Scrub(6.6).Cursor));
        Assert.Same(R, R.Scrub(double.NaN));
        Assert.Equal(10, playing.ShowAll().Cursor);
        Assert.Equal(4, (R with { Cursor = 9 }).Restart().Cursor);
        foreach (var s in Replay.Speeds) Assert.Equal((s, 1000.0 / s), (R.At(s).Speed, R.At(s).IntervalMs));
        Assert.Same(R, R.At(3));
    }

    [Fact]
    public void It_opens_with_everything_shown_and_starts_from_its_own_candle()
    {
        var bars = At(100, 200, 300, 400, 500);
        Assert.Equal(new Replay(5, 2, 5), Replay.Over(bars, 300));
        Assert.Equal((1, 5), (Replay.Over(bars, 50).Start, Replay.Over(bars, 9999).Start));
        Assert.Throws<ArgumentException>(() => Replay.Over(At(), 0));
    }

    [Fact]
    public void A_time_is_on_the_candle_that_holds_it()
    {
        var bars = At(600, 660, 720, 780);
        Assert.Equal(new int?[] { 0, 0, 1, 3, null, null }, new long[] { 600, 659, 700, 839, 840, 599 }.Select(t => ReviewCandles.At(bars, t, 60)));
        Assert.Null(ReviewCandles.At(At(), 600, 60));
        // Over a weekend it belongs to the last candle before it.
        Assert.Equal(1, ReviewCandles.At(At(600, 660, 9000), 5000, 60));
        var placed = ReviewCandles.Place(new TradeMark[] { new(MarkKind.Entry, 665, 1, 1), new(MarkKind.Exit, 790, 2, 1), new(MarkKind.Signal, 10, null, 0) }, bars, 60);
        Assert.Equal(new[] { (MarkKind.Entry, 1), (MarkKind.Exit, 3) }, placed.Select(p => (p.Mark.Kind, p.Index)));
    }

    [Fact]
    public void The_smallest_candles_that_fit_and_enough_around_the_trade()
    {
        Assert.Equal(new[] { "M1", "M5", "M5", "M15", "H1", "H1" }, new long[] { 120 * 60, 121 * 60, 10 * 3600, 11 * 3600, 40 * 3600, 9_000_000 }.Select(s => ReviewWindow.TimeframeFor(0, s)));
        Assert.Equal("M1", ReviewWindow.TimeframeFor(500, 100));
        Assert.Equal(new ReviewWindow("M5", 300, 3_003_000 + 31 * 300, 150 + 11 + 30, 3_000_000 - 40 * 300, false), ReviewWindow.Of("M5", 3_000_100, 3_003_100));
        var w = ReviewWindow.Of("M1", 0, 3000 * 60);
        Assert.Equal((2000, true), (w.Count, w.Truncated));
    }

    [Fact]
    public void Deals_say_the_parts_the_exit_and_the_stamped_levels()
    {
        var r = TradeReview.FromDeals(new[]
        {
            D(100, volume: 0.2, comment: "Omegas Pulses 4203"), D(200, "out", "sell", price: 2655, profit: 5), D(300, "out", "sell", price: 2660, profit: 10, comment: "[tp 2660.00]"),
        }, 90)!;
        Assert.Equal(new[] { (MarkKind.Signal, 90L), (MarkKind.Entry, 100L), (MarkKind.Part, 200L), (MarkKind.Exit, 300L) }, r.Marks.Select(m => (m.Kind, m.Time)));
        Assert.Equal((true, 100L, 300L, 2650.0, 2657.5, null, 15.0), (r.Buy, r.OpenTime, r.CloseTime, r.Entry, r.Exit, r.Stop, r.Net));
        Assert.Equal(new[] { 2660.0 }, r.Targets);
        Assert.Null(TradeReview.FromDeals(new[] { D(entry: "out") }));
        Assert.Equal(2640.5, TradeReview.FromDeals(new[] { D(), D(1_000_100, "out", comment: "[SL 2640.5]") })!.Stop);
        Assert.Null(TradeReview.FromDeals(new[] { D() })!.Exit);
    }

    [Fact]
    public void A_journal_entry_is_read_in_seconds_and_from_its_own_deals()
    {
        static JsonObject E(string json) => (JsonObject)JsonNode.Parse(json)!;
        var r = TradeReview.FromJournal(E("""{"symbol":"XAUUSD","side":"sell","opened_ms":1000500,"closed_ms":2000900,"open_price":2650,"close_price":2640,"stop_loss":2660,"take_profit":2630,"profit":10}"""), 9999)!;
        Assert.Equal((false, 1000L, 2000L, 2660.0), (r.Buy, r.OpenTime, r.CloseTime, r.Stop));
        Assert.Equal(new[] { MarkKind.Entry, MarkKind.Exit }, r.Marks.Select(m => m.Kind));
        Assert.Null(TradeReview.FromJournal(E("""{"symbol":"X","side":"buy","opened_ms":1000,"open_price":null}"""), 9999));
        var open = TradeReview.FromJournal(E("""{"symbol":"X","side":"buy","opened_ms":1000000,"closed_ms":null,"open_price":2}"""), 9999)!;
        Assert.Equal((9999L, null, 1), (open.CloseTime, open.Exit, open.Marks.Count));
        var synced = TradeReview.FromJournal(E("""
        {"symbol":"XAUUSD","side":"buy","opened_ms":1000000,"closed_ms":1600000,"open_price":2650,"close_price":2640,"profit":-5,"deals":[
         {"time_ms":1600000,"volume":0.05,"price":2640,"type":"out","comment":"[sl 2640.00]"},{"time_ms":1000000,"volume":0.1,"price":2650,"type":"in","comment":"Omegas Pulses 4203"},
         {"time_ms":1300000,"volume":0.05,"price":2655,"type":"partial","comment":""}]}
        """), 9999)!;
        Assert.Equal(new[] { (MarkKind.Entry, 1000L, 0.1), (MarkKind.Part, 1300L, 0.05), (MarkKind.Exit, 1600L, 0.05) }, synced.Marks.Select(m => (m.Kind, m.Time, m.Volume)));
        Assert.Equal(2640, synced.Stop);
    }

    [Fact]
    public void A_signal_is_found_by_the_number_at_the_end_of_the_comment()
    {
        var history = JsonNode.Parse("""[{"message":{"channel":"Omegas Pulses","message_id":4202,"at_ms":1000000}},{"message":{"channel":"Omegas Pulses","message_id":4203,"at_ms":1789383999000}},{}]""");
        Assert.Equal(1_789_383_999, TradeReview.SignalTime("Omegas Pulses 4203", history));
        Assert.Null(TradeReview.SignalTime("Other Channel 4203", history));
        Assert.Null(TradeReview.SignalTime("AUTO h1_breakout_v1", history));
        Assert.Null(TradeReview.SignalTime("Omegas Pulses 4203", null));
    }

    [Fact]
    public void Candles_are_put_right_before_they_are_used() => Assert.Equal(
        new[] { new Bar(60, 1, 2, 1, 1), new Bar(120, 2, 3, 1, 3) },
        ReviewCandles.Clean(new[] { new Bar(120, 2, 2, 1, 3), new Bar(60, 1, 1, 1, 1), new Bar(60, 1, 2, 1, 1), new Bar(180, double.NaN, 1, 1, 1), new Bar(240, 1, 1, 1, 1) }, 240));

    [Fact]
    public void A_trade_has_only_the_parts_there_are_candles_for()
    {
        static string S(int entry, int? exit, int total) => string.Join(" ", ReviewCandles.Steps(entry, exit, total).Select(s => $"{s.Label}:{s.Cursor}"));
        Assert.Equal("Before:10 Entry:11 Exit:21 After:40", S(10, 20, 40));
        Assert.Equal("Before:10 Entry:11 Exit:40", S(10, 39, 40));
        Assert.Equal("Before:1 Entry:1 Now:5", S(0, null, 5));
        var steps = ReviewCandles.Steps(10, 20, 40);
        Assert.Equal(new[] { "before", "before", "entry", "entry", "exit", "after" }, new[] { 1, 10, 11, 20, 21, 40 }.Select(c => ReviewCandles.StepAt(steps, c)!.Id));
    }

    [Fact]
    public void It_opens_on_the_trade_and_then_follows_the_newest_candle()
    {
        // Entry 150, exit 160, 190 candles: from a little before the entry to a little after the exit.
        Assert.Equal((138.0, 174.0), ReviewCandles.Frame(190, 190, 150, 160));
        Assert.Equal((155.0 + 12 - 56, 167.0), ReviewCandles.Frame(156, 190, 150, 160));
        Assert.Equal(167.0 - 80, ReviewCandles.Frame(156, 190, 150, 160, 80).From);
        Assert.Equal(-2, ReviewCandles.Frame(5, 190, 150, 160).From);
        // One that closed on the last candle keeps room on its right.
        Assert.Equal(161.0 + 12, ReviewCandles.Frame(162, 162, 150, 161).To);
        var v = new ChartViewport();
        v.Show(138, 174);
        Assert.Equal((138.0, 36.0, false), (v.FirstVisible, v.BarsVisible, v.FollowLatest));
        v.Show(5, 5);
        Assert.Equal(138, v.FirstVisible);
    }

    // Twenty flat candles, an entry that dips to 97.2, and then a run to about 118.
    private static List<Bar> Swept(double by = 1, double start = 0)
    {
        double P(double v) => start + v * by;
        var bars = Enumerable.Range(0, 20).Select(i => new Bar(1_700_000_000 + i * 300, P(100), P(101), P(99), P(100), 10)).ToList();
        bars.Add(new(1_700_006_000, P(100), P(100.5), P(99), P(99.2), 12));
        bars.Add(new(1_700_006_300, P(99.2), P(99.5), P(97.2), P(97.5), 20));
        for (var i = 22; i < 35; i++) { var p = 98 + (i - 21) * 1.4; bars.Add(new(1_700_000_000 + i * 300, P(p - 0.5), P(p + 1), P(p - 0.8), P(p), 15)); }
        return bars;
    }
    private static TradeReview T(double entry, double? exit, double? net, bool buy = true) => new("X", buy, 0, 0, entry, exit, null, Array.Empty<double>(), Array.Empty<TradeMark>(), net);

    [Fact]
    public void A_stop_taken_before_the_move_is_named_and_so_is_what_was_missed()
    {
        var l = Lesson.Of(Swept(), T(100, 97.5, -50), 20, 21, new[] { new StructureEvent("bos", true, 24), new StructureEvent("bos", true, 21), new StructureEvent("swing_high", true, 24) }, 2)!;
        Assert.True(l.StopHunt);
        Assert.True(l.Left > 10);
        Assert.Equal("▲ Buy, break of structure", Assert.Single(l.Others).Label);
        Assert.Equal(24, l.Others[0].Index);
        Assert.StartsWith("You were taken out at a loss, then price went 17.20 your way.", l.Words);
        Assert.Null(Lesson.Of(Swept(), T(100, 97.5, -50), null, 21, Array.Empty<StructureEvent>(), 2));
    }

    [Theory]
    // The same shape on three markets: a distance has that market's decimals, never "0.00".
    [InlineData(0.0001, 1.08, 5, "0.00172")]
    [InlineData(0.01, 155, 3, "0.172")]
    [InlineData(1, 2600, 2, "17.20")]
    public void A_distance_has_the_markets_own_decimals(double by, double start, int digits, string far)
    {
        var l = Lesson.Of(Swept(by, start), T(start + 100 * by, start + 97.5 * by, -50), 20, 21, Array.Empty<StructureEvent>(), digits)!;
        Assert.Contains($"price went {far} your way", l.Words);
        Assert.DoesNotContain(" 0.00 ", l.Words + l.More);
    }

    [Fact]
    public void Each_kind_of_trade_has_its_own_lesson()
    {
        static List<Bar> Path(params double[] closes) => closes.Select((c, i) => new Bar(1000 + i * 60, i == 0 ? c : closes[i - 1], Math.Max(c, i == 0 ? c : closes[i - 1]) + 0.5, Math.Min(c, i == 0 ? c : closes[i - 1]) - 0.5, c)).ToList();
        static string W(List<Bar> b, double exit, double net, int to) => Lesson.Of(b, T(100, exit, net), 0, to, Array.Empty<StructureEvent>(), 2)!.Words;
        Assert.StartsWith("Price ran 8.50 further your way", W(Path(100, 101, 102, 106, 110), 102, 5, 2));
        Assert.StartsWith("Good exit. You kept 80% of the best move, then price turned 6.50 against you.", W(Path(100, 101, 102, 100, 96), 102, 5, 2));
        Assert.StartsWith("This trade was 4.50 in profit before it lost.", W(Path(100, 101, 102, 103, 104, 99), 99, -5, 5));
        Assert.Equal("It went 0.50 your way at best and 1.50 against you.", W(Path(100, 99, 99), 99, -5, 2));
        // A sell is the other way round, and with no result known its prices say whether it lost.
        var sell = Lesson.Of(Path(100, 99, 98), T(100, 98, null, buy: false), 0, 2, Array.Empty<StructureEvent>(), 2)!;
        Assert.Equal((2.5, 0.5, 80.0), (sell.Best, sell.Against, sell.Kept));
        Assert.EndsWith("You kept 80% of the best move.", sell.Words);
    }

    [Fact]
    public void Structure_is_shown_only_once_it_was_known()
    {
        var s = ReviewStructure.Read("""
        {"ok":true,"events":[{"kind":"bos","direction":"bullish","index":2,"known_at":4,"price":1,"bottom":1},{"kind":"bos","direction":"bullish","index":2,"known_at":99,"price":1}],
         "focus":[{"kind":"choch","direction":"bearish","index":2,"known_at":4,"until":null,"price":5,"setup":true,"label":"CHoCH ▼","caption":"CHoCH ▼ — sellers took control"},
                  {"kind":"support","direction":"bullish","index":1,"known_at":3,"until":6,"price":4,"setup":true,"label":"Support","caption":"Support"}]}
        """, 20);
        Assert.Null(s.Problem);
        Assert.Single(s.Events);
        Assert.Empty(s.Shown(3));
        Assert.Equal(new[] { "Support" }, s.Shown(4).Select(f => f.Mark.Label));
        Assert.Equal(new[] { ("CHoCH ▼", false), ("Support", true) }, s.Shown(7).Select(f => (f.Mark.Label, f.Taken)));
        Assert.Single(s.Shown(12));
        Assert.Equal(("CHoCH ▼: sellers took control", ""), (s.Arrived(5), s.Arrived(6)));
        Assert.StartsWith("Market structure is not available: too big", ReviewStructure.Read("""{"ok":false,"error":"too big"}""", 1).Problem);
        Assert.NotNull(ReviewStructure.Read("{", 1).Problem);
        var bars = Swept();
        var c = ChartColours.For(true, ChartPalette.ColourBlind);
        var t = T(100, 97.5, -50);
        var placed = new PlacedMark[] { new(new(MarkKind.Entry, 0, 100, 1), 5), new(new(MarkKind.Exit, 0, 97.5, 1), 9) };
        var drawn = Assert.Single(ReplayMarks.Draw(bars, 8, t, placed, s, 2, c));
        Assert.Contains(drawn.Marks, m => m.Text == "Entry 100.00" && m.Up == true);
        Assert.DoesNotContain(drawn.Marks, m => m.Text.StartsWith("Exit"));
        Assert.All(drawn.Segments, x => Assert.True(x.T2 <= bars[7].Time));
        Assert.Contains(ReplayMarks.Draw(bars, 10, t, placed, null, 2, c)[0].Marks, m => m.Text == "Exit 97.50" && m.Up == false);
        Assert.Empty(ReplayMarks.Lines(t, false));
        // No stop was set, so none is drawn.
        Assert.Single(ReplayMarks.Lines(t, true));
        var asked = JsonNode.Parse(ReviewStructure.Request(bars, t, 5, null, 2))!["trade"]!.AsObject();
        Assert.Equal(new[] { "buy", "entry_index", "entry", "digits" }, asked.Select(p => p.Key));
    }

    [Fact]
    public void The_period_the_filters_and_the_file_say_the_same()
    {
        ClosedTrade C(string market, bool buy, double net, string comment = "") => new(1, market, buy, 0.1, 1.1, 1.2, 0, 60, net, comment);
        var all = new[] { C("XAUUSD", true, 30, "Omegas Pulses 4203"), C("EURUSD", false, -10, "AUTO m15"), C("XAUUSD", false, 0, "=1+1") };
        var sums = HistorySums.Of(all);
        Assert.Equal((3, 1, 1, 20.0, 3.0), (sums.Count, sums.Won, sums.Lost, sums.Net, sums.Factor));
        Assert.Equal("3 closed trades in the last month, 1 won (33%)", sums.Words("in the last month"));
        Assert.Equal("1 closed trade today, 1 won (100%)", HistorySums.Of(all[..1]).Words("today"));
        Assert.Equal("No closed trades in the last week", HistorySums.Of(all[..0]).Words("in the last week"));
        Assert.Null(HistorySums.Of(all[..1]).Factor);
        Assert.False(new HistoryFilter().Any);
        Assert.Equal(2, new HistoryFilter(Market: "XAUUSD").Of(all).Count);
        Assert.Equal(-10, Assert.Single(new HistoryFilter(Side: "sell", Result: "lost").Of(all)).Net);
        Assert.Equal(30, Assert.Single(new HistoryFilter(From: TradeSource.Signals).Of(all)).Net);
        Assert.Contains("\"'=1+1\"", HistorySums.Csv(all));
        Assert.Contains("1,\"EURUSD\",Sell,0.1,1970-01-01 00:00:00,1970-01-01 00:01:00,1.1,1.2,-10.00,\"AUTO m15\"", HistorySums.Csv(all));
        Assert.Equal(new[] { "Strategies", "Strategies", "By hand", "By hand", "By hand", "Signals", "Signals", "Something else", "Something else" },
            new[] { "st:12", "layer:9:1", "", "mobile", "re-55", "bkt-1001", "Gold scalps 77", "Other EA v2.1", "ab 7" }.Select(TradeSource.Of));
    }

    [Fact]
    public void Journal_figures_and_lists_are_read_as_typed()
    {
        Assert.Equal(-1250.5, JournalWords.Figure("−1,250.5"));
        Assert.Null(JournalWords.Figure(" "));
        Assert.True(double.IsNaN(JournalWords.Figure("lots")!.Value));
        Assert.Equal(new[] { "London", "A+" }, JournalWords.Split("London, A+ , london,"));
        Assert.NotNull(JournalWords.PictureProblem("a.gif", 1, 0));
        Assert.NotNull(JournalWords.PictureProblem("a.png", 3_000_000, 0));
        Assert.Null(JournalWords.PictureProblem("a.PNG", 1000, 5));
    }
}
