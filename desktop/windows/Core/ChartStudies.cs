namespace Kedge.Desktop.Windows.Core;

public enum CandleStyle
{
    Candles,
    Hollow,
    HeikinAshi,
    Line,
}

/// <summary>How one chart is drawn. Kept with its window between runs.</summary>
public sealed record ChartView
{
    public CandleStyle Style { get; init; } = CandleStyle.Candles;
    public bool Log { get; init; }
    public bool Ema20 { get; init; }
    public bool Ema50 { get; init; }
    public bool Ema200 { get; init; }
    public bool Bollinger { get; init; }
    public bool Rsi { get; init; }
    /// <summary>Another market laid over this one, or empty.</summary>
    public string Compare { get; init; } = "";
    /// <summary>The engine's studies by key, sorted and joined with commas, so two equal views compare equal.</summary>
    public string Studies { get; init; } = "";

    public IReadOnlyList<string> StudyKeys => Studies.Split(',', StringSplitOptions.RemoveEmptyEntries);

    public bool Has(string study) => StudyKeys.Contains(study);

    public ChartView WithStudies(IEnumerable<string> keys) =>
        this with { Studies = string.Join(',', keys.Where(EngineStudies.IsKey).Distinct().Order(StringComparer.Ordinal).Take(40)) };

    public ChartView With(string study, bool on) => WithStudies(on ? StudyKeys.Append(study) : StudyKeys.Where(k => k != study));
}

/// <summary>Indicator values, one per candle; NaN where there is not yet enough history.</summary>
public static class ChartStudies
{
    public static double[] Ema(IReadOnlyList<Bar> bars, int period)
    {
        var values = Blank(bars.Count);
        if (period < 1 || bars.Count < period) return values;
        var k = 2.0 / (period + 1);
        var sum = 0.0;
        for (var i = 0; i < period; i++) sum += bars[i].Close;
        values[period - 1] = sum / period;
        for (var i = period; i < bars.Count; i++) values[i] = bars[i].Close * k + values[i - 1] * (1 - k);
        return values;
    }

    /// <summary>The 20-candle average and two standard deviations either side of it.</summary>
    public static (double[] Middle, double[] Upper, double[] Lower) Bollinger(IReadOnlyList<Bar> bars, int period = 20, double width = 2)
    {
        var (mid, up, low) = (Blank(bars.Count), Blank(bars.Count), Blank(bars.Count));
        for (var i = period - 1; i < bars.Count; i++)
        {
            var mean = 0.0;
            for (var k = i - period + 1; k <= i; k++) mean += bars[k].Close;
            mean /= period;
            var variance = 0.0;
            for (var k = i - period + 1; k <= i; k++) variance += (bars[k].Close - mean) * (bars[k].Close - mean);
            var sd = Math.Sqrt(variance / period);
            (mid[i], up[i], low[i]) = (mean, mean + width * sd, mean - width * sd);
        }
        return (mid, up, low);
    }

    /// <summary>Wilder's RSI.</summary>
    public static double[] Rsi(IReadOnlyList<Bar> bars, int period = 14)
    {
        var values = Blank(bars.Count);
        if (bars.Count <= period) return values;
        double gain = 0, loss = 0;
        for (var i = 1; i < bars.Count; i++)
        {
            var change = bars[i].Close - bars[i - 1].Close;
            var (g, l) = (Math.Max(change, 0), Math.Max(-change, 0));
            if (i <= period)
            {
                gain += g / period;
                loss += l / period;
                if (i < period) continue;
            }
            else
            {
                gain = (gain * (period - 1) + g) / period;
                loss = (loss * (period - 1) + l) / period;
            }
            values[i] = gain + loss == 0 ? 50 : 100 * gain / (gain + loss);
        }
        return values;
    }

    public static List<Bar> HeikinAshi(IReadOnlyList<Bar> bars)
    {
        var result = new List<Bar>(bars.Count);
        foreach (var b in bars)
        {
            var close = (b.Open + b.High + b.Low + b.Close) / 4;
            var open = result.Count == 0 ? (b.Open + b.Close) / 2 : (result[^1].Open + result[^1].Close) / 2;
            result.Add(new Bar(b.Time, open, Math.Max(b.High, Math.Max(open, close)), Math.Min(b.Low, Math.Min(open, close)), close));
        }
        return result;
    }

    /// <summary>
    /// The other market in this chart's prices, both level at candle <paramref name="from"/>,
    /// and its move in percent. A closed market holds its last price; a later price is never read.
    /// </summary>
    public static (double[] Values, double Percent)? Compare(IReadOnlyList<Bar> bars, IReadOnlyList<Bar> other, int from, int to)
    {
        if (from < 0 || to >= bars.Count || from > to) return null;
        var values = Blank(bars.Count);
        var at = -1;
        double scale = 0, start = 0, latest = 0;
        for (var i = from; i <= to; i++)
        {
            while (at + 1 < other.Count && other[at + 1].Time <= bars[i].Time) at++;
            if (at < 0) continue;
            latest = other[at].Close;
            if (start == 0)
            {
                if (!(latest > 0) || !(bars[i].Close > 0)) return null;
                start = latest;
                scale = bars[i].Close / start;
            }
            values[i] = latest * scale;
        }
        return start > 0 ? (values, (latest / start - 1) * 100) : null;
    }

    private static double[] Blank(int count)
    {
        var values = new double[count];
        Array.Fill(values, double.NaN);
        return values;
    }
}
