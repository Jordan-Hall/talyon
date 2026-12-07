using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// Day levels are the PREVIOUS calendar day, never the day still running.
public class PeriodLevelsTests
{
    private const long Day = 86_400;

    [Fact]
    public void The_previous_day_is_the_last_finished_one()
    {
        var daily = new List<Bar> { new(8 * Day, 1, 20, 5, 10), new(9 * Day, 10, 30, 8, 25), new(10 * Day, 25, 28, 22, 26) };
        var levels = PeriodLevels.PreviousDay(daily, 10 * Day + 3600);
        Assert.NotNull(levels);
        Assert.Equal(30, levels!.Value.High);
        Assert.Equal(8, levels.Value.Low);
        Assert.Equal(25, levels.Value.Close);
        Assert.False(levels.Value.HighTaken);
        Assert.False(levels.Value.LowTaken);
    }

    [Fact]
    public void A_level_that_price_has_traded_through_today_is_taken()
    {
        var daily = new List<Bar> { new(9 * Day, 10, 30, 8, 25), new(10 * Day, 25, 31, 7.5, 26) };
        var levels = PeriodLevels.PreviousDay(daily, 10 * Day + 60)!.Value;
        Assert.True(levels.HighTaken);
        Assert.True(levels.LowTaken);
    }

    [Fact]
    public void Over_a_weekend_the_previous_day_is_the_last_day_that_traded()
    {
        var daily = new List<Bar> { new(8 * Day, 1, 20, 5, 10), new(9 * Day, 10, 30, 8, 25) };
        var levels = PeriodLevels.PreviousDay(daily, 11 * Day + 60)!.Value;
        Assert.Equal(30, levels.High);
    }

    [Fact]
    public void No_finished_day_means_no_levels()
    {
        Assert.Null(PeriodLevels.PreviousDay(new List<Bar>(), 10 * Day));
        Assert.Null(PeriodLevels.PreviousDay(new List<Bar> { new(10 * Day, 1, 2, 1, 2) }, 10 * Day + 5));
    }
}
