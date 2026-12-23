using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>The account an order was made on: its engine, how to reach it, and what it last reported.</summary>
internal sealed record Trading(TradingAccount Account, RunningEngine Engine, EngineClient Client, EngineSnapshot State);

/// <summary>
/// The user's own MT5 account on this PC: the brand sign-in, the saved
/// accounts, the one engine for the account in use, and what that engine
/// reports. Screens read from here; charts take the broker's candles and
/// prices from here while the account is connected, and the public feed
/// otherwise.
///
/// Every order and change goes through <see cref="SendAsync"/>, bound to the
/// account that was on screen when it was made: if another account is in use by
/// then, nothing is sent.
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
    private DateTime _engineSince = DateTime.MinValue;
    private bool _showsBroker;
    private string _source = "";
    private bool _started;
    private List<HubAccount> _brandAccounts = new();
    private int _brandAccountsAsk;
    private List<ArmedAccount> _armed = new();
    private List<PaperAccount> _papers = new();
    private PaperDesk? _paper;
    private long _paperVersion;
    private long _paperFor;
    private List<StopRule> _stopRules = new();
    private DateTime _nextRules = DateTime.MinValue;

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
        Orders = new OrderDesk(new HeldOrders(Path.Combine(_root, "orders")));
        Auth.StateChanged += () =>
        {
            // Signed in: ask the brand which MT5 accounts it already knows. Signed out: forget them.
            if (Auth.SignedIn)
            {
                _ = Task.Run(RefreshBrandAccountsAsync);
                _ = Task.Run(RefreshPapersAsync);
            }
            else
            {
                lock (_lock) { _brandAccounts = new List<HubAccount>(); _armed = new List<ArmedAccount>(); _papers = new List<PaperAccount>(); }
                // A paper account belongs to the member who signed in, not to this PC.
                if (Active is { Paper: true } && Connector.Running is not null) _ = Task.Run(Connector.CloseEngineAsync);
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

    /// <summary>One order or change at a time, and what became of it.</summary>
    public OrderDesk Orders { get; }

    /// <summary>The member's paper accounts, as the hub lists them.</summary>
    public IReadOnlyList<PaperAccount> Papers
    {
        get { lock (_lock) return _papers; }
    }

    public async Task RefreshPapersAsync()
    {
        if (Auth.State is not HubAuthState.SignedIn asked) return;
        try
        {
            TakePapers(await Hub.Paper.AccountsAsync().ConfigureAwait(false), asked.UserId);
        }
        catch (Exception e) when (e is HubError or InvalidOperationException)
        {
            // The last list stays; the next look replaces it.
        }
    }

    private void TakePapers(List<PaperAccount> list, long user)
    {
        if (Auth.State is not HubAuthState.SignedIn now || now.UserId != user) return;
        lock (_lock) _papers = list;
        // One deleted on another device, or another member's, is not offered here.
        foreach (var gone in Connector.Book.Accounts.Where(a => a.Paper && list.All(p => p.Id != a.PaperId)).ToList()) Connector.Remove(gone.Id);
        Changed?.Invoke();
    }

    public async Task<PaperAccount> AddPaperAsync(NewPaper account)
    {
        if (account.Problem is { } wrong) throw new InvalidOperationException(wrong);
        if (Auth.State is not HubAuthState.SignedIn member) throw new InvalidOperationException(AccountWords.NeedsSignIn(BrandName));
        var had = Papers.Select(p => p.Id).ToHashSet();
        var list = await Hub.Paper.CreateAsync(account).ConfigureAwait(false);
        TakePapers(list, member.UserId);
        return list.Where(p => !had.Contains(p.Id)).OrderByDescending(p => p.Id).FirstOrDefault() ?? throw new InvalidOperationException("The account was made, but it is not in the list yet. Look again in a moment.");
    }

    public async Task RenamePaperAsync(PaperAccount paper, string name)
    {
        await Hub.Paper.RenameAsync(paper.Id, name).ConfigureAwait(false);
        await RefreshPapersAsync().ConfigureAwait(false);
        Connector.Rename(TradingAccount.ForPaper(paper).Id, name);
    }

    public async Task EditPaperAsync(PaperAccount paper, NewPaper to, bool balance)
    {
        var body = to.Body();
        foreach (var fixedAtStart in new[] { "currency", "starting_balance" }) body.Remove(fixedAtStart);
        if (balance) body["balance"] = to.Balance;
        await Hub.AskAsync(HttpMethod.Patch, $"{PaperApi.Root}/{paper.Id}", body).ConfigureAwait(false);
        await RefreshPapersAsync().ConfigureAwait(false);
        Connector.Rename(TradingAccount.ForPaper(paper).Id, to.Name);
    }

    public async Task ResetPaperAsync(PaperAccount paper)
    {
        await Hub.Paper.ResetAsync(paper.Id).ConfigureAwait(false);
        await RefreshPapersAsync().ConfigureAwait(false);
    }

    public async Task DeletePaperAsync(PaperAccount paper)
    {
        await Hub.Paper.DeleteAsync(paper.Id).ConfigureAwait(false);
        await RefreshPapersAsync().ConfigureAwait(false);
    }

    /// <summary>Puts a paper account in use, with the rules and settings every device keeps for it.</summary>
    public async Task<TradingAccount> OpenPaperAsync(PaperAccount paper)
    {
        // Its own rules must be read first: without them the engine would run with none.
        var (version, settings, rules) = await Hub.Paper.ConfigAsync(paper.Id).ConfigureAwait(false);
        var desk = new PaperDesk(paper.Id, Hub.Paper, Hub.BarsAsync);
        await desk.AnswerAsync("{\"ask\":\"snapshot\"}").ConfigureAwait(false);
        lock (_lock)
        {
            _paper = desk;
            _paperVersion = version;
            _paperFor = paper.Id;
        }
        return await Connector.OpenPaperAsync(paper, desk.Markets, version, settings, rules, desk.AnswerAsync).ConfigureAwait(false);
    }

    /// <summary>The public feed's prices also move a paper account.</summary>
    public void OnPublicTick(Quote q)
    {
        PaperDesk? desk;
        lock (_lock) desk = _paper;
        if (desk is null || Active is not { Paper: true } || Connector.Running is null) return;
        desk.Price(q);
        NativeEngineHost.PaperTick(q);
    }

    /// <summary>After the settings or rules of a paper account change here, its other devices get them.</summary>
    private async Task SharePaperConfigAsync(Trading on)
    {
        long id, version;
        lock (_lock) (id, version) = (_paperFor, _paperVersion);
        if (!on.Account.Paper || on.Account.PaperId != id) return;
        var settings = await AskAsync(on, HttpMethod.Get, "/settings").ConfigureAwait(false);
        var book = await AskAsync(on, HttpMethod.Get, "/rulebook").ConfigureAwait(false);
        if (System.Text.Json.Nodes.JsonNode.Parse(settings.Body) is not System.Text.Json.Nodes.JsonObject s
            || PaperApi.Book(System.Text.Json.Nodes.JsonNode.Parse(book.Body)) is not { } b) return;
        s[ConnectionConfig.PendingRules] = b.Pending;
        await Hub.Paper.SaveConfigAsync(id, version, s, b.Rules).ConfigureAwait(false);
        lock (_lock) if (_paperFor == id) _paperVersion = version + 1;
    }

    /// <summary>The account on screen and its running engine, taken together. Null while it is not connected.</summary>
    public Trading? Now
    {
        get
        {
            lock (_lock)
            {
                return Active is { } a && _client is { } c && _clientFor is { } r && r.AccountId == a.Id && _snapshot is { } s && s.Login == a.MtLogin
                    ? new Trading(a, r, c, s) : null;
            }
        }
    }

    /// <summary>Whether <paramref name="on"/> is still the account in use, on the same engine.</summary>
    public bool Still(Trading on) => ReferenceEquals(Connector.Running, on.Engine) && Active?.Id == on.Account.Id;

    /// <summary>One question or change for the account's engine. Any answer comes back; no answer is an exception.</summary>
    public async Task<EngineAnswer> AskAsync(Trading on, HttpMethod method, string path, System.Text.Json.Nodes.JsonNode? body = null)
    {
        if (!Still(on)) throw new InvalidOperationException("The account in use changed. Nothing was changed.");
        var answer = await on.Client.AskAsync(method, path, body, _cts.Token).ConfigureAwait(false);
        if (path.StartsWith("/rulebook", StringComparison.Ordinal) && method != HttpMethod.Get)
        {
            _nextRules = DateTime.MinValue;
            Wake();
        }
        if (on.Account.Paper && method != HttpMethod.Get && answer.Status is >= 200 and < 300
            && (path == "/settings" || path.StartsWith("/rulebook/rules", StringComparison.Ordinal) || path.StartsWith("/rulebook/pending", StringComparison.Ordinal)))
        {
            try { await SharePaperConfigAsync(on).ConfigureAwait(false); }
            catch (Exception e) when (e is HubError or InvalidOperationException or System.Text.Json.JsonException or HttpRequestException)
            {
                Notice?.Invoke(e is HubError { Code: 409 }
                    ? "Saved here, but another device changed this account too. Open the account again to see its version."
                    : "Saved on this PC. Your other devices do not have it yet.");
            }
        }
        return answer;
    }

    /// <summary>
    /// The trader's own rule that asks for a stop on this market, or null. It
    /// only says so before an order is sent: the engine checks every rule itself.
    /// </summary>
    public string? StopRuleFor(string symbol)
    {
        lock (_lock) return StopRule.For(_stopRules, symbol);
    }

    private async Task ReadRulesAsync(EngineClient client, CancellationToken ct)
    {
        _nextRules = DateTime.UtcNow + TimeSpan.FromSeconds(30);
        var answer = await client.AskAsync(HttpMethod.Get, "/rulebook", null, ct).ConfigureAwait(false);
        if (answer.Status != 200) return;
        var rules = StopRule.Read(System.Text.Json.Nodes.JsonNode.Parse(answer.Body));
        lock (_lock) if (ReferenceEquals(client, _client)) _stopRules = rules;
    }

    /// <summary>Something the member should be told, whichever page they are on. Raised on a background thread.</summary>
    public event Action<string>? Notice;

    /// <summary>
    /// Sends an order or a change to the account it was made on. Refused here,
    /// before anything leaves, when another account is in use by now.
    /// </summary>
    public async Task<OrderOutcome> SendAsync(Trading on, HeldOrder order)
    {
        if (order.Account != on.Account.Id || !Still(on)) return new OrderOutcome(OrderState.Refused, "Not sent. The account in use changed. Look again and place it on the account you want.");
        if (on.Account.ViewOnly) return new OrderOutcome(OrderState.Refused, "Not sent. This account is view only.");
        var outcome = await Orders.SendAsync(order, (path, body) => PostAsync(on, path, body)).ConfigureAwait(false);
        Log.Report("order", outcome.State == OrderState.Placed, new Dictionary<string, string> { ["order.outcome"] = outcome.State.ToString() });
        Wake();
        Changed?.Invoke();
        return outcome;
    }

    private Task<EngineAnswer> PostAsync(Trading on, string path, System.Text.Json.Nodes.JsonObject body) =>
        Still(on) ? on.Client.AskAsync(HttpMethod.Post, path, body, _cts.Token) : throw new InvalidOperationException("The account in use changed.");

    /// <summary>What became of an unanswered request: reads the account and its recent deals, and sends nothing.</summary>
    public async Task<CheckResult> CheckAsync(Trading on)
    {
        try
        {
            var fresh = await on.Client.StateAsync(_cts.Token).ConfigureAwait(false);
            var deals = await AskAsync(on, HttpMethod.Get, $"/deals?from={DateTimeOffset.UtcNow.ToUnixTimeSeconds() - 3 * 86_400}&to={DateTimeOffset.UtcNow.ToUnixTimeSeconds() + 60}").ConfigureAwait(false);
            if (deals.Status != 200) return Orders.Look(on.Account.Id, null, Array.Empty<string>());
            var said = (fresh?.Positions.Select(p => p.Comment) ?? Array.Empty<string>()).Concat(fresh?.Orders.Select(o => o.Comment) ?? Array.Empty<string>()).ToList();
            if (System.Text.Json.Nodes.JsonNode.Parse(deals.Body) is { } node) Comments(node, said);
            var found = Orders.Look(on.Account.Id, fresh, said);
            Changed?.Invoke();
            return found;
        }
        catch (Exception e) when (e is not OperationCanceledException || !_cts.IsCancellationRequested)
        {
            return Orders.Look(on.Account.Id, null, Array.Empty<string>());
        }
    }

    private static void Comments(System.Text.Json.Nodes.JsonNode node, List<string> into)
    {
        switch (node)
        {
            case System.Text.Json.Nodes.JsonArray a:
                foreach (var x in a) if (x is not null) Comments(x, into);
                break;
            case System.Text.Json.Nodes.JsonObject o:
                foreach (var (key, x) in o)
                {
                    if (key == "comment" && x is System.Text.Json.Nodes.JsonValue v && v.TryGetValue<string>(out var s)) into.Add(s);
                    else if (x is System.Text.Json.Nodes.JsonObject or System.Text.Json.Nodes.JsonArray) Comments(x, into);
                }
                break;
        }
    }

    public async Task<OrderOutcome> AgainAsync(Trading on)
    {
        if (!Still(on)) return new OrderOutcome(OrderState.Unknown, "The account in use changed. Nothing was sent.");
        var outcome = await Orders.AgainAsync(on.Account.Id, (path, body) => PostAsync(on, path, body)).ConfigureAwait(false);
        Wake();
        Changed?.Invoke();
        return outcome;
    }

    /// <summary>The engine a paper account was switched on for. Once each: after that a stop is one somebody or some limit made.</summary>
    private RunningEngine? _paperOn;
    private int _paperTries;
    private string _paperTrouble = "";

    /// <summary>Whether orders can go to the account in use. A paper account that is only just opening is not called paused.</summary>
    public bool TradingOn => Now is { } on && (on.State.Armed || (on.Account.Paper && !ReferenceEquals(_paperOn, on.Engine)));

    /// <summary>Why a paper account could not be switched on as it opened, or empty.</summary>
    public string PaperTrouble => Now is { Account.Paper: true, State.Armed: false } ? _paperTrouble : "";

    /// <summary>Pretend money needs no arming (<see cref="Arming"/>). It acts on the engine it was given, so a switch meanwhile cannot arm another account.</summary>
    private async Task OpenPaperTradingAsync(RunningEngine running)
    {
        if (Now is not { } on || !ReferenceEquals(on.Engine, running)) return;
        if (on.Account.Paper && on.State.Armed) { _paperOn = running; _paperTrouble = ""; return; }
        if (!Arming.ByItself(on.Account, on.State, ReferenceEquals(_paperOn, running))) return;
        try
        {
            await ArmAsync(on).ConfigureAwait(false);
            (_paperOn, _paperTries, _paperTrouble) = (running, 0, "");
        }
        catch (Exception e) when (e is not OperationCanceledException || !_cts.IsCancellationRequested)
        {
            // An engine that is still starting may not answer the first time.
            if (++_paperTries < 3) return;
            (_paperOn, _paperTries, _paperTrouble) = (running, 0, e.Message);
        }
    }

    /// <summary>Turns trading on for the account on screen, after the member read what it means.</summary>
    public async Task ArmAsync(Trading on)
    {
        if (on.Account.ViewOnly) throw new InvalidOperationException("This account is view only. It cannot trade.");
        var a = await AskAsync(on, HttpMethod.Post, "/arm", new System.Text.Json.Nodes.JsonObject { ["warning_read"] = true, ["real_account"] = on.Account.RealMoney }).ConfigureAwait(false);
        Log.Report("trading.on", a.Status is >= 200 and < 300, new Dictionary<string, string> { ["http.status_code"] = a.Status.ToString() });
        Wake();
        if (a.Status is < 200 or >= 300) throw new InvalidOperationException(EngineWords.Refusal(a));
    }

    public async Task DisarmHereAsync(Trading on)
    {
        var a = await AskAsync(on, HttpMethod.Post, "/disarm", new System.Text.Json.Nodes.JsonObject()).ConfigureAwait(false);
        Log.Report("trading.off", a.Status is >= 200 and < 300, new Dictionary<string, string> { ["http.status_code"] = a.Status.ToString() });
        Wake();
        if (a.Status is < 200 or >= 300) throw new InvalidOperationException(EngineWords.Refusal(a));
    }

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
            if (account.Refused.Length > 0 && !Connector.Starting)
                return new AccountStatus(Link.Down, "Broker login failed", $"{account.Refused.TrimEnd('.')}. It is not tried again until you type the password.");
            if (account.Paper && !Auth.SignedIn) return new AccountStatus(Link.Down, "Signed out", "Sign in to use your paper account.");
            var status = AccountWords.Status(
                connected: s is not null, brokerUp: s?.TransportUp == true,
                balance: s?.Balance ?? 0, currency: s?.Currency ?? "",
                brokerMessage: s?.BrokerError, sessionError: sessionError,
                engineError: Connector.EngineError, engineRunning: running is not null || Connector.Starting || s is not null,
                expectedLogin: account.MtLogin, engineLogin: s?.Login ?? 0);
            return account.Paper && status.Link != Link.Connected
                ? new AccountStatus(status.Link, status.Link == Link.Connecting ? "Opening your paper account…" : status.Title, s?.BrokerError ?? Connector.EngineError ?? sessionError ?? "")
                : status with { Armed = status.Link == Link.Connected && s?.Armed == true };
        }
    }

    /// <summary>Starts watching the engine, and connects the account in use again when its password is saved.</summary>
    public void Start()
    {
        if (_started) return;
        _started = true;
        _ = Task.Run(() => RunAsync(_cts.Token));
        _ = Task.Run(StartSavedAsync);
        _ = Task.Run(RefreshBrandAccountsAsync);
    }

    private async Task StartSavedAsync()
    {
        if (Active is not { Paper: true } account)
        {
            await Connector.StartSavedAsync().ConfigureAwait(false);
            await RefreshPapersAsync().ConfigureAwait(false);
            return;
        }
        await RefreshPapersAsync().ConfigureAwait(false);
        if (Papers.FirstOrDefault(p => p.Id == account.PaperId) is not { } paper) return;
        try { await OpenPaperAsync(paper).ConfigureAwait(false); }
        catch (Exception e) when (e is HubError or InvalidOperationException) { Changed?.Invoke(); }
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
    public async Task<List<Bar>> GetBarsAsync(string symbol, string timeframe, int count)
    {
        EngineClient? client;
        lock (_lock) client = _client;
        if (client is null) throw new InvalidOperationException("No account is connected.");
        try { return await client.BarsAsync(symbol, timeframe, count, _cts.Token).ConfigureAwait(false); }
        // A store that does not go back that far still has the latest.
        catch (System.Net.Http.HttpRequestException e) when (e.StatusCode is not null && count > 500) { return await client.BarsAsync(symbol, timeframe, 500, _cts.Token).ConfigureAwait(false); }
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
                        _engineSince = DateTime.UtcNow;
                        _stopRules = new List<StopRule>();
                    }
                    _nextRules = DateTime.MinValue;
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
                        if (running is not null) await OpenPaperTradingAsync(running).ConfigureAwait(false);
                        if (running is not null && snapshot is { TransportUp: false, BrokerError: { } said } && said.Contains("login refused", StringComparison.OrdinalIgnoreCase))
                            await Connector.LoginRefusedAsync(running, said).ConfigureAwait(false);
                    }
                    catch (Exception e) when (e is not OperationCanceledException || !ct.IsCancellationRequested)
                    {
                        lock (_lock)
                        {
                            _snapshot = null;
                            // It takes a few seconds to start; only after that is silence a fault.
                            _sessionError = DateTime.UtcNow - _engineSince > TimeSpan.FromSeconds(10) ? "The connection on this PC is not answering" : null;
                        }
                    }

                    if (DateTime.UtcNow >= _nextRules)
                    {
                        try { await ReadRulesAsync(current, ct).ConfigureAwait(false); }
                        catch (Exception e) when (e is not OperationCanceledException || !ct.IsCancellationRequested)
                        {
                            // The engine still checks every rule; this only says so sooner.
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
