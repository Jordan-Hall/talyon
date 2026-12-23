using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Native;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// The engine library inside this app (gd_desktop_ffi.dll): one engine at a
/// time, started with the same JSON config the Android app starts its engine
/// with. Orders and arming go through the engine's own local address, never
/// through here.
/// </summary>
internal sealed class NativeEngineHost : IEngineHost
{
    private readonly object _lock = new();
    private string _lastError = "";

    private Func<string, Task<string>>? _answer;
    // Kept for as long as the app runs: the library calls it from its own threads.
    private readonly GdDesktopBridge.AskCallback _ask;

    public NativeEngineHost() => _ask = OnAsk;

    private void OnAsk(long id, IntPtr json)
    {
        string request;
        try { request = System.Runtime.InteropServices.Marshal.PtrToStringUTF8(json) ?? ""; }
        catch (Exception) { return; } // Unanswered: the engine gives up on it by itself.
        var answer = Volatile.Read(ref _answer);
        _ = Task.Run(async () =>
        {
            var reply = "{\"unknown\":true}";
            try { if (answer is not null) reply = await answer(request).ConfigureAwait(false); }
            catch (Exception) { /* Unknown, which is never treated as refused. */ }
            GdDesktopBridge.gd_desktop_hosted_answer(id, reply);
        });
    }

    /// <summary>A live price for a paper account's markets.</summary>
    public static void PaperTick(Quote q)
    {
        try { GdDesktopBridge.gd_desktop_hosted_tick(q.Symbol, q.Bid, q.Ask, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()); }
        catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException) { /* No library, so no engine to tell. */ }
    }

    public int StartPaper(string configJson, Func<string, Task<string>> answer)
    {
        Volatile.Write(ref _answer, answer);
        return Run(() => GdDesktopBridge.gd_desktop_start_hosted(configJson, _ask));
    }

    public int Start(string configJson) => Run(() => GdDesktopBridge.gd_desktop_start(configJson));

    private int Run(Func<int> start)
    {
        lock (_lock)
        {
            try
            {
                var port = start();
                // The library keeps its last error per thread: read it here, on the thread that made the call.
                _lastError = port > 0 ? "" : GdDesktopBridge.LastError();
                return port;
            }
            catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
            {
                _lastError = "The engine library is missing from this install";
                return -1;
            }
        }
    }

    public void Stop()
    {
        lock (_lock)
        {
            try
            {
                GdDesktopBridge.gd_desktop_stop();
            }
            catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
            {
                // No library, so no engine to stop.
            }
        }
    }

    public string LastError()
    {
        lock (_lock) return _lastError;
    }
}

/// <summary>
/// Reads the engine's own local address (127.0.0.1, a random port, a random
/// token): the account's state, candles and live prices, and everything a page
/// asks for or changes. An order is one plain request here: sending it once
/// only, and what an unanswered one means, is <see cref="OrderDesk"/>'s job.
/// </summary>
internal sealed class EngineClient : IDisposable
{
    private readonly HttpClient _http;
    private readonly HttpClient _streamHttp;
    private readonly string _base;

    public EngineClient(RunningEngine engine)
    {
        _base = $"http://127.0.0.1:{engine.Port}";
        var auth = new AuthenticationHeaderValue("Bearer", engine.Token);
        // Loopback only: never through a system proxy.
        _http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(75) };
        _http.DefaultRequestHeaders.Authorization = auth;
        _streamHttp = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = Timeout.InfiniteTimeSpan };
        _streamHttp.DefaultRequestHeaders.Authorization = auth;
    }

    public async Task<EngineSnapshot?> StateAsync(CancellationToken ct)
    {
        using var limit = CancellationTokenSource.CreateLinkedTokenSource(ct);
        limit.CancelAfter(TimeSpan.FromSeconds(8));
        return EngineSnapshot.Parse(await _http.GetStringAsync($"{_base}/state", limit.Token).ConfigureAwait(false));
    }

    /// <summary>The broker's candles for a market, oldest first. The first request for a market can take the broker a while.</summary>
    public async Task<List<Bar>> BarsAsync(string symbol, string timeframe, int count, CancellationToken ct)
    {
        var url = $"{_base}/bars?symbol={Uri.EscapeDataString(symbol)}&tf={Uri.EscapeDataString(timeframe)}&count={Math.Clamp(count, 1, 5000)}";
        using var response = await _http.GetAsync(url, ct).ConfigureAwait(false);
        response.EnsureSuccessStatusCode();
        return PublicFeedParser.ParseBars(await response.Content.ReadAsStringAsync(ct).ConfigureAwait(false));
    }

    /// <summary>Asks the engine to stream these markets for the next minute. Charts ask again while they are open.</summary>
    public async Task WatchAsync(IReadOnlyCollection<string> symbols, CancellationToken ct)
    {
        if (symbols.Count == 0) return;
        var body = "{\"symbols\":[" + string.Join(",", symbols.Take(20).Select(s => System.Text.Json.JsonSerializer.Serialize(s))) + "]}";
        using var response = await _http.PostAsync($"{_base}/watch", new StringContent(body, Encoding.UTF8, "application/json"), ct).ConfigureAwait(false);
    }

    /// <summary>Follows the engine's event stream until it ends or is cancelled, handing over each live price.</summary>
    public async Task FollowTicksAsync(Action<Quote> onTick, CancellationToken ct)
    {
        using var request = new HttpRequestMessage(HttpMethod.Get, $"{_base}/events");
        request.Headers.Accept.Add(new MediaTypeWithQualityHeaderValue("text/event-stream"));
        using var response = await _streamHttp.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, ct).ConfigureAwait(false);
        response.EnsureSuccessStatusCode();
        await using var stream = await response.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
        using var reader = new StreamReader(stream);
        var events = new SseReader();
        while (!ct.IsCancellationRequested)
        {
            var line = await reader.ReadLineAsync(ct).ConfigureAwait(false);
            if (line is null) return;
            if (events.PushLine(line) is not { Name: "tick" } ev) continue;
            if (EngineSnapshot.ParseTick(ev.Data) is { } tick) onTick(tick);
        }
    }

    /// <summary>One request, sent once. Any answer comes back, whatever its status; none is an exception.</summary>
    public async Task<EngineAnswer> AskAsync(HttpMethod method, string path, System.Text.Json.Nodes.JsonNode? body, CancellationToken ct)
    {
        using var request = new HttpRequestMessage(method, _base + path);
        if (body is not null) request.Content = new StringContent(body.ToJsonString(), Encoding.UTF8, "application/json");
        // Testing a strategy over months of candles takes longer than anything else asked here.
        var slow = path.StartsWith("/strategies/", StringComparison.Ordinal) && !path.StartsWith("/strategies/alerts", StringComparison.Ordinal) || path.StartsWith("/ai/", StringComparison.Ordinal) || path.StartsWith("/research/", StringComparison.Ordinal);
        using var limit = CancellationTokenSource.CreateLinkedTokenSource(ct);
        if (slow) limit.CancelAfter(TimeSpan.FromMinutes(6));
        using var response = await (slow ? _streamHttp : _http).SendAsync(request, limit.Token).ConfigureAwait(false);
        return new EngineAnswer((int)response.StatusCode, await response.Content.ReadAsStringAsync(limit.Token).ConfigureAwait(false));
    }

    public void Dispose()
    {
        _http.Dispose();
        _streamHttp.Dispose();
    }
}
