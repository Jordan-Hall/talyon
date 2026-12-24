using System.Globalization;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

public enum SettingKind
{
    Amount,
    Toggle,
    Choice,
    /// <summary>On stores 0 (the amount shown next to it), off stores nothing.</summary>
    Optional,
}

/// <summary>One trade management setting: where it is in the stored settings and how it is shown.</summary>
public sealed record Setting(string Path, string Label, SettingKind Kind)
{
    public double Max { get; init; } = double.PositiveInfinity;
    public double Min { get; init; }
    /// <summary>The value is more than <see cref="Min"/>, not equal to it.</summary>
    public bool Above { get; init; }
    public bool Whole { get; init; }
    /// <summary>What an older file without the setting means; null refuses to save it empty.</summary>
    public double? Missing { get; init; }
    public bool MissingOn { get; init; }
    public IReadOnlyList<(string Value, string Label)> Choices { get; init; } = Array.Empty<(string, string)>();
    /// <summary>Other fields come and go with it.</summary>
    public bool Reshapes { get; init; }
}

public sealed record SettingSection(string Title, string Words, IReadOnlyList<Setting> Settings);

/// <summary>
/// The trade management settings of an account as the hub stores them (the same
/// ones as web/src/trading/risk-controls.tsx). Only what is edited here is put
/// over the newest copy, so nothing another device saved is lost.
/// </summary>
public sealed class SavedSettings
{
    public const string LayerMode = "default_rules.layering.mode";

    private static readonly (string, string)[] Units = { ("pips", "Pips"), ("cash", "Account currency") };
    private readonly List<(string Path, JsonNode? Value)> _edits = new();

    public SavedSettings(JsonObject stored) => Stored = stored;

    public JsonObject Stored { get; private set; }
    public bool Edited => _edits.Count > 0;

    /// <summary>The stored settings with the edits over them.</summary>
    public JsonObject Now => Over(Stored);

    public JsonObject Over(JsonObject stored)
    {
        var made = (JsonObject)stored.DeepClone();
        foreach (var (path, value) in _edits) Put(made, path, value?.DeepClone());
        // An older file without a way of layering is evenly spaced pullbacks; the engine needs it named.
        if (_edits.Any(e => e.Path.StartsWith(LayerMode + ".", StringComparison.Ordinal)) && Value(made, LayerMode) is JsonObject mode && mode["mode"] is null) mode["mode"] = "pips";
        return made;
    }

    public void Edit(string path, JsonNode? value)
    {
        // A later edit of a whole part replaces the edits inside it.
        _edits.RemoveAll(e => e.Path == path || e.Path.StartsWith(path + ".", StringComparison.Ordinal));
        _edits.Add((path, value));
    }

    /// <summary>The newest copy was saved with the edits: nothing is left to save.</summary>
    public void Saved(JsonObject stored)
    {
        Stored = stored;
        _edits.Clear();
    }

    public static JsonNode? Value(JsonObject settings, string path)
    {
        JsonNode? at = settings;
        foreach (var key in path.Split('.')) at = (at as JsonObject)?[key];
        return at;
    }

    public static double? Number(JsonObject settings, Setting s)
    {
        if (Value(settings, s.Path) is JsonValue v && v.GetValueKind() == System.Text.Json.JsonValueKind.Number
            && double.TryParse(v.ToJsonString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var d) && double.IsFinite(d)) return d;
        return s.Missing;
    }

    public static bool On(JsonObject settings, Setting s) => s.Kind == SettingKind.Optional
        ? Value(settings, s.Path) is JsonValue v && v.GetValueKind() == System.Text.Json.JsonValueKind.Number
        : Value(settings, s.Path) is JsonValue b && b.TryGetValue<bool>(out var on) ? on : s.MissingOn;

    public static string Choice(JsonObject settings, Setting s)
    {
        var path = s.Path == LayerMode ? LayerMode + ".mode" : s.Path;
        var value = Value(settings, path) is JsonValue v && v.TryGetValue<string>(out var t) ? t : "";
        return s.Choices.Any(c => c.Value == value) ? value : s.Choices[0].Value;
    }

    /// <summary>Choosing another way of layering starts it from that way's defaults.</summary>
    public static JsonNode ChoiceValue(Setting s, string chosen) => s.Path != LayerMode ? JsonValue.Create(chosen)! : chosen switch
    {
        "with_trade" => new JsonObject { ["mode"] = "with_trade", ["step_r"] = 1, ["max_adds"] = 2, ["require_protected"] = true },
        "levels" => new JsonObject { ["mode"] = "levels", ["min_gap_pips"] = 10 },
        _ => new JsonObject { ["mode"] = "pips", ["spacing_pips"] = 20 },
    };

    public static List<SettingSection> Sections(JsonObject settings)
    {
        static Setting Amount(string path, string label, double max = double.PositiveInfinity) => new(path, label, SettingKind.Amount) { Max = max };
        static Setting Toggle(string path, string label) => new(path, label, SettingKind.Toggle);
        static Setting Unit(string path, string label) => new(path, label + ": measured in", SettingKind.Choice) { Choices = Units };

        var way = new Setting(LayerMode, "How it adds", SettingKind.Choice)
        {
            Reshapes = true,
            Choices = new[] { ("pips", "On pullbacks, evenly spaced"), ("levels", "On pullbacks, at support and resistance"), ("with_trade", "With the trade, while it is winning") },
        };
        var layering = new List<Setting> { Toggle("default_rules.layering.enabled", "Layering on"), way };
        var kind = Choice(settings, way);
        if (kind == "with_trade")
        {
            var keep = new Setting(LayerMode + ".lock_r", "Lock profit on every add", SettingKind.Optional) { Reshapes = true };
            layering.Add(new Setting(LayerMode + ".step_r", "Add every (R)", SettingKind.Amount) { Max = 20, Above = true, Missing = 1 });
            layering.Add(new Setting(LayerMode + ".max_adds", "Most adds", SettingKind.Amount) { Min = 1, Max = 10, Whole = true, Missing = 2 });
            layering.Add(keep);
            layering.Add(On(settings, keep)
                ? new Setting(LayerMode + ".lock_r", "Keep at least (R, 0 = break-even)", SettingKind.Amount) { Max = 10 }
                : new Setting(LayerMode + ".require_protected", "Only after break-even", SettingKind.Toggle) { MissingOn = true });
        }
        else
        {
            layering.Add(kind == "levels"
                ? new Setting(LayerMode + ".min_gap_pips", "Least gap between layers (pips)", SettingKind.Amount) { Missing = 10 }
                : new Setting(LayerMode + ".spacing_pips", "Spacing (pips)", SettingKind.Amount) { Missing = 20 });
            layering.Add(new Setting("default_rules.layering.count", "Most layers", SettingKind.Amount) { Whole = true });
        }

        return new List<SettingSection>
        {
            new("Account limits", "How much this account may risk at once, and when signals stop for the day. 0 means off.", new[]
            {
                Amount("account_risk_cap_pct", "Risk cap %", 100),
                Amount("signal_daily_loss_pct", "Daily loss stop %", 100),
                new Setting("currency_exposure_cap_pct", "Risk on one currency %", SettingKind.Amount) { Max = 100, Missing = 0 },
                new Setting("account_max_leverage", "Largest total position (times equity)", SettingKind.Amount) { Max = 500, Missing = 0 },
                Toggle("allow_hedging", "Allow a buy and a sell of one market at once (hedging)"),
            }),
            new("Strategy checks", "Compares each automatic strategy’s live trades with its backtest. When live results fall well below it, the strategy switches to Alert and says why.", new[]
            {
                Toggle("drift_monitor.enabled", "Pause strategies that drift from their backtest"),
            }),
            new("Auto breakeven", "Moves the stop to entry, plus the lock, once a trade is this far ahead. Applies to every market without its own rule.", new[]
            {
                Toggle("default_rules.breakeven.enabled", "Auto breakeven on"),
                Unit("default_rules.breakeven.trigger.unit", "Move stop to entry after"),
                Amount("default_rules.breakeven.trigger.value", "Move stop to entry after"),
                Amount("default_rules.breakeven.lock_pips", "Lock in (pips beyond entry)"),
            }),
            new("Trailing stop", "Once started, the stop follows price at this distance, in steps. It only ever tightens.", new[]
            {
                Toggle("default_rules.trailing.enabled", "Trailing stop on"),
                Unit("default_rules.trailing.activate_after.unit", "Start trailing after"),
                Amount("default_rules.trailing.activate_after.value", "Start trailing after"),
                Amount("default_rules.trailing.distance_pips", "Distance behind price (pips)"),
                Amount("default_rules.trailing.step_pips", "Step (pips)"),
            }),
            new("Layering", "Adds more trades to a position, one of two ways. Adding on pullbacks averages into a trade that is going against you. Applies to every market without its own rule.", layering),
            new("Close all when in profit", "Closes every open trade once together they are up this much, after swap and commission. 0 means not used; with both set, whichever comes first.", new[]
            {
                Toggle("close_in_profit.enabled", "Close all once in profit"),
                new Setting("close_in_profit.target_cash", "Target (account currency)", SettingKind.Amount) { Missing = 0 },
                new Setting("close_in_profit.target_pct", "Target (% of equity)", SettingKind.Amount) { Max = 100, Missing = 0 },
            }),
            new("Daily target", "Bank the day once it is up this much. It counts open profit, and once reached it holds for the rest of the broker day.", new[]
            {
                Toggle("daily_target.enabled", "Daily target on"),
                Amount("daily_target.target_pct", "Daily target %", 100),
                new Setting("daily_target.mode", "Once the target is reached", SettingKind.Choice) { Choices = new[] { ("stop", "Stop for today"), ("reduce", "Trade smaller"), ("continue", "Carry on") } },
                Amount("daily_target.reduced_risk_pct", "Risk per automatic trade after the target %", 100),
                Amount("daily_target.trail_pct", "Trail behind price (% of price)", 50),
                Amount("daily_target.step_pct", "Step (% of price)", 50),
                Toggle("daily_target.lock_target", "Lock in the target"),
            }),
        };
    }

    /// <summary>What to correct before saving, or null. A setting an older file does not have is left alone unless edited.</summary>
    public string? Problem(JsonObject settings)
    {
        foreach (var section in Sections(settings))
            foreach (var s in section.Settings.Where(s => s.Kind == SettingKind.Amount))
            {
                var label = $"{section.Title}, {s.Label}";
                if (Number(settings, s) is not { } n)
                {
                    if (_edits.Any(e => e.Path == s.Path)) return $"{label}: enter a number.";
                    continue;
                }
                if (n < s.Min || n > s.Max || s.Above && n <= s.Min)
                    return $"{label}: enter a number {(s.Above ? $"above {s.Min}" : $"from {s.Min}")}{(double.IsFinite(s.Max) ? $"{(s.Above ? ", at most" : " to")} {s.Max}" : s.Above ? "" : " up")}.";
                if (s.Whole && n != Math.Floor(n)) return $"{label}: enter a whole number.";
            }
        double At(string path) => Number(settings, new Setting(path, "", SettingKind.Amount)) ?? 0;
        bool IsOn(string path) => On(settings, new Setting(path, "", SettingKind.Toggle));
        if (IsOn("default_rules.trailing.enabled") && At("default_rules.trailing.distance_pips") <= 0) return "Trailing distance must be above zero when trailing is on.";
        if (IsOn("default_rules.layering.enabled"))
        {
            if (Value(settings, LayerMode + ".mode")?.ToString() == "pips" && At(LayerMode + ".spacing_pips") <= 0) return "Evenly spaced pullbacks need a spacing above 0 pips.";
            if (Value(settings, "default_rules.layering.count") is not null && At("default_rules.layering.count") < 1) return "Allow at least 1 layer when layering is on.";
        }
        if (IsOn("daily_target.enabled") && (At("daily_target.target_pct") <= 0 || At("daily_target.trail_pct") <= 0)) return "Daily target and its trailing distance must be above zero when the target is on.";
        return null;
    }

    private static void Put(JsonObject at, string path, JsonNode? value)
    {
        var keys = path.Split('.');
        foreach (var key in keys[..^1])
        {
            if (at[key] is not JsonObject inner) at[key] = inner = new JsonObject();
            at = inner;
        }
        at[keys[^1]] = value;
    }
}
