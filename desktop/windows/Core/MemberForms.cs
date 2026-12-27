using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>What is checked before the hub is asked, on the pages about the member's own sign-in and data.</summary>
public static class MemberForms
{
    public const int ShortestPassword = 10;
    public const string DeleteWord = "DELETE";

    /// <summary>Why a new password cannot be sent yet, or null.</summary>
    public static string? NewPassword(string current, string next, string repeat) =>
        current.Length == 0 ? "Enter your current password."
        : next.Length < ShortestPassword ? $"Use at least {ShortestPassword} characters for the new password."
        : next != repeat ? "The new passwords do not match." : null;

    public static string? Delete(string password, string word) =>
        password.Length == 0 ? "Enter your password." : word.Trim() != DeleteWord ? $"Type {DeleteWord} to confirm." : null;

    /// <summary>The Telegram link, only when it really goes to Telegram.</summary>
    public static string? TelegramLink(string url) =>
        Uri.TryCreate(url, UriKind.Absolute, out var u) && u.Scheme == "https" && u.Host == "t.me" && u.UserInfo.Length == 0 && u.IsDefaultPort ? u.AbsoluteUri : null;

    public static string DataFile(string brand, DateTime utc) => $"my-data-{brand}-{utc.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture)}";

    /// <summary>The bar with one place added or taken away, or why not.</summary>
    public static (IReadOnlyList<string> Tabs, string? Why) Bar(IReadOnlyList<string> tabs, string key, bool on)
    {
        if (on == tabs.Contains(key)) return (tabs, null);
        if (on && tabs.Count >= Places.MostTabs) return (tabs, $"The bar holds up to {Places.MostTabs}. Take one off first.");
        if (!on && tabs.Count == 1) return (tabs, "Keep at least one on the bar.");
        return (Places.Tabs(on ? tabs.Append(key) : tabs.Where(t => t != key)), null);
    }
}

/// <summary>One view of the AI on a market (web api/ai.ts).</summary>
public sealed record AiView(JsonObject Raw)
{
    public string Symbol => J.S(Raw, "symbol");
    public string Action => J.S(Raw, "action");
    public double Entry => J.D(Raw, "entry");
    public double Stop => J.D(Raw, "stop_loss");
    public double Target => J.D(Raw, "take_profit");
    public double Rr => J.D(Raw, "rr");

    /// <summary>Its call in the app's own words: never colour alone.</summary>
    public string Call => Action switch { "BUY" => "▲ Buy", "SELL" => "▼ Sell", _ => "No buy or sell call" };
    public string Chances => $"{J.D(Raw, "p_buy") * 100:0}% / {J.D(Raw, "p_sell") * 100:0}% / {J.D(Raw, "p_flat") * 100:0}%";
    public bool Allowed => Action is "BUY" or "SELL" && J.B(J.O(Raw, "discipline"), "allow_execution");

    public static AiView? Read(JsonNode? n) => n is JsonObject o && J.S(o, "symbol").Length > 0 ? new(o) : null;

    public static string Price(double v) => !double.IsFinite(v) || v == 0 ? "—" : v.ToString(v >= 500 ? "0.00" : v >= 20 ? "0.000" : "0.00000", CultureInfo.InvariantCulture);
}

/// <summary>A firm's limits typed in as money (web trading/ModularDeskPanels.tsx). Nothing is filled in for the trader.</summary>
public sealed class OwnLimits
{
    public static readonly IReadOnlyList<(string Key, string Words)> Fields = new[]
    {
        ("start", "Starting balance of the account"), ("daily", "Most you may lose in a day"), ("total", "Most the account may fall in total"),
        ("lock", "It stops moving up at (empty: never)"), ("high", "Highest balance a day has ended on so far"), ("best", "Best day at most (% of the profit)"),
    };
    public static readonly IReadOnlyList<(string Key, string Words)> Resets = new[]
    {
        ("utc", "Midnight UTC"), ("chicago", "5 pm in Chicago (US futures firms)"), ("broker", "Midnight on the MT5 server (5 pm in New York)"), ("prague", "Midnight in Prague"),
    };

    private readonly JsonObject? _rules;
    private readonly Dictionary<string, string> _typed;
    public bool Trail { get; set; }
    public string Reset { get; set; }

    public OwnLimits(JsonObject? rules)
    {
        _rules = rules;
        var on = J.B(rules, "enabled");
        var old = on ? J.O(rules, "custom") : null;
        string Say(JsonNode? n, string key) => J.D(n, key) is > 0 and var v ? v.ToString("0.##", CultureInfo.InvariantCulture) : "";
        _typed = new()
        {
            ["start"] = on ? Say(rules, "initial_balance") : "", ["daily"] = Say(old, "daily_loss"), ["total"] = Say(old, "total_loss"),
            ["lock"] = Say(old, "lock_at"), ["high"] = Say(old, "highest_day_end"), ["best"] = old is null ? "" : Say(rules, "consistency_cap_pct"),
        };
        Trail = J.B(old, "trail_day_end");
        Reset = old is not null && J.S(rules, "day_reset") is { Length: > 0 } r ? r : "utc";
    }

    public string this[string key] { get => _typed[key]; set => _typed[key] = value; }

    /// <summary>What to send, or why not.</summary>
    public (JsonObject? Rules, string? Why) Build()
    {
        var n = new Dictionary<string, double>();
        foreach (var (key, words) in Fields)
        {
            var said = _typed[key].Replace(",", "").Trim();
            if (said.Length == 0) n[key] = 0;
            else if (double.TryParse(said, NumberStyles.Float, CultureInfo.InvariantCulture, out var v) && double.IsFinite(v) && v >= 0) n[key] = v;
            else return (null, $"{words}: use numbers only.");
        }
        if (n["start"] <= 0) return (null, "Enter the starting balance of the account.");
        var old = J.B(_rules, "enabled") && J.O(_rules, "custom") is not null ? _rules : null;
        return (new JsonObject
        {
            ["enabled"] = true, ["preset_name"] = "Custom", ["initial_balance"] = n["start"],
            // The engine works these out from the money, for older apps.
            ["max_daily_loss_pct"] = 0.0, ["max_total_drawdown_pct"] = 0.0, ["drawdown_kind"] = "static_initial",
            ["max_trade_risk_pct"] = J.D(old, "max_trade_risk_pct"), ["max_open_risk_pct"] = J.D(old, "max_open_risk_pct"), ["news_blackout_minutes"] = J.L(old, "news_blackout_minutes"),
            ["consistency_cap_pct"] = n["best"], ["blocked_utc_hours"] = (_rules?["blocked_utc_hours"] as JsonArray)?.DeepClone() ?? new JsonArray(), ["hard_block"] = J.B(_rules, "hard_block", true), ["day_reset"] = Reset,
            ["custom"] = new JsonObject { ["daily_loss"] = n["daily"], ["total_loss"] = n["total"], ["trail_day_end"] = Trail, ["lock_at"] = Trail && n["lock"] > 0 ? n["lock"] : null, ["highest_day_end"] = Trail ? n["high"] : 0.0 },
        }, null);
    }

    public static string? BestDay(JsonNode? b, Func<double, string> money) => b is not JsonObject ? null
        : J.N(b, "share_pct") is not { } share ? $"Best day: no profit to compare it with yet. The most allowed is {J.D(b, "cap_pct"):0.##}% of the profit."
        : $"{(J.B(b, "within") ? "✓" : "▲")} Best day: {money(J.D(b, "best"))}, {share:0}% of the {money(J.D(b, "total"))} profit"
            + (J.B(b, "within") ? $". The most allowed is {J.D(b, "cap_pct"):0.##}%." : $", above the {J.D(b, "cap_pct"):0.##}% allowed. {money(J.D(b, "needed"))} more profit on other days would bring it within.");
}

/// <summary>How the AI's own calls on the hub turned out, in words (web pages/ai-record.tsx).</summary>
public static class AiRecord
{
    public static string R(double v, int places = 1)
    {
        var n = Math.Abs(v).ToString("F" + places, CultureInfo.InvariantCulture);
        return (n.Trim('0', '.').Length == 0 ? "" : v > 0 ? "+" : "−") + n + " R";
    }

    public static (string Name, string Value, uint? Colour)[] Figures(JsonNode? t)
    {
        string Some(string key, Func<double, string> words) => J.N(t, key) is { } v ? words(v) : "—";
        return new (string, string, uint?)[]
        {
            ("Finished", $"{J.L(t, "finished")} of {J.L(t, "calls")}", null), ("Won / lost", $"{J.L(t, "won")} / {J.L(t, "lost")}", null),
            ("Won", Some("win_rate", v => $"{v * 100:0}%"), null), ("Total", R(J.D(t, "net_r")), null), ("Average call", Some("average_r", v => R(v, 2)), null),
            ("Profit factor", Some("profit_factor", v => v.ToString("0.00", CultureInfo.InvariantCulture)), null),
            ("Deepest fall", J.D(t, "max_drawdown_r").ToString("0.0", CultureInfo.InvariantCulture) + " R", null), ("Most losses in a row", J.L(t, "worst_losing_run").ToString(CultureInfo.InvariantCulture), null),
        };
    }

    public static (string Title, string Detail) Call(JsonNode? c)
    {
        var ended = J.S(c, "state") switch { "open" => "Still open", "target" => "Reached its target", "stop" => "Hit its stop", "time" => "Ran out of time", _ => "Not known: the price feed stopped" };
        return ($"{(J.S(c, "side") == "buy" ? "▲ Buy" : "▼ Sell")} {J.S(c, "symbol")}{(J.N(c, "r") is { } r ? ": " + R(r) : "")}",
            $"{ended}. In at {AiView.Price(J.D(c, "entry"))}, stop {AiView.Price(J.D(c, "stop"))}, target {AiView.Price(J.D(c, "target"))}." + (J.B(c, "withdrawn") ? $" Called by {By(c)}." : ""));
    }

    /// <summary>What made a call, and whether it may still make them.</summary>
    private static string By(JsonNode? c) =>
        (J.S(c, "made_by") is "rule" ? "a rule" : J.S(c, "made_by")) + (J.B(c, "withdrawn") ? ", since withdrawn" : "");

    public static (string Title, string Detail) Group(JsonNode? g) =>
        ($"{J.S(g, "symbol")}, called by {By(g)}", $"{J.L(g, "won")} won, {J.L(g, "lost")} lost, total {R(J.D(g, "net_r"))}. {J.S(g, "verdict")}");
}

/// <summary>The limits the AI is asked to keep to. They bind the AI's own ideas, not the member's orders.</summary>
public sealed class AiLimits
{
    public static readonly IReadOnlyList<(string Key, string Words, double Least, double Most, double Usual)> All = new (string, string, double, double, double)[]
    {
        ("risk_per_trade_pct", "Risk per trade (%)", 0.1, 3, 0.5), ("max_daily_loss_pct", "Daily loss cap (%)", 0.5, 10, 2),
        ("max_consecutive_losses", "Most losses in a row", 1, 10, 3), ("max_spread_r", "Widest spread (R)", 0.05, 0.5, 0.25), ("min_rr", "Least reward for the risk (R)", 1, 4, 1.25),
        ("current_daily_loss_pct", "Lost today (%)", 0, 20, 0), ("current_consecutive_losses", "Losses in a row now", 0, 10, 0),
    };

    private readonly Dictionary<string, double> _values = All.ToDictionary(l => l.Key, l => l.Usual);
    public double this[string key] => _values[key];

    /// <summary>Null when taken, otherwise why not.</summary>
    public string? Set(string key, string typed)
    {
        var l = All.First(x => x.Key == key);
        if (OrderDraft.Typed(typed) is not { } v || v < l.Least || v > l.Most) return $"{l.Words}: {OrderDraft.Plain(l.Least)} to {OrderDraft.Plain(l.Most)}.";
        if (key.Contains("consecutive") && v != Math.Floor(v)) return $"{l.Words}: a whole number.";
        _values[key] = v;
        return null;
    }

    public JsonObject Body()
    {
        var o = new JsonObject();
        foreach (var l in All) if (l.Key.Contains("consecutive")) o[l.Key] = (int)_values[l.Key]; else o[l.Key] = _values[l.Key];
        return o;
    }
}
