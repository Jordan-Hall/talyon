using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Native;

namespace Kedge.Desktop.Windows.Services;

/// <summary>A marketplace script the member installed. The hub runs it, so its code is never sent here.</summary>
internal sealed record InstalledScript(string Id, string Title, JsonObject Inputs);

/// <summary>
/// The scripts every chart draws: the member's own, kept with the chart settings
/// all their apps share and run in this process, and the installed ones, run by
/// the hub. Changed on the window thread.
/// </summary>
internal sealed class ScriptBook
{
    private readonly AccountService _account;
    private long _for;

    public ScriptBook(AccountService account)
    {
        _account = account;
        account.Auth.StateChanged += OnSignIn;
        OnSignIn();
    }

    /// <summary>What is on the charts changed. May be raised on any thread.</summary>
    public event Action? Changed;

    public IReadOnlyList<ChartScript> Own => ScriptShelf.Read(DesktopSession.State.Scripts);
    public IReadOnlyList<ChartScript> Shelf => ScriptShelf.Read(DesktopSession.State.ScriptsOff);
    public IReadOnlyList<InstalledScript> Installed { get; private set; } = Array.Empty<InstalledScript>();
    public ChartScript? Find(string id) => Own.Concat(Shelf).FirstOrDefault(s => s.Id == id);

    private void OnSignIn()
    {
        var id = _account.Auth.State is HubAuthState.SignedIn s ? s.UserId : 0;
        if (id == _for) return;
        _for = id;
        Installed = Array.Empty<InstalledScript>();
        Changed?.Invoke();
        if (id > 0) _ = Task.Run(async () =>
        {
            try { await RefreshAsync().ConfigureAwait(false); }
            catch (Exception e) when (e is HubError or InvalidOperationException or HttpRequestException) { /* Asked again when a script page or list opens. */ }
        });
    }

    public async Task RefreshAsync()
    {
        var member = _for;
        if (member == 0) return;
        var on = J.List(await _account.Hub.AskAsync(HttpMethod.Get, "/v1/scripts?scope=installed&q=").ConfigureAwait(false), "scripts");
        var list = new List<InstalledScript>();
        foreach (var s in on.Take(ScriptShelf.Most))
        {
            var inputs = new JsonObject();
            try { inputs = (JsonObject?)J.O(await _account.Hub.AskAsync(HttpMethod.Get, $"/v1/scripts/{J.L(s, "id")}").ConfigureAwait(false), "install")?.DeepClone() ?? inputs; }
            catch (HubError) { /* Drawn at its usual settings. */ }
            list.Add(new InstalledScript(ScriptShelf.IdOf(J.L(s, "id")), J.S(s, "name"), inputs));
        }
        if (member != _for) return;
        Installed = list;
        Changed?.Invoke();
    }

    /// <summary>Puts one of the member's own on the chart, or its new version in place of the old.</summary>
    public void Save(ChartScript script)
    {
        var own = Own.ToList();
        var at = own.FindIndex(s => s.Id == script.Id);
        if (at < 0 && own.Count >= ScriptShelf.Most) throw new InvalidOperationException($"{ScriptShelf.Most} scripts are on the chart already. Remove one first.");
        if (at >= 0) own[at] = script;
        else own.Add(script);
        Keep(own, Shelf.Where(s => s.Id != script.Id));
    }

    /// <summary>Keeps a script without putting it on the chart.</summary>
    public void SaveOff(ChartScript script)
    {
        if (Own.Any(s => s.Id == script.Id)) { Save(script); return; }
        Keep(Own, Shelf.Where(s => s.Id != script.Id).Prepend(script));
    }

    public void Show(string id, bool on) => Keep(Own.Select(s => s.Id == id ? s with { Enabled = on } : s), Shelf);

    public void SetInputs(string id, JsonObject inputs) => Keep(Own.Select(s => s.Id == id ? s with { Inputs = inputs } : s), Shelf.Select(s => s.Id == id ? s with { Inputs = inputs } : s));

    /// <summary>Off the chart. It stays with the member's scripts.</summary>
    public void TakeOff(string id) => Keep(Own.Where(s => s.Id != id), Own.Where(s => s.Id == id).Concat(Shelf.Where(s => s.Id != id)));

    public void Delete(string id) => Keep(Own.Where(s => s.Id != id), Shelf.Where(s => s.Id != id));

    /// <summary>What another of the member's apps saved.</summary>
    public void Take(JsonArray on, JsonArray off)
    {
        (DesktopSession.State.Scripts, DesktopSession.State.ScriptsOff) = (on, off);
        Changed?.Invoke();
    }

    private void Keep(IEnumerable<ChartScript> on, IEnumerable<ChartScript> off)
    {
        var (a, b) = (ScriptShelf.Write(on), ScriptShelf.Write(off));
        (DesktopSession.State.Scripts, DesktopSession.State.ScriptsOff) = (a, b);
        DesktopSession.SaveSoon();
        Changed?.Invoke();
    }

    /// <summary>Installs a marketplace script on the charts, or takes it off. One with a trial starts it first when nothing else opens it.</summary>
    public async Task InstallAsync(long id, bool on)
    {
        if (on)
        {
            var script = J.O(await _account.Hub.AskAsync(HttpMethod.Get, $"/v1/scripts/{id}").ConfigureAwait(false), "script");
            if (!J.B(script, "entitled", true) && J.L(script, "trial_days") > 0) await _account.Hub.AskAsync(HttpMethod.Post, $"/v1/scripts/{id}/trial", new JsonObject()).ConfigureAwait(false);
            await _account.Hub.AskAsync(HttpMethod.Put, $"/v1/scripts/{id}/install", new JsonObject { ["inputs"] = new JsonObject() }).ConfigureAwait(false);
        }
        else await _account.Hub.AskAsync(HttpMethod.Delete, $"/v1/scripts/{id}/install").ConfigureAwait(false);
        await RefreshAsync().ConfigureAwait(false);
    }

    public async Task SetInstalledInputsAsync(string id, JsonObject inputs)
    {
        await _account.Hub.AskAsync(HttpMethod.Put, $"/v1/scripts/{ScriptShelf.HubId(id)}/install", new JsonObject { ["inputs"] = inputs.DeepClone() }).ConfigureAwait(false);
        Installed = Installed.Select(s => s.Id == id ? s with { Inputs = inputs } : s).ToList();
        Changed?.Invoke();
    }

    /// <summary>One of the member's own, worked out in this process. Off the window thread: a script may take a while.</summary>
    public static Task<ScriptRun> RunAsync(ChartScript s, string symbol, string timeframe, IReadOnlyList<Bar> bars) => Task.Run(() =>
    {
        try { return ScriptRun.Read(s.Id, s.Title, Parse(GdDesktopBridge.TakeString(GdDesktopBridge.gd_pine_run(ScriptRun.Request(s.Source, s.Inputs, symbol, timeframe, bars)))), bars); }
        catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException) { return ScriptRun.Failed("The script engine could not be loaded. Reinstall the app to get it back."); }
    });

    /// <summary>The same script tested over these candles: {chart, report, excursions}.</summary>
    public static Task<JsonNode?> BacktestAsync(string source, JsonObject inputs, string symbol, string timeframe, IReadOnlyList<Bar> bars, bool ticks, double balance, double spread) => Task.Run(() =>
    {
        var body = ScriptRun.Body(symbol, timeframe, bars, inputs, source);
        body["mode"] = ticks ? "real_ticks" : "trading_view";
        body["initial_capital"] = balance;
        body["spread"] = spread;
        return Parse(GdDesktopBridge.TakeString(GdDesktopBridge.gd_pine_backtest(body.ToJsonString())));
    });

    public async Task<ScriptRun> RunAsync(InstalledScript s, string symbol, string timeframe, IReadOnlyList<Bar> bars)
    {
        try
        {
            var answer = await _account.Hub.AskAsync(HttpMethod.Post, $"/v1/scripts/{ScriptShelf.HubId(s.Id)}/run", ScriptRun.Body(symbol, timeframe, bars, s.Inputs)).ConfigureAwait(false);
            return ScriptRun.Read(s.Id, s.Title, J.O(answer, "result"), bars);
        }
        catch (Exception e) when (e is HubError or InvalidOperationException or HttpRequestException or TaskCanceledException) { return ScriptRun.Failed(Controls.Make.Problem(e)); }
    }

    private static JsonNode? Parse(string json)
    {
        try { return json.Length == 0 ? null : JsonNode.Parse(json); }
        catch (System.Text.Json.JsonException) { return null; }
    }
}
