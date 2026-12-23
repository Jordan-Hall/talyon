using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>The same checks as web/src/trading/rule-draft.test.ts.</summary>
public class RuleDraftTests
{
    private static RuleDraft Good(RuleKind k) => RuleDraft.New(k.Key) with
    {
        Value = k.Unit is null ? "" : k.Key == "with_trend" ? "4" : OrderDraft.Plain(k.Quick![0]),
        Days = k.Key == "outside_hours" ? new[] { 1, 2 } : Array.Empty<int>(),
    };

    [Fact]
    public void Every_kind_can_be_written_and_opened_again_with_nothing_changed()
    {
        Assert.Equal(28, RuleDraft.Kinds.Count);
        foreach (var k in RuleDraft.Kinds)
        {
            var d = Good(k);
            Assert.True(d.Problem() is null, $"{k.Key}: {d.Problem()}");
            var rule = d.ToRule();
            rule["id"] = "r1";
            rule["free_until_ms"] = 5;
            var again = RuleDraft.FromRule((JsonObject)JsonNode.Parse(rule.ToJsonString())!);
            Assert.NotNull(again);
            Assert.True(JsonNode.DeepEquals(JsonNode.Parse(rule.ToJsonString()), JsonNode.Parse(again!.ToRule().ToJsonString())), $"{k.Key}: {again.ToRule().ToJsonString()}");
        }
    }

    [Fact]
    public void The_packs_can_be_saved_as_they_are()
    {
        Assert.Equal(7, RuleDraft.Packs.Count);
        foreach (var d in RuleDraft.Packs.SelectMany(p => p.Rules))
        {
            Assert.Null(d.Problem());
            Assert.DoesNotContain("…", string.Join(' ', d.Words()));
        }
    }

    [Fact]
    public void A_loss_is_sent_below_zero_and_its_later_steps_deeper()
    {
        var ladder = RuleDraft.Packs.First(p => p.Name == "Daily drawdown ladder").Rules[0];
        var rule = ladder.ToRule();
        Assert.Equal(-2, (double)rule["limit"]!["value"]!);
        Assert.Equal(60, (int)rule["action"]!["pause_minutes"]!);
        Assert.Equal(-3, (double)rule["then"]![0]!["after"]!["value"]!);
        Assert.Contains("more than 2%", (ladder with { Steps = new[] { ladder.Steps[0] with { Value = "2" } } }).Problem());
    }

    [Fact]
    public void Says_what_is_missing()
    {
        Assert.Equal("Type a number above 0.", RuleDraft.New("risk_pct").Problem());
        Assert.Equal("Type a number up to 20.", (RuleDraft.New("risk_pct") with { Value = "99" }).Problem());
        Assert.Contains("Pick the days", RuleDraft.New("outside_hours").Problem());
        Assert.Contains("both a from and a to", (RuleDraft.New("risk_pct") with { Value = "1", From = "08:00" }).Problem());
        Assert.Contains("A pause is", (RuleDraft.New("loss_streak") with { Value = "2", Does = "pause_minutes", Minutes = "0" }).Problem());
    }

    [Fact]
    public void Takes_a_decimal_comma_and_markets_typed_any_way()
    {
        var rule = (RuleDraft.New("risk_pct") with { Value = "0,5", Markets = "xauusd, btcusd" }).ToRule();
        Assert.Equal(0.5, (double)rule["limit"]!["value"]!);
        Assert.Equal("""["XAUUSD","BTCUSD"]""", rule["when"]!["symbols"]!.ToJsonString());
    }

    [Fact]
    public void Knows_a_rule_it_already_has()
    {
        var one = (RuleDraft.New("risk_pct") with { Value = "1" }).ToRule();
        var saved = (JsonObject)one.DeepClone();
        saved["id"] = "r1";
        Assert.False(RuleDraft.Same(one, (RuleDraft.New("risk_pct") with { Value = "2" }).ToRule()));
        Assert.True(RuleDraft.Same((RuleDraft.New("risk_pct") with { Value = "1" }).ToRule(), one));
    }

    [Fact]
    public void Steps_are_offered_only_where_one_can_follow()
    {
        var d = RuleDraft.New("loss_streak") with { Value = "2" };
        Assert.True(d.CanAddStep);
        Assert.Null((d with { Steps = new[] { d.NextStep() } }).Problem());
        Assert.False((d with { Does = "stop_for_day", Steps = new[] { new RuleStep("at_once", "", "close_trades") } }).CanAddStep);
        Assert.Empty((d with { Steps = new[] { d.NextStep() }, Markets = "XAUUSD" }).WithKind("risk_pct").Steps);
        Assert.Equal("XAUUSD", (d with { Markets = "XAUUSD" }).WithKind("risk_pct").Markets);
    }

    [Fact]
    public void Leaves_alone_a_rule_it_cannot_show_in_full()
    {
        JsonObject Rule() => (RuleDraft.New("risk_pct") with { Value = "1" }).ToRule();
        var other = Rule();
        other["limit"]!["metric"] = "something_new";
        Assert.Null(RuleDraft.FromRule(other));
        other = Rule();
        other["action"] = "something_new";
        Assert.Null(RuleDraft.FromRule(other));
        other = Rule();
        other["when"]!["hours"] = new JsonObject { ["from_min"] = 0, ["to_min"] = 60, ["zone"] = "tokyo" };
        Assert.Null(RuleDraft.FromRule(other));
    }
}
