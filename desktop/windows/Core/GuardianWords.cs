using System.Globalization;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>What the Guardian page says about a limit, and how it reads a starting balance.</summary>
public static class GuardianWords
{
    public const string NoLimit = "No limit set";
    public const string Moves = "Money paid in or out moves these limits by the same amount, because most firms measure from a fixed balance. Your own percentage rules keep their percentage instead.";
    public const string StartHelp = "The balance the firm gave you, not today’s. The limits are worked out from it.";

    /// <summary>"40.0%, £600.00 left", or that there is no such limit: then the engine sends no amount.</summary>
    public static string Used(JsonNode? status, string used, string left, Func<double, string> money) =>
        J.N(status, left) is { } room ? $"{J.D(status, used).ToString("0.0", CultureInfo.InvariantCulture)}%, {money(room)} left" : NoLimit;

    /// <summary>A typed balance, with or without thousands commas; null unless it is above zero.</summary>
    public static double? Balance(string typed) =>
        double.TryParse(typed.Replace(",", "").Trim(), NumberStyles.AllowDecimalPoint, CultureInfo.InvariantCulture, out var v) && double.IsFinite(v) && v > 0 ? v : null;

    public static string Saved(JsonNode? rules) => J.D(rules, "initial_balance") is > 0 and var v ? v.ToString("0.00", CultureInfo.InvariantCulture) : "";
}
