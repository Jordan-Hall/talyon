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
        _closes.See(on.State.Login, on.State.Positions.Select(p => p.Ticket), now);
        if (_account.Auth.State is not HubAuthState.SignedIn member) return;
        var key = $"{member.UserId}@{_account.Hub.Base}:{on.State.Login}";
        var first = !_begun.Contains(key);
        if ((!first && !_closes.Due(now)) || !await OpenAsync(member.UserId, now).ConfigureAwait(false)) return;
        _closes.Ran(now);

        // Read with 30 more days, for a trade that was open that long. The account's clock can be ahead of this PC's.
        var at = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var answer = await _account.AskAsync(on, HttpMethod.Get, $"/deals?from={at - (first ? 120 : 33) * 86_400L}&to={at + 86_400}").ConfigureAwait(false);
        if (answer.Status != 200) throw new InvalidOperationException("The account's trades could not be read.");
        var channels = await ChannelsAsync(on).ConfigureAwait(false);
        var seen = _memory.Levels.GetValueOrDefault(on.State.Login);
        var sent = _memory.SentFor(key);
        var trades = ClosedTrade.From(Deal.Read(answer.Body)).Select(t => JournalSync.Trade(t, channels, seen?.GetValueOrDefault(t.Position))).OfType<System.Text.Json.Nodes.JsonObject>();
        foreach (var batch in JournalSync.Batches(trades, sent))
        {
            // Somebody else may have signed in since: these are not their trades.
            if (_account.Auth.State is not HubAuthState.SignedIn still || still.UserId != member.UserId) return;
            try { await _account.Hub.AskAsync(HttpMethod.Post, "/v1/me/journal/sync", JournalSync.Request(on.State.Login, on.State.Currency, batch)).ConfigureAwait(false); }
            catch (HubError e) when (e.Code == 404) { _on = false; return; }
            foreach (var t in batch) sent[J.L(t, "ticket")] = JournalSync.Fingerprint(t);
            Save();
        }
        _begun.Add(key);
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
