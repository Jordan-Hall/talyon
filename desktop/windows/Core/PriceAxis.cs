using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One tick on the price axis: the price it sits at and the text to draw.</summary>
public readonly record struct AxisTick(double Value, string Text);

/// <summary>
/// The price axis rule, the same as the Android chart (niceStep / priceAxisTicks /
/// decimalsFor in android/shared/.../chart/ChartState.kt, label count in
/// ChartCanvas.drawGrid) and its web port (web/src/chart/priceAxis.ts).
/// tests/PriceAxisTests.cs pins the same inputs and outputs: change them together.
/// </summary>
public static class PriceAxis
{
    /// <summary>A label every line and a half of text, as Android (and MT5) space them.</summary>
    public const double AxisLineHeight = 1.5;

    private const int MinLabels = 3;
    private const int MaxLabels = 24;

    /// <summary>
    /// A round price step that divides <paramref name="range"/> into roughly
    /// <paramref name="targetLines"/> gaps. Rounded up, so the axis never asks for
    /// more lines than fit, on a fine ladder (1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10).
    /// </summary>
    public static double NiceStep(double range, int targetLines = 6)
    {
        if (!(range > 0)) return 1;
        var raw = range / Math.Max(1, targetLines);
        var mag = Math.Pow(10, Math.Floor(Math.Log10(raw)));
        var norm = raw / mag;
        var nice =
            norm <= 1.0 ? 1.0
            : norm <= 1.5 ? 1.5
            : norm <= 2.0 ? 2.0
            : norm <= 2.5 ? 2.5
            : norm <= 3.0 ? 3.0
            : norm <= 4.0 ? 4.0
            : norm <= 5.0 ? 5.0
            : norm <= 6.0 ? 6.0
            : norm <= 8.0 ? 8.0
            : 10.0;
        return nice * mag;
    }

    /// <summary>Decimals a step needs: 0.01 wants 2, 50 wants 0, 1.5 wants 1.</summary>
    public static int DecimalsFor(double step)
    {
        var decimals = 0;
        var v = step;
        while (decimals < 6 && Math.Abs(v - Math.Round(v)) > 1e-9)
        {
            v *= 10;
            decimals++;
        }
        return decimals;
    }

    /// <summary>
    /// The price labels for a [min, max] window, at most <paramref name="maxLabels"/>
    /// (one more when the grid lands exactly on both ends). <paramref name="digits"/>
    /// is the market's own precision, a floor on the decimals printed.
    /// </summary>
    public static List<AxisTick> Ticks(double min, double max, int maxLabels, int digits = 0)
    {
        var ticks = new List<AxisTick>();
        if (!double.IsFinite(min) || !double.IsFinite(max) || !(max > min) || maxLabels < 1) return ticks;
        var step = NiceStep(max - min, maxLabels);
        var decimals = Math.Max(digits, DecimalsFor(step));
        var p = Math.Ceiling(min / step) * step;
        var cap = maxLabels * 3;
        // A hair of tolerance for a tick that lands on max but for float error.
        var top = max + step * 1e-6;
        for (var guard = 0; p <= top && guard < cap; guard++)
        {
            // Snap to the step grid so 3 * 0.1 prints 0.3.
            var v = Math.Round(p / step) * step;
            ticks.Add(new AxisTick(v, FormatPrice(v, decimals)));
            p += step;
        }
        return ticks;
    }

    /// <summary>How many labels a plot of this height has room for: 3 to 24.</summary>
    public static int WantedLabels(double plotHeightPx, double lineHeightPx)
    {
        var fit = lineHeightPx > 0 && double.IsFinite(plotHeightPx) ? (int)Math.Truncate(plotHeightPx / lineHeightPx) : 0;
        return Math.Clamp(fit, MinLabels, MaxLabels);
    }

    /// <summary>A price printed with exactly the market's digits.</summary>
    public static string FormatPrice(double value, int digits)
    {
        if (!double.IsFinite(value)) return "—";
        return value.ToString("F" + Math.Clamp(digits, 0, 12), CultureInfo.InvariantCulture);
    }

    /// <summary>
    /// The digits to print when no broker symbol spec is available (the public
    /// feed carries none): the most decimals any of the feed's own prices arrive
    /// with, at most 5. Anything that has the broker's spec must use its digits.
    /// </summary>
    public static int FallbackDigits(IEnumerable<double> prices)
    {
        var seen = -1;
        foreach (var p in prices)
        {
            if (!double.IsFinite(p)) continue;
            for (var d = 0; d <= 8; d++)
            {
                if (double.Parse(p.ToString("F" + d, CultureInfo.InvariantCulture), CultureInfo.InvariantCulture) == p)
                {
                    if (d > seen) seen = d;
                    break;
                }
                if (d == 8) seen = Math.Max(seen, 5);
            }
        }
        return seen < 0 ? 2 : Math.Min(seen, 5);
    }

    /// <summary>
    /// A last resort for a price with neither a spec nor candles to read (a row
    /// in a price list): two decimals for big prices, three for middling, five
    /// for small, as the web's fallback does.
    /// </summary>
    public static int DigitsBySize(double price)
    {
        var size = Math.Abs(price);
        return size >= 1000 ? 2 : size >= 10 ? 3 : 5;
    }

    /// <summary>
    /// The digits for a market on the public feed, which has no broker spec:
    /// the decimals its prices arrive with (<see cref="FallbackDigits"/>), but
    /// never more than a price of that size uses, because the feed sends some
    /// index prices with float dust (26757.19922).
    /// </summary>
    public static int FeedDigits(IReadOnlyCollection<double> prices)
    {
        var seen = FallbackDigits(prices);
        var sample = prices.LastOrDefault(p => double.IsFinite(p) && p > 0);
        return sample > 0 ? Math.Min(seen, DigitsBySize(sample)) : seen;
    }
}
