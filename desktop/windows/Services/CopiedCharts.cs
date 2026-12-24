using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>The drawings of the shared charts the member copies, kept up to date and shown on their own charts. They cannot be changed there.</summary>
internal sealed class CopiedCharts
{
    private readonly AccountService _account;
    private readonly Timer _timer;
    private readonly SemaphoreSlim _one = new(1, 1);
    private Dictionary<string, List<JsonObject>> _markets = new();
    private Dictionary<long, (long Version, string Market, List<JsonObject> Drawings)> _read = new();
    private long _for;

    public CopiedCharts(AccountService account)
    {
        _account = account;
        _timer = new Timer(_ => _ = RefreshAsync());
        account.Auth.StateChanged += OnSignIn;
        OnSignIn();
    }

    /// <summary>May be raised on any thread.</summary>
    public event Action? Changed;

    public List<Drawing> For(string symbol, string timeframe) => _markets.TryGetValue(ChartSync.Market(symbol), out var list)
        ? list.Where(d => SharedCharts.On(d, timeframe)).Select(SharedCharts.Read).OfType<Drawing>().ToList() : new();

    private void OnSignIn()
    {
        var id = _account.Auth.State is HubAuthState.SignedIn s ? s.UserId : 0;
        if (id == _for) return;
        _for = id;
        (_markets, _read) = (new(), new());
        _timer.Change(id > 0 ? TimeSpan.FromSeconds(4) : Timeout.InfiniteTimeSpan, TimeSpan.FromMinutes(1));
        Changed?.Invoke();
    }

    public async Task RefreshAsync()
    {
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            var member = _for;
            if (member == 0) return;
            var read = new Dictionary<long, (long, string, List<JsonObject>)>();
            foreach (var c in J.List(await _account.Hub.AskAsync(HttpMethod.Get, "/v1/charts").ConfigureAwait(false), "charts").Where(c => J.B(c, "copying") && J.L(J.O(c, "owner"), "id") != member).Take(40))
            {
                var (id, version) = (J.L(c, "id"), J.L(c, "version"));
                if (_read.TryGetValue(id, out var had) && had.Version == version) { read[id] = had; continue; }
                var whole = await _account.Hub.AskAsync(HttpMethod.Get, $"/v1/charts/{id}").ConfigureAwait(false);
                read[id] = (version, ChartSync.Market(J.S(c, "symbol")), J.List(whole, "drawings"));
            }
            if (member != _for) return;
            var same = read.Count == _read.Count && read.All(r => _read.TryGetValue(r.Key, out var was) && was.Version == r.Value.Item1);
            _read = read;
            if (same) return;
            _markets = read.Values.GroupBy(r => r.Item2).ToDictionary(g => g.Key, g => g.SelectMany(r => r.Item3).ToList());
            Changed?.Invoke();
        }
        catch (Exception e) when (e is HubError or InvalidOperationException or HttpRequestException or TaskCanceledException) { /* What was read last stays; asked again in a minute. */ }
        finally { _one.Release(); }
    }
}
