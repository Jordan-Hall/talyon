namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// Which candles a chart shows: how many fit across and where the left edge is.
/// The same model as the Android chart (chart/ChartState.kt): it follows the
/// latest candle with a little room on the right until the user scrolls back.
/// </summary>
public sealed class ChartViewport
{
    public const double RightMarginBars = 6.0;
    public const double MinBars = 12.0;
    public const double MaxBars = 3000.0;

    /// <summary>The candle width a fresh chart opens at, in pixels.</summary>
    private const double OpeningBarWidth = 8.0;

    public double BarsVisible { get; private set; } = 100.0;

    /// <summary>The (fractional) index of the candle at the left edge.</summary>
    public double FirstVisible { get; private set; }

    /// <summary>True while the chart scrolls along with new candles.</summary>
    public bool FollowLatest { get; private set; } = true;

    /// <summary>A fresh chart for new data: the latest candles at a comfortable width.</summary>
    public void Reset(int barCount, double plotWidth)
    {
        BarsVisible = Math.Clamp(Math.Round(plotWidth / OpeningBarWidth), MinBars, MaxBars);
        GoToLatest(barCount);
    }

    public void GoToLatest(int barCount)
    {
        FollowLatest = true;
        FirstVisible = barCount - BarsVisible + RightMarginBars;
    }

    /// <summary>Call when candles were added: the chart moves along only while it follows the latest.</summary>
    public void OnBarsChanged(int barCount)
    {
        if (FollowLatest) FirstVisible = barCount - BarsVisible + RightMarginBars;
    }

    public double BarWidth(double plotWidth) => Math.Max(1.0, plotWidth) / BarsVisible;

    /// <summary>The left edge of candle <paramref name="index"/>, in pixels.</summary>
    public double XOf(double index, double plotWidth) => (index - FirstVisible) * BarWidth(plotWidth);

    /// <summary>The (fractional) candle index under <paramref name="x"/>.</summary>
    public double IndexAt(double x, double plotWidth) => FirstVisible + x / BarWidth(plotWidth);

    /// <summary>Drag by <paramref name="dxPixels"/>: to the right goes back in time.</summary>
    public void Pan(double dxPixels, double plotWidth, int barCount)
    {
        FirstVisible -= dxPixels / BarWidth(plotWidth);
        Clamp(barCount);
        FollowLatest = IsAtLatest(barCount);
    }

    /// <summary>
    /// Zoom by <paramref name="factor"/> (above 1 shows fewer, wider candles).
    /// While following the latest the right side stays put; scrolled back, the
    /// candle under the pointer does.
    /// </summary>
    public void Zoom(double factor, double anchorX, double plotWidth, int barCount)
    {
        if (!(factor > 0) || !double.IsFinite(factor)) return;
        var anchorIndex = IndexAt(anchorX, plotWidth);
        BarsVisible = Math.Clamp(BarsVisible / factor, MinBars, MaxBars);
        if (FollowLatest)
        {
            FirstVisible = barCount - BarsVisible + RightMarginBars;
            return;
        }
        FirstVisible = anchorIndex - anchorX / BarWidth(plotWidth);
        Clamp(barCount);
        FollowLatest = IsAtLatest(barCount);
    }

    /// <summary>The first and last candle indexes that are at least partly on the plot; empty when first &gt; last.</summary>
    public (int First, int Last) VisibleRange(int barCount)
    {
        var first = Math.Max(0, (int)Math.Floor(FirstVisible));
        var last = Math.Min(barCount - 1, (int)Math.Floor(FirstVisible + BarsVisible));
        return (first, last);
    }

    /// <summary>
    /// The price window: the visible candles (and the last price, when the
    /// latest candle is showing) with 8% of margin above and below.
    /// </summary>
    public (double Min, double Max)? PriceRange(IReadOnlyList<Bar> bars, double lastPrice)
    {
        var (first, last) = VisibleRange(bars.Count);
        if (bars.Count == 0 || first > last) return null;
        var lo = double.PositiveInfinity;
        var hi = double.NegativeInfinity;
        for (var i = first; i <= last; i++)
        {
            lo = Math.Min(lo, bars[i].Low);
            hi = Math.Max(hi, bars[i].High);
        }
        if (last == bars.Count - 1 && lastPrice > 0 && double.IsFinite(lastPrice))
        {
            lo = Math.Min(lo, lastPrice);
            hi = Math.Max(hi, lastPrice);
        }
        if (!double.IsFinite(lo) || !double.IsFinite(hi)) return null;
        var pad = Math.Max((hi - lo) * 0.08, Math.Max(Math.Abs(hi) * 1e-6, 1e-9));
        return (lo - pad, hi + pad);
    }

    private bool IsAtLatest(int barCount) => Math.Abs(FirstVisible - (barCount - BarsVisible + RightMarginBars)) < 0.5;

    private void Clamp(int barCount)
    {
        var min = -BarsVisible + 1;
        var max = Math.Max(min, barCount - 1);
        FirstVisible = Math.Clamp(FirstVisible, min, max);
    }
}
