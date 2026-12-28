using System.Globalization;
using System.Text.Json;

namespace Kedge.Desktop.Windows.Core;

/// <summary>An open position, as the broker holds it.</summary>
public sealed record EnginePosition(
    long Ticket, string Symbol, bool IsBuy, double Volume, double PriceOpen, double Sl, double Tp,
    double Profit, double Swap, double Commission, long TimeOpen, string Comment = "")
{
    /// <summary>Profit with swap and commission: what closing now would come to.</summary>
    public double Net => Profit + Swap + Commission;
}

/// <summary>A pending order waiting at the broker.</summary>
public sealed record EngineOrder(long Ticket, string Symbol, string Kind, double Volume, double Price, double Sl, double Tp, long TimeSetup,
    double StopLimit = 0, long Expiry = 0, string Comment = "")
{
    public bool IsBuy => Kind.StartsWith("buy", StringComparison.OrdinalIgnoreCase);
}

/// <summary>
/// What the engine on this PC reports about the account it is logged in to
/// (its local /state): the login it is really on, the money, the open trades,
/// and the broker's own terms and prices.
/// </summary>
public sealed record EngineSnapshot(
    long Login, string Server, string Currency, string? AccountMode,
    double Balance, double Equity, double Margin, double MarginFree,
    bool TransportUp, string? BrokerError, bool Armed,
    IReadOnlyList<EnginePosition> Positions, IReadOnlyList<EngineOrder> Orders,
    IReadOnlyDictionary<string, int> Digits, IReadOnlyDictionary<string, Quote> Quotes)
{
    /// <summary>The broker's terms by its own symbol names.</summary>
    public IReadOnlyDictionary<string, EngineSpec> Specs { get; init; } = new Dictionary<string, EngineSpec>();

    /// <summary>Requests the broker has not settled yet.</summary>
    public IReadOnlyList<string> Uncertain { get; init; } = Array.Empty<string>();

    /// <summary>Trades the owner merged into one, as lists of tickets.</summary>
    public IReadOnlyList<IReadOnlyList<long>> TradeGroups { get; init; } = Array.Empty<IReadOnlyList<long>>();
    /// <summary>Orders that stopped half-way, for the trader to finish or cancel.</summary>
    public IReadOnlyList<UnfinishedOrder> Unfinished { get; init; } = Array.Empty<UnfinishedOrder>();

    /// <summary>The day so far: what the account was worth when it began and since. Null until the engine has it.</summary>
    public DaySoFar? Today { get; init; }

    /// <summary>
    /// The broker's own name for a chart market, when exactly one of its markets
    /// is it. None or several is null: an order is never sent on a guess.
    /// </summary>
    public string? BrokerSymbol(string chartSymbol)
    {
        var exact = Specs.Keys.Where(k => string.Equals(k, chartSymbol.Trim(), StringComparison.OrdinalIgnoreCase)).ToList();
        if (exact.Count == 1) return exact[0];
        var like = Specs.Keys.Where(k => SameMarket(k, chartSymbol)).ToList();
        return like.Count == 1 ? like[0] : null;
    }

    /// <summary>The engine's /state answer, or null when it is not one.</summary>
    public static EngineSnapshot? Parse(string? json)
    {
        if (string.IsNullOrWhiteSpace(json)) return null;
        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object) return null;
            var engine = root.TryGetProperty("engine", out var e) && e.ValueKind == JsonValueKind.Object ? e : default;

            var positions = new List<EnginePosition>();
            foreach (var p in Items(root, "positions"))
            {
                positions.Add(new EnginePosition(
                    Long(p, "ticket"), Str(p, "symbol"), Str(p, "side") != "sell", Num(p, "volume"), Num(p, "price_open"), Num(p, "sl"), Num(p, "tp"),
                    Num(p, "profit"), Num(p, "swap"), Num(p, "commission"), Long(p, "time_open"), Str(p, "comment")));
            }
            var orders = new List<EngineOrder>();
            foreach (var o in Items(root, "orders"))
            {
                orders.Add(new EngineOrder(Long(o, "ticket"), Str(o, "symbol"), Str(o, "kind"), Num(o, "volume"), Num(o, "price"), Num(o, "sl"), Num(o, "tp"), Long(o, "time_setup"),
                    Num(o, "stop_limit"), Long(o, "expiry"), Str(o, "comment")));
            }
            var digits = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
            var terms = new Dictionary<string, EngineSpec>(StringComparer.OrdinalIgnoreCase);
            if (root.TryGetProperty("specs", out var specs) && specs.ValueKind == JsonValueKind.Object)
            {
                foreach (var spec in specs.EnumerateObject())
                {
                    if (spec.Value.ValueKind == JsonValueKind.Object && spec.Value.TryGetProperty("digits", out var d) && d.TryGetInt32(out var n) && n is >= 0 and <= 12)
                    {
                        digits[spec.Name] = n;
                        var v = spec.Value;
                        terms[spec.Name] = new EngineSpec(spec.Name, n, Num(v, "point"), Num(v, "tick_size"), Num(v, "tick_value"),
                            Num(v, "volume_min"), Num(v, "volume_step"), Num(v, "volume_max"), Num(v, "reference_price"), Num(v, "contract_size"));
                    }
                }
            }
            var quotes = new Dictionary<string, Quote>(StringComparer.OrdinalIgnoreCase);
            if (root.TryGetProperty("quotes", out var qs) && qs.ValueKind == JsonValueKind.Object)
            {
                foreach (var q in qs.EnumerateObject())
                {
                    if (ReadTick(q.Value, q.Name) is { } tick) quotes[q.Name] = tick;
                }
            }
            return new EngineSnapshot(
                Long(root, "login"), Str(root, "server"), Str(root, "currency"), StrOrNull(root, "account_mode"),
                Num(root, "balance"), Num(root, "equity"), Num(root, "margin"), Num(root, "margin_free"),
                engine.ValueKind == JsonValueKind.Object && engine.TryGetProperty("transport_up", out var up) && up.ValueKind == JsonValueKind.True,
                engine.ValueKind == JsonValueKind.Object ? StrOrNull(engine, "broker_error") : null,
                engine.ValueKind == JsonValueKind.Object && engine.TryGetProperty("armed", out var armed) && armed.ValueKind == JsonValueKind.True,
                positions, orders, digits, quotes)
            {
                Specs = terms,
                Uncertain = engine.ValueKind == JsonValueKind.Object && engine.TryGetProperty("uncertain", out var u) && u.ValueKind == JsonValueKind.Array
                    ? u.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.String).Select(x => x.GetString()!).ToList() : Array.Empty<string>(),
                TradeGroups = root.TryGetProperty("trade_groups", out var g) && g.ValueKind == JsonValueKind.Array
                    ? g.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.Array)
                        .Select(x => (IReadOnlyList<long>)x.EnumerateArray().Where(n => n.TryGetInt64(out _)).Select(n => n.GetInt64()).ToList()).ToList()
                    : Array.Empty<IReadOnlyList<long>>(),
                Today = DaySoFar.Read(root),
                Unfinished = UnfinishedOrder.Read(root),
            };
        }
        catch (JsonException)
        {
            return null;
        }
    }

    /// <summary>One "tick" event from the engine's stream, under the broker's own symbol name.</summary>
    public static Quote? ParseTick(string? json)
    {
        if (string.IsNullOrWhiteSpace(json)) return null;
        try
        {
            using var doc = JsonDocument.Parse(json);
            return ReadTick(doc.RootElement, null);
        }
        catch (JsonException)
        {
            return null;
        }
    }

    private static Quote? ReadTick(JsonElement row, string? fallbackSymbol)
    {
        if (row.ValueKind != JsonValueKind.Object) return null;
        var symbol = Str(row, "symbol");
        if (symbol.Length == 0) symbol = fallbackSymbol ?? "";
        var bid = Num(row, "bid");
        var ask = Num(row, "ask");
        if (symbol.Length == 0 || !(bid > 0) || !(ask > 0)) return null;
        return new Quote(symbol, bid, ask, Long(row, "time_ms"));
    }

    /// <summary>
    /// The broker's name for a market is the chart's name, sometimes with a
    /// suffix ("XAUUSD+", "XAUUSD.r"): the same letters and digits, then nothing
    /// or something that is not a letter or digit.
    /// </summary>
    public static bool SameMarket(string brokerSymbol, string chartSymbol)
    {
        var b = brokerSymbol.Trim();
        var c = chartSymbol.Trim();
        if (c.Length == 0 || !b.StartsWith(c, StringComparison.OrdinalIgnoreCase)) return false;
        return b.Length == c.Length || !char.IsLetterOrDigit(b[c.Length]);
    }

    /// <summary>"XAUUSD" for "XAUUSD+": the market without the broker's suffix.</summary>
    public static string Plain(string brokerSymbol)
    {
        var s = brokerSymbol.Trim();
        var end = 0;
        while (end < s.Length && char.IsLetterOrDigit(s[end])) end++;
        return (end == 0 ? s : s[..end]).ToUpperInvariant();
    }

    /// <summary>The broker's digits for a chart market, or null when the broker has not listed it yet.</summary>
    public int? DigitsFor(string chartSymbol)
    {
        foreach (var (name, digits) in Digits)
        {
            if (SameMarket(name, chartSymbol)) return digits;
        }
        return null;
    }

    /// <summary>The broker's latest price for a chart market, named as the chart names it.</summary>
    public Quote? QuoteFor(string chartSymbol)
    {
        foreach (var (name, quote) in Quotes)
        {
            if (SameMarket(name, chartSymbol)) return quote with { Symbol = chartSymbol.Trim().ToUpperInvariant() };
        }
        return null;
    }

    private static IEnumerable<JsonElement> Items(JsonElement root, string name) =>
        root.TryGetProperty(name, out var list) && list.ValueKind == JsonValueKind.Array
            ? list.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.Object).ToList()
            : Enumerable.Empty<JsonElement>();

    private static string Str(JsonElement o, string name) =>
        o.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() ?? "" : "";

    private static string? StrOrNull(JsonElement o, string name) =>
        o.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(v.GetString()) ? v.GetString() : null;

    private static double Num(JsonElement o, string name) =>
        o.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetDouble(out var d) && double.IsFinite(d) ? d : 0;

    private static long Long(JsonElement o, string name) =>
        o.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number && v.TryGetInt64(out var n) ? n : 0;
}

/// <summary>An order that stopped half-way (gd-core order_plan.rs): what is in place, what is not, and the two buttons.</summary>
public sealed record UnfinishedOrder(string Id, string Title, IReadOnlyList<string> InPlace, IReadOnlyList<string> Missing, string? Finish, string FinishNote, string? Cancel, string CancelNote)
{
    internal static IReadOnlyList<UnfinishedOrder> Read(JsonElement root)
    {
        if (!root.TryGetProperty("unfinished", out var all) || all.ValueKind != JsonValueKind.Array) return Array.Empty<UnfinishedOrder>();
        static string S(JsonElement o, string k) => o.TryGetProperty(k, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() ?? "" : "";
        static List<string> L(JsonElement o, string k) => o.TryGetProperty(k, out var v) && v.ValueKind == JsonValueKind.Array
            ? v.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.String).Select(x => x.GetString()!).ToList() : new();
        static string? Button(JsonElement o, string k) => S(o, k) is { Length: > 0 } words ? words : null;
        return all.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.Object && S(x, "id").Length > 0)
            .Select(x => new UnfinishedOrder(S(x, "id"), S(x, "title"), L(x, "in_place"), L(x, "missing"), Button(x, "finish"), S(x, "finish_note"), Button(x, "cancel"), S(x, "cancel_note"))).ToList();
    }

    /// <summary>What a finish came to: whole, or why not.</summary>
    public static string Came(System.Text.Json.Nodes.JsonNode? answer)
    {
        if (answer?["ok"]?.GetValue<bool>() == true) return "Done. Everything is in place.";
        var why = answer?["stopped"]?.GetValue<string>() ?? string.Join(". ", (answer?["missing"] as System.Text.Json.Nodes.JsonArray ?? new()).Select(x => x?.GetValue<string>()));
        return $"Still not finished. {(why.Length > 0 ? why.TrimEnd('.') + "." : "Check your trades.")}";
    }
}

/// <summary>Where the day stands: the account's worth when it began (UTC), through it, and the loss limit in force.</summary>
public sealed record DaySoFar(double StartEquity, IReadOnlyList<double> Equity, IReadOnlyList<long> TimesMs, double LossLimitPct, bool LossLimitAll, int Losses, int LossStreak,
    IReadOnlyList<(long DayMs, double Equity)> Days)
{
    /// <summary>How the start is known when the engine was not running at midnight: "worked out from today's closed trades".</summary>
    public string StartNote { get; init; } = "";
    /// <summary>What today's percentage is measured against: the start, carried over money paid in or out today.</summary>
    public double ShareStart { get; init; }
    public double ForPercent => ShareStart > 0 ? ShareStart : StartEquity;

    internal static DaySoFar? Read(JsonElement root)
    {
        if (!root.TryGetProperty("today", out var t) || t.ValueKind != JsonValueKind.Object) return null;
        static double N(JsonElement o, string k) => o.TryGetProperty(k, out var v) && v.ValueKind == JsonValueKind.Number ? v.GetDouble() : 0;
        static List<double> L(JsonElement o, string k) => o.TryGetProperty(k, out var v) && v.ValueKind == JsonValueKind.Array
            ? v.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.Number).Select(x => x.GetDouble()).ToList() : new();
        var equity = L(t, "equity");
        var times = L(t, "equity_ms").Select(x => (long)x).ToList();
        return new DaySoFar(N(t, "start_equity"), equity, times.Count == equity.Count ? times : new List<long>(), N(t, "loss_limit_pct"),
            t.TryGetProperty("loss_limit_all", out var all) && all.ValueKind == JsonValueKind.True, (int)N(t, "losses"), (int)N(t, "loss_streak"),
            t.TryGetProperty("days", out var d) && d.ValueKind == JsonValueKind.Array
                ? d.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.Object).Select(x => ((long)N(x, "day_ms"), N(x, "equity"))).ToList() : new())
            { ShareStart = N(t, "share_start"), StartNote = t.TryGetProperty("start_note", out var how) && how.ValueKind == JsonValueKind.String ? how.GetString() ?? "" : "" };
    }
}

/// <summary>What the screens may show from the engine, and in which words.</summary>
public static class AccountView
{
    /// <summary>
    /// The broker's figures (balance, equity, trades, prices, digits) are shown
    /// only when the engine is logged in to the broker on the account that was
    /// chosen. Another account's figures are never shown under this one's name.
    /// </summary>
    public static bool ShowsBroker(EngineSnapshot? snapshot, long expectedLogin) =>
        snapshot is { TransportUp: true } && expectedLogin > 0 && snapshot.Login == expectedLogin;

    /// <summary>The status line: whose prices are on screen, and how the account is getting on.</summary>
    public static string StatusLine(TradingAccount? account, AccountStatus? status, string publicPrices)
    {
        if (account is null || status is null) return $"{publicPrices} No account in use.";
        if (status.Link == Link.Connected)
            return account.Paper ? $"{publicPrices} {account.Name}, paper account: pretend money.{(status.Armed ? "" : " Trading is paused.")}"
                : $"● Your broker's prices: {account.Name}, {AccountWords.Where(account)}. {(status.Armed ? "Armed." : "Disarmed.")}";
        var title = status.Title.EndsWith('…') ? status.Title : status.Title.TrimEnd('.') + ".";
        return $"{publicPrices} Public prices, not your broker's. {account.Name}: {title}";
    }

    /// <summary>"▼ Sell 0.02 Gold at 2650.15": direction by arrow and word, never colour alone.</summary>
    public static string PositionTitle(EnginePosition p, int digits) =>
        $"{(p.IsBuy ? "▲ Buy" : "▼ Sell")} {Lots(p.Volume)} {MarketNames.Friendly(EngineSnapshot.Plain(p.Symbol))} at {PriceAxis.FormatPrice(p.PriceOpen, digits)}";

    /// <summary>The running result with its arrow and sign, in the account's currency.</summary>
    public static string PositionResult(EnginePosition p, string currency) => Money.Words(p.Net, currency);

    public static string PositionDetail(EnginePosition p, int digits) => StopAndTarget(p.Sl, p.Tp, digits);

    /// <summary>"▲ Buy limit 0.10 EUR/USD at 1.05120".</summary>
    public static string OrderTitle(EngineOrder o, int digits)
    {
        var kind = o.Kind.Replace('_', ' ').Trim();
        if (kind.Length > 0) kind = char.ToUpperInvariant(kind[0]) + kind[1..];
        return $"{(o.IsBuy ? "▲" : "▼")} {kind} {Lots(o.Volume)} {MarketNames.Friendly(EngineSnapshot.Plain(o.Symbol))} at {PriceAxis.FormatPrice(o.Price, digits)}";
    }

    public static string OrderDetail(EngineOrder o, int digits) => StopAndTarget(o.Sl, o.Tp, digits);

    private static string StopAndTarget(double sl, double tp, int digits) =>
        $"{(sl > 0 ? $"Stop {PriceAxis.FormatPrice(sl, digits)}" : "No stop")} · {(tp > 0 ? $"Target {PriceAxis.FormatPrice(tp, digits)}" : "No target")}";

    private static string Lots(double volume) => volume.ToString("0.00", CultureInfo.InvariantCulture);
}
