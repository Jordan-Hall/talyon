using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>A saved view as a menu lists it.</summary>
public sealed record SavedView(string Id, string Name, string Symbol, string Timeframe, int Windows);

/// <summary>
/// Saved views in the keys every app shares (web/src/chart/workspace.ts), plus
/// the chart windows that go with one. Those sit outside the view, because the
/// phones and the website write views back with only the fields they know and
/// keep everything beside them.
/// </summary>
public static class SavedViews
{
    public const int Max = 40;
    private const string WindowsKey = "desktop_windows";

    public static List<SavedView> List(JsonObject saved) => Entries(saved)
        .Select(o => new SavedView(Text(o, "id"), Text(o, "name"), Text(o, "symbol"), Frame(o), Windows(saved, Text(o, "id")).Count))
        .ToList();

    public static string? Active(JsonObject saved) => Text(saved, "activeViewId") is { Length: > 0 } id ? id : null;

    /// <summary>
    /// Saves the chart under a name: over the view with <paramref name="id"/>, or as a new one.
    /// Null when there are already as many as there can be, or that view is gone.
    /// </summary>
    public static string? Save(JsonObject saved, string? id, string name, string symbol, string timeframe, ChartView view, IReadOnlyList<ChartWindowState>? windows, long nowMs)
    {
        name = name.Trim();
        if (name.Length == 0) return null;
        if (saved["views"] is not JsonArray list) saved["views"] = list = new JsonArray();
        JsonObject o;
        if (id is null)
        {
            if (list.Count >= Max) return null;
            id = "v-" + Guid.NewGuid().ToString("N")[..12];
            o = new JsonObject { ["id"] = id, ["volumeDock"] = "right" };
            list.Insert(0, o);
        }
        else if (Find(saved, id) is { } found) o = found;
        else return null;

        var market = ChartSync.Market(symbol);
        o["name"] = name.Length > 60 ? name[..60] : name;
        o["symbol"] = market;
        o["timeframe"] = timeframe;
        o["style"] = view.Style switch { CandleStyle.Hollow => "hollow", CandleStyle.HeikinAshi => "heikin_ashi", CandleStyle.Line => "line", _ => "candles" };
        o["scaleMode"] = view.Log ? "log" : "linear";
        if (o["overlays"] is not JsonObject overlays)
            o["overlays"] = overlays = new JsonObject { ["sma20"] = false, ["vwap"] = false, ["supertrend"] = false, ["levels"] = true };
        overlays["ema20"] = view.Ema20;
        overlays["ema50"] = view.Ema50;
        overlays["ema200"] = view.Ema200;
        overlays["bollinger"] = view.Bollinger;
        overlays["sma20"] = view.Sma20;
        overlays["vwap"] = view.Vwap;
        overlays["levels"] = view.Levels;
        overlays["supertrend"] = view.Has("supertrend");
        o["volumeDock"] = view.Volume;
        if (view.Rsi) o["oscPane"] = "rsi";
        else if (view.Has("atr")) o["oscPane"] = "atr";
        else o["oscPane"] = view.Macd ? "macd" : "none";
        // A view has one pane of this kind: ATR beside RSI goes with the studies.
        o["studies"] = new JsonArray(view.StudyKeys.Where(k => k != "supertrend" && (k != "atr" || view.Rsi)).Select(k => (JsonNode?)JsonValue.Create(k)).ToArray());
        if (saved["pine_scripts"] is JsonArray activePine) o["pineScripts"] = activePine.DeepClone();
        o["drawings"] = (saved["drawings"] as JsonObject)?[market]?.DeepClone() as JsonArray ?? new JsonArray();
        o["updatedMs"] = nowMs;
        saved["activeViewId"] = id;
        KeepWindows(saved, id, windows);
        return id;
    }

    public static void Delete(JsonObject saved, string id)
    {
        if (Find(saved, id) is not { } o) return;
        ((JsonArray)saved["views"]!).Remove(o);
        if (Active(saved) == id) saved["activeViewId"] = null;
        (saved[WindowsKey] as JsonObject)?.Remove(id);
    }

    /// <summary>Marks a view as the one in use and gives its chart, or null when it is gone.</summary>
    /// <param name="now">The chart as it is: what a view does not say (where things are, what they are set to) stays.</param>
    public static ChartWindowState? Open(JsonObject saved, string id, ChartView? now = null)
    {
        if (Find(saved, id) is not { } o) return null;
        saved["activeViewId"] = id;
        if (o["pineScripts"] is JsonArray viewPine) ScriptShelf.Open(saved, viewPine);
        var on = o["overlays"] as JsonObject;
        var view = ((now ?? new ChartView()) with
        {
            Sma20 = Bool(on, "sma20"),
            Vwap = Bool(on, "vwap"),
            Levels = Bool(on, "levels", true),
            Volume = Text(o, "volumeDock") is { } dock && ChartView.VolumePlaces.Contains(dock) ? dock : "right",
            Macd = Text(o, "oscPane") == "macd",
            Compare = "",
            Style = Text(o, "style") switch { "hollow" => CandleStyle.Hollow, "heikin_ashi" => CandleStyle.HeikinAshi, "line" or "area" => CandleStyle.Line, _ => CandleStyle.Candles },
            Log = Text(o, "scaleMode") == "log",
            Ema20 = Bool(on, "ema20", true),
            Ema50 = Bool(on, "ema50"),
            Ema200 = Bool(on, "ema200"),
            Bollinger = Bool(on, "bollinger"),
            Rsi = Text(o, "oscPane") == "rsi",
        }).WithStudies(ChartSync.Texts(o["studies"] as JsonArray ?? new JsonArray())
            .Concat(Bool(on, "supertrend") ? new[] { "supertrend" } : Array.Empty<string>())
            .Concat(Text(o, "oscPane") == "atr" ? new[] { "atr" } : Array.Empty<string>()));
        var symbol = Text(o, "symbol") is { Length: > 0 and <= 24 } s ? s.ToUpperInvariant() : DesktopState.DefaultSymbol;
        return new ChartWindowState(symbol, Frame(o), null, false) { View = view };
    }

    /// <summary>
    /// The view's own drawings put back on the market, beside what is drawn there now.
    /// A drawing moved since stays where it was moved to.
    /// </summary>
    public static void RestoreDrawings(JsonObject saved, string id)
    {
        if (Find(saved, id) is not { } o || o["drawings"] is not JsonArray kept || kept.Count == 0) return;
        if (saved["drawings"] is not JsonObject all) saved["drawings"] = all = new JsonObject();
        var market = ChartSync.Market(Text(o, "symbol"));
        if (all[market] is not JsonArray now) all[market] = now = new JsonArray();
        var ids = now.OfType<JsonObject>().Select(d => Text(d, "id")).ToHashSet();
        foreach (var d in kept.OfType<JsonObject>().Where(d => ids.Add(Text(d, "id"))).ToList()) now.Add(d.DeepClone());
    }

    /// <summary>The chart windows saved with a view.</summary>
    public static List<ChartWindowState> Windows(JsonObject saved, string id)
    {
        if ((saved[WindowsKey] as JsonObject)?[id] is not JsonArray list) return new();
        return DesktopState.FromJson(new JsonObject { ["chartWindows"] = list.DeepClone() }.ToJsonString()).ChartWindows;
    }

    /// <summary>Views made on this PC before signing in, added to the member's own. Returns how many are there now.</summary>
    public static int Adopt(JsonObject saved, JsonObject local)
    {
        if (saved["views"] is not JsonArray list) saved["views"] = list = new JsonArray();
        var added = 0;
        foreach (var o in Entries(local).ToList())
        {
            var id = Text(o, "id");
            if (Find(saved, id) is null)
            {
                if (list.Count >= Max) break;
                list.Add(o.DeepClone());
                if ((local[WindowsKey] as JsonObject)?[id] is JsonArray windows) WindowSets(saved)[id] = windows.DeepClone();
            }
            added++;
        }
        return added;
    }

    private static void KeepWindows(JsonObject saved, string id, IReadOnlyList<ChartWindowState>? windows)
    {
        if (windows is null) return; // not asked: the set it had stays
        var state = new DesktopState();
        state.ChartWindows.AddRange(windows);
        var list = JsonNode.Parse(state.ToJson())!["chartWindows"]!.DeepClone();
        var sets = WindowSets(saved);
        // Views deleted on a phone leave theirs behind.
        foreach (var gone in sets.Select(s => s.Key).Where(k => Find(saved, k) is null).ToList()) sets.Remove(gone);
        if (windows.Count > 0) sets[id] = list;
        else sets.Remove(id);
    }

    private static JsonObject WindowSets(JsonObject saved)
    {
        if (saved[WindowsKey] is not JsonObject sets) saved[WindowsKey] = sets = new JsonObject();
        return sets;
    }

    private static IEnumerable<JsonObject> Entries(JsonObject saved) =>
        (saved["views"] as JsonArray ?? new JsonArray()).OfType<JsonObject>().Where(o => Text(o, "id").Length > 0 && Text(o, "name").Length > 0);

    private static JsonObject? Find(JsonObject saved, string id) => Entries(saved).FirstOrDefault(o => Text(o, "id") == id);

    private static string Frame(JsonObject o) => Timeframes.IsKnown(Text(o, "timeframe")) ? Text(o, "timeframe").Trim().ToUpperInvariant() : Timeframes.Default;

    private static string Text(JsonObject o, string key) => o[key] is JsonValue v && v.TryGetValue<string>(out var s) ? s : "";

    private static bool Bool(JsonObject? o, string key, bool otherwise = false) => o?[key] is JsonValue v && v.TryGetValue<bool>(out var b) ? b : otherwise;
}
