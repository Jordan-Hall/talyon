using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class CalendarTests
{
    private static long D(int y, int m, int d) => new DateTimeOffset(y, m, d, 0, 0, 0, TimeSpan.Zero).ToUnixTimeSeconds();

    [Fact]
    public void Spans_are_whole_utc_days_with_weeks_from_monday()
    {
        var wednesday = D(2026, 12, 23) + 5000;
        Assert.Equal(new[] { D(2026, 12, 23) }, NewsCalendar.Days("Day", wednesday));
        var week = NewsCalendar.Days("Week", wednesday);
        Assert.Equal((D(2026, 12, 21), D(2026, 12, 27), 7), (week[0], week[^1], week.Count));
        Assert.Equal(31, NewsCalendar.Days("Month", wednesday).Count);
        Assert.Equal(1, NewsCalendar.Lead(wednesday));
    }

    [Fact]
    public void A_month_step_stays_inside_a_shorter_month()
    {
        Assert.Equal(D(2027, 2, 28), NewsCalendar.Step("Month", D(2027, 1, 31), 1));
        Assert.Equal(D(2026, 12, 14), NewsCalendar.Step("Week", D(2026, 12, 21), -1));
    }

    [Fact]
    public void Reads_the_hubs_answer_in_time_order_and_leaves_out_what_has_no_time()
    {
        var c = NewsCalendar.Read(JsonNode.Parse("""{"ok":true,"has_actuals":false,"events":[{"name":"B","currency":"USD","importance":"high","timestamp":200,"forecast":"1%"},{"name":"A","importance":"low","timestamp":100},{"name":"X"}]}"""));
        Assert.Equal(new[] { "A", "B" }, c.Releases.Select(r => r.Name));
        Assert.Equal("◆ High", c.Releases[1].Mark);
        Assert.False(c.HasActuals);
        Assert.False(NewsCalendar.Read(JsonNode.Parse("""{"ok":false}""")).Ok);
    }
}
