using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>Where price is likely to end up after some hours the market is open (gd-core price_range.rs). On the way it goes further.</summary>
public sealed record PriceRange(int Hours, long At, double Price, double Half50, double Half95)
{
    /// <summary>The ranges in the engine's answer; none when it is off or could not say.</summary>
    public static IReadOnlyList<PriceRange> Read(JsonNode? answer) =>
        !J.B(answer, "on") ? Array.Empty<PriceRange>() : J.List(answer, "ranges")
            .Select(r => new PriceRange((int)J.L(r, "hours"), J.L(r, "at"), J.D(r, "price"), J.D(r, "half_50"), J.D(r, "half_95")))
            .Where(r => r.Hours > 0 && r.Price > 0 && r.Half50 > 0 && r.Half95 >= r.Half50).OrderBy(r => r.Hours).ToList();

    /// <summary>Each range in candles from its start, only where the shorter one has ended.</summary>
    public static IEnumerable<(double From, double To, PriceRange Range)> Boxes(IReadOnlyList<PriceRange> ranges, long candleSeconds)
    {
        var from = 0.0;
        foreach (var r in ranges.OrderBy(r => r.Hours))
        {
            var to = r.Hours * 3600.0 / Math.Max(1, candleSeconds);
            yield return (from, to, r);
            from = to;
        }
    }
}

/// <summary>A plain warning beside a stop (gd-core stop_warning.rs). It never holds an order back.</summary>
public static class StopWarning
{
    public static string Path(string symbol, double distance, int? offset = null) =>
        FormattableString.Invariant($"/stop-check?symbol={Uri.EscapeDataString(symbol)}{(distance > 0 ? FormattableString.Invariant($"&stop={distance}") : "")}&utc_offset_mins={offset ?? UtcOffsetMins}");

    /// <summary>The reader's own clock, in minutes from UTC.</summary>
    public static int UtcOffsetMins => (int)TimeZoneInfo.Local.GetUtcOffset(DateTimeOffset.UtcNow).TotalMinutes;

    /// <summary>A distance to two figures: 9.999 and 10.001 are the same question, or a moving price would ask for ever.</summary>
    public static string About(double distance) => distance > 0 && double.IsFinite(distance) ? distance.ToString("E1", System.Globalization.CultureInfo.InvariantCulture) : "";

    /// <summary>The one line a ticket shows: the most serious the person has not turned off.</summary>
    public static string First(JsonNode? answer, ChartView view) =>
        J.List(answer, "warnings").Where(w => view.Shows("warn_" + J.S(w, "id"))).Select(w => J.S(w, "text")).FirstOrDefault(t => t.Length > 0) ?? "";
}

/// <summary>One more question before an order far larger than usual (gd-core size_question.rs). It never changes a size or refuses one.</summary>
public static class SizeQuestion
{
    /// <summary>What 1-click asks when the engine gave no answer. An order that was looked over goes all the same.</summary>
    public const string Unknown = "The size could not be checked against your usual one.";

    public static string Path(string symbol, double lots) => FormattableString.Invariant($"/size-check?symbol={Uri.EscapeDataString(symbol)}&lots={lots}");

    /// <summary>What to ask, or null: nothing to ask, turned off, or an engine that cannot say.</summary>
    public static string? Of(int status, string body, ChartView view)
    {
        if (status is < 200 or >= 300 || !view.Shows("warn_size")) return null;
        try { return J.S(JsonNode.Parse(body), "question") is { Length: > 0 } q ? q : null; }
        catch (System.Text.Json.JsonException) { return null; }
    }
}
