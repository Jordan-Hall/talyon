using System.Globalization;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

public sealed record ComputerTool(string Id, string Name, string State, IReadOnlyList<string> Models);

/// <summary>A computer of this member's own whose AI answers their other devices.</summary>
public sealed record OwnComputer(long Id, string Name, bool Online, IReadOnlyList<ComputerTool> Tools)
{
    /// <summary>All ready AI providers on it now (Claude Code, Codex, Gemini, Ollama, etc.).</summary>
    public IReadOnlyList<ComputerTool> ReadyTools => Online ? Tools.Where(t => t.State == "ready").ToList() : Array.Empty<ComputerTool>();

    /// <summary>The first tool that can answer on it now.</summary>
    public ComputerTool? Ready => ReadyTools.FirstOrDefault();

    /// <summary>What it can do now, or what to do about it.</summary>
    public string Words
    {
        get
        {
            if (!Online) return "Not connected. Turn it on and start the computer app.";
            var ready = ReadyTools;
            if (ready.Count > 0) return "Ready with " + string.Join(", ", ready.Select(t => string.IsNullOrWhiteSpace(t.Name) ? t.Id : t.Name)) + ".";
            if (Tools.FirstOrDefault(t => t.State == "signed_out") is { } signedOut)
                return $"Connected. Sign in to {(string.IsNullOrWhiteSpace(signedOut.Name) ? signedOut.Id : signedOut.Name)} on it.";
            return Tools.FirstOrDefault() switch
            {
                null or { State: "missing" } => "Connected. Install Claude Code, Codex, Gemini, or Ollama on it.",
                var t => $"Connected. It could not tell whether {t.Name} is signed in.",
            };
        }
    }
}

public sealed record ComputerThread(string Id, string Title, bool Running);

public sealed record ComputerEvent(long Seq, string Kind, string Text, string Name, string Id, JsonObject Args, bool Accepted);

public sealed record ComputerEvents(long Seq, IReadOnlyList<ComputerEvent> Events, string Live, long LiveLen, bool Running);

/// <summary>The hub calls for a member's own computers and the answers read from them.</summary>
public sealed class OwnComputers(Func<HttpMethod, string, string?, Task<string>> call)
{
    /// <summary>The one command that installs, pairs and starts the computer app, from the brand's own hub (web/src/pages/computers.tsx).</summary>
    public static (string Name, string Where, string Command)[] InstallCommands(string hub) => new[]
    {
        ("Windows", "PowerShell", $"$hub='{hub}'; irm \"$hub/pkg/computer/install.ps1\" | iex"),
        ("Linux", "a terminal", $"curl -fsSL {hub}/pkg/computer/install.sh | sh -s -- {hub}"),
    };

    public async Task<List<OwnComputer>> ListAsync() =>
        Read(await call(HttpMethod.Get, "/v1/me/computers", null).ConfigureAwait(false), o => Items(o, "computers").Select(c => new OwnComputer(
            (long)c["id"]!, (string)c["name"]!, (bool?)c["online"] ?? false,
            Items(c, "tools").Select(t => new ComputerTool((string)t["id"]!, Text(t, "name"), Text(t, "state"),
                (t["models"] as JsonArray ?? new()).Select(m => (string)m!).ToList())).ToList())).ToList());

    /// <summary>Which computer is showing this code, to check before saying yes.</summary>
    public async Task<string> LookAsync(string code) =>
        Read(await call(HttpMethod.Post, "/v1/me/computers/look", new JsonObject { ["code"] = code }.ToJsonString()).ConfigureAwait(false), o => (string)o["name"]!);

    public Task PairAsync(string code, string password) =>
        call(HttpMethod.Post, "/v1/me/computers/pair", new JsonObject { ["code"] = code, ["password"] = password }.ToJsonString());

    public Task RemoveAsync(long id) => call(HttpMethod.Delete, $"/v1/me/computers/{id}", null);

    public async Task<List<ComputerThread>> ThreadsAsync(long id) =>
        Read(await AskAsync(id, "threads", new()).ConfigureAwait(false),
            o => Items(o, "threads").Select(t => new ComputerThread((string)t["id"]!, Text(t, "title"), (bool?)t["running"] ?? false)).ToList());

    public async Task<string> NewThreadAsync(long id, string? model, string? provider = null, string? effort = null)
    {
        var args = new JsonObject();
        if (!string.IsNullOrWhiteSpace(provider)) args["provider"] = provider;
        if (!string.IsNullOrWhiteSpace(model)) args["model"] = model;
        if (!string.IsNullOrWhiteSpace(effort)) args["effort"] = effort;
        return Read(await AskAsync(id, "new", args).ConfigureAwait(false), o => (string)o["id"]!);
    }

    public Task SendAsync(long id, string thread, string text, JsonObject context) =>
        AskAsync(id, "send", new() { ["thread"] = thread, ["text"] = text, ["context"] = context });

    /// <summary>Waits up to <paramref name="wait"/> seconds for something new.</summary>
    public async Task<ComputerEvents> EventsAsync(long id, string thread, long after, long liveLen, bool running, int wait) =>
        Read(await AskAsync(id, "events", new()
        {
            ["thread"] = thread, ["after_seq"] = after, ["live_len"] = liveLen, ["running"] = running, ["wait"] = wait,
        }).ConfigureAwait(false), o => new ComputerEvents((long)o["seq"]!,
            Items(o, "events").Select(e => new ComputerEvent((long)e["seq"]!, Text(e, "kind"), Text(e, "text"), Text(e, "name"), Text(e, "id"),
                (e["args"] as JsonObject)?.DeepClone() as JsonObject ?? new(), e["accepted"] is JsonValue v && v.TryGetValue<bool>(out var yes) && yes)).ToList(),
            Text(o, "live"), (long?)o["live_len"] ?? 0, (bool?)o["running"] ?? false));

    public Task StopAsync(long id, string thread) => AskAsync(id, "stop", new() { ["thread"] = thread });

    public Task DeleteAsync(long id, string thread) => AskAsync(id, "delete", new() { ["thread"] = thread });

    /// <summary>Claims a suggestion: only the first device to answer it may carry it out.</summary>
    public Task DecideAsync(long id, string thread, string proposal, bool accepted) =>
        AskAsync(id, "decide", new() { ["thread"] = thread, ["proposal"] = proposal, ["accepted"] = accepted });

    private Task<string> AskAsync(long id, string op, JsonObject args) =>
        call(HttpMethod.Post, $"/v1/me/computers/{id}/ask", new JsonObject { ["op"] = op, ["args"] = args }.ToJsonString());

    private static IEnumerable<JsonObject> Items(JsonObject o, string key) => (o[key] as JsonArray ?? new()).OfType<JsonObject>();

    private static string Text(JsonObject o, string key) => o[key] is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";

    private static T Read<T>(string json, Func<JsonObject, T> read)
    {
        try
        {
            if (JsonNode.Parse(json) is JsonObject o) return read(o);
        }
        catch (Exception)
        {
            // Said below.
        }
        throw new HubError(0, "the server's answer could not be read");
    }
}

/// <summary>Something the AI suggested, checked here again: the words come from these fields, never from the AI's own.</summary>
public abstract record Suggestion
{
    public sealed record Study(string Key, string Name) : Suggestion;
    public sealed record Chart(string Symbol, string Timeframe) : Suggestion;
    public sealed record Draw(string Symbol, Drawing Drawing, string Label) : Suggestion;
    public sealed record Alert(string Symbol, double Price) : Suggestion;
    public sealed record Order(string Symbol, bool Buy, double Entry, double Stop, double Target) : Suggestion;
}

public static class Suggestions
{
    /// <summary>The indicators this app draws.</summary>
    public static IEnumerable<(string Key, string Name, Func<ChartView, bool> On, Func<ChartView, ChartView> Add)> Studies =>
        Own.Concat(EngineStudies.Catalogue.Where(s => s.Listed).Select(s =>
            (s.Key, s.Name, (Func<ChartView, bool>)(v => v.Has(s.Key)), (Func<ChartView, ChartView>)(v => v.With(s.Key, true)))));

    private static readonly (string Key, string Name, Func<ChartView, bool> On, Func<ChartView, ChartView> Add)[] Own =
    {
        ("ema20", "EMA 20", v => v.Ema20, v => v with { Ema20 = true }),
        ("ema50", "EMA 50", v => v.Ema50, v => v with { Ema50 = true }),
        ("ema200", "EMA 200", v => v.Ema200, v => v with { Ema200 = true }),
        ("bollinger", "Bollinger bands", v => v.Bollinger, v => v with { Bollinger = true }),
        ("rsi", "RSI 14", v => v.Rsi, v => v with { Rsi = true }),
    };

    /// <summary>Null when it cannot be done here.</summary>
    public static Suggestion? Read(string name, JsonObject args, IReadOnlyList<string> symbols, long now)
    {
        string Word(string k) => args[k] is JsonValue v && v.TryGetValue<string>(out var s) ? s.Trim() : "";
        double? Number(string k) =>
            args[k] is JsonValue v && v.GetValueKind() == System.Text.Json.JsonValueKind.Number
            && double.TryParse(v.ToJsonString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var d) && double.IsFinite(d) && d > 0 ? d : null;
        long? Time(string k) => Number(k) is { } t && t == Math.Floor(t) && t < 4_102_444_800 ? (long)t : null;

        if (name == "propose_study")
        {
            var said = Word("study");
            var study = Studies.FirstOrDefault(s => s.Key.Equals(said, StringComparison.OrdinalIgnoreCase) || s.Name.Equals(said, StringComparison.OrdinalIgnoreCase));
            return study.Key is null ? null : new Suggestion.Study(study.Key, study.Name);
        }

        var wanted = Word("symbol");
        if (wanted.Length == 0) return null;
        var near = symbols.Where(s => ChartSync.Market(s) == ChartSync.Market(wanted)).ToList();
        var symbol = symbols.FirstOrDefault(s => s.Equals(wanted, StringComparison.OrdinalIgnoreCase)) ?? (near.Count == 1 ? near[0] : null);
        if (symbol is null) return null;

        var label = new string(Word("label").Where(c => !char.IsControl(c)).Take(60).ToArray());
        switch (name)
        {
            case "propose_chart":
                return Timeframes.All.Contains(Word("timeframe")) ? new Suggestion.Chart(symbol, Word("timeframe")) : null;
            case "propose_alert":
                return Number("price") is { } at ? new Suggestion.Alert(symbol, at) : null;
            case "propose_drawing":
            {
                if (Number("price") is not { } price) return null;
                if (Word("kind") == "level") return new Suggestion.Draw(symbol, new Drawing(DrawingKind.Horizontal, now, price, now, price), label);
                if (Number("price2") is not { } price2) return null;
                var (from, to) = (Time("time"), Time("time2"));
                return Word("kind") switch
                {
                    "zone" => new Suggestion.Draw(symbol, new Drawing(DrawingKind.Rectangle, from ?? now - 86_400, price, to ?? now, price2), label),
                    "trend" when from is { } f && to is { } t && f != t => new Suggestion.Draw(symbol, new Drawing(DrawingKind.Trend, f, price, t, price2), label),
                    _ => null,
                };
            }
            case "propose_order":
            {
                if (Word("side") is not ("buy" or "sell") || Number("entry") is not { } entry || Number("stop") is not { } stop || Number("target") is not { } target) return null;
                var buy = Word("side") == "buy";
                return (buy ? stop < entry && entry < target : target < entry && entry < stop) ? new Suggestion.Order(symbol, buy, entry, stop, target) : null;
            }
            default:
                return null;
        }
    }

    public static string Words(Suggestion s, Func<string, double, string> price) => s switch
    {
        Suggestion.Study x => $"Add {x.Name} to the chart",
        Suggestion.Chart x => $"Show {x.Symbol} on {x.Timeframe}",
        Suggestion.Draw { Drawing: { Kind: DrawingKind.Horizontal } d } x => $"Draw a level on {x.Symbol} at {price(x.Symbol, d.Price1)}{Named(x.Label)}",
        Suggestion.Draw { Drawing: var d } x => $"Draw a {(d.Kind == DrawingKind.Rectangle ? "zone" : "trend line")} on {x.Symbol} from {price(x.Symbol, d.Price1)} to {price(x.Symbol, d.Price2)}{Named(x.Label)}",
        Suggestion.Alert x => $"Alert when {x.Symbol} reaches {price(x.Symbol, x.Price)}",
        Suggestion.Order x => $"{(x.Buy ? "Buy" : "Sell")} {x.Symbol} at {price(x.Symbol, x.Entry)}, stop {price(x.Symbol, x.Stop)}, target {price(x.Symbol, x.Target)}",
        _ => "",
    };

    /// <summary>The button says what happens. An order's prices are only ever drawn.</summary>
    public static string Action(Suggestion s) => s switch
    {
        Suggestion.Study => "Add it",
        Suggestion.Chart => "Show it",
        Suggestion.Draw => "Draw it",
        Suggestion.Alert => "Add the alert",
        _ => "Draw these three levels",
    };

    /// <summary>The levels an accepted order suggestion draws: entry, stop and target.</summary>
    public static List<Drawing> Levels(Suggestion.Order o, long now) =>
        new[] { o.Entry, o.Stop, o.Target }.Select(p => new Drawing(DrawingKind.Horizontal, now, p, now, p)).ToList();

    /// <summary>What the computer's AI is shown: this chart and nothing else.</summary>
    public static JsonObject Context(string symbol, string timeframe, bool replay, IReadOnlyList<Bar> bars, ChartView view)
    {
        var available = new JsonObject();
        var showing = new JsonArray();
        foreach (var s in Studies)
        {
            available[s.Key] = s.Name;
            if (s.On(view)) showing.Add((JsonNode)s.Key);
        }
        var candles = new JsonArray();
        foreach (var b in bars.Skip(Math.Max(0, bars.Count - 200))) candles.Add(new JsonArray(b.Time, b.Open, b.High, b.Low, b.Close));
        var context = new JsonObject
        {
            ["symbol"] = symbol,
            ["timeframe"] = timeframe,
            ["candles_are"] = "time (unix seconds), open, high, low, close; oldest first, and the last one may still be forming",
            ["candles"] = candles,
            ["indicators_available"] = available,
            ["indicators_showing"] = showing,
        };
        if (replay) context["note"] = "The trader is replaying past candles; these are not current prices.";
        return context;
    }

    private static string Named(string label) => label.Length == 0 ? "" : $": {label}";
}
