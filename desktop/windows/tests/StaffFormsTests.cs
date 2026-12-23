using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class StaffFormsTests
{
    private static readonly TimeZoneInfo London = TimeZoneInfo.FindSystemTimeZoneById("GMT Standard Time");
    private static long At(string utc) => DateTimeOffset.Parse(utc + "Z", System.Globalization.CultureInfo.InvariantCulture).ToUnixTimeMilliseconds();
    private static JsonObject O(string json) => JsonNode.Parse(json)!.AsObject();

    [Fact]
    public void A_weekly_series_keeps_its_hour_when_the_clocks_change()
    {
        // 18:30 in London is 18:30 UTC before 28 March 2027 and 17:30 UTC after it.
        Assert.Equal(new[] { At("2027-03-24 18:30"), At("2027-03-31 17:30") }, StaffForms.Repeats(At("2027-03-17 18:30"), "week", 3, London));
    }

    [Fact]
    public void A_monthly_series_leaves_out_months_without_the_date()
    {
        Assert.Equal(new[] { At("2027-03-31 17:00"), At("2027-05-31 17:00") }, StaffForms.Repeats(At("2027-01-31 18:00"), "month", 3, London));
    }

    [Theory]
    [InlineData("1")]
    [InlineData("53")]
    [InlineData("")]
    [InlineData("x")]
    public void A_series_has_from_2_to_52_dates(string typed) => Assert.Throws<InvalidOperationException>(() => StaffForms.Repeat(0, "week", typed, London));

    [Fact]
    public void One_date_only_sends_no_series()
    {
        Assert.Null(StaffForms.Repeat(0, "", "4", London));
        var o = StaffForms.Repeat(At("2027-03-17 18:30"), "week", "52", London)!;
        Assert.Equal(51, o["starts_ms"]!.AsArray().Count);
        Assert.Equal(52, J.D(o, "count"));
    }

    [Fact]
    public void Learning_steps_are_checked_before_they_are_sent()
    {
        Assert.Equal("{\"kind\":\"link\",\"title\":\"Read\",\"url\":\"https://a.example/x\",\"course_id\":\"\",\"note\":\"n\"}", StaffForms.Step(1, "link", " Read ", "https://a.example/x", "", "n").ToJsonString());
        Assert.StartsWith("Step 2", Assert.Throws<InvalidOperationException>(() => StaffForms.Step(2, "link", "Read", "", "", "")).Message);
        Assert.Throws<InvalidOperationException>(() => StaffForms.Step(1, "note", "", "", "", ""));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Step(1, "note", "a", "http://a.example", "", ""));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Step(1, "course", "a", "", "a b", ""));
    }

    [Fact]
    public void A_lesson_has_every_field_the_hub_reads_and_keeps_what_the_form_does_not_show()
    {
        var made = StaffForms.Lesson("gold", 1, "Open", "", "s", "words", "", null);
        foreach (var key in new[] { "id", "title", "minutes", "format", "summary", "body_md" }) Assert.True(made.ContainsKey(key), key);
        Assert.StartsWith("custom:gold:", J.S(made, "id"));
        Assert.Equal("read", J.S(made, "format"));
        var drill = O("""{"id":"d1","title":"a","minutes":3,"format":"drill","summary":"","body_md":"x","drill_id":"dr","video_url":"https://v.example/1"}""");
        var kept = StaffForms.Lesson("gold", 2, "b", "7", "", "y", "", drill);
        Assert.Equal(("d1", "drill", "dr", 7d), (J.S(kept, "id"), J.S(kept, "format"), J.S(kept, "drill_id"), J.D(kept, "minutes")));
        Assert.False(kept.ContainsKey("video_url"));
        Assert.Equal("a", J.S(drill, "title"));
        Assert.Equal("video", J.S(StaffForms.Lesson("gold", 1, "a", "5", "", "", "https://v.example/1", null), "format"));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Lesson("gold", 1, "a", "5", "", "", "", null));
    }

    [Fact]
    public void A_course_needs_a_lesson_and_a_plain_id()
    {
        Assert.Equal("london-gold", StaffForms.CourseId(" London Gold! "));
        Assert.Throws<InvalidOperationException>(() => StaffForms.CourseId("!!"));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Course("a", "A", "", true, null, Array.Empty<JsonObject>()));
        var o = StaffForms.Course("a", "A", "s", false, 12, new[] { O("""{"id":"x"}""") });
        Assert.Equal((12d, false), (J.D(o, "sort_order"), J.B(o, "published", true)));
    }

    [Fact]
    public void The_bots_token_is_sent_only_when_it_is_replaced()
    {
        var g = StaffForms.Group(1, " -1001 ", "Gold", "https://t.me/+abc");
        Assert.Equal("-1001", g["chat_id"]!.GetValue<string>());
        Assert.False(StaffForms.Bot("preserve", "typed-by-mistake", new[] { g }).ContainsKey("bot_token"));
        Assert.Equal("1:a", J.S(StaffForms.Bot("change", " 1:a ", Array.Empty<JsonObject>()), "bot_token"));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Bot("change", "1: a", Array.Empty<JsonObject>()));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Bot("change", "", Array.Empty<JsonObject>()));
        var cleared = StaffForms.Bot("clear", "", new[] { StaffForms.Group(1, "5", "", "") });
        Assert.Empty(cleared["groups"]!.AsArray());
        Assert.Throws<InvalidOperationException>(() => StaffForms.Bot("preserve", "", new[] { StaffForms.Group(1, "5", "", ""), StaffForms.Group(2, "5", "", "") }));
    }

    [Theory]
    [InlineData("0", "")]
    [InlineData("-0", "")]
    [InlineData("9223372036854775808", "")]
    [InlineData("12a", "")]
    [InlineData("5", "http://t.me/a")]
    [InlineData("5", "https://t.me.evil.example/a")]
    [InlineData("5", "https://me:pw@t.me/a")]
    [InlineData("5", "https://t.me/a#b")]
    public void A_group_with_a_wrong_number_or_link_is_not_sent(string chat, string link) => Assert.Throws<InvalidOperationException>(() => StaffForms.Group(1, chat, "", link));

    [Fact]
    public void A_save_counts_only_when_the_version_went_up()
    {
        Assert.True(StaffForms.Newer("9", "10"));
        Assert.True(StaffForms.Newer("9223372036854775806", "9223372036854775807"));
        Assert.False(StaffForms.Newer("9", "9"));
        Assert.False(StaffForms.Newer("9", ""));
    }

    [Fact]
    public void Money_for_partners_is_whole_pence()
    {
        Assert.Equal(("£1,250", "£0.50", "−£3.20"), (StaffForms.Pounds(125000), StaffForms.Pounds(50), StaffForms.Pounds(-320)));
        Assert.Equal((25050L, 1L, 1990L), (StaffForms.Pence("250.5"), StaffForms.Pence("0.01"), StaffForms.Pence("19.90")));
        foreach (var bad in new[] { "0", "", "1.234", "-5", "1,000" }) Assert.Throws<InvalidOperationException>(() => StaffForms.Pence(bad));
        Assert.Equal(At("2027-03-31 00:00"), StaffForms.Day("2027-03-31"));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Day("31/03/2027"));
        var terms = O("""{"annual_months":10,"plan":{"name":"Start","monthly":9900,"setup":50000,"members":500,"extra_member":25}}""");
        Assert.Equal("Start: £99 a month and £500 to set up. 500 members, then £0.25 each a month.", StaffForms.Terms(terms, "monthly"));
        Assert.StartsWith("Start: £990 a year", StaffForms.Terms(terms, "annual"));
        Assert.Equal("goldco1", StaffForms.BrandId("Gold & Co. 1"));
    }

    [Fact]
    public void Topics_follow_their_group()
    {
        var rows = new[] { O("""{"id":3,"name":"Zed","parent_id":null,"topic_id":null}"""), O("""{"id":2,"name":"Asia","parent_id":1,"topic_id":7}"""), O("""{"id":1,"name":"General — Gold","parent_id":null,"topic_id":null}"""), O("""{"id":4,"name":"Lost","parent_id":99,"topic_id":1}""") };
        Assert.Equal(new long[] { 1, 2, 4, 3 }, StaffForms.Channels(rows).Select(c => J.L(c, "id")));
        Assert.Equal(("Topic in Gold", "Forum topic", ""), (StaffForms.Topic(rows[1], rows), StaffForms.Topic(rows[3], rows), StaffForms.Topic(rows[0], rows)));
    }

    [Fact]
    public void The_platforms_own_parts_are_closed_while_acting_for_another_brand()
    {
        var all = Staff.Sections;
        Assert.Equal(all.Count, StaffForms.While(all, false).Count);
        var left = StaffForms.While(all, true).Select(s => s.Key).ToList();
        Assert.DoesNotContain("partners", left);
        Assert.DoesNotContain("platform-audit", left);
        Assert.Contains("telegram", left);
    }

    [Fact]
    public void Files_and_addresses_are_checked()
    {
        Assert.Equal("image/jpeg", StaffForms.PictureType("C:\\a\\Me.JPG"));
        Assert.Null(StaffForms.PictureType("a.svg"));
        Assert.Throws<InvalidOperationException>(() => StaffForms.PictureFits(256 * 1024 + 1, 256 * 1024));
        Assert.Equal("app.brand.co.uk", StaffForms.Host(" App.Brand.co.uk "));
        foreach (var bad in new[] { "https://a.com", "a", "a.com/x", "-a.com", "a b.com" }) Assert.Throws<InvalidOperationException>(() => StaffForms.Host(bad));
        Assert.Equal("2026-12", StaffForms.LastMonth(DateTimeOffset.Parse("2027-01-05T00:00:00Z", System.Globalization.CultureInfo.InvariantCulture)));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Month("2027-13"));
        Assert.Throws<InvalidOperationException>(() => StaffForms.Settings("not json"));
    }
}
