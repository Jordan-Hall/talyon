using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>What the engine answered: its status and its words. No answer at all is an exception, never one of these.</summary>
public sealed record EngineAnswer(int Status, string Body);

public enum OrderState { Placed, Refused, Unknown }

/// <summary>What became of an order or a change, in words to show.</summary>
public sealed record OrderOutcome(OrderState State, string Words);

/// <summary>A request that has been, or is about to be, sent. Kept on disk until there is a real answer.</summary>
/// <param name="Account">The app's own id for the account it is for. It is never sent for another.</param>
/// <param name="About">What it asks for, in words, to show again after a restart.</param>
public sealed record HeldOrder(string Account, string Endpoint, string Id, JsonObject Body, string About)
{
    /// <summary>The engine puts this in the order's comment at the broker (engine.rs short_hash), so an order can be found again by it.</summary>
    public string Tag => ShortHash(Id);

    public static string ShortHash(string s)
    {
        var h = 0xcbf29ce484222325UL;
        foreach (var b in Encoding.UTF8.GetBytes(s)) h = unchecked((h ^ b) * 0x100000001b3UL);
        return ((uint)(h >> 32) ^ (uint)h).ToString("x8");
    }

    public string ToJson() => new JsonObject
    {
        ["account"] = Account, ["endpoint"] = Endpoint, ["id"] = Id, ["body"] = Body.DeepClone(), ["about"] = About,
    }.ToJsonString();

    public static HeldOrder? FromJson(string? json)
    {
        try
        {
            if (string.IsNullOrWhiteSpace(json) || JsonNode.Parse(json) is not JsonObject o || o["body"] is not JsonObject body) return null;
            var held = new HeldOrder((string?)o["account"] ?? "", (string?)o["endpoint"] ?? "", (string?)o["id"] ?? "", (JsonObject)body.DeepClone(), (string?)o["about"] ?? "");
            return held.Account.Length > 0 && held.Id.Length > 0 && OrderDesk.Endpoints.Contains(held.Endpoint) ? held : null;
        }
        catch (Exception e) when (e is JsonException or InvalidOperationException or FormatException)
        {
            return null;
        }
    }
}

/// <summary>One unanswered request per account, in a folder of its own.</summary>
public sealed class HeldOrders(string folder)
{
    private readonly object _lock = new();

    private string PathFor(string account) =>
        Path.Combine(folder, Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(account)))[..32].ToLowerInvariant() + ".json");

    public HeldOrder? For(string account)
    {
        lock (_lock)
        {
            try
            {
                var path = PathFor(account);
                return File.Exists(path) && HeldOrder.FromJson(File.ReadAllText(path)) is { } held && held.Account == account ? held : null;
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException)
            {
                return null;
            }
        }
    }

    /// <summary>Throws when it cannot be written: an order that could not be remembered must not be sent.</summary>
    public void Keep(HeldOrder order)
    {
        lock (_lock)
        {
            Directory.CreateDirectory(folder);
            var path = PathFor(order.Account);
            File.WriteAllText(path + ".tmp", order.ToJson());
            File.Move(path + ".tmp", path, overwrite: true);
        }
    }

    public void Settle(string account)
    {
        lock (_lock)
        {
            try { File.Delete(PathFor(account)); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { /* Looked at again next time: a check then settles it. */ }
        }
    }
}

/// <summary>
/// Sends one order or change at a time for an account (web/src/trading/deliver.ts
/// and intent.ts). It is saved first and only let go of once there is a real
/// answer. The same id is used every time it is asked about, and the engine
/// never places one id twice.
/// </summary>
public sealed class OrderDesk(HeldOrders held)
{
    public static readonly string[] Endpoints = { "/mutate", "/one-click", "/execution/trade-action" };

    private readonly SemaphoreSlim _one = new(1, 1);

    public HeldOrder? Waiting(string account) => held.For(account);

    public static string NewId() => "desktop:" + Guid.NewGuid().ToString("N");

    /// <summary>The engine takes a change to a trade only under an id of this form, from any app (mobile_trades.rs).</summary>
    public static string ChangeId() => "mobile:" + Guid.NewGuid();

    /// <summary>A new order for the account shown.</summary>
    public static HeldOrder Order(string account, OrderDraft draft, string about)
    {
        var id = NewId();
        return new HeldOrder(account, draft.Endpoint, id, new JsonObject { ["client_mutation_id"] = id, ["command"] = draft.Command() }, about);
    }

    /// <summary>A change to one open trade or waiting order, with the trade exactly as it was looked at: the engine refuses if it has moved since.</summary>
    public static HeldOrder Change(string account, EngineSnapshot s, TradeRow t, JsonObject operation, string about)
    {
        var id = ChangeId();
        var body = new JsonObject
        {
            ["mutation_id"] = id,
            ["account"] = new JsonObject { ["login"] = s.Login, ["server"] = s.Server, ["currency"] = s.Currency },
            ["ticket"] = t.Ticket,
            ["expected"] = new JsonObject
            {
                ["symbol"] = t.Symbol, ["direction"] = t.Direction, ["volume"] = t.Volume, ["entry"] = t.Entry,
                ["sl"] = t.Sl, ["tp"] = t.Tp, ["stop_limit"] = t.StopLimit, ["expiry"] = t.Expiry,
            },
            ["operation"] = operation.DeepClone(),
        };
        return new HeldOrder(account, "/execution/trade-action", id, body, about);
    }

    /// <summary>Sends it, once. Refuses to start while an earlier one is unanswered.</summary>
    public async Task<OrderOutcome> SendAsync(HeldOrder order, Func<string, JsonObject, Task<EngineAnswer>> post)
    {
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            if (held.For(order.Account) is { } earlier && earlier.Id != order.Id)
                return new OrderOutcome(OrderState.Refused, "Not sent. An earlier request has no answer yet. Check it first.");
            try { held.Keep(order); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException)
            {
                return new OrderOutcome(OrderState.Refused, "Not sent. This PC could not save the request first. Check there is space on the disk.");
            }
            return await AskAsync(order, post, again: false).ConfigureAwait(false);
        }
        finally { _one.Release(); }
    }

    /// <summary>
    /// Asks what became of an unanswered request. The account is read first: an
    /// order that is there is placed, one the engine is still settling stays
    /// unknown. Only one that is nowhere is offered to be sent again, by the
    /// person, with the same id.
    /// </summary>
    /// <param name="comments">Every comment on the account's trades, waiting orders and recent deals, read after the request was sent.</param>
    public CheckResult Look(string account, EngineSnapshot? now, IEnumerable<string> comments)
    {
        if (held.For(account) is not { } order) return new CheckResult(Lookup.Settled, "There is nothing waiting for an answer.");
        if (now is null || !now.TransportUp) return new CheckResult(Lookup.CannotTell, "The account cannot be read now. Check again once it is connected.");
        if (now.Uncertain.Contains(order.Id)) return new CheckResult(Lookup.CannotTell, "The account has not confirmed it yet. Do not place it again. This can take up to ten minutes.");
        if (comments.Any(c => c.Contains(order.Tag, StringComparison.Ordinal)))
        {
            held.Settle(account);
            return new CheckResult(Lookup.Settled, "The order is on your account. It was placed.");
        }
        return new CheckResult(Lookup.NotFound, order.Endpoint == "/execution/trade-action"
            ? "Look at the trade below. If it has not changed, send the same change again, or let it go."
            : "It is not on your account. You can send the same order again, or let it go. It can never be placed twice.");
    }

    /// <summary>Sends the very same request again. The engine replays its answer if it had one.</summary>
    public async Task<OrderOutcome> AgainAsync(string account, Func<string, JsonObject, Task<EngineAnswer>> post)
    {
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            return held.For(account) is { } order
                ? await AskAsync(order, post, again: true).ConfigureAwait(false)
                : new OrderOutcome(OrderState.Refused, "There is nothing waiting for an answer.");
        }
        finally { _one.Release(); }
    }

    /// <summary>The person looked and says it is settled.</summary>
    public void LetGo(string account) => held.Settle(account);

    private static string Done(HeldOrder order) => order.Endpoint != "/execution/trade-action" ? "The order is confirmed." : J.S(J.O(order.Body, "operation"), "action") switch
    {
        "close" => "The trade is closed.",
        "partial" => $"{OrderDraft.Plain(J.D(J.O(order.Body, "operation"), "volume"))} lots are closed. The rest stays open.",
        "cancel" => "The order is cancelled.",
        _ => "The change is confirmed.",
    };

    private async Task<OrderOutcome> AskAsync(HeldOrder order, Func<string, JsonObject, Task<EngineAnswer>> post, bool again)
    {
        EngineAnswer answer;
        try { answer = await post(order.Endpoint, (JsonObject)order.Body.DeepClone()).ConfigureAwait(false); }
        catch (Exception)
        {
            return NoAnswer;
        }
        var body = Read(answer.Body);
        if (answer.Status is >= 200 and < 300 && body?["ok"] is JsonValue ok && ok.TryGetValue<bool>(out var yes))
        {
            held.Settle(order.Account);
            if (yes) return new OrderOutcome(OrderState.Placed, Done(order));
            var why = Words(body["error"]);
            // The engine looked for ten minutes, settled it as never placed, and gives that same answer to this id from then on (engine.rs).
            if (why.StartsWith("not at the broker:", StringComparison.Ordinal))
                return new OrderOutcome(OrderState.Refused, order.Endpoint == "/execution/trade-action"
                    ? "That change was never made. Make it again if you still want it."
                    : "That order was never placed. Place a new one if you still want it.");
            return new OrderOutcome(OrderState.Refused, $"Refused: {(why.Length > 0 ? why : "no reason was given")}");
        }
        var code = Words(body?["error"]);
        // The engine checks that trading is on before it looks the id up, so on a second ask these say nothing about the first.
        if (again && (code is "not_armed" or "lease_held_by"))
            return new OrderOutcome(OrderState.Unknown, $"{RefusalWords(code, "")} Then try again: this request still has no answer.");
        if (!Definite(answer.Status, code)) return NoAnswer;
        held.Settle(order.Account);
        return new OrderOutcome(OrderState.Refused, $"Not placed. {RefusalWords(code, Words(body?["detail"]))}");
    }

    private static readonly OrderOutcome NoAnswer = new(OrderState.Unknown, "No answer yet. It may have gone through. Check before you send another.");

    /// <summary>Answers that mean nothing was sent to the broker. Everything else may have been.</summary>
    public static bool Definite(int status, string code) => status switch
    {
        400 => code == "invalid",
        422 => code == "review_required",
        409 => code is "not_armed" or "lease_held_by" or "stale_state" or "stale_quote" or "risk_cap_exceeded",
        _ => false,
    };

    /// <summary>The engine's refusals in plain words. A broken non-negotiable comes in its own words already.</summary>
    public static string RefusalWords(string code, string detail) => code switch
    {
        "find_only" => "Broker accounts are view only in this version.",
        "not_armed" => "This account is disarmed. Arm it first.",
        "lease_held_by" => "Another device is in charge of this account.",
        "stale_state" => "Your account’s details are out of date. Wait a moment and try again.",
        "stale_quote" => "The price is out of date, or this market is closed.",
        "risk_cap_exceeded" => detail.Length > 0 ? Sentence(Bare(detail)) : "This would put more at risk than your limit allows.",
        "review_required" => ReviewWords(Bare(detail)),
        _ => Sentence(Bare(detail.Length > 0 ? detail : code)),
    };

    /// <summary>What the engine puts before its own reason.</summary>
    private static string Bare(string s)
    {
        foreach (var start in new[] { "invalid:", "non-negotiable:" })
            if (s.TrimStart().StartsWith(start, StringComparison.OrdinalIgnoreCase)) s = s.TrimStart()[start.Length..];
        s = s.Trim();
        // "hedging_not_allowed: a sell on ... is open": the words say it without the code.
        var at = s.IndexOf(": ", StringComparison.Ordinal);
        if (at > 0 && s[..at].Contains('_') && !s[..at].Contains(' ')) s = s[(at + 2)..];
        // An engine from before the switch had a place of its own still names the old one.
        return s.Replace("or turn on hedging in Settings, Risk and safety", "or allow hedging in Settings", StringComparison.Ordinal).Trim();
    }

    /// <summary>Why a change to a trade was turned down (trade_change.rs, mobile_trades.rs).</summary>
    private static string ReviewWords(string why) => why switch
    {
        "" or "trade_changed_refresh_and_review" => "The trade has changed since you looked. Look at it again.",
        "account_changed_refresh_required" => "The account has changed since you looked. Look at it again.",
        "position_already_closed" => "That trade is already closed.",
        "pending_order_missing_or_already_filled" => "That order is no longer waiting. It was filled or cancelled.",
        "stop_already_at_or_beyond_breakeven" => "The stop is already at breakeven or better.",
        "partial_must_leave_a_broker_valid_remainder" => "What is left would be too small for this account. Close less, or all of it.",
        "protection_on_wrong_side_or_too_close" => "The stop or target is on the wrong side of the price, or too close to it.",
        "pending_entry_on_wrong_side_or_too_close" => "That price is on the wrong side of the price now, or too close to it.",
        "pending_stop_on_wrong_side_or_too_close" => "The stop is on the wrong side of the order’s price, or too close to it.",
        "pending_target_on_wrong_side_or_too_close" => "The target is on the wrong side of the order’s price, or too close to it.",
        "protection_inside_broker_freeze_distance" or "pending_order_inside_broker_freeze_distance" => "The price is too close for a change to be allowed now.",
        "strategy_owns_position_management" => "A strategy looks after this trade.",
        "no_quote" or "invalid_quote" => "There is no price for this market right now.",
        _ => Sentence(why),
    };

    private static string Sentence(string s)
    {
        s = s.Trim();
        if (s.Length > 0 && !s.Contains(' ')) s = s.Replace('_', ' ');
        return s.Length == 0 ? "It gave no reason." : char.ToUpperInvariant(s[0]) + s[1..].TrimEnd('.') + ".";
    }

    private static string Words(JsonNode? n) => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";

    private static JsonObject? Read(string body)
    {
        try { return JsonNode.Parse(body) as JsonObject; }
        catch (JsonException) { return null; }
    }
}

/// <summary>The engine's refusals of anything that is not an order, in words to show.</summary>
public static class EngineWords
{
    public static string Refusal(EngineAnswer a)
    {
        JsonObject? body = null;
        try { body = JsonNode.Parse(a.Body) as JsonObject; }
        catch (JsonException) { /* Its status is all there is. */ }
        static string Of(JsonNode? n) => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";
        var code = Of(body?["error"]);
        var detail = Of(body?["detail"]);
        if (detail.Length == 0) detail = Of(body?["message"]);
        return code.Length + detail.Length == 0 ? $"The engine said no ({a.Status})." : Plain(OrderDesk.RefusalWords(code, detail));
    }

    /// <summary>Without the engine's own name for its line to the broker, which says nothing to a member.</summary>
    private static string Plain(string words)
    {
        const string line = "transport unavailable: ";
        if (!words.StartsWith(line, StringComparison.OrdinalIgnoreCase) || words.Length == line.Length) return words;
        return char.ToUpperInvariant(words[line.Length]) + words[(line.Length + 1)..];
    }
}

public enum Lookup { Settled, NotFound, CannotTell }

public sealed record CheckResult(Lookup State, string Words);

/// <summary>An open trade or a waiting order, the same shape for both.</summary>
/// <param name="Direction">"buy" or "sell" for an open trade; the order's kind, such as "buy_limit", for a waiting one.</param>
public sealed record TradeRow(long Ticket, string Symbol, string Direction, double Volume, double Entry, double Sl, double Tp, double StopLimit, long Expiry)
{
    public bool Pending => Direction is not ("buy" or "sell");
    public bool Buy => Direction.StartsWith("buy", StringComparison.Ordinal);

    public static TradeRow Of(EnginePosition p) => new(p.Ticket, p.Symbol, p.IsBuy ? "buy" : "sell", p.Volume, p.PriceOpen, p.Sl, p.Tp, 0, 0);
    public static TradeRow Of(EngineOrder o) => new(o.Ticket, o.Symbol, o.Kind, o.Volume, o.Price, o.Sl, o.Tp, o.StopLimit, o.Expiry);

    public static JsonObject Close => new() { ["action"] = "close" };
    public static JsonObject Cancel => new() { ["action"] = "cancel" };
    public static JsonObject PartOf(double lots) => new() { ["action"] = "partial", ["volume"] = lots };
    public JsonObject Breakeven => new() { ["action"] = "breakeven", ["price"] = Entry };

    public JsonObject Edit(double sl, double tp, double? entry = null)
    {
        var o = new JsonObject { ["action"] = "edit", ["sl"] = sl, ["tp"] = tp };
        if (Pending) o["entry"] = entry ?? Entry;
        return o;
    }

    /// <summary>Why these levels make no sense for this trade, or null.</summary>
    public string? EditProblem(double sl, double tp, double entry, Quote? q)
    {
        if (!(sl >= 0) || !(tp >= 0) || !double.IsFinite(sl) || !double.IsFinite(tp)) return "A stop or target is a price above 0. Leave it blank for none.";
        if (Pending && !(entry > 0)) return "Enter the price.";
        // An open trade's stop is judged from the price now: past the entry it locks in profit.
        var from = Pending ? entry : q is not { } now ? 0 : Buy ? now.Bid : now.Ask;
        if (!(from > 0)) return null;
        var of = Pending ? "the entry" : "the price now";
        if (sl > 0 && (Buy ? sl >= from : sl <= from)) return $"The stop must be {(Buy ? "below" : "above")} {of}.";
        if (tp > 0 && (Buy ? tp <= from : tp >= from)) return $"The target must be {(Buy ? "above" : "below")} {of}.";
        return null;
    }
}
