using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One place to start a strategy, however it is started (Android's BuildWay and StrategyReadWords.kt).</summary>
public static class BuildWays
{
    public const string Steps = "steps", Words = "words", Pine = "pine";

    public static readonly IReadOnlyList<(string Key, string Label)> All = new[] { (Steps, "Step by step"), (Words, "In words"), (Pine, "Paste Pine") };

    /// <summary>An example the engine reads in full: tried against it.</summary>
    public const string Example = "Trade gold on M15 in the London session. Buy on a break of structure with the higher timeframe trend. Stop behind the last swing, target 2R.";

    public static string Line(string way) => way switch
    {
        Words => "Say how it should trade. We show what we read, and what we did not.",
        Pine => "Simple breakouts and moving-average crosses convert. We list what could not be converted. To run a script as it is, use Pine Studio.",
        _ => "",
    };

    /// <summary>One line of what was read. A value nobody asked for is said to be a usual one, not theirs.</summary>
    public static string Read(string line)
    {
        line = line.Trim();
        const string usual = "(default)";
        return line.StartsWith(usual, StringComparison.Ordinal) ? $"Usual setting: {line[usual.Length..].Trim().TrimEnd('.')}" : line;
    }

    /// <summary>What was taken, what was not, and the strategy to look at, if there is one.</summary>
    public static (List<string> Taken, List<string> Left, JsonObject? Strategy) Of(string way, JsonNode? answer)
    {
        static List<string> Lines(JsonNode? n, string key) => J.Words(n, key).Select(x => x.Trim()).Where(x => x.Length > 0).ToList();
        const string cannot = "Can't convert:";
        return way == Pine
            ? (Lines(answer, "notes"), Lines(answer, "not_convertible").Select(x => x.StartsWith(cannot, StringComparison.OrdinalIgnoreCase) ? x[cannot.Length..].Trim() : x).ToList(), J.O(answer, "strategy"))
            : (Lines(answer, "read_back").Select(Read).ToList(), Lines(answer, "unread"), J.O(answer, "strategy"));
    }

    public static string Nothing(string way) => way == Pine
        ? "This could not be converted. Only simple breakouts and moving-average crosses convert today. Your script is still here to edit."
        : "We could not read a strategy from this. Nothing was taken. Your words are still here to edit.";
}
