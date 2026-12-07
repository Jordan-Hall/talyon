using System.Text.Json;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>The JSON the engine is started with: the same as ConnectionConfig.host on Android for the same inputs.</summary>
public class HostConfigTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "kedge-tests-" + Guid.NewGuid().ToString("N"));

    public void Dispose()
    {
        if (Directory.Exists(_root)) Directory.Delete(_root, recursive: true);
    }

    private static TradingAccount Account() => ConnectionConfig.ImportNative(AccountsTests.Bundle()) with { Id = "acct-1", Name = "Main" };

    [Fact]
    public void The_config_is_what_android_builds_for_the_same_account()
    {
        var account = Account();
        var json = ConnectionConfig.Host(account, "example-pass-Zq7", _root, "desktop-abc", "tok123", requireFreshArm: true);

        var dir = Path.Combine(_root, account.StorageKey);
        var profile = Path.Combine(dir, "native-profile.json");
        static string J(string s) => JsonSerializer.Serialize(s, ConnectionConfig.Plain);
        // buildJsonObject in ConnectionConfig.kt, key for key and in its order.
        var expected =
            "{\"engine_id\":\"desktop-abc-b47839832565\",\"bind\":\"127.0.0.1:0\",\"token\":\"tok123\"," +
            $"\"data_dir\":{J(dir)},\"require_fresh_arm\":true,\"stream_on_demand\":true," +
            "\"transport\":{\"kind\":\"mt5_native\",\"address\":\"198.51.100.7:443\",\"client_build\":6182," +
            $"\"login_profile_path\":{J(profile)},\"login\":50123456,\"server\":\"Example-Live 2\",\"password\":\"example-pass-Zq7\"}}}}";
        Assert.Equal(expected, json);
    }

    [Fact]
    public void The_profile_file_is_written_in_the_accounts_own_folder_without_the_password()
    {
        var account = Account();
        ConnectionConfig.Host(account, "example-pass-Zq7", _root, "desktop-abc", "tok123", requireFreshArm: true);
        var path = Path.Combine(_root, account.StorageKey, "native-profile.json");
        var text = File.ReadAllText(path);
        Assert.DoesNotContain("example-pass-Zq7", text);
        using var doc = JsonDocument.Parse(text);
        Assert.Equal(4, doc.RootElement.EnumerateObject().Count());
        Assert.Equal(50123456, doc.RootElement.GetProperty("account").GetProperty("login").GetInt64());
    }

    [Fact]
    public void A_fresh_arm_is_asked_for_unless_told_otherwise()
    {
        var json = ConnectionConfig.Host(Account(), "p", _root, "e", "t", requireFreshArm: false);
        using var doc = JsonDocument.Parse(json);
        Assert.False(doc.RootElement.GetProperty("require_fresh_arm").GetBoolean());
        Assert.True(doc.RootElement.GetProperty("stream_on_demand").GetBoolean());
    }

    [Fact]
    public void The_only_connection_is_native_and_it_needs_a_password_and_a_profile()
    {
        var account = Account();
        Assert.Contains("Enter your MT5 login, server and password",
            Assert.Throws<ArgumentException>(() => ConnectionConfig.Host(account, "", _root, "e", "t", true)).Message);
        Assert.Contains("Sign in to Talyon",
            Assert.Throws<ArgumentException>(() => ConnectionConfig.Host(account with { NativeProfile = "" }, "p", _root, "e", "t", true, "Talyon")).Message);
        Assert.Contains("different account",
            Assert.Throws<ArgumentException>(() => ConnectionConfig.Host(account with { MtLogin = 9 }, "p", _root, "e", "t", true)).Message);
        using var doc = JsonDocument.Parse(ConnectionConfig.Host(account, "p", _root, "e", "t", true));
        Assert.Equal("mt5_native", doc.RootElement.GetProperty("transport").GetProperty("kind").GetString());
    }

    [Fact]
    public void A_view_only_account_carries_read_only_into_the_file_the_engine_reads()
    {
        var account = ConnectionConfig.ImportNative(ConnectFlow.ViewOnlyBundle(AccountsTests.Bundle()));
        ConnectionConfig.Host(account, "p", _root, "e", "t", true);
        using var doc = JsonDocument.Parse(File.ReadAllText(Path.Combine(_root, account.StorageKey, "native-profile.json")));
        Assert.True(doc.RootElement.GetProperty("account").GetProperty("read_only").GetBoolean());
    }

    [Fact]
    public void A_local_token_is_long_random_and_different_each_time()
    {
        var a = ConnectionConfig.NewToken();
        var b = ConnectionConfig.NewToken();
        Assert.NotEqual(a, b);
        Assert.True(a.Length >= 43);
        Assert.Matches("^[A-Za-z0-9_-]+$", a);
    }
}
