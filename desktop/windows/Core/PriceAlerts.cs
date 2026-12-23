using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// One of the member's price alerts, as the hub keeps it for all their devices
/// (web/src/trading/alert-rules.ts). What this app does not show is kept.
/// </summary>
public sealed class PriceAlert(JsonObject raw)
{
    private static string Str(JsonNode? n) => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";
    private static double Num(JsonNode? n) => ChartBox.Num(n) ?? 0;
    private JsonObject Trigger => raw["trigger"] as JsonObject ?? new JsonObject();

    public string Id => Str(raw["id"]);
    public string Symbol => Str(raw["symbol"]);
    /// <summary>"above", "below", "cross", "pct_move" or "orderflow".</summary>
    public string Kind => Str(Trigger["type"]);
    /// <summary>The price it watches, or null for the kinds that watch none.</summary>
    public double? Level => Kind is "above" or "below" or "cross" ? ChartBox.Num(Trigger["level"]) : null;
    public string Direction => Str(Trigger["direction"]) is { Length: > 0 } d ? d : "either";
    public double Percent => Num(Trigger["pct"]);
    public long WindowMs => (long)Num(Trigger["window_ms"]);
    /// <summary>"bid", "ask" or "mid".</summary>
    public string Side => Str(raw["side"]) is { Length: > 0 } s ? s : "mid";
    public bool Every => Str(raw["repeat"]) == "every";
    public long CooldownMs => (long)Num(raw["cooldown_ms"]);
    public long? ExpiresMs => ChartBox.Num(raw["expires_ms"]) is { } e ? (long)e : null;
    public string Note => Str(raw["note"]);
    public string Sound => Str(raw["sound"]) is { Length: > 0 } s ? s : "default";
    public string Webhook => Str(raw["webhook_url"]);
    public bool Paused => raw["paused"] is JsonValue v && v.TryGetValue<bool>(out var p) && p;
    /// <summary>"watching", "paused", "fired" or "expired".</summary>
    public string Status => Str(raw["status"]);
    public int Fired => (int)Num(raw["fired_count"]);
    public long? LastFiredMs => ChartBox.Num(raw["last_fired_ms"]) is { } e ? (long)e : null;
    public bool Live => Status is "watching" or "paused";

    public string StatusWords => Status switch
    {
        "watching" when raw["flow_paused"] is JsonValue v && v.TryGetValue<bool>(out var p) && p => $"○ {(Str(raw["flow_note"]) is { Length: > 0 } why ? why : "Paused: no live order flow")}",
        "watching" => "● Watching", "paused" => "○ Paused", "fired" => "✓ Fired", _ => "– Expired",
    };

    /// <summary>One line for a list, the same words as the other apps.</summary>
    public string Words(Func<double, string> price)
    {
        var market = MarketNames.Friendly(EngineSnapshot.Plain(Symbol));
        var way = Direction == "either" ? "" : $" {Direction}";
        return Kind switch
        {
            "above" => $"{market} at or above {price(Level ?? 0)}",
            "below" => $"{market} at or below {price(Level ?? 0)}",
            "cross" => $"{market} crosses{way} {price(Level ?? 0)}",
            "pct_move" => $"{market} moves{way} {OrderDraft.Plain(Percent)}% within {WindowWords(WindowMs)}",
            _ => $"{market}: {Str(Trigger["event"]) switch { "large_trade" => "a large trade", "sweep" => "a sweep", "iceberg" => "an iceberg", var other => other.Replace('_', ' ') }} in the order flow",
        };
    }

    public static string WindowWords(long ms)
    {
        var m = (long)Math.Round(ms / 60_000.0);
        static string Unit(long n, string w) => $"{n} {w}{(n == 1 ? "" : "s")}";
        return m % 1440 == 0 ? Unit(m / 1440, "day") : m % 60 == 0 ? Unit(m / 60, "hour") : Unit(m, "minute");
    }

    /// <summary>The rule without what the hub sets itself: what is sent to change it.</summary>
    public JsonObject Draft()
    {
        var o = (JsonObject)raw.DeepClone();
        foreach (var key in new[] { "status", "fired_count", "last_fired_ms", "version", "created_ms", "updated_ms", "flow_paused", "flow_note" }) o.Remove(key);
        if (Webhook.Length == 0) o.Remove("webhook_url");
        return o;
    }

    public JsonObject Moved(double level)
    {
        var o = Draft();
        if (Level is not null) ((JsonObject)o["trigger"]!)["level"] = level;
        return o;
    }

    public JsonObject WithPaused(bool paused)
    {
        var o = Draft();
        o["paused"] = paused;
        return o;
    }

    /// <summary>A new alert at a price: the commonest one, from the chart.</summary>
    public static JsonObject At(string symbol, double level) => new AlertForm(symbol) { Level = OrderDraft.Plain(level) }.ToDraft();

    public static (List<PriceAlert> Alerts, bool OrderFlow) Read(JsonNode? answer)
    {
        var o = answer as JsonObject;
        return ((o?["alerts"] as JsonArray ?? new JsonArray()).OfType<JsonObject>().Select(a => new PriceAlert((JsonObject)a.DeepClone())).Where(a => a.Id.Length > 0).ToList(),
            o?["orderflow"] is JsonValue v && v.TryGetValue<bool>(out var on) && on);
    }
}

/// <summary>An alert being written: its boxes as they are typed.</summary>
public sealed record AlertForm(string Symbol)
{
    public string Kind { get; init; } = "cross";
    public string Level { get; init; } = "";
    public string Direction { get; init; } = "either";
    public string Percent { get; init; } = "1";
    public long WindowMs { get; init; } = 3_600_000;
    public string Event { get; init; } = "large_trade";
    public string Side { get; init; } = "mid";
    public bool Every { get; init; }
    public string PauseMinutes { get; init; } = "1";
    public long? ExpiresMs { get; init; }
    public string Note { get; init; } = "";
    public string Sound { get; init; } = "default";
    public string Webhook { get; init; } = "";
    public bool Paused { get; init; }
    /// <summary>The alert being changed: anything not on the form is kept.</summary>
    public PriceAlert? Base { get; init; }

    public static readonly (string Key, string Words)[] Kinds =
    {
        ("above", "At or above"), ("below", "At or below"), ("cross", "Crosses"), ("pct_move", "Moves by %"), ("orderflow", "Order flow (Bitcoin)"),
    };
    public static readonly (string Key, string Words)[] Directions = { ("either", "Either way"), ("up", "▲ Up"), ("down", "▼ Down") };
    public static readonly long[] Windows = { 300_000, 900_000, 3_600_000, 14_400_000, 86_400_000 };
    public static readonly (string Key, string Words)[] Events = { ("large_trade", "Large trade"), ("sweep", "Sweep"), ("iceberg", "Iceberg") };
    public static readonly (string Key, string Words)[] Sounds = { ("default", "Default"), ("chime", "Chime"), ("bell", "Bell"), ("silent", "Silent") };

    public static AlertForm Of(PriceAlert a) => new(a.Symbol)
    {
        Kind = a.Kind, Level = a.Level is { } l ? OrderDraft.Plain(l) : "", Direction = a.Direction,
        Percent = a.Kind == "pct_move" ? OrderDraft.Plain(a.Percent) : "1", WindowMs = a.Kind == "pct_move" ? a.WindowMs : 3_600_000,
        Event = a.Kind == "orderflow" ? (string?)((JsonObject)a.Draft()["trigger"]!)["event"] ?? "large_trade" : "large_trade",
        Side = a.Side, Every = a.Every, PauseMinutes = OrderDraft.Plain(a.CooldownMs / 60_000.0), ExpiresMs = a.ExpiresMs,
        Note = a.Note, Sound = a.Sound, Webhook = a.Webhook, Paused = a.Paused, Base = a,
    };

    /// <summary>Why it cannot be saved yet, or null.</summary>
    public string? Problem()
    {
        if (Symbol.Trim().Length == 0) return "Choose a market.";
        if (Kind is "above" or "below" or "cross" && !(OrderDraft.Typed(Level) > 0)) return "Enter the price to watch.";
        if (Kind == "pct_move" && !(OrderDraft.Typed(Percent) is > 0 and <= 100)) return "Enter a move between 0 and 100%.";
        if (Kind == "orderflow" && !Symbol.StartsWith("BTC", StringComparison.OrdinalIgnoreCase)) return "Order-flow alerts work on Bitcoin for now.";
        if (Every && OrderDraft.Typed(PauseMinutes) is null) return "Enter the pause between repeats in minutes.";
        var hook = Webhook.Trim();
        return hook.Length > 0 && (!hook.StartsWith("https://", StringComparison.Ordinal) || hook.Length > 500 || hook.Any(char.IsWhiteSpace)) ? "The webhook must be an https:// address." : null;
    }

    /// <summary>What the hub is sent. Only for a form with no problem.</summary>
    public JsonObject ToDraft()
    {
        var o = Base?.Draft() ?? new JsonObject();
        o["symbol"] = Symbol.Trim();
        o["trigger"] = Kind switch
        {
            "cross" => new JsonObject { ["type"] = Kind, ["level"] = OrderDraft.Typed(Level) ?? 0, ["direction"] = Direction },
            "pct_move" => new JsonObject { ["type"] = Kind, ["pct"] = OrderDraft.Typed(Percent) ?? 0, ["window_ms"] = WindowMs, ["direction"] = Direction },
            "orderflow" => new JsonObject { ["type"] = Kind, ["event"] = Event, ["min_qty"] = null },
            _ => new JsonObject { ["type"] = Kind, ["level"] = OrderDraft.Typed(Level) ?? 0 },
        };
        o["side"] = Side;
        o["repeat"] = Every ? "every" : "once";
        o["cooldown_ms"] = Every ? (long)Math.Round((OrderDraft.Typed(PauseMinutes) ?? 1) * 60_000) : 60_000;
        o["expires_ms"] = ExpiresMs;
        o["note"] = Note.Trim() is var note && note.Length > 1000 ? note[..1000] : Note.Trim();
        o["sound"] = Sound;
        o["paused"] = Paused;
        o.Remove("webhook_url");
        if (Webhook.Trim().Length > 0) o["webhook_url"] = Webhook.Trim();
        return o;
    }
}
