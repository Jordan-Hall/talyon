using System.Globalization;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>What the broker says about trading a market: its sizes, its ticks and what one is worth.</summary>
public sealed record EngineSpec(
    string Symbol, int Digits, double Point, double TickSize, double TickValue,
    double VolumeMin, double VolumeStep, double VolumeMax, double ReferencePrice = 0, double ContractSize = 0);

/// <summary>
/// An order being drawn on the chart or typed in the ticket (a port of
/// web/src/chart/chartOrder.ts). Nothing here sends anything: it works out what
/// an order would be, and whether it makes sense.
/// </summary>
/// <param name="Kind">"market", "limit" or "stop". Set when it is drawn, so a moving price never changes what is being agreed to.</param>
/// <param name="Sl">0: none. Nothing is added unless the trader or one of their rules asks.</param>
public sealed record OrderDraft(string Symbol, bool Buy, string Kind, double Entry, double Sl, double Tp, double Lots)
{
    public const string Market = "market", Limit = "limit", Stop = "stop", StopLimit = "stop_limit";

    /// <summary>For a stop limit: the limit it becomes once the price reaches the entry.</summary>
    public double LimitPrice { get; init; }

    /// <summary>When a waiting order is dropped, in unix seconds. 0: it waits until it is cancelled.</summary>
    public long Expiry { get; init; }

    private static double At(double price, int digits) => Math.Round(price, Math.Clamp(digits, 0, 10), MidpointRounding.AwayFromZero);

    /// <summary>The price the order opens at: the live one for a market order.</summary>
    public double EntryAt(Quote q) => Kind == Market ? (Buy ? q.Ask : q.Bid) : Entry;

    /// <summary>Below the price to buy is a limit, above it is a stop. Selling is the reverse.</summary>
    public static string KindAt(bool buy, double price, Quote q) =>
        buy ? (price < q.Ask ? Limit : Stop) : price > q.Bid ? Limit : Stop;

    /// <summary>A new order at <paramref name="price"/>, or at the market when it is null, with no stop or target.</summary>
    public static OrderDraft New(string symbol, bool buy, double? price, Quote q, double lots, int digits)
    {
        var entry = At(price ?? (buy ? q.Ask : q.Bid), digits);
        return new OrderDraft(symbol, buy, price is null ? Market : KindAt(buy, entry, q), entry, 0, 0, lots);
    }

    /// <summary>With a stop or target where there is room for it on a chart showing <paramref name="range"/>, ready to be dragged.</summary>
    public OrderDraft AddLine(bool stop, Quote q, double range, int digits)
    {
        var entry = EntryAt(q);
        var dir = (Buy ? 1 : -1) * (stop ? -1 : 1);
        // A target starts at twice the stop's distance.
        var gap = stop ? range * 0.1 : Sl > 0 ? Math.Abs(entry - Sl) * 2 : range * 0.2;
        var at = At(entry + dir * gap, digits);
        return stop ? this with { Sl = at } : this with { Tp = at };
    }

    /// <summary>With a line ("entry", "sl" or "tp") at a new price. Moving the entry takes any stop and target with it.</summary>
    public OrderDraft MoveLine(string line, double price, int digits, Quote q)
    {
        var p = At(price, digits);
        if (line == "sl") return this with { Sl = p };
        if (line == "tp") return this with { Tp = p };
        var by = double.IsFinite(Entry) ? p - Entry : 0;
        return this with
        {
            Kind = Kind == StopLimit ? Kind : KindAt(Buy, p, q), Entry = p,
            Sl = Sl == 0 ? 0 : At(Sl + by, digits), Tp = Tp == 0 ? 0 : At(Tp + by, digits),
        };
    }

    /// <summary>A size the broker takes, nearest to <paramref name="lots"/>.</summary>
    public static double BrokerLots(double lots, EngineSpec t)
    {
        var step = t.VolumeStep > 0 ? t.VolumeStep : 0.01;
        var steps = Math.Round((double.IsFinite(lots) ? lots : 0) / step, MidpointRounding.AwayFromZero);
        return Math.Round(Math.Max(t.VolumeMin, Math.Min(t.VolumeMax, steps * step)), 8);
    }

    /// <summary>Why this order cannot be sent as it is drawn, in words, or null when it can.</summary>
    /// <param name="stopRule">The trader's own rule that asks for a stop, in its own words; null when they have none.</param>
    public string? Problem(Quote q, EngineSpec t, string? stopRule = null)
    {
        var entry = EntryAt(q);
        if (!(entry > 0)) return Kind == Market ? "Waiting for a live price." : "Enter the price.";
        if (Kind != Market && KindAt(Buy, Entry, q) != (Kind == StopLimit ? Stop : Kind))
            return $"The price has passed your entry, so this can’t be a {Kind.Replace('_', ' ')} there now. Move the entry, or cancel.";
        if (Sl == 0 && stopRule is not null) return $"Your rule: {stopRule}. Add a stop.";
        if (Kind == StopLimit && !(LimitPrice > 0)) return "Enter the limit price.";
        if (Kind == StopLimit && Sl == 0) return "A stop limit order needs a stop.";
        if (!(Sl >= 0)) return "Enter the stop, or remove it.";
        if (!(Tp >= 0)) return "Enter the target, or remove it.";
        if (Sl > 0 && (Buy ? Sl >= entry : Sl <= entry)) return $"The stop must be {(Buy ? "below" : "above")} the entry.";
        if (Tp > 0 && (Buy ? Tp <= entry : Tp >= entry)) return $"The target must be {(Buy ? "above" : "below")} the entry.";
        return SizeProblem(Lots, t);
    }

    /// <summary>What the order is, in words: "▲ Buy limit".</summary>
    public string Words => $"{(Buy ? "▲ Buy" : "▼ Sell")}{(Kind == Market ? " now" : $" {Kind.Replace('_', ' ')}")}";

    /// <summary>
    /// Money at the stop or target. Null when there is none, or when the broker
    /// has not said what a tick is worth. Swap and commission are not included.
    /// </summary>
    public double? MoneyAt(double level, Quote q, EngineSpec t) => MoneyAtLevel(Buy, EntryAt(q), level, Lots, t);

    public static double? MoneyAtLevel(bool buy, double entry, double level, double lots, EngineSpec? t)
    {
        if (t is null || !(t.TickSize > 0) || !(t.TickValue > 0) || !(entry > 0) || !(level > 0) || !(lots > 0)) return null;
        return (level - entry) * (buy ? 1 : -1) * lots * t.TickValue / t.TickSize;
    }

    /// <summary>The order as the engine takes it.</summary>
    public JsonObject Command()
    {
        var o = Kind == Market
            ? new JsonObject { ["type"] = "market", ["side"] = Buy ? "buy" : "sell" }
            : new JsonObject { ["type"] = "pending", ["kind"] = $"{(Buy ? "buy" : "sell")}_{Kind}", ["price"] = Entry };
        o["symbol"] = Symbol;
        o["volume"] = Lots;
        o["sl"] = Sl;
        o["tp"] = Tp;
        if (Kind != Market && LimitPrice > 0) o["stop_limit"] = LimitPrice;
        if (Kind != Market && Expiry > 0) o["expiry"] = Expiry;
        o["comment"] = "chart";
        return o;
    }

    /// <summary>
    /// The engine's own two doors: one takes an order without a stop, which its
    /// owner may place unless their rules ask for one, the other expects one.
    /// </summary>
    public string Endpoint => Sl == 0 ? "/one-click" : "/mutate";

    /// <summary>Why a size someone set cannot be sent, or null. It is never moved into the broker's range: a price typed as lots would become the largest order there is.</summary>
    public static string? SizeProblem(double lots, EngineSpec t)
    {
        if (!double.IsFinite(lots) || lots <= 0) return "Enter a size in lots.";
        if (lots > t.VolumeMax + 1e-9) return $"The most you can enter is {Plain(t.VolumeMax)} lots.";
        if (lots < t.VolumeMin - 1e-9) return $"The least you can enter is {Plain(t.VolumeMin)} lots.";
        var steps = lots / (t.VolumeStep > 0 ? t.VolumeStep : 0.01);
        return Math.Abs(steps - Math.Round(steps)) > 1e-6 ? $"The size must go up in steps of {Plain(t.VolumeStep)} lots." : null;
    }

    /// <summary>The size a press of plus or minus gives. From a size the broker does not take, it starts again at the smallest.</summary>
    public static double Stepped(double lots, int by, EngineSpec t)
    {
        if (SizeProblem(lots, t) is not null) return t.VolumeMin;
        return BrokerLots(lots + by * (t.VolumeStep > 0 ? t.VolumeStep : 0.01), t);
    }

    /// <summary>Lots for a risk in money or in percent of equity, never rounded up past the risk asked for.</summary>
    /// <param name="mode">"lots", "cash" or "percent".</param>
    public static (double Lots, double Risk, string? Error) Sized(string mode, double value, double equity, double entry, double stop, EngineSpec? t)
    {
        static (double, double, string?) No(string why) => (0, 0, why);
        static bool Good(double v) => double.IsFinite(v) && v > 0;
        if (t is null || !Good(t.TickSize) || !Good(t.TickValue) || !Good(t.VolumeStep) || !Good(t.VolumeMin) || !Good(t.VolumeMax))
            return No("Waiting for the account’s terms for this market.");
        if (!Good(value)) return No("Type a number above 0.");
        if (!Good(entry)) return No("Waiting for a live price.");
        if (!Good(stop) || entry == stop) return No("Sizing by risk needs a stop. Add one, or choose a size in lots.");
        if (mode == "percent" && (value > 100 || !Good(equity))) return No("Use a percent between 0 and 100.");
        var perLot = Math.Abs(entry - stop) / t.TickSize * t.TickValue;
        var raw = mode == "lots" ? value : (mode == "percent" ? equity * value / 100 : value) / perLot;
        if (mode == "lots" && SizeProblem(raw, t) is { } wrong) return No(wrong);
        if (raw > t.VolumeMax + 1e-9) return No($"That risk works out at {Plain(Math.Round(raw, 2))} lots. The most you can enter is {Plain(t.VolumeMax)} lots.");
        var lots = Math.Round(Math.Floor(raw / t.VolumeStep + 1e-9) * t.VolumeStep, 8);
        return lots + 1e-9 < t.VolumeMin
            ? No($"That is less than the smallest size this account takes, {Plain(t.VolumeMin)} lots.")
            : (lots, perLot * lots, null);
    }

    /// <summary>The lots of a trade that <paramref name="percent"/> closes, on the broker's step; null when it is too small to split.</summary>
    public static double? Part(double lots, double percent, EngineSpec? t)
    {
        if (t is null || !(t.VolumeStep > 0)) return null;
        var cut = Math.Round(Math.Floor(lots * percent / 100 / t.VolumeStep + 1e-9) * t.VolumeStep, 8);
        return cut > 0 && cut >= t.VolumeMin - 1e-9 && lots - cut >= t.VolumeMin - 1e-9 ? cut : null;
    }

    /// <summary>A number as it is typed, in the reader's own language or with a point. Null when it is not one.</summary>
    public static double? Typed(string? text)
    {
        var t = (text ?? "").Trim().Replace(" ", "").Replace(',', '.');
        return t.Length > 0 && t.Count(c => c == '.') <= 1 && t.All(c => char.IsAsciiDigit(c) || c == '.')
               && double.TryParse(t, NumberStyles.AllowDecimalPoint, CultureInfo.InvariantCulture, out var v) && double.IsFinite(v) ? v : null;
    }

    public static string Plain(double v) => v.ToString("0.########", CultureInfo.InvariantCulture);
}
