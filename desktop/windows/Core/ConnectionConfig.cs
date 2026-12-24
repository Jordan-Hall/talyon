using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// The connection bundle from the brand's hub, and the JSON the engine on this
/// PC is started with. A port of the Android app's data/ConnectionConfig.kt:
/// the same checks and the same config, key for key. One way to connect: the
/// native MT5 connection.
/// </summary>
public static class ConnectionConfig
{
    public const int MaxProfileBytes = 64 * 1024;
    public const int ClientBuild = 6182;

    /// <summary>JSON written as plainly as the Android app writes it: only what JSON requires is escaped.</summary>
    public static readonly JsonSerializerOptions Plain = new() { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };

    private static readonly JsonWriterOptions PlainWriter = new() { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
    private static readonly string[] ProfileKeys = { "client_build", "server_build", "environment", "account" };
    private static readonly string[] ObsoleteFields = { "f28", "f35", "f28_hash", "f35_hash" };
    private static readonly string[] AccountKeys = { "login", "server", "mode", "read_only" };
    private static readonly string[] AccountModes = { "demo", "real", "contest" };

    /// <summary>A saved account with no connection details: they come from the brand's hub after a sign-in.</summary>
    public static string NeedsSignIn(string brand) =>
        $"This account has no connection details yet. Sign in to {brand} and connect the account again.";

    /// <summary>Reads a bundle from the hub; every failure names what is wrong.</summary>
    public static TradingAccount ImportNative(string text)
    {
        if (Encoding.UTF8.GetByteCount(text) > MaxProfileBytes) throw new ArgumentException("Connection profile is too large");
        const string notBundle = "This is not a native connection bundle";
        JsonObject bundle;
        try
        {
            bundle = JsonNode.Parse(text.TrimStart('﻿')) as JsonObject ?? throw new ArgumentException(notBundle);
        }
        catch (JsonException)
        {
            throw new ArgumentException(notBundle);
        }
        if (bundle["profile"] is not JsonObject profile)
            throw new ArgumentException(bundle.ContainsKey("account") || bundle.ContainsKey("client_build")
                ? "This is a bare login profile without the broker address"
                : notBundle);
        var obsolete = profile.Select(p => p.Key).Intersect(ObsoleteFields).OrderBy(k => k, StringComparer.Ordinal).ToList();
        if (obsolete.Count > 0)
            throw new ArgumentException($"This profile is from an older version (it still has {string.Join(", ", obsolete)})");
        var address = (Text(bundle, "address") ?? "").Trim();
        if (address.Length == 0) throw new ArgumentException("The bundle has no broker address");
        if (profile["account"] is not JsonObject identity) throw new ArgumentException("The profile has no account identity");
        var login = Number(identity, "login");
        if (login is null or <= 0) throw new ArgumentException("The profile's account login is missing or not a number");
        var server = Text(identity, "server");
        if (string.IsNullOrWhiteSpace(server)) throw new ArgumentException("The profile's account server is missing");
        var account = new TradingAccount(Accounts.NewId(), login.Value.ToString(), login.Value, server, address, profile.ToJsonString(Plain));
        NativeProfile(account);
        return account;
    }

    /// <summary>The account's profile, checked: the right build, this account, this server, nothing unexpected.</summary>
    public static JsonObject NativeProfile(TradingAccount account)
    {
        if (Encoding.UTF8.GetByteCount(account.NativeProfile) > MaxProfileBytes) throw new ArgumentException("Native profile is too large");
        JsonObject profile;
        try
        {
            profile = JsonNode.Parse(account.NativeProfile) as JsonObject ?? throw new ArgumentException("The native profile is not valid JSON");
        }
        catch (JsonException)
        {
            throw new ArgumentException("The native profile is not valid JSON");
        }
        var keys = profile.Select(p => p.Key).ToList();
        var missing = ProfileKeys.Except(keys).OrderBy(k => k, StringComparer.Ordinal).ToList();
        if (missing.Count > 0) throw new ArgumentException($"The native profile is missing {string.Join(", ", missing)}");
        if (keys.Count != 4)
            throw new ArgumentException($"Unsupported native profile fields: {string.Join(", ", keys.Except(ProfileKeys).OrderBy(k => k, StringComparer.Ordinal))}");
        var build = Number(profile, "client_build");
        if (build != ClientBuild)
            throw new ArgumentException($"This app supports native client build {ClientBuild}; the profile is for {(build is null ? "an unknown build" : build.ToString())}");
        if (Number(profile, "server_build") is not (>= 1 and <= 65535)) throw new ArgumentException("Invalid server build");
        var environment = Text(profile, "environment");
        if (environment is null || Encoding.UTF8.GetByteCount(environment) is < 1 or > 16384) throw new ArgumentException("Missing compatibility metadata");
        if (profile["account"] is not JsonObject identity) throw new ArgumentException("The profile has no account identity");
        if (!identity.All(p => AccountKeys.Contains(p.Key))) throw new ArgumentException("Unsupported account fields");
        if (account.MtLogin <= 0 || Number(identity, "login") != account.MtLogin) throw new ArgumentException("Profile belongs to a different account");
        if (string.IsNullOrWhiteSpace(account.MtServer) || Text(identity, "server") != account.MtServer) throw new ArgumentException("Profile belongs to a different server");
        if (!AccountModes.Contains(Text(identity, "mode"))) throw new ArgumentException("Invalid account type");
        if (!NativeEndpoints(account.NativeAddress)) throw new ArgumentException("Broker address must be host:port, or several separated by commas");
        return profile;
    }

    /// <summary>The broker's access points: one host:port, or several separated by commas.</summary>
    public static bool NativeEndpoints(string address)
    {
        var parts = address.Split(',').Select(p => p.Trim()).ToList();
        return parts.Count is > 0 and <= 16 && parts.All(part =>
        {
            if (part.Length == 0 || part.Any(ch => ch is '@' or '/' or '?' or '#' or '\\' || char.IsWhiteSpace(ch))) return false;
            var colon = part.LastIndexOf(':');
            if (colon <= 0) return false;
            var host = part[..colon];
            if (!int.TryParse(part[(colon + 1)..], NumberStyles.None, CultureInfo.InvariantCulture, out var port) || port is < 1 or > 65535) return false;
            return Uri.CheckHostName(host.Trim('[', ']')) != UriHostNameType.Unknown;
        });
    }

    /// <summary>What must be there before an engine is started for an account.</summary>
    public static void Validate(TradingAccount account, string password, string brand = "your brand")
    {
        if (account.MtLogin <= 0 || string.IsNullOrWhiteSpace(account.MtServer) || string.IsNullOrWhiteSpace(password))
            throw new ArgumentException("Enter your MT5 login, server and password");
        if (string.IsNullOrWhiteSpace(account.NativeProfile)) throw new ArgumentException(NeedsSignIn(brand));
        NativeProfile(account);
    }

    /// <summary>
    /// The JSON the engine is started with, and the profile file it reads,
    /// written into the account's own folder under <paramref name="accountsRoot"/>.
    /// <paramref name="requireFreshArm"/> clears what was armed before the engine
    /// starts, so the account starts with trading off.
    /// The result holds the MT5 password: hand it to the engine and nothing else.
    /// </summary>
    public static string Host(TradingAccount account, string password, string accountsRoot, string engineId, string token, bool requireFreshArm, string brand = "your brand")
    {
        Validate(account, password, brand);
        var profile = NativeProfile(account);
        var directory = Path.Combine(accountsRoot, account.StorageKey);
        Directory.CreateDirectory(directory);
        var profileFile = Path.Combine(directory, "native-profile.json");
        File.WriteAllText(profileFile, profile.ToJsonString(Plain));

        using var buffer = new MemoryStream();
        using (var w = new Utf8JsonWriter(buffer, PlainWriter))
        {
            w.WriteStartObject();
            w.WriteString("engine_id", $"{engineId}-{account.StorageKey[..12]}");
            w.WriteString("bind", "127.0.0.1:0");
            w.WriteString("token", token);
            w.WriteString("data_dir", directory);
            w.WriteBoolean("require_fresh_arm", requireFreshArm);
            // Only the prices this PC uses: open trades and the charts on screen.
            w.WriteBoolean("stream_on_demand", true);
            w.WriteStartObject("transport");
            w.WriteString("kind", "mt5_native");
            w.WriteString("address", account.NativeAddress);
            w.WriteNumber("client_build", ClientBuild);
            w.WriteString("login_profile_path", profileFile);
            w.WriteNumber("login", account.MtLogin);
            w.WriteString("server", account.MtServer);
            w.WriteString("password", password);
            w.WriteEndObject();
            w.WriteEndObject();
        }
        return Encoding.UTF8.GetString(buffer.ToArray());
    }

    /// <summary>
    /// What the engine is started with for a paper account: no broker, no
    /// password, its markets, and the settings and rules the hub keeps for it.
    /// </summary>
    /// <param name="version">0 when no device ever saved any: what this PC has then stands.</param>
    public static string PaperHost(TradingAccount account, string accountsRoot, string engineId, string token, IEnumerable<string> markets, long version, JsonObject settings, JsonArray rules)
    {
        if (!account.Paper) throw new ArgumentException("This is not a paper account");
        var hosted = new JsonObject { ["symbols"] = new JsonArray(markets.Select(m => (JsonNode)m!).ToArray()) };
        if (version > 0)
        {
            var own = (JsonObject)settings.DeepClone();
            var pending = own[PendingRules] as JsonArray;
            own.Remove(PendingRules);
            own.Remove("transport");
            hosted["settings"] = own;
            hosted["rulebook"] = new JsonObject { ["rules"] = rules.DeepClone(), ["pending"] = pending?.DeepClone() ?? new JsonArray() };
        }
        return new JsonObject
        {
            ["engine_id"] = $"{engineId}-{account.StorageKey[..12]}", ["bind"] = "127.0.0.1:0", ["token"] = token,
            ["data_dir"] = Path.Combine(accountsRoot, account.StorageKey), ["require_fresh_arm"] = true, ["hosted"] = hosted,
        }.ToJsonString(Plain);
    }

    /// <summary>Where the hub keeps rule changes that are still waiting: beside the settings (web: browser-desk.ts).</summary>
    public const string PendingRules = "rulebook_pending";

    /// <summary>A random token for the engine's local address: 32 bytes, URL-safe.</summary>
    public static string NewToken() =>
        Convert.ToBase64String(RandomNumberGenerator.GetBytes(32)).TrimEnd('=').Replace('+', '-').Replace('/', '_');

    private static string? Text(JsonObject o, string key) =>
        o[key] is JsonValue v && v.GetValueKind() == JsonValueKind.String ? v.GetValue<string>() : null;

    private static long? Number(JsonObject o, string key) =>
        o[key] is JsonValue v && v.GetValueKind() == JsonValueKind.Number && v.TryGetValue<long>(out var n) ? n : null;
}
