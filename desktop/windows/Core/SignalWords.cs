using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// A signal in plain English (web/src/signals/describe.ts). The channel's own
/// words are shown beside this, so nothing here adds a detail the hub did not read.
/// </summary>
public static class SignalWords
{
    private static string Price(double n) => Math.Round(n, 5).ToString("0.#####", System.Globalization.CultureInfo.InvariantCulture);
    private static string All(IReadOnlyList<string> items) => items.Count <= 1 ? string.Concat(items) : $"{string.Join(", ", items.Take(items.Count - 1))} and {items[^1]}";
    private static string Market(string symbol) => MarketNames.Friendly(symbol) is var name && name != symbol.ToUpperInvariant() ? $"{name} ({symbol.ToUpperInvariant()})" : name;

    private static string Share(double f) => Math.Abs(f - 1 / 3.0) < 0.01 ? "a third" : Math.Abs(f - 2 / 3.0) < 0.01 ? "two thirds" : Math.Round(f, 2) switch
    {
        0.5 => "half", 0.25 => "a quarter", 0.75 => "three quarters", _ => $"{Math.Round(f * 100)}%",
    };

    public static string Kind(JsonObject signal) => J.S(signal, "kind") switch
    {
        "call" => J.S(J.O(signal, "call"), "side") switch { "sell" => "▼ Sell", "buy" => "▲ Buy", _ => "New trade" },
        "cancel" => "Cancel", "status" => "Status", _ => "Update",
    };

    private static List<string> Call(JsonObject call)
    {
        var entries = J.Numbers(call, "entries");
        var entry = J.B(call, "market") || entries.Count == 0 ? "now, at the market price"
            : J.B(call, "entry_is_range") && entries.Count >= 2 ? $"between {Price(entries.Min())} and {Price(entries.Max())}" : $"at {All(entries.Select(Price).ToList())}";
        var market = Market(J.S(call, "symbol"));
        var side = J.S(call, "side");
        var said = new List<string> { side is "buy" or "sell" ? $"{(side == "buy" ? "Buy" : "Sell")} {market} {entry}." : $"A trade in {market} {entry}. The channel did not say buy or sell." };
        said.Add(J.N(call, "stop") is { } stop ? $"Stop {Price(stop)}." : J.N(call, "stop_distance_pips") is { } pips ? $"Stop {Price(pips)} pips from the entry." : "No stop given.");
        if (J.N(call, "hard_stop") is { } hard) said.Add($"Emergency stop {Price(hard)}.");
        var targets = J.Numbers(call, "targets").Select(Price).ToList();
        said.Add(targets.Count == 0 ? "No target given." : $"Target{(targets.Count > 1 ? "s" : "")} {All(targets)}.");
        var size = J.N(call, "size_multiple") ?? 1;
        if (size > 0 && Math.Abs(size - 1) > 1e-9) said.Add(size switch { 0.5 => "Use half your usual size.", 2 => "Use twice your usual size.", _ => $"Use {Price(size)} times your usual size." });
        return said;
    }

    private static string Action(JsonObject a)
    {
        string N(string key) => Price(J.D(a, key));
        return J.S(a, "type") switch
        {
            "set_stop" => $"Move the stop to {N("price")}.",
            "stop_pips" => $"Put the stop {N("pips")} pips from the entry.",
            "stop_to_target" => $"Move the stop to target {N("target")}.",
            "breakeven" => "Move the stop to the entry price (breakeven).",
            "close_at" => $"Close the trade at {J.L(a, "hour"):00}:{J.L(a, "minute"):00} UK time.",
            "trail" => $"Trail the stop {N("pips")} pips behind the price.",
            "set_targets" => J.Numbers(a, "targets") is { Count: 1 } one ? $"Change the target to {Price(one[0])}." : $"Change the targets to {All(J.Numbers(a, "targets").Select(Price).ToList())}.",
            "partial_close" => $"Close {Share(J.D(a, "fraction"))} of the trade.",
            "close_all" => "Close the whole trade now.",
            "cancel" => "Cancel any orders that have not filled.",
            "cancel_at_candle_close" => $"Cancel any orders that have not filled when the current {N("minutes")}-minute candle closes.",
            "entry_missed" => "The entry was missed. Orders that have not filled are cancelled; anything that filled keeps running.",
            "target_hit" => $"Target {N("target")} was hit.",
            "stop_on_close" => $"The stop only counts if a {N("minutes")}-minute candle closes beyond {N("level")}.",
            "cancel_pending" => "Cancel any entries that have not filled.",
            _ => "Another update from the channel. Read their message below.",
        };
    }

    /// <summary>What a signal says, one sentence per line.</summary>
    public static List<string> Lines(JsonObject signal)
    {
        var actions = J.List(signal, "actions").Select(Action).ToList();
        switch (J.S(signal, "kind"))
        {
            case "call":
                var said = J.O(signal, "call") is { } call ? Call(call) : new List<string> { "A new trade. Read the channel’s message below." };
                if (J.B(signal, "repeat")) said.Add("Same levels as the channel’s last call.");
                return said;
            case "management": return actions.Count > 0 ? actions : new() { "An update to a trade. Read the channel’s message below." };
            case "cancel": return actions.Count > 0 ? actions : new() { "Cancel any orders that have not filled." };
            case "status": return new() { "A status update from the trading desk." };
            default: return new() { "An update from the channel. Read their message below." };
        }
    }
}
