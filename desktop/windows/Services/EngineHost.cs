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
/// with. Only start and stop are used: this stage has no call that arms the
/// engine or sends an order.
/// </summary>
internal sealed class NativeEngineHost : IEngineHost
{
    private readonly object _lock = new();
    private string _lastError = "";

    public int Start(string configJson)
    {
        lock (_lock)
        {
            try
            {
                var port = GdDesktopBridge.gd_desktop_start(configJson);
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
/// token): the account's state, candles and live prices. It only reads, plus
/// "watch", which asks the engine to stream a chart's market. Nothing here
/// can place, change or close an order.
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
        _http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(45) };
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

    public void Dispose()
    {
        _http.Dispose();
        _streamHttp.Dispose();
    }
}
