using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class MemberFormsTests
{
    [Fact]
    public void A_new_password_is_long_enough_and_repeated()
    {
        Assert.NotNull(MemberForms.NewPassword("", "0123456789", "0123456789"));
        Assert.Contains("10", MemberForms.NewPassword("a", "012345678", "012345678"));
        Assert.Contains("match", MemberForms.NewPassword("a", "0123456789", "0123456780"));
        Assert.Null(MemberForms.NewPassword("a", "0123456789", "0123456789"));
    }

    [Fact]
    public void Deleting_needs_the_word_and_the_password()
    {
        Assert.NotNull(MemberForms.Delete("", "DELETE"));
        Assert.NotNull(MemberForms.Delete("x", "delete"));
        Assert.Null(MemberForms.Delete("x", " DELETE "));
    }

    [Theory]
    [InlineData("https://t.me/bot?start=1", true)]
    [InlineData("http://t.me/bot", false)]
    [InlineData("https://t.me.evil.com/bot", false)]
    [InlineData("https://t.me@evil.com/", false)]
    [InlineData("tg://resolve", false)]
    public void Only_a_real_telegram_link_is_opened(string url, bool good) => Assert.Equal(good, MemberForms.TelegramLink(url) is not null);

    [Fact]
    public void The_bar_keeps_one_to_five()
    {
        var (tabs, why) = MemberForms.Bar(Places.UsualTabs, "rules", true);
        Assert.NotNull(why);
        Assert.Equal(Places.UsualTabs, tabs);
        (tabs, why) = MemberForms.Bar(Places.UsualTabs, "signals", false);
        Assert.Null(why);
        Assert.DoesNotContain("signals", tabs);
        Assert.Contains("rules", MemberForms.Bar(tabs, "rules", true).Tabs);
        Assert.NotNull(MemberForms.Bar(new[] { "home" }, "home", false).Why);
    }

    [Fact]
    public void The_ai_waits_unless_it_says_buy_or_sell_and_may()
    {
        AiView V(string action, bool may) => AiView.Read(new JsonObject { ["symbol"] = "XAUUSD", ["action"] = action, ["discipline"] = new JsonObject { ["allow_execution"] = may } })!;
        Assert.True(V("BUY", true).Allowed);
        Assert.False(V("BUY", false).Allowed);
        Assert.False(V("WAIT", true).Allowed);
        Assert.Equal("▼ Sell", V("SELL", true).Call);
        Assert.Null(AiView.Read(null));
        Assert.Equal("—", AiView.Price(0));
        Assert.Equal("1.08500", AiView.Price(1.085));
    }

    [Fact]
    public void AFirmsLimitsInMoneyAreSentAsTypedWithNothingFilledIn()
    {
        var own = new OwnLimits(JsonNode.Parse("""{"enabled":false,"initial_balance":9000,"max_trade_risk_pct":1.5,"blocked_utc_hours":[19]}""") as JsonObject);
        Assert.Equal("Enter the starting balance of the account.", own.Build().Why);
        own["start"] = "50,000";
        own["total"] = "2000";
        own["lock"] = "50000";
        var sent = own.Build().Rules!;
        Assert.Equal(50000, J.D(sent, "initial_balance"));
        Assert.Equal(0, J.D(sent, "max_trade_risk_pct"));
        Assert.Equal(19, (int)J.Numbers(sent, "blocked_utc_hours")[0]);
        Assert.Null(J.O(sent, "custom")!["lock_at"]);
        own.Trail = true;
        Assert.Equal(50000, J.D(J.O(own.Build().Rules, "custom"), "lock_at"));
        own["daily"] = "-5";
        Assert.StartsWith("Most you may lose in a day", own.Build().Why);
        sent["day_reset"] = "chicago";
        Assert.Equal(("50000", "2000", "", "chicago"), (new OwnLimits(sent)["start"], new OwnLimits(sent)["total"], new OwnLimits(sent)["daily"], new OwnLimits(sent).Reset));
        Assert.Contains("above the 50% allowed", OwnLimits.BestDay(JsonNode.Parse("""{"best":900,"total":1000,"share_pct":90,"cap_pct":50,"within":false,"needed":800}"""), v => $"{v}"));
        Assert.Contains("no profit", OwnLimits.BestDay(JsonNode.Parse("""{"share_pct":null,"cap_pct":50}"""), v => $"{v}"));
        Assert.Null(OwnLimits.BestDay(null, v => ""));
    }

    [Fact]
    public void TheAisTrackRecordShowsItsLossesAndLeavesOutWhatIsNotKnown()
    {
        var t = AiRecord.Figures(JsonNode.Parse("""{"finished":2,"calls":3,"won":0,"lost":2,"win_rate":0,"net_r":-2.2,"average_r":-1.1,"profit_factor":null,"max_drawdown_r":2.2,"worst_losing_run":2}"""));
        Assert.Equal(new[] { "2 of 3", "0 / 2", "0%", "−2.2 R", "−1.10 R", "—", "2.2 R", "2" }, t.Select(f => f.Value));
        var (title, detail) = AiRecord.Call(JsonNode.Parse("""{"side":"sell","symbol":"GER40","state":"stop","r":-1.2,"entry":20000,"stop":20010,"target":19980}"""));
        Assert.Equal("▼ Sell GER40: −1.2 R", title);
        Assert.StartsWith("Hit its stop. In at 20000.00", detail);
        // A withdrawn rule's calls stay, and say so.
        Assert.EndsWith("Called by a rule, since withdrawn.", AiRecord.Call(JsonNode.Parse("""{"side":"buy","symbol":"GER40","state":"open","made_by":"rule","withdrawn":true}""")).Detail);
        Assert.Equal("GER40, called by a rule, since withdrawn", AiRecord.Group(JsonNode.Parse("""{"symbol":"GER40","made_by":"rule","withdrawn":true}""")).Title);
    }

    [Fact]
    public void The_ais_limits_stay_in_range()
    {
        var l = new AiLimits();
        Assert.NotNull(l.Set("risk_per_trade_pct", "9"));
        Assert.NotNull(l.Set("max_consecutive_losses", "2.5"));
        Assert.Null(l.Set("risk_per_trade_pct", "1"));
        Assert.Equal(1, (double)l.Body()["risk_per_trade_pct"]!);
        Assert.Equal("3", l.Body()["max_consecutive_losses"]!.ToJsonString());
    }
}

public class StaffTests
{
    private static Dictionary<string, string> Event(params (string, string)[] over)
    {
        var f = new Dictionary<string, string> { ["title"] = "Meet", ["description"] = "", ["kind"] = "in_person", ["location"] = "Room", ["hub"] = "3", ["join"] = "", ["starts"] = "2027-03-10 18:00", ["ends"] = "2027-03-10 19:00", ["capacity"] = "", ["cutoff"] = "1.5", ["status"] = "scheduled" };
        foreach (var (k, v) in over) f[k] = v;
        return f;
    }

    [Fact]
    public void Sections_follow_what_the_member_may_do()
    {
        Assert.Empty(Staff.For(Array.Empty<string>()));
        Assert.Equal(new[] { "members", "users" }, Staff.For(new[] { "users.view" }).Select(s => s.Key));
        Assert.Equal(new[] { "users.view" }, Staff.Grantable(new[] { "users.view", "tenants.manage" }, false));
        Assert.Equal(2, Staff.Grantable(new[] { "users.view", "tenants.manage" }, true).Count);
        // Shown in plain words; one from a newer hub still reads as words.
        Assert.Equal("See members and users, Desk open late", Staff.PowerList(new[] { "users.view", "desk.open_late" }));
    }

    [Fact]
    public void An_event_is_checked_before_it_is_sent()
    {
        var o = Staff.Event(Event(), true, false, false);
        Assert.Equal(90, (long)o["cutoff_min"]!);
        Assert.Equal(3, (long)o["hub_id"]!);
        Assert.Null(o["capacity"]);
        Assert.False(o.ContainsKey("status"));
        Assert.Throws<InvalidOperationException>(() => Staff.Event(Event(("ends", "2027-03-10 17:00")), true, false, false));
        Assert.Throws<InvalidOperationException>(() => Staff.Event(Event(("kind", "online"), ("join", "http://x")), true, false, false));
        Assert.Throws<InvalidOperationException>(() => Staff.Event(Event(("starts", "tomorrow")), true, false, false));
        Assert.Throws<InvalidOperationException>(() => Staff.Event(Event(("capacity", "-4")), true, false, false));
    }

    [Fact]
    public void Times_and_numbers_read_back()
    {
        Assert.Equal("2027-03-10 18:00", Staff.Time(Staff.TimeMs("2027-03-10 18:00", "Starts")));
        Assert.Equal("[12,34]", Staff.Logins("12, 34").ToJsonString());
        Assert.Throws<InvalidOperationException>(() => Staff.Logins("12 x"));
        Assert.Null(Staff.Whole(" ", "x"));
    }

    [Fact]
    public void Nothing_is_called_working_that_was_not_seen()
    {
        Assert.DoesNotContain("✓", Staff.Health(null, null));
        Assert.DoesNotContain("✓", Staff.Health(new List<JsonObject>(), null));
        Assert.StartsWith("✕ 1 service is", Staff.Health(new List<JsonObject> { new() { ["up"] = false }, new() { ["up"] = true } }, null));
        Assert.StartsWith("▲", Staff.Health(new List<JsonObject> { new() { ["up"] = true } }, new JsonObject { ["enabled"] = true, ["failed_batches"] = 2 }));
        Assert.Equal("never", Staff.Ago(null, 5));
        Assert.Equal("2 min ago", Staff.Ago(1000, 121_000));
    }
}
