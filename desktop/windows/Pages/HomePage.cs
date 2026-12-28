using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>Today: how the account stands, what is waiting, and what is next (web/src/pages/home.tsx).</summary>
internal sealed partial class HomePage : Page
{
    private readonly StackPanel _standing = new() { Spacing = 14 };
    private readonly StackPanel _open = new();
    private readonly StackPanel _unfinished = new() { Spacing = 14 };
    private string _halfway = "";
    private readonly StackPanel _news = new() { Spacing = 8 };
    private readonly StackPanel _armed = new();
    private NewsCalendar? _calendar;
    private string _currency = "";
    private string _shape = "";

    public HomePage() : base(every: 60)
    {
        Body.Children.Add(_unfinished);
        Body.Children.Add(_standing);
        Body.Children.Add(_armed);
        var columns = new Columns { Least = 380 };
        columns.Children.Add(_open);
        columns.Children.Add(Section("Latest signals", "/signals", Loader.Hub("your signals", "/v1/signals?limit=3", Signals), needsSignIn: "Each call from your channels shows here in plain English."));
        columns.Children.Add(Section("Calendar", "/calendar", new Loader("the calendar", NewsAsync)));
        var on = DesktopSession.Member.Switches;
        if (on?.Contains("journal") == true) columns.Children.Add(Section("Journal", "/history", Loader.Hub("your journal", "/v1/me/journal/summary", Journal)));
        if (on?.Contains("live_calls") == true) columns.Children.Add(Section("Live calls", "/live-calls", Loader.Hub("the next live call", "/v1/live-calls/next", LiveCall)));
        if (on?.Contains("hubs_and_events") == true) columns.Children.Add(Section("Events", "/events", Loader.Hub("the next event", "/v1/events/next", Event)));
        Body.Children.Add(columns);
    }

    private static Border Section(string title, string to, UIElement content, string? needsSignIn = null) => Make.Card(
        Make.Row(Make.Heading(title), Make.Link("Open", () => DesktopSession.Go(to), $"Open {title.ToLowerInvariant()}"), line: false),
        needsSignIn is not null && !SignedIn ? Make.Text($"Sign in to see them. {needsSignIn}", "KReason") : content);

    protected override void Live()
    {
        var a = Account.Active;
        var s = Account.Now?.State;
        Unfinished(s?.Unfinished ?? Array.Empty<UnfinishedOrder>());
        // Home is about the account in use: on paper, what a broker's account does elsewhere is under Accounts.
        IReadOnlyList<ArmedAccount> armed = a is { Paper: true } ? Array.Empty<ArmedAccount>() : Account.Armed;
        var shape = string.Join("|", a?.Id, a?.Name, Account.Status?.Title, s?.Equity, s?.Today?.StartEquity, ActualTheme, armed.Count, string.Join(",", armed.Select(x => $"{x.Login}{x.Words}")),
            s is null ? "" : string.Join(",", s.Positions.Select(p => $"{p.Ticket}{p.Net:0.00}{p.Volume}{p.Sl}")) + s.Orders.Count);
        if (shape == _shape) return;
        _shape = shape;
        Standing(a, s);
        Open(a, s);
        _armed.Children.Clear();
        if (armed.Count > 0)
            _armed.Children.Add(Make.Card(Make.Row(Make.Heading("Trading now"), Make.Link("Accounts", () => DesktopSession.Go("/settings/accounts", "Trading now")), line: false),
                Make.Stack(0, armed.Select(x => (UIElement?)Make.Row(x.Login.ToString(), x.Words)).ToArray())));
    }

    /// <summary>An order that stopped half-way comes first. Nothing more is sent until a button is pressed.</summary>
    private void Unfinished(IReadOnlyList<UnfinishedOrder> orders)
    {
        var shape = string.Join("|", orders.Select(o => $"{o.Id}{string.Join(";", o.InPlace)}{string.Join(";", o.Missing)}{o.Finish}{o.Cancel}"));
        if (shape == _halfway) return;
        _halfway = shape;
        _unfinished.Children.Clear();
        var on = Account.Now;
        foreach (var o in orders)
        {
            static UIElement? Lines(string title, IReadOnlyList<string> words) => words.Count == 0 ? null : Make.Stack(2, new UIElement?[] { Make.Text(title, "KRowTitle") }.Concat(words.Select(w => (UIElement?)Make.Text($"{w.TrimEnd('.')}."))).ToArray());
            var buttons = new List<UIElement?>();
            if (o.Finish is { } finish) buttons.Add(Make.Work(finish, async () => Say(UnfinishedOrder.Came(await CoreAsync(HttpMethod.Post, $"/orders/plan/{Uri.EscapeDataString(o.Id)}/finish", new System.Text.Json.Nodes.JsonObject(), on))), Say, primary: true));
            if (o.Cancel is { } cancel) buttons.Add(Make.Work(cancel, async () => { await CoreAsync(HttpMethod.Post, $"/orders/plan/{Uri.EscapeDataString(o.Id)}/cancel", new System.Text.Json.Nodes.JsonObject(), on); Say("Done. Nothing more is sent."); }, Say));
            _unfinished.Children.Add(Make.Card(Make.Heading(o.Title), Lines("In place", o.InPlace), Lines("Not in place", o.Missing),
                o.FinishNote.Length > 0 ? Make.Text(o.Finish is null ? o.FinishNote : $"{o.Finish}: {o.FinishNote}", "KReason") : null,
                o.Cancel is null ? null : Make.Text($"{o.Cancel}: {o.CancelNote}", "KReason"),
                buttons.Count == 0 ? null : Make.Wrapped(buttons.ToArray())));
        }
    }

    private static string Greeting() => DateTime.Now.Hour switch { >= 5 and < 12 => "Good morning", >= 12 and < 18 => "Good afternoon", _ => "Good evening" };

    private void Standing(TradingAccount? a, EngineSnapshot? s)
    {
        _standing.Children.Clear();
        var name = DesktopSession.Member.Name.Split(' ')[0];
        var open = s?.Positions.Count ?? 0;
        var words = a is null ? "No account in use yet." : s is null ? $"{a.Name}: {Account.Status?.Title}" : open == 0 ? "Nothing open." : $"{open} {(open == 1 ? "trade" : "trades")} open.";
        StackPanel? figures = null;
        if (s is not null)
        {
            var today = s.Today is { StartEquity: > 0 } d ? s.Equity - d.StartEquity : (double?)null;
            var line = Make.Wrapped(
                Make.Stack(2, Make.Text("Equity", "KReason"), Big(Make.Text(Money.Format(s.Equity, s.Currency), "KRowTitle"))),
                Make.Stack(2, Make.Text(s.Today is { StartNote.Length: > 0 } how ? $"Today, {how.StartNote}" : "Today", "KReason"), Big(today is { } t ? With(Result(t, s.Currency), $" ({Math.Abs((s.Equity / s.Today!.ForPercent - 1) * 100):0.00}%)") : Make.Text("Reading…", "KRowTitle"))),
                Make.Stack(2, Make.Text("Balance", "KReason"), Big(Make.Text(Money.Format(s.Balance, s.Currency), "KRowTitle"))));
            line.Across = 36;
            figures = Make.Stack(0, line);
        }
        _standing.Children.Add(Make.Card(
            Make.Text($"{Greeting()}{(name.Length > 0 ? $", {name}" : "")}", "KReason"), Make.Heading(words, 1), figures,
            a is null ? Make.Text("Your balance, open trades and today’s result appear here once an account is in use. The chart already works.") : null,
            Make.Wrapped(a is null ? Make.Button("Add an account", () => DesktopSession.Go("/settings/accounts"), primary: true) : null,
                Make.Button("Open the chart", () => DesktopSession.Go("/chart"), primary: a is not null), a is null ? null : Make.Button("See your trades", () => DesktopSession.Go("/trade")))));

        static TextBlock Big(TextBlock t) { t.FontSize = 22; return t; }
        static TextBlock With(TextBlock t, string more) { t.Text += more; return t; }
    }

    private void Open(TradingAccount? a, EngineSnapshot? s)
    {
        _open.Children.Clear();
        if (a is null || s is null) return;
        var rows = s.Positions.Take(5).Select(p =>
        {
            var digits = TradeActions.Digits(s, p.Symbol, p.PriceOpen);
            return (UIElement?)Make.Row(Make.Stack(2, Make.Text(TradeActions.Name(TradeRow.Of(p)), "KRowTitle"), Make.Text($"From {PriceAxis.FormatPrice(p.PriceOpen, digits)}{(p.Sl > 0 ? "" : ", no stop")}", "KReason")), Result(p.Net, s.Currency));
        }).ToArray();
        _open.Children.Add(Section("Open trades", "/trade", Make.Stack(4,
            rows.Length == 0 ? Make.Text("Nothing open.", "KReason") : Make.Stack(0, rows),
            s.Positions.Count > 5 ? Make.Text($"And {s.Positions.Count - 5} more.", "KReason") : null,
            s.Orders.Count > 0 ? Make.Text($"{s.Orders.Count} waiting {(s.Orders.Count == 1 ? "order" : "orders")}.", "KReason") : null)));
    }

    private static UIElement Signals(System.Text.Json.Nodes.JsonNode? answer)
    {
        var list = J.List(answer, "events");
        return list.Count == 0 ? Make.Text("None yet. Each call from your channels shows here in plain English.", "KReason")
            : Make.Stack(0, list.Take(3).Select(x => (UIElement?)Make.Row(SignalWords.Lines(x).FirstOrDefault() ?? SignalWords.Kind(x), $"{(J.S(x, "channel") is { Length: > 0 } c ? c : "Channel")}, {Ms(J.L(x, "at_ms"))}")).ToArray());
    }

    private async Task<UIElement?> NewsAsync()
    {
        if (!SignedIn) return Make.Text("Sign in to see the week’s releases and news.", "KReason");
        _calendar = NewsCalendar.Read(await HubAsync(HttpMethod.Get, "/v1/market/calendar"));
        ShowNews();
        return _news;
    }

    private void ShowNews()
    {
        _news.Children.Clear();
        if (_calendar is not { Ok: true } c) { _news.Children.Add(Make.Text("▲ The calendar did not load, so check for news before you trade.")); return; }
        var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var coming = c.Releases.Where(r => r.Time > now && r.Time < now + 2 * NewsCalendar.Day).ToList();
        var currencies = coming.Select(r => r.Currency).Where(x => x.Length > 0).Distinct().Order().ToList();
        if (currencies.Count > 1)
            _news.Children.Add(Make.Wrapped(currencies.Prepend("").Select(x => (UIElement?)Make.Chip(x.Length > 0 ? x : "All", x == _currency, () => { _currency = x; ShowNews(); })).ToArray()));
        var shown = coming.Where(r => _currency.Length == 0 || r.Currency == _currency).Take(5).ToList();
        if (shown.Count == 0) _news.Children.Add(Make.Text("Nothing scheduled in the next two days.", "KReason"));
        foreach (var r in shown) _news.Children.Add(Make.Row($"{r.Currency} {r.Name}".Trim(), $"{r.Mark}, {Make.When(r.Time)}"));
    }

    private UIElement Journal(System.Text.Json.Nodes.JsonNode? answer)
    {
        var n = J.O(answer, "summary");
        var trades = (int)J.D(n, "trades");
        if (trades == 0) return Make.Stack(8, Make.Text("No closed trades in your journal yet. This PC and your phone add the ones they see, and you can log a trade here.", "KReason"), Log());
        var currencies = J.Words(n, "currencies");
        return Make.Stack(10, Make.Figures(("Journal net", Money.Words(J.D(n, "net"), currencies.Count == 1 ? currencies[0] : ""), Make.ResultColour(this, J.D(n, "net"))),
            ("Win rate", J.N(n, "win_rate") is { } w ? $"{w * 100:0}%" : "—", null), ("Closed trades", trades.ToString(), null)), Make.Text($"{J.D(n, "wins")} won, {J.D(n, "losses")} lost.", "KReason"), Log());
        static UIElement Log() => Make.Wrapped(Make.Button("Log a trade", () => DesktopSession.Go("/journal/new")));
    }

    private static UIElement LiveCall(System.Text.Json.Nodes.JsonNode? n) => J.O(n, "session") is not { } s
        ? Make.Text("No call is scheduled yet.", "KReason")
        : Make.Row(J.S(s, "title"), $"{(J.S(J.O(s, "educator"), "name") is { Length: > 0 } who ? who + ", " : "")}{Ms(J.L(s, "starts_ms"))}", line: false);

    private static UIElement Event(System.Text.Json.Nodes.JsonNode? n) => (J.O(n, "event") ?? n as System.Text.Json.Nodes.JsonObject) is not { } e || J.S(e, "title").Length == 0
        ? Make.Text("Nothing is scheduled yet.", "KReason") : Make.Row(J.S(e, "title"), Ms(J.L(e, "starts_ms")), line: false);

    protected override void Again() { _shape = ""; Live(); }
}

/// <summary>Cards side by side in as many equal columns as there is room for, each in the shortest one so far.</summary>
internal sealed partial class Columns : Panel
{
    public double Least { get; set; } = 380;
    public double Gap { get; set; } = 14;
    /// <summary>Between one above another; the same as Gap when not said.</summary>
    public double? Under { get; set; }

    protected override global::Windows.Foundation.Size MeasureOverride(global::Windows.Foundation.Size room) => Lay(room.Width, true);
    protected override global::Windows.Foundation.Size ArrangeOverride(global::Windows.Foundation.Size final) { Lay(final.Width, false); return final; }

    private global::Windows.Foundation.Size Lay(double width, bool measure)
    {
        if (!double.IsFinite(width)) width = Least;
        var count = Math.Max(1, (int)((width + Gap) / (Least + Gap)));
        var wide = (width - (count - 1) * Gap) / count;
        var down = new double[count];
        foreach (var child in Children)
        {
            if (measure) child.Measure(new global::Windows.Foundation.Size(wide, double.PositiveInfinity));
            if (child.DesiredSize.Height == 0) { if (!measure) child.Arrange(new global::Windows.Foundation.Rect(0, 0, wide, 0)); continue; }
            var at = Array.IndexOf(down, down.Min());
            if (!measure) child.Arrange(new global::Windows.Foundation.Rect(at * (wide + Gap), down[at], wide, child.DesiredSize.Height));
            down[at] += child.DesiredSize.Height + (Under ?? Gap);
        }
        return new global::Windows.Foundation.Size(width, Math.Max(0, down.Max() - (Under ?? Gap)));
    }
}
