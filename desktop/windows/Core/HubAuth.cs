using System.Text.Json;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// A refusal or failure from the hub: the HTTP status and the hub's own
/// sentence. <see cref="Code"/> 0 means the hub was not reached.
/// </summary>
public sealed class HubError : IOException
{
    public HubError(int code, string error) : base(error)
    {
        Code = code;
        Error = error;
    }

    public int Code { get; }
    public string Error { get; }
    public bool Unauthorized => Code == 401;
    public bool Forbidden => Code == 403;

    public static HubError SignedOut(string reason) => new(401, reason);
}

public sealed record HubUser(long Id, string TenantId, string Email, string Name);

/// <summary>What a sign-in or a refresh returns.</summary>
public sealed record HubTokens(string AccessToken, long AccessExpiresIn, string RefreshToken, long RefreshExpiresIn, HubUser User)
{
    public static HubTokens Parse(JsonElement root)
    {
        try
        {
            var user = root.GetProperty("user");
            return new HubTokens(
                root.GetProperty("access_token").GetString() ?? throw new FormatException(),
                root.GetProperty("access_expires_in").GetInt64(),
                root.GetProperty("refresh_token").GetString() ?? throw new FormatException(),
                root.GetProperty("refresh_expires_in").GetInt64(),
                new HubUser(
                    user.GetProperty("id").GetInt64(),
                    user.TryGetProperty("tenant_id", out var t) ? t.GetString() ?? "" : "",
                    user.TryGetProperty("email", out var e) ? e.GetString() ?? "" : "",
                    user.TryGetProperty("name", out var n) ? n.GetString() ?? "" : ""));
        }
        catch (Exception x) when (x is KeyNotFoundException or InvalidOperationException or FormatException)
        {
            throw new HubError(0, "the server's answer was not a sign-in");
        }
    }
}

/// <summary>What survives a restart: the refresh token and who it belongs to. Never the access token.</summary>
/// <param name="PendingAttemptId">The idempotency key of a refresh of this token that is under way; cleared once rotated.</param>
public sealed record StoredSession(
    string RefreshToken, long RefreshExpiresAtMs, long UserId, string Email, string Name, string Tenant, string PendingAttemptId = "");

/// <summary>Where the refresh token lives: a file under Windows data protection on this PC, a field in tests.</summary>
public interface IHubTokenStore
{
    StoredSession? Load();

    /// <summary>Must be durable when it returns: the old refresh token is already spent.</summary>
    void Save(StoredSession session);

    void Clear();
}

public abstract record HubAuthState
{
    public sealed record SignedOut : HubAuthState;

    public sealed record SignedIn(long UserId, string Email, string Name) : HubAuthState;

    /// <summary>The hub ended the session (signed out elsewhere, disabled, or the token was reused).</summary>
    public sealed record Ended(string Reason) : HubAuthState;
}

/// <summary>
/// The one holder of the brand session in this app. A port of the Android
/// app's hub/HubAuth.kt.
///
/// Refresh tokens work once, and presenting a spent one revokes the whole
/// session. So refreshing is single-flight: callers that find the access token
/// stale at the same moment share one refresh, and <see cref="ForceRefreshAsync"/>
/// refreshes only if nobody has since. Each refresh carries an attempt id that
/// is saved before the hub is called, so an answer lost on the way back is
/// retried as the same attempt instead of looking like a reused token.
/// </summary>
public sealed class HubAuth
{
    /// <summary>Refresh this long before the access token expires.</summary>
    public const long MarginMs = 60_000;

    private readonly IHubTokenStore _store;
    private readonly Func<string, string, Task<HubTokens>> _refresher;
    private readonly Func<long> _now;
    private readonly SemaphoreSlim _mutex = new(1, 1);
    private readonly object _authority = new();
    private string? _memberTenant;
    private string? _access;
    private long _accessExpiresAtMs;
    private long _generation;
    private HubAuthState _state;

    /// <param name="refresher">Calls the hub: (refresh token, attempt id) to new tokens.</param>
    public HubAuth(IHubTokenStore store, Func<string, string, Task<HubTokens>> refresher, Func<long>? now = null)
    {
        _store = store;
        _refresher = refresher;
        _now = now ?? (() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
        _state = store.Load() is { } s ? new HubAuthState.SignedIn(s.UserId, s.Email, s.Name) : new HubAuthState.SignedOut();
    }

    public HubAuthState State
    {
        get { lock (_authority) return _state; }
    }

    /// <summary>The state changed. May be raised on any thread.</summary>
    public event Action? StateChanged;

    public bool SignedIn => State is HubAuthState.SignedIn;

    /// <summary>After a sign-in: keep the refresh token durably, then the access token in memory.</summary>
    public void Accept(HubTokens tokens, string tenant)
    {
        lock (_authority)
        {
            _generation++;
            Install(tokens, tenant);
        }
        StateChanged?.Invoke();
    }

    private void Install(HubTokens tokens, string tenant)
    {
        var at = _now();
        _store.Save(new StoredSession(tokens.RefreshToken, at + tokens.RefreshExpiresIn * 1000, tokens.User.Id, tokens.User.Email, tokens.User.Name, tenant));
        _memberTenant = tokens.User.TenantId;
        _access = tokens.AccessToken;
        _accessExpiresAtMs = at + tokens.AccessExpiresIn * 1000;
        _state = new HubAuthState.SignedIn(tokens.User.Id, tokens.User.Email, tokens.User.Name);
    }

    private string? FreshAccess()
    {
        lock (_authority) return _access is not null && _now() < _accessExpiresAtMs - MarginMs ? _access : null;
    }

    /// <summary>A current access token, refreshed first when it is close to expiring.</summary>
    public async Task<string> AccessTokenAsync()
    {
        if (FreshAccess() is { } ready) return ready;
        await _mutex.WaitAsync().ConfigureAwait(false);
        try
        {
            return FreshAccess() ?? await RefreshLockedAsync().ConfigureAwait(false);
        }
        finally
        {
            _mutex.Release();
        }
    }

    /// <summary>The hub refused <paramref name="stale"/>. Refresh, unless another caller already replaced it: then use theirs.</summary>
    public async Task<string> ForceRefreshAsync(string stale)
    {
        await _mutex.WaitAsync().ConfigureAwait(false);
        try
        {
            var current = FreshAccess();
            return current is not null && current != stale ? current : await RefreshLockedAsync().ConfigureAwait(false);
        }
        finally
        {
            _mutex.Release();
        }
    }

    private async Task<string> RefreshLockedAsync()
    {
        StoredSession session;
        long generation;
        string? memberTenant;
        try
        {
            lock (_authority)
            {
                var loaded = _store.Load();
                if (loaded is null)
                {
                    _state = new HubAuthState.SignedOut();
                    throw HubError.SignedOut("Sign in to use your account");
                }
                if (loaded.RefreshExpiresAtMs <= _now()) throw End("Your session has expired. Sign in again.");
                // Save a stable attempt id for this refresh token before calling the hub.
                session = loaded.PendingAttemptId.Length > 0 ? loaded : loaded with { PendingAttemptId = Guid.NewGuid().ToString() };
                if (!ReferenceEquals(session, loaded)) _store.Save(session);
                generation = _generation;
                memberTenant = _memberTenant;
            }
        }
        catch (HubError)
        {
            StateChanged?.Invoke();
            throw;
        }

        // The session this refresh began under is still the one on this PC.
        bool StillOurs()
        {
            var current = _store.Load();
            return _generation == generation && current is not null && current.RefreshToken == session.RefreshToken && current.UserId == session.UserId;
        }

        HubTokens tokens;
        try
        {
            tokens = await _refresher(session.RefreshToken, session.PendingAttemptId).ConfigureAwait(false);
        }
        catch (HubError failure)
        {
            HubError thrown = failure;
            lock (_authority)
            {
                if (!StillOurs()) thrown = HubError.SignedOut("The session changed. Try again.");
                else if (failure.Code == 401) thrown = End("Your session ended. Sign in again.");
            }
            StateChanged?.Invoke();
            throw thrown;
        }

        HubError? refused = null;
        lock (_authority)
        {
            if (!StillOurs()) refused = HubError.SignedOut("The session changed. Try again.");
            else if (tokens.User.Id != session.UserId || (memberTenant is not null && tokens.User.TenantId != memberTenant))
                refused = End("The member account changed. Sign in again.");
            else Install(tokens, session.Tenant);
        }
        StateChanged?.Invoke();
        if (refused is not null) throw refused;
        return tokens.AccessToken;
    }

    /// <summary>Forgets the session and returns the error to throw. Call under the authority lock.</summary>
    private HubError End(string reason)
    {
        _generation++;
        _store.Clear();
        _memberTenant = null;
        _access = null;
        _accessExpiresAtMs = 0;
        _state = new HubAuthState.Ended(reason);
        return HubError.SignedOut(reason);
    }

    /// <summary>Forget the session on this PC. The caller also tells the hub (/v1/auth/logout).</summary>
    public void SignOut()
    {
        lock (_authority)
        {
            _generation++;
            _store.Clear();
            _memberTenant = null;
            _access = null;
            _accessExpiresAtMs = 0;
            _state = new HubAuthState.SignedOut();
        }
        StateChanged?.Invoke();
    }

    /// <summary>The refresh token, for /v1/auth/logout.</summary>
    public string? RefreshTokenForLogout() => _store.Load()?.RefreshToken;
}
