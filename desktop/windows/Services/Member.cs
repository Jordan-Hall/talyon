using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>What the brand has opened for the signed-in member: its sections, and what staff may do. Nothing until the hub says so.</summary>
internal sealed class Member
{
    private static readonly HashSet<string> None = new();
    private readonly AccountService _account;
    private long _for;

    public Member(AccountService account)
    {
        _account = account;
        account.Auth.StateChanged += OnSignIn;
        OnSignIn();
    }

    /// <summary>Null while the hub has not answered.</summary>
    public IReadOnlySet<string>? Switches { get; private set; }
    public IReadOnlySet<string> Capabilities { get; private set; } = None;

    /// <summary>They signed in with a one-time password from staff: the hub opens nothing else until they choose their own.</summary>
    public bool MustChoosePassword { get; private set; }

    /// <summary>Asks the hub again what is open to them.</summary>
    public void Reload()
    {
        MustChoosePassword = false;
        if (_for > 0) { var id = _for; _ = Task.Run(() => ReadAsync(id)); }
    }

    /// <summary>May be raised on any thread.</summary>
    public event Action? Changed;

    public List<Place> Places => Core.Places.For(Switches, Capabilities);
    public string Name => _account.Auth.State is HubAuthState.SignedIn s ? s.Name.Trim() : "";

    private void OnSignIn()
    {
        var id = _account.Auth.State is HubAuthState.SignedIn s ? s.UserId : 0;
        if (id == _for) return;
        _for = id;
        Switches = null;
        Capabilities = None;
        MustChoosePassword = false;
        Changed?.Invoke();
        if (id > 0) _ = Task.Run(() => ReadAsync(id));
    }

    private async Task ReadAsync(long id)
    {
        HashSet<string> switches = new(), may = new();
        var choose = false;
        try
        {
            var me = await _account.Hub.AskAsync(HttpMethod.Get, "/v1/me").ConfigureAwait(false);
            choose = J.B(J.O(me, "user"), "must_change_password");
            if (J.O(J.O(me, "tenant"), "switches") is { } on) switches = on.Select(p => p.Key).Where(k => J.B(on, k)).ToHashSet();
        }
        catch (Exception e) when (e is HubError or InvalidOperationException or HttpRequestException) { /* Read as all off: the sections then say they are not open. */ }
        try { may = J.Words(await _account.Hub.AskAsync(HttpMethod.Get, "/v1/me/capabilities").ConfigureAwait(false), "capabilities").ToHashSet(); }
        catch (Exception e) when (e is HubError or InvalidOperationException or HttpRequestException) { /* No staff pages. */ }
        if (_for != id) return;
        Switches = switches;
        Capabilities = may;
        MustChoosePassword = choose;
        Changed?.Invoke();
    }
}
