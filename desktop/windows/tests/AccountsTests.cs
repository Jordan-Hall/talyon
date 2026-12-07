using System.Text.Json;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class AccountsTests
{
    internal const string Environment = "ZXhhbXBsZS1jb21wYXRpYmlsaXR5LWRhdGE=";

    internal static string Bundle(long login = 50123456, string server = "Example-Live 2", string mode = "real", string address = "198.51.100.7:443") =>
        "{\"address\":\"" + address + "\",\"profile\":{\"client_build\":6182,\"server_build\":5200,\"environment\":\"" + Environment +
        "\",\"account\":{\"login\":" + login + ",\"server\":\"" + server + "\",\"mode\":\"" + mode + "\"}}}";

    [Fact]
    public void The_storage_key_is_the_android_apps_sha256_of_mode_server_and_login()
    {
        // TradingAccount.storageKey: SHA-256 of "NATIVE\0<server>\0<login>", lower-case hex.
        var a = new TradingAccount("acct-1", "Main", 50123456, "Example-Live 2", "", "");
        Assert.Equal("b47839832565b3eb15671e5acc661a959b4991dc3f5dad4d6af4ab4a8d9a54d6", a.StorageKey);
    }

    [Fact]
    public void The_storage_key_does_not_depend_on_the_nickname_or_id()
    {
        var a = new TradingAccount("acct-1", "Main", 7, "S", "", "");
        Assert.Equal(a.StorageKey, (a with { Id = "acct-2", Name = "Other" }).StorageKey);
        Assert.NotEqual(a.StorageKey, (a with { MtLogin = 8 }).StorageKey);
        Assert.NotEqual(a.StorageKey, (a with { MtServer = "T" }).StorageKey);
    }

    [Fact]
    public void A_bundle_from_the_hub_becomes_an_account_named_by_its_login()
    {
        var a = ConnectionConfig.ImportNative(Bundle());
        Assert.StartsWith("acct-", a.Id);
        Assert.Equal("50123456", a.Name);
        Assert.Equal(50123456, a.MtLogin);
        Assert.Equal("Example-Live 2", a.MtServer);
        Assert.Equal("198.51.100.7:443", a.NativeAddress);
        Assert.False(a.ViewOnly);
        Assert.True(a.RealMoney);
        using var profile = JsonDocument.Parse(a.NativeProfile);
        Assert.Equal(6182, profile.RootElement.GetProperty("client_build").GetInt32());
    }

    [Theory]
    [InlineData("not json", "not a native connection bundle")]
    [InlineData("{\"client_build\":6182,\"account\":{}}", "bare login profile without the broker address")]
    [InlineData("{\"address\":\"\",\"profile\":{\"client_build\":6182,\"server_build\":1,\"environment\":\"x\",\"account\":{\"login\":1,\"server\":\"s\",\"mode\":\"demo\"}}}", "no broker address")]
    [InlineData("{\"address\":\"h:1\",\"profile\":{\"client_build\":6182,\"server_build\":1,\"environment\":\"x\",\"account\":{\"login\":0,\"server\":\"s\",\"mode\":\"demo\"}}}", "login is missing")]
    [InlineData("{\"address\":\"h:1\",\"profile\":{\"client_build\":6000,\"server_build\":1,\"environment\":\"x\",\"account\":{\"login\":1,\"server\":\"s\",\"mode\":\"demo\"}}}", "client build 6182")]
    [InlineData("{\"address\":\"h:1\",\"profile\":{\"client_build\":6182,\"server_build\":1,\"environment\":\"x\",\"extra\":1,\"account\":{\"login\":1,\"server\":\"s\",\"mode\":\"demo\"}}}", "Unsupported native profile fields")]
    [InlineData("{\"address\":\"h:1\",\"profile\":{\"client_build\":6182,\"server_build\":1,\"environment\":\"x\",\"account\":{\"login\":1,\"server\":\"s\",\"mode\":\"demo\",\"password\":\"x\"}}}", "Unsupported account fields")]
    [InlineData("{\"address\":\"h\",\"profile\":{\"client_build\":6182,\"server_build\":1,\"environment\":\"x\",\"account\":{\"login\":1,\"server\":\"s\",\"mode\":\"demo\"}}}", "host:port")]
    [InlineData("{\"address\":\"h:1\",\"profile\":{\"client_build\":6182,\"server_build\":1,\"environment\":\"x\",\"f28\":1,\"account\":{\"login\":1,\"server\":\"s\",\"mode\":\"demo\"}}}", "older version")]
    public void A_bad_bundle_is_refused_with_what_is_wrong(string text, string says)
    {
        var e = Assert.Throws<ArgumentException>(() => ConnectionConfig.ImportNative(text));
        Assert.Contains(says, e.Message);
    }

    [Theory]
    [InlineData("a.example:443", true)]
    [InlineData("a.example:443, 198.51.100.7:1950", true)]
    [InlineData("a.example", false)]
    [InlineData("a.example:0", false)]
    [InlineData("user@a.example:443", false)]
    [InlineData("a.example:443/path", false)]
    [InlineData("", false)]
    public void Broker_addresses_are_host_and_port(string address, bool ok) => Assert.Equal(ok, ConnectionConfig.NativeEndpoints(address));

    [Fact]
    public void View_only_sets_read_only_on_the_profiles_account_exactly_as_android_does()
    {
        var bundle = ConnectFlow.ViewOnlyBundle(Bundle());
        using var doc = JsonDocument.Parse(bundle);
        var account = doc.RootElement.GetProperty("profile").GetProperty("account");
        Assert.True(account.GetProperty("read_only").GetBoolean());
        // Nothing else moves.
        Assert.Equal(50123456, account.GetProperty("login").GetInt64());
        Assert.Equal("Example-Live 2", account.GetProperty("server").GetString());
        Assert.Equal("real", account.GetProperty("mode").GetString());
        Assert.Equal("198.51.100.7:443", doc.RootElement.GetProperty("address").GetString());
        Assert.Equal(Environment, doc.RootElement.GetProperty("profile").GetProperty("environment").GetString());

        var a = ConnectionConfig.ImportNative(bundle);
        Assert.True(a.ViewOnly);
        Assert.Contains("\"read_only\":true", a.NativeProfile);
        Assert.Equal("50123456 on Example-Live 2, real money, view only", AccountWords.ByLine(a));
    }

    [Fact]
    public void The_line_under_a_name_says_real_money_or_demo()
    {
        Assert.Equal("50123456 on Example-Live 2, real money", AccountWords.ByLine(ConnectionConfig.ImportNative(Bundle())));
        Assert.Equal("7 on Example-Demo, demo", AccountWords.ByLine(ConnectionConfig.ImportNative(Bundle(7, "Example-Demo", "demo"))));
    }

    [Fact]
    public void A_nickname_is_trimmed_capped_and_never_blank()
    {
        var list = new List<TradingAccount> { new("a", "Main", 5, "S", "", ""), new("b", "Other", 6, "T", "", "") };
        Assert.Equal("Prop 1", Accounts.Rename(list, "a", "  Prop 1 ")[0].Name);
        Assert.Equal("5 on S", Accounts.Rename(list, "a", "   ")[0].Name);
        Assert.Equal(30, Accounts.Rename(list, "a", new string('x', 80))[0].Name.Length);
        Assert.Equal("Other", Accounts.Rename(list, "a", "Prop 1")[1].Name);
    }

    [Fact]
    public void A_new_login_keeps_the_same_row()
    {
        var saved = ConnectionConfig.ImportNative(Bundle()) with { Id = "acct-keep", Name = "Main" };
        var fresh = ConnectionConfig.ImportNative(Bundle(address: "203.0.113.9:443"));
        var updated = Accounts.WithFreshDetails(saved, fresh);
        Assert.Equal("acct-keep", updated.Id);
        Assert.Equal("Main", updated.Name);
        Assert.Equal("203.0.113.9:443", updated.NativeAddress);
    }

    [Fact]
    public void Accounts_registered_with_the_brand_and_not_yet_on_this_pc_are_offered_to_log_in_to()
    {
        var saved = new List<TradingAccount> { new("a", "Main", 50123456, "Example-Live 2", "", "") };
        var registered = new List<HubAccount>
        {
            new(41, 50123456, "example-live 2", "Vantage", "real"), // already on this PC, whatever the letter case
            new(42, 60999111, "Example-Demo", "Vantage", "demo"),
            new(43, 60999111, "Example-Demo", "Vantage", "demo"),   // listed twice by the hub: offered once
            new(44, 50123456, "Example-Demo", "Vantage", "demo"),   // same number on another server is another account
        };
        var offered = Accounts.NotOnThisPc(registered, saved);
        Assert.Equal(new long[] { 42, 44 }, offered.Select(a => a.Id));
        Assert.Empty(Accounts.NotOnThisPc(new List<HubAccount>(), saved));
    }

    [Fact]
    public void The_switcher_shows_a_nickname_over_the_login_and_server()
    {
        var a = new TradingAccount("a", "Main", 50123456, "Example-Live 2", "", "");
        Assert.Equal("50123456 · Example-Live 2", Accounts.Detail(a));
        Assert.Equal("60999111 · Example-Demo, demo", Accounts.Detail(new HubAccount(42, 60999111, "Example-Demo", "Vantage", "demo")));
        Assert.Equal("50123456 · Example-Live 2, real money", Accounts.Detail(new HubAccount(41, 50123456, "Example-Live 2", "", "real")));
    }

    [Fact]
    public void The_saved_book_holds_no_password_field()
    {
        var book = new AccountBook();
        book.Upsert(ConnectionConfig.ImportNative(Bundle()));
        var json = book.ToJson();
        Assert.DoesNotContain("password", json, StringComparison.OrdinalIgnoreCase);
        var back = AccountBook.FromJson(json);
        Assert.Single(back.Accounts);
        Assert.Equal(50123456, back.Accounts[0].MtLogin);
        Assert.Equal("", AccountBook.FromJson("garbage").ActiveId);
    }
}
