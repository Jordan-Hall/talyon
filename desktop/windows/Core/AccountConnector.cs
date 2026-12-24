using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>The engine library inside this app: started with one JSON config, stopped, and asked why it failed.</summary>
public interface IEngineHost
{
    /// <summary>Starts the engine and returns its local port, or 0 or less when it could not start. May take a while.</summary>
    int Start(string configJson);

    /// <summary>The same engine for an account this app speaks to itself: <paramref name="answer"/> gets each thing it asks for as JSON.</summary>
    int StartPaper(string configJson, Func<string, Task<string>> answer);

    /// <summary>Stops the engine. Stopping disarms it. Safe when none is running.</summary>
    void Stop();

    string LastError();
}

/// <summary>The engine running on this PC: for which account, and where its local address is.</summary>
public sealed record RunningEngine(string AccountId, long Login, int Port, string Token);

/// <summary>Getting a native MT5 account from the brand's hub: a port of emulatorAccount in the Android app's ui/ConnectMt5.kt.</summary>
public static class ConnectFlow
{
    /// <summary>
    /// The connection details come from the brand's hub: it holds what the
    /// connection needs and stamps this account into it. The account is
    /// registered with the hub first if it is not there yet: login, server,
    /// broker and mode only. The password is not a parameter here and cannot be sent.
    /// </summary>
    public static async Task<TradingAccount> NativeAccountAsync(IHubAccounts hub, string brand, long login, string server, string name, bool viewOnly, ConnectLog log, string broker = "")
    {
        if (!hub.SignedIn) throw new InvalidOperationException(AccountWords.NeedsSignIn(brand));
        var mode = AccountWords.LooksReal(server) ? "real" : "demo";
        var fields = new Dictionary<string, string> { ["mt5.login"] = login.ToString(), ["mt5.server"] = server, ["mt5.mode"] = mode };

        HubAccount registered;
        try
        {
            var existing = (await hub.AccountsAsync().ConfigureAwait(false))
                .FirstOrDefault(a => a.Login == login && string.Equals(a.Server, server, StringComparison.OrdinalIgnoreCase));
            registered = existing ?? await hub.AddAccountAsync(new NewHubAccount(login, server, broker, mode)).ConfigureAwait(false);
            log.Report("mt5.hub.account_ready", true, new Dictionary<string, string>(fields) { ["mt5.account_id"] = registered.Id.ToString() });
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            log.Report("mt5.hub.account_ready", false, new Dictionary<string, string>(fields) { ["http.status_code"] = ((e as HubError)?.Code ?? 0).ToString() }, e.Message);
            throw new InvalidOperationException(HubWords.Error(e, brand));
        }

        string bundle;
        try
        {
            bundle = await hub.NativeProfileAsync(registered.Id).ConfigureAwait(false);
            log.Report("mt5.hub.native_profile", true, new Dictionary<string, string>(fields) { ["mt5.view_only"] = viewOnly ? "true" : "false" });
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            log.Report("mt5.hub.native_profile", false, new Dictionary<string, string>(fields) { ["http.status_code"] = ((e as HubError)?.Code ?? 0).ToString() }, e.Message);
            throw new InvalidOperationException(AccountWords.Unavailable(server, brand, e));
        }

        try
        {
            var account = ConnectionConfig.ImportNative(viewOnly ? ViewOnlyBundle(bundle) : bundle);
            return account with { Name = string.IsNullOrWhiteSpace(name) ? $"{login} on {server}" : Accounts.Rename(new[] { account }, account.Id, name)[0].Name };
        }
        catch (ArgumentException e)
        {
            log.Report("mt5.hub.native_profile", false, fields, e.Message);
            throw new InvalidOperationException(AccountWords.Unavailable(server, brand, e.Message + "."));
        }
    }

    /// <summary>The same bundle, marked so the connection refuses to trade: the account can be watched, never changed.</summary>
    public static string ViewOnlyBundle(string bundle)
    {
        var root = JsonNode.Parse(bundle) as JsonObject ?? throw new ArgumentException("This is not a native connection bundle");
        if (root["profile"] is not JsonObject profile || profile["account"] is not JsonObject account)
            throw new ArgumentException("The profile has no account identity");
        account["read_only"] = true;
        return root.ToJsonString(ConnectionConfig.Plain);
    }

    /// <summary>
    /// What a login attempt reports for diagnosis: which account and how far it
    /// got. Whether a password was typed or saved is a yes or no; the password
    /// itself is never in here.
    /// </summary>
    public static Dictionary<string, string> LoginReport(TradingAccount account, string typed, bool hasSaved, string stage) => new()
    {
        ["mt5.login"] = account.MtLogin.ToString(),
        ["mt5.server"] = account.MtServer,
        ["mt5.mode"] = "NATIVE",
        ["login.stage"] = stage,
        ["login.typed_new"] = typed.Length > 0 ? "true" : "false",
        ["login.has_saved"] = hasSaved ? "true" : "false",
        ["login.has_profile"] = string.IsNullOrWhiteSpace(account.NativeProfile) ? "false" : "true",
        ["login.address_count"] = account.NativeAddress.Split(',').Count(p => !string.IsNullOrWhiteSpace(p)).ToString(),
        ["mt5.view_only"] = account.ViewOnly ? "true" : "false",
    };
}

/// <summary>
/// The saved accounts on this PC and the one engine that runs for the account
/// in use. Connecting, logging in again, switching and removing all go through
/// here, one at a time.
///
/// The MT5 password goes to exactly two places: the <see cref="AccountVault"/>
/// (Windows data protection) and the engine's start config in memory. Every
/// failure message and log line is scrubbed of it first.
///
/// An account always starts with trading off: every start asks the engine for
/// a fresh arm, and nothing here can arm it or send an order.
/// </summary>
public sealed class AccountConnector
{
    private readonly string _root;
    private readonly AccountVault _vault;
    private readonly IEngineHost _engine;
    private readonly ConnectLog _log;
    private readonly string _brand;
    private readonly SemaphoreSlim _one = new(1, 1);
    private readonly object _state = new();
    private RunningEngine? _running;
    private string? _engineError;
    private bool _starting;

    /// <param name="root">The app's data folder (one per brand): accounts.json and accounts\&lt;storage key&gt; live under it.</param>
    public AccountConnector(string root, AccountVault vault, IEngineHost engine, ConnectLog log, string brand)
    {
        _root = root;
        _vault = vault;
        _engine = engine;
        _log = log;
        _brand = brand;
        Book = LoadBook();
        if (Book.EngineId.Length == 0)
        {
            Book.EngineId = "desktop-" + Guid.NewGuid().ToString("N");
            // Saved with the first account: an install with no accounts writes nothing.
        }
    }

    public AccountBook Book { get; }

    /// <summary>The engine for the account in use, once it has started.</summary>
    public RunningEngine? Running
    {
        get { lock (_state) return _running; }
    }

    /// <summary>Why the engine could not start, in words safe to show.</summary>
    public string? EngineError
    {
        get { lock (_state) return _engineError; }
    }

    /// <summary>The engine is being started.</summary>
    public bool Starting
    {
        get { lock (_state) return _starting; }
    }

    /// <summary>The accounts, the one in use or the engine changed. May be raised on any thread.</summary>
    public event Action? Changed;

    private string BookPath => Path.Combine(_root, "accounts.json");
    private string AccountsRoot => Path.Combine(_root, "accounts");

    public string? SavedPassword(string accountId) => _vault.LoadPassword(accountId);

    public bool HasSavedPassword(string accountId) => !string.IsNullOrEmpty(_vault.LoadPassword(accountId));

    /// <summary>Connects a new MT5 account: details from the hub, the password to the vault, then the engine.</summary>
    public async Task<TradingAccount> ConnectNewAsync(IHubAccounts hub, long login, string server, string password, string name, bool viewOnly, string broker = "")
    {
        _log.Scrubber.Add(password);
        server = server.Trim();
        var readOnly = viewOnly && AccountWords.LooksReal(server);
        var fields = new Dictionary<string, string>
        {
            ["mt5.mode"] = "NATIVE", ["mt5.login"] = login.ToString(), ["mt5.server"] = server,
            ["mt5.view_only"] = readOnly ? "true" : "false", ["hub.signed_in"] = hub.SignedIn ? "true" : "false",
        };
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            if (login <= 0) throw new InvalidOperationException("Enter your MT5 account number");
            if (server.Length == 0) throw new InvalidOperationException("Choose your server");
            if (password.Length == 0) throw new InvalidOperationException("Enter your MT5 password");
            var account = await ConnectFlow.NativeAccountAsync(hub, _brand, login, server, name, readOnly, _log, broker).ConfigureAwait(false);
            // The same login and server again is the same row, not a second one.
            var saved = Book.Accounts.FirstOrDefault(a => !a.Paper && a.MtLogin == account.MtLogin && string.Equals(a.MtServer, account.MtServer, StringComparison.OrdinalIgnoreCase));
            if (saved is not null) account = account with { Id = saved.Id, Name = string.IsNullOrWhiteSpace(name) ? saved.Name : account.Name };
            await SwitchToAsync(account, password).ConfigureAwait(false);
            _log.Report("mt5.connect.submit", true, fields);
            return account;
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            var safe = Safe(e);
            _log.Report("mt5.connect.submit", false, fields, safe.Message);
            throw safe;
        }
        finally
        {
            _one.Release();
        }
    }

    /// <summary>
    /// Logs a saved account in again, or switches to it: the password typed (or
    /// the saved one when left blank) and newer connection details from the hub
    /// when there are any. Its id and name stay, so it stays the same row.
    /// </summary>
    public async Task<TradingAccount> LogInAsync(IHubAccounts? hub, TradingAccount account, string typedPassword)
    {
        // A paper account must never reach the MT5 path: it would be registered as a broker login.
        if (account.Paper) throw new InvalidOperationException("A paper account has no MT5 login");
        _log.Scrubber.Add(typedPassword);
        var stage = "check";
        var saved = _vault.LoadPassword(account.Id) ?? "";
        _log.Scrubber.Add(saved);
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            // Refused once: the same password is never tried again on its own.
            if (typedPassword.Length == 0 && account.Refused.Length > 0) throw new InvalidOperationException("Your broker refused the saved password. Type it again");
            var password = typedPassword.Length > 0 ? typedPassword : saved;
            if (password.Length == 0) throw new InvalidOperationException("Enter your MT5 password");
            var updated = account;
            var profile = "kept";
            if (hub is not null && (hub.SignedIn || string.IsNullOrWhiteSpace(account.NativeProfile)))
            {
                stage = "profile";
                try
                {
                    var fresh = await ConnectFlow.NativeAccountAsync(hub, _brand, account.MtLogin, account.MtServer, account.Name, account.MarkedViewOnly, _log).ConfigureAwait(false);
                    updated = Accounts.WithFreshDetails(account, fresh);
                    profile = "refreshed";
                }
                catch (Exception e) when (e is not OperationCanceledException)
                {
                    // Details already saved still work when the hub cannot be reached.
                    if (string.IsNullOrWhiteSpace(account.NativeProfile)) throw;
                    profile = "refresh failed";
                }
            }
            stage = "switch";
            await SwitchToAsync(updated, password).ConfigureAwait(false);
            stage = "done";
            var report = ConnectFlow.LoginReport(updated, typedPassword, saved.Length > 0, stage);
            report["login.profile"] = profile;
            _log.Report("mt5.login.again", true, report);
            return updated;
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            var safe = Safe(e);
            _log.Report("mt5.login.again", false, ConnectFlow.LoginReport(account, typedPassword, saved.Length > 0, stage), safe.Message);
            throw safe;
        }
        finally
        {
            _one.Release();
        }
    }

    /// <summary>At app start: the account in use connects again when its password is saved. False when there is nothing to start or it failed.</summary>
    public async Task<bool> StartSavedAsync()
    {
        var account = Book.Active;
        if (account is null || account.Paper || account.Refused.Length > 0) return false;
        var password = _vault.LoadPassword(account.Id);
        if (string.IsNullOrEmpty(password)) return false;
        _log.Scrubber.Add(password);
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            await SwitchToAsync(account, password).ConfigureAwait(false);
            _log.Report("mt5.start.saved", true, ConnectFlow.LoginReport(account, "", true, "done"));
            return true;
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            _log.Report("mt5.start.saved", false, ConnectFlow.LoginReport(account, "", true, "start"), Safe(e).Message);
            return false;
        }
        finally
        {
            _one.Release();
        }
    }

    /// <summary>
    /// Makes <paramref name="account"/> the one this PC is connected to. The
    /// engine for the account being left is stopped first, and stopping disarms
    /// it. The account and its password are saved before the engine starts, so a
    /// start that fails does not lose what was typed.
    /// </summary>
    private Task SwitchToAsync(TradingAccount account, string password)
    {
        if (account.Paper) throw new InvalidOperationException("A paper account has no MT5 login");
        account = account with { Refused = "" };
        ConnectionConfig.Validate(account, password, _brand);
        return SwitchAsync(account, () => _vault.SavePassword(account.Id, password), token =>
            // Always a fresh arm: a connected account starts with trading off.
            _engine.Start(ConnectionConfig.Host(account, password, AccountsRoot, Book.EngineId, token, requireFreshArm: true, _brand)));
    }

    /// <summary>Makes a paper account the one in use. It starts with trading off, like any other.</summary>
    public async Task<TradingAccount> OpenPaperAsync(PaperAccount paper, IEnumerable<string> markets, long version, JsonObject settings, JsonArray rules, Func<string, Task<string>> answer)
    {
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            var account = TradingAccount.ForPaper(paper);
            await SwitchAsync(account, () => { }, token =>
                _engine.StartPaper(ConnectionConfig.PaperHost(account, AccountsRoot, Book.EngineId, token, markets, version, settings, rules), answer)).ConfigureAwait(false);
            _log.Report("paper.open", true, new Dictionary<string, string>());
            return account;
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            var safe = Safe(e);
            _log.Report("paper.open", false, new Dictionary<string, string>(), safe.Message);
            throw safe;
        }
        finally
        {
            _one.Release();
        }
    }

    /// <summary>
    /// The broker refused this login. The engine would go on trying the same
    /// password, so it is stopped, and nothing tries it again until a password
    /// is typed.
    /// </summary>
    public async Task LoginRefusedAsync(RunningEngine engine, string why)
    {
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            lock (_state)
            {
                if (!ReferenceEquals(_running, engine)) return;
                _running = null;
            }
            await Task.Run(_engine.Stop).ConfigureAwait(false);
            if (Book.Accounts.FirstOrDefault(a => a.Id == engine.AccountId) is { } account)
            {
                Book.Upsert(account with { Refused = _log.Scrubber.Clean(why).Trim() });
                SaveBook();
            }
        }
        finally
        {
            _one.Release();
            Changed?.Invoke();
        }
    }

    /// <summary>Stops the engine and leaves the account chosen: the member signed out, and a paper account is theirs alone.</summary>
    public async Task CloseEngineAsync()
    {
        await _one.WaitAsync().ConfigureAwait(false);
        try
        {
            await Task.Run(Stop).ConfigureAwait(false);
        }
        finally
        {
            _one.Release();
            Changed?.Invoke();
        }
    }

    private async Task SwitchAsync(TradingAccount account, Action save, Func<string, int> start)
    {
        lock (_state)
        {
            _running = null;
            _engineError = null;
            _starting = true;
        }
        Changed?.Invoke();
        try
        {
            await Task.Run(_engine.Stop).ConfigureAwait(false);
            save();
            Book.Upsert(account);
            Book.ActiveId = account.Id;
            SaveBook();

            var token = ConnectionConfig.NewToken();
            int port;
            try
            {
                port = await Task.Run(() => start(token)).ConfigureAwait(false);
            }
            catch (Exception e)
            {
                throw new InvalidOperationException("The connection on this PC could not start. " + SafeEngineText(e.Message));
            }
            if (port <= 0) throw new InvalidOperationException("The connection on this PC could not start. " + SafeEngineText(_engine.LastError()));
            lock (_state) _running = new RunningEngine(account.Id, account.MtLogin, port, token);
        }
        catch (Exception e)
        {
            lock (_state) _engineError = Safe(e).Message;
            throw;
        }
        finally
        {
            lock (_state) _starting = false;
            Changed?.Invoke();
        }
    }

    public void Rename(string id, string typed)
    {
        var renamed = Accounts.Rename(Book.Accounts, id, typed);
        Book.Accounts.Clear();
        Book.Accounts.AddRange(renamed);
        SaveBook();
        Changed?.Invoke();
    }

    /// <summary>
    /// Deletes the saved connection and its saved password from this PC. The
    /// broker account, its positions and its orders are not touched: nothing is
    /// sent to the broker.
    /// </summary>
    public void Remove(string id)
    {
        if (Book.ActiveId == id)
        {
            _engine.Stop();
            lock (_state)
            {
                _running = null;
                _engineError = null;
            }
        }
        _vault.Delete(id);
        Book.Remove(id);
        SaveBook();
        Changed?.Invoke();
    }

    /// <summary>Stops the engine (the app is closing). The saved accounts stay.</summary>
    public void Stop()
    {
        _engine.Stop();
        lock (_state) _running = null;
    }

    /// <summary>The same failure with nothing secret in its words, and no inner exception to carry any.</summary>
    private Exception Safe(Exception e)
    {
        var message = _log.Scrubber.Clean(e.Message);
        return message == e.Message && e.InnerException is null && e is InvalidOperationException ? e : new InvalidOperationException(message);
    }

    /// <summary>What the engine said, scrubbed; a message that still talks about a password is not repeated at all.</summary>
    private string SafeEngineText(string? text)
    {
        var clean = _log.Scrubber.Clean(text ?? "").Trim();
        if (clean.Length == 0) return "Try again.";
        if (clean.Contains("password", StringComparison.OrdinalIgnoreCase) || clean.Contains(SecretScrubber.Hidden, StringComparison.Ordinal))
            return "The engine refused its settings.";
        if (clean.Length > 300) clean = clean[..300] + "…";
        return clean.TrimEnd('.') + ".";
    }

    private AccountBook LoadBook()
    {
        try
        {
            return File.Exists(BookPath) ? AccountBook.FromJson(File.ReadAllText(BookPath)) : new AccountBook();
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            return new AccountBook();
        }
    }

    private void SaveBook()
    {
        Directory.CreateDirectory(_root);
        var temp = BookPath + ".tmp";
        File.WriteAllText(temp, Book.ToJson());
        File.Move(temp, BookPath, overwrite: true);
    }
}
