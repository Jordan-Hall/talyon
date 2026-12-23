using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>What the engine on this PC reports (its local /state, /bars and tick events), and what the screens may show from it.</summary>
public class EngineStateTests
{
    private const string State = """
        {"login":50123456,"account_mode":"real","server":"Example-Live 2","currency":"GBP","balance":10240.5,"equity":10198.25,
         "margin":120.0,"margin_free":10078.25,"margin_level":8498.5,
         "positions":[{"ticket":991,"symbol":"XAUUSD+","side":"sell","volume":0.02,"price_open":2650.15,"sl":2660.0,"tp":0.0,"profit":-12.5,"swap":-0.3,"commission":-0.2,"time_open":1764400000,"comment":"x","magic":0}],
         "orders":[{"ticket":992,"symbol":"EURUSD+","kind":"buy_limit","volume":0.1,"price":1.0512,"sl":1.05,"tp":1.06,"time_setup":1764400100}],
         "specs":{"XAUUSD+":{"symbol":"XAUUSD+","digits":2,"point":0.01},"EURUSD+":{"symbol":"EURUSD+","digits":5,"point":0.00001}},
         "quotes":{"XAUUSD+":{"symbol":"XAUUSD+","time_ms":1764400200000,"bid":2651.10,"ask":2651.32}},
         "timestamp_ms":1764400200500,
         "engine":{"engine_id":"desktop-abc","armed":false,"transport":"mt5-native","transport_up":true,"broker_error":null}}
        """;

    [Fact]
    public void The_account_its_money_and_its_open_trades_are_read()
    {
        var s = EngineSnapshot.Parse(State)!;
        Assert.Equal(50123456, s.Login);
        Assert.Equal("Example-Live 2", s.Server);
        Assert.Equal("GBP", s.Currency);
        Assert.Equal(10240.5, s.Balance);
        Assert.Equal(10198.25, s.Equity);
        Assert.True(s.TransportUp);
        Assert.False(s.Armed);
        Assert.Null(s.BrokerError);

        var p = Assert.Single(s.Positions);
        Assert.Equal((991L, "XAUUSD+", false, 0.02, 2650.15, 2660.0, 0.0), (p.Ticket, p.Symbol, p.IsBuy, p.Volume, p.PriceOpen, p.Sl, p.Tp));
        Assert.Equal(-13.0, p.Net, 6);
        var o = Assert.Single(s.Orders);
        Assert.Equal((992L, "EURUSD+", "buy_limit", 0.1, 1.0512), (o.Ticket, o.Symbol, o.Kind, o.Volume, o.Price));
        Assert.True(o.IsBuy);
    }

    [Fact]
    public void Digits_and_prices_are_the_brokers_own_for_the_symbol_as_the_broker_names_it()
    {
        var s = EngineSnapshot.Parse(State)!;
        Assert.Equal(2, s.DigitsFor("XAUUSD"));
        Assert.Equal(5, s.DigitsFor("eurusd"));
        Assert.Null(s.DigitsFor("BTCUSD"));
        var q = s.QuoteFor("XAUUSD")!.Value;
        Assert.Equal(("XAUUSD", 2651.10, 2651.32, 1764400200000L), (q.Symbol, q.Bid, q.Ask, q.UpdatedMs));
        Assert.Null(s.QuoteFor("EURUSD"));
    }

    [Fact]
    public void A_refused_login_is_carried_and_garbage_reads_as_nothing()
    {
        var s = EngineSnapshot.Parse("{\"login\":0,\"engine\":{\"transport_up\":false,\"broker_error\":\"Invalid account or password\"}}")!;
        Assert.False(s.TransportUp);
        Assert.Equal("Invalid account or password", s.BrokerError);
        Assert.Empty(s.Positions);
        Assert.Null(EngineSnapshot.Parse("not json"));
        Assert.Null(EngineSnapshot.Parse("[]"));
    }

    [Fact]
    public void A_tick_event_is_a_quote_under_the_charts_own_name()
    {
        var q = EngineSnapshot.ParseTick("{\"symbol\":\"XAUUSD+\",\"time_ms\":1764400200000,\"bid\":2651.1,\"ask\":2651.3}")!.Value;
        Assert.Equal("XAUUSD+", q.Symbol);
        Assert.Equal(2651.1, q.Bid);
        Assert.Equal(1764400200000, q.UpdatedMs);
        Assert.Null(EngineSnapshot.ParseTick("{\"symbol\":\"X\",\"bid\":0,\"ask\":0}"));
        Assert.True(EngineSnapshot.SameMarket("XAUUSD+", "xauusd"));
        Assert.True(EngineSnapshot.SameMarket("XAUUSD.r", "XAUUSD"));
        Assert.False(EngineSnapshot.SameMarket("XAUUSD", "XAGUSD"));
        Assert.False(EngineSnapshot.SameMarket("EURUSD", "EUR"));
    }

    [Fact]
    public void The_brokers_figures_are_shown_only_for_the_account_that_was_chosen()
    {
        var s = EngineSnapshot.Parse(State)!;
        Assert.True(AccountView.ShowsBroker(s, expectedLogin: 50123456));
        // Another account's balance is never shown under this account's name.
        Assert.False(AccountView.ShowsBroker(s, expectedLogin: 60999111));
        Assert.False(AccountView.ShowsBroker(null, 50123456));
        Assert.False(AccountView.ShowsBroker(s with { TransportUp = false }, 50123456));
        Assert.False(AccountView.ShowsBroker(s, 0));
    }

    internal static EngineSnapshot Snapshot(long login, bool armed) => EngineSnapshot.Parse(State)! with { Login = login, Armed = armed, TransportUp = true };

    [Fact]
    public void The_status_line_says_whose_prices_are_on_screen()
    {
        var account = new TradingAccount("acct-1", "Main", 50123456, "Example-Live 2", "", "");
        var connected = new AccountStatus(Link.Connected, "Connected", "Balance £1.00");
        Assert.Equal("● Your broker's prices: Main, 50123456 on Example-Live 2. Disarmed.", AccountView.StatusLine(account, connected, "● Live prices."));
        Assert.Equal("● Live prices. Public prices, not your broker's. Main: Logging in to the broker…",
            AccountView.StatusLine(account, new AccountStatus(Link.Connecting, "Logging in to the broker…", ""), "● Live prices."));
        Assert.Equal("● Live prices. Public prices, not your broker's. Main: Broker login failed.",
            AccountView.StatusLine(account, new AccountStatus(Link.Down, "Broker login failed", ""), "● Live prices."));
        // Pretend money is never called armed or disarmed.
        var paper = account with { PaperId = 4, Name = "10k" };
        Assert.Equal("● Live prices. 10k, paper account: pretend money.", AccountView.StatusLine(paper, connected with { Armed = true }, "● Live prices."));
        Assert.Equal("● Live prices. 10k, paper account: pretend money. Trading is paused.", AccountView.StatusLine(paper, connected, "● Live prices."));
        Assert.Equal("● Live prices. No account in use.", AccountView.StatusLine(null, null, "● Live prices."));
    }

    [Fact]
    public void An_open_trade_reads_as_a_sentence_with_its_result_in_the_accounts_currency()
    {
        var s = EngineSnapshot.Parse(State)!;
        Assert.Equal("▼ Sell 0.02 Gold at 2650.15", AccountView.PositionTitle(s.Positions[0], 2));
        Assert.Equal("▼ −£13.00", AccountView.PositionResult(s.Positions[0], "GBP"));
        Assert.Equal("Stop 2660.00 · No target", AccountView.PositionDetail(s.Positions[0], 2));
        Assert.Equal("▲ Buy limit 0.10 EUR/USD at 1.05120", AccountView.OrderTitle(s.Orders[0], 5));
    }
}
