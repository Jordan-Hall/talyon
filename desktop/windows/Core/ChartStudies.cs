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
    public bool Macd { get; init; }
    public bool Sma20 { get; init; }
    /// <summary>The day's average price, weighted by volume.</summary>
    public bool Vwap { get; init; }
    /// <summary>The previous day's high and low.</summary>
    public bool Levels { get; init; } = true;
    /// <summary>"right" or "left": volume at each price. "bottom": under the candles. "off".</summary>
    public string Volume { get; init; } = "right";
    /// <summary>Where volume along the bottom was moved to. Null: its standard place.</summary>
    public ChartBox? VolumeBox { get; init; }
    /// <summary>Lower studies moved onto the chart, by key, as JSON in one order. One that is not here has its own pane.</summary>
    public string Boxes { get; init; } = "";
    /// <summary>What a study is set to where that is not its usual setting, as JSON in one order (<see cref="StudySettings"/>).</summary>
    public string Settings { get; init; } = "";
    /// <summary>On the chart but not drawn, by key ("ema20", "rsi", "volume", "script:7"), sorted, joined with commas.</summary>
    public string Hidden { get; init; } = "";
    /// <summary>"top", "bottom", "chart" or "hidden". Empty: wherever suits the window.</summary>
    public string TradeBar { get; init; } = "";
    /// <summary>Kinds of line that are switched off, of <see cref="Kinds"/>, sorted, joined with commas.</summary>
    public string Off { get; init; } = "";
    /// <summary>Another market laid over this one, or empty.</summary>
    public string Compare { get; init; } = "";
    /// <summary>The engine's studies by key, sorted and joined with commas, so two equal views compare equal.</summary>
    public string Studies { get; init; } = "";

    public IReadOnlyList<string> StudyKeys => Studies.Split(',', StringSplitOptions.RemoveEmptyEntries);

    public bool Has(string study) => StudyKeys.Contains(study);

    public ChartView WithStudies(IEnumerable<string> keys) =>
        this with { Studies = string.Join(',', keys.Where(EngineStudies.IsKey).Distinct().Order(StringComparer.Ordinal).Take(40)) };

    /// <summary>What can be switched off, by the names every app saves it under (web liveChart.ts SHOWN).</summary>
    public static readonly string[] Kinds = { "switches", "tools", "trades", "alerts", "drawings", "quotes", "grid", "countdown", "crosshair",
        "range", "warn_stuck", "warn_shuts", "warn_tiny", "warn_range", "warn_range_4", "warn_range_24" };
    /// <summary>Shown only when turned on: kept in <see cref="Off"/> with a plus, so a view saved before they existed leaves them off.</summary>
    public static readonly string[] OptIn = { "range", "warn_tiny", "warn_range", "warn_range_4", "warn_range_24" };
    /// <summary>Only where the range may be shown at all.</summary>
    public static readonly string[] NeedsRange = { "range", "warn_range", "warn_range_4", "warn_range_24" };
    public static readonly string[] TradeBarPlaces = { "top", "bottom", "chart", "hidden" };
    public static readonly string[] VolumePlaces = { "right", "left", "bottom", "off" };

    private static string Joined(IEnumerable<string> keys) => string.Join(',', keys.Where(k => k.Length is > 0 and <= 80 && !k.Contains(',')).Distinct().Order(StringComparer.Ordinal).Take(100));

    public bool Shows(string kind) => OptIn.Contains(kind) ? Off.Split(',').Contains("+" + kind) : !Off.Split(',').Contains(kind);
    public ChartView Show(string kind, bool on)
    {
        var (word, kept) = OptIn.Contains(kind) ? ("+" + kind, on) : (kind, !on);
        return this with { Off = Joined(kept ? Off.Split(',').Append(word) : Off.Split(',').Where(k => k != word)) };
    }

    public IReadOnlyList<string> HiddenKeys => Hidden.Split(',', StringSplitOptions.RemoveEmptyEntries);
    public bool IsHidden(string key) => HiddenKeys.Contains(key);
    public ChartView Hide(string key, bool hide) => WithHidden(hide ? HiddenKeys.Append(key) : HiddenKeys.Where(k => k != key));
    public ChartView WithHidden(IEnumerable<string> keys) => this with { Hidden = Joined(keys) };

    public System.Text.Json.Nodes.JsonObject StudySet => StudySettings.Parse(Settings);
    public ChartView WithSettings(System.Text.Json.Nodes.JsonNode? all) =>
        this with { Settings = StudySettings.Clean(all) is { Count: > 0 } clean ? clean.ToJsonString() : "" };

    public IReadOnlyDictionary<string, ChartBox> StudyBoxes => ReadBoxes(Boxes.Length == 0 ? null : System.Text.Json.Nodes.JsonNode.Parse(Boxes));
    internal static Dictionary<string, ChartBox> ReadBoxes(System.Text.Json.Nodes.JsonNode? raw)
    {
        var boxes = new Dictionary<string, ChartBox>();
        foreach (var (key, value) in raw as System.Text.Json.Nodes.JsonObject ?? new())
            if (EngineStudies.IsKey(key) && ChartBox.Read(value) is { } box) boxes[key] = box;
        return boxes;
    }
    public ChartView WithBoxes(IEnumerable<KeyValuePair<string, ChartBox>> boxes)
    {
        var o = new System.Text.Json.Nodes.JsonObject();
        foreach (var (key, box) in boxes.OrderBy(b => b.Key, StringComparer.Ordinal)) o[key] = box.ToJson();
        return this with { Boxes = o.Count > 0 ? o.ToJsonString() : "" };
    }
    /// <summary>A lower study moved onto the chart, or (null) put back in its own pane.</summary>
    public ChartView Place(string study, ChartBox? box) =>
        WithBoxes(StudyBoxes.Where(b => b.Key != study).Concat(box is { } b ? new[] { KeyValuePair.Create(study, b) } : Array.Empty<KeyValuePair<string, ChartBox>>()));

    /// <summary>Everything on the chart that can be hidden, set or taken off, in the order it is listed.</summary>
    public IReadOnlyList<string> OnChart()
    {
        var list = new List<string>();
        void If(bool on, string key) { if (on) list.Add(key); }
        If(Ema20, "ema20"); If(Ema50, "ema50"); If(Ema200, "ema200"); If(Sma20, "sma20"); If(Bollinger, "bollinger"); If(Vwap, "vwap"); If(Levels, "levels");
        If(Volume != "off", "volume");
        If(Rsi, "rsi"); If(Macd, "macd");
        list.AddRange(StudyKeys);
        return list;
    }

    /// <summary>Adds a study, or takes it off with everything kept about where it was and whether it was hidden.</summary>
    public ChartView Switch(string key, bool on)
    {
        var next = key switch
        {
            "ema20" => this with { Ema20 = on }, "ema50" => this with { Ema50 = on }, "ema200" => this with { Ema200 = on },
            "sma20" => this with { Sma20 = on }, "bollinger" => this with { Bollinger = on }, "vwap" => this with { Vwap = on },
            "levels" => this with { Levels = on }, "rsi" => this with { Rsi = on }, "macd" => this with { Macd = on },
            "volume" => this with { Volume = on ? (Volume == "off" ? "bottom" : Volume) : "off" },
            _ => With(key, on),
        };
        return next.Hide(key, false);
    }

    /// <summary>The view with the hidden studies taken out: what is really drawn.</summary>
    public ChartView Drawn() => HiddenKeys.Aggregate(this, (v, key) => key switch
    {
        "ema20" => v with { Ema20 = false }, "ema50" => v with { Ema50 = false }, "ema200" => v with { Ema200 = false },
        "sma20" => v with { Sma20 = false }, "bollinger" => v with { Bollinger = false }, "vwap" => v with { Vwap = false },
        "levels" => v with { Levels = false }, "rsi" => v with { Rsi = false }, "macd" => v with { Macd = false },
        "volume" => v with { Volume = "off" },
        _ => v.With(key, false),
    });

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

    public static double[] Sma(IReadOnlyList<Bar> bars, int period)
    {
        var values = Blank(bars.Count);
        if (period < 1) return values;
        var sum = 0.0;
        for (var i = 0; i < bars.Count; i++)
        {
            sum += bars[i].Close;
            if (i >= period) sum -= bars[i - period].Close;
            if (i >= period - 1) values[i] = sum / period;
        }
        return values;
    }

    /// <summary>The average price since the day began (UTC), weighted by volume; each candle counts once where the market gives none.</summary>
    public static double[] Vwap(IReadOnlyList<Bar> bars)
    {
        var values = Blank(bars.Count);
        double money = 0, volume = 0;
        var day = long.MinValue;
        for (var i = 0; i < bars.Count; i++)
        {
            var today = (long)Math.Floor(bars[i].Time / 86_400.0);
            if (today != day) (day, money, volume) = (today, 0, 0);
            var v = bars[i].Volume > 0 ? bars[i].Volume : 1;
            money += (bars[i].High + bars[i].Low + bars[i].Close) / 3 * v;
            volume += v;
            values[i] = money / volume;
        }
        return values;
    }

    /// <summary>The fast average less the slow one, its own average, and the gap between the two.</summary>
    public static (double[] Line, double[] Signal, double[] Gap) Macd(IReadOnlyList<Bar> bars, int fast = 12, int slow = 26, int signal = 9)
    {
        var (f, s) = (Ema(bars, fast), Ema(bars, slow));
        var line = f.Zip(s, (a, b) => a - b).ToArray();
        var start = Array.FindIndex(line, double.IsFinite);
        var (average, gap) = (Blank(bars.Count), Blank(bars.Count));
        if (start < 0) return (line, average, gap);
        var ema = Ema(line.Skip(start).Select(v => new Bar(0, v, v, v, v)).ToList(), signal);
        for (var i = 0; i < ema.Length; i++)
        {
            average[start + i] = ema[i];
            gap[start + i] = line[start + i] - ema[i];
        }
        return (line, average, gap);
    }

    /// <summary>
    /// Volume at each price between <paramref name="low"/> and <paramref name="high"/>, from the candles
    /// shown: each candle's volume is shared evenly over the prices it covered, so it is an estimate.
    /// </summary>
    public static double[] VolumeAtPrice(IReadOnlyList<Bar> bars, int from, int to, double low, double high, int rows)
    {
        var values = new double[Math.Max(1, rows)];
        if (!(high > low)) return values;
        var step = (high - low) / values.Length;
        for (var i = Math.Max(0, from); i <= to && i < bars.Count; i++)
        {
            if (!(bars[i].Volume > 0)) continue;
            var a = Math.Clamp((int)((bars[i].Low - low) / step), 0, values.Length - 1);
            var b = Math.Clamp((int)((bars[i].High - low) / step), a, values.Length - 1);
            for (var k = a; k <= b; k++) values[k] += bars[i].Volume / (b - a + 1);
        }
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
