using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// Closed trades into the member's journal, as the phone sends them
/// (android JournalSync.kt). The hub keys an entry by member, account and
/// position, so the same trade from two devices is one entry. Only what
/// changed since the last send is sent.
/// </summary>
public static partial class JournalSync
{
    /// <summary>The hub's limits: trades a request, and deals a trade.</summary>
    public const int Batch = 500, MaxDeals = 200;
    private const long Earliest = 946_684_800; // 2000-01-01: the hub refuses a time before it.

    [GeneratedRegex(@"\[(sl|tp)\s+([0-9]+(?:\.[0-9]+)?)")]
    private static partial Regex ClosedAt();

    /// <summary>Text as the hub accepts it: one bad comment would otherwise refuse the whole batch.</summary>
    public static string Clean(string text, int max)
    {
        var kept = new StringBuilder();
        foreach (var r in text.EnumerateRunes())
            if (Rune.GetUnicodeCategory(r) is not (UnicodeCategory.Control or UnicodeCategory.Format or UnicodeCategory.LineSeparator or UnicodeCategory.ParagraphSeparator) && r.Value != 0xFFFD) kept.Append(r);
        var s = kept.ToString().Trim();
        if (s.Length <= max) return s;
        return s[..(char.IsHighSurrogate(s[max - 1]) ? max - 1 : max)].Trim();
    }

    /// <summary>"auto", "manual", the channel's name, or blank where this PC cannot tell: the hub then keeps what another device said.</summary>
    public static string Origin(string comment, IReadOnlyList<(long Id, string Name)> channels) => TradeSource.Of(comment) switch
    {
        TradeSource.Strategies => "auto",
        TradeSource.Hand => "manual",
        _ => Channel(comment, channels) ?? "",
    };

    private static string? Channel(string comment, IReadOnlyList<(long Id, string Name)> channels)
    {
        var core = comment.Split('#')[0].Trim().ToLowerInvariant();
        if (core.StartsWith("bkt-", StringComparison.Ordinal))
            return long.TryParse(string.Concat(core.Skip(4).TakeWhile(char.IsAsciiDigit)), out var id) ? channels.FirstOrDefault(c => c.Id == id || c.Id == -id).Name : null;
        return channels.Select(c => (c.Name, Tag: Tag(c.Name))).Where(c => c.Tag.Length >= 4 && core.StartsWith(c.Tag, StringComparison.Ordinal))
            .OrderByDescending(c => c.Tag.Length).FirstOrDefault().Name;
    }

    /// <summary>The short name the engine tags a channel's orders with.</summary>
    private static string Tag(string channel)
    {
        static string Plain(string s) => string.Join(' ', string.Concat(s.Where(c => char.IsAsciiLetterOrDigit(c) || c is ' ' or '-')).Split(' ', StringSplitOptions.RemoveEmptyEntries)).ToLowerInvariant();
        var words = channel.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).Where(w => w.ToLowerInvariant().TrimEnd(':') is not ("2:0" or "signals" or "signal" or "&"));
        var stripped = Plain(string.Join(' ', words));
        return stripped.Count(char.IsAsciiLetterOrDigit) >= 4 ? stripped : Plain(channel);
    }

    /// <summary>One closed trade as the hub takes it, or null for one it would refuse.</summary>
    /// <param name="seen">The last stop and target seen while it was open: the broker's deals do not keep them.</param>
    public static JsonObject? Trade(ClosedTrade t, IReadOnlyList<(long Id, string Name)> channels, SeenLevels? seen = null)
    {
        if (t.Position <= 0 || t.Symbol.Trim().Length == 0 || t.OpenTime < Earliest || t.CloseTime < t.OpenTime || !double.IsFinite(t.Net) || !(t.Volume is > 0 and <= 10_000)) return null;
        static JsonNode? Price(double? p) => p is > 0 and < 1e9 ? JsonValue.Create(p.Value) : null;
        var opened = t.Deals.FirstOrDefault(d => d.Entry == "in" && d.Comment.Trim().Length > 0)?.Comment ?? t.Comment;
        var comment = Clean(opened, 200);
        double? stop = seen?.Sl, target = seen?.Tp;
        foreach (var d in t.Deals.Where(d => d.Entry != "in"))
        {
            if (ClosedAt().Match(d.Comment.ToLowerInvariant()) is not { Success: true } m) continue;
            var level = double.Parse(m.Groups[2].Value, CultureInfo.InvariantCulture);
            if (m.Groups[1].Value == "sl") stop = level; else target = level;
        }
        return new JsonObject
        {
            ["ticket"] = t.Position, ["symbol"] = t.Symbol.Trim().ToUpperInvariant(), ["side"] = t.Buy ? "buy" : "sell", ["lots"] = t.Volume,
            ["open_price"] = Price(t.Open), ["close_price"] = Price(t.Close), ["opened_ms"] = t.OpenTime * 1000, ["closed_ms"] = t.CloseTime * 1000,
            ["profit"] = Math.Round(t.Net, 2, MidpointRounding.AwayFromZero), ["comment"] = comment, ["origin"] = Clean(Origin(opened, channels), 60), ["open_comment"] = comment,
            ["stop_loss"] = Price(stop), ["take_profit"] = Price(target), ["deals"] = Deals(t.Deals),
        };
    }

    /// <summary>For replay, oldest first: every opening is "in", the last closing "out" and those before it "partial".</summary>
    private static JsonArray Deals(IEnumerable<Deal> deals)
    {
        var rows = deals.Where(d => d.Time >= Earliest && d.Price is > 0 and < 1e9 && d.Volume is >= 0 and <= 10_000).OrderBy(d => d.Time).ToList();
        var last = rows.FindLastIndex(d => d.Entry != "in");
        var all = rows.Select((d, i) => (JsonNode)new JsonObject
        {
            ["time_ms"] = d.Time * 1000, ["volume"] = d.Volume, ["price"] = d.Price, ["type"] = d.Entry == "in" ? "in" : i == last ? "out" : "partial", ["comment"] = Clean(d.Comment, 200),
        }).ToList();
        return new JsonArray((all.Count <= MaxDeals ? all : all.Take(MaxDeals - 1).Append(all[^1])).ToArray());
    }

    public static string Fingerprint(JsonObject trade) => Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(trade.ToJsonString())))[..16];

    /// <summary>Those the hub does not have as they are now, oldest first, so a run cut short carries on from where it stopped.</summary>
    public static List<List<JsonObject>> Batches(IEnumerable<JsonObject> trades, IReadOnlyDictionary<long, string> sent) =>
        trades.Where(t => sent.GetValueOrDefault(J.L(t, "ticket")) != Fingerprint(t)).OrderBy(t => J.L(t, "closed_ms")).ThenBy(t => J.L(t, "ticket"))
            .Chunk(Batch).Select(b => b.ToList()).ToList();

    public static JsonObject Request(long login, string currency, IEnumerable<JsonObject> trades) => new()
    {
        ["account"] = login, ["currency"] = currency, ["trades"] = new JsonArray(trades.Select(t => t.DeepClone()).ToArray()),
    };
}

public sealed record SeenLevels(double Sl, double Tp);

/// <summary>What this PC remembers for the journal: what each member's account has sent, and the stops and targets it saw.</summary>
public sealed class JournalMemory
{
    /// <summary>The newest positions whose stop and target are kept, an account.</summary>
    public const int MaxLevels = 2000;

    public Dictionary<string, Dictionary<long, string>> Sent { get; init; } = new();
    public Dictionary<long, Dictionary<long, SeenLevels>> Levels { get; init; } = new();

    public Dictionary<long, string> SentFor(string key)
    {
        if (!Sent.TryGetValue(key, out var sent)) Sent[key] = sent = new();
        return sent;
    }

    /// <summary>Notes the open positions' stops and targets. True when there is something new to keep.</summary>
    public bool See(long login, IEnumerable<EnginePosition> positions)
    {
        if (!Levels.TryGetValue(login, out var known)) known = new();
        var changed = false;
        foreach (var p in positions)
        {
            if (p.Ticket <= 0 || (p.Sl <= 0 && p.Tp <= 0)) continue;
            var now = new SeenLevels(p.Sl, p.Tp);
            if (known.GetValueOrDefault(p.Ticket) == now) continue;
            known[p.Ticket] = now;
            changed = true;
        }
        if (!changed) return false;
        // A later position has a higher number.
        foreach (var old in known.Keys.Order().Take(known.Count - MaxLevels).ToList()) known.Remove(old);
        Levels[login] = known;
        return true;
    }

    public string ToJson() => JsonSerializer.Serialize(this);

    public static JournalMemory FromJson(string json)
    {
        try { return JsonSerializer.Deserialize<JournalMemory>(json) is { Sent: not null, Levels: not null } m ? m : new(); }
        catch (JsonException) { return new(); }
    }
}

/// <summary>
/// When to read the account's trades again: at the start, once closes have been
/// quiet for 15 seconds (at most a minute after the first), and otherwise every
/// half hour. A read that failed waits ten minutes, whatever closes meanwhile.
/// </summary>
public sealed class CloseWatch
{
    private HashSet<long> _open = new();
    private string _for = "";
    private DateTime? _first;
    private DateTime _last, _next = DateTime.MinValue;
    private bool _failed;

    /// <param name="key">The member and the account: another one starts afresh.</param>
    public void See(string key, IEnumerable<long> open, DateTime now)
    {
        var tickets = open.ToHashSet();
        if (_for != key) (_for, _first, _next, _failed) = (key, null, DateTime.MinValue, false);
        else if (_open.Any(t => !tickets.Contains(t))) { _first ??= now; _last = now; }
        _open = tickets;
    }

    public bool Due(DateTime now) => now >= _next
        || (!_failed && _first is { } first && (now - _last >= TimeSpan.FromSeconds(15) || now - first >= TimeSpan.FromMinutes(1)));

    public void Ran(DateTime now) => (_first, _failed, _next) = (null, false, now.AddMinutes(30));
    public void Failed(DateTime now) => (_failed, _next) = (true, now.AddMinutes(10));
}

/// <summary>One look at an account's closed trades and what of them the journal does not have.</summary>
public sealed partial class JournalRun
{
    private const int MostRefused = 20;
    private readonly JournalMemory _memory;
    private readonly Action _save;

    public JournalRun(JournalMemory memory, Action save) => (_memory, _save) = (memory, save);

    [GeneratedRegex(@"^ticket (\d+):")]
    private static partial Regex Refused();

    /// <summary>Sends what changed. False when it stopped because somebody else is signed in now.</summary>
    /// <param name="send">Posts one request to the hub; throws <see cref="HubError"/> as the hub client does.</param>
    /// <param name="same">Whether the member these trades belong to is still the one signed in.</param>
    public async Task<bool> SendAsync(string key, long login, string currency, IEnumerable<ClosedTrade> closed, IReadOnlyList<(long Id, string Name)> channels,
        Func<JsonObject, Task> send, Func<bool> same)
    {
        var seen = _memory.Levels.GetValueOrDefault(login);
        var sent = _memory.SentFor(key);
        var refused = 0;
        foreach (var batch in JournalSync.Batches(closed.Select(t => JournalSync.Trade(t, channels, seen?.GetValueOrDefault(t.Position))).OfType<JsonObject>(), sent))
        {
            while (batch.Count > 0)
            {
                if (!same()) return false;
                try
                {
                    await send(JournalSync.Request(login, currency, batch)).ConfigureAwait(false);
                    break;
                }
                catch (HubError e) when (e.Code == 400 && refused < MostRefused && Refused().Match(e.Error) is { Success: true } m
                    && batch.FindIndex(t => J.L(t, "ticket") == long.Parse(m.Groups[1].Value, CultureInfo.InvariantCulture)) is >= 0 and var at)
                {
                    // One the hub will not take must not hold back the rest. It is not sent again until it changes.
                    refused++;
                    sent[J.L(batch[at], "ticket")] = JournalSync.Fingerprint(batch[at]);
                    batch.RemoveAt(at);
                }
            }
            foreach (var t in batch) sent[J.L(t, "ticket")] = JournalSync.Fingerprint(t);
            _save();
        }
        return true;
    }
}
