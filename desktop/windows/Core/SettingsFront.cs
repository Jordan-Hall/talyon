namespace Kedge.Desktop.Windows.Core;

/// <summary>One row on the front of Settings.</summary>
/// <param name="Line">What it is for. Shown until it is known what it is set to.</param>
/// <param name="Setting">The setting on that page to bring into view.</param>
public sealed record SettingsRow(string Label, string To, string Line, string Glyph, string? Setting = null);

/// <summary>
/// The front of Settings: every page with settings on it once, in named groups,
/// like the settings of Windows itself (Android's SettingsHome.kt). A test holds
/// that no page with settings is left out.
/// </summary>
public static class SettingsFront
{
    private static SettingsRow Row(string to, string glyph)
    {
        var view = Places.Of(to)!.Views.First(v => v.To == to);
        return new SettingsRow(view.Label, to, view.Line, glyph);
    }

    public static readonly IReadOnlyList<(string Title, IReadOnlyList<SettingsRow> Rows)> Groups = new (string, IReadOnlyList<SettingsRow>)[]
    {
        ("Trading accounts", new[]
        {
            Row("/settings/accounts", "\uE8AB"),
            new SettingsRow("Connection and arming", "/settings/accounts", "Whether it is connected, and whether orders can be sent", "\uE7E8", "Connection and arming"),
        }),
        ("You", new[] { Row("/account/details", "\uE77B"), Row("/account/security", "\uE72E"), Row("/settings/data", "\uE8F1") }),
        ("Trading", new[]
        {
            Row("/rules", "\uE9D5"), Row("/rules/management", "\uE9E9"), Row("/rules/guardian", "\uEA18"), Row("/signals/settings", "\uE701"),
            new SettingsRow("Chart layout", "/chart", "What the chart shows, where Buy and Sell sit, and 1-click", "\uE9D2", "Where Buy and Sell sits"),
        }),
        ("This PC", new[]
        {
            Row("/settings/appearance", "\uE790"),
            new SettingsRow("What is on the bar", "/settings/appearance", "Which places sit on the side bar", "\uE8A0", "What is on the bar"),
            Row("/settings/ai", "\uE99A"),
        }),
        ("Help", new[] { Row("/app", "\uE896"), Row("/settings/about", "\uE946") }),
    };

    /// <summary>The groups open to this member; one with nothing in it is left out.</summary>
    public static List<(string Title, List<SettingsRow> Rows)> For(IReadOnlyList<Place> places)
    {
        var open = places.SelectMany(p => p.Views).Select(v => v.To).ToHashSet();
        return Groups.Select(g => (g.Title, g.Rows.Where(r => open.Contains(r.To)).ToList())).Where(g => g.Item2.Count > 0).ToList();
    }

    /// <summary>The pages of Settings itself, in the same groups, for the list beside an open one.</summary>
    public static List<(string Title, List<SettingsRow> Rows)> Beside(IReadOnlyList<Place> places) =>
        For(places).Select(g => (g.Title, g.Rows.Where(r => r.Setting is null && Places.Of(r.To)?.Key == "settings").ToList())).Where(g => g.Item2.Count > 0).ToList();

    // ---- what a page is set to now ------------------------------------------------

    public static string Account(string? name, bool paper, bool viewOnly) =>
        string.IsNullOrWhiteSpace(name) ? "Add an MT5 or paper account" : $"{name}, {(paper ? "paper" : viewOnly ? "view only" : "MT5")} in use";

    public static string Connection(bool any, bool paper, bool viewOnly, bool connected, bool armed) =>
        !any ? "No account in use" : !connected ? "Not connected" : Arming.Word(paper, viewOnly, armed) is { Length: > 0 } word ? $"Connected, {word.ToLowerInvariant()}" : "Connected, pretend money";

    public static string Who(bool signedIn, string name, string email) =>
        !signedIn ? "Not signed in" : $"Signed in as {(name.Trim().Length > 0 ? name.Trim() : email)}";

    public static string Appearance(string theme, bool colourBlind) =>
        $"{theme switch { "Dark" => "Dark", "Light" => "Light", _ => "As Windows is set" }}, {(colourBlind ? "blue and orange" : "green and red")}";

    public static string Bar(IEnumerable<string> tabs) => string.Join(", ", tabs.Select(k => Places.All.First(p => p.Key == k).Label));

    public static string Chart(string bar, bool oneClick) =>
        $"{bar switch { "bottom" => "Buy and Sell at the bottom", "chart" => "Buy and Sell on the chart", "hidden" => "Buy and Sell hidden", _ => "Buy and Sell at the top" }}, 1-click {(oneClick ? "on" : "off")}";
}
