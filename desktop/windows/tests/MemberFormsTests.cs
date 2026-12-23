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
