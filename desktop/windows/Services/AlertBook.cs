using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// The member's price alerts: one list for the Alerts page and every chart. The
/// hub watches them; this app looks every 15 seconds and says when one fired.
/// </summary>
internal sealed class AlertBook : IDisposable
{
    private readonly AccountService _account;
    private readonly CancellationTokenSource _cts = new();
    private readonly object _lock = new();
    private List<PriceAlert> _alerts = new();
    private long _for;

    public AlertBook(AccountService account)
    {
        _account = account;
        _account.Auth.StateChanged += OnSignIn;
        _ = Task.Run(async () =>
        {
            while (!_cts.IsCancellationRequested)
            {
                await QuietlyAsync().ConfigureAwait(false);
                try { await Task.Delay(TimeSpan.FromSeconds(15), _cts.Token).ConfigureAwait(false); }
                catch (OperationCanceledException) { return; }
            }
        });
    }

    /// <summary>The list changed. Raised on a background thread.</summary>
    public event Action? Changed;

    public bool Loaded { get; private set; }
    public bool OrderFlow { get; private set; }
    public IReadOnlyList<PriceAlert> All { get { lock (_lock) return _alerts; } }

    private void OnSignIn()
    {
        if (_account.Auth.SignedIn) { _ = Task.Run(QuietlyAsync); return; }
        lock (_lock) { _alerts = new List<PriceAlert>(); _for = 0; }
        Loaded = false;
        Changed?.Invoke();
    }

    private async Task QuietlyAsync()
    {
        if (!_account.Auth.SignedIn) return;
        try { await RefreshAsync().ConfigureAwait(false); }
        catch (Exception e) when (e is HubError or InvalidOperationException) { /* The next look replaces it. */ }
    }

    public async Task RefreshAsync()
    {
        if (_account.Auth.State is not HubAuthState.SignedIn member) throw HubError.SignedOut("Sign in to use price alerts.");
        var (list, flow) = PriceAlert.Read(await _account.Hub.AskAsync(HttpMethod.Get, "/v1/me/alerts").ConfigureAwait(false));
        if (_account.Auth.State is not HubAuthState.SignedIn now || now.UserId != member.UserId) return;
        List<PriceAlert> fired;
        lock (_lock)
        {
            // Only one seen before and firing since: what fired while the app was shut is on the page, not announced late.
            fired = _for != member.UserId ? new List<PriceAlert>() : list.Where(a => _alerts.FirstOrDefault(b => b.Id == a.Id) is { } was && a.Fired > was.Fired).ToList();
            _alerts = list;
            _for = member.UserId;
        }
        OrderFlow = flow;
        Loaded = true;
        foreach (var a in fired) DesktopSession.Tell($"Price alert: {a.Words(OrderDraft.Plain)}{(a.Note.Length > 0 ? $". {a.Note}" : "")}");
        Changed?.Invoke();
    }

    public async Task SaveAsync(JsonObject draft, string? id = null)
    {
        await _account.Hub.AskAsync(id is null ? HttpMethod.Post : HttpMethod.Put, id is null ? "/v1/me/alerts" : $"/v1/me/alerts/{Uri.EscapeDataString(id)}", draft).ConfigureAwait(false);
        await RefreshAsync().ConfigureAwait(false);
    }

    public async Task RemoveAsync(string id)
    {
        await _account.Hub.AskAsync(HttpMethod.Delete, $"/v1/me/alerts/{Uri.EscapeDataString(id)}").ConfigureAwait(false);
        await RefreshAsync().ConfigureAwait(false);
    }

    public void Dispose()
    {
        _account.Auth.StateChanged -= OnSignIn;
        _cts.Cancel();
    }
}
