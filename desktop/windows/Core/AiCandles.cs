using System;
using System.Globalization;
using System.Linq;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>What the on-device AI may be told and may say, the same as the hub and the other apps.</summary>
public static class AiCandles
{
    /// <summary>Said with every risk figure: neither the person's own cap nor their broker's smallest trade is known here.</summary>
    public const string SizeNote = " If your own limit is lower, use that. If your broker's smallest lot would risk more, skip the trade.";

    public static long Seconds(string timeframe) => timeframe switch
    {
        "M1" => 60,
        "M5" => 300,
        "M30" => 1_800,
        "H1" => 3_600,
        "H4" => 14_400,
        "D1" => 86_400,
        "W1" => 604_800,
        "MN1" => 31L * 86_400,
        _ => 900,
    };

    /// <summary>The finished candles. The chart ends with the one still being drawn; the models learned from finished ones.</summary>
    public static JsonArray Closed(JsonArray bars, string timeframe, long nowSec)
    {
        var copy = (JsonArray)bars.DeepClone();
        if (copy.Count > 0 && Time(copy[^1]) + Seconds(timeframe) > nowSec) copy.RemoveAt(copy.Count - 1);
        return copy;
    }

    /// <summary>Why no trade can be called on these candles now, or null.</summary>
    public static string? OldPrices(JsonArray bars, string timeframe, long nowSec)
    {
        if (bars.Count == 0) return null;
        var secs = Seconds(timeframe);
        return nowSec - Time(bars[^1]) > secs + Math.Clamp(2 * secs, 1_800, 21_600)
            ? "The newest candle is old, so the market is closed or its prices have stopped."
            : null;
    }

    /// <summary>Whether the site has a tested model for this market. An unread manifest says nothing.</summary>
    public static bool? Listed(JsonNode? manifest, string market) =>
        manifest?["verified_markets"] is JsonArray list ? list.Any(m => m?.GetValue<string>() == market) : null;

    /// <summary>A headline carries one of these as a whole word: "strategy" is not "rate".</summary>
    public static bool IsHeadline(string text) =>
        text.Length >= 24 && System.Text.RegularExpressions.Regex.IsMatch(
            text,
            @"\b(fed|cpi|eps|fomc|guidance|tariffs?|yields?|inflation|rates?|cfo|earnings|gdp|payrolls?|nfp|sec)\b",
            System.Text.RegularExpressions.RegexOptions.IgnoreCase | System.Text.RegularExpressions.RegexOptions.CultureInvariant);

    public static string Price(double v)
    {
        if (!double.IsFinite(v) || v <= 0) return "—";
        // A coin at 0.00001234 keeps four figures, or its entry and stop read the same.
        var places = v >= 1000 ? 2 : v >= 20 ? 3 : v >= 0.01 ? 5 : Math.Clamp(3 - (int)Math.Floor(Math.Log10(v)), 5, 15);
        return v.ToString((v >= 1000 ? "N" : "F") + places, CultureInfo.InvariantCulture);
    }

    private static long Time(JsonNode? bar) => (long)J.D(bar, "time");
}
