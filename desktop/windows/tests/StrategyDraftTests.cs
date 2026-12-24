using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class StrategyDraftTests
{
    /// <summary>A strategy as the engine writes it, with fields this app does not know (the web builder's own fixture).</summary>
    private const string Full = """{"id":"s-full","name":"Gold full","enabled":true,"symbols":["XAUUSD","NAS100"],"timeframe":"M15","entry":{"kind":"structure_break","kinds":["bos","choch"]},"with_bias_only":true,"risk_pct":0.5,"stop":{"mode":"atr","multiple":1.5},"tp_r":2,"session":{"start_minute":420,"end_minute":1200,"days":[true,true,true,true,true,false,false]},"max_positions":1,"cooldown_bars":3,"daily_loss_stop":0,"evidence":{"folds":4,"oos_sharpe":0.8,"deflated":0.62,"passed":true},"exit_h1_against":null,"silence_posts":{"entries":true},"alert":true,"exits":{"breakeven_r":1,"lock_r":0.05,"trail_after_r":1.5,"trail_atr":1,"target_at_level":true,"level_min_r":0.5,"level_buffer_atr":0.1,"pyramid":{"step_r":1,"max_adds":2,"require_protected":true,"lot_rule":{"rule":"same"}}},"confirmations":[{"kind":"ema_trend","fast":20,"slow":50,"timeframe":"H1"},{"kind":"rsi","period":14,"min":50,"max":80,"mirror":true},{"kind":"atr_band","period":14,"min_pips":10,"max_pips":0},{"kind":"htf_bias","timeframe":"H4"},{"kind":"near_level","levels":"period_levels","max_atr":0.5},{"kind":"away_from_level","max_atr":1},{"kind":"candle","pattern":"engulfing"}],"also":[{"kind":"level_bounce","min_touches":2},{"kind":"trend_line_break","min_score":0.5},{"kind":"research","model":{"setup":"fvg_retest","lookback":20}}],"combine":"any","within_bars":3,"future_field":{"kept":[1,2,3]}}""";
    private static JsonObject Whole() => (JsonObject)JsonNode.Parse(Full)!;

    private static void Same(string before, JsonObject after) => Assert.True(JsonNode.DeepEquals(JsonNode.Parse(before), after), after.ToJsonString());

    [Fact]
    public void TurningThingsOnAndOffAgainLeavesTheRestAsItWas()
    {
        var s = Whole();
        StrategyDraft.AddTrigger(s);
        StrategyDraft.RemoveTrigger(s, J.List(s, "also").Count);
        StrategyDraft.ChooseTarget(s, true);
        StrategyDraft.ChooseTarget(s, false);
        StrategyDraft.SetMode(s, "off");
        StrategyDraft.SetMode(s, "alert");
        StrategyDraft.SetChecks(s, J.List(s, "confirmations"));
        StrategyDraft.Guards[0].Set(s, 3);
        StrategyDraft.Guards[0].Set(s, 0);
        Same(Full, s);
    }

    [Fact]
    public void TheLastExitOffGivesTheTradesBackToTheAccount()
    {
        var s = StrategyDraft.New("a", new[] { "XAUUSD" });
        var before = s.ToJsonString();
        foreach (var x in StrategyDraft.Exits)
        {
            Assert.False(StrategyDraft.ExitOn(s, x));
            StrategyDraft.SetExit(s, x, true);
            Assert.True(StrategyDraft.ExitOn(s, x));
            foreach (var f in x.Fields) Assert.NotNull(StrategyDraft.ExitPart(s, x)[f.Key]);
        }
        foreach (var x in StrategyDraft.Exits) StrategyDraft.SetExit(s, x, false);
        Assert.Equal(before, s.ToJsonString());
    }

    [Fact]
    public void TheLastExtraTriggerTakesHowTheyCombineWithIt()
    {
        var s = StrategyDraft.New("a", new[] { "XAUUSD" });
        StrategyDraft.AddTrigger(s);
        StrategyDraft.Combine.Set(s, "any");
        StrategyDraft.Within.Set(s, 5);
        StrategyDraft.RemoveTrigger(s, 0);
        Assert.Equal(2, StrategyDraft.AllTriggers(s).Count);
        StrategyDraft.RemoveTrigger(s, 1);
        Assert.False(s.ContainsKey("also") || s.ContainsKey("combine") || s.ContainsKey("within_bars"));
        for (var i = 0; i < 9; i++) StrategyDraft.AddTrigger(s);
        Assert.Equal(StrategyDraft.MostTriggers, StrategyDraft.AllTriggers(s).Count);
    }

    [Fact]
    public void EveryChoiceHasWordsAndFieldsThatFitItsOwnUsualValues()
    {
        foreach (var kind in StrategyDraft.Triggers(true, "").Select(k => k.Key))
        {
            var e = StrategyDraft.Entry(kind);
            Assert.DoesNotContain("_", StrategyDraft.Words(e));
            foreach (var f in StrategyDraft.EntryFields(kind).Where(f => f.IsNumber)) Assert.Null(f.Typed(f.Words(e)).Problem);
        }
        foreach (var (kind, _) in StrategyDraft.Checks)
        {
            var c = StrategyDraft.Check(kind, "M15");
            Assert.DoesNotContain("_", StrategyDraft.CheckWords(c, "M15"));
            foreach (var f in StrategyDraft.CheckFields(kind, "M15").Where(f => f.IsNumber)) Assert.Null(f.Typed(f.Words(c)).Problem);
        }
        foreach (var (mode, _) in StrategyDraft.Stops)
        {
            var s = StrategyDraft.New("a", new[] { "XAUUSD" });
            s["stop"] = StrategyDraft.Stop(mode);
            Assert.DoesNotContain("_", StrategyDraft.StopWords(s));
        }
    }

    [Fact]
    public void AFieldSaysWhatItTakes()
    {
        var touches = StrategyDraft.EntryFields("level_bounce")[0];
        Assert.Equal("Touches the level needs: a whole number from 1 to 50.", touches.Typed("2.5").Problem);
        Assert.Equal(3, ChartBox.Num(touches.Typed("3").Value));
        Assert.NotNull(touches.Typed("").Problem);
    }

    [Fact]
    public void AnOlderStrategyWithNoAlertFieldKeepsNoneWhenAutomatic()
    {
        var s = (JsonObject)JsonNode.Parse("""{"id":"s-old","name":"Old one","enabled":false,"symbols":["XAUUSD"],"timeframe":"H1","entry":{"kind":"level_bounce","min_touches":3},"with_bias_only":false,"risk_pct":1,"stop":{"mode":"last_swing","pad_atr":0.25},"tp_r":1.5,"session":{"start_minute":0,"end_minute":0,"days":[true,true,true,true,true,false,false]},"max_positions":2,"cooldown_bars":0,"daily_loss_stop":50}""")!;
        s.Remove("alert");
        StrategyDraft.SetMode(s, "auto");
        Assert.False(s.ContainsKey("alert"));
        StrategyDraft.SetMode(s, "alert");
        Assert.Equal("alert", StrategyDraft.Mode(s));
        StrategyDraft.SetMode(s, "auto");
        Assert.Equal("auto", StrategyDraft.Mode(s));
    }

    [Fact]
    public void ReviewSaysWhatItDoes()
    {
        var lines = StrategyDraft.Summary(StrategyDraft.New("a", new[] { "XAUUSD" }));
        Assert.Equal("XAUUSD, M15", lines[0]);
        Assert.Equal("Enters on: Structure break (BOS or CHoCH)", lines[1]);
        Assert.Equal("Stop behind the signal candle, with 0.25 ATR of room. Target 2R", lines[3]);
        Assert.Equal("Mon Tue Wed Thu Fri, all day", lines[5]);
    }

    [Fact]
    public void DailyIndexSetupsAreOfferedOnlyThere()
    {
        var s = StrategyDraft.New("a", new[] { "NAS100" });
        Assert.DoesNotContain(StrategyDraft.SetupsFor(s, ""), x => x.Key == "turn_of_month");
        s["timeframe"] = "D1";
        Assert.Contains(StrategyDraft.SetupsFor(s, ""), x => x.Key == "turn_of_month");
        s["symbols"] = new JsonArray("NAS100", "XAUUSD");
        Assert.DoesNotContain(StrategyDraft.SetupsFor(s, ""), x => x.Key == "turn_of_month");
        Assert.Contains(StrategyDraft.SetupsFor(s, "liquidity_sweep"), x => x.Words == "Liquidity sweep");
    }

    [Fact]
    public void OrderFlowIsForBitcoinOnly()
    {
        Assert.DoesNotContain(StrategyDraft.ChecksFor(StrategyDraft.New("a", new[] { "XAUUSD" }), ""), c => c.Key == "flow");
        Assert.Contains(StrategyDraft.ChecksFor(StrategyDraft.New("a", new[] { "BTCUSD" }), ""), c => c.Key == "flow");
    }

    [Theory]
    [InlineData("08:30", 510)]
    [InlineData("24:00", 1440)]
    [InlineData("8:3", null)]
    [InlineData("25:00", null)]
    public void TimesAreReadAsHoursAndMinutes(string typed, int? minute) => Assert.Equal(minute, StrategyDraft.Minute(typed));

    [Fact]
    public void CopiesFollowTheirOriginal()
    {
        static JsonObject S(string id, string from = "") => new() { ["id"] = id, ["split_from"] = from };
        Assert.Equal(new[] { "a", "a1", "b", "c1" }, StrategyDraft.Order(new[] { S("a"), S("b"), S("a1", "a"), S("c1", "c") }).Select(x => J.S(x.Strategy, "id")));
    }

    [Fact]
    public void PuttingOneBackLeavesTheOthersAndAddsItsMarket()
    {
        var settings = (JsonObject)JsonNode.Parse("""{"x":1,"symbols":["eurusd"],"strategies":[{"id":"a","symbols":["EURUSD"]},{"id":"b"}]}""")!;
        StrategyDraft.Put(settings, new JsonObject { ["id"] = "a", ["symbols"] = new JsonArray("EURUSD", "XAUUSD") });
        Assert.Equal(new[] { "a", "b" }, J.List(settings, "strategies").Select(s => J.S(s, "id")));
        Assert.Equal(new[] { "eurusd", "XAUUSD" }, J.Words(settings, "symbols"));
        StrategyDraft.Remove(settings, "a");
        Assert.Single(J.List(settings, "strategies"));
    }

    [Fact]
    public void SomethingFoundIsAddedSwitchedOff()
    {
        var s = StrategyDraft.Fresh((JsonObject)JsonNode.Parse("""{"id":"","enabled":true,"symbols":[]}""")!, "new", "Name", "XAUUSD");
        Assert.Equal(("new", "off", "Name"), (J.S(s, "id"), StrategyDraft.Mode(s), J.S(s, "name")));
    }

    [Fact]
    public void ResultsCarryTheirSignAndArrow()
    {
        Assert.Equal(("▲ +2.40R", "▼ −1.10R", "0.00R"), (TestWords.R(2.4), TestWords.R(-1.1), TestWords.R(0)));
        Assert.Equal(("▲ +4.2", "—", "▼ −1.0"), (TestWords.Cell(new JsonObject { ["total_r"] = 4.2 }), TestWords.Cell(new JsonObject { ["invalid"] = "no" }), TestWords.Cell(new JsonObject { ["total_r"] = -1 })));
        Assert.Equal("66%", TestWords.Won(new JsonObject { ["wins"] = 2, ["losses"] = 1 }).Replace("67", "66"));
        Assert.Equal("—", TestWords.Won(null));
    }

    [Fact]
    public void MoneyIsLeftOutWhenNoTradeWasSized()
    {
        Assert.Equal("", TestWords.Money(JsonNode.Parse("""{"money":{"trades_sized":0}}""")));
        var r = JsonNode.Parse("""{"money":{"trades_sized":2,"currency":"GBP","start_balance":10000,"end_balance":10420,"return_pct":4.2,"risk_pct":0.5,"max_drawdown_pct":3.1,"max_drawdown_days":2,"sharpe":1.2,"sortino":1,"calmar":-1,"sqn":1.4},"sample":[{"outcome":"win","profit":500},{"outcome":"loss","profit":-80},{"outcome":"open","profit":9}]}""");
        Assert.Equal("From £10,000 at 0.5% a trade: £10,420 (▲ +4.20%), largest drop ▼ −3.10% (up to 2 days below a high). Sharpe 1.20, Sortino 1.00, Calmar −1.00, SQN 1.40.", TestWords.Money(r));
        Assert.Equal(new double[] { 10000, 10500, 10420 }, TestWords.Balance(r));
    }

    [Fact]
    public void TheBestHoursCopyIsOffAndItsOwn()
    {
        var copy = TestWords.HoursCopy(Whole(), new JsonArray(1, 31, 0, 0, 33, 0, 0), "n");
        Assert.Equal("off", StrategyDraft.Mode(copy));
        Assert.False(copy.ContainsKey("evidence"));
        Assert.Equal(new[] { true, true, false, false, true, false, false }, StrategyDraft.DaysOf(copy));
        Assert.Equal("chosen UK hours", StrategyDraft.Summary(copy)[5].Split(", ")[1]);
    }
}
