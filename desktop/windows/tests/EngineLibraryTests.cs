using System.Net;
using System.Net.Http.Headers;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>
/// The real engine library (NativeBin\gd_desktop_ffi.dll), started with the
/// config the app builds. No broker is involved: the made-up account points at
/// a closed port on this PC. When the library has not been built, the test
/// has nothing to check and passes.
/// </summary>
public class EngineLibraryTests : IDisposable
{
    private const string Password = "Zq7!example-pass-word";
    private readonly string _root = Path.Combine(Path.GetTempPath(), "kedge-engine-test-" + Guid.NewGuid().ToString("N"));

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern int gd_desktop_start([MarshalAs(UnmanagedType.LPUTF8Str)] string configJson);

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern void gd_desktop_stop();

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_last_error();

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern void gd_desktop_string_free(IntPtr text);

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_study_catalogue();

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_compute_studies([MarshalAs(UnmanagedType.LPUTF8Str)] string request);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate void AskCallback(long id, IntPtr json);

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern int gd_desktop_start_hosted([MarshalAs(UnmanagedType.LPUTF8Str)] string configJson, AskCallback ask);

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern int gd_desktop_hosted_answer(long id, [MarshalAs(UnmanagedType.LPUTF8Str)] string reply);

    private static readonly string? Library = FindLibrary();

    static EngineLibraryTests()
    {
        NativeLibrary.SetDllImportResolver(typeof(EngineLibraryTests).Assembly, (name, _, _) =>
            name == "talyon_desktop_ffi" && Library is not null ? NativeLibrary.Load(Library) : IntPtr.Zero);
    }

    private static string? FindLibrary()
    {
        for (var dir = new DirectoryInfo(AppContext.BaseDirectory); dir is not null; dir = dir.Parent)
        {
            var candidate = Path.Combine(dir.FullName, "NativeBin", "talyon_desktop_ffi.dll");
            if (File.Exists(candidate)) return candidate;
        }
        return null;
    }

    private static string Taken(IntPtr text)
    {
        var s = Marshal.PtrToStringUTF8(text) ?? "";
        gd_desktop_string_free(text);
        return s;
    }

    [Fact]
    public void Every_listed_study_is_drawn_with_one_value_a_candle()
    {
        if (Library is null) return;
        var listed = EngineStudies.ReadCatalogue(Taken(gd_desktop_study_catalogue()));
        Assert.True(listed.Count > 20);
        var bars = Enumerable.Range(0, 300)
            .Select(i => new Bar(i * 3600L, 100 + Math.Sin(i), 102 + Math.Sin(i), 98, 100 + Math.Cos(i), 10 + i % 7)).ToList();
        var drawn = EngineStudies.Read(Taken(gd_desktop_compute_studies(EngineStudies.Request(bars, listed.Select(s => s.Key)))));
        Assert.Equal(listed.Select(s => s.Key), drawn.Select(s => s.Key));
        Assert.All(drawn, s => Assert.All(s.Lines, l => Assert.Equal(bars.Count, l.Length)));
        Assert.Contains(drawn, s => s.Boxes.Count > 0);
        Assert.Equal(listed.Where(s => s.OwnPane).Select(s => s.Key), drawn.Where(s => s.OwnPane).Select(s => s.Key));
    }

    public void Dispose()
    {
        if (Library is not null) gd_desktop_stop();
        try
        {
            if (Directory.Exists(_root)) Directory.Delete(_root, recursive: true);
        }
        catch (IOException)
        {
            // The engine's files can stay locked for a moment after it stops; the temp folder is cleaned by Windows.
        }
    }

    private static string LastError()
    {
        var p = gd_desktop_last_error();
        if (p == IntPtr.Zero) return "";
        try { return Marshal.PtrToStringUTF8(p) ?? ""; }
        finally { gd_desktop_string_free(p); }
    }

    [Fact]
    public async Task The_engine_starts_with_trading_off_answers_only_with_its_token_and_writes_no_password()
    {
        if (Library is null) return;

        // 127.0.0.1:9 is a closed port on this PC: the login attempt goes nowhere.
        var account = ConnectionConfig.ImportNative(AccountsTests.Bundle(50123456, "Example-Demo", "demo", "127.0.0.1:9"));
        var token = ConnectionConfig.NewToken();
        var config = ConnectionConfig.Host(account, Password, Path.Combine(_root, "accounts"), "desktop-test", token, requireFreshArm: true);

        var port = gd_desktop_start(config);
        Assert.True(port > 0, "the engine did not start: " + new SecretScrubber().Clean(LastError()));

        using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(10) };
        // Without the token the local address answers nothing about the account.
        using (var refused = await http.GetAsync($"http://127.0.0.1:{port}/state"))
            Assert.Equal(HttpStatusCode.Unauthorized, refused.StatusCode);

        http.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", token);
        EngineSnapshot? state = null;
        for (var i = 0; i < 6; i++)
        {
            state = EngineSnapshot.Parse(await http.GetStringAsync($"http://127.0.0.1:{port}/state"));
            Assert.NotNull(state);
            // A connected account starts with trading off, and stays off: nothing here arms it.
            Assert.False(state!.Armed);
            // No broker was reached, so nothing may look connected.
            Assert.False(state.TransportUp);
            Assert.False(AccountView.ShowsBroker(state, account.MtLogin));
            await Task.Delay(500);
        }
        var status = AccountWords.Status(connected: true, brokerUp: state!.TransportUp, state.Balance, state.Currency, state.BrokerError, null, null, true, account.MtLogin, state.Login);
        Assert.NotEqual(Link.Connected, status.Link);
        Assert.DoesNotContain(Password, state.BrokerError ?? "");

        // The engine answers the state with nothing secret in it.
        var raw = await http.GetStringAsync($"http://127.0.0.1:{port}/state");
        Assert.DoesNotContain(Password, raw);

        gd_desktop_stop();

        // Nothing the engine or the app wrote for this account holds the password.
        var files = Directory.EnumerateFiles(_root, "*", SearchOption.AllDirectories).ToList();
        Assert.Contains(files, f => f.EndsWith("native-profile.json", StringComparison.Ordinal));
        Assert.Contains(files, f => f.EndsWith("ledger.db", StringComparison.Ordinal));
        foreach (var file in files)
        {
            byte[] bytes;
            await using (var stream = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
            {
                bytes = new byte[stream.Length];
                await stream.ReadExactlyAsync(bytes);
            }
            Assert.False(Holds(bytes, Encoding.UTF8.GetBytes(Password)) || Holds(bytes, Encoding.Unicode.GetBytes(Password)),
                $"{Path.GetFileName(file)} holds the password in plain text");
        }
    }

    /// <summary>The app's own path for a paper order, with the real engine and a made-up hub: nothing leaves this PC.</summary>
    [Fact]
    public async Task On_paper_the_other_side_waits_for_a_close_until_hedging_is_allowed_in_settings()
    {
        if (Library is null) return;
        var positions = new JsonArray();
        var made = new object();
        var placed = 0;
        string List()
        {
            lock (made)
                return new JsonObject
                {
                    ["accounts"] = new JsonArray(new JsonObject
                    {
                        ["id"] = 7, ["name"] = "Practice", ["currency"] = "USD", ["starting_balance"] = 10000, ["balance"] = 10000, ["equity"] = 10000, ["leverage"] = 100, ["status"] = "active",
                        ["trades_since_ms"] = 0, ["positions"] = positions.DeepClone(), ["orders"] = new JsonArray(), ["recent_trades"] = new JsonArray(),
                        ["markets"] = new JsonArray(new JsonObject { ["symbol"] = "XAUUSD", ["digits"] = 2, ["contract_size"] = 100, ["per_unit"] = 100 }),
                    }),
                    ["symbols"] = new JsonArray(new JsonObject { ["symbol"] = "XAUUSD", ["bid"] = 2610, ["ask"] = 2610.2 }),
                }.ToJsonString();
        }
        var desk = new PaperDesk(7, new PaperApi((method, path, body) =>
        {
            if (method == HttpMethod.Post && path.EndsWith("/orders", StringComparison.Ordinal))
                lock (made)
                {
                    var o = (JsonObject)JsonNode.Parse(body!)!;
                    positions.Add(new JsonObject
                    {
                        ["id"] = ++placed, ["symbol"] = "XAUUSD", ["side"] = (string)o["side"]!, ["volume"] = (double)o["volume"]!, ["entry_price"] = 2610, ["sl"] = 0, ["tp"] = 0,
                        ["opened_ms"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), ["comment"] = (string?)o["comment"] ?? "",
                    });
                }
            return Task.FromResult(List());
        }), (_, _, _, _) => Task.FromResult(new List<Bar>()));
        AskCallback ask = (id, json) =>
        {
            var request = Marshal.PtrToStringUTF8(json) ?? "";
            _ = Task.Run(async () => gd_desktop_hosted_answer(id, await desk.AnswerAsync(request)));
        };
        var account = TradingAccount.ForPaper(PaperAccount.Read(JsonNode.Parse(List())!["accounts"]![0])!);
        var token = ConnectionConfig.NewToken();
        var port = gd_desktop_start_hosted(ConnectionConfig.PaperHost(account, Path.Combine(_root, "accounts"), "desktop-test", token, new[] { "XAUUSD" }, 0, new JsonObject(), new JsonArray()), ask);
        Assert.True(port > 0, "the engine did not start: " + LastError());

        using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(20), BaseAddress = new Uri($"http://127.0.0.1:{port}") };
        http.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", token);
        async Task<EngineAnswer> Post(string path, JsonObject body)
        {
            using var answer = await http.PostAsync(path, new StringContent(body.ToJsonString(), Encoding.UTF8, "application/json"));
            return new EngineAnswer((int)answer.StatusCode, await answer.Content.ReadAsStringAsync());
        }
        async Task<EngineSnapshot> Until(Func<EngineSnapshot, bool> ready)
        {
            for (var i = 0; i < 60; i++)
            {
                if (EngineSnapshot.Parse(await http.GetStringAsync("/state")) is { } s && ready(s)) return s;
                await Task.Delay(250);
            }
            throw new TimeoutException("the engine did not get there");
        }
        await Until(s => s.TransportUp);
        var armed = await Post("/arm", new JsonObject { ["warning_read"] = true, ["real_account"] = false });
        Assert.True(armed.Status == 200, armed.Body);

        var orders = new OrderDesk(new HeldOrders(Path.Combine(_root, "held")));
        Task<OrderOutcome> Send(bool buy) => orders.SendAsync(OrderDesk.Order(account.Id, OrderDraft.New("XAUUSD", buy, null, new Quote("XAUUSD", 2610, 2610.2, 1), 0.01, 2), "test"), Post);

        var first = await Send(buy: true);
        Assert.True(first.State == OrderState.Placed, first.Words);
        await Until(s => s.Positions.Count == 1);

        var other = await Send(buy: false);
        Assert.Equal(OrderState.Refused, other.State);
        Assert.StartsWith("Not placed. A buy on XAUUSD is open", other.Words);
        Assert.EndsWith("Close it first, or allow hedging in Settings.", other.Words);
        Assert.Equal(1, placed);

        // The switch in Account limits, saved the way its page saves it.
        var settings = (JsonObject)JsonNode.Parse(await http.GetStringAsync("/settings"))!;
        settings["allow_hedging"] = true;
        using (var saved = await http.PutAsync("/settings", new StringContent(settings.ToJsonString(), Encoding.UTF8, "application/json")))
            Assert.True(saved.IsSuccessStatusCode, await saved.Content.ReadAsStringAsync());
        var allowed = await Send(buy: false);
        Assert.True(allowed.State == OrderState.Placed, allowed.Words);
        Assert.Equal(2, placed);
        gd_desktop_stop();
        GC.KeepAlive(ask);
    }

    /// <summary>
    /// Asked for by hand: a real order's whole life on a broker's demo account, through the shipped engine and the app's own order path.
    /// Runs only with TALYON_DEMO_LOGIN, _PASSWORD, _SERVER and _ADDRESS set, and stops before trading unless
    /// the broker itself says the account is a demo with nothing open on it.
    /// </summary>
    [Fact]
    public async Task On_a_demo_account_an_order_is_placed_changed_part_closed_closed_and_journalled_once()
    {
        static string Env(string name) => Environment.GetEnvironmentVariable("TALYON_DEMO_" + name) ?? "";
        if (Library is null || !long.TryParse(Env("LOGIN"), out var login)) return;

        var account = ConnectionConfig.ImportNative(AccountsTests.Bundle(login, Env("SERVER"), "demo", Env("ADDRESS")));
        var token = ConnectionConfig.NewToken();
        var port = gd_desktop_start(ConnectionConfig.Host(account, Env("PASSWORD"), Path.Combine(_root, "accounts"), "desktop-test", token, requireFreshArm: true));
        Assert.True(port > 0, "the engine did not start: " + new SecretScrubber().Clean(LastError()));
        using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(60), BaseAddress = new Uri($"http://127.0.0.1:{port}") };
        http.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", token);
        async Task<EngineAnswer> Post(string path, JsonObject body)
        {
            using var answer = await http.PostAsync(path, new StringContent(body.ToJsonString(), Encoding.UTF8, "application/json"));
            return new EngineAnswer((int)answer.StatusCode, await answer.Content.ReadAsStringAsync());
        }
        async Task<EngineSnapshot> Until(string what, Func<EngineSnapshot, bool> ready)
        {
            EngineSnapshot? last = null;
            for (var i = 0; i < 240; i++)
            {
                if ((last = EngineSnapshot.Parse(await http.GetStringAsync("/state"))) is { } s && ready(s)) return s;
                await Task.Delay(250);
            }
            throw new TimeoutException($"not seen within a minute: {what}. Broker: {last?.BrokerError}");
        }

        const string market = "EURUSD";
        var now = await Until("a live EURUSD price", s => s.TransportUp && s.Login == login && s.BrokerSymbol(market) is { } b && s.Quotes.TryGetValue(b, out var q) && q.Bid > 0);
        Assert.Equal("demo", now.AccountMode);
        Assert.Empty(now.Positions);
        Assert.Empty(now.Orders);
        Assert.False(now.Armed);
        var symbol = now.BrokerSymbol(market)!;
        var digits = now.Digits[symbol];
        var orders = new OrderDesk(new HeldOrders(Path.Combine(_root, "held")));
        OrderDraft Draft(double? price) => OrderDraft.New(symbol, true, price, now.Quotes[symbol], 0.02, digits);

        // Trading off: nothing reaches the broker.
        Assert.Equal(OrderState.Refused, (await orders.SendAsync(OrderDesk.Order(account.Id, Draft(null), "test"), Post)).State);

        var armed = await Post("/arm", new JsonObject { ["warning_read"] = true, ["real_account"] = false });
        Assert.True(armed.Status == 200, armed.Body);
        async Task Placed(HeldOrder order)
        {
            var outcome = await orders.SendAsync(order, Post);
            Assert.True(outcome.State == OrderState.Placed, outcome.Words);
        }
        Task Change(TradeRow t, JsonObject to) => Placed(OrderDesk.Change(account.Id, now, t, to, "test"));
        try
        {
            // A waiting order far below the price: placed with no stop or target of its own, moved, cancelled.
            var far = Math.Round(now.Quotes[symbol].Bid * 0.9, digits);
            await Placed(OrderDesk.Order(account.Id, Draft(far), "test"));
            now = await Until("the waiting order", s => s.Orders.Count == 1);
            Assert.Equal((0d, 0d), (now.Orders[0].Sl, now.Orders[0].Tp));
            var lower = Math.Round(far * 0.99, digits);
            await Change(TradeRow.Of(now.Orders[0]), TradeRow.Of(now.Orders[0]).Edit(0, 0, lower));
            now = await Until("the moved order", s => s.Orders.Count == 1 && Math.Abs(s.Orders[0].Price - lower) < 1e-9);
            await Change(TradeRow.Of(now.Orders[0]), TradeRow.Cancel);
            now = await Until("the order gone", s => s.Orders.Count == 0);

            await Placed(OrderDesk.Order(account.Id, Draft(null), "test"));
            now = await Until("the open trade", s => s.Positions.Count == 1);
            Assert.Equal((0d, 0d, 0.02), (now.Positions[0].Sl, now.Positions[0].Tp, now.Positions[0].Volume));
            var (sl, tp) = (Math.Round(now.Positions[0].PriceOpen * 0.98, digits), Math.Round(now.Positions[0].PriceOpen * 1.02, digits));
            await Change(TradeRow.Of(now.Positions[0]), TradeRow.Of(now.Positions[0]).Edit(sl, tp));
            now = await Until("the stop and target", s => s.Positions.Count == 1 && Math.Abs(s.Positions[0].Sl - sl) < 1e-9 && Math.Abs(s.Positions[0].Tp - tp) < 1e-9);
            await Change(TradeRow.Of(now.Positions[0]), TradeRow.PartOf(0.01));
            now = await Until("half closed", s => s.Positions.Count == 1 && Math.Abs(s.Positions[0].Volume - 0.01) < 1e-9);
            var ticket = now.Positions[0].Ticket;
            await Change(TradeRow.Of(now.Positions[0]), TradeRow.Close);
            now = await Until("the trade gone", s => s.Positions.Count == 0);

            // The journal gets that trade once, however often it looks.
            var memory = new JournalMemory();
            var sent = new List<JsonObject>();
            for (var pass = 0; pass < 2; pass++)
            {
                var at = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
                var deals = Deal.Read(await http.GetStringAsync($"/deals?from={at - 86_400}&to={at + 86_400}"));
                Assert.True(await new JournalRun(memory, () => { }).SendAsync("k", login, now.Currency, ClosedTrade.From(deals), Array.Empty<(long, string)>(), b => { sent.Add(b); return Task.CompletedTask; }, () => true));
            }
            var mine = sent.SelectMany(b => b["trades"]!.AsArray()).Where(t => (long)t!["ticket"]! == ticket).ToList();
            Assert.Single(mine);
        }
        finally
        {
            // Whatever failed above, nothing of this test's is left on the account: it was empty at the start.
            now = EngineSnapshot.Parse(await http.GetStringAsync("/state")) ?? now;
            foreach (var p in now.Positions) await orders.SendAsync(OrderDesk.Change(account.Id, now, TradeRow.Of(p), TradeRow.Close, "test"), Post);
            foreach (var o in now.Orders) await orders.SendAsync(OrderDesk.Change(account.Id, now, TradeRow.Of(o), TradeRow.Cancel, "test"), Post);
        }
    }

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_info_json();

    /// <summary>
    /// A library built with view-only-brokers refuses at the engine, for an
    /// account nobody marked view only and that an earlier version left armed.
    /// The packaging script sets TALYON_EXPECT_VIEW_ONLY, so a library that can
    /// trade can never be packed as one that cannot.
    /// </summary>
    [Fact]
    public async Task A_view_only_library_refuses_every_trade_on_a_broker_account_even_one_left_armed()
    {
        if (Library is null) return;
        var locked = (bool)JsonNode.Parse(Taken(gd_desktop_info_json()))!["brokers_view_only"]!;
        if (Environment.GetEnvironmentVariable("TALYON_EXPECT_VIEW_ONLY") == "1") Assert.True(locked, "this library can trade broker accounts");
        if (!locked) return;

        var account = ConnectionConfig.ImportNative(AccountsTests.Bundle(50123456, "Example-Live 2", "real", "127.0.0.1:9"));
        Assert.False(account.MarkedViewOnly);
        var folder = Path.Combine(_root, "accounts", account.StorageKey);
        string Config(string token) => ConnectionConfig.Host(account, Password, Path.Combine(_root, "accounts"), "desktop-test", token, requireFreshArm: false);

        // Started once so the engine makes its own database, then left as an armed account leaves it.
        Assert.True(gd_desktop_start(Config(ConnectionConfig.NewToken())) > 0, LastError());
        gd_desktop_stop();
        using (var db = new Microsoft.Data.Sqlite.SqliteConnection($"Data Source={Path.Combine(folder, "ledger.db")};Pooling=False"))
        {
            db.Open();
            using var put = db.CreateCommand();
            put.CommandText = "INSERT OR REPLACE INTO kv(key, value) VALUES('arm_intent', '{\"warning_read\":true,\"real_account\":true}')";
            Assert.Equal(1, put.ExecuteNonQuery());
        }

        var token = ConnectionConfig.NewToken();
        var port = gd_desktop_start(Config(token));
        Assert.True(port > 0, LastError());
        // The connection's own lock: the profile the engine logs in with says read only.
        Assert.True((bool)JsonNode.Parse(await File.ReadAllTextAsync(Path.Combine(folder, "native-profile.json")))!["account"]!["read_only"]!);

        using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(10), BaseAddress = new Uri($"http://127.0.0.1:{port}") };
        http.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", token);
        async Task<EngineAnswer> Post(string path, JsonObject body)
        {
            using var answer = await http.PostAsync(path, new StringContent(body.ToJsonString(), Encoding.UTF8, "application/json"));
            return new EngineAnswer((int)answer.StatusCode, await answer.Content.ReadAsStringAsync());
        }
        var arm = await Post("/arm", new JsonObject { ["warning_read"] = true, ["real_account"] = true });
        Assert.InRange(arm.Status, 400, 499);
        Assert.Contains("find_only", arm.Body);

        // A new order, and a change to a trade already open, by the app's own order path.
        var orders = new OrderDesk(new HeldOrders(Path.Combine(_root, "held")));
        var quote = new Quote("EURUSD", 1.1, 1.1001, 1);
        var now = EngineSnapshot.Parse(await http.GetStringAsync("/state"))! with { Login = account.MtLogin, Server = account.MtServer, Currency = "GBP" };
        var open = new TradeRow(123, "EURUSD", "buy", 0.01, 1.1, 0, 0, 0, 0);
        foreach (var order in new[]
        {
            OrderDesk.Order(account.Id, OrderDraft.New("EURUSD", true, null, quote, 0.01, 5), "test"),
            OrderDesk.Order(account.Id, OrderDraft.New("EURUSD", true, 1.05, quote, 0.01, 5), "test"),
            OrderDesk.Change(account.Id, now, open, TradeRow.Close, "test"),
            OrderDesk.Change(account.Id, now, open, open.Edit(1.0, 1.2), "test"),
        })
        {
            var outcome = await orders.SendAsync(order, Post);
            Assert.True(outcome.State == OrderState.Refused, $"{order.Endpoint}: {outcome.State} {outcome.Words}");
        }

        // Longer than the engine's heartbeat, which is what arms an account again after a restart.
        for (var i = 0; i < 24; i++)
        {
            Assert.False(EngineSnapshot.Parse(await http.GetStringAsync("/state"))!.Armed);
            await Task.Delay(500);
        }
        gd_desktop_stop();
    }

    private static bool Holds(byte[] hay, byte[] needle)
    {
        for (var i = 0; i + needle.Length <= hay.Length; i++)
        {
            var j = 0;
            while (j < needle.Length && hay[i + j] == needle[j]) j++;
            if (j == needle.Length) return true;
        }
        return false;
    }
}
