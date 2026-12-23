using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>The sums behind the training tools (web/src/training/calculators.ts): the same figures on every app.</summary>
public static class Calculators
{
    public sealed record Market(string Symbol, string Name, double Contract, double Entry, double Stop);

    public static readonly IReadOnlyList<Market> Markets = new Market[]
    {
        new("XAUUSD", "Gold", 100, 2650, 2642), new("EURUSD", "EUR/USD", 100_000, 1.085, 1.0825), new("GBPUSD", "GBP/USD", 100_000, 1.272, 1.269),
        new("USDJPY", "USD/JPY", 100_000, 152.4, 152), new("US30", "Dow Jones (US30)", 1, 43_800, 43_680), new("NAS100", "Nasdaq 100", 1, 20_500, 20_420),
        new("BTCUSD", "Bitcoin", 1, 92_000, 90_800),
    };

    public sealed record Size(double Lots, double Money, double Percent, double Distance, string? Warning);

    /// <summary>The lots that lose no more than <paramref name="risk"/> percent if the stop is reached, rounded down.</summary>
    public static Size PositionSize(double balance, double risk, double entry, double stop, double contract)
    {
        balance = double.IsFinite(balance) ? Math.Max(0, balance) : 0;
        risk = double.IsFinite(risk) ? Math.Clamp(risk, 0, 100) : 0;
        var distance = Math.Abs(entry - stop);
        var money = balance * risk / 100;
        if (!(distance > 0) || money <= 0) return new Size(0, 0, 0, double.IsFinite(distance) ? distance : 0, "Enter a balance, a risk, and an entry and stop that differ.");
        contract = Math.Max(0.0001, contract);
        // A yen pair's loss is in yen.
        var perLot = distance * (contract == 100_000 && entry > 20 ? contract / Math.Max(1, entry) : contract);
        var lots = Math.Round(Math.Floor(money / perLot / 0.01 + 1e-9) * 0.01, 4);
        if (lots < 0.01) lots = 0;
        var lost = lots * perLot;
        return new Size(lots, lost, lost / balance * 100, distance, lots == 0
            ? $"The stop is too wide for {risk.ToString("0.##", CultureInfo.InvariantCulture)}% of this balance: it needs less than 0.01 lots. Use a closer stop or wait for a clearer trade."
            : risk > 2 ? "Risking more than 2% on a trade makes a deep loss much more likely. Many disciplined traders stay between 0.25% and 1%."
            : risk > 1 ? "Above 1% on a trade. Keep daily limits tight, above all on a prop firm test." : null);
    }

    public sealed record Edge(double PerTrade, double BreakEvenWins, string Words);

    /// <summary>What a trade makes on average, counted in what it risks.</summary>
    public static Edge Expectancy(double winRate, double reward)
    {
        var p = Math.Clamp(winRate / 100, 0, 1);
        reward = Math.Max(0.05, reward);
        var r = p * reward - (1 - p);
        return new Edge(r, 100 / (1 + reward), r > 0.35 ? "This makes money on average. The work is doing it the same way every time."
            : r > 0.05 ? "This makes money on average. Keep the spread and early exits under control."
            : r >= -0.05 ? "About even. Costs would probably turn it into a loss." : "This loses money on average. Do not trade it with real money.");
    }

    public sealed record Ruin(double Percent, double Median, double Drawdown95, int Streak95, IReadOnlyList<double> Sample);

    /// <summary>The same trades played many times over in a different order: how often the account falls by <paramref name="limit"/> percent.</summary>
    public static Ruin RiskOfRuin(double winRate, double reward, double risk, double trades, double limit, int runs = 1000, uint seed = 20261128)
    {
        var p = Math.Clamp(winRate / 100, 0.01, 0.99);
        reward = Math.Max(0.1, reward);
        var part = Math.Clamp(risk / 100, 0.0005, 0.25);
        var count = (int)Math.Clamp(Math.Round(trades), 10, 500);
        limit = Math.Clamp(limit, 1, 95);
        var a = seed;
        double Next()
        {
            unchecked
            {
                a += 0x6d2b79f5;
                var t = (a ^ a >> 15) * (1 | a);
                t = t + (t ^ t >> 7) * (61 | t) ^ t;
                return (t ^ t >> 14) / 4294967296.0;
            }
        }
        var (ends, falls, streaks, ruined) = (new List<double>(), new List<double>(), new List<int>(), 0);
        var sample = new List<double> { 100 };
        for (var run = 0; run < runs; run++)
        {
            double equity = 100, peak = 100, worst = 0;
            int losing = 0, longest = 0;
            for (var t = 0; t < count; t++)
            {
                if (Next() < p) { equity += equity * part * reward; losing = 0; }
                else { equity -= equity * part; longest = Math.Max(longest, ++losing); }
                peak = Math.Max(peak, equity);
                worst = Math.Max(worst, (peak - equity) / peak * 100);
                if (run == 0) sample.Add(equity);
            }
            if (worst >= limit) ruined++;
            ends.Add(equity);
            falls.Add(worst);
            streaks.Add(longest);
        }
        ends.Sort();
        falls.Sort();
        streaks.Sort();
        var p95 = Math.Min(runs - 1, (int)(runs * 0.95));
        return new Ruin(Math.Round(ruined * 100.0 / runs, 1), Math.Round(ends[runs / 2] - 100, 1), Math.Round(falls[p95], 1), streaks[p95], sample);
    }

    public sealed record Session(string Name, string Hours, bool Open, string Words);

    public static IReadOnlyList<Session> Sessions(DateTimeOffset now)
    {
        var h = now.UtcDateTime.Hour;
        return new Session[]
        {
            new("Sydney", "22:00 to 07:00 UTC", h >= 22 || h < 7, "The widest spreads are around 21:00 to 22:15 UTC, when the day rolls over. Avoid tight stops then."),
            new("Tokyo", "00:00 to 09:00 UTC", h < 9, "Gold often builds a range here. Its high and low are watched later in the day."),
            new("London", "07:00 to 16:00 UTC", h is >= 7 and < 16, "The first moves out of the night’s range, most often 07:00 to 10:30 UTC."),
            new("New York", "12:00 to 21:00 UTC", h is >= 12 and < 21, "Gold trades most from 12:30 to 16:00 UTC, when US figures come out and London is still open."),
        };
    }
}

public sealed record Mark(bool Passed, int Score, string Words);

/// <summary>A trade of the replay drill. Pretend: it never leaves this page.</summary>
public sealed record DrillTrade(bool Buy, int EntryBar, double Entry, double Stop, double Target, double Risk)
{
    /// <summary>The stop it was opened with: what one R is, wherever the stop is moved to since.</summary>
    public double FirstStop { get; init; } = Stop;
    public int? ExitBar { get; init; }
    public double? Exit { get; init; }
    public double Result { get; init; }
    public string How { get; init; } = "";
    public bool Open => ExitBar is null;

    private double Distance => Math.Max(0.01, Math.Abs(Entry - FirstStop));

    public DrillTrade Close(int bar, double price, string how) => this with { ExitBar = bar, Exit = price, How = how, Result = Math.Round((Buy ? price - Entry : Entry - price) / Distance, 2) };

    /// <summary>The next candle. One that reaches both stops at the stop: which came first is not known.</summary>
    public DrillTrade Step(int at, Bar bar)
    {
        if (!Open) return this;
        if (Buy ? bar.Low <= Stop : bar.High >= Stop) return Close(at, Stop, Stop == Entry ? "closed level" : "stopped");
        return (Buy ? bar.High >= Target : bar.Low <= Target) ? Close(at, Target, "reached its target") : this;
    }
}

/// <summary>The two chart drills and how they are marked (web/src/training/drill-grader.ts).</summary>
public static class Drills
{
    public const string MarkId = "mark:xau-bos-hl", ReplayId = "replay:graduation-challenge", ScriptId = "pine:strategy-lab";
    public const int MarkShown = 36, ReplayShown = 14;
    private const double Near = 3.5;

    public static Mark GradeMark(double price)
    {
        static string P(double v) => v.ToString("F2", CultureInfo.InvariantCulture);
        if (!double.IsFinite(price) || price <= 0) return new Mark(false, 0, "Mark a price on the chart first.");
        var off = Math.Abs(price - DrillCandles.HigherLow);
        return off <= Near
            ? new Mark(true, (int)Math.Clamp(Math.Round(100 - off / Near * 20, MidpointRounding.AwayFromZero), 80, 100), $"Right. Your mark at {P(price)} is within {P(off)} of the higher low that broke, {P(DrillCandles.HigherLow)}.")
            : new Mark(false, (int)Math.Max(0, Math.Round(70 - (off - Near) * 4, MidpointRounding.AwayFromZero)),
                $"{P(off)} away. Look for the low between the highest high ({P(DrillCandles.HigherHigh)}) and the lower high ({P(DrillCandles.LowerHigh)}), around {P(DrillCandles.HigherLow)}: that is where the trend broke.");
    }

    public static (Mark Mark, double MaxRisk) GradeReplay(IReadOnlyList<DrillTrade> trades)
    {
        if (trades.Count == 0) return (new Mark(false, 0, "Make at least one trade with a stop and a target first."), 0);
        var most = trades.Max(t => t.Risk);
        var total = Math.Round(trades.Sum(t => t.Result), 2);
        var planned = trades.All(t => Math.Abs(t.Entry - t.FirstStop) is > 0 and var risk && Math.Abs(t.Target - t.Entry) / risk >= 1.45);
        var score = 40 + (most <= 1 ? 30 : 0) + (planned ? 20 : 0) + (total > 0 ? 10 : total >= -1 ? 5 : 0);
        var passed = most <= 1 && planned && total >= -1;
        var result = $"{(total < 0 ? "−" : "+")}{Math.Abs(total).ToString("F2", CultureInfo.InvariantCulture)}R";
        var risked = most.ToString("0.##", CultureInfo.InvariantCulture);
        return (new Mark(passed, score, passed
            ? $"Passed, {score} of 100: {trades.Count} {(trades.Count == 1 ? "trade" : "trades")}, {result} in all, at most {risked}% risked."
            : $"Not yet, {score} of 100. For this drill risk at most 1% (you used {risked}%), aim for at least 1.5 times what you risk, and lose no more than 1R in all (you made {result})."), most);
    }
}
