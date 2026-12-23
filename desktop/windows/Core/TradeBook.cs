using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>The trader's own rules that ask for a stop on a new trade (web/src/trading/rules.ts). None is the usual case.</summary>
public sealed record StopRule(string Text, IReadOnlyList<string> Symbols)
{
    public static List<StopRule> Read(JsonNode? book)
    {
        var list = new List<StopRule>();
        foreach (var entry in (book as JsonObject)?["rules"] as JsonArray ?? new JsonArray())
        {
            if (entry is not JsonObject e || e["rule"] is not JsonObject rule || rule["when"] is not JsonObject when || rule["limit"] is not JsonObject limit) continue;
            if (Str(when["event"]) != "entry" || Str(when["who"]) == "auto" || Str(limit["metric"]) != "has_stop" || ChartBox.Num(limit["value"]) != 0) continue;
            list.Add(new StopRule(Str(e["text"]) is { Length: > 0 } text ? text : "Every trade carries a stop",
                (when["symbols"] as JsonArray ?? new JsonArray()).Select(Str).Where(s => s.Length > 0).ToList()));
        }
        return list;
    }

    /// <summary>The rule that asks for a stop on this market, in its own words, or null. Markets match by their start, as in the engine.</summary>
    public static string? For(IReadOnlyList<StopRule> rules, string symbol) =>
        rules.FirstOrDefault(r => r.Symbols.Count == 0 || r.Symbols.Any(s => symbol.StartsWith(s, StringComparison.OrdinalIgnoreCase)))?.Text;

    private static string Str(JsonNode? n) => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";
}

/// <summary>Trades their owner merged into one (web/src/trading/groups.ts).</summary>
public sealed record MergedTrade(long Id, string Symbol, bool Buy, IReadOnlyList<TradeRow> Trades);

/// <param name="Unconfirmed">The ticket whose change had no answer: nothing after it was sent.</param>
public sealed record GroupResult(int Done, int Skipped, IReadOnlyList<string> Refused, long? Unconfirmed)
{
    public string Words(int total)
    {
        var words = new List<string> { $"{Done} of {total} confirmed by the broker." };
        if (Skipped > 0) words.Add($"{Skipped} left unchanged (not possible there).");
        if (Refused.Count > 0) words.Add($"Refused: {string.Join("; ", Refused)}.");
        if (Unconfirmed is { } n) words.Add($"#{n} is not confirmed yet, so the rest were not sent. Check your trades before trying again.");
        return string.Join(' ', words);
    }
}

public static class TradeGroups
{
    /// <summary>
    /// The merged trades as they are open now. Only the listed tickets belong:
    /// a trade opened later on the same market and side is not pulled in.
    /// </summary>
    public static List<MergedTrade> Merged(EngineSnapshot s)
    {
        var all = s.Positions.Select(TradeRow.Of).Concat(s.Orders.Select(TradeRow.Of)).ToList();
        var groups = new List<MergedTrade>();
        foreach (var tickets in s.TradeGroups)
        {
            var found = tickets.Select(n => all.FirstOrDefault(t => t.Ticket == n)).OfType<TradeRow>().ToList();
            if (found.Count == 0) continue;
            var trades = found.Where(t => t.Symbol == found[0].Symbol && t.Buy == found[0].Buy).ToList();
            if (trades.Count >= 2) groups.Add(new MergedTrade(trades.Min(t => t.Ticket), found[0].Symbol, found[0].Buy, trades));
        }
        return groups;
    }

    /// <summary>Why these cannot be one trade, or null when they can.</summary>
    public static string? Problem(IReadOnlyList<TradeRow> trades) =>
        trades.Count < 2 ? "Choose at least two trades."
        : trades.Any(t => t.Symbol != trades[0].Symbol) ? "Choose trades on one market."
        : trades.Any(t => t.Buy != trades[0].Buy) ? "Choose all buys or all sells." : null;

    /// <summary>What an action asks of one trade, or null where it cannot be done.</summary>
    /// <param name="action">"close", "breakeven", "partial" or "edit".</param>
    /// <param name="sl">For an edit: the new stop, or null to leave each trade's own.</param>
    public static JsonObject? Operation(EngineSnapshot s, TradeRow t, string action, double percent = 0, double? sl = null, double? tp = null) => action switch
    {
        "close" => t.Pending ? TradeRow.Cancel : TradeRow.Close,
        "breakeven" => t.Pending ? null : t.Breakeven,
        "partial" => t.Pending ? null : OrderDraft.Part(t.Volume, percent, s.Specs.GetValueOrDefault(t.Symbol)) is { } lots ? TradeRow.PartOf(lots) : null,
        "edit" => t.Edit(sl ?? t.Sl, tp ?? t.Tp),
        _ => null,
    };

    /// <summary>
    /// One request per trade, and no other. A clear refusal is noted and the rest
    /// carry on; an answer that never came stops it, since sending more without
    /// knowing is how a trade is changed twice.
    /// </summary>
    public static async Task<GroupResult> RunAsync(IReadOnlyList<TradeRow> trades, Func<TradeRow, JsonObject?> operation, Func<TradeRow, JsonObject, Task<OrderOutcome>> send)
    {
        var (done, skipped) = (0, 0);
        var refused = new List<string>();
        foreach (var t in trades)
        {
            if (operation(t) is not { } op) { skipped++; continue; }
            var outcome = await send(t, op).ConfigureAwait(false);
            if (outcome.State == OrderState.Unknown) return new GroupResult(done, skipped, refused, t.Ticket);
            if (outcome.State == OrderState.Placed) done++;
            else refused.Add($"#{t.Ticket}: {outcome.Words.TrimEnd('.')}");
        }
        return new GroupResult(done, skipped, refused, null);
    }
}

/// <summary>One of the account's deals: money in or out of a trade, as the broker booked it.</summary>
public sealed record Deal(long Ticket, long Position, long Time, string Symbol, string Side, string Entry, double Volume, double Price, double Profit, double Swap, double Commission, string Comment)
{
    public static List<Deal> Read(string json)
    {
        var list = new List<Deal>();
        try
        {
            using var doc = JsonDocument.Parse(json);
            if (doc.RootElement.ValueKind != JsonValueKind.Array) return list;
            foreach (var d in doc.RootElement.EnumerateArray())
            {
                if (d.ValueKind != JsonValueKind.Object) continue;
                double N(string k) => d.TryGetProperty(k, out var v) && v.ValueKind == JsonValueKind.Number ? v.GetDouble() : 0;
                string T(string k) => d.TryGetProperty(k, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString()! : "";
                list.Add(new Deal((long)N("ticket"), (long)N("position_id"), (long)N("time"), T("symbol"), T("side"), T("entry"),
                    N("volume"), N("price"), N("profit"), N("swap"), N("commission"), T("comment")));
            }
        }
        catch (JsonException) { list.Clear(); }
        return list;
    }
}

/// <summary>A trade that has closed, put together from its deals.</summary>
public sealed record ClosedTrade(long Position, string Symbol, bool Buy, double Volume, double Open, double Close, long OpenTime, long CloseTime, double Net, string Comment)
{
    /// <summary>Everything it was put together from, oldest first.</summary>
    public IReadOnlyList<Deal> Deals { get; init; } = Array.Empty<Deal>();

    /// <summary>Newest first. One whose opening is older than what was read is left out: its result could not be told in full.</summary>
    public static List<ClosedTrade> From(IEnumerable<Deal> deals)
    {
        var list = new List<ClosedTrade>();
        foreach (var trade in deals.Where(d => d.Symbol.Length > 0 && d.Position != 0).GroupBy(d => d.Position))
        {
            var ins = trade.Where(d => d.Entry == "in").OrderBy(d => d.Time).ToList();
            var outs = trade.Where(d => d.Entry != "in").OrderBy(d => d.Time).ToList();
            var (sizeIn, sizeOut) = (ins.Sum(d => d.Volume), outs.Sum(d => d.Volume));
            if (ins.Count == 0 || outs.Count == 0 || sizeIn <= 0 || sizeOut + 1e-8 < sizeIn) continue;
            list.Add(new ClosedTrade(trade.Key, ins[0].Symbol, ins[0].Side == "buy", Math.Round(sizeIn, 8), ins.Sum(d => d.Price * d.Volume) / sizeIn,
                outs.Sum(d => d.Price * d.Volume) / sizeOut, ins[0].Time, outs[^1].Time, trade.Sum(d => d.Profit + d.Swap + d.Commission), ins[0].Comment) { Deals = trade.OrderBy(d => d.Time).ToList() });
        }
        return list.OrderByDescending(t => t.CloseTime).ToList();
    }
}
