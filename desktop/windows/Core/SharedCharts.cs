using System.Globalization;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>Drawings members share through the hub (/v1/charts), and how this app's own drawings become one.</summary>
public static class SharedCharts
{
    public const string UsualColour = "#d9a441";
    public static readonly (string Key, string Words)[] Audiences = { ("private", "Only me"), ("brand", "Brand members"), ("followers", "My followers") };

    public static string Audience(string key) => Audiences.FirstOrDefault(a => a.Key == key).Words ?? key;

    public static string Shape(string shape) => shape switch
    {
        "hline" => "Line at a price", "hray" => "Line at a price, from a time on", "trend_line" => "Trend line", "ray" => "Trend line that carries on",
        "rect" => "Zone", "text" => "Words", _ => shape.Replace('_', ' '),
    };

    private static List<(long Time, double Price)> Points(JsonNode? shared) => ((shared as JsonObject)?["points"] as JsonArray ?? new JsonArray()).OfType<JsonArray>()
        .Where(p => p.Count >= 2 && ChartBox.Num(p[0]) is not null && ChartBox.Num(p[1]) is not null).Select(p => ((long)ChartBox.Num(p[0])!.Value, ChartBox.Num(p[1])!.Value)).ToList();

    /// <summary>A shared drawing as this chart draws it, with what its owner wrote on it.</summary>
    public static Drawing? Read(JsonNode? shared)
    {
        var at = Points(shared);
        var shape = J.S(shared, "shape");
        if (at.Count == 0 || at.Any(p => p.Price <= 0)) return null;
        DrawingKind? kind = shape switch { "hline" or "hray" => DrawingKind.Horizontal, "trend_line" or "ray" => DrawingKind.Trend, "rect" => DrawingKind.Rectangle, "text" => DrawingKind.Text, _ => null };
        var one = kind is DrawingKind.Horizontal or DrawingKind.Text;
        var words = Drawing.Plain(J.S(shared, "text"));
        if (kind is null || !one && at.Count < 2 || kind == DrawingKind.Text && words.Length == 0) return null;
        var (a, b) = (at[0], one ? at[0] : at[1]);
        if (shape == "ray" && b.Time != a.Time)
        {
            // It has no end: carried on in the direction it was drawn, as far as its price stays above zero.
            const int far = 20;
            var end = (Time: a.Time + (b.Time - a.Time) * far, Price: a.Price + (b.Price - a.Price) * far);
            if (end.Price > 0) b = end;
        }
        var colour = J.S(shared, "colour");
        return new Drawing(kind.Value, a.Time, a.Price, b.Time, b.Price)
        {
            Id = J.S(shared, "id"), Colour = Drawing.IsColour(colour) ? colour : "", Width = (int)Math.Clamp(Math.Round(J.N(shared, "width") ?? 1), 1, 6), Words = words,
        };
    }

    /// <summary>Whether a drawing belongs on this timeframe: one with none of its own is on them all.</summary>
    public static bool On(JsonNode? shared, string timeframe) => J.S(shared, "timeframe") is var t && (t.Length == 0 || string.Equals(t, timeframe, StringComparison.OrdinalIgnoreCase));

    /// <summary>What to send to share a drawing, or null for a kind that cannot be shared.</summary>
    public static JsonObject? Body(Drawing d, string words, string timeframe)
    {
        static JsonNode Point(long time, double price) => new JsonArray(time, price);
        var (shape, points) = d.Kind switch
        {
            DrawingKind.Horizontal => ("hline", new JsonArray(Point(d.Time1, d.Price1))),
            DrawingKind.Trend => ("trend_line", new JsonArray(Point(d.Time1, d.Price1), Point(d.Time2, d.Price2))),
            DrawingKind.Rectangle => ("rect", new JsonArray(Point(d.Time1, d.Price1), Point(d.Time2, d.Price2))),
            DrawingKind.Text when d.Words.Length > 0 => ("text", new JsonArray(Point(d.Time1, d.Price1))),
            _ => ("", new JsonArray()),
        };
        return shape.Length == 0 ? null : new JsonObject
        {
            ["shape"] = shape, ["points"] = points, ["text"] = words.Length > 0 ? words : d.Words, ["colour"] = Drawing.IsColour(d.Colour) ? d.Colour : UsualColour, ["width"] = Math.Clamp(d.Width, 1, 10), ["alert"] = false, ["timeframe"] = timeframe,
        };
    }

    /// <summary>The same shared drawing with other words, colour, width, timeframe or alert.</summary>
    public static JsonObject Edited(JsonObject shared, string words, string colour, double width, string timeframe, bool alert) => new()
    {
        ["shape"] = J.S(shared, "shape"), ["points"] = shared["points"]?.DeepClone(), ["text"] = words, ["colour"] = colour, ["width"] = width, ["alert"] = alert && CanAlert(J.S(shared, "shape")), ["timeframe"] = timeframe,
    };

    public static bool CanAlert(string shape) => shape is not ("rect" or "text");

    /// <summary>Why this cannot be sent, or null.</summary>
    public static string? Problem(JsonObject body)
    {
        if (J.S(body, "text") is var words && (words.EnumerateRunes().Count() > 200 || words.Any(char.IsControl))) return "Use a plain label of at most 200 characters.";
        if (!Drawing.IsColour(J.S(body, "colour"))) return "Write the colour as # and six figures, such as #d9a441.";
        if (J.N(body, "width") is not (>= 0.5 and <= 10)) return "Line width must be between 0.5 and 10.";
        return Points(body) is { Count: > 0 } at && at.All(p => p.Time is >= 946_684_800 and <= 4_102_444_800 && p.Price is > 0 and < 1e9) ? null : "Use a price above zero and a time after the year 2000.";
    }

    /// <summary>What a drawing says, and what it is.</summary>
    public static string Name(JsonObject shared) => J.S(shared, "text") is { Length: > 0 } t ? $"{t} ({Shape(J.S(shared, "shape")).ToLowerInvariant()})" : Shape(J.S(shared, "shape"));

    /// <summary>One shared drawing in a line of words, times on this PC's clock.</summary>
    public static string Words(JsonObject shared) => string.Join(" to ", Points(shared).Select(p => J.S(shared, "shape") == "hline" ? $"at {Price(p.Price)}"
        : $"{DateTimeOffset.FromUnixTimeSeconds(p.Time).ToLocalTime().ToString("d MMM yyyy HH:mm", CultureInfo.InvariantCulture)} at {Price(p.Price)}"));

    private static string Price(double p) => p.ToString("0.#####", CultureInfo.InvariantCulture);
}

/// <summary>What the script editor says about a script and its test (web/src/pine/PineStudio.tsx).</summary>
public static class ScriptWords
{
    public const string Starter = """
        //@version=5
        strategy("EMA Crossover ATR", overlay=true, initial_capital=10000, default_qty_type=strategy.fixed, default_qty_value=1)

        fastLen = input.int(9, "Fast EMA", minval=2, maxval=200)
        slowLen = input.int(21, "Slow EMA", minval=5, maxval=500)
        atrLen  = input.int(14, "ATR Length", minval=2, maxval=100)
        slMult  = input.float(1.5, "Stop ATR Multiple", minval=0.5, maxval=10.0)
        tpMult  = input.float(3.0, "Target ATR Multiple", minval=0.5, maxval=20.0)

        fast = ta.ema(close, fastLen)
        slow = ta.ema(close, slowLen)
        atrVal = ta.atr(atrLen)

        plot(fast, "Fast EMA", color=color.blue, linewidth=2)
        plot(slow, "Slow EMA", color=color.orange, linewidth=2)

        if ta.crossover(fast, slow)
            strategy.entry("Long", strategy.long)
            strategy.exit("Long Exit", "Long", stop=close - atrVal * slMult, limit=close + atrVal * tpMult)

        if ta.crossunder(fast, slow)
            strategy.entry("Short", strategy.short)
            strategy.exit("Short Exit", "Short", stop=close + atrVal * slMult, limit=close - atrVal * tpMult)
        """;

    public static readonly (string Label, string Ask)[] Ideas =
    {
        ("Break of structure, strong close", "BOS breakout 20 bars with strong close, London session and 2.5R target"),
        ("Liquidity sweep with the H1 trend", "Liquidity sweep 20 bar reversal with H1 trend filter and 2.5R target"),
        ("EMA 9 and 21 with VWAP", "EMA 9 and 21 crossover strategy with VWAP confirmation, 1.5 ATR stop and 3R target"),
        ("Averages and VWAP, to look at", "Chart indicator plotting EMA 20, 50, 200, VWAP and 20 bar levels"),
        ("Squeeze breakout", "Bollinger Keltner squeeze breakout strategy with 1.5 ATR stop and 3R target"),
        ("SuperTrend over the 200 EMA", "SuperTrend factor 3 ATR 10 trend follower above 200 EMA"),
    };

    /// <summary>The code as the engine and the other apps keep it: Windows' text box ends its lines with a lone return.</summary>
    public static string Code(string typed) => typed.Replace("\r\n", "\n").Replace('\r', '\n');

    public static readonly (string Key, string Words)[] Audiences = { ("private", "Only me"), ("followers", "My followers"), ("brand", "Brand members"), ("public", "Everyone") };
    public static readonly (string Key, string Words)[] Tiers = { ("open", "Open, anyone can read the code"), ("protected", "Closed, the code stays hidden"), ("paid", "Paid") };

    public static string Tier(JsonObject script) => J.S(script, "access_tier") switch
    {
        "paid" when J.D(script, "price_cents") > 0 => $"Paid, ${(J.D(script, "price_cents") / 100).ToString("0.00", CultureInfo.InvariantCulture)}",
        "paid" => "Paid", "protected" => "Closed code", "invite_only" => "By invitation", _ => "Open code",
    };

    public static string Kind(JsonObject script) => J.S(script, "kind") == "strategy" ? "Strategy" : "Indicator";

    /// <summary>"4.6 out of 5, 12 boosts, on 40 charts".</summary>
    public static string Standing(JsonObject s) => string.Join(", ", new[]
    {
        J.D(s, "avg_rating") > 0 ? $"{J.D(s, "avg_rating").ToString("0.0", CultureInfo.InvariantCulture)} out of 5" : "",
        J.D(s, "boosts") > 0 ? $"{J.D(s, "boosts"):0} {(J.D(s, "boosts") == 1 ? "boost" : "boosts")}" : "",
        J.D(s, "install_count") > 0 ? $"on {J.D(s, "install_count"):0} {(J.D(s, "install_count") == 1 ? "member's" : "members'")} charts" : "",
        J.O(s, "verified_backtest") is not null ? "✓ checked test" : "",
    }.Where(x => x.Length > 0));

    /// <summary>The strategy an account's engine runs from this script: it only tells until its owner says otherwise.</summary>
    public static JsonObject AsStrategy(string id, string title, string source, JsonObject inputs, string symbol, string timeframe) => new()
    {
        ["id"] = id, ["name"] = title.Length > 60 ? title[..60] : title, ["enabled"] = true, ["alert"] = true, ["symbols"] = new JsonArray(symbol), ["timeframe"] = timeframe, ["risk_pct"] = 0.5, ["tp_r"] = 2.0,
        ["stop"] = new JsonObject { ["mode"] = "last_swing", ["pad_atr"] = 0.25 }, ["entry"] = new JsonObject { ["kind"] = "pine", ["source"] = source, ["inputs"] = inputs.DeepClone() },
    };

    public static void AddStrategy(JsonObject settings, JsonObject strategy)
    {
        if (settings["strategies"] is not JsonArray list) settings["strategies"] = list = new JsonArray();
        list.Add(strategy);
        if (settings["symbols"] is not JsonArray markets) settings["symbols"] = markets = new JsonArray();
        foreach (var s in J.Words(strategy, "symbols")) if (!markets.Any(m => J.S(m) == s)) markets.Add(s);
    }
}
