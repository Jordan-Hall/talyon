using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One release on the economic calendar.</summary>
public sealed record Release(string Name, string Currency, string Importance, long Time, string Forecast, string Previous, string Actual)
{
    /// <summary>The weight as a shape and a word, never a colour alone.</summary>
    public string Mark => Importance switch { "high" => "◆ High", "medium" => "▲ Medium", _ => "● Low" };
}

/// <summary>The calendar the hub keeps (web/src/trading/calendar-range.ts). Days are UTC days.</summary>
public sealed record NewsCalendar(bool Ok, string Note, bool HasActuals, IReadOnlyList<Release> Releases)
{
    public const long Day = 86_400;

    public static NewsCalendar Read(JsonNode? n) => new(J.B(n, "ok", missing: true), J.S(n, "note"), J.B(n, "has_actuals", missing: true),
        J.List(n, "events").Select(e => new Release(J.S(e, "name"), J.S(e, "currency"), J.S(e, "importance"), J.L(e, "timestamp"), J.S(e, "forecast"), J.S(e, "previous"), J.S(e, "actual")))
            .Where(e => e.Time > 0).OrderBy(e => e.Time).ToList());

    public static long DayOf(long seconds) => Math.DivRem(seconds, Day).Quotient * Day;
    private static DateTime Date(long day) => DateTimeOffset.FromUnixTimeSeconds(day).UtcDateTime;
    private static long Of(int year, int month, int day) => new DateTimeOffset(year, month, day, 0, 0, 0, TimeSpan.Zero).ToUnixTimeSeconds();
    private static int Weekday(long day) => ((int)Date(day).DayOfWeek + 6) % 7;

    /// <summary>The days shown around one: itself, its Monday to Sunday, or its calendar month.</summary>
    public static List<long> Days(string span, long anchor)
    {
        var a = DayOf(anchor);
        if (span == "Day") return new List<long> { a };
        if (span == "Week") return Enumerable.Range(0, 7).Select(i => a + (i - Weekday(a)) * Day).ToList();
        var d = Date(a);
        return Enumerable.Range(1, DateTime.DaysInMonth(d.Year, d.Month)).Select(i => Of(d.Year, d.Month, i)).ToList();
    }

    /// <summary>How many empty places come before the first of the month when weeks start on Monday.</summary>
    public static int Lead(long anchor) => Weekday(Days("Month", anchor)[0]);

    /// <summary>One step back or forward by what is shown.</summary>
    public static long Step(string span, long anchor, int by)
    {
        var a = DayOf(anchor);
        if (span != "Month") return a + by * (span == "Week" ? 7 : 1) * Day;
        var d = Date(a);
        var m = new DateTime(d.Year, d.Month, 1).AddMonths(by);
        return Of(m.Year, m.Month, Math.Min(d.Day, DateTime.DaysInMonth(m.Year, m.Month)));
    }
}
