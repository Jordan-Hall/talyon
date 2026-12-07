using System.Text;
using System.Text.Json;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One candle. <see cref="Time"/> is when it opened, in unix seconds.</summary>
public readonly record struct Bar(long Time, double Open, double High, double Low, double Close, double Volume = 0);

/// <summary>A live price for one market.</summary>
public readonly record struct Quote(string Symbol, double Bid, double Ask, long UpdatedMs, string Note = "")
{
    /// <summary>How long a price from the public feed counts as live, as on the hub.</summary>
    public const long LiveForMs = 5 * 60_000;

    /// <summary>Whether this price is recent enough to show as the market's price now.</summary>
    public bool IsLive(long nowMs) => nowMs - UpdatedMs <= LiveForMs;

    public double Mid => (Bid + Ask) / 2.0;
}

/// <summary>One server-sent event: its name ("snapshot", "tick") and its data.</summary>
public readonly record struct SseEvent(string Name, string Data);

/// <summary>
/// Reads the platform's public, read-only market endpoints (the ones the
/// website's free chart uses): /v1/public/market/bars, /quotes and the /ticks
/// stream. Anything malformed is skipped, never thrown.
/// </summary>
public static class PublicFeedParser
{
    /// <summary>Candles, oldest first, one per open time (the later copy wins).</summary>
    public static List<Bar> ParseBars(string? json)
    {
        var byTime = new SortedDictionary<long, Bar>();
        if (string.IsNullOrWhiteSpace(json)) return new List<Bar>();
        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            if (root.ValueKind == JsonValueKind.Object && root.TryGetProperty("bars", out var inner)) root = inner;
            if (root.ValueKind != JsonValueKind.Array) return new List<Bar>();
            foreach (var row in root.EnumerateArray())
            {
                if (row.ValueKind != JsonValueKind.Object) continue;
                if (!row.TryGetProperty("time", out var t) || t.ValueKind != JsonValueKind.Number || !t.TryGetInt64(out var time)) continue;
                if (!Price(row, "open", out var o) || !Price(row, "high", out var h) || !Price(row, "low", out var l) || !Price(row, "close", out var c)) continue;
                byTime[time] = new Bar(time, o, h, l, c, Price(row, "volume", out var v) ? v : 0);
            }
        }
        catch (JsonException)
        {
            return new List<Bar>();
        }
        return byTime.Values.ToList();
    }

    /// <summary>The markets in a quotes snapshot, in the order the feed lists them.</summary>
    public static List<Quote> ParseQuotes(string? json)
    {
        var quotes = new List<Quote>();
        if (string.IsNullOrWhiteSpace(json)) return quotes;
        try
        {
            using var doc = JsonDocument.Parse(json);
            if (doc.RootElement.ValueKind != JsonValueKind.Object) return quotes;
            if (!doc.RootElement.TryGetProperty("symbols", out var arr) || arr.ValueKind != JsonValueKind.Array) return quotes;
            foreach (var row in arr.EnumerateArray())
            {
                if (ReadQuote(row) is { } q) quotes.Add(q);
            }
        }
        catch (JsonException)
        {
            quotes.Clear();
        }
        return quotes;
    }

    /// <summary>One tick from the stream, or null when it is not a usable price.</summary>
    public static Quote? ParseTick(string? json)
    {
        if (string.IsNullOrWhiteSpace(json)) return null;
        try
        {
            using var doc = JsonDocument.Parse(json);
            return ReadQuote(doc.RootElement);
        }
        catch (JsonException)
        {
            return null;
        }
    }

    private static Quote? ReadQuote(JsonElement row)
    {
        if (row.ValueKind != JsonValueKind.Object) return null;
        if (!row.TryGetProperty("symbol", out var s) || s.ValueKind != JsonValueKind.String) return null;
        var symbol = (s.GetString() ?? "").Trim().ToUpperInvariant();
        if (symbol.Length == 0) return null;
        if (!Price(row, "bid", out var bid) || !Price(row, "ask", out var ask)) return null;
        // A price that can't say when it was made can't be shown as current.
        if (!row.TryGetProperty("updated_ms", out var u) || u.ValueKind != JsonValueKind.Number || !u.TryGetInt64(out var ms) || ms <= 0) return null;
        var note = row.TryGetProperty("note", out var n) && n.ValueKind == JsonValueKind.String ? n.GetString() ?? "" : "";
        return new Quote(symbol, bid, ask, ms, note);
    }

    private static bool Price(JsonElement row, string name, out double value)
    {
        value = 0;
        return row.TryGetProperty(name, out var e) && e.ValueKind == JsonValueKind.Number && e.TryGetDouble(out value)
               && double.IsFinite(value) && value > 0;
    }
}

/// <summary>Turns the lines of a server-sent event stream into events.</summary>
public sealed class SseReader
{
    private string _name = "";
    private readonly StringBuilder _data = new();
    private bool _hasData;

    /// <summary>Feed one line (without its line ending). Returns an event when a blank line completes one.</summary>
    public SseEvent? PushLine(string line)
    {
        if (line.Length == 0)
        {
            if (!_hasData)
            {
                _name = "";
                return null;
            }
            var ev = new SseEvent(_name.Length == 0 ? "message" : _name, _data.ToString());
            _name = "";
            _data.Clear();
            _hasData = false;
            return ev;
        }
        if (line[0] == ':') return null; // a comment, used as a keep-alive
        var colon = line.IndexOf(':');
        var field = colon < 0 ? line : line[..colon];
        var value = colon < 0 ? "" : line[(colon + 1)..];
        if (value.StartsWith(' ')) value = value[1..];
        switch (field)
        {
            case "event":
                _name = value;
                break;
            case "data":
                if (_hasData) _data.Append('\n');
                _data.Append(value);
                _hasData = true;
                break;
        }
        return null;
    }
}

/// <summary>The timeframes the desktop chart offers on the public feed.</summary>
public static class Timeframes
{
    public const string Default = "M15";

    public static readonly IReadOnlyList<string> All = new[] { "M1", "M5", "M15", "M30", "H1", "H4", "D1" };

    /// <summary>Seconds in one candle; an unknown name reads as the default.</summary>
    public static long Seconds(string timeframe) => timeframe.Trim().ToUpperInvariant() switch
    {
        "M1" => 60,
        "M5" => 300,
        "M15" => 900,
        "M30" => 1800,
        "H1" => 3600,
        "H4" => 14_400,
        "D1" => 86_400,
        _ => 900,
    };

    public static bool IsKnown(string? timeframe) =>
        timeframe is not null && All.Contains(timeframe.Trim().ToUpperInvariant());

    /// <summary>"15 minutes", "4 hours", "1 day": for screen readers and tooltips.</summary>
    public static string Spoken(string timeframe)
    {
        var seconds = Seconds(timeframe);
        var (n, unit) = seconds >= 86_400 ? (seconds / 86_400, "day") : seconds >= 3600 ? (seconds / 3600, "hour") : (seconds / 60, "minute");
        return n == 1 ? $"1 {unit}" : $"{n} {unit}s";
    }
}

/// <summary>Keeps the forming candle up to date from live prices.</summary>
public static class LiveBars
{
    /// <summary>
    /// Applies one live price: inside the last candle's period it moves that
    /// candle's high, low and close; in a later period it opens a new candle.
    /// With no history yet it does nothing.
    /// </summary>
    public static void ApplyTick(List<Bar> bars, long timeframeSeconds, double price, long timeMs)
    {
        if (bars.Count == 0 || timeframeSeconds <= 0 || !double.IsFinite(price) || price <= 0) return;
        var last = bars[^1];
        var bucket = timeMs / 1000 / timeframeSeconds * timeframeSeconds;
        if (bucket > last.Time)
        {
            bars.Add(new Bar(bucket, price, price, price, price));
            return;
        }
        bars[^1] = last with { High = Math.Max(last.High, price), Low = Math.Min(last.Low, price), Close = price };
    }
}
