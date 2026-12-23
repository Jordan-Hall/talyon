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

    /// <summary>The price window set by hand, or null while the chart fits its candles. It stays through new prices.</summary>
    public (double Min, double Max)? HandPrices { get; private set; }

    /// <summary>Back to fitting the candles.</summary>
    public void FitPrices() => HandPrices = null;

    /// <summary>
    /// Drags the price scale by <paramref name="dy"/> pixels: down shows more
    /// prices, up shows fewer. The middle stays where it is.
    /// </summary>
    public void ScalePrices(double dy, double plotHeight, (double Min, double Max) shown, bool log)
    {
        if (!(plotHeight > 0) || !(shown.Max > shown.Min)) return;
        var factor = Math.Exp(Math.Clamp(dy / plotHeight, -1, 1) * 2);
        SetPrices(shown, log && shown.Min > 0, (lo, hi) =>
        {
            var (mid, half) = ((lo + hi) / 2, (hi - lo) / 2 * factor);
            return (mid - half, mid + half);
        });
    }

    /// <summary>Moves a hand-set price window up or down with the pointer.</summary>
    public void PanPrices(double dy, double plotHeight, bool log)
    {
        if (HandPrices is not { } shown || !(plotHeight > 0)) return;
        SetPrices(shown, log && shown.Min > 0, (lo, hi) =>
        {
            var by = dy / plotHeight * (hi - lo);
            return (lo + by, hi + by);
        });
    }

    private void SetPrices((double Min, double Max) from, bool log, Func<double, double, (double, double)> change)
    {
        var (lo, hi) = log ? change(Math.Log(from.Min), Math.Log(from.Max)) : change(from.Min, from.Max);
        if (log) (lo, hi) = (Math.Exp(lo), Math.Exp(hi));
        // Never so tight or so wide that no price can be told from another.
        if (!double.IsFinite(lo) || !double.IsFinite(hi) || hi - lo < Math.Abs(hi) * 1e-7 || hi - lo > Math.Max(1e-9, Math.Abs(from.Max) + Math.Abs(from.Min)) * 50) return;
        HandPrices = (lo, hi);
    }

    /// <summary>Drags the time scale: to the right shows fewer, wider candles. The latest candle's side stays put.</summary>
    public void ScaleTime(double dx, double plotWidth, int barCount) =>
        Zoom(Math.Exp(Math.Clamp(dx / Math.Max(1, plotWidth), -1, 1) * 2), plotWidth, plotWidth, barCount);

    /// <summary>A fresh chart for new data: the latest candles at a comfortable width, or wider when there are too few to fill it.</summary>
    public void Reset(int barCount, double plotWidth)
    {
        BarsVisible = Math.Clamp(Math.Round(plotWidth / OpeningBarWidth), MinBars, MaxBars);
        if (barCount > 0) BarsVisible = Math.Clamp(barCount + RightMarginBars, MinBars, BarsVisible);
        FitPrices();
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

    /// <summary>Shows these candles, from and to a part of one, and stays there.</summary>
    public void Show(double from, double to)
    {
        if (!double.IsFinite(from) || !double.IsFinite(to) || to <= from) return;
        BarsVisible = Math.Clamp(to - from, MinBars, MaxBars);
        FirstVisible = from;
        FollowLatest = false;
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
        if (HandPrices is { } hand) return hand;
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
