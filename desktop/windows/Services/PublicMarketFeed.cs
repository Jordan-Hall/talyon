using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

internal enum FeedState
{
    Connecting,
    Live,
    Reconnecting,
}

/// <summary>
/// Live public prices for charts while no MT5 account is connected: the
/// platform's public, read-only market endpoints (the same ones the website's
/// free chart uses). One shared price stream serves every chart window, candle
/// requests are cached for 30 seconds as the server itself does, and a lost
/// stream is retried with a growing wait. It can only read prices: nothing here
/// can place, change or close an order.
/// </summary>
internal sealed class PublicMarketFeed : IDisposable
{
    public const string DefaultBaseUrl = "";

    private static readonly TimeSpan BarCacheTime = TimeSpan.FromSeconds(30);
    private static readonly TimeSpan StreamIdleLimit = TimeSpan.FromSeconds(90);
    private static readonly TimeSpan FirstRetry = TimeSpan.FromSeconds(3);
    private static readonly TimeSpan LongestRetry = TimeSpan.FromSeconds(30);

    private readonly string _baseUrl;
    private readonly HttpClient _http;
    private readonly HttpClient _streamHttp;
    private readonly CancellationTokenSource _cts = new();
    private readonly ConcurrentDictionary<string, Quote> _quotes = new();
    private readonly ConcurrentDictionary<string, (DateTime At, Task<List<Bar>> Bars)> _barCache = new();
    private readonly object _symbolsLock = new();
    private Task<List<string>>? _symbols;
    private int _state = (int)FeedState.Connecting;
    private bool _started;

    public PublicMarketFeed(string? baseUrl, string appVersion)
    {
        _baseUrl = string.IsNullOrWhiteSpace(baseUrl) ? DefaultBaseUrl : baseUrl.TrimEnd('/');
        var agent = new ProductInfoHeaderValue("KedgeDesktop", string.IsNullOrWhiteSpace(appVersion) ? "1.0" : appVersion);
        _http = new HttpClient { Timeout = TimeSpan.FromSeconds(20) };
        _http.DefaultRequestHeaders.UserAgent.Add(agent);
        _streamHttp = new HttpClient { Timeout = Timeout.InfiniteTimeSpan };
        _streamHttp.DefaultRequestHeaders.UserAgent.Add(agent);
    }

    /// <summary>A live price arrived. Raised on a background thread.</summary>
    public event Action<Quote>? Tick;

    /// <summary>The stream connected or dropped. Raised on a background thread.</summary>
    public event Action? StateChanged;

    public FeedState State => (FeedState)Volatile.Read(ref _state);

    /// <summary>The market's live price, or null: an old one is not its price now.</summary>
    public Quote? LatestQuote(string symbol) =>
        _quotes.TryGetValue(symbol, out var q) && q.IsLive(DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()) ? q : null;

    /// <summary>Opens the one shared price stream. Safe to call more than once.</summary>
    public void Start()
    {
        if (_started) return;
        _started = true;
        _ = Task.Run(() => RunStreamAsync(_cts.Token));
    }

    /// <summary>The markets the feed carries, in its own order. Asked once per run.</summary>
    public Task<List<string>> GetSymbolsAsync()
    {
        lock (_symbolsLock)
        {
            if (_symbols is null || _symbols.IsFaulted || _symbols.IsCanceled) _symbols = LoadSymbolsAsync();
            return _symbols;
        }
    }

    private async Task<List<string>> LoadSymbolsAsync()
    {
        var body = await _http.GetStringAsync($"{_baseUrl}/v1/public/market/quotes", _cts.Token).ConfigureAwait(false);
        var quotes = PublicFeedParser.ParseQuotes(body);
        if (quotes.Count == 0) throw new InvalidDataException("The price feed listed no markets.");
        foreach (var q in quotes) _quotes[q.Symbol] = q;
        return quotes.Select(q => q.Symbol).Distinct().ToList();
    }

    /// <summary>The latest candles for a market, oldest first. Throws when the feed cannot be reached.</summary>
    public async Task<List<Bar>> GetBarsAsync(string symbol, string timeframe, int count)
    {
        var key = $"{symbol}:{timeframe}:{count}";
        var now = DateTime.UtcNow;
        if (!_barCache.TryGetValue(key, out var entry) || now - entry.At > BarCacheTime || entry.Bars.IsFaulted || entry.Bars.IsCanceled)
        {
            entry = (now, FetchBarsAsync(symbol, timeframe, count));
            _barCache[key] = entry;
        }
        // Each caller gets its own list: charts add live candles to theirs.
        return new List<Bar>(await entry.Bars.ConfigureAwait(false));
    }

    private async Task<List<Bar>> FetchBarsAsync(string symbol, string timeframe, int count)
    {
        var url = $"{_baseUrl}/v1/public/market/bars?symbol={Uri.EscapeDataString(symbol)}&tf={Uri.EscapeDataString(timeframe)}&count={Math.Clamp(count, 1, 500)}";
        using var response = await _http.GetAsync(url, _cts.Token).ConfigureAwait(false);
        response.EnsureSuccessStatusCode();
        var body = await response.Content.ReadAsStringAsync(_cts.Token).ConfigureAwait(false);
        return PublicFeedParser.ParseBars(body);
    }

    private async Task RunStreamAsync(CancellationToken ct)
    {
        var wait = FirstRetry;
        while (!ct.IsCancellationRequested)
        {
            try
            {
                using var request = new HttpRequestMessage(HttpMethod.Get, $"{_baseUrl}/v1/public/market/ticks");
                request.Headers.Accept.Add(new MediaTypeWithQualityHeaderValue("text/event-stream"));
                using var response = await _streamHttp.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, ct).ConfigureAwait(false);
                response.EnsureSuccessStatusCode();
                await using var stream = await response.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
                using var reader = new StreamReader(stream);
                using var idle = CancellationTokenSource.CreateLinkedTokenSource(ct);
                var events = new SseReader();
                while (true)
                {
                    // A stream that has gone quiet for this long is treated as lost.
                    idle.CancelAfter(StreamIdleLimit);
                    var line = await reader.ReadLineAsync(idle.Token).ConfigureAwait(false);
                    if (line is null) break;
                    if (events.PushLine(line) is not { } ev) continue;
                    if (Handle(ev))
                    {
                        wait = FirstRetry;
                        SetState(FeedState.Live);
                    }
                }
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                return;
            }
            catch (Exception)
            {
                // Network loss, a server restart or a quiet stream: wait and connect again.
            }

            SetState(FeedState.Reconnecting);
            try
            {
                await Task.Delay(wait, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                return;
            }
            wait = TimeSpan.FromSeconds(Math.Min(LongestRetry.TotalSeconds, wait.TotalSeconds * 2));
        }
    }

    private bool Handle(SseEvent ev)
    {
        switch (ev.Name)
        {
            case "snapshot":
                var quotes = PublicFeedParser.ParseQuotes(ev.Data);
                foreach (var q in quotes) Publish(q);
                return quotes.Count > 0;
            case "tick":
                if (PublicFeedParser.ParseTick(ev.Data) is not { } tick) return false;
                Publish(tick);
                return true;
            default:
                return false;
        }
    }

    private void Publish(Quote quote)
    {
        _quotes[quote.Symbol] = quote;
        Tick?.Invoke(quote);
    }

    private void SetState(FeedState state)
    {
        if (Interlocked.Exchange(ref _state, (int)state) != (int)state) StateChanged?.Invoke();
    }

    public void Dispose()
    {
        _cts.Cancel();
        _http.Dispose();
        _streamHttp.Dispose();
    }
}
