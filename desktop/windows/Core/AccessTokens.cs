using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>A token a member gave to their own AI assistant. The secret itself is only in <see cref="NewAccessToken"/>.</summary>
public sealed record AccessToken(long Id, string Name, IReadOnlyList<string> Scopes, long ExpiresMs, long LastUsedMs)
{
    /// <summary>"Read and alerts. Ends 5 Mar 2027. Not used yet."</summary>
    public string Words
    {
        get
        {
            var can = string.Join(", ", Scopes.Select(s => AccessTokens.Names.TryGetValue(s, out var n) ? n : s));
            return $"{can}. Ends {Day(ExpiresMs)}. {(LastUsedMs > 0 ? $"Last used {Day(LastUsedMs)}." : "Not used yet.")}";
        }
    }

    private static string Day(long ms) => DateTimeOffset.FromUnixTimeMilliseconds(ms).ToLocalTime().ToString("d MMM yyyy");
}

/// <summary>Shown once. Never written to disk or a log, so it has no readable ToString.</summary>
public sealed class NewAccessToken(string secret)
{
    public string Secret { get; } = secret;
    public override string ToString() => "NewAccessToken";
}

/// <summary>The same permissions and words as the website's "AI assistants".</summary>
public static class AccessTokens
{
    public const int MaxName = 60;

    /// <summary>What an assistant may be allowed to do; reading is always included.</summary>
    public static readonly (string Scope, string Label, string Hint)[] Permissions =
    {
        ("settings", "Change settings, strategies and channels", "An armed device follows these changes, so they can lead to trades."),
        ("views", "Save and open chart views", ""),
        ("alerts", "Add and change price alerts", ""),
        ("disarm", "Ask a device to disarm", "It can never arm one, or place or close a trade."),
    };

    public static readonly (int Days, string Label)[] Lasts = { (7, "1 week"), (30, "1 month"), (90, "3 months"), (365, "1 year") };

    internal static readonly Dictionary<string, string> Names = new()
    {
        ["read"] = "read", ["settings"] = "settings", ["views"] = "chart views", ["alerts"] = "alerts", ["disarm"] = "disarm",
        ["computer"] = "your computer's AI",
    };

    public static List<AccessToken> Read(string json)
    {
        try
        {
            if ((JsonNode.Parse(json) as JsonObject)?["tokens"] is not JsonArray list) throw new HubError(0, "the server's answer had no tokens");
            return list.OfType<JsonObject>().Select(o => new AccessToken(
                (long)o["id"]!, (string)o["name"]!, (o["scopes"] as JsonArray ?? new()).Select(s => (string)s!).ToList(),
                (long)o["expires_ms"]!, (long?)o["last_used_ms"] ?? 0)).ToList();
        }
        catch (Exception e) when (e is not HubError)
        {
            throw new HubError(0, "the server's answer could not be read");
        }
    }

    public static NewAccessToken ReadNew(string json)
    {
        try
        {
            if ((string?)(JsonNode.Parse(json) as JsonObject)?["token"] is { Length: > 0 } secret) return new NewAccessToken(secret);
        }
        catch (Exception)
        {
            // Said below, without the answer: it may hold the token.
        }
        throw new HubError(0, "the server's answer could not be read");
    }
}
