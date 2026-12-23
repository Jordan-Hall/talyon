namespace Kedge.Desktop.Windows.Core;

/// <summary>The member's market list: what kind each market is, and what the list starts from (web/src/pages/markets.tsx, trading/markets.ts).</summary>
public static class Markets
{
    public static readonly string[] Usual = { "EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF", "NZDUSD", "SP500", "NAS100", "GER40", "BTCUSD", "ETHUSD" };
    public static readonly string[] Kinds = { "All", "Open", "Metals", "Forex", "Indices", "Crypto", "Energy" };
    public const int Most = 60;

    private static readonly string[] Currencies = { "USD", "EUR", "GBP", "JPY", "CHF", "AUD", "NZD", "CAD", "SEK", "NOK", "SGD", "HKD", "MXN", "ZAR", "PLN", "TRY", "CNH", "DKK", "HUF", "CZK" };
    private static readonly string[] Coins = { "BTC", "ETH", "SOL", "XRP", "LTC", "ADA", "DOGE", "BNB" };
    private static readonly string[] Energy = { "USOIL", "UKOIL", "WTI", "XTI", "BRENT", "XBR", "NGAS", "XNG", "NATGAS" };
    private static readonly string[] Indices = { "NAS100", "USTEC", "US100", "US30", "US500", "SPX", "SP500", "GER", "DE40", "DE30", "UK100", "DXY", "USDX", "JP225", "FRA40", "EU50", "AUS200", "HK50", "US2000" };

    public static string Kind(string symbol)
    {
        var s = EngineSnapshot.Plain(symbol).ToUpperInvariant();
        bool Starts(string[] names) => names.Any(n => s.StartsWith(n, StringComparison.Ordinal));
        if (Starts(new[] { "XAU", "XAG", "XPT", "XPD", "GOLD", "SILVER" })) return "Metals";
        if (Starts(Energy)) return "Energy";
        if (Starts(Coins)) return "Crypto";
        if (Starts(Indices)) return "Indices";
        return s.Length >= 6 && Currencies.Contains(s[..3]) && Currencies.Contains(s[3..6]) ? "Forex" : "Other";
    }

    /// <summary>What a quoted price step is worth calling a pip; null where the word is not used, so the spread is shown as a price.</summary>
    public static double? Pip(string symbol, int digits) => Kind(symbol) switch
    {
        "Forex" => EngineSnapshot.Plain(symbol).ToUpperInvariant().Contains("JPY") ? 0.01 : 0.0001,
        _ => null,
    };

    public static string Spread(string symbol, Quote q, int digits)
    {
        if (!(q.Bid > 0) || !(q.Ask >= q.Bid)) return "—";
        return Pip(symbol, digits) is { } pip ? $"{((q.Ask - q.Bid) / pip).ToString("0.0", System.Globalization.CultureInfo.InvariantCulture)} pips" : PriceAxis.FormatPrice(q.Ask - q.Bid, digits);
    }

    /// <summary>The list with every market that has a trade or an order on it added.</summary>
    public static List<string> With(IEnumerable<string> list, IEnumerable<string> traded)
    {
        var all = list.ToList();
        foreach (var s in traded) if (!all.Any(a => EngineSnapshot.SameMarket(s, a) || string.Equals(a, s, StringComparison.OrdinalIgnoreCase))) all.Add(s);
        return all;
    }

    public static List<string> Toggle(IReadOnlyList<string> list, string symbol) =>
        list.Contains(symbol) ? list.Count > 1 ? list.Where(s => s != symbol).ToList() : list.ToList() : list.Append(symbol).Take(Most).ToList();

    public static List<string> Find(IEnumerable<string> all, string query) => all.Distinct()
        .Where(s => query.Trim().Length == 0 || s.Contains(query.Trim(), StringComparison.OrdinalIgnoreCase) || MarketNames.Friendly(EngineSnapshot.Plain(s)).Contains(query.Trim(), StringComparison.OrdinalIgnoreCase) || Kind(s).Contains(query.Trim(), StringComparison.OrdinalIgnoreCase))
        .OrderBy(s => s.StartsWith(query.Trim(), StringComparison.OrdinalIgnoreCase) ? 0 : 1).ThenBy(s => s, StringComparer.Ordinal).Take(80).ToList();
}

/// <summary>Changes to a signal channel's own rules, made over the engine's newest settings (web/src/trading/advanced.tsx).</summary>
public static class ChannelRules
{
    public static readonly string[] Keys = { "take_profit_plan", "zone_entry", "range_layers", "max_layers", "ladder_layers", "layer_gap_pips", "entry_offset_pips", "layer_weights", "accept_relayers" };

    private static System.Text.Json.Nodes.JsonObject? Channel(System.Text.Json.Nodes.JsonObject settings, long id) => J.List(settings, "signal_channels").FirstOrDefault(c => J.L(c, "id") == id);

    public static string? Problem(System.Text.Json.Nodes.JsonObject draft)
    {
        var plan = J.List(draft, "take_profit_plan");
        if (plan.Any(p => J.D(p, "target") < 1)) return "Each step needs a target number, from 1.";
        return plan.Sum(p => J.D(p, "close_pct")) > 100.0001 ? "The target steps must close 100% or less in total." : null;
    }

    /// <summary>Only what the form shows is written; everything else about the channel stays as the engine has it.</summary>
    public static void Save(System.Text.Json.Nodes.JsonObject settings, System.Text.Json.Nodes.JsonObject draft)
    {
        if (Channel(settings, J.L(draft, "id")) is not { } c) throw new InvalidOperationException("This channel is no longer on the account. Nothing was saved.");
        foreach (var k in Keys) if (draft.ContainsKey(k)) c[k] = draft[k]?.DeepClone();
        if (J.N(J.O(draft, "exit"), "broker_target") is null) return;
        var exit = J.O(c, "exit") ?? new System.Text.Json.Nodes.JsonObject();
        exit["broker_target"] = draft["exit"]!["broker_target"]!.DeepClone();
        c["exit"] = exit.Parent is null ? exit : exit.DeepClone();
    }

    public static void SetMode(System.Text.Json.Nodes.JsonObject settings, long id, string mode)
    {
        if (Channel(settings, id) is not { } c) throw new InvalidOperationException("This channel is no longer on the account. Nothing was changed.");
        c["mode"] = mode;
    }

    /// <summary>The brand's setup over the member's own. Its mode is kept; a new channel starts off.</summary>
    public static void UseSetup(System.Text.Json.Nodes.JsonObject settings, System.Text.Json.Nodes.JsonObject channel)
    {
        var id = J.L(channel, "id");
        var has = Channel(settings, id);
        var next = (System.Text.Json.Nodes.JsonObject?)has?.DeepClone() ?? new System.Text.Json.Nodes.JsonObject();
        foreach (var (key, value) in J.O(channel, "setup") ?? new System.Text.Json.Nodes.JsonObject()) next[key] = value?.DeepClone();
        next["id"] = id;
        next["name"] = J.S(channel, "name");
        next["mode"] = has is null ? "off" : J.S(has, "mode");
        if (settings["signal_channels"] is not System.Text.Json.Nodes.JsonArray list) settings["signal_channels"] = list = new System.Text.Json.Nodes.JsonArray();
        var at = has is null ? -1 : list.IndexOf(has);
        if (at >= 0) list[at] = next; else list.Add(next);
    }
}
