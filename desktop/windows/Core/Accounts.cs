using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// A saved MT5 account: who it is and how this PC reaches its broker. It has
/// no password field on purpose: the password lives only in the
/// <see cref="AccountVault"/>, under Windows data protection.
/// </summary>
/// <param name="Name">What you call it: "Demo", "Live", "Prop challenge".</param>
/// <param name="NativeAddress">The broker's access points: host:port, or several separated by commas.</param>
/// <param name="NativeProfile">The connection profile from the brand's hub, as JSON text.</param>
public sealed record TradingAccount(string Id, string Name, long MtLogin, string MtServer, string NativeAddress, string NativeProfile)
{
    /// <summary>
    /// The folder name for this account's data: the same key the Android app
    /// uses (TradingAccount.storageKey), SHA-256 of mode, server and login.
    /// </summary>
    [JsonIgnore]
    public string StorageKey =>
        Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes($"NATIVE\0{MtServer}\0{MtLogin}"))).ToLowerInvariant();

    /// <summary>The profile is marked read-only: the connection itself refuses to trade.</summary>
    [JsonIgnore]
    public bool ViewOnly => ProfileAccount("read_only") is { ValueKind: JsonValueKind.True };

    /// <summary>Real money, by what the hub said the account is, else by the broker's server name.</summary>
    [JsonIgnore]
    public bool RealMoney => ProfileAccount("mode") is { ValueKind: JsonValueKind.String } mode
        ? mode.GetString() == "real"
        : AccountWords.LooksReal(MtServer);

    private JsonElement? ProfileAccount(string key)
    {
        if (string.IsNullOrWhiteSpace(NativeProfile)) return null;
        try
        {
            using var doc = JsonDocument.Parse(NativeProfile);
            return doc.RootElement.ValueKind == JsonValueKind.Object
                   && doc.RootElement.TryGetProperty("account", out var account) && account.ValueKind == JsonValueKind.Object
                   && account.TryGetProperty(key, out var value)
                ? value.Clone()
                : null;
        }
        catch (JsonException)
        {
            return null;
        }
    }
}

public static class Accounts
{
    /// <summary>The longest nickname kept: it has to fit the account picker on one line.</summary>
    public const int NicknameMax = 30;

    public static string NewId() => "acct-" + Guid.NewGuid().ToString();

    /// <summary>
    /// The accounts with <paramref name="id"/> given the nickname typed
    /// (trimmed, at most <see cref="NicknameMax"/> characters). Blank puts back
    /// the login and server, so no account is ever unnamed. Only the name moves.
    /// </summary>
    public static List<TradingAccount> Rename(IEnumerable<TradingAccount> accounts, string id, string typed) =>
        accounts.Select(a =>
        {
            if (a.Id != id) return a;
            var name = typed.Trim();
            if (name.Length > NicknameMax) name = name[..NicknameMax];
            return a with { Name = name.Length == 0 ? FallbackName(a) : name };
        }).ToList();

    public static string FallbackName(TradingAccount a) => a.MtLogin > 0 ? $"{a.MtLogin} on {a.MtServer}" : a.Name;

    /// <summary>The second line under a nickname in the account switcher: the login and server.</summary>
    public static string Detail(TradingAccount a) => $"{a.MtLogin} · {a.MtServer}";

    /// <summary>An account registered with the brand, in words: its login, server and whether it is real money.</summary>
    public static string Detail(HubAccount a) =>
        $"{a.Login} · {a.Server}, {(a.Mode is "demo" or "contest" ? a.Mode : "real money")}";

    /// <summary>
    /// The MT5 accounts the brand already knows for this member that are not
    /// saved on this PC yet: offered with "Log in", which asks only for the
    /// password. Each login and server once, in the hub's order.
    /// </summary>
    public static List<HubAccount> NotOnThisPc(IEnumerable<HubAccount> registered, IEnumerable<TradingAccount> saved)
    {
        var here = saved.ToList();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        return registered
            .Where(r => r.Login > 0 && !string.IsNullOrWhiteSpace(r.Server))
            .Where(r => !here.Any(a => a.MtLogin == r.Login && string.Equals(a.MtServer, r.Server, StringComparison.OrdinalIgnoreCase)))
            .Where(r => seen.Add($"{r.Login}\0{r.Server}"))
            .ToList();
    }

    /// <summary>The same row with newer connection details from the hub: its id and name stay.</summary>
    public static TradingAccount WithFreshDetails(TradingAccount saved, TradingAccount fresh) => fresh with { Id = saved.Id, Name = saved.Name };
}

/// <summary>
/// The saved accounts on this PC, which one is in use, and this install's
/// engine id. Written to accounts.json; it holds no password.
/// </summary>
public sealed class AccountBook
{
    private static readonly JsonSerializerOptions Json = new() { WriteIndented = true };

    public List<TradingAccount> Accounts { get; set; } = new();
    public string ActiveId { get; set; } = "";
    public string EngineId { get; set; } = "";

    [JsonIgnore]
    public TradingAccount? Active => Accounts.FirstOrDefault(a => a.Id == ActiveId);

    /// <summary>Adds the account, or replaces the saved one with the same id.</summary>
    public void Upsert(TradingAccount account)
    {
        var at = Accounts.FindIndex(a => a.Id == account.Id);
        if (at >= 0) Accounts[at] = account;
        else Accounts.Add(account);
    }

    public void Remove(string id)
    {
        Accounts.RemoveAll(a => a.Id == id);
        if (ActiveId == id) ActiveId = "";
    }

    public string ToJson() => JsonSerializer.Serialize(this, Json);

    /// <summary>A missing or damaged file is an empty book, never a crash.</summary>
    public static AccountBook FromJson(string? json)
    {
        if (string.IsNullOrWhiteSpace(json)) return new AccountBook();
        try
        {
            var book = JsonSerializer.Deserialize<AccountBook>(json, Json) ?? new AccountBook();
            book.Accounts = (book.Accounts ?? new List<TradingAccount>())
                .Where(a => a is not null && !string.IsNullOrWhiteSpace(a.Id) && a.MtLogin > 0 && !string.IsNullOrWhiteSpace(a.MtServer))
                .Select(a => a with { Name = a.Name ?? "", NativeAddress = a.NativeAddress ?? "", NativeProfile = a.NativeProfile ?? "" })
                .ToList();
            book.ActiveId ??= "";
            book.EngineId ??= "";
            if (book.Active is null) book.ActiveId = "";
            return book;
        }
        catch (JsonException)
        {
            return new AccountBook();
        }
    }
}

/// <summary>
/// The broker's MT5 servers, offered as a list so nobody has to type one: one
/// wrong character in a server name reads as a wrong password. The same list
/// as the Android app (data/BrokerServers.kt); the field stays free text too.
/// </summary>
public static class BrokerServers
{
    public static readonly IReadOnlyList<string> Vantage = new[]
    {
        "VantageMarkets-Demo",
        "VantageMarkets-Live",
        "VantageMarkets-Live 2",
        "VantageMarkets-Live 3",
        "VantageMarkets-Live 4",
        "VantageMarkets-Live 5",
        "VantageMarkets-Live 6",
        "VantageMarkets-Live 7",
        "VantageMarkets-Live 8",
        "VantageMarkets-Live 9",
        "VantageMarkets-Live 10",
        "VantageMarkets-Live 11",
        "VantageMarkets-Live 12",
        "VantageMarkets-Live 13",
        "VantageMarkets-Live 14",
        "VantageMarkets-Live 15",
        "VantageMarkets-Live 17",
        "VantageMarkets-Live 19",
        "VantageMarkets-Live 21",
        "VantageGlobalPrimeAU-Demo",
        "VantageGlobalPrimeAU-Live",
        "VantageGlobalPrimeLLP-Demo",
        "VantageGlobalPrimeLLP-Live",
        "VantageGlobalPrimeLLP-Live 2",
        "VantageMarketsFutures-Demo",
        "VantageMarketsFutures-Live",
        "VantageMarketsMU-Demo",
        "VantageMarketsMU-Live",
        "VantageTradingLtd-Demo",
        "VantageTradingLtd-Live",
        "VantageTradingLtd-Live 2",
    };
}
