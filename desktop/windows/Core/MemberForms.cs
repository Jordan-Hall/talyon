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
    public string Call => Action switch { "BUY" => "▲ Buy", "SELL" => "▼ Sell", _ => "Wait" };
    public string Chances => $"{J.D(Raw, "p_buy") * 100:0}% / {J.D(Raw, "p_sell") * 100:0}% / {J.D(Raw, "p_flat") * 100:0}%";
    public bool Allowed => Action is "BUY" or "SELL" && J.B(J.O(Raw, "discipline"), "allow_execution");

    public static AiView? Read(JsonNode? n) => n is JsonObject o && J.S(o, "symbol").Length > 0 ? new(o) : null;

    public static string Price(double v) => !double.IsFinite(v) || v == 0 ? "—" : v.ToString(v >= 500 ? "0.00" : v >= 20 ? "0.000" : "0.00000", CultureInfo.InvariantCulture);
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
