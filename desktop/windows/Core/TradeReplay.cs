using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace Kedge.Desktop.Windows.Core;

public enum MarkKind { Signal, Entry, Part, Exit }

/// <summary>Something that happened to a trade: when, and at what price where one is known.</summary>
public sealed record TradeMark(MarkKind Kind, long Time, double? Price, double Volume);

/// <summary>
/// One trade looked at again on the chart: the same rules as the website and
/// the phone (web/src/trading/trade-replay.ts). Times are unix seconds.
/// </summary>
public sealed partial record TradeReview(string Symbol, bool Buy, long OpenTime, long CloseTime, double Entry, double? Exit, double? Stop,
    IReadOnlyList<double> Targets, IReadOnlyList<TradeMark> Marks, double? Net)
{
    [GeneratedRegex(@"\[(sl|tp)\s+([0-9]+(?:\.[0-9]+)?)")]
    private static partial Regex Stamp();
    [GeneratedRegex(@"^(.*\S)\s+(\d+)$")]
    private static partial Regex Message();

    public string Title => $"{(Buy ? "▲ Buy" : "▼ Sell")} {MarketNames.Friendly(EngineSnapshot.Plain(Symbol))}";

    private static double Weighted(IReadOnlyList<Deal> rows)
    {
        var volume = rows.Sum(d => d.Volume);
        return volume > 0 ? rows.Sum(d => d.Price * d.Volume) / volume : rows[^1].Price;
    }

    /// <summary>
    /// From one position's deals: every "in" is an entry, every "out" before the
    /// last a part closed, the last the exit. The stop or target is known only
    /// where the broker stamped the closing deal "[sl 2640.5]" or "[tp 2660]".
    /// </summary>
    public static TradeReview? FromDeals(IEnumerable<Deal> deals, long? signal = null)
    {
        var sorted = deals.OrderBy(d => d.Time).ToList();
        var ins = sorted.Where(d => d.Entry is "in" or "in_out" or "inout").ToList();
        var outs = sorted.Where(d => d.Entry is "out" or "in_out" or "inout" or "out_by").ToList();
        if (ins.Count == 0) return null;
        var marks = new List<TradeMark>();
        if (signal is { } at) marks.Add(new(MarkKind.Signal, at, null, 0));
        marks.AddRange(ins.Select(d => new TradeMark(MarkKind.Entry, d.Time, d.Price, d.Volume)));
        marks.AddRange(outs.Select((d, i) => new TradeMark(i == outs.Count - 1 ? MarkKind.Exit : MarkKind.Part, d.Time, d.Price, d.Volume)));
        double? stop = null;
        var targets = new List<double>();
        foreach (var d in outs) ReadStamp(d.Comment, ref stop, targets);
        return new(ins[0].Symbol, ins[0].Side == "buy", ins[0].Time, (outs.Count > 0 ? outs : ins)[^1].Time, Weighted(ins), outs.Count > 0 ? Weighted(outs) : null,
            stop, targets, marks, outs.Count > 0 ? sorted.Sum(d => d.Profit + d.Swap + d.Commission) : null);
    }

    /// <summary>From a journal entry. One without an opening price cannot be shown. One still open runs to <paramref name="now"/>.</summary>
    public static TradeReview? FromJournal(JsonObject e, long now, long? signal = null)
    {
        var (symbol, opened) = (J.S(e, "symbol"), J.L(e, "opened_ms") / 1000);
        if (symbol.Trim().Length == 0 || opened <= 0 || J.N(e, "open_price") is not { } price) return null;
        long? close = J.L(e, "closed_ms") / 1000 is var c && c >= opened ? c : null;
        var marks = new List<TradeMark>();
        if (signal is { } at) marks.Add(new(MarkKind.Signal, at, null, 0));
        var stop = J.N(e, "stop_loss") is > 0 and { } sl ? sl : (double?)null;
        var targets = new List<double>();
        if (J.N(e, "take_profit") is > 0 and { } tp) targets.Add(tp);
        var deals = J.List(e, "deals").OrderBy(d => J.L(d, "time_ms")).ToList();
        if (deals.Any(d => J.S(d, "type") == "in"))
        {
            // The deals say when it opened, when each part closed, and when the rest did.
            foreach (var d in deals)
            {
                MarkKind? kind = J.S(d, "type") switch { "in" => MarkKind.Entry, "partial" => MarkKind.Part, "out" => MarkKind.Exit, _ => null };
                if (kind is { } k) marks.Add(new(k, J.L(d, "time_ms") / 1000, J.D(d, "price"), J.D(d, "volume")));
                if (kind != MarkKind.Entry) ReadStamp(J.S(d, "comment"), ref stop, targets);
            }
        }
        else
        {
            marks.Add(new(MarkKind.Entry, opened, price, 0));
            if (close is { } end) marks.Add(new(MarkKind.Exit, end, J.N(e, "close_price"), 0));
        }
        return new(symbol, !J.S(e, "side").StartsWith("sell", StringComparison.OrdinalIgnoreCase), opened, close ?? Math.Max(opened, now), price,
            close is null ? null : J.N(e, "close_price"), stop, targets, marks, J.N(e, "profit"));
    }

    private static void ReadStamp(string comment, ref double? stop, List<double> targets)
    {
        if (Stamp().Match(comment.ToLowerInvariant()) is not { Success: true } m) return;
        if (!double.TryParse(m.Groups[2].Value, NumberStyles.Float, CultureInfo.InvariantCulture, out var level) || !double.IsFinite(level)) return;
        if (m.Groups[1].Value == "sl") stop ??= level;
        else if (!targets.Contains(level)) targets.Add(level);
    }

    /// <summary>True when an opening comment may name the message it came from ("Omegas Pulses 4203").</summary>
    public static bool NamesMessage(string comment) => Message().IsMatch(comment.Trim());

    /// <summary>When the message behind a trade was sent, from the engine's own list of signals, or null when it is not in it.</summary>
    public static long? SignalTime(string comment, JsonNode? history)
    {
        if (Message().Match(comment.Trim()) is not { Success: true } m || !long.TryParse(m.Groups[2].Value, NumberStyles.None, CultureInfo.InvariantCulture, out var id)) return null;
        foreach (var row in history as JsonArray ?? new JsonArray())
        {
            if (J.O(row, "message") is not { } message || message["message_id"] is null || J.L(message, "message_id") != id) continue;
            if (J.S(message, "channel") is { Length: > 0 } channel && channel != m.Groups[1].Value) continue;
            if (J.L(message, "at_ms") is > 0 and var at) return at / 1000;
        }
        return null;
    }
}

/// <summary>Which candles a review reads.</summary>
/// <param name="Before">Candles strictly before this time.</param>
/// <param name="From">The first candle playing reveals from.</param>
/// <param name="Truncated">The trade is too long for this timeframe: its start is cut off.</param>
public sealed record ReviewWindow(string Timeframe, int Seconds, long Before, int Count, long From, bool Truncated)
{
    public const int WarmUp = 150, Lead = 40, Tail = 30, MostBars = 2000, SpanTarget = 120;
    public static readonly (string Name, int Seconds)[] Timeframes = { ("M1", 60), ("M5", 300), ("M15", 900), ("H1", 3600) };

    /// <summary>The smallest candles the trade fits on.</summary>
    public static string TimeframeFor(long open, long close)
    {
        var held = Math.Max(0, close - open);
        foreach (var (name, seconds) in Timeframes) if (held / seconds <= SpanTarget) return name;
        return "H1";
    }

    public static ReviewWindow Of(string timeframe, long open, long close)
    {
        var tf = Timeframes.First(t => t.Name == timeframe).Seconds;
        var (openBar, closeBar) = (open / tf * tf, Math.Max(open, close) / tf * tf);
        var span = (closeBar - openBar) / tf + 1;
        return new(timeframe, tf, closeBar + (Tail + 1) * tf, (int)Math.Min(WarmUp + span + Tail, MostBars), openBar - Lead * tf, span + Tail > MostBars);
    }
}

/// <summary>A mark on the candle it falls in.</summary>
public sealed record PlacedMark(TradeMark Mark, int Index);

/// <summary>A part of the trade to go to. <paramref name="Cursor"/> is how many candles are shown there.</summary>
public sealed record ReviewStep(string Id, string Label, int Cursor);

public static class ReviewCandles
{
    /// <summary>One candle per time, oldest first, with wicks that cover their body.</summary>
    public static List<Bar> Clean(IEnumerable<Bar> bars, long before = long.MaxValue)
    {
        var byTime = new SortedDictionary<long, Bar>();
        foreach (var b in bars)
        {
            var prices = new[] { b.Open, b.High, b.Low, b.Close };
            if (b.Time <= 0 || b.Time >= before || prices.Any(p => !double.IsFinite(p) || p <= 0)) continue;
            byTime[b.Time] = b with { High = prices.Max(), Low = prices.Min() };
        }
        return byTime.Values.ToList();
    }

    /// <summary>The candle a time falls in: the last that opened at or before it. Null off either end.</summary>
    public static int? At(IReadOnlyList<Bar> bars, long time, int seconds)
    {
        if (bars.Count == 0 || time < bars[0].Time || time >= bars[^1].Time + seconds) return null;
        var (lo, hi) = (0, bars.Count - 1);
        while (lo < hi)
        {
            var mid = (lo + hi + 1) / 2;
            if (bars[mid].Time <= time) lo = mid; else hi = mid - 1;
        }
        return lo;
    }

    public static List<PlacedMark> Place(IEnumerable<TradeMark> marks, IReadOnlyList<Bar> bars, int seconds) =>
        marks.Select(m => At(bars, m.Time, seconds) is { } i ? new PlacedMark(m, i) : null).OfType<PlacedMark>().ToList();

    /// <summary>The parts this trade has: an open one has no exit, and one that closed on the last candle nothing after it.</summary>
    public static List<ReviewStep> Steps(int entry, int? exit, int total)
    {
        var steps = new List<ReviewStep> { new("before", "Before", Math.Max(1, entry)), new("entry", "Entry", entry + 1) };
        if (exit is { } x) steps.Add(new("exit", "Exit", x + 1));
        if (total > (exit ?? entry) + 1) steps.Add(new("after", exit is null ? "Now" : "After", total));
        return steps;
    }

    public static ReviewStep? StepAt(IReadOnlyList<ReviewStep> steps, int cursor) => steps.LastOrDefault(s => cursor >= s.Cursor) ?? steps.FirstOrDefault();

    private const int Pad = 12, Follow = 56;

    /// <summary>
    /// What the chart shows, in candles. Everything revealed is framed as a
    /// trade, from a little before its entry to a little after its exit;
    /// anything else follows the newest candle.
    /// </summary>
    /// <param name="span">The width in use, or null to choose one.</param>
    public static (double From, double To) Frame(int cursor, int total, int? entry, int? exit, double? span = null)
    {
        var whole = cursor == total && entry is not null;
        var last = whole ? Math.Min(cursor - 1, (exit ?? cursor - 1) + Pad) : cursor - 1;
        var to = last + (whole && last < cursor - 1 ? 2 : Pad);
        return (Math.Max(-2, whole ? Math.Min(entry!.Value - Pad, to - 24) : to - (span is { } s ? Math.Clamp(s, 24, 140) : Follow)), to);
    }
}

/// <summary>How many candles are shown (1 to <paramref name="Total"/>), whether it plays and how fast.</summary>
public sealed record Replay(int Total, int Start, int Cursor, bool Playing = false, int Speed = 1)
{
    public static readonly int[] Speeds = { 1, 2, 5, 10 };

    /// <summary>
    /// It opens with everything shown, the finished trade marked up. Playing starts
    /// again from <paramref name="from"/>, with the candles before it already there.
    /// </summary>
    public static Replay Over(IReadOnlyList<Bar> bars, long from)
    {
        if (bars.Count == 0) throw new ArgumentException("A replay needs at least one candle.");
        var start = 0;
        while (start < bars.Count && bars[start].Time < from) start++;
        return new(bars.Count, Math.Clamp(start, 1, bars.Count), bars.Count);
    }

    public double IntervalMs => 1000.0 / Speed;
    public Replay Play() => Cursor >= Total ? this with { Cursor = Start, Playing = true } : this with { Playing = true };
    public Replay Pause() => this with { Playing = false };
    public Replay Toggle() => Playing ? Pause() : Play();
    public Replay Tick() => !Playing ? this : Cursor + 1 >= Total ? this with { Cursor = Total, Playing = false } : this with { Cursor = Cursor + 1 };
    public Replay Step(int by) => this with { Cursor = Math.Clamp(Cursor + Math.Sign(by), 1, Total), Playing = false };
    public Replay Scrub(double to) => double.IsNaN(to) ? this : this with { Cursor = (int)Math.Clamp(Math.Round(to, MidpointRounding.AwayFromZero), 1, Total) };
    public Replay At(int speed) => Speeds.Contains(speed) ? this with { Speed = speed } : this;
    public Replay ShowAll() => this with { Cursor = Total, Playing = false };
    public Replay Restart() => this with { Cursor = Start, Playing = false };
}

/// <summary>A swing, break or order block the engine found (crates/talyon-core/src/market_structure.rs).</summary>
public sealed record StructureEvent(string Kind, bool Up, int KnownAt);

/// <summary>One of the few marks that explain this trade (market_review.rs).</summary>
/// <param name="KnownAt">The candle whose close made it known: it is never shown before that.</param>
/// <param name="Until">The candle that took or broke it.</param>
public sealed record FocusMark(string Kind, bool Up, int Index, int KnownAt, int? Until, double Price, string Label, string Caption);

public sealed record ReviewStructure(IReadOnlyList<StructureEvent> Events, IReadOnlyList<FocusMark> Focus, string? Problem = null)
{
    private const int MostShown = 5, FadeCandles = 3;

    public static ReviewStructure Missing(string why) => new(Array.Empty<StructureEvent>(), Array.Empty<FocusMark>(), $"Market structure is not available: {why}");

    public static string Request(IReadOnlyList<Bar> bars, TradeReview t, int entry, int? exit, int digits)
    {
        var trade = new JsonObject { ["buy"] = t.Buy, ["entry_index"] = entry, ["entry"] = t.Entry, ["digits"] = Math.Clamp(digits, 0, 8) };
        if (exit is { } x) trade["exit_index"] = x;
        return new JsonObject
        {
            ["bars"] = new JsonArray(bars.Select(b => (JsonNode?)new JsonObject { ["time"] = b.Time, ["open"] = b.Open, ["high"] = b.High, ["low"] = b.Low, ["close"] = b.Close }).ToArray()),
            ["trade"] = trade,
        }.ToJsonString();
    }

    public static ReviewStructure Read(string json, int count)
    {
        JsonNode? o;
        try { o = JsonNode.Parse(json); }
        catch (JsonException) { return Missing("the answer could not be read."); }
        if (!J.B(o, "ok")) return Missing(J.S(o, "error") is { Length: > 0 } why ? why : "no reason was given.");
        bool On(JsonNode n) => J.L(n, "known_at") >= 0 && J.L(n, "known_at") < count && J.L(n, "index") >= 0 && J.L(n, "index") < count;
        static bool Up(JsonNode n) => J.S(n, "direction") == "bullish";
        return new(J.List(o, "events").Where(On).Select(e => new StructureEvent(J.S(e, "kind"), Up(e), (int)J.L(e, "known_at"))).ToList(),
            J.List(o, "focus").Where(On).Select(f => new FocusMark(J.S(f, "kind"), Up(f), (int)J.L(f, "index"), (int)J.L(f, "known_at"),
                J.N(f, "until") is { } u ? (int)u : null, J.D(f, "price"), J.S(f, "label"), J.S(f, "caption").Replace(" — ", ": "))).ToList());
    }

    /// <summary>The marks known once this many candles had closed. One that was taken stays a few candles, then goes.</summary>
    public List<(FocusMark Mark, bool Taken)> Shown(int cursor)
    {
        var live = Focus.Where(f => f.KnownAt < cursor).Select(f => (Mark: f, Taken: f.Until < cursor))
            .Where(f => !f.Taken || cursor - 1 - f.Mark.Until < FadeCandles).ToList();
        while (live.Count > MostShown)
        {
            var drop = live.FindIndex(f => f.Taken);
            if (drop < 0) drop = live.FindIndex(f => f.Mark.Kind is "bos" or "choch" or "sweep");
            live.RemoveAt(Math.Max(0, drop));
        }
        return live;
    }

    /// <summary>What the newest candle made known, in words, or empty.</summary>
    public string Arrived(int cursor) => Focus.LastOrDefault(f => f.KnownAt == cursor - 1)?.Caption ?? "";
}

/// <summary>A set-up in the same window that ran, outside the trade itself.</summary>
public sealed record OtherSetup(int Index, long Time, bool Up, double Price, double Ran, string Label);

/// <summary>
/// What a finished trade teaches (web/src/trading/replay-learning.ts), its
/// distances always in the market's own decimals.
/// </summary>
public sealed record Lesson(double Against, double Best, double Kept, double Left, double Avoided, bool StopHunt, string Words, string More, IReadOnlyList<OtherSetup> Others)
{
    private static double Range(IReadOnlyList<Bar> bars, int end)
    {
        var from = Math.Max(0, end - 13);
        var sum = 0.0;
        for (var i = from; i <= end; i++)
        {
            var before = i > 0 ? bars[i - 1].Close : bars[i].Open;
            sum += Math.Max(bars[i].High - bars[i].Low, Math.Max(Math.Abs(bars[i].High - before), Math.Abs(bars[i].Low - before)));
        }
        return Math.Max(1e-6, sum / (end - from + 1));
    }

    public static Lesson? Of(IReadOnlyList<Bar> bars, TradeReview t, int? entryAt, int? exitAt, IReadOnlyList<StructureEvent> events, int digits)
    {
        if (entryAt is not { } entry || entry < 0 || entry >= bars.Count) return null;
        var end = exitAt is { } x && x >= entry ? Math.Min(x, bars.Count - 1) : bars.Count - 1;
        var exit = t.Exit ?? bars[end].Close;
        double Gain(Bar b, double at) => Math.Max(0, t.Buy ? b.High - at : at - b.Low);
        double Loss(Bar b, double at) => Math.Max(0, t.Buy ? at - b.Low : b.High - at);
        double Most(int from, int to, Func<Bar, double> far)
        {
            var most = 0.0;
            for (var i = from; i <= to; i++) most = Math.Max(most, far(bars[i]));
            return most;
        }
        var (against, best) = (Most(entry, end, b => Loss(b, t.Entry)), Most(entry, end, b => Gain(b, t.Entry)));
        var made = t.Buy ? exit - t.Entry : t.Entry - exit;
        var kept = best > 1e-9 ? Math.Clamp(made / best * 100, 0, 100) : 0;
        var after = Math.Min(bars.Count - 1, end + 30);
        var (left, avoided, back) = (Most(end + 1, after, b => Gain(b, exit)), Most(end + 1, after, b => Loss(b, exit)), Most(end + 1, after, b => Gain(b, t.Entry)));
        var atr = Range(bars, end);
        var lost = t.Net is { } net ? net < 0 : made < 0;
        var hunt = lost && back >= Math.Max(atr * 1.2, against * 1.25);

        var others = new List<OtherSetup>();
        foreach (var e in events)
        {
            if (e.Kind is not ("bos" or "choch" or "order_block")) continue;
            var i = e.KnownAt;
            if (i < 0 || i >= bars.Count - 4 || i >= Math.Max(0, entry - 2) && i <= end + 1) continue;
            var from = bars[i].Close;
            var ran = Most(i + 1, Math.Min(bars.Count - 1, i + 15), b => e.Up ? b.High - from : from - b.Low);
            if (ran >= atr * 1.5)
                others.Add(new(i, bars[i].Time, e.Up, from, ran, $"{(e.Up ? "▲ Buy" : "▼ Sell")}, {e.Kind switch { "bos" => "break of structure", "choch" => "change of character", _ => "order block" }}"));
        }

        string Far(double v) => PriceAxis.FormatPrice(v, digits);
        var share = $"{Math.Round(kept, MidpointRounding.AwayFromZero).ToString("0", CultureInfo.InvariantCulture)}%";
        var words =
            hunt ? $"You were taken out at a loss, then price went {Far(back)} your way. A wider stop, or waiting for the sweep first, could have kept you in."
            : !lost && left > Math.Max(atr * 1.2, Math.Abs(made) * 0.6) ? $"Price ran {Far(left)} further your way after you got out. Leaving part of the trade on with a trailing stop would have caught some of it."
            : !lost && avoided > atr ? $"Good exit. You kept {share} of the best move, then price turned {Far(avoided)} against you."
            : lost && best >= atr * 1.2 ? $"This trade was {Far(best)} in profit before it lost. Moving the stop to breakeven on the way would have protected it."
            : $"It went {Far(best)} your way at best and {Far(against)} against you.{(lost ? "" : $" You kept {share} of the best move.")}";
        var more = $"Furthest against you {Far(against)}, furthest your way {Far(best)}. You kept {share} of the best move.{(left > 0 ? $" It ran {Far(left)} further after you got out." : "")}";
        return new(against, best, kept, left, avoided, hunt, words, more, others.OrderByDescending(o => o.Ran).Take(3).ToList());
    }
}

/// <summary>The replay's own marks on the chart, from what was known at the cursor and nothing later.</summary>
public static class ReplayMarks
{
    public static List<DrawnStudy> Draw(IReadOnlyList<Bar> bars, int cursor, TradeReview t, IReadOnlyList<PlacedMark> placed, ReviewStructure? structure, int digits, ChartColours c)
    {
        var marks = new List<ScriptMark>();
        var segments = new List<ScriptSegment>();
        var last = Math.Min(cursor, bars.Count) - 1;
        if (last < 0) return new();
        // The trade itself first, so its own names keep their place.
        foreach (var p in placed.Where(p => p.Index <= last))
        {
            var (m, b) = (p.Mark, bars[p.Index]);
            var words = m.Kind + (m.Price is { } price ? " " + PriceAxis.FormatPrice(price, digits) : "");
            // The way it went in, and the other way out of it.
            var up = m.Kind == MarkKind.Entry ? t.Buy : !t.Buy;
            marks.Add(m.Kind == MarkKind.Signal ? new(p.Index, b.High, null, -1, words, c.Text) : new(p.Index, up ? b.Low : b.High, up, up ? 1 : -1, words, c.Text));
        }
        foreach (var (f, taken) in structure?.Shown(cursor) ?? new())
        {
            var colour = f.Kind switch { "bos" or "choch" => f.Up ? c.Up : c.Down, "support" => c.Up, "resistance" => c.Down, _ => c.LevelDay };
            if (taken) colour = Argb.WithAlpha(colour, 0.4);
            var end = f.Kind is "bos" or "choch" or "sweep" ? f.KnownAt : f.Until is { } u && u <= last ? u : last;
            segments.Add(new(bars[f.Index].Time, f.Price, bars[end].Time, f.Price, colour, 1));
            // Below its line when price is held up by it, above when it is overhead.
            var side = f.Kind switch { "support" => 1, "resistance" => -1, _ => f.Up ? -1 : 1 };
            marks.Add(new(f.Kind is "bos" or "choch" ? (f.Index + end) / 2 : end, f.Price, null, side, taken ? f.Label + " taken" : f.Label, colour, (f.Index, end)));
        }
        return new() { new DrawnStudy { Key = "review", Name = "Trade", Marks = marks, Segments = segments } };
    }

    /// <summary>The trade's own levels, once its entry has been shown.</summary>
    public static List<ChartLine> Lines(TradeReview t, bool entered)
    {
        var lines = new List<ChartLine>();
        if (!entered) return lines;
        lines.Add(new("entry", "entry", t.Entry, "Entry", LineLook.Entry, Buy: t.Buy));
        if (t.Stop is { } stop) lines.Add(new("stop", "sl", stop, "Stop", LineLook.Stop, Buy: t.Buy));
        lines.AddRange(t.Targets.Select((v, i) => new ChartLine("target" + i, "tp", v, "Target", LineLook.Target, Buy: t.Buy)));
        return lines;
    }
}

/// <summary>What closed over a period: which of it is shown, and what it adds up to.</summary>
public sealed record HistoryFilter(string Market = "", string Side = "", string Result = "", string From = "")
{
    public bool Any => this != new HistoryFilter();

    public List<ClosedTrade> Of(IEnumerable<ClosedTrade> trades) => trades.Where(t =>
        (Market.Length == 0 || t.Symbol == Market) && (Side.Length == 0 || t.Buy == (Side == "buy")) &&
        (Result.Length == 0 || (Result == "won" ? t.Net > 0.004 : t.Net < -0.004)) && (From.Length == 0 || TradeSource.Of(t.Comment) == From)).ToList();
}

/// <summary>What placed a trade, from what its opening comment says (Android data/TradeOrigin.kt).</summary>
public static partial class TradeSource
{
    public const string Signals = "Signals", Strategies = "Strategies", Hand = "By hand", Other = "Something else";
    public static readonly string[] All = { Signals, Strategies, Hand, Other };

    [GeneratedRegex(@"^[A-Za-z0-9 -]*[A-Za-z0-9-] [0-9]+$")]
    private static partial Regex Signal();

    public static string Of(string comment)
    {
        var c = comment.Trim();
        var low = c.ToLowerInvariant();
        bool Starts(params string[] with) => with.Any(w => low.StartsWith(w, StringComparison.Ordinal));
        if (Starts("auto", "st:", "layer:", "quality ", "template ", "htf ")) return Strategies;
        if (c.Length == 0 || Starts("mobile", "manual", "oneclick", "re-")) return Hand;
        var core = c.Split('#')[0].Trim();
        if (low.StartsWith("bkt-", StringComparison.Ordinal)) return low.Length > 4 && char.IsAsciiDigit(low[4]) ? Signals : Other;
        return Signal().IsMatch(core) && core[..core.LastIndexOf(' ')].Count(char.IsAsciiLetterOrDigit) >= 4 ? Signals : Other;
    }
}

public sealed record HistorySums(int Count, int Won, int Lost, double Net, double Gained, double Given)
{
    public static HistorySums Of(IReadOnlyCollection<ClosedTrade> t) => new(t.Count, t.Count(x => x.Net > 0.004), t.Count(x => x.Net < -0.004), t.Sum(x => x.Net), t.Where(x => x.Net > 0).Sum(x => x.Net), -t.Where(x => x.Net < 0).Sum(x => x.Net));

    /// <summary>What was won for each 1 lost, or null when nothing was lost.</summary>
    public double? Factor => Given > 0.004 ? Gained / Given : null;

    /// <summary>"12 closed trades in the last month, 7 won (58%)".</summary>
    public string Words(string over) => Count == 0 ? $"No closed trades {over}"
        : $"{Count} closed {(Count == 1 ? "trade" : "trades")} {over}, {Won} won ({Math.Round(Won * 100.0 / Count, MidpointRounding.AwayFromZero):0}%)";

    public static string Csv(IEnumerable<ClosedTrade> trades)
    {
        static string N(double v) => v.ToString("0.########", CultureInfo.InvariantCulture);
        static string Day(long s) => DateTimeOffset.FromUnixTimeSeconds(s).ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture);
        // Text a spreadsheet would run as a formula is kept as text.
        static string T(string s) => "\"" + (s.Length > 0 && s[0] is '=' or '+' or '-' or '@' or '\t' or '\r' ? "'" : "") + s.Replace("\"", "\"\"") + "\"";
        return "Position,Market,Side,Lots,Opened (UTC),Closed (UTC),Entry,Exit,Net,Opened by\r\n" + string.Concat(trades.Select(t =>
            $"{t.Position},{T(t.Symbol)},{(t.Buy ? "Buy" : "Sell")},{N(t.Volume)},{Day(t.OpenTime)},{Day(t.CloseTime)},{N(t.Open)},{N(t.Close)},{t.Net.ToString("0.00", CultureInfo.InvariantCulture)},{T(t.Comment)}\r\n"));
    }
}
