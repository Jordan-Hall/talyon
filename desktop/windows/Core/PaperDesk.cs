using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One of the member's paper accounts, as the hub lists it.</summary>
public sealed record PaperAccount(long Id, string Name, string Currency, double Balance, double Equity, double StartingBalance, int Leverage, string Status,
    double DailyLimitPct, double MaxLimitPct, double TargetPct, double ProfitPct)
{
    public const string Server = "Paper";

    /// <summary>It broke its own daily or total loss limit: the hub takes no more orders for it until it is reset.</summary>
    public bool Stopped => Status == "breached";

    public string Detail => $"Paper · {Money.Format(Equity, Currency)}{(Stopped ? " · stopped at its loss limit" : "")}";

    public static PaperAccount? Read(JsonNode? n)
    {
        if (n is not JsonObject o || !(Num(o, "id") > 0)) return null;
        return new PaperAccount((long)Num(o, "id"), Text(o, "name"), Text(o, "currency"), Num(o, "balance"), Num(o, "equity"), Num(o, "starting_balance"),
            (int)Num(o, "leverage"), Text(o, "status"), Num(o, "daily_dd_limit_pct"), Num(o, "max_dd_limit_pct"), Num(o, "profit_target_pct"), Num(o, "profit_pct"));
    }

    internal static double Num(JsonObject o, string k) =>
        o[k] is JsonValue v && v.GetValueKind() == JsonValueKind.Number && v.TryGetValue<double>(out var d) && double.IsFinite(d) ? d : 0;

    internal static string Text(JsonObject o, string k) => o[k] is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";
}

/// <summary>What a new paper account starts with. Its limits are 0, none, until the member sets one.</summary>
public sealed record NewPaper(string Name, string Currency, double Balance, int Leverage = 100, double DailyLimitPct = 0, double MaxLimitPct = 0, double TargetPct = 0)
{
    public static readonly string[] Currencies = { "GBP", "USD", "EUR" };

    public string? Problem =>
        string.IsNullOrWhiteSpace(Name) ? "Give it a name."
        : Name.Trim().Length > 60 ? "Use a shorter name."
        : !Currencies.Contains(Currency) ? "Choose a currency."
        : !(Balance >= 100 && Balance <= 10_000_000) ? "Start with between 100 and 10,000,000."
        : Leverage is < 1 or > 2000 ? "Leverage is between 1 and 2000."
        : DailyLimitPct is < 0 or > 100 || MaxLimitPct is < 0 or > 100 || !(TargetPct >= 0) ? "A limit is between 0 and 100%. 0 means none."
        : null;

    public JsonObject Body() => new()
    {
        ["name"] = Name.Trim(), ["currency"] = Currency, ["starting_balance"] = Balance, ["leverage"] = Leverage,
        ["daily_dd_limit_pct"] = DailyLimitPct, ["max_dd_limit_pct"] = MaxLimitPct, ["profit_target_pct"] = TargetPct,
    };
}

/// <summary>The hub's paper accounts. The hub holds the money and fills at live prices.</summary>
public sealed class PaperApi(Func<HttpMethod, string, string?, Task<string>> call)
{
    public const string Root = "/v1/paper/accounts";

    public Task<JsonObject> ListAsync() => Ask(HttpMethod.Get, "", null);

    public async Task<List<PaperAccount>> AccountsAsync() => Read(await ListAsync().ConfigureAwait(false));

    public static List<PaperAccount> Read(JsonObject answer) =>
        (answer["accounts"] as JsonArray ?? new JsonArray()).Select(PaperAccount.Read).OfType<PaperAccount>().ToList();

    public async Task<List<PaperAccount>> CreateAsync(NewPaper account) => Read(await Ask(HttpMethod.Post, "", account.Body()).ConfigureAwait(false));
    public Task RenameAsync(long id, string name) => Ask(HttpMethod.Patch, $"/{id}", new JsonObject { ["name"] = name.Trim() });
    public Task ResetAsync(long id) => Ask(HttpMethod.Post, $"/{id}/reset", new JsonObject());
    public Task DeleteAsync(long id) => call(HttpMethod.Delete, $"{Root}/{id}", null);

    /// <summary>The settings and rules every device keeps for this account. Version 0: never saved.</summary>
    public async Task<(long Version, JsonObject Settings, JsonArray Rules)> ConfigAsync(long id)
    {
        var root = await Ask(HttpMethod.Get, $"/{id}/config", null).ConfigureAwait(false);
        if (root["config"] is not JsonObject c || c["settings"] is not JsonObject settings || c["rulebook"] is not JsonArray rules)
            throw new HubError(0, "the account's rules could not be read");
        return ((long)PaperAccount.Num(c, "version"), (JsonObject)settings.DeepClone(), (JsonArray)rules.DeepClone());
    }

    /// <summary>
    /// The rules and waiting changes to keep on the hub, out of what the engine
    /// shows (api.rs rulebook_view): it wraps each rule with its words and dates,
    /// and an account saved with the wrapping could not be opened again.
    /// Null when the answer is not a rulebook.
    /// </summary>
    public static (JsonArray Rules, JsonArray Pending)? Book(JsonNode? shown)
    {
        if (shown is not JsonObject o || o["rules"] is not JsonArray lines) return null;
        var rules = new JsonArray();
        foreach (var line in lines)
        {
            if (line is not JsonObject { } l || l["rule"] is not JsonObject rule) return null;
            rules.Add(rule.DeepClone());
        }
        var pending = new JsonArray();
        foreach (var c in (o["pending"] as JsonArray ?? new JsonArray()).OfType<JsonObject>())
            pending.Add((JsonNode)new JsonObject { ["id"] = c["id"]?.DeepClone(), ["to"] = c["to"]?.DeepClone(), ["requested_ms"] = c["requested_ms"]?.DeepClone(), ["effective_ms"] = c["effective_ms"]?.DeepClone() });
        return (rules, pending);
    }

    /// <summary>
    /// Whether a change to <paramref name="path"/> on the engine changes what this
    /// account's other devices share: its settings (the Guardian's limits and its
    /// strategies are in them) and its rules.
    /// </summary>
    public static bool SharedBy(string path) =>
        path is "/settings" or "/propguard" or "/standings/hold"
        || path.StartsWith("/rulebook/rules", StringComparison.Ordinal) || path.StartsWith("/rulebook/pending", StringComparison.Ordinal)
        || path.StartsWith("/strategies/", StringComparison.Ordinal) && path.EndsWith("/split", StringComparison.Ordinal);

    /// <summary>Fails with 409 when another device saved since <paramref name="version"/>.</summary>
    public Task SaveConfigAsync(long id, long version, JsonObject settings, JsonArray rules) =>
        Ask(HttpMethod.Put, $"/{id}/config", new JsonObject { ["base_version"] = version, ["settings"] = settings.DeepClone(), ["rulebook"] = rules.DeepClone(), ["source"] = "client" });

    internal async Task<JsonObject> Ask(HttpMethod method, string path, JsonObject? body)
    {
        var text = await call(method, Root + path, body?.ToJsonString()).ConfigureAwait(false);
        try
        {
            return JsonNode.Parse(text) as JsonObject ?? throw new HubError(0, "the server's answer could not be read");
        }
        catch (JsonException)
        {
            throw new HubError(0, "the server's answer could not be read");
        }
    }
}

/// <summary>
/// A paper account behind the same engine as an MT5 account, so the chart, the
/// Trades page and the trader's own rules treat both alike (web:
/// api/paper-desk.ts). The engine asks for the account, its history, candles
/// and orders in JSON; this answers from the hub.
/// </summary>
public sealed class PaperDesk
{
    /// <summary>The hub numbers positions and waiting orders apart; the engine has one list.</summary>
    public const long OrderBase = 1_000_000_000;
    private const long FreshForMs = 4_000;
    private const long OldestMs = 20_000;
    /// <summary>A lost answer is asked about again only while the engine is still waiting for this one.</summary>
    private const long RetryForMs = 12_000;

    private readonly PaperApi _api;
    private readonly Func<string, string, int, long?, Task<List<Bar>>> _bars;
    private readonly Func<long> _now;
    private readonly Func<int, Task> _pause;
    private readonly object _lock = new();
    private readonly SemaphoreSlim _reading = new(1, 1);
    private readonly Dictionary<string, Quote> _quotes = new(StringComparer.OrdinalIgnoreCase);
    private JsonObject? _account;
    private long _readMs;
    private bool _stale = true;
    private long _asked;
    private long _shown;

    public PaperDesk(long id, PaperApi api, Func<string, string, int, long?, Task<List<Bar>>> bars, Func<long>? now = null, Func<int, Task>? pause = null)
    {
        Id = id;
        _api = api;
        _bars = bars;
        _now = now ?? (() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
        _pause = pause ?? Task.Delay;
    }

    public long Id { get; }

    /// <summary>A live price from the public feed: between two looks at the hub, the account moves with it.</summary>
    public void Price(Quote q)
    {
        lock (_lock)
        {
            // Only a market the hub said it fills now: it alone decides what is open.
            if (_quotes.ContainsKey(q.Symbol)) _quotes[q.Symbol] = q;
        }
    }

    public IReadOnlyList<string> Markets
    {
        get { lock (_lock) return _account is null ? Array.Empty<string>() : Rows(_account, "markets").Select(m => PaperAccount.Text(m, "symbol")).ToList(); }
    }

    /// <summary>Answers one request of the engine's: {"ok"}, {"rejected"}, {"unavailable"} or {"unknown"}. Never throws.</summary>
    public async Task<string> AnswerAsync(string request)
    {
        var sending = false;
        try
        {
            var r = JsonNode.Parse(request) as JsonObject ?? new JsonObject();
            switch (PaperAccount.Text(r, "ask"))
            {
                case "snapshot":
                    return Ok(await SnapshotAsync().ConfigureAwait(false));
                case "deals":
                    return Ok(await DealsAsync((long)PaperAccount.Num(r, "from"), (long)PaperAccount.Num(r, "to")).ConfigureAwait(false));
                case "bars":
                    var bars = await _bars(PaperAccount.Text(r, "symbol"), PaperAccount.Text(r, "tf"), (int)PaperAccount.Num(r, "count"),
                        r["before"] is JsonValue b && b.TryGetValue<long>(out var before) ? before : null).ConfigureAwait(false);
                    return Ok(new JsonArray(bars.Select(x => (JsonNode)new JsonObject
                    {
                        ["time"] = x.Time, ["open"] = x.Open, ["high"] = x.High, ["low"] = x.Low, ["close"] = x.Close, ["volume"] = x.Volume,
                    }).ToArray()));
                case "send" when r["command"] is JsonObject command:
                    sending = true;
                    return Ok(await SendAsync(command, PaperAccount.Text(r, "mutation_id")).ConfigureAwait(false));
                default:
                    return Say("unavailable", "a paper account does not have that");
            }
        }
        catch (Refused e)
        {
            return Say("rejected", e.Message);
        }
        catch (HubError e) when (!sending)
        {
            return Say("unavailable", e.Code == 401 ? "Sign in to use this paper account" : e.Message);
        }
        catch (Exception e) when (!sending)
        {
            return Say("unavailable", e is InvalidOperationException ? e.Message : "the paper account could not be read");
        }
        catch (Exception)
        {
            // It may have been placed. The next look must be a fresh one.
            lock (_lock) _stale = true;
            return new JsonObject { ["unknown"] = true }.ToJsonString();
        }
    }

    private sealed class Refused(string why) : Exception(why);

    private static string Ok(JsonNode value) => new JsonObject { ["ok"] = value }.ToJsonString();
    private static string Say(string kind, string why) => new JsonObject { [kind] = why }.ToJsonString();

    private static IEnumerable<JsonObject> Rows(JsonObject o, string key) => (o[key] as JsonArray ?? new JsonArray()).OfType<JsonObject>();

    private async Task<JsonObject> ReadAsync()
    {
        await _reading.WaitAsync().ConfigureAwait(false);
        try
        {
            lock (_lock)
            {
                if (_account is not null && !_stale && _now() - _readMs < FreshForMs) return _account;
            }
            var turn = Interlocked.Increment(ref _asked);
            var began = _now();
            try
            {
                var answer = await _api.ListAsync().ConfigureAwait(false);
                Take(answer, turn, began, prices: true);
            }
            catch (HubError e) when (e.Code is 0 or >= 500)
            {
                // One missed look is not a lost account, unless an order is in doubt.
                lock (_lock)
                {
                    if (_account is null || _stale || _now() - _readMs > OldestMs) throw;
                }
            }
            lock (_lock) return _account ?? throw new InvalidOperationException("This paper account no longer exists");
        }
        finally { _reading.Release(); }
    }

    /// <summary>Answers can cross; one older than what is shown is dropped.</summary>
    private void Take(JsonObject answer, long turn, long began, bool prices)
    {
        lock (_lock)
        {
            if (turn < _shown) return;
            var mine = Rows(answer, "accounts").FirstOrDefault(a => (long)PaperAccount.Num(a, "id") == Id);
            if (mine is null && !prices) return;
            _shown = turn;
            _account = (JsonObject?)mine?.DeepClone();
            _readMs = began;
            _stale = false;
            if (!prices) return;
            _quotes.Clear();
            foreach (var q in Rows(answer, "symbols"))
            {
                double bid = PaperAccount.Num(q, "bid"), ask = PaperAccount.Num(q, "ask");
                if (bid > 0 && ask >= bid) _quotes[PaperAccount.Text(q, "symbol")] = new Quote(PaperAccount.Text(q, "symbol"), bid, ask, began);
            }
        }
    }

    private static double Cents(double v) => Math.Round(v * 100, MidpointRounding.AwayFromZero) / 100;

    private async Task<JsonNode> SnapshotAsync()
    {
        var a = await ReadAsync().ConfigureAwait(false);
        var now = _now();
        lock (_lock)
        {
            var perUnit = Rows(a, "markets").ToDictionary(m => PaperAccount.Text(m, "symbol"), m => PaperAccount.Num(m, "per_unit"), StringComparer.OrdinalIgnoreCase);
            var leverage = Math.Clamp(PaperAccount.Num(a, "leverage"), 1, 2000);
            double floating = 0, margin = 0;
            var positions = new JsonArray();
            foreach (var p in Rows(a, "positions"))
            {
                var symbol = PaperAccount.Text(p, "symbol");
                var buy = PaperAccount.Text(p, "side") == "buy";
                double entry = PaperAccount.Num(p, "entry_price"), volume = PaperAccount.Num(p, "volume"), profit = 0;
                if (_quotes.TryGetValue(symbol, out var q) && perUnit.TryGetValue(symbol, out var unit))
                {
                    profit = Cents((buy ? q.Bid - entry : entry - q.Ask) * unit * volume);
                    margin += Cents(volume * unit * entry / leverage);
                }
                floating += profit;
                positions.Add((JsonNode)new JsonObject
                {
                    ["ticket"] = PaperAccount.Num(p, "id"), ["symbol"] = symbol, ["side"] = buy ? "buy" : "sell", ["volume"] = volume, ["price_open"] = entry,
                    ["sl"] = PaperAccount.Num(p, "sl"), ["tp"] = PaperAccount.Num(p, "tp"), ["profit"] = profit, ["swap"] = 0, ["commission"] = 0,
                    ["time_open"] = (long)PaperAccount.Num(p, "opened_ms") / 1000, ["comment"] = PaperAccount.Text(p, "comment"), ["magic"] = 0,
                });
            }
            var orders = new JsonArray(Rows(a, "orders").Select(o => (JsonNode)new JsonObject
            {
                ["ticket"] = OrderBase + (long)PaperAccount.Num(o, "id"), ["symbol"] = PaperAccount.Text(o, "symbol"), ["kind"] = PaperAccount.Text(o, "kind"),
                ["volume"] = PaperAccount.Num(o, "volume"), ["price"] = PaperAccount.Num(o, "price"), ["sl"] = PaperAccount.Num(o, "sl"), ["tp"] = PaperAccount.Num(o, "tp"),
                ["time_setup"] = (long)PaperAccount.Num(o, "created_ms") / 1000, ["comment"] = PaperAccount.Text(o, "comment"), ["stop_limit"] = 0, ["expiry"] = 0,
            }).ToArray());
            var specs = new JsonObject();
            foreach (var m in Rows(a, "markets"))
            {
                var symbol = PaperAccount.Text(m, "symbol");
                var digits = Math.Clamp((int)PaperAccount.Num(m, "digits"), 0, 12);
                var tick = double.Parse("1e-" + digits, CultureInfo.InvariantCulture);
                var mid = _quotes.TryGetValue(symbol, out var q) ? q.Mid : 0;
                specs[symbol] = new JsonObject
                {
                    ["symbol"] = symbol, ["digits"] = digits, ["point"] = tick, ["tick_size"] = tick, ["tick_value"] = PaperAccount.Num(m, "per_unit") * tick,
                    ["volume_min"] = 0.01, ["volume_step"] = 0.01, ["volume_max"] = 100, ["contract_size"] = PaperAccount.Num(m, "contract_size"),
                    ["stops_level_points"] = 0, ["freeze_level_points"] = 0, ["reference_price"] = mid,
                    ["margin_per_lot"] = PaperAccount.Num(m, "per_unit") * mid / leverage,
                };
            }
            var quotes = new JsonObject();
            // The hub lists only prices it will fill at now, so each is as fresh as this answer.
            foreach (var q in _quotes.Values) quotes[q.Symbol] = new JsonObject { ["symbol"] = q.Symbol, ["bid"] = q.Bid, ["ask"] = q.Ask, ["time_ms"] = now };
            var balance = PaperAccount.Num(a, "balance");
            var equity = Cents(balance + floating);
            return new JsonObject
            {
                ["login"] = Id, ["account_mode"] = "demo", ["server"] = PaperAccount.Server, ["currency"] = PaperAccount.Text(a, "currency"),
                ["balance"] = balance, ["equity"] = equity, ["margin"] = Cents(margin), ["margin_free"] = Cents(equity - margin),
                ["margin_level"] = margin > 0 ? equity / margin * 100 : 0,
                ["positions"] = positions, ["orders"] = orders, ["specs"] = specs, ["quotes"] = quotes, ["timestamp_ms"] = now, ["server_utc_offset_seconds"] = 0,
            };
        }
    }

    /// <summary>Closed trades and open ones as the deals a broker would list, and when they were read.</summary>
    private async Task<JsonNode> DealsAsync(long from, long to)
    {
        var a = await ReadAsync().ConfigureAwait(false);
        long read;
        lock (_lock) read = _readMs;
        var rows = new List<JsonObject>();
        // Parts of one trade share the moment it was opened; an open one keeps its own number.
        var parts = new Dictionary<(long, string, string), (long Id, double Volume, JsonObject At)>();
        long Part(JsonObject t, long id)
        {
            var key = ((long)PaperAccount.Num(t, "opened_ms"), PaperAccount.Text(t, "symbol"), PaperAccount.Text(t, "side"));
            var p = parts.TryGetValue(key, out var known) ? known : (id, 0, t);
            parts[key] = (p.Item1, p.Item2 + PaperAccount.Num(t, "volume"), p.Item3);
            return p.Item1;
        }
        foreach (var p in Rows(a, "positions")) Part(p, (long)PaperAccount.Num(p, "id"));
        var unnamed = false;
        foreach (var t in Rows(a, "recent_trades"))
        {
            var opened = (long)PaperAccount.Num(t, "opened_ms");
            // A closed trade does not say which order made it, so one opened since the send could be the one asked
            // about. The engine asks from an hour before the send (engine.rs reconcile_uncertain); a minute is left for clocks.
            unnamed |= opened / 1000 >= from + 3_600 - 60;
            var position = Part(t, opened);
            rows.Add(Deal((long)PaperAccount.Num(t, "id") * 2 + 1, position, PaperAccount.Text(t, "symbol"), PaperAccount.Text(t, "side") == "buy" ? "sell" : "buy", "out",
                PaperAccount.Num(t, "volume"), PaperAccount.Num(t, "exit_price"), PaperAccount.Num(t, "pnl"), (long)PaperAccount.Num(t, "closed_ms") / 1000, PaperAccount.Text(t, "reason")));
        }
        foreach (var (id, volume, at) in parts.Values)
            rows.Add(Deal(id * 2, id, PaperAccount.Text(at, "symbol"), PaperAccount.Text(at, "side"), "in", volume, PaperAccount.Num(at, "entry_price"), 0,
                (long)PaperAccount.Num(at, "opened_ms") / 1000, PaperAccount.Text(at, "comment")));
        var complete = !unnamed && PaperAccount.Num(a, "trades_since_ms") <= from * 1000.0;
        var deals = rows.Where(d => (long)d["time"]! >= from && (long)d["time"]! <= to).OrderBy(d => (long)d["time"]!).ToArray<JsonNode>();
        return new JsonArray(new JsonArray(deals), complete ? read : null);
    }

    private static JsonObject Deal(long ticket, long position, string symbol, string side, string entry, double volume, double price, double profit, long time, string comment) => new()
    {
        ["ticket"] = ticket, ["order"] = 0, ["position_id"] = position, ["symbol"] = symbol, ["side"] = side, ["entry"] = entry, ["volume"] = Math.Round(volume, 8),
        ["price"] = price, ["profit"] = profit, ["swap"] = 0, ["commission"] = 0, ["time"] = time, ["comment"] = comment,
    };

    /// <summary>The engine's own id for the order when the hub accepts it, so a second send never places it twice.</summary>
    public static string OrderId(string mutationId) =>
        Regex.IsMatch(mutationId, @"\A[A-Za-z0-9_.:-]{8,80}\z") ? mutationId : Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(mutationId))).ToLowerInvariant();

    private async Task<JsonNode> SendAsync(JsonObject c, string mutationId)
    {
        var turn = Interlocked.Increment(ref _asked);
        var began = _now();
        var type = PaperAccount.Text(c, "type");
        HashSet<long> before;
        JsonObject? held;
        lock (_lock)
        {
            held = _account;
            before = held is null ? new() : Rows(held, "positions").Concat(Rows(held, "orders")).Select(p => (long)PaperAccount.Num(p, "id")).ToHashSet();
        }
        var answer = type is "market" or "pending" ? await PlaceAsync(c, type, OrderId(mutationId), began).ConfigureAwait(false) : await ChangeAsync(c, type, held).ConfigureAwait(false);
        Take(answer, turn, began, prices: false);
        var mine = Rows(answer, "accounts").FirstOrDefault(x => (long)PaperAccount.Num(x, "id") == Id);
        var result = new JsonObject { ["ok"] = true, ["retcode"] = 10009, ["order"] = null, ["deal"] = null, ["position"] = null, ["price"] = null };
        if (mine is null || type is not ("market" or "pending")) return result;
        var comment = PaperAccount.Text(c, "comment").Trim();
        var made = Rows(mine, type == "market" ? "positions" : "orders")
            .Where(p => comment.Length > 0 && PaperAccount.Text(p, "comment") == comment || !before.Contains((long)PaperAccount.Num(p, "id")))
            .OrderByDescending(p => PaperAccount.Text(p, "comment") == comment).ThenByDescending(p => PaperAccount.Num(p, "id")).FirstOrDefault();
        if (made is null) return result;
        var id = (long)PaperAccount.Num(made, "id");
        if (type == "pending") result["order"] = OrderBase + id;
        else
        {
            result["position"] = id;
            result["deal"] = id * 2;
            result["price"] = PaperAccount.Num(made, "entry_price");
        }
        return result;
    }

    private async Task<JsonObject> PlaceAsync(JsonObject c, string type, string id, long began)
    {
        var kind = PaperAccount.Text(c, "kind");
        if (type == "pending" && kind is not ("buy_limit" or "sell_limit" or "buy_stop" or "sell_stop")) throw new Refused("A paper account does not take stop-limit orders.");
        if (PaperAccount.Num(c, "expiry") > 0) throw new Refused("A paper account does not take orders with an end date.");
        var body = new JsonObject
        {
            ["symbol"] = PaperAccount.Text(c, "symbol"), ["side"] = type == "market" ? PaperAccount.Text(c, "side") : kind.StartsWith("buy", StringComparison.Ordinal) ? "buy" : "sell",
            ["volume"] = PaperAccount.Num(c, "volume"), ["comment"] = PaperAccount.Text(c, "comment"), ["client_mutation_id"] = id,
        };
        if (type == "pending") body["price"] = PaperAccount.Num(c, "price");
        // Left out, there is none.
        if (PaperAccount.Num(c, "sl") is var sl and > 0) body["sl"] = sl;
        if (PaperAccount.Num(c, "tp") is var tp and > 0) body["tp"] = tp;
        for (var again = 0; ; again++)
        {
            try
            {
                return await Order(() => _api.Ask(HttpMethod.Post, $"/{Id}/orders", body)).ConfigureAwait(false);
            }
            catch (HubError) when (again < 2 && _now() - began < RetryForMs)
            {
                // The same number again: the hub places it once.
                await _pause(600 * (again + 1)).ConfigureAwait(false);
            }
        }
    }

    private Task<JsonObject> ChangeAsync(JsonObject c, string type, JsonObject? held)
    {
        var ticket = (long)PaperAccount.Num(c, "ticket");
        JsonObject Levels(bool price)
        {
            var o = new JsonObject { ["sl"] = PaperAccount.Num(c, "sl"), ["tp"] = PaperAccount.Num(c, "tp") };
            if (price) o["price"] = PaperAccount.Num(c, "price");
            return o;
        }
        switch (type)
        {
            case "modify_position": return Order(() => _api.Ask(HttpMethod.Patch, $"/{Id}/positions/{ticket}", Levels(false)));
            case "modify_order": return Order(() => _api.Ask(HttpMethod.Patch, $"/{Id}/orders/{ticket - OrderBase}", Levels(true)));
            case "cancel_order": return Order(() => _api.Ask(HttpMethod.Delete, $"/{Id}/orders/{ticket - OrderBase}", null));
            case "close_position":
                double pct = 100;
                if (PaperAccount.Num(c, "volume") is var part and > 0)
                {
                    var open = held is null ? null : Rows(held, "positions").FirstOrDefault(p => (long)PaperAccount.Num(p, "id") == ticket);
                    if (open is null) throw new Refused("That trade is no longer open.");
                    pct = Math.Min(100, part / PaperAccount.Num(open, "volume") * 100);
                }
                return Order(() => _api.Ask(HttpMethod.Post, $"/{Id}/positions/{ticket}/close", new JsonObject { ["close_pct"] = pct, ["reason"] = "Closed by you" }));
            default: throw new Refused("A paper account does not have that.");
        }
    }

    /// <summary>The hub said no, so nothing happened. A lost answer, or a session that ended on the way, says nothing.</summary>
    private static async Task<JsonObject> Order(Func<Task<JsonObject>> ask)
    {
        try { return await ask().ConfigureAwait(false); }
        catch (HubError e) when (e.Code is >= 400 and < 500 and not (401 or 408))
        {
            throw new Refused(char.ToUpperInvariant(e.Error[0]) + e.Error[1..]);
        }
    }
}
