using System.Net;
using System.Text;
using System.Text.Json;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>A hub that is a function: every request is recorded with its body.</summary>
internal sealed class FakeHub : HttpMessageHandler
{
    public sealed record Call(string Method, string Path, string Body, string? Authorization, string? Brand = null);

    private readonly Func<Call, (int Status, string Body)> _answer;
    public List<Call> Calls { get; } = new();

    public FakeHub(Func<Call, (int Status, string Body)> answer) => _answer = answer;

    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken ct)
    {
        var body = request.Content is null ? "" : await request.Content.ReadAsStringAsync(ct);
        var call = new Call(request.Method.Method, request.RequestUri!.PathAndQuery, body, request.Headers.Authorization?.ToString(), request.Headers.TryGetValues("X-Tenant", out var brand) ? string.Join(",", brand) : null);
        lock (Calls) Calls.Add(call);
        var (status, text) = _answer(call);
        return new HttpResponseMessage((HttpStatusCode)status) { Content = new StringContent(text, Encoding.UTF8, "application/json") };
    }

    public static string Tokens(string access = "access-1", string refresh = "refresh-1", long userId = 7, string tenant = "tfg") =>
        "{\"access_token\":\"" + access + "\",\"access_expires_in\":900,\"refresh_token\":\"" + refresh + "\",\"refresh_expires_in\":2592000," +
        "\"user\":{\"id\":" + userId + ",\"tenant_id\":\"" + tenant + "\",\"email\":\"member@example.invalid\",\"name\":\"Sam\"}}";
}

internal sealed class MemoryTokenStore : IHubTokenStore
{
    public StoredSession? Session;
    public List<StoredSession> Saves { get; } = new();
    public StoredSession? Load() => Session;
    public void Save(StoredSession session) { Session = session; Saves.Add(session); }
    public void Clear() => Session = null;
}

public class HubAuthTests
{
    private static HubTokens Tokens(string access, string refresh, long user = 7, long accessSeconds = 900) =>
        new(access, accessSeconds, refresh, 2_592_000, new HubUser(user, "tfg", "member@example.invalid", "Sam"));

    private static StoredSession Stored(string refresh = "refresh-1", long expiresAt = long.MaxValue, string attempt = "") =>
        new(refresh, expiresAt, 7, "member@example.invalid", "Sam", "tfg", attempt);

    [Fact]
    public void A_saved_session_starts_signed_in_and_none_starts_signed_out()
    {
        Assert.IsType<HubAuthState.SignedOut>(new HubAuth(new MemoryTokenStore(), (_, _) => throw new InvalidOperationException()).State);
        var auth = new HubAuth(new MemoryTokenStore { Session = Stored() }, (_, _) => throw new InvalidOperationException());
        Assert.Equal(new HubAuthState.SignedIn(7, "member@example.invalid", "Sam"), auth.State);
    }

    [Fact]
    public async Task Many_callers_with_a_stale_token_share_one_refresh()
    {
        var store = new MemoryTokenStore { Session = Stored() };
        var calls = 0;
        var gate = new TaskCompletionSource();
        var auth = new HubAuth(store, async (refresh, attempt) =>
        {
            Interlocked.Increment(ref calls);
            await gate.Task;
            return Tokens("access-2", "refresh-2");
        });

        var waiting = Enumerable.Range(0, 12).Select(_ => Task.Run(auth.AccessTokenAsync)).ToArray();
        await Task.Delay(100);
        gate.SetResult();
        var tokens = await Task.WhenAll(waiting);

        Assert.Equal(1, calls);
        Assert.All(tokens, t => Assert.Equal("access-2", t));
        Assert.Equal("refresh-2", store.Session!.RefreshToken);
        Assert.Equal("", store.Session.PendingAttemptId);
    }

    [Fact]
    public async Task The_attempt_id_is_saved_before_the_hub_is_called_and_reused_after_a_lost_answer()
    {
        var store = new MemoryTokenStore { Session = Stored() };
        var attempts = new List<string>();
        var fail = true;
        var auth = new HubAuth(store, (refresh, attempt) =>
        {
            // Durable before the call: the store already holds this attempt id.
            Assert.Equal(attempt, store.Session!.PendingAttemptId);
            attempts.Add(attempt);
            if (fail) throw new HubError(0, "could not reach the server");
            return Task.FromResult(Tokens("access-2", "refresh-2"));
        });

        await Assert.ThrowsAsync<HubError>(auth.AccessTokenAsync);
        Assert.IsType<HubAuthState.SignedIn>(auth.State); // a lost connection does not end the session
        fail = false;
        Assert.Equal("access-2", await auth.AccessTokenAsync());

        Assert.Equal(2, attempts.Count);
        Assert.True(Guid.TryParse(attempts[0], out _));
        Assert.Equal(attempts[0], attempts[1]);
    }

    [Fact]
    public async Task A_refused_refresh_ends_the_session_and_forgets_the_token()
    {
        var store = new MemoryTokenStore { Session = Stored() };
        var auth = new HubAuth(store, (_, _) => throw new HubError(401, "sign in again"));
        var e = await Assert.ThrowsAsync<HubError>(auth.AccessTokenAsync);
        Assert.Equal(401, e.Code);
        Assert.Equal(new HubAuthState.Ended("Your session ended. Sign in again."), auth.State);
        Assert.Null(store.Session);
    }

    [Fact]
    public async Task An_expired_refresh_token_never_reaches_the_hub()
    {
        var store = new MemoryTokenStore { Session = Stored(expiresAt: 1_000) };
        var auth = new HubAuth(store, (_, _) => throw new InvalidOperationException("must not be called"), now: () => 2_000);
        await Assert.ThrowsAsync<HubError>(auth.AccessTokenAsync);
        Assert.Equal(new HubAuthState.Ended("Your session has expired. Sign in again."), auth.State);
    }

    [Fact]
    public async Task A_fresh_access_token_is_used_without_asking_the_hub()
    {
        var store = new MemoryTokenStore();
        var calls = 0;
        var auth = new HubAuth(store, (_, _) => { calls++; return Task.FromResult(Tokens("access-2", "refresh-2")); });
        auth.Accept(Tokens("access-1", "refresh-1"), "tfg");
        Assert.Equal("access-1", await auth.AccessTokenAsync());
        Assert.Equal(0, calls);
        Assert.Equal("tfg", store.Session!.Tenant);
        // The hub refused access-1: refresh once. A second caller holding the same stale token uses the new one.
        Assert.Equal("access-2", await auth.ForceRefreshAsync("access-1"));
        Assert.Equal("access-2", await auth.ForceRefreshAsync("access-1"));
        Assert.Equal(1, calls);
    }

    [Fact]
    public async Task A_refresh_that_comes_back_as_someone_else_ends_the_session()
    {
        var store = new MemoryTokenStore { Session = Stored() };
        var auth = new HubAuth(store, (_, _) => Task.FromResult(Tokens("access-2", "refresh-2", user: 99)));
        await Assert.ThrowsAsync<HubError>(auth.AccessTokenAsync);
        Assert.IsType<HubAuthState.Ended>(auth.State);
    }

    [Fact]
    public void Signing_out_forgets_everything()
    {
        var store = new MemoryTokenStore();
        var auth = new HubAuth(store, (_, _) => throw new InvalidOperationException());
        auth.Accept(Tokens("access-1", "refresh-1"), "tfg");
        Assert.Equal("refresh-1", auth.RefreshTokenForLogout());
        auth.SignOut();
        Assert.IsType<HubAuthState.SignedOut>(auth.State);
        Assert.Null(store.Session);
    }
}

public class HubClientTests
{
    [Fact]
    public async Task Sign_in_sends_the_tenant_email_password_and_device()
    {
        var hub = new FakeHub(_ => (200, FakeHub.Tokens()));
        var client = new HubClient("https://hub.example.invalid/", hub);
        var result = await client.LoginAsync("tfg", " member@example.invalid ", "brand-pass", "Windows PC");
        Assert.Equal("access-1", result.Tokens!.AccessToken);
        Assert.Null(result.Challenge);
        var call = Assert.Single(hub.Calls);
        Assert.Equal("POST", call.Method);
        Assert.Equal("/v1/auth/login", call.Path);
        Assert.Equal("{\"tenant\":\"tfg\",\"email\":\"member@example.invalid\",\"password\":\"brand-pass\",\"device\":\"Windows PC\"}", call.Body);
    }

    [Fact]
    public async Task A_new_account_is_made_and_signed_in()
    {
        var hub = new FakeHub(_ => (200, FakeHub.Tokens()));
        var client = new HubClient("https://hub.example.invalid/", hub);
        var tokens = await client.RegisterAsync("tfg", " Ann ", " ann@example.invalid ", "three words here", "Windows PC");
        Assert.Equal("access-1", tokens.AccessToken);
        var call = Assert.Single(hub.Calls);
        Assert.Equal("/v1/auth/register", call.Path);
        Assert.Equal("{\"tenant\":\"tfg\",\"name\":\"Ann\",\"email\":\"ann@example.invalid\",\"password\":\"three words here\",\"device\":\"Windows PC\"}", call.Body);
    }

    [Theory]
    [InlineData("XAUUSD", null, 2)]
    [InlineData("XAUUSD", 120L, 1)]
    [InlineData("XAUUSD", 60L, 0)]
    [InlineData("AUDNZD", null, 0)]
    public async Task Candles_come_from_the_public_store_while_the_platforms_does_not_answer(string symbol, long? before, int found)
    {
        const string bars = "[{\"time\":60,\"open\":1,\"high\":1,\"low\":1,\"close\":1,\"volume\":1},{\"time\":120,\"open\":1,\"high\":1,\"low\":1,\"close\":1,\"volume\":1}]";
        var hub = new FakeHub(c => !c.Path.StartsWith("/v1/public/", StringComparison.Ordinal) ? (502, "no desk configured") : c.Path.Contains("XAUUSD", StringComparison.Ordinal) ? (200, bars) : (400, "not a public market"));
        var client = new HubClient("https://hub.example.invalid", hub, new HubAuth(new MemoryTokenStore { Session = new("refresh-1", long.MaxValue, 7, "member@example.invalid", "Sam", "tfg", "") }, (_, _) => Task.FromResult(new HubTokens("access-1", 900, "refresh-2", 2_592_000, new HubUser(7, "tfg", "member@example.invalid", "Sam")))));
        if (found == 0) Assert.Equal(502, (await Assert.ThrowsAsync<HubError>(() => client.BarsAsync(symbol, "M1", 100, before))).Code);
        else Assert.Equal(found, (await client.BarsAsync(symbol, "M1", 100, before)).Count);
    }

    [Fact]
    public async Task Acting_for_another_brand_is_said_on_that_call_only()
    {
        var hub = new FakeHub(c => c.Path == "/again" && c.Authorization == "Bearer access-1" ? (401, "{}") : (200, c.Path == "/csv" ? "a,b" : "{}"));
        var client = new HubClient("https://hub.example.invalid", hub, new HubAuth(new MemoryTokenStore { Session = new("refresh-1", long.MaxValue, 7, "member@example.invalid", "Sam", "tfg", "") }, (r, _) => Task.FromResult(new HubTokens(r == "refresh-1" ? "access-1" : "access-2", 900, r == "refresh-1" ? "refresh-2" : "refresh-3", 2_592_000, new HubUser(7, "tfg", "member@example.invalid", "Sam")))));
        await client.AskAsync(HttpMethod.Get, "/own");
        await client.AskAsync(HttpMethod.Put, "/theirs", new System.Text.Json.Nodes.JsonObject { ["a"] = 1 }, "other");
        Assert.Equal("a,b", await client.TextAsync("/csv", "other"));
        await client.SendPictureAsync("/logo", new byte[] { 1 }, "image/png", HttpMethod.Put, "other");
        // The call made again after a new sign-in is still for the same brand.
        await client.AskAsync(HttpMethod.Post, "/again", null, "other");
        Assert.Equal(new (string, string, string?)[] { ("GET", "/own", null), ("PUT", "/theirs", "other"), ("GET", "/csv", "other"), ("PUT", "/logo", "other"), ("POST", "/again", "other"), ("POST", "/again", "other") }, hub.Calls.Select(c => (c.Method, c.Path, c.Brand)));
    }

    [Fact]
    public async Task A_password_is_reset_with_the_emailed_code()
    {
        var hub = new FakeHub(_ => (200, "{\"ok\":true}"));
        var client = new HubClient("https://hub.example.invalid/", hub);
        await client.ForgotAsync("tfg", " ann@example.invalid ");
        await client.ResetAsync("tfg", "ann@example.invalid", " 123456 ", "three words here");
        Assert.Equal("/v1/auth/forgot", hub.Calls[0].Path);
        Assert.Equal("{\"tenant\":\"tfg\",\"email\":\"ann@example.invalid\"}", hub.Calls[0].Body);
        Assert.Equal("/v1/auth/reset", hub.Calls[1].Path);
        Assert.Equal("{\"tenant\":\"tfg\",\"email\":\"ann@example.invalid\",\"code\":\"123456\",\"password\":\"three words here\"}", hub.Calls[1].Body);
    }

    [Theory]
    [InlineData("ann@", "short", false)]
    [InlineData("ann@example.com", "three words here", true)]
    public void The_boxes_say_what_is_wrong(string email, string password, bool right)
    {
        Assert.Equal(right, AccountWords.EmailProblem(email) is null);
        Assert.Equal(right, AccountWords.NewPasswordProblem(password) is null);
    }

    [Fact]
    public async Task A_second_step_is_asked_for_and_answered()
    {
        var hub = new FakeHub(c => c.Path == "/v1/auth/login"
            ? (200, "{\"mfa_required\":true,\"mfa_token\":\"mfa-1\",\"methods\":[\"totp\",\"email\"],\"expires_in\":600}")
            : (200, FakeHub.Tokens()));
        var client = new HubClient("https://hub.example.invalid", hub);
        var result = await client.LoginAsync("tfg", "member@example.invalid", "brand-pass", "Windows PC");
        Assert.Null(result.Tokens);
        Assert.Equal(new[] { "totp", "email" }, result.Challenge!.Methods);

        await client.EmailSignInCodeAsync(result.Challenge);
        var tokens = await client.AnswerAsync(result.Challenge, "totp", " 123456 ");
        Assert.Equal("access-1", tokens.AccessToken);
        Assert.Equal("/v1/auth/mfa/email", hub.Calls[1].Path);
        Assert.Equal("{\"mfa_token\":\"mfa-1\"}", hub.Calls[1].Body);
        Assert.Equal("/v1/auth/mfa", hub.Calls[2].Path);
        Assert.Equal("{\"mfa_token\":\"mfa-1\",\"method\":\"totp\",\"code\":\"123456\"}", hub.Calls[2].Body);
    }

    [Theory]
    [InlineData(401, "{\"error\":\"invalid email or password\"}", "invalid email or password")]
    [InlineData(401, "", "sign in again")]
    [InlineData(403, "nope", "not allowed")]
    [InlineData(404, "{}", "not found")]
    [InlineData(429, "{\"error\":\"\"}", "too many attempts; wait and try again")]
    [InlineData(502, "<html>", "the server had a problem")]
    [InlineData(418, "", "request failed (418)")]
    public async Task A_refusal_carries_the_hubs_own_sentence(int status, string body, string says)
    {
        var client = new HubClient("https://hub.example.invalid", new FakeHub(_ => (status, body)));
        var e = await Assert.ThrowsAsync<HubError>(() => client.LoginAsync("tfg", "a@example.invalid", "x", "PC"));
        Assert.Equal(status, e.Code);
        Assert.Equal(says, e.Error);
    }

    [Fact]
    public async Task A_hub_that_cannot_be_reached_is_code_zero()
    {
        var client = new HubClient("https://hub.example.invalid", new FakeHub(_ => throw new HttpRequestException("no route")));
        var e = await Assert.ThrowsAsync<HubError>(() => client.LoginAsync("tfg", "a@example.invalid", "x", "PC"));
        Assert.Equal(0, e.Code);
        Assert.Equal("Cannot reach Talyon. Check your connection and try again.", HubWords.Error(e, "Talyon"));
    }

    [Fact]
    public async Task Refresh_sends_the_attempt_id()
    {
        var hub = new FakeHub(_ => (200, FakeHub.Tokens("access-2", "refresh-2")));
        var client = new HubClient("https://hub.example.invalid", hub);
        var tokens = await client.RefreshAsync("refresh-1", "attempt-1");
        Assert.Equal("refresh-2", tokens.RefreshToken);
        Assert.Equal("/v1/auth/refresh", hub.Calls[0].Path);
        Assert.Equal("{\"refresh_token\":\"refresh-1\",\"attempt_id\":\"attempt-1\"}", hub.Calls[0].Body);
    }

    private static (HubClient Client, FakeHub Hub, HubAuth Auth) SignedIn(Func<FakeHub.Call, (int, string)> answer)
    {
        var hub = new FakeHub(answer);
        var open = new HubClient("https://hub.example.invalid", hub);
        var auth = new HubAuth(new MemoryTokenStore(), open.RefreshAsync);
        using var doc = JsonDocument.Parse(FakeHub.Tokens());
        auth.Accept(HubTokens.Parse(doc.RootElement), "tfg");
        return (new HubClient("https://hub.example.invalid", hub, auth), hub, auth);
    }

    [Fact]
    public async Task Access_tokens_are_listed_created_and_deleted()
    {
        var (client, hub, _) = SignedIn(c => (200, c.Method == "POST" ? "{\"token\":\"made-once\",\"id\":5}"
            : "{\"tokens\":[{\"id\":5,\"name\":\"Helper\",\"scopes\":[\"read\",\"views\"],\"created_ms\":1,\"expires_ms\":1800000000000,\"last_used_ms\":null}]}"));
        var made = await client.CreateAccessTokenAsync("pass \"word", "Helper", new[] { "views" }, 90);
        Assert.Equal("made-once", made.Secret);
        Assert.DoesNotContain("made-once", made.ToString());
        Assert.Equal("{\"password\":\"pass \\\"word\",\"name\":\"Helper\",\"scopes\":[\"views\"],\"days\":90}", hub.Calls[0].Body);
        var token = Assert.Single(await client.AccessTokensAsync());
        Assert.StartsWith("read, chart views. Ends 1", token.Words);
        Assert.EndsWith("Not used yet.", token.Words);
        await client.DeleteAccessTokenAsync(5);
        Assert.Equal(("DELETE", "/v1/me/access-tokens/5"), (hub.Calls[2].Method, hub.Calls[2].Path));
        Assert.Throws<HubError>(() => AccessTokens.Read("{\"tokens\":[{}]}"));
        Assert.Throws<HubError>(() => AccessTokens.ReadNew("[]"));
    }

    [Fact]
    public async Task Registering_an_account_sends_login_server_broker_and_mode_and_nothing_else()
    {
        var (client, hub, _) = SignedIn(_ => (200, "{\"account\":{\"id\":41,\"login\":50123456,\"server\":\"Example-Live 2\",\"broker\":\"Vantage\",\"mode\":\"real\"}}"));
        var account = await client.AddAccountAsync(new NewHubAccount(50123456, "Example-Live 2", "Vantage", "real"));
        Assert.Equal(41, account.Id);
        var call = Assert.Single(hub.Calls);
        Assert.Equal("/v1/accounts", call.Path);
        Assert.Equal("Bearer access-1", call.Authorization);
        Assert.Equal("{\"login\":50123456,\"server\":\"Example-Live 2\",\"broker\":\"Vantage\",\"mode\":\"real\"}", call.Body);
    }

    [Fact]
    public async Task Accounts_and_the_native_profile_are_read_with_the_access_token()
    {
        var (client, hub, _) = SignedIn(c => c.Path == "/v1/accounts"
            ? (200, "{\"accounts\":[{\"id\":41,\"login\":50123456,\"server\":\"Example-Live 2\"}]}")
            : (200, AccountsTests.Bundle()));
        var list = await client.AccountsAsync();
        Assert.Equal(50123456, Assert.Single(list).Login);
        Assert.Equal(AccountsTests.Bundle(), await client.NativeProfileAsync(41));
        Assert.Equal("/v1/accounts/41/native-profile", hub.Calls[1].Path);
    }

    [Fact]
    public async Task A_401_refreshes_once_and_repeats_the_call()
    {
        var (client, hub, _) = SignedIn(c => c.Path switch
        {
            "/v1/auth/refresh" => (200, FakeHub.Tokens("access-2", "refresh-2")),
            _ when c.Authorization == "Bearer access-1" => (401, "{\"error\":\"token expired\"}"),
            _ => (200, "{\"accounts\":[]}"),
        });
        Assert.Empty(await client.AccountsAsync());
        Assert.Equal(new[] { "/v1/accounts", "/v1/auth/refresh", "/v1/accounts" }, hub.Calls.Select(c => c.Path));
        Assert.Equal("Bearer access-2", hub.Calls[2].Authorization);
    }

    [Fact]
    public async Task Signed_out_calls_never_reach_the_hub()
    {
        var hub = new FakeHub(_ => (200, "{}"));
        var auth = new HubAuth(new MemoryTokenStore(), (_, _) => throw new InvalidOperationException());
        var client = new HubClient("https://hub.example.invalid", hub, auth);
        var e = await Assert.ThrowsAsync<HubError>(client.AccountsAsync);
        Assert.Equal(401, e.Code);
        Assert.Empty(hub.Calls);
    }

    [Theory]
    [InlineData("", "tfg", "https://api.talyon.example", "tfg")]
    [InlineData("https://hub.example.invalid/", "", "https://hub.example.invalid", "kedge")]
    public void The_hub_and_tenant_come_from_the_brand_as_on_android(string brandHub, string brandTenant, string hub, string tenant)
    {
        // Android: BuildConfig.HUB_URL defaults to the shared hub; HUB_TENANT is the brand's hubTenant, or its id.
        Assert.Equal(hub, HubAddress.BaseUrl(brandHub));
        Assert.Equal(tenant, HubAddress.Tenant(brandTenant, "kedge"));
    }
}
