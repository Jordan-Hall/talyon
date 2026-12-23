using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One of the signed-in user's MT5 accounts as the hub lists it (GET /v1/accounts).</summary>
public sealed record HubAccount(long Id, long Login, string Server, string Broker = "", string Mode = "real");

/// <summary>
/// POST /v1/accounts. Exactly these four fields: the hub refuses a body with
/// any key that looks like a password, and this type cannot carry one.
/// </summary>
public sealed record NewHubAccount(long Login, string Server, string Broker = "", string Mode = "real");

/// <summary>A password accepted and a second factor owed.</summary>
/// <param name="Methods">"totp", "email", "recovery": what this account can answer with.</param>
public sealed record HubChallenge(string Token, IReadOnlyList<string> Methods, long ExpiresIn = 600);

/// <summary>What a sign-in came to: tokens, or a code still needed.</summary>
public sealed record HubSignIn(HubTokens? Tokens, HubChallenge? Challenge);

/// <summary>The hub calls that connecting an MT5 account needs.</summary>
public interface IHubAccounts
{
    bool SignedIn { get; }
    Task<List<HubAccount>> AccountsAsync();
    Task<HubAccount> AddAccountAsync(NewHubAccount account);

    /// <summary>The native connection bundle for one of your accounts, as text for <see cref="ConnectionConfig.ImportNative"/>.</summary>
    Task<string> NativeProfileAsync(long accountId);

    /// <summary>MT5 servers by broker or server name, best match first. Blank: only the brokers to offer first.</summary>
    Task<Mt5Search> SearchMt5ServersAsync(string query);
}

/// <summary>An account one of the member's devices trades now.</summary>
public sealed record ArmedAccount(long Login, string Server, string DeviceName, bool Disarming)
{
    private string Where => DeviceName.Length > 0 ? DeviceName : "another device";

    public string Words => Disarming
        ? $"Waiting for {Where} to disarm. If it takes over two minutes, that device is offline or needs the latest app."
        : $"Armed on {Where}. Disarming leaves stops at the broker in place.";
}

/// <summary>Where the brand's hub is and which tenant signs in: chosen as the Android app chooses them.</summary>
public static class HubAddress
{
    /// <summary>The hub every brand uses unless a build names another (Android: BuildConfig.HUB_URL; web: DEFAULT_HUB_ORIGIN).</summary>
    public const string Default = "https://api.talyon.example";

    public static string BaseUrl(string? brandHubUrl) =>
        string.IsNullOrWhiteSpace(brandHubUrl) ? Default : brandHubUrl.Trim().TrimEnd('/');

    /// <summary>The brand's tenant on the hub: its hubTenant, or its id when it names none.</summary>
    public static string Tenant(string? brandTenant, string brandId) =>
        string.IsNullOrWhiteSpace(brandTenant) ? brandId.Trim() : brandTenant.Trim();
}

/// <summary>Hub failures, said plainly: what failed and what to do.</summary>
public static class HubWords
{
    public static string Error(Exception e, string brand) => e switch
    {
        HubError { Code: 0 } => $"Cannot reach {brand}. Check your connection and try again.",
        HubError { Error: "password_change_required" } => "Choose your own password first: open Settings, then Sign-in and security.",
        HubError { Forbidden: true } h => $"Not allowed: {Capital(h.Error)}.",
        HubError h => Capital(h.Error).TrimEnd('.') + ".",
        _ => $"Something went wrong talking to {brand}.",
    };

    private static string Capital(string s) => s.Length == 0 ? s : char.ToUpperInvariant(s[0]) + s[1..];
}

/// <summary>
/// gd-hub over HTTPS: the brand sign-in, and the three calls that connect an
/// MT5 account. Public calls need no <see cref="HubAuth"/>; signed-in calls take
/// the access token from it and, on a 401, refresh once and try again.
/// Nothing here can carry an MT5 password.
/// </summary>
public sealed class HubClient : IHubAccounts
{
    private readonly HttpClient _http;
    private readonly HubAuth? _auth;

    public HubClient(string baseUrl, HttpMessageHandler? handler = null, HubAuth? auth = null, string userAgent = "KedgeDesktop/1.0")
    {
        Base = baseUrl.Trim().TrimEnd('/');
        _auth = auth;
        _http = handler is null ? new HttpClient() : new HttpClient(handler, disposeHandler: false);
        _http.Timeout = TimeSpan.FromSeconds(30);
        _http.DefaultRequestHeaders.UserAgent.TryParseAdd(userAgent);
    }

    public string Base { get; }

    public bool SignedIn => _auth?.SignedIn == true;

    private Task<string> ExecuteAsync(HttpMethod method, string path, string? body, string? token, string? brand = null) =>
        ExecuteAsync(method, path, body is null ? null : new StringContent(body, Encoding.UTF8, "application/json"), token, r => r.ReadAsStringAsync(), brand);

    private async Task<T> ExecuteAsync<T>(HttpMethod method, string path, HttpContent? body, string? token, Func<HttpContent, Task<T>> read, string? brand = null)
    {
        using var request = new HttpRequestMessage(method, Base + path);
        request.Content = body;
        if (token is not null) request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
        // Which brand's admin this is for, when it is not the member's own. The hub refuses it to those who may not.
        if (brand is not null) request.Headers.Add("X-Tenant", brand);
        int status;
        string text;
        try
        {
            using var response = await _http.SendAsync(request).ConfigureAwait(false);
            status = (int)response.StatusCode;
            if (status is >= 200 and <= 299) return await read(response.Content).ConfigureAwait(false);
            text = await response.Content.ReadAsStringAsync().ConfigureAwait(false);
        }
        catch (Exception e) when (e is HttpRequestException or TaskCanceledException or IOException and not HubError)
        {
            throw new HubError(0, "could not reach the server");
        }
        throw new HubError(status, ErrorText(text, status));
    }

    /// <summary>The hub's own "error" sentence, or plain words for the status.</summary>
    public static string ErrorText(string body, int code)
    {
        try
        {
            using var doc = JsonDocument.Parse(body);
            if (doc.RootElement.ValueKind == JsonValueKind.Object && doc.RootElement.TryGetProperty("error", out var e)
                && e.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(e.GetString()))
            {
                // A refused change: the engine's own words say why.
                if (code == 400 && e.GetString() == "invalid" && doc.RootElement.TryGetProperty("detail", out var d)
                    && d.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(d.GetString()))
                    return d.GetString()!;
                return e.GetString()!;
            }
        }
        catch (JsonException)
        {
            // Not JSON: fall through to the status.
        }
        return code switch
        {
            401 => "sign in again",
            403 => "not allowed",
            404 => "not found",
            429 => "too many attempts; wait and try again",
            >= 500 and <= 599 => "the server had a problem",
            _ => $"request failed ({code})",
        };
    }

    private Task<string> PublicAsync(string path, string body) => ExecuteAsync(HttpMethod.Post, path, body, null);

    /// <summary>A signed-in call. A 401 refreshes the session once and repeats the call.</summary>
    private Task<string> AuthedAsync(HttpMethod method, string path, string? body = null) => AuthedAsync(token => ExecuteAsync(method, path, body, token));

    private async Task<T> AuthedAsync<T>(Func<string, Task<T>> send)
    {
        var auth = _auth;
        if (auth is null || auth.State is not HubAuthState.SignedIn member) throw HubError.SignedOut("Sign in to use your account");
        void RequireSession()
        {
            if (auth.State is not HubAuthState.SignedIn now || now.UserId != member.UserId) throw HubError.SignedOut("The session changed. Try again.");
        }
        var token = await auth.AccessTokenAsync().ConfigureAwait(false);
        RequireSession();
        try
        {
            var text = await send(token).ConfigureAwait(false);
            RequireSession();
            return text;
        }
        catch (HubError e) when (e.Unauthorized)
        {
            RequireSession();
            var refreshed = await auth.ForceRefreshAsync(token).ConfigureAwait(false);
            RequireSession();
            var text = await send(refreshed).ConfigureAwait(false);
            RequireSession();
            return text;
        }
    }

    private static string Json(Action<Utf8JsonWriter> write)
    {
        using var buffer = new MemoryStream();
        using (var w = new Utf8JsonWriter(buffer, new JsonWriterOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping }))
        {
            w.WriteStartObject();
            write(w);
            w.WriteEndObject();
        }
        return Encoding.UTF8.GetString(buffer.ToArray());
    }

    private static JsonDocument Parse(string text)
    {
        try
        {
            return JsonDocument.Parse(text);
        }
        catch (JsonException)
        {
            throw new HubError(0, "the server's answer could not be read");
        }
    }

    // ---- brand sign-in ---------------------------------------------------------

    /// <summary>The brand sign-in (the brand's own password, never the MT5 one).</summary>
    public async Task<HubSignIn> LoginAsync(string tenant, string email, string password, string device)
    {
        var text = await PublicAsync("/v1/auth/login", Json(w =>
        {
            w.WriteString("tenant", tenant);
            w.WriteString("email", email.Trim());
            w.WriteString("password", password);
            w.WriteString("device", device);
        })).ConfigureAwait(false);
        using var doc = Parse(text);
        var root = doc.RootElement;
        if (root.ValueKind == JsonValueKind.Object && root.TryGetProperty("mfa_required", out var mfa) && mfa.ValueKind == JsonValueKind.True)
        {
            var methods = root.TryGetProperty("methods", out var m) && m.ValueKind == JsonValueKind.Array
                ? m.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.String).Select(x => x.GetString()!).ToList()
                : new List<string>();
            var token = root.TryGetProperty("mfa_token", out var t) ? t.GetString() : null;
            if (string.IsNullOrEmpty(token)) throw new HubError(0, "the server's answer was not a sign-in");
            return new HubSignIn(null, new HubChallenge(token, methods, root.TryGetProperty("expires_in", out var x) && x.TryGetInt64(out var s) ? s : 600));
        }
        return new HubSignIn(HubTokens.Parse(root), null);
    }

    /// <summary>Answers a sign-in's second step: the method is "totp", "email" or "recovery".</summary>
    public async Task<HubTokens> AnswerAsync(HubChallenge challenge, string method, string code)
    {
        var text = await PublicAsync("/v1/auth/mfa", Json(w =>
        {
            w.WriteString("mfa_token", challenge.Token);
            w.WriteString("method", method);
            w.WriteString("code", code.Trim());
        })).ConfigureAwait(false);
        using var doc = Parse(text);
        return HubTokens.Parse(doc.RootElement);
    }

    /// <summary>A new brand account, signed in.</summary>
    public async Task<HubTokens> RegisterAsync(string tenant, string name, string email, string password, string device)
    {
        var text = await PublicAsync("/v1/auth/register", Json(w =>
        {
            w.WriteString("tenant", tenant);
            w.WriteString("name", name.Trim());
            w.WriteString("email", email.Trim());
            w.WriteString("password", password);
            w.WriteString("device", device);
        })).ConfigureAwait(false);
        using var doc = Parse(text);
        return HubTokens.Parse(doc.RootElement);
    }

    /// <summary>Asks the hub to email a code for a new password.</summary>
    public Task ForgotAsync(string tenant, string email) =>
        PublicAsync("/v1/auth/forgot", Json(w =>
        {
            w.WriteString("tenant", tenant);
            w.WriteString("email", email.Trim());
        }));

    /// <summary>Sets a new password with the emailed code. Every device is signed out.</summary>
    public Task ResetAsync(string tenant, string email, string code, string password) =>
        PublicAsync("/v1/auth/reset", Json(w =>
        {
            w.WriteString("tenant", tenant);
            w.WriteString("email", email.Trim());
            w.WriteString("code", code.Trim());
            w.WriteString("password", password);
        }));

    /// <summary>Asks the hub to email a sign-in code.</summary>
    public Task EmailSignInCodeAsync(HubChallenge challenge) =>
        PublicAsync("/v1/auth/mfa/email", Json(w => w.WriteString("mfa_token", challenge.Token)));

    public async Task<HubTokens> RefreshAsync(string refreshToken, string attemptId)
    {
        var text = await PublicAsync("/v1/auth/refresh", Json(w =>
        {
            w.WriteString("refresh_token", refreshToken);
            if (!string.IsNullOrWhiteSpace(attemptId)) w.WriteString("attempt_id", attemptId);
        })).ConfigureAwait(false);
        using var doc = Parse(text);
        return HubTokens.Parse(doc.RootElement);
    }

    public Task LogoutAsync(string refreshToken) =>
        PublicAsync("/v1/auth/logout", Json(w => w.WriteString("refresh_token", refreshToken)));

    // ---- the signed-in user's MT5 accounts -------------------------------------

    public async Task<List<HubAccount>> AccountsAsync()
    {
        using var doc = Parse(await AuthedAsync(HttpMethod.Get, "/v1/accounts").ConfigureAwait(false));
        if (doc.RootElement.ValueKind != JsonValueKind.Object || !doc.RootElement.TryGetProperty("accounts", out var list) || list.ValueKind != JsonValueKind.Array)
            throw new HubError(0, "the server's answer had no accounts");
        return list.EnumerateArray().Select(ReadAccount).ToList();
    }

    /// <summary>Registers login, server, broker and mode. The MT5 password is not part of the request and is never sent.</summary>
    public async Task<HubAccount> AddAccountAsync(NewHubAccount account)
    {
        var body = Json(w =>
        {
            w.WriteNumber("login", account.Login);
            w.WriteString("server", account.Server);
            w.WriteString("broker", account.Broker);
            w.WriteString("mode", account.Mode);
        });
        using var doc = Parse(await AuthedAsync(HttpMethod.Post, "/v1/accounts", body).ConfigureAwait(false));
        if (doc.RootElement.ValueKind != JsonValueKind.Object || !doc.RootElement.TryGetProperty("account", out var made))
            throw new HubError(0, "the server's answer had no account");
        return ReadAccount(made);
    }

    public Task<string> NativeProfileAsync(long accountId) => AuthedAsync(HttpMethod.Get, $"/v1/accounts/{accountId}/native-profile");

    public async Task<Mt5Search> SearchMt5ServersAsync(string query) =>
        ReadServers(await AuthedAsync(HttpMethod.Get, $"/v1/mt5/servers?q={Uri.EscapeDataString(query.Trim())}").ConfigureAwait(false));

    public static Mt5Search ReadServers(string json)
    {
        var root = JsonNode.Parse(json) as JsonObject;
        if (root?["servers"] is not JsonArray servers) throw new HubError(0, "the server's answer had no broker servers");
        static string Of(JsonObject o, string key) => o[key]?.GetValue<string>() ?? "";
        return new Mt5Search(
            servers.OfType<JsonObject>().Where(o => Of(o, "name").Length > 0)
                .Select(o => new Mt5Server(Of(o, "name"), Of(o, "company"), Of(o, "mode") == "demo", o["addresses"] is JsonArray { Count: > 0 })).ToList(),
            (root["suggested"] as JsonArray ?? new JsonArray()).OfType<JsonObject>().Select(o => new SuggestedBroker(Of(o, "name"), Of(o, "query"))).ToList(),
            root["truncated"]?.GetValue<bool>() == true);
    }

    /// <summary>What trades for the member now, on any of their devices.</summary>
    public async Task<List<ArmedAccount>> ArmedAccountsAsync() =>
        ReadArmed(await AuthedAsync(HttpMethod.Get, "/v1/me/account-leases").ConfigureAwait(false));

    public static List<ArmedAccount> ReadArmed(string json)
    {
        var list = new List<ArmedAccount>();
        if ((JsonNode.Parse(json) as JsonObject)?["leases"] is not JsonArray leases) throw new HubError(0, "the server's answer had no armed accounts");
        foreach (var o in leases.OfType<JsonObject>())
            list.Add(new ArmedAccount((long?)o["login"] ?? 0, (string?)o["server"] ?? "", (string?)o["device_name"] ?? "", (bool?)o["disarming"] ?? false));
        return list;
    }

    /// <summary>Asks the device that trades it to disarm. It stays in the list until that device has.</summary>
    public Task DisarmAsync(ArmedAccount account) =>
        AuthedAsync(HttpMethod.Post, "/v1/me/account-lease/disarm", new JsonObject { ["login"] = account.Login, ["server"] = account.Server }.ToJsonString());

    // ---- tokens for the member's own AI assistants ------------------------------

    public async Task<List<AccessToken>> AccessTokensAsync() =>
        AccessTokens.Read(await AuthedAsync(HttpMethod.Get, "/v1/me/access-tokens").ConfigureAwait(false));

    public async Task<NewAccessToken> CreateAccessTokenAsync(string password, string name, IEnumerable<string> scopes, int days)
    {
        var body = Json(w =>
        {
            w.WriteString("password", password);
            w.WriteString("name", name);
            w.WriteStartArray("scopes");
            foreach (var s in scopes) w.WriteStringValue(s);
            w.WriteEndArray();
            w.WriteNumber("days", days);
        });
        return AccessTokens.ReadNew(await AuthedAsync(HttpMethod.Post, "/v1/me/access-tokens", body).ConfigureAwait(false));
    }

    public Task DeleteAccessTokenAsync(long id) => AuthedAsync(HttpMethod.Delete, $"/v1/me/access-tokens/{id}");

    /// <summary>The member's paper accounts.</summary>
    public PaperApi Paper => new(AuthedAsync);

    /// <summary>Any signed-in page of the hub's: its answer as JSON.</summary>
    /// <summary>What the hub tells anyone, signed in or not.</summary>
    public async Task<JsonNode?> PublicAsync(string path)
    {
        var text = await ExecuteAsync(HttpMethod.Get, path, null, null).ConfigureAwait(false);
        try { return JsonNode.Parse(text); }
        catch (JsonException) { throw new HubError(0, "the server's answer could not be read"); }
    }

    public async Task<JsonNode?> AskAsync(HttpMethod method, string path, JsonNode? body = null, string? brand = null)
    {
        var sent = body?.ToJsonString();
        var text = await AuthedAsync(token => ExecuteAsync(method, path, sent, token, brand)).ConfigureAwait(false);
        if (string.IsNullOrWhiteSpace(text)) return null;
        try { return JsonNode.Parse(text); }
        catch (JsonException) { throw new HubError(0, "the server's answer could not be read"); }
    }

    /// <summary>A picture of the member's own, such as a journal screenshot.</summary>
    public Task<byte[]> PictureAsync(string path) => path.StartsWith('/')
        ? AuthedAsync(token => ExecuteAsync(HttpMethod.Get, path, null, token, r => r.ReadAsByteArrayAsync()))
        : throw new HubError(0, "the picture could not be read");

    /// <summary>A report the hub writes as plain text, such as a table for a spreadsheet.</summary>
    public Task<string> TextAsync(string path, string? brand = null) => AuthedAsync(token => ExecuteAsync(HttpMethod.Get, path, null, token, brand));

    public async Task<JsonNode?> SendPictureAsync(string path, byte[] picture, string type, HttpMethod? method = null, string? brand = null)
    {
        var text = await AuthedAsync(token =>
        {
            var content = new ByteArrayContent(picture);
            content.Headers.ContentType = new MediaTypeHeaderValue(type);
            return ExecuteAsync(method ?? HttpMethod.Post, path, content, token, r => r.ReadAsStringAsync(), brand);
        }).ConfigureAwait(false);
        try { return JsonNode.Parse(text); }
        catch (JsonException) { throw new HubError(0, "the server's answer could not be read"); }
    }

    /// <summary>The platform's own candles for a market, oldest first. While its store does not answer, the public ones, which only go back so far.</summary>
    public async Task<List<Bar>> BarsAsync(string symbol, string timeframe, int count, long? before)
    {
        var market = $"symbol={Uri.EscapeDataString(symbol)}&tf={Uri.EscapeDataString(timeframe)}";
        try
        {
            return PublicFeedParser.ParseBars(await AuthedAsync(HttpMethod.Get,
                $"/v1/market/bars?{market}&count={Math.Clamp(count, 1, 1000)}{(before is null ? "" : $"&before={before}")}").ConfigureAwait(false));
        }
        catch (HubError e) when (e.Code == 502)
        {
            List<Bar> bars;
            try { bars = PublicFeedParser.ParseBars(await ExecuteAsync(HttpMethod.Get, $"/v1/public/market/bars?{market}&count=500", null, null).ConfigureAwait(false)); }
            catch (HubError) { throw e; } // a market the public feed does not have
            bars.RemoveAll(b => before is { } end && b.Time >= end);
            // An empty answer would read as "there never were any".
            if (bars.Count == 0) throw new HubError(502, "older candles for this market are not available right now. Try again later");
            return bars.Count > count ? bars.GetRange(bars.Count - count, count) : bars;
        }
    }

    /// <summary>The member's own computers, whose AI answers here.</summary>
    public OwnComputers Computers => new(AuthedAsync);

    /// <summary>An alert, on every app, when the market next crosses this price.</summary>
    public Task AddAlertAsync(string symbol, double level) =>
        AuthedAsync(HttpMethod.Post, "/v1/me/alerts", new JsonObject
        {
            ["symbol"] = symbol,
            ["trigger"] = new JsonObject { ["type"] = "cross", ["level"] = level, ["direction"] = "either" },
            ["side"] = "mid", ["repeat"] = "once", ["cooldown_ms"] = 60_000, ["expires_ms"] = null,
            ["note"] = "", ["sound"] = "default", ["paused"] = false,
        }.ToJsonString());

    /// <summary>The chart as the user's apps last saved it, and its version.</summary>
    public async Task<(long Version, JsonObject Saved)> ChartWorkspaceAsync()
    {
        var root = JsonNode.Parse(await AuthedAsync(HttpMethod.Get, "/v1/me/chart-workspace").ConfigureAwait(false)) as JsonObject;
        if (root?["workspace"] is not JsonObject envelope) throw new HubError(0, "the server's answer had no chart");
        var saved = envelope["workspace"] as JsonObject;
        return ((long?)envelope["version"] ?? 0, (JsonObject?)saved?.DeepClone() ?? new());
    }

    /// <summary>Fails with 409 when another app saved since <paramref name="version"/>.</summary>
    public Task SaveChartWorkspaceAsync(long version, JsonObject saved) =>
        AuthedAsync(HttpMethod.Put, "/v1/me/chart-workspace", new JsonObject { ["base_version"] = version, ["workspace"] = saved.DeepClone() }.ToJsonString());

    /// <summary>An account's settings as any of the member's devices last saved them. Version 0: never saved.</summary>
    public async Task<(long Version, JsonObject Settings)> AccountConfigAsync(long accountId) =>
        ReadConfig(await AuthedAsync(HttpMethod.Get, $"/v1/accounts/{accountId}/config").ConfigureAwait(false));

    public static (long Version, JsonObject Settings) ReadConfig(string body)
    {
        if ((JsonNode.Parse(body) as JsonObject)?["config"] is not JsonObject config || config["settings"] is not JsonObject settings)
            throw new HubError(0, "the server's answer had no settings");
        return ((long?)config["version"] ?? 0, (JsonObject)settings.DeepClone());
    }

    /// <summary>
    /// Puts the edits over the newest copy and saves it; a copy saved meanwhile by
    /// another device is read again. The devices trading the account pull the save.
    /// </summary>
    public async Task SaveAccountConfigAsync(long accountId, SavedSettings edits)
    {
        for (var attempt = 0; ; attempt++)
        {
            var (version, newest) = await AccountConfigAsync(accountId).ConfigureAwait(false);
            var settings = edits.Over(newest);
            if (edits.Problem(settings) is { } wrong) throw new InvalidOperationException(wrong);
            try
            {
                var body = new JsonObject { ["base_version"] = version, ["settings"] = settings.DeepClone(), ["source"] = "client" };
                await AuthedAsync(HttpMethod.Put, $"/v1/accounts/{accountId}/config", body.ToJsonString()).ConfigureAwait(false);
                edits.Saved(settings);
                return;
            }
            catch (HubError e) when (e.Code == 409 && attempt < 2)
            {
            }
        }
    }

    private static HubAccount ReadAccount(JsonElement a)
    {
        try
        {
            return new HubAccount(
                a.GetProperty("id").GetInt64(),
                a.GetProperty("login").GetInt64(),
                a.GetProperty("server").GetString() ?? "",
                a.TryGetProperty("broker", out var b) ? b.GetString() ?? "" : "",
                a.TryGetProperty("mode", out var m) ? m.GetString() ?? "real" : "real");
        }
        catch (Exception x) when (x is KeyNotFoundException or InvalidOperationException or FormatException)
        {
            throw new HubError(0, "the server's answer had no account");
        }
    }
}
