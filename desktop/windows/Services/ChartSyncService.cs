using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Microsoft.UI.Dispatching;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// Keeps the main chart's settings and every market's drawings the same as on
/// the user's other apps, while signed in. Runs on the window thread.
/// ponytail: looks every 15 s; follow the hub's live stream if that feels slow.
/// </summary>
internal sealed class ChartSyncService : IDisposable
{
    private readonly DispatcherQueueTimer _timer;
    private bool _busy;

    public ChartSyncService()
    {
        _timer = DispatcherQueue.GetForCurrentThread().CreateTimer();
        _timer.Interval = TimeSpan.FromSeconds(15);
        _timer.Tick += (_, _) => _ = SyncAsync();
        _timer.Start();
        _ = SyncAsync();
    }

    public void Dispose() => _timer.Stop();

    public async Task SyncAsync()
    {
        if (_busy || DesktopSession.Account.Auth.State is not HubAuthState.SignedIn member) return;
        _busy = true;
        try
        {
            // Someone else saved between the read and the write: read theirs and try again.
            for (var attempt = 0; attempt < 3; attempt++)
            {
                if (await OnceAsync(member.UserId)) break;
            }
        }
        catch (Exception)
        {
            // Offline or the server is busy: the next look does it.
        }
        finally
        {
            _busy = false;
        }
    }

    private static async Task<bool> OnceAsync(long user)
    {
        var state = DesktopSession.State;
        var (version, saved) = await DesktopSession.Account.Hub.ChartWorkspaceAsync();
        var original = saved.DeepClone();
        var known = state.SyncedUser == user;
        var view = DesktopSession.MainView;
        if (known && view is not null && state.SyncedView is { } was) ChartSync.WriteView(saved, was, view);

        var mine = state.Drawings.ToDictionary(d => d.Key, d => d.Value.ToList());
        var markets = mine.Keys.Concat(state.SyncedDrawings.Keys).ToHashSet();
        if (saved["drawings"] is JsonObject theirs) markets.UnionWith(theirs.Select(m => m.Key));
        var merged = new Dictionary<string, List<Drawing>>();
        foreach (var market in markets)
        {
            // Also when someone else signed in: what the last member had synced stays theirs.
            var before = state.SyncedDrawings.TryGetValue(market, out var b) ? b : null;
            merged[market] = ChartSync.MergeDrawings(saved, market, before, mine.GetValueOrDefault(market) ?? new List<Drawing>());
        }
        var (scripts, off) = ((JsonArray)state.Scripts.DeepClone(), (JsonArray)state.ScriptsOff.DeepClone());
        var scriptsNow = ScriptShelf.Merge(saved[ScriptShelf.On], state.SyncedScripts, scripts);
        var offNow = ScriptShelf.Merge(saved[ScriptShelf.Off], state.SyncedScriptsOff, off);
        // One put on the chart here while another app took it off is on it, not in both lists.
        foreach (var twice in offNow.OfType<JsonObject>().Where(o => scriptsNow.Any(s => J.S(s, "id") == J.S(o, "id"))).ToList()) offNow.Remove(twice);
        if (scriptsNow.Count > 0 || saved[ScriptShelf.On] is not null) saved[ScriptShelf.On] = scriptsNow.DeepClone();
        if (offNow.Count > 0 || saved[ScriptShelf.Off] is not null) saved[ScriptShelf.Off] = offNow.DeepClone();
        if (!JsonNode.DeepEquals(original, saved))
        {
            try
            {
                await DesktopSession.Account.Hub.SaveChartWorkspaceAsync(version, saved);
            }
            catch (HubError e) when (e.Code == 409)
            {
                return false;
            }
        }

        // Signed out, or someone else signed in, while it was on the way.
        if (DesktopSession.Account.Auth.State is not HubAuthState.SignedIn member || member.UserId != user) return true;

        // Saved. Anything the user changed while it was on the way stays, and goes next time.
        if (state.SyncedUser != user)
        {
            state.SyncedUser = user;
            state.SyncedView = null;
            state.SyncedDrawings.Clear();
        }
        foreach (var (market, list) in merged)
        {
            var now = state.Drawings.GetValueOrDefault(market) ?? new List<Drawing>();
            if (!now.SequenceEqual(mine.GetValueOrDefault(market) ?? new List<Drawing>())) continue;
            state.SyncedDrawings[market] = list;
            if (!now.SequenceEqual(list)) DesktopSession.ReplaceDrawings(market, list);
        }
        if (JsonNode.DeepEquals(state.Scripts, scripts) && JsonNode.DeepEquals(state.ScriptsOff, off))
        {
            (state.SyncedScripts, state.SyncedScriptsOff) = ((JsonArray)scriptsNow.DeepClone(), (JsonArray)offNow.DeepClone());
            if (!JsonNode.DeepEquals(scripts, scriptsNow) || !JsonNode.DeepEquals(off, offNow)) DesktopSession.Scripts.Take(scriptsNow, offNow);
        }
        if (view is not null && view == DesktopSession.MainView)
        {
            state.SyncedView = ChartSync.ReadView(saved, view);
            if (state.SyncedView != view) DesktopSession.ShowMainView(state.SyncedView);
        }
        DesktopSession.SaveSoon();
        return true;
    }
}
