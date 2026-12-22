using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// The user's own MT5 account on this PC: the brand sign-in, the saved
/// accounts, the one engine for the account in use, and what that engine
/// reports. Screens read from here; charts take the broker's candles and
/// prices from here while the account is connected, and the public feed
/// otherwise.
///
/// Read-only: it can start and stop the engine and read from it. It cannot arm
/// it and has no call that places, changes or closes an order.
/// </summary>
internal sealed class AccountService : IDisposable
{
    private static readonly TimeSpan PollEvery = TimeSpan.FromSeconds(1);
    private static readonly TimeSpan WatchEvery = TimeSpan.FromSeconds(20);
    private const long LogLimitBytes = 1_000_000;

    private readonly CancellationTokenSource _cts = new();
    private readonly SemaphoreSlim _wake = new(0, 1);
    private readonly object _lock = new();
    private readonly object _logLock = new();
    private readonly List<Func<string>> _watchers = new();
    private readonly string _root;
    private readonly HubClient _open;
    private EngineClient? _client;
    private RunningEngine? _clientFor;
    private CancellationTokenSource? _ticksCts;
    private EngineSnapshot? _snapshot;
    private string? _sessionError;
    private bool _showsBroker;
    private string _source = "";
    private bool _started;
    private List<HubAccount> _brandAccounts = new();
    private int _brandAccountsAsk;
    private List<ArmedAccount> _armed = new();

    public AccountService(DesktopBrand brand)
    {
        BrandName = brand.Name;
        Tenant = HubAddress.Tenant(brand.HubTenant, brand.Id);
        // The brand's own folder; KEDGE_DESKTOP_DATA points a test run at a folder of its own.
        var custom = Environment.GetEnvironmentVariable("KEDGE_DESKTOP_DATA");
        _root = string.IsNullOrWhiteSpace(custom)
            ? BrandThemeService.DataFolder(brand)
            : custom;
        var protector = new DpapiProtector();
        var agent = $"KedgeDesktop/{(string.IsNullOrWhiteSpace(brand.AppVersion) ? "1.0" : brand.AppVersion)}";
        var hubUrl = HubAddress.BaseUrl(brand.HubUrl);
        _open = new HubClient(hubUrl, userAgent: agent);
        Auth = new HubAuth(new HubTokenFileStore(Path.Combine(_root, "vault", "hub-session.bin"), protector), _open.RefreshAsync);
        Hub = new HubClient(hubUrl, auth: Auth, userAgent: agent);
        Log = new ConnectLog(WriteLog);
        Connector = new AccountConnector(_root, new AccountVault(Path.Combine(_root, "vault"), protector), new NativeEngineHost(), Log, BrandName);
        Connector.Changed += OnConnectorChanged;
        Auth.StateChanged += () =>
        {
            // Signed in: ask the brand which MT5 accounts it already knows. Signed out: forget them.
            if (Auth.SignedIn) _ = Task.Run(RefreshBrandAccountsAsync);
            else
            {
                lock (_lock) { _brandAccounts = new List<HubAccount>(); _armed = new List<ArmedAccount>(); }
            }
            Changed?.Invoke();
        };
    }

    /// <summary>What trades for the member now, on any of their devices.</summary>
    public IReadOnlyList<ArmedAccount> Armed
    {
        get { lock (_lock) return _armed; }
    }

    /// <summary>Keeps the last answer when the hub cannot be reached.</summary>
    public async Task RefreshArmedAsync()
    {
        if (Auth.State is not HubAuthState.SignedIn asked) return;
        try
        {
            var list = await Hub.ArmedAccountsAsync().ConfigureAwait(false);
            if (Auth.State is not HubAuthState.SignedIn now || now.UserId != asked.UserId) return;
            lock (_lock)
            {
                if (_armed.SequenceEqual(list)) return;
                _armed = list;
            }
            Changed?.Invoke();
        }
        catch (Exception e) when (e is HubError or InvalidOperationException or System.Text.Json.JsonException)
        {
            // The next look replaces it.
        }
    }

    public async Task DisarmAsync(ArmedAccount account)
    {
        await Hub.DisarmAsync(account).ConfigureAwait(false);
        await RefreshArmedAsync().ConfigureAwait(false);
    }

    /// <summary>The member's MT5 accounts as the brand's hub lists them (login, server, mode: never a password).</summary>
    public IReadOnlyList<HubAccount> BrandAccounts
    {
        get { lock (_lock) return _brandAccounts; }
    }

    /// <summary>Asks the hub for the member's registered MT5 accounts. Quietly keeps the last answer when the hub cannot be reached.</summary>
    public async Task RefreshBrandAccountsAsync()
    {
        if (!Auth.SignedIn) return;
        var ask = Interlocked.Increment(ref _brandAccountsAsk);
        try
        {
            var list = await Hub.AccountsAsync().ConfigureAwait(false);
            if (ask != Volatile.Read(ref _brandAccountsAsk) || !Auth.SignedIn) return;
            lock (_lock) _brandAccounts = list;
            Changed?.Invoke();
        }
        catch (Exception e) when (e is HubError or InvalidOperationException)
        {
            Log.Report("hub.accounts", false, new Dictionary<string, string> { ["http.status_code"] = ((e as HubError)?.Code ?? 0).ToString() }, e.Message);
        }
    }

    public string BrandName { get; }
    public string Tenant { get; }
    public HubAuth Auth { get; }
    public HubClient Hub { get; }
    public ConnectLog Log { get; }
    public AccountConnector Connector { get; }

    /// <summary>Something an account screen shows changed. Raised on a background thread.</summary>
    public event Action? Changed;

    /// <summary>Charts must reload: the broker's prices came or went, or the account changed. Raised on a background thread.</summary>
    public event Action? SourceChanged;

    /// <summary>A live price from the broker, under the broker's own symbol name. Raised on a background thread.</summary>
    public event Action<Quote>? Tick;

    public TradingAccount? Active => Connector.Book.Active;

    /// <summary>What the engine last reported, or null while none is answering.</summary>
    public EngineSnapshot? Snapshot
    {
        get { lock (_lock) return _snapshot; }
    }

    /// <summary>The engine is logged in to the broker on the account in use: screens show the broker's own figures and prices.</summary>
    public bool ShowsBroker
    {
        get { lock (_lock) return _showsBroker; }
    }

    /// <summary>The account card's status for the account in use, or null when there is none.</summary>
    public AccountStatus? Status
    {
        get
        {
            var account = Active;
            if (account is null) return null;
            EngineSnapshot? s;
            string? sessionError;
            lock (_lock)
            {
                s = _snapshot;
                sessionError = _sessionError;
            }
            var running = Connector.Running;
            return AccountWords.Status(
                connected: s is not null, brokerUp: s?.TransportUp == true,
                balance: s?.Balance ?? 0, currency: s?.Currency ?? "",
                brokerMessage: s?.BrokerError, sessionError: sessionError,
                engineError: Connector.EngineError, engineRunning: running is not null || Connector.Starting || s is not null,
                expectedLogin: account.MtLogin, engineLogin: s?.Login ?? 0);
        }
    }

    /// <summary>Starts watching the engine, and connects the account in use again when its password is saved.</summary>
    public void Start()
    {
        if (_started) return;
        _started = true;
        _ = Task.Run(() => RunAsync(_cts.Token));
        _ = Task.Run(Connector.StartSavedAsync);
        _ = Task.Run(RefreshBrandAccountsAsync);
    }

    // ── Brand sign-in ───────────────────────────────────────────────────────

    /// <summary>Signs in to the brand. The result has tokens (signed in) or a challenge (a code is still needed).</summary>
    public async Task<HubChallenge?> SignInAsync(string email, string password)
    {
        // The brand password is scrubbed from logs like any other secret.
        Log.Scrubber.Add(password);
        try
        {
            // Not the PC's name: the hub only needs to know what kind of device this session is on.
            var result = await _open.LoginAsync(Tenant, email, password, "Windows desktop").ConfigureAwait(false);
            if (result.Tokens is { } tokens) Auth.Accept(tokens, Tenant);
            Log.Report("hub.sign_in", true, new Dictionary<string, string> { ["hub.tenant"] = Tenant, ["hub.second_step"] = result.Challenge is null ? "false" : "true" });
            return result.Challenge;
        }
        catch (Exception e)
        {
            Log.Report("hub.sign_in", false, new Dictionary<string, string> { ["hub.tenant"] = Tenant, ["http.status_code"] = ((e as HubError)?.Code ?? 0).ToString() }, e.Message);
            throw;
        }
    }

    public async Task AnswerAsync(HubChallenge challenge, string method, string code)
    {
        var tokens = await _open.AnswerAsync(challenge, method, code).ConfigureAwait(false);
        Auth.Accept(tokens, Tenant);
        Log.Report("hub.sign_in.second_step", true, new Dictionary<string, string> { ["hub.method"] = method });
    }

    public async Task RegisterAsync(string name, string email, string password)
    {
        Log.Scrubber.Add(password);
        Auth.Accept(await _open.RegisterAsync(Tenant, name, email, password, "Windows desktop").ConfigureAwait(false), Tenant);
    }

    public Task ForgotPasswordAsync(string email) => _open.ForgotAsync(Tenant, email);

    public Task ResetPasswordAsync(string email, string code, string password)
    {
        Log.Scrubber.Add(password);
        return _open.ResetAsync(Tenant, email, code, password);
    }

    public Task EmailCodeAsync(HubChallenge challenge) => _open.EmailSignInCodeAsync(challenge);

    /// <summary>Signs out of the brand on this PC. Saved MT5 accounts keep working.</summary>
    public async Task SignOutAsync()
    {
        var refresh = Auth.RefreshTokenForLogout();
        Auth.SignOut();
        if (string.IsNullOrEmpty(refresh)) return;
        try
        {
            await _open.LogoutAsync(refresh).ConfigureAwait(false);
        }
        catch (HubError)
        {
            // Signed out here either way; the hub's copy expires on its own.
        }
    }

    // ── Accounts ────────────────────────────────────────────────────────────

    public Task<TradingAccount> ConnectNewAsync(long login, string server, string password, string name, bool viewOnly, string broker = "") =>
        Connector.ConnectNewAsync(Hub, login, server, password, name, viewOnly, broker);

    public Task<TradingAccount> LogInAsync(TradingAccount account, string typedPassword) =>
        Connector.LogInAsync(Hub, account, typedPassword);

    public void Rename(string id, string typed) => Connector.Rename(id, typed);

    public void Remove(string id) => Connector.Remove(id);

    // ── What charts read ────────────────────────────────────────────────────

    /// <summary>The broker's candles for a chart market. Throws when the engine is not running or cannot answer.</summary>
    public Task<List<Bar>> GetBarsAsync(string symbol, string timeframe, int count)
    {
        EngineClient? client;
        lock (_lock) client = _client;
        if (client is null) throw new InvalidOperationException("No account is connected.");
        return client.BarsAsync(symbol, timeframe, count, _cts.Token);
    }

    public Quote? LatestQuote(string chartSymbol) => ShowsBroker ? Snapshot?.QuoteFor(chartSymbol) : null;

    public int? DigitsFor(string chartSymbol) => ShowsBroker ? Snapshot?.DigitsFor(chartSymbol) : null;

    /// <summary>A chart on screen: the engine streams its market while it is registered.</summary>
    public IDisposable Watch(Func<string> symbol)
    {
        lock (_lock) _watchers.Add(symbol);
        Wake();
        return new Unwatch(this, symbol);
    }

    private sealed class Unwatch : IDisposable
    {
        private readonly AccountService _owner;
        private readonly Func<string> _symbol;

        public Unwatch(AccountService owner, Func<string> symbol)
        {
            _owner = owner;
            _symbol = symbol;
        }

        public void Dispose()
        {
            lock (_owner._lock) _owner._watchers.Remove(_symbol);
        }
    }

    // ── The loop that follows the engine ────────────────────────────────────

    private void OnConnectorChanged()
    {
        Wake();
        Changed?.Invoke();
    }

    private void Wake()
    {
        try
        {
            if (_wake.CurrentCount == 0) _wake.Release();
        }
        catch (SemaphoreFullException)
        {
            // Already woken.
        }
    }

    private async Task RunAsync(CancellationToken ct)
    {
        var nextWatch = DateTime.MinValue;
        var watched = "";
        while (!ct.IsCancellationRequested)
        {
            try
            {
                var running = Connector.Running;
                if (!ReferenceEquals(running, _clientFor))
                {
                    // Another engine (another account, or a fresh login), or none: nothing from the old one is kept.
                    _ticksCts?.Cancel();
                    _ticksCts = null;
                    EngineClient? old;
                    lock (_lock)
                    {
                        old = _client;
                        _client = running is null ? null : new EngineClient(running);
                        _clientFor = running;
                        _snapshot = null;
                        _sessionError = null;
                    }
                    old?.Dispose();
                    nextWatch = DateTime.MinValue;
                    if (running is not null)
                    {
                        _ticksCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
                        var client = _client!;
                        var token = _ticksCts.Token;
                        _ = Task.Run(() => FollowTicksAsync(client, token));
                    }
                }

                var current = _client;
                if (current is not null)
                {
                    try
                    {
                        var snapshot = await current.StateAsync(ct).ConfigureAwait(false);
                        lock (_lock)
                        {
                            _snapshot = snapshot ?? _snapshot;
                            _sessionError = null;
                        }
                    }
                    catch (Exception e) when (e is not OperationCanceledException || !ct.IsCancellationRequested)
                    {
                        lock (_lock)
                        {
                            _snapshot = null;
                            _sessionError = "The connection on this PC is not answering";
                        }
                    }

                    List<string> symbols;
                    lock (_lock) symbols = _watchers.Select(w => w()).Where(s => s.Length > 0).Distinct().ToList();
                    var key = string.Join(",", symbols);
                    if (symbols.Count > 0 && (DateTime.UtcNow >= nextWatch || key != watched))
                    {
                        try
                        {
                            await current.WatchAsync(symbols, ct).ConfigureAwait(false);
                            watched = key;
                            nextWatch = DateTime.UtcNow + WatchEvery;
                        }
                        catch (Exception e) when (e is not OperationCanceledException || !ct.IsCancellationRequested)
                        {
                            // Asked again on the next turn.
                        }
                    }
                }

                // Whose prices the charts should be showing: the account in use, logged in at its broker, or the public feed.
                var account = Active;
                bool shows;
                lock (_lock)
                {
                    shows = account is not null && _clientFor is not null && _clientFor.AccountId == account.Id
                            && AccountView.ShowsBroker(_snapshot, account.MtLogin);
                    _showsBroker = shows;
                }
                var source = shows ? account!.Id : "";
                if (source != _source)
                {
                    _source = source;
                    Log.Report("mt5.prices", true, new Dictionary<string, string> { ["source"] = shows ? "broker" : "public" });
                    SourceChanged?.Invoke();
                    Changed?.Invoke();
                }
                // While an engine runs its figures move every turn; with none there is nothing new to draw.
                else if (current is not null) Changed?.Invoke();
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                return;
            }
            catch (Exception)
            {
                // One bad turn never stops the loop.
            }

            try
            {
                await _wake.WaitAsync(PollEvery, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                return;
            }
        }
    }

    private async Task FollowTicksAsync(EngineClient client, CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            try
            {
                await client.FollowTicksAsync(q => Tick?.Invoke(q), ct).ConfigureAwait(false);
            }
            catch (Exception)
            {
                // The engine is starting, stopping or restarting: try again shortly.
            }
            try
            {
                await Task.Delay(TimeSpan.FromSeconds(2), ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                return;
            }
        }
    }

    /// <summary>logs\connect.log: already scrubbed of every password by <see cref="ConnectLog"/>.</summary>
    private void WriteLog(string line)
    {
        lock (_logLock)
        {
            var directory = Path.Combine(_root, "logs");
            Directory.CreateDirectory(directory);
            var path = Path.Combine(directory, "connect.log");
            var file = new FileInfo(path);
            if (file.Exists && file.Length > LogLimitBytes) File.Move(path, path + ".1", overwrite: true);
            File.AppendAllText(path, line + Environment.NewLine);
        }
    }

    /// <summary>The app is closing: stop following, and stop the engine. The saved accounts stay.</summary>
    public void Dispose()
    {
        if (_cts.IsCancellationRequested) return;
        _cts.Cancel();
        _ticksCts?.Cancel();
        Connector.Changed -= OnConnectorChanged;
        try
        {
            Connector.Stop();
        }
        catch (Exception)
        {
            // Closing anyway.
        }
        lock (_lock)
        {
            _client?.Dispose();
            _client = null;
        }
    }
}
