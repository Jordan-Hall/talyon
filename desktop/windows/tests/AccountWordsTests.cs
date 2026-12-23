using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>The account card's words, the same as the Android app's (ui/ConnectionsPanel.kt) with "PC" for "phone".</summary>
public class AccountWordsTests
{
    private static AccountStatus Status(bool connected = false, bool brokerUp = false, double balance = 0, string currency = "",
        string? brokerMessage = null, string? sessionError = null, string? engineError = null, bool engineRunning = false,
        long expectedLogin = 0, long engineLogin = 0) =>
        AccountWords.Status(connected, brokerUp, balance, currency, brokerMessage, sessionError, engineError, engineRunning, expectedLogin, engineLogin);

    [Fact]
    public void Connected_shows_the_balance_in_the_accounts_own_currency()
    {
        var s = Status(connected: true, brokerUp: true, balance: 10240, currency: "GBP", engineRunning: true, expectedLogin: 50123456, engineLogin: 50123456);
        Assert.Equal(new AccountStatus(Link.Connected, "Connected", "Balance £10,240.00"), s);
    }

    [Fact]
    public void A_different_login_on_the_engine_is_never_connected_and_never_shows_its_balance()
    {
        var s = Status(connected: true, brokerUp: true, balance: 99999, currency: "USD", engineRunning: true, expectedLogin: 50123456, engineLogin: 60999111);
        Assert.Equal(Link.Down, s.Link);
        Assert.Equal("Not on this account", s.Title);
        Assert.Equal("This PC is still connected to 60999111. Log in again to move it to this account. Do not arm until this card says Connected.", s.Detail);
        Assert.DoesNotContain("99,999", s.Detail);
    }

    [Fact]
    public void A_refused_login_says_why_and_how_to_fix_it()
    {
        var s = Status(connected: true, brokerMessage: "Invalid account or password.", engineRunning: true, expectedLogin: 1, engineLogin: 0);
        Assert.Equal(new AccountStatus(Link.Down, "Broker login failed",
            "Invalid account or password. Log in again to re-enter the password, or check the login and server."), s);
    }

    [Fact]
    public void An_engine_that_could_not_start_is_not_connected()
    {
        var s = Status(engineError: "The connection could not start");
        Assert.Equal(new AccountStatus(Link.Down, "Not connected",
            "The connection could not start. Log in again to re-enter the password, or check the login and server."), s);
    }

    [Fact]
    public void Waiting_for_the_broker_and_starting_have_their_own_words()
    {
        Assert.Equal(new AccountStatus(Link.Connecting, "Logging in to the broker…", "This can take up to a minute."), Status(connected: true, engineRunning: true));
        Assert.Equal(new AccountStatus(Link.Connecting, "Connecting…", "Starting the connection on this PC."), Status(engineRunning: true));
        Assert.Equal(new AccountStatus(Link.Down, "Not connected", "Log in to connect this account."), Status());
        Assert.Equal(new AccountStatus(Link.Down, "Not connected", "No answer. Log in again to re-enter the password, or check the login and server."),
            Status(sessionError: "No answer."));
    }

    [Fact]
    public void A_login_that_never_reached_the_broker_is_not_called_a_refused_password()
    {
        var unreachable = AccountWords.LastLogin("transport unavailable: cannot reach the broker (connect: No connection could be made. (os error 10061)).");
        Assert.False(unreachable.PasswordRefused);
        Assert.Equal("The last login did not reach your broker: transport unavailable: cannot reach the broker (connect: No connection could be made. (os error 10061)).", unreachable.Line);
        Assert.False(AccountWords.LastLogin("the broker did not answer: timed out").PasswordRefused);

        var refused = AccountWords.LastLogin("Invalid account or password");
        Assert.True(refused.PasswordRefused);
        Assert.Equal("The broker refused the last login: Invalid account or password.", refused.Line);
    }

    [Fact]
    public void Logging_in_to_the_account_in_use_is_not_a_switch()
    {
        Assert.Null(AccountWords.Switch(inUse: true, leavingName: "Main", toName: "Main", armed: false));
    }

    [Fact]
    public void A_switch_names_the_account_being_left()
    {
        var w = AccountWords.Switch(inUse: false, leavingName: "Main", toName: "Demo practice", armed: false)!;
        Assert.Equal("This leaves Main. Demo practice starts disarmed until you arm it.", w.Warning);
        Assert.Equal("Switch to Demo practice", w.Action);
        Assert.False(w.Loud);
    }

    [Fact]
    public void Leaving_an_armed_account_is_said_loudly_on_the_warning_and_the_button()
    {
        var w = AccountWords.Switch(inUse: false, leavingName: "Main", toName: "Demo practice", armed: true)!;
        Assert.Equal("Main is armed and trading on its own. Switching disarms it, and Demo practice starts disarmed until you arm it.", w.Warning);
        Assert.Equal("Disarm Main and switch", w.Action);
        Assert.True(w.Loud);
        Assert.StartsWith("the account in use is armed", AccountWords.Switch(false, " ", "B", true)!.Warning);
    }

    [Fact]
    public void Paper_is_never_called_armed_or_disarmed()
    {
        Assert.Equal("This leaves Main. 10k uses pretend money.", AccountWords.Switch(false, "Main", "10k", false, toPaper: true)!.Warning);
        var leaving = AccountWords.Switch(false, "10k", "Main", armed: true, leavingPaper: true)!;
        Assert.Equal("This leaves 10k. Its trades stay as they are. Main starts disarmed until you arm it.", leaving.Warning);
        Assert.False(leaving.Loud);
        Assert.Equal("Main is armed and trading on its own. Switching disarms it, and 10k uses pretend money.", AccountWords.Switch(false, "Main", "10k", true, toPaper: true)!.Warning);
        Assert.DoesNotContain("arm", Arming.Off(paper: true).Why + Arming.Off(paper: true).Fix + Arming.Word(true, false, true) + Arming.Word(true, false, false) + Arming.While(true));
    }

    [Fact]
    public void Only_a_paper_account_is_switched_on_by_itself_and_only_once()
    {
        var paper = new TradingAccount("paper-4", "10k", 4, "Paper", "", "") { PaperId = 4 };
        var broker = new TradingAccount("acct-1", "Main", 4, "Example-Demo", "", "");
        var state = EngineStateTests.Snapshot(login: 4, armed: false);
        Assert.True(Arming.ByItself(paper, state, tried: false));
        Assert.False(Arming.ByItself(paper, state, tried: true));
        Assert.False(Arming.ByItself(paper, state with { Armed = true }, false));
        Assert.False(Arming.ByItself(paper, state with { TransportUp = false }, false));
        Assert.False(Arming.ByItself(paper, state with { Login = 5 }, false));
        Assert.False(Arming.ByItself(paper, null, false));
        Assert.False(Arming.ByItself(broker, state, false));
        Assert.False(Arming.ByItself(broker with { MtServer = "Example-Live" }, state, false));
    }

    [Fact]
    public void Removing_says_what_is_deleted_and_what_is_not_touched()
    {
        var a = new TradingAccount("acct-1", "Main", 50123456, "Example-Live 2", "", "");
        Assert.Equal("This deletes the saved connection to 50123456 on Example-Live 2 from this PC, with anything saved to sign in to it. " +
            "The broker account, its positions and its orders are not touched. To use it again, add it again.", AccountWords.Remove(a));
    }

    [Fact]
    public void Signed_out_says_plainly_that_connecting_needs_a_sign_in()
    {
        Assert.Equal("Sign in to Talyon first. Your Talyon account tells this PC how to reach your broker's server. " +
            "Your MT5 password is not part of that: it stays on this PC.", AccountWords.NeedsSignIn("Talyon"));
    }

    [Theory]
    [InlineData("VantageMarkets-Live 3", true)]
    [InlineData("VantageMarkets-Demo", false)]
    [InlineData("Some-CONTEST", false)]
    [InlineData("Exness-MT5Trial8", false)]
    [InlineData("FTMO-Server3", true)]
    public void Real_money_goes_by_the_brokers_server_name(string server, bool real) => Assert.Equal(real, AccountWords.LooksReal(server));

    [Theory]
    [InlineData(1234.5, "GBP", false, "£1,234.50")]
    [InlineData(-2.13, "USD", false, "−$2.13")]
    [InlineData(5.0, "EUR", true, "+€5.00")]
    [InlineData(4.1, "CHF", false, "4.10 CHF")]
    [InlineData(4.1, "", false, "4.10")]
    [InlineData(-0.001, "GBP", true, "£0.00")]
    public void Money_is_written_in_its_own_currency(double value, string currency, bool signed, string expected) =>
        Assert.Equal(expected, Money.Format(value, currency, signed));

    [Fact]
    public void A_server_row_says_whose_it_is_and_what_kind()
    {
        var found = HubClient.ReadServers("""
            {"servers":[{"name":"ICMarketsSC-Demo","company":"Raw Trading Ltd","mode":"demo","addresses":["203.0.113.3:443"]},
                        {"name":"ICMarketsSC-Old","company":"Raw Trading Ltd","mode":"real","addresses":[]}],
             "suggested":[{"name":"XM","query":"XMGlobal"}],"truncated":true}
            """);
        Assert.Equal(new[] { "ICMarketsSC-Demo · Raw Trading Ltd · Demo", "ICMarketsSC-Old · Raw Trading Ltd · Not reachable" }, found.Servers.Select(s => s.Label));
        Assert.Equal(new SuggestedBroker("XM", "XMGlobal"), found.Suggested.Single());
        Assert.True(found.Truncated);
        Assert.Throws<HubError>(() => HubClient.ReadServers("{}"));
    }
}
