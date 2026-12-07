namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// The previous day's high, low and close. A level is "taken" once price has
/// traded through it since.
/// </summary>
public readonly record struct DayLevels(double High, double Low, double Close, bool HighTaken, bool LowTaken);

/// <summary>
/// Day levels are always the PREVIOUS calendar day, never a rolling window and
/// never the day still running (owner rule, 11 Nov 2026; Android
/// chart/PeriodLevels.kt). Over a weekend that is the last day that traded.
/// </summary>
public static class PeriodLevels
{
    private const long Day = 86_400;

    /// <summary>From daily candles (oldest first) and the time now, in unix seconds.</summary>
    public static DayLevels? PreviousDay(IReadOnlyList<Bar> daily, long nowUnix)
    {
        var today = nowUnix / Day * Day;
        Bar? previous = null;
        var highSince = double.NegativeInfinity;
        var lowSince = double.PositiveInfinity;
        foreach (var bar in daily)
        {
            if (bar.Time < today)
            {
                previous = bar;
            }
            else
            {
                highSince = Math.Max(highSince, bar.High);
                lowSince = Math.Min(lowSince, bar.Low);
            }
        }
        if (previous is not { } p || !(p.High > 0) || !(p.Low > 0)) return null;
        return new DayLevels(p.High, p.Low, p.Close, highSince > p.High, lowSince < p.Low);
    }
}
