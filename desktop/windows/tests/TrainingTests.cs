using Kedge.Desktop.Windows.Core;
using Xunit;

public class TrainingTests
{
    [Fact]
    public void LotsAreRoundedDownSoTheRiskIsNeverPassed()
    {
        var gold = Calculators.PositionSize(10_000, 1, 2650, 2642, 100);
        Assert.Equal((0.12, 96.0), (gold.Lots, Math.Round(gold.Money, 6)));
        Assert.Null(gold.Warning);
        Assert.Equal(0.4, Calculators.PositionSize(10_000, 1, 1.085, 1.0825, 100_000).Lots);
        // A yen pair's loss is turned back into dollars.
        Assert.Equal(0.38, Calculators.PositionSize(10_000, 1, 152.4, 152, 100_000).Lots);
        Assert.Contains("too wide", Calculators.PositionSize(100, 0.5, 2650, 2600, 100).Warning);
        Assert.Equal(0, Calculators.PositionSize(double.NaN, 1, 1, 1, 100).Lots);
        Assert.Contains("2%", Calculators.PositionSize(10_000, 3, 2650, 2642, 100).Warning);
    }

    [Fact]
    public void ExpectancyAndRuinAgreeWithTheWebsite()
    {
        Assert.Equal(0.35, Calculators.Expectancy(45, 2).PerTrade, 9);
        Assert.Equal(100 / 3.0, Calculators.Expectancy(45, 2).BreakEvenWins, 9);
        var a = Calculators.RiskOfRuin(45, 2, 0.75, 100, 10);
        Assert.Equal(a.Percent, Calculators.RiskOfRuin(45, 2, 0.75, 100, 10).Percent);
        Assert.InRange(a.Percent, 0, 40);
        Assert.True(Calculators.RiskOfRuin(45, 2, 5, 100, 10).Percent > a.Percent);
        Assert.Equal(101, a.Sample.Count);
    }

    [Fact]
    public void SessionsFollowTheClock()
    {
        var open = Calculators.Sessions(new DateTimeOffset(2026, 7, 1, 13, 0, 0, TimeSpan.Zero)).Where(s => s.Open).Select(s => s.Name);
        Assert.Equal(new[] { "London", "New York" }, open);
    }

    [Fact]
    public void TheMarkIsRightNearTheLowThatBroke()
    {
        Assert.Equal((true, 100), (Drills.GradeMark(4065.06).Passed, Drills.GradeMark(4065.06).Score));
        Assert.False(Drills.GradeMark(4090).Passed);
        Assert.Equal(0, Drills.GradeMark(double.NaN).Score);
        Assert.Contains(DrillCandles.GoldH1, b => b.Low == DrillCandles.HigherLow);
        Assert.True(DrillCandles.GoldM15.Length > Drills.ReplayShown);
    }

    [Fact]
    public void AReplayTradeEndsAtItsStopOrTargetAndKeepsItsFirstRisk()
    {
        var t = new DrillTrade(true, 0, 100, 95, 110, 0.5);
        Assert.True(t.Step(1, new Bar(0, 100, 105, 96, 104)).Open);
        Assert.Equal((-1.0, "stopped"), (t.Step(1, new Bar(0, 100, 111, 94, 104)).Result, t.Step(1, new Bar(0, 100, 111, 94, 104)).How));
        Assert.Equal(2, t.Step(1, new Bar(0, 100, 111, 96, 104)).Result);
        // Moved level, one R is still what was first risked.
        Assert.Equal(1.2, (t with { Stop = 100 }).Close(3, 106, "closed by you").Result);
        Assert.Equal((0.0, "closed level"), ((t with { Stop = 100 }).Step(1, new Bar(0, 101, 102, 99, 100)).Result, (t with { Stop = 100 }).Step(1, new Bar(0, 101, 102, 99, 100)).How));
    }

    [Fact]
    public void TheReplayIsMarkedOnRiskAndPlanning()
    {
        var good = new DrillTrade(false, 0, 100, 105, 90, 0.5).Close(3, 90, "");
        Assert.True(Drills.GradeReplay(new[] { good }).Mark.Passed);
        Assert.Equal(100, Drills.GradeReplay(new[] { good }).Mark.Score);
        Assert.False(Drills.GradeReplay(new[] { good with { Risk = 2.5 } }).Mark.Passed);
        // A stop moved level still counts as planned.
        Assert.True(Drills.GradeReplay(new[] { good with { Stop = 100 } }).Mark.Passed);
        Assert.False(Drills.GradeReplay(Array.Empty<DrillTrade>()).Mark.Passed);
    }
}
