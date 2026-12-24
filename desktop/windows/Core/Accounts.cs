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
    /// <summary>The hub's number for a paper account; 0 for an MT5 account. A paper account has no login, password or broker.</summary>
    public long PaperId { get; init; }

    /// <summary>Why the broker refused the last login, or blank. While it is set, only a password typed again is tried.</summary>
    public string Refused { get; init; } = "";

    [JsonIgnore]
    public bool Paper => PaperId > 0;

    /// <summary>What kind of account it is, in words: never told by colour alone.</summary>
    [JsonIgnore]
    public string Kind => Paper ? "Paper" : RealMoney ? "Real money" : "Demo";

    public static TradingAccount ForPaper(PaperAccount p) => new($"paper-{p.Id}", p.Name, p.Id, PaperAccount.Server, "", "") { PaperId = p.Id };

    /// <summary>
    /// The folder name for this account's data: the same key the Android app
    /// uses (TradingAccount.storageKey), SHA-256 of mode, server and login.
    /// </summary>
    [JsonIgnore]
    public string StorageKey =>
        Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(Paper ? $"PAPER\0{PaperId}" : $"NATIVE\0{MtServer}\0{MtLogin}"))).ToLowerInvariant();

    /// <summary>The profile is marked read-only: the connection itself refuses to trade.</summary>
    [JsonIgnore]
    public bool ViewOnly => MarkedViewOnly || (BrokersViewOnly && !Paper);

    /// <summary>Its owner chose view only for it. Only this is ever saved with the account.</summary>
    [JsonIgnore]
    public bool MarkedViewOnly => ProfileAccount("read_only") is { ValueKind: JsonValueKind.True };

    /// <summary>This copy of the app was built so that no broker account can be traded: its engine library says so, and refuses.</summary>
    public static bool BrokersViewOnly { get; set; }

    /// <summary>Real money, by what the hub said the account is, else by the broker's server name.</summary>
    [JsonIgnore]
    public bool RealMoney => !Paper && ProfileAccount("mode") is { ValueKind: JsonValueKind.String } mode
        ? mode.GetString() == "real"
        : !Paper && AccountWords.LooksReal(MtServer);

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

    public static string FallbackName(TradingAccount a) => a is { Paper: false, MtLogin: > 0 } ? $"{a.MtLogin} on {a.MtServer}" : a.Name;

    /// <summary>The second line under a nickname in the account switcher: the login and server.</summary>
    public static string Detail(TradingAccount a) => a.Paper ? "Paper" : $"{a.MtLogin} · {a.MtServer}";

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
                .Select(a => a with { Name = a.Name ?? "", NativeAddress = a.NativeAddress ?? "", NativeProfile = a.NativeProfile ?? "", Refused = a.Refused ?? "" })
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
/// One MT5 server from the hub's broker list. <see cref="Name"/> is exactly as
/// the broker spells it, which the login compares character for character.
/// </summary>
public sealed record Mt5Server(string Name, string Company, bool Demo, bool Reachable)
{
    /// <summary>What a list row says.</summary>
    public string Label => $"{Name} · {Company} · {(!Reachable ? "Not reachable" : Demo ? "Demo" : "Real money")}";

    public override string ToString() => Label;
}

/// <summary>A broker offered before anything is typed, and what to search for to list its servers.</summary>
public sealed record SuggestedBroker(string Name, string Query)
{
    public override string ToString() => Name;
}

public sealed record Mt5Search(IReadOnlyList<Mt5Server> Servers, IReadOnlyList<SuggestedBroker> Suggested, bool Truncated);
