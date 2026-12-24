using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// Sends the account's closed trades to the signed-in member's journal, in the
/// background and without a word when it cannot: the next look tries again.
/// Only a broker's account, and only where the brand has the journal on.
/// </summary>
internal sealed class JournalSyncService : IDisposable
{
    private readonly AccountService _account;
    private readonly string _path = Path.Combine(DesktopSession.DataFolder, "journal-sync.json");
    private readonly CancellationTokenSource _cts = new();
    private readonly CloseWatch _closes = new();
    private readonly HashSet<string> _begun = new();
    private readonly JournalMemory _memory;
    private DateTime _asked = DateTime.MinValue;
    private long _askedFor;
    private bool _on;

    public JournalSyncService(AccountService account)
    {
        _account = account;
        _memory = Load();
        _ = Task.Run(RunAsync);
    }

    private async Task RunAsync()
    {
        while (!_cts.IsCancellationRequested)
        {
            try
            {
                await LookAsync().ConfigureAwait(false);
                await Task.Delay(TimeSpan.FromSeconds(5), _cts.Token).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (_cts.IsCancellationRequested) { return; }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or InvalidOperationException or HttpRequestException or JsonException or OperationCanceledException)
            {
                try { await Task.Delay(TimeSpan.FromSeconds(30), _cts.Token).ConfigureAwait(false); }
                catch (OperationCanceledException) { return; }
            }
        }
    }

    private async Task LookAsync()
    {
        if (_account.Now is not { Account.Paper: false } on || on.State.Login <= 0) return;
        var now = DateTime.UtcNow;
        if (_memory.See(on.State.Login, on.State.Positions)) Save();
        if (_account.Auth.State is not HubAuthState.SignedIn member) return;
        var key = $"{member.UserId}@{_account.Hub.Base}:{on.State.Login}";
        _closes.See(key, on.State.Positions.Select(p => p.Ticket), now);
        if (!_closes.Due(now) || !await OpenAsync(member.UserId, now).ConfigureAwait(false)) return;
        // Counted as failed until it is through, so an error anywhere below waits before the next try.
        _closes.Failed(now);

        // 30 more days are read, for a trade that was open that long. The account's clock can be ahead of this PC's.
        var at = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var answer = await _account.AskAsync(on, HttpMethod.Get, $"/deals?from={at - (_begun.Contains(key) ? 33 : 120) * 86_400L}&to={at + 86_400}").ConfigureAwait(false);
        if (answer.Status != 200) return;
        var channels = await ChannelsAsync(on).ConfigureAwait(false);
        try
        {
            var through = await new JournalRun(_memory, Save).SendAsync(key, on.State.Login, on.State.Currency, ClosedTrade.From(Deal.Read(answer.Body)), channels,
                body => _account.Hub.AskAsync(HttpMethod.Post, "/v1/me/journal/sync", body),
                () => _account.Auth.State is HubAuthState.SignedIn still && still.UserId == member.UserId).ConfigureAwait(false);
            if (!through) return;
        }
        catch (HubError e) when (e.Code == 404) { _on = false; return; }
        _begun.Add(key);
        _closes.Ran(now);
    }

    /// <summary>Whether the brand has the journal on, asked at most every ten minutes.</summary>
    private async Task<bool> OpenAsync(long member, DateTime now)
    {
        if (_askedFor == member && now - _asked < TimeSpan.FromMinutes(10)) return _on;
        (_askedFor, _asked, _on) = (member, now, false);
        var me = await _account.Hub.AskAsync(HttpMethod.Get, "/v1/me").ConfigureAwait(false);
        return _on = J.B(J.O(J.O(me, "tenant"), "switches"), "journal");
    }

    private async Task<List<(long, string)>> ChannelsAsync(Trading on)
    {
        var answer = await _account.AskAsync(on, HttpMethod.Get, "/signals").ConfigureAwait(false);
        return answer.Status != 200 ? new() : J.List(System.Text.Json.Nodes.JsonNode.Parse(answer.Body), "channels").Select(c => (J.L(c, "id"), J.S(c, "name"))).Where(c => c.Item2.Length > 0).ToList();
    }

    private JournalMemory Load()
    {
        try { return File.Exists(_path) ? JournalMemory.FromJson(File.ReadAllText(_path)) : new(); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return new(); }
    }

    private void Save()
    {
        Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
        var temp = _path + ".tmp";
        File.WriteAllText(temp, _memory.ToJson());
        File.Move(temp, _path, overwrite: true);
    }

    public void Dispose() => _cts.Cancel();
}
