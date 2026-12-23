using System.Text;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>
/// The MT5 password stays on this PC: protected for the current Windows user
/// on disk, and never in a log line, an error message, a report field or
/// anything sent to the hub.
/// </summary>
public class SecrecyTests : IDisposable
{
    // Made up for these tests. Awkward on purpose: quotes and a backslash change when written as JSON.
    private const string Password = "Zq7!example\"pass\\word";
    private const long Login = 50123456;
    private const string Server = "Example-Live 2";

    private readonly string _root = Path.Combine(Path.GetTempPath(), "kedge-tests-" + Guid.NewGuid().ToString("N"));
    private readonly List<string> _lines = new();

    public void Dispose()
    {
        if (Directory.Exists(_root)) Directory.Delete(_root, recursive: true);
    }

    private sealed class FakeEngine : IEngineHost
    {
        public List<string> Configs { get; } = new();
        public int Stops;
        public Func<string, int> OnStart = _ => 51234;
        public string Error = "";
        public int Start(string configJson) { Configs.Add(configJson); return OnStart(configJson); }
        public int StartPaper(string configJson, Func<string, Task<string>> answer) { Configs.Add(configJson); return OnStart(configJson); }
        public void Stop() => Stops++;
        public string LastError() => Error;
    }

    private (AccountConnector Connector, FakeEngine Engine, FakeHub Hub, HubClient Client) Build(Func<FakeHub.Call, (int, string)>? answer = null)
    {
        var hub = new FakeHub(answer ?? (c => c.Path switch
        {
            "/v1/accounts" when c.Method == "GET" => (200, "{\"accounts\":[]}"),
            "/v1/accounts" => (200, "{\"account\":{\"id\":41,\"login\":50123456,\"server\":\"Example-Live 2\",\"broker\":\"Vantage\",\"mode\":\"real\"}}"),
            "/v1/accounts/41/native-profile" => (200, AccountsTests.Bundle()),
            _ => (404, "{}"),
        }));
        var open = new HubClient("https://hub.example.invalid", hub);
        var auth = new HubAuth(new MemoryTokenStore(), open.RefreshAsync);
        auth.Accept(new HubTokens("access-1", 900, "refresh-1", 2_592_000, new HubUser(7, "tfg", "member@example.invalid", "Sam")), "tfg");
        var client = new HubClient("https://hub.example.invalid", hub, auth);
        var engine = new FakeEngine();
        var log = new ConnectLog(_lines.Add);
        var connector = new AccountConnector(_root, new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector()), engine, log, "Talyon");
        return (connector, engine, hub, client);
    }

    private static bool Holds(byte[] bytes, string secret) =>
        Find(bytes, Encoding.UTF8.GetBytes(secret)) || Find(bytes, Encoding.Unicode.GetBytes(secret));

    private static bool Find(byte[] hay, byte[] needle)
    {
        for (var i = 0; i + needle.Length <= hay.Length; i++)
        {
            var j = 0;
            while (j < needle.Length && hay[i + j] == needle[j]) j++;
            if (j == needle.Length) return true;
        }
        return false;
    }

    private void AssertNoFileHoldsThePassword()
    {
        if (!Directory.Exists(_root)) return;
        foreach (var file in Directory.EnumerateFiles(_root, "*", SearchOption.AllDirectories))
            Assert.False(Holds(File.ReadAllBytes(file), Password), $"{file} holds the password in plain text");
    }

    [Fact]
    public void The_vault_keeps_the_password_only_under_windows_data_protection()
    {
        var vault = new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector());
        vault.SavePassword("acct-1", Password);
        var file = Assert.Single(Directory.GetFiles(Path.Combine(_root, "vault")));
        Assert.False(Holds(File.ReadAllBytes(file), Password));
        Assert.Equal(Password, vault.LoadPassword("acct-1"));
        Assert.Equal(Password, new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector()).LoadPassword("acct-1"));
        Assert.Null(vault.LoadPassword("acct-2"));
        vault.Delete("acct-1");
        Assert.Null(vault.LoadPassword("acct-1"));
        Assert.Empty(Directory.GetFiles(Path.Combine(_root, "vault")));
    }

    [Fact]
    public async Task A_refused_password_is_never_tried_again_by_itself()
    {
        var (connector, engine, _, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "", false);
        await connector.LoginRefusedAsync(connector.Running!, "login refused; check the account number, password and server");
        Assert.Null(connector.Running);
        Assert.Contains("login refused", connector.Book.Active!.Refused);
        var starts = engine.Configs.Count;
        var restarted = new AccountConnector(_root, new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector()), engine, new ConnectLog(_lines.Add), "Talyon");
        Assert.False(await restarted.StartSavedAsync());
        await Assert.ThrowsAsync<InvalidOperationException>(() => restarted.LogInAsync(client, restarted.Book.Active!, ""));
        Assert.Equal(starts, engine.Configs.Count);
        // Typed again, it is a new try.
        var again = await restarted.LogInAsync(client, restarted.Book.Active!, Password);
        Assert.Equal(account.Id, again.Id);
        Assert.Equal("", restarted.Book.Active!.Refused);
        Assert.Equal(starts + 1, engine.Configs.Count);
        // An old engine's news does not touch the new one.
        await restarted.LoginRefusedAsync(new RunningEngine(account.Id, Login, 1, "t"), "login refused");
        Assert.NotNull(restarted.Running);
    }

    [Fact]
    public async Task Opening_a_paper_account_stops_the_mt5_one_and_starts_with_trading_off()
    {
        var (connector, engine, _, client) = Build();
        await connector.ConnectNewAsync(client, Login, Server, Password, "", false);
        var stops = engine.Stops;
        var paper = new PaperAccount(7, "Practice", "GBP", 1, 1, 1, 100, "active", 0, 0, 0, 0);
        var account = await connector.OpenPaperAsync(paper, new[] { "XAUUSD" }, 0, new(), new(), Task.FromResult);
        Assert.Equal(stops + 1, engine.Stops);
        Assert.Equal(account.Id, connector.Running!.AccountId);
        Assert.Contains("\"require_fresh_arm\":true", engine.Configs.Last());
        Assert.DoesNotContain("password", engine.Configs.Last());
        // The app cannot reopen it by itself: only a signed-in member can.
        Assert.False(await connector.StartSavedAsync());
        await Assert.ThrowsAsync<InvalidOperationException>(() => connector.LogInAsync(client, account, "x"));
    }

    [Fact]
    public void A_damaged_vault_file_reads_as_no_password_and_account_ids_cannot_leave_the_folder()
    {
        var vault = new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector());
        vault.SavePassword("acct-1", Password);
        File.WriteAllBytes(Directory.GetFiles(Path.Combine(_root, "vault"))[0], new byte[] { 1, 2, 3 });
        Assert.Null(vault.LoadPassword("acct-1"));
        Assert.Throws<ArgumentException>(() => vault.SavePassword("..\\escape", Password));
    }

    [Fact]
    public void The_brand_session_is_kept_under_the_same_protection()
    {
        var path = Path.Combine(_root, "vault", "hub-session.bin");
        var store = new HubTokenFileStore(path, new DpapiProtector());
        Assert.Null(store.Load());
        var session = new StoredSession("refresh-token-example-value", 123, 7, "member@example.invalid", "Sam", "tfg", "attempt-1");
        store.Save(session);
        Assert.False(Holds(File.ReadAllBytes(path), "refresh-token-example-value"));
        Assert.Equal(session, new HubTokenFileStore(path, new DpapiProtector()).Load());
        store.Clear();
        Assert.Null(store.Load());
        Assert.False(File.Exists(path));
    }

    [Fact]
    public void A_secret_is_scrubbed_from_a_line_in_every_way_it_can_be_written()
    {
        var scrubber = new SecretScrubber();
        scrubber.Add(Password);
        var json = System.Text.Json.JsonSerializer.Serialize(Password);
        var line = scrubber.Clean($"raw {Password} json {json} url {Uri.EscapeDataString(Password)} b64 {Convert.ToBase64String(Encoding.UTF8.GetBytes(Password))}");
        Assert.DoesNotContain(Password, line);
        Assert.DoesNotContain("Zq7!example", line);
        Assert.DoesNotContain(Convert.ToBase64String(Encoding.UTF8.GetBytes(Password)), line);
        Assert.Contains("[hidden]", line);
        Assert.Equal("nothing secret", scrubber.Clean("nothing secret"));
    }

    [Fact]
    public void A_login_report_says_whether_a_password_was_typed_never_what_it_was()
    {
        var account = ConnectionConfig.ImportNative(AccountsTests.Bundle());
        var report = ConnectFlow.LoginReport(account, Password, hasSaved: true, stage: "switch");
        Assert.Equal("true", report["login.typed_new"]);
        Assert.Equal("true", report["login.has_saved"]);
        Assert.Equal("50123456", report["mt5.login"]);
        Assert.Equal("1", report["login.address_count"]);
        Assert.All(report, pair => Assert.DoesNotContain(Password, pair.Key + pair.Value));
    }

    [Fact]
    public async Task Connecting_sends_the_hub_the_login_and_server_and_never_the_password()
    {
        var (connector, engine, hub, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: false, broker: "Vantage");

        Assert.Equal("Main", account.Name);
        Assert.Equal(account.Id, connector.Book.ActiveId);
        Assert.Equal(51234, connector.Running!.Port);
        Assert.Equal(Login, connector.Running.Login);
        Assert.Equal(3, hub.Calls.Count);
        foreach (var call in hub.Calls)
        {
            Assert.DoesNotContain(Password, call.Body);
            Assert.DoesNotContain("pass", call.Body, StringComparison.OrdinalIgnoreCase);
            Assert.DoesNotContain(Uri.EscapeDataString(Password), call.Path);
            Assert.DoesNotContain(Password, call.Authorization ?? "");
        }
        Assert.Equal("{\"login\":50123456,\"server\":\"Example-Live 2\",\"broker\":\"Vantage\",\"mode\":\"real\"}", hub.Calls[1].Body);

        // The engine, and only the engine, is handed the password, and it starts with trading off.
        using var config = System.Text.Json.JsonDocument.Parse(Assert.Single(engine.Configs));
        Assert.Equal(Password, config.RootElement.GetProperty("transport").GetProperty("password").GetString());
        Assert.True(config.RootElement.GetProperty("require_fresh_arm").GetBoolean());
        Assert.StartsWith(Path.Combine(_root, "accounts", account.StorageKey), config.RootElement.GetProperty("data_dir").GetString());
        Assert.StartsWith("127.0.0.1:", config.RootElement.GetProperty("bind").GetString());
        Assert.Equal(connector.Running.Token, config.RootElement.GetProperty("token").GetString());

        Assert.NotEmpty(_lines);
        Assert.All(_lines, line => Assert.DoesNotContain(Password, line));
        Assert.All(_lines, line => Assert.DoesNotContain("Zq7!example", line));
        AssertNoFileHoldsThePassword();
        Assert.Equal(Password, connector.SavedPassword(account.Id));
    }

    [Fact]
    public async Task An_engine_that_fails_and_repeats_its_whole_config_still_leaks_nothing()
    {
        var (connector, engine, _, client) = Build();
        // The worst case: the failure text quotes the config it was given, password and all.
        // (Both the typed form and the form inside the JSON, and near the start so no shortening hides them.)
        engine.OnStart = config => { engine.Error = "login refused for " + Password + " given " + config[config.IndexOf("\"transport\"", StringComparison.Ordinal)..] + " in " + config; return -1; };

        var e = await Assert.ThrowsAsync<InvalidOperationException>(() => connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: false));

        for (Exception? x = e; x is not null; x = x.InnerException)
        {
            Assert.DoesNotContain(Password, x.Message);
            Assert.DoesNotContain("Zq7!example", x.ToString());
        }
        Assert.DoesNotContain("Zq7!example", connector.EngineError ?? "");
        Assert.Null(connector.Running);
        Assert.Contains(_lines, line => line.Contains("ok=false"));
        Assert.All(_lines, line => Assert.DoesNotContain("Zq7!example", line));
        AssertNoFileHoldsThePassword();
    }

    [Fact]
    public async Task An_engine_that_throws_with_the_password_in_its_message_leaks_nothing()
    {
        var (connector, engine, _, client) = Build();
        engine.OnStart = config => throw new InvalidOperationException("boom " + Password + " " + config[config.IndexOf("\"transport\"", StringComparison.Ordinal)..]);
        var e = await Assert.ThrowsAsync<InvalidOperationException>(() => connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: false));
        Assert.DoesNotContain("Zq7!example", e.ToString());
        Assert.All(_lines, line => Assert.DoesNotContain("Zq7!example", line));
    }

    [Fact]
    public async Task A_hub_failure_is_said_plainly_and_nothing_is_saved_or_started()
    {
        var (connector, engine, _, client) = Build(c => c.Path == "/v1/accounts" ? (200, "{\"accounts\":[{\"id\":41,\"login\":50123456,\"server\":\"example-live 2\"}]}") : (404, "{\"error\":\"native MT5 is not set up for this broker yet\"}"));
        var e = await Assert.ThrowsAsync<InvalidOperationException>(() => connector.ConnectNewAsync(client, Login, Server, Password, "", viewOnly: false));
        Assert.Equal("Talyon cannot connect to Example-Live 2 yet. No MT5 server called Example-Live 2 was found; pick it from the broker's list. Try again later, or ask Talyon to add Example-Live 2.", e.Message);
        Assert.Empty(engine.Configs);
        Assert.Empty(connector.Book.Accounts);
        Assert.All(_lines, line => Assert.DoesNotContain("Zq7!example", line));
        AssertNoFileHoldsThePassword();
    }

    [Fact]
    public async Task Signed_out_cannot_connect_and_says_to_sign_in()
    {
        var (connector, engine, hub, _) = Build();
        var signedOut = new HubClient("https://hub.example.invalid", hub, new HubAuth(new MemoryTokenStore(), (_, _) => throw new InvalidOperationException()));
        var e = await Assert.ThrowsAsync<InvalidOperationException>(() => connector.ConnectNewAsync(signedOut, Login, Server, Password, "", viewOnly: false));
        Assert.Equal(AccountWords.NeedsSignIn("Talyon"), e.Message);
        Assert.Empty(hub.Calls);
        Assert.Empty(engine.Configs);
    }

    [Fact]
    public async Task View_only_reaches_the_engine_as_read_only_and_only_for_a_live_server()
    {
        var (connector, _, _, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "", viewOnly: true);
        Assert.True(account.ViewOnly);
        Assert.Equal("50123456 on Example-Live 2", account.Name);
        var profile = File.ReadAllText(Path.Combine(_root, "accounts", account.StorageKey, "native-profile.json"));
        Assert.Contains("\"read_only\":true", profile);
    }

    [Fact]
    public async Task Logging_in_again_uses_the_saved_password_when_none_is_typed_and_keeps_the_row()
    {
        var (connector, engine, _, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: true);
        var again = await connector.LogInAsync(client, account, "");
        Assert.Equal(account.Id, again.Id);
        Assert.Equal("Main", again.Name);
        Assert.True(again.ViewOnly); // view only survives a refreshed profile
        Assert.Equal(2, engine.Configs.Count);
        Assert.Contains(System.Text.Json.JsonSerializer.Serialize(Password, ConnectionConfig.Plain), engine.Configs[1]);
        Assert.True(engine.Stops >= 2); // the engine is stopped before each start: one account at a time
        Assert.Single(connector.Book.Accounts);
    }

    [Fact]
    public async Task Logging_in_again_works_from_saved_details_when_the_hub_cannot_be_reached()
    {
        var (connector, engine, _, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: false);
        var down = new HubClient("https://hub.example.invalid", new FakeHub(_ => throw new HttpRequestException("offline")),
            new HubAuth(new MemoryTokenStore { Session = new StoredSession("r", long.MaxValue, 7, "e", "n", "tfg") }, (_, _) => throw new HubError(0, "could not reach the server")));
        var again = await connector.LogInAsync(down, account, "new-example-pass");
        Assert.Equal(account.Id, again.Id);
        Assert.Equal("new-example-pass", connector.SavedPassword(account.Id));
        Assert.Equal(2, engine.Configs.Count);
    }

    [Fact]
    public async Task Logging_in_with_no_password_typed_or_saved_asks_for_one()
    {
        var (connector, _, _, client) = Build();
        var account = ConnectionConfig.ImportNative(AccountsTests.Bundle());
        var e = await Assert.ThrowsAsync<InvalidOperationException>(() => connector.LogInAsync(client, account, ""));
        Assert.Equal("Enter your MT5 password", e.Message);
    }

    [Fact]
    public async Task Removing_deletes_the_saved_connection_and_its_password_and_stops_its_engine()
    {
        var (connector, engine, _, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: false);
        var stops = engine.Stops;
        connector.Remove(account.Id);
        Assert.Empty(connector.Book.Accounts);
        Assert.Equal("", connector.Book.ActiveId);
        Assert.Null(connector.SavedPassword(account.Id));
        Assert.Null(connector.Running);
        Assert.Equal(stops + 1, engine.Stops);
        Assert.Empty(new AccountConnector(_root, new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector()), engine, new ConnectLog(_ => { }), "Talyon").Book.Accounts);
    }

    [Fact]
    public async Task The_saved_accounts_come_back_after_a_restart_and_the_active_one_can_start_again()
    {
        var (connector, engine, _, client) = Build();
        var account = await connector.ConnectNewAsync(client, Login, Server, Password, "Main", viewOnly: false);
        var engine2 = new FakeEngine();
        var restarted = new AccountConnector(_root, new AccountVault(Path.Combine(_root, "vault"), new DpapiProtector()), engine2, new ConnectLog(_lines.Add), "Talyon");
        Assert.Equal(account.Id, restarted.Book.ActiveId);
        Assert.True(await restarted.StartSavedAsync());
        using var config = System.Text.Json.JsonDocument.Parse(Assert.Single(engine2.Configs));
        // Trading is off after every start in this stage.
        Assert.True(config.RootElement.GetProperty("require_fresh_arm").GetBoolean());
        Assert.Equal(connector.Book.EngineId, restarted.Book.EngineId);
        Assert.All(_lines, line => Assert.DoesNotContain("Zq7!example", line));
    }
}
