using System.Globalization;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>Something a non-negotiable can watch (web/src/trading/rule-draft.ts KINDS).</summary>
/// <param name="Unit">What the number counts; null when the rule simply applies.</param>
/// <param name="Loss">Typed as a loss ("3" is down 3%), sent as a result below zero.</param>
/// <param name="Chain">Later steps may follow it.</param>
public sealed record RuleKind(string Key, string Label, string Group, string Op, string Window, string? Unit = null, double Most = 0, double[]? Quick = null,
    string? Event = null, bool Loss = false, bool Chain = false, int Flag = 1);

/// <summary>What happens after the rule breaks, and what sets that off.</summary>
public sealed record RuleStep(string On, string Value, string Does, string Minutes = "30", bool SameDay = false);

/// <summary>
/// A non-negotiable while it is being written. The engine checks and words
/// every rule; this only builds one it accepts.
/// </summary>
public sealed record RuleDraft(string Kind)
{
    public string Value { get; init; } = "";
    public string Markets { get; init; } = "";
    /// <summary>1 is Monday.</summary>
    public IReadOnlyList<int> Days { get; init; } = Array.Empty<int>();
    public string From { get; init; } = "";
    public string To { get; init; } = "";
    /// <summary>"london", "new_york" or "fixed".</summary>
    public string Zone { get; init; } = "london";
    /// <summary>"all", "own" or "auto".</summary>
    public string Who { get; init; } = "all";
    public string Does { get; init; } = "refuse";
    public string Minutes { get; init; } = "30";
    public IReadOnlyList<RuleStep> Steps { get; init; } = Array.Empty<RuleStep>();
    /// <summary>The rule being edited: what the form does not show is kept.</summary>
    public JsonObject? Base { get; init; }

    public const int MostLinks = 5;
    public static readonly string[] DayNames = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" };

    public static readonly IReadOnlyList<(string Key, string Words)> DoesWords = new[]
    {
        ("refuse", "Refuse the order"), ("stop_for_day", "Stop for the day"), ("pause_minutes", "Pause"), ("close_trades", "Close trades"),
    };

    private const string Size = "Risk and size", Timing = "Trades and timing", Results = "Results and losses", Conditions = "Market conditions", Stops = "Stops", Holding = "Holding";
    private const string Pct = "% of the account";

    public static readonly IReadOnlyList<RuleKind> Kinds = new RuleKind[]
    {
        new("risk_pct", "Most to risk on one trade", Size, "max", "trade", Pct, 20, new[] { 0.25, 0.5, 1, 2 }),
        new("open_risk_pct", "Most all open trades risk together", Size, "max", "now", Pct, 100, new double[] { 1, 2, 3, 5 }),
        new("lots", "Largest trade size", Size, "max", "trade", "lots", 100, new[] { 0.05, 0.1, 0.5, 1 }),
        new("reward_risk", "Least reward for the risk taken", Size, "min", "trade", "times the risk", 10, new[] { 1, 1.5, 2, 3 }),
        new("open_trades", "Most trades open at once", Timing, "max", "now", "trades", 100, new double[] { 1, 2, 3, 5 }),
        new("open_trades_symbol", "Most trades open on one market", Timing, "max", "now", "trades", 100, new double[] { 1, 2, 3 }),
        new("trades_day", "Most trades in a day", Timing, "max", "day", "trades", 100, new double[] { 3, 5, 8, 10 }),
        new("trades_day_symbol", "Most trades in a day on one market", Timing, "max", "day", "trades", 100, new double[] { 2, 3, 5 }),
        new("minutes_since_loss", "Wait after a losing trade", Timing, "min", "now", "minutes", 1440, new double[] { 15, 30, 60, 180 }),
        new("minutes_since_loss_symbol", "Wait after a losing trade on that market", Timing, "min", "now", "minutes", 1440, new double[] { 15, 30, 60, 180 }),
        new("session_open_wait", "Wait after a session opens", Timing, "min", "now", "minutes", 180, new double[] { 15, 30, 45, 60 }),
        new("outside_hours", "Only trade on the days and hours below", Timing, "is", "now"),
        new("add_to_loser", "Never add to a losing trade", Timing, "is", "trade"),
        new("losses_day", "After this many losses in a day", Results, "max", "day", "losses", 100, new double[] { 2, 3, 4 }, Chain: true),
        new("loss_streak", "After this many losses in a row", Results, "max", "day", "losses", 100, new double[] { 2, 3, 4 }, Chain: true),
        new("win_streak", "After this many wins in a row", Results, "max", "day", "wins", 100, new double[] { 3, 5 }),
        new("day_pnl_pct", "Once the day is down by", Results, "min", "day", Pct, 100, new double[] { 1, 2, 3, 5 }, Loss: true, Chain: true),
        new("week_pnl_pct", "Once the week is down by", Results, "min", "week", Pct, 100, new double[] { 3, 5, 8, 10 }, Loss: true, Chain: true),
        new("drawdown_pct", "Once the account is this far below its peak", Results, "max", "peak", Pct, 100, new double[] { 5, 8, 10 }, Chain: true),
        new("spread_pips", "No entries when the spread is over", Conditions, "max", "now", "pips", 1000, new double[] { 3, 5, 8 }),
        new("minutes_to_news", "No entries near high-impact (red) news", Conditions, "min", "now", "minutes either side", 1440, new double[] { 15, 30, 60 }),
        new("minutes_to_all_news", "No entries near any scheduled news", Conditions, "min", "now", "minutes either side", 1440, new double[] { 10, 15, 30 }),
        new("with_trend", "Only trade with the trend on a chart", Conditions, "is", "now", "hour chart: 1, 4 or 24", 24, new double[] { 1, 4, 24 }),
        new("has_stop", "Every trade must carry a stop", Stops, "is", "trade", Flag: 0),
        new("stop_further", "Never move a stop further away", Stops, "is", "trade", Event: "stop_change"),
        new("stop_removed", "Never remove a stop", Stops, "is", "trade", Event: "stop_change"),
        new("holding_overnight", "Do not hold trades overnight", Holding, "is", "now", Event: "holding"),
        new("holding_weekend", "Do not hold trades over the weekend", Holding, "is", "now", Event: "holding"),
    };

    public static RuleKind KindOf(string key) => Kinds.First(k => k.Key == key);

    /// <summary>What the form may do for this kind: closing trades is for ones being held.</summary>
    public static IReadOnlyList<string> DoesFor(string kind) =>
        KindOf(kind).Event == "holding" ? new[] { "close_trades" } : new[] { "refuse", "stop_for_day", "pause_minutes" };

    public static RuleDraft New(string kind) => new(kind)
    {
        Does = DoesFor(kind)[0],
        From = kind == "holding_overnight" ? "00:00" : "", To = kind == "holding_overnight" ? "21:00" : "",
    };

    /// <summary>The same rule watching something else: what still fits is kept.</summary>
    public RuleDraft WithKind(string kind)
    {
        var can = DoesFor(kind);
        var next = New(kind) with
        {
            Markets = Markets, Days = Days, Zone = Zone, Who = Who, Minutes = Minutes, Base = Base,
            Does = can.Contains(Does) ? Does : can[0], Steps = KindOf(kind).Chain ? Steps : Array.Empty<RuleStep>(),
        };
        return kind == "holding_overnight" ? next : next with { From = From, To = To };
    }

    // ---- the steps ---------------------------------------------------------------

    /// <summary>What may set off the step after one that does <paramref name="above"/>: after stopping for the day only closing is left.</summary>
    public static IReadOnlyList<string> TriggersAfter(string above) =>
        above == "close_trades" ? Array.Empty<string>() : above == "stop_for_day" ? new[] { "at_once" } : new[] { "losses", "down", "at_once" };

    public static IReadOnlyList<string> DoesAfter(string above, string on) =>
        on == "at_once" || above == "stop_for_day" ? new[] { "close_trades" } : new[] { "pause_minutes", "stop_for_day", "close_trades" };

    public string Above(int step) => step == 0 ? Does : Steps[step - 1].Does;

    public bool CanAddStep => KindOf(Kind).Chain && Steps.Count + 1 < MostLinks && TriggersAfter(Above(Steps.Count)).Count > 0;

    public RuleStep NextStep()
    {
        var before = Above(Steps.Count);
        var on = TriggersAfter(before)[0];
        var can = DoesAfter(before, on);
        return new RuleStep(on, "1", can.Contains("stop_for_day") ? "stop_for_day" : can[0], "30", true);
    }

    // ---- what is typed --------------------------------------------------------------

    private static double? Number(string text) => OrderDraft.Typed(text);
    private static bool Whole(string text, double most) => Number(text) is { } n && n == Math.Floor(n) && n >= 1 && n <= most;

    public static int? MinutesOf(string clock)
    {
        var p = clock.Trim().Split(':');
        return p.Length == 2 && p[0].Length is 1 or 2 && p[1].Length == 2 && int.TryParse(p[0], NumberStyles.None, CultureInfo.InvariantCulture, out var h)
               && int.TryParse(p[1], NumberStyles.None, CultureInfo.InvariantCulture, out var m) && h < 24 && m < 60 ? h * 60 + m : null;
    }

    private static string ClockOf(int m) => $"{m / 60:00}:{m % 60:00}";

    private static List<string> MarketsOf(string text) =>
        text.Split(new[] { ' ', ',', ';', '\t', '\n', '\r' }, StringSplitOptions.RemoveEmptyEntries).Select(s => s.ToUpperInvariant()).ToList();

    /// <summary>What is missing or wrong, in words; null once it can be saved.</summary>
    public string? Problem()
    {
        var k = KindOf(Kind);
        if (k.Unit is not null)
        {
            var v = Number(Value);
            if (v is null or <= 0) return "Type a number above 0.";
            if (v < (Kind == "session_open_wait" ? 1 : 0) || v > k.Most) return $"Type a number up to {OrderDraft.Plain(k.Most)}.";
            if (Kind == "with_trend" && v is not (1 or 4 or 24)) return "The trend chart must be 1, 4 or 24 hours.";
        }
        if (MarketsOf(Markets).Count > 10) return "A rule can name at most 10 markets.";
        var hours = From.Length > 0 || To.Length > 0;
        if (hours)
        {
            var (from, to) = (MinutesOf(From), MinutesOf(To));
            if (from is null || to is null) return "Set both a from and a to time.";
            if (from == to) return "The hours must start and end at different times.";
        }
        if (Kind == "outside_hours" && Days.Count == 0 && !hours) return "Pick the days or the hours you may trade.";
        if (Kind == "holding_overnight" && !hours) return "Set the hours trades may be held, such as 00:00 to 21:00.";
        if (Does == "pause_minutes" && !Whole(Minutes, 1440)) return "A pause is 1 to 1,440 minutes.";
        var deepest = Kind == "day_pnl_pct" ? Number(Value) : null;
        for (var i = 0; i < Steps.Count; i++)
        {
            var s = Steps[i];
            var n = $"Step {i + 2}: ";
            var before = Above(i);
            if (!TriggersAfter(before).Contains(s.On) || !DoesAfter(before, s.On).Contains(s.Does)) return $"{n}this cannot come after the step above.";
            if (s.On == "losses" && !Whole(s.Value, 10)) return $"{n}type how many more losses, from 1 to 10.";
            if (s.On == "down")
            {
                var v = Number(s.Value);
                if (v is null or <= 0 or > 100) return $"{n}type how far down the day is, in %.";
                if (deepest is not null && v <= deepest) return $"{n}the day must be down more than {OrderDraft.Plain(deepest.Value)}% for this step to happen.";
                deepest = v;
            }
            if (s.Does == "pause_minutes" && !Whole(s.Minutes, 1440)) return $"{n}a pause is 1 to 1,440 minutes.";
        }
        return null;
    }

    private static JsonNode Action(string does, string minutes) =>
        does == "pause_minutes" ? new JsonObject { ["pause_minutes"] = (int)(Number(minutes) ?? 0) } : JsonValue.Create(does)!;

    /// <summary>The rule as the engine takes it. Only for a draft with no problem.</summary>
    public JsonObject ToRule()
    {
        var k = KindOf(Kind);
        var typed = k.Unit is not null ? Number(Value) ?? 0 : k.Flag;
        var rule = (JsonObject?)Base?.DeepClone() ?? new JsonObject();
        var oldLimit = Base?["limit"] as JsonObject;
        var oldHours = (Base?["when"] as JsonObject)?["hours"] as JsonObject;
        rule.Remove("then");
        var when = new JsonObject
        {
            ["event"] = k.Event ?? "entry", ["who"] = Who,
            ["symbols"] = new JsonArray(MarketsOf(Markets).Select(m => (JsonNode?)m).ToArray()),
            ["days"] = new JsonArray(Days.Order().Select(d => (JsonNode?)d).ToArray()),
        };
        if (From.Length > 0)
            when["hours"] = new JsonObject
            {
                ["from_min"] = MinutesOf(From), ["to_min"] = MinutesOf(To), ["zone"] = Zone,
                ["utc_offset_min"] = Zone == "fixed" ? Int(oldHours?["utc_offset_min"]) ?? 0 : Zone == "london" ? 0 : -300,
            };
        rule["when"] = when;
        rule["limit"] = new JsonObject
        {
            ["metric"] = k.Key, ["op"] = k.Op, ["value"] = k.Loss ? -typed : typed,
            ["window"] = Text(oldLimit?["metric"]) == k.Key && Text(oldLimit?["window"]) is { Length: > 0 } window ? window : k.Window,
        };
        rule["action"] = Action(Does, Minutes);
        if (Steps.Count > 0)
            rule["then"] = new JsonArray(Steps.Select(s =>
            {
                var o = new JsonObject();
                if (s.On == "losses") o["after"] = new JsonObject { ["metric"] = "losses_day", ["op"] = "max", ["value"] = Number(s.Value), ["window"] = "day" };
                if (s.On == "down") o["after"] = new JsonObject { ["metric"] = "day_pnl_pct", ["op"] = "min", ["value"] = -(Number(s.Value) ?? 0), ["window"] = "day" };
                o["same_day"] = s.On == "losses" && s.SameDay;
                o["action"] = Action(s.Does, s.Minutes);
                return (JsonNode?)o;
            }).ToArray());
        return rule;
    }

    private static string? Text(JsonNode? n) => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : null;
    private static double? Num(JsonNode? n) => n is JsonValue v && v.GetValueKind() == System.Text.Json.JsonValueKind.Number
        && double.TryParse(v.ToJsonString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var d) ? d : null;
    private static int? Int(JsonNode? n) => Num(n) is { } d ? (int)d : null;

    private static (string Does, string Minutes)? DoesOf(JsonNode? n)
    {
        if (n is JsonObject o && Num(o["pause_minutes"]) is { } pause) return ("pause_minutes", OrderDraft.Plain(pause));
        return Text(n) is { } s && s != "pause_minutes" && DoesWords.Any(d => d.Key == s) ? (s, "30") : null;
    }

    /// <summary>The form for a saved rule; null for one it could not show in full, so nothing is lost by saving.</summary>
    public static RuleDraft? FromRule(JsonObject rule)
    {
        var limit = rule["limit"] as JsonObject;
        var when = rule["when"] as JsonObject ?? new JsonObject();
        var k = Kinds.FirstOrDefault(x => x.Key == Text(limit?["metric"]));
        if (k is null || DoesOf(rule["action"]) is not { } does || Num(limit?["value"]) is not { } value) return null;
        var steps = new List<RuleStep>();
        foreach (var raw in rule["then"] as JsonArray ?? new JsonArray())
        {
            if (raw is not JsonObject s || DoesOf(s["action"]) is not { } what) return null;
            var after = s["after"] as JsonObject;
            var on = after is null ? "at_once" : Text(after["metric"]) switch { "losses_day" => "losses", "day_pnl_pct" => "down", _ => null };
            if (on is null) return null;
            steps.Add(new RuleStep(on, on == "at_once" ? "" : OrderDraft.Plain(Math.Abs(Num(after!["value"]) ?? 0)), what.Does, what.Minutes,
                s["same_day"] is JsonValue d && d.TryGetValue<bool>(out var same) && same));
        }
        var hours = when["hours"] as JsonObject;
        var zone = Text(hours?["zone"]);
        // Hours on a clock the form cannot name would be changed by saving it.
        if (hours is not null && zone is not (null or "london" or "new_york" or "fixed")) return null;
        return new RuleDraft(k.Key)
        {
            Value = k.Unit is not null ? OrderDraft.Plain(Math.Abs(value)) : "",
            Markets = string.Join(", ", (when["symbols"] as JsonArray ?? new()).Select(Text).Where(s => s is not null)),
            Days = (when["days"] as JsonArray ?? new()).Select(Int).Where(d => d is not null).Select(d => d!.Value).ToList(),
            From = hours is null ? "" : ClockOf(Int(hours["from_min"]) ?? 0), To = hours is null ? "" : ClockOf(Int(hours["to_min"]) ?? 0),
            Zone = hours is null ? "london" : zone ?? "fixed",
            Who = Text(when["who"]) is "own" or "auto" ? Text(when["who"])! : "all",
            Does = does.Does, Minutes = does.Minutes, Steps = steps, Base = (JsonObject)rule.DeepClone(),
        };
    }

    /// <summary>The same promise, whatever its number and age: adding it again would only show it twice.</summary>
    public static bool Same(JsonObject a, JsonObject b)
    {
        static string? PlainRule(JsonObject r) => FromRule(r) is { } d ? (d with { Base = null }).ToRule().ToJsonString() : null;
        var x = PlainRule(a);
        return x is not null && x == PlainRule(b);
    }

    // ---- in words, while it is written -------------------------------------------

    private static string Doing(string does, string minutes) => does switch
    {
        "refuse" => "the order is refused",
        "stop_for_day" => "no more trading today",
        "close_trades" => "trades are closed",
        _ => $"pause for {(minutes.Length > 0 ? minutes : "…")} minutes",
    };

    private static string StepWords(RuleStep s)
    {
        var value = s.Value.Length > 0 ? s.Value : "…";
        var on = s.On switch
        {
            "at_once" => "Straight after",
            "down" => $"The day is down by {value}%",
            _ => $"{value} more {(s.Value == "1" ? "loss" : "losses")}{(s.SameDay ? " today" : "")}",
        };
        return $"{on}: {Doing(s.Does, s.Minutes)}";
    }

    /// <summary>One line for the rule and one for each later step. The engine's own words replace these once it is saved.</summary>
    public IReadOnlyList<string> Words()
    {
        var k = KindOf(Kind);
        var extra = new List<string>();
        if (From.Length > 0 && To.Length > 0) extra.Add($"{From} to {To} {(Zone == "london" ? "London" : Zone == "new_york" ? "New York" : "UTC")}");
        if (Days.Count > 0) extra.Add(string.Join(", ", Days.Order().Select(d => DayNames[d - 1])));
        var value = Value.Trim().Length > 0 ? Value.Trim() : "…";
        var main = Kind == "with_trend" ? $"Only trade with the {(value == "24" ? "daily" : $"{value}-hour")} trend"
            : Kind == "outside_hours" ? "Only trade on set days and hours"
            : k.Unit is not null ? $"{k.Label}: {value}{(k.Unit.StartsWith('%') ? "" : " ")}{k.Unit}" : k.Label;
        var line = main + (extra.Count > 0 ? $" ({string.Join("; ", extra)})" : "")
            + (MarketsOf(Markets) is { Count: > 0 } m ? $" on {string.Join(", ", m)}" : "")
            + (Who == "own" ? ", your own trades only" : Who == "auto" ? ", automatic trades only" : "") + $": {Doing(Does, Minutes)}";
        return Steps.Select(StepWords).Prepend(line).ToList();
    }

    // ---- ready-made ones --------------------------------------------------------------

    private static readonly int[] Weekdays = { 1, 2, 3, 4, 5 };

    public static readonly IReadOnlyList<(string Name, string About, IReadOnlyList<RuleDraft> Rules)> Packs = new (string, string, IReadOnlyList<RuleDraft>)[]
    {
        ("Red-folder news shield", "No entries for 30 minutes either side of high-impact news.", new[] { New("minutes_to_news") with { Value = "30" } }),
        ("All-news shield", "No entries for 15 minutes either side of any scheduled news.", new[] { New("minutes_to_all_news") with { Value = "15" } }),
        ("Skip session-open noise", "Wait 15 minutes after each session opens, and trade only in London and New York hours.",
            new[] { New("session_open_wait") with { Value = "15" }, New("outside_hours") with { Days = Weekdays, From = "08:00", To = "17:00" } }),
        ("3-step loss chain", "2 losses in a row pauses you for an hour. One more stops the day and closes what is open.",
            new[] { New("loss_streak") with { Value = "2", Does = "pause_minutes", Minutes = "60", Steps = new[] { new RuleStep("losses", "1", "stop_for_day", "30", true), new RuleStep("at_once", "", "close_trades") } } }),
        ("Daily drawdown ladder", "Down 2% pauses you for an hour. Down 3% stops the day.",
            new[] { New("day_pnl_pct") with { Value = "2", Does = "pause_minutes", Minutes = "60", Steps = new[] { new RuleStep("down", "3", "stop_for_day") } } }),
        ("Core capital protection", "Every trade carries a stop, stops never widen, never add to a loser, 1% at most on a trade.",
            new[] { New("has_stop"), New("stop_further"), New("add_to_loser"), New("risk_pct") with { Value = "1" } }),
        ("No overnight or weekend risk", "Trades are closed by 21:00 London, and before the weekend.",
            new[] { New("holding_overnight"), New("holding_weekend") with { From = "00:00", To = "20:30" } }),
    };
}
