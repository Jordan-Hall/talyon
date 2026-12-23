namespace Kedge.Desktop.Windows.Core;

/// <summary>A button of the chart's toolbar that moves into the menu when the window is narrow.</summary>
public enum ChartTool { Studies, Draw, Order }

/// <summary>One thing the chart's menu does.</summary>
/// <param name="Stays">It changes something in place, so the menu stays open.</param>
public sealed record ChartMenuItem(string Key, string Words, bool Stays = false);

/// <summary>A group folded to one row, so the menu stays short. It opens in the same place, with a way back.</summary>
public sealed record ChartMenuFold(string Title, string Line, IReadOnlyList<ChartMenuItem> Items);

/// <summary>
/// The chart's toolbar and its one menu (Android's ChartToolbar.kt and
/// ChartMenu.kt). The market and its timeframe always keep their
/// place; buttons that do not fit lead the menu, in words. Nothing is ever only
/// left out, which a test holds.
/// </summary>
public static class ChartMenu
{
    /// <summary>The market, the timeframe and the menu button, with their gaps.</summary>
    private const double Always = 390;
    private const double OneTool = 46;
    /// <summary>The order button is always in words.</summary>
    private const double Order = 180;

    /// <summary>The order the buttons leave the toolbar in.</summary>
    private static readonly ChartTool[] Leaves = { ChartTool.Draw, ChartTool.Studies, ChartTool.Order };

    public static (IReadOnlyList<ChartTool> Shown, IReadOnlyList<ChartTool> InMenu, bool InWords) Plan(double width)
    {
        var all = Enum.GetValues<ChartTool>();
        var over = Always + 2 * OneTool + Order - width;
        var gone = new HashSet<ChartTool>();
        foreach (var t in Leaves.TakeWhile(_ => over > 0)) { gone.Add(t); over -= t == ChartTool.Order ? Order : OneTool; }
        return (all.Where(t => !gone.Contains(t)).ToList(), all.Where(gone.Contains).ToList(), width >= 1040);
    }

    /// <summary>What is switched in place at the top of the menu: a kind of <see cref="ChartView"/>, or the volume.</summary>
    public static readonly IReadOnlyList<(string Kind, string Words)> Shows = new[]
        { ("trades", "Trades"), ("alerts", "Alerts"), ("drawings", "Drawings"), ("quotes", "Bid/ask"), ("volume", "Volume"), ("crosshair", "Crosshair") };

    /// <summary>What the menu opens with: the buttons that had no room, then trading. The rest is folded.</summary>
    public static List<(string Title, IReadOnlyList<ChartMenuItem> Items)> Front(IReadOnlyList<ChartTool> inMenu)
    {
        var groups = new List<(string, IReadOnlyList<ChartMenuItem>)>
        {
            ("On this chart", inMenu.Select(t => t switch
            {
                ChartTool.Studies => new ChartMenuItem("studies", "Studies"), ChartTool.Draw => new("draw", "Draw"), _ => new("order", "Limit or stop order"),
            }).ToList()),
            ("Trade", new ChartMenuItem[] { new("ticket", "Order ticket"), new("trades", "Open trades") }),
        };
        return groups.Where(g => g.Item2.Count > 0).ToList();
    }

    public static List<ChartMenuFold> Folds(bool replaying) => new()
    {
        new("Look", "Colours, layout and saved views", new ChartMenuItem[] { new("settings", "Candles, compare and scale"), new("layout", "Layout and 1-click"), new("views", "Saved views"), new("fit", "Fit the price scale"), new("latest", "Latest candle") }),
        new("Tools", "Bar replay, AI and more windows", new ChartMenuItem[] { new("replay", replaying ? "Stop replay" : "Replay past candles"), new("askai", "Ask your computer’s AI"), new("/scripts/studio", "Pine Studio"), new("window", "New chart window") }),
        new("Go to", "Markets, alerts and shared charts", new ChartMenuItem[] { new("/markets", "Markets"), new("/alerts", "Price alerts"), new("/ai", "Ask AI"), new("/shared-charts", "Shared charts") }),
    };
}
