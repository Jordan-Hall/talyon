using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>Open trades and waiting orders of the account in use, and what can be done with each (web/src/pages/trading.tsx, TradeBook).</summary>
internal sealed partial class TradesPage : Page
{
    private readonly StackPanel _top = new() { Spacing = 14 };
    private readonly StackPanel _book = new() { Spacing = 12 };
    private readonly StackPanel _prices = new();
    private readonly WaitingCard _waiting = new();
    private readonly Dictionary<long, (TextBlock Money, TextBlock Now)> _rows = new();
    private readonly List<(MergedTrade Group, TextBlock Money)> _groups = new();
    private readonly List<(string Symbol, TextBlock Price)> _quotes = new();
    private TextBlock? _balance, _equity, _floating, _free;
    private readonly HashSet<long> _picked = new();
    private bool _picking, _paused;
    private string? _stopped, _pauseReason;
    private string _shape = "", _readFor = "";

    public TradesPage() : base(every: 10)
    {
        Body.Children.Add(_waiting);
        Body.Children.Add(_top);
        Body.Children.Add(_book);
        Body.Children.Add(_prices);
        _waiting.Changed += () => { _shape = ""; Queue(); };
    }

    protected override void Shown() => Again();

    protected override async void Again()
    {
        if (Account.Now is not { } on) return;
        try
        {
            var a = J.O(await CoreAsync(HttpMethod.Get, "/execution", on: on), "account");
            if (!Account.Still(on)) return;
            (_paused, _stopped, _pauseReason, _readFor) = (J.B(a, "paused"), J.S(a, "hard_stop") is { Length: > 0 } h ? h : null, J.S(a, "pause_reason"), on.Account.Id);
            Live();
        }
        catch (Exception) { /* The account's own state says when it cannot be reached. */ }
    }

    protected override void Live()
    {
        _waiting.Refresh();
        var on = Account.Now;
        if (on is null)
        {
            var status = Account.Status;
            var none = $"none|{Account.Active?.Id}|{status?.Title}|{status?.Detail}";
            if (none == _shape) return;
            _shape = none;
            _top.Children.Clear();
            _book.Children.Clear();
            _prices.Children.Clear();
            _top.Children.Add(NeedsAccount("Your balance, open trades and waiting orders appear here.") ?? new Border());
            return;
        }
        var s = on.State;
        var stopped = _readFor == on.Account.Id ? _stopped : null;
        var paused = _readFor == on.Account.Id && _paused;
        var shape = string.Join("|", on.Account.Id, on.Account.Name, s.Armed, Account.TradingOn, s.TransportUp, paused, stopped, WaitingCard.Needed, _picking, string.Join(",", _picked), ActualTheme,
            string.Join(",", s.Positions.Select(p => $"{p.Ticket}:{p.Volume}:{p.Sl}:{p.Tp}")), string.Join(",", s.Orders.Select(o => $"{o.Ticket}:{o.Volume}:{o.Sl}:{o.Tp}:{o.Price}")),
            string.Join(";", s.TradeGroups.Select(g => string.Join(",", g))), string.Join(",", Watched(s)));
        if (shape != _shape)
        {
            _shape = shape;
            Draw(on, paused, stopped);
        }
        Figures(on);
    }

    private static List<string> Watched(EngineSnapshot s) => s.Positions.Select(p => p.Symbol).Concat(s.Orders.Select(o => o.Symbol)).Concat(s.Specs.Keys.Order()).Distinct().Where(s.Specs.ContainsKey).Take(12).ToList();

    private void Draw(Trading on, bool paused, string? stopped)
    {
        var s = on.State;
        var ready = s.TransportUp && !WaitingCard.Needed;
        var can = ready && s.Armed && !on.Account.ViewOnly;
        _rows.Clear();
        _groups.Clear();
        _top.Children.Clear();
        _book.Children.Clear();

        TextBlock Figure() { var t = Make.Text("", "KRowTitle"); t.FontSize = 20; return t; }
        (_balance, _equity, _floating, _free) = (Figure(), Figure(), Figure(), Figure());
        var figures = Make.Wrapped(Make.Stack(2, Make.Text("Balance", "KReason"), _balance), Make.Stack(2, Make.Text("Equity", "KReason"), _equity),
            Make.Stack(2, Make.Text("Open profit or loss", "KReason"), _floating), Make.Stack(2, Make.Text("Free margin", "KReason"), _free));
        figures.Across = 36;
        _top.Children.Add(Make.Card(Make.Text(TradeActions.On(on.Account), "KReason"), figures));
        if (!s.TransportUp) _top.Children.Add(Make.Notice("▲ Reconnecting to the account. These are the last figures, and nothing can be sent until it is back."));
        if (on.Account.ViewOnly) _top.Children.Add(Make.Notice("This account is view only. It cannot trade."));
        else if (!s.Armed && on.Account.Paper)
        {
            if (!Account.TradingOn) _top.Children.Add(Make.Notice(Make.Row(Make.Text($"{Arming.Off(true).Why} {Account.PaperTrouble}".Trim()), Make.Button(Arming.Off(true).Fix, () => _ = TradeActions.ArmAsync(XamlRoot), primary: true), line: false)));
        }
        else if (!s.Armed)
            _top.Children.Add(Make.Notice(Make.Row(Make.Text("○ Disarmed: nothing can be sent to this account until you arm it."), Make.Button("Arm it", () => _ = TradeActions.ArmAsync(XamlRoot), primary: true), line: false)));
        if (stopped is not null) _top.Children.Add(Make.Notice($"▲ New trades are stopped: {stopped}"));
        else if (paused) _top.Children.Add(Make.Notice($"New trades are paused{(_pauseReason is { Length: > 0 } why ? $": {why}" : "")}. Open ones are still managed."));

        var winners = s.Positions.Where(p => p.Net > 0).Select(TradeRow.Of).ToList();
        _top.Children.Add(Make.Wrapped(
            Make.Button("New order", () => DesktopSession.Go("/trade/new"), primary: true, enabled: ready),
            Make.Button("Open the chart", () => { if ((s.Positions.FirstOrDefault()?.Symbol ?? s.Orders.FirstOrDefault()?.Symbol) is { } m) DesktopSession.ShowMarket(EngineSnapshot.Plain(m)); else DesktopSession.Go("/chart"); }),
            Make.Button("Your rules", () => DesktopSession.Go("/rules")),
            on.Account.ViewOnly ? null : Make.Work(paused || stopped is not null ? "Resume new trades" : "Pause new trades", () => PauseAsync(on, paused || stopped is not null), Say, enabled: ready),
            s.Positions.Count > 1 ? Make.Button("Winners to breakeven", () => _ = ManyAsync(on, "Move winners to breakeven?", winners, "breakeven", "Move their stops"), enabled: can && winners.Count > 0) : null,
            s.Positions.Count > 1 ? Make.Button("Close all in profit", () => _ = ManyAsync(on, "Close every trade in profit?", winners, "close", "Close them"), enabled: can && winners.Count > 0) : null,
            s.Orders.Count > 1 ? Make.Button("Cancel all waiting orders", () => _ = ManyAsync(on, "Cancel every waiting order?", s.Orders.Select(TradeRow.Of).ToList(), "close", "Cancel them"), enabled: can) : null));

        var merged = TradeGroups.Merged(s);
        var inside = merged.SelectMany(g => g.Trades.Select(t => t.Ticket)).ToHashSet();
        var all = s.Positions.Select(TradeRow.Of).Concat(s.Orders.Select(TradeRow.Of)).ToList();
        _picked.IntersectWith(all.Select(t => t.Ticket));

        _book.Children.Add(Make.Heading($"Open trades ({s.Positions.Count})"));
        if (s.Positions.Count == 0) _book.Children.Add(Make.Text("Nothing open.", "KReason"));
        foreach (var g in merged) _book.Children.Add(Merged(on, g, can));
        foreach (var p in s.Positions.Where(p => !inside.Contains(p.Ticket))) _book.Children.Add(Card(on, TradeRow.Of(p), can));
        if (s.Orders.Any(o => !inside.Contains(o.Ticket)) || s.Orders.Count == 0)
        {
            _book.Children.Add(Make.Heading($"Waiting orders ({s.Orders.Count})"));
            if (s.Orders.Count == 0) _book.Children.Add(Make.Text("None.", "KReason"));
        }
        foreach (var o in s.Orders.Where(o => !inside.Contains(o.Ticket))) _book.Children.Add(Card(on, TradeRow.Of(o), can));
        if (_picking) _book.Children.Add(Picker(on, all));
        else if (all.GroupBy(t => (t.Symbol, t.Buy)).Any(g => g.Count() > 1)) _book.Children.Add(Make.Wrapped(Make.Button("Merge trades", () => { _picking = true; Live(); })));

        _prices.Children.Clear();
        _quotes.Clear();
        if (on.Account.ViewOnly) return;
        var list = new Columns { Least = 260, Gap = 28, Under = 4 };
        foreach (var symbol in Watched(s))
        {
            var price = Make.Text("—", "KReason");
            _quotes.Add((symbol, price));
            list.Children.Add(Make.Row(Make.Stack(2, Make.Text(MarketNames.Friendly(EngineSnapshot.Plain(symbol)), "KRowTitle"), price),
                Make.Button("Order", () => { TicketPage.Market = symbol; DesktopSession.Go("/trade/new"); }, $"New order on {MarketNames.Friendly(EngineSnapshot.Plain(symbol))}", enabled: ready)));
        }
        if (_quotes.Count > 0) _prices.Children.Add(Make.Card(Make.Heading("Live prices"), list));
    }

    private void Figures(Trading on)
    {
        var s = on.State;
        if (_balance is null) return;
        _balance.Text = Money.Format(s.Balance, s.Currency);
        _equity!.Text = Money.Format(s.Equity, s.Currency);
        _free!.Text = Money.Format(s.MarginFree, s.Currency);
        Paint(_floating!, s.Positions.Sum(p => p.Net), s.Currency);
        foreach (var p in s.Positions)
            if (_rows.TryGetValue(p.Ticket, out var row))
            {
                Paint(row.Money, p.Net, s.Currency);
                row.Now.Text = s.Quotes.TryGetValue(p.Symbol, out var q) ? $"Now {PriceAxis.FormatPrice(p.IsBuy ? q.Bid : q.Ask, TradeActions.Digits(s, p.Symbol, p.PriceOpen))}" : "";
            }
        foreach (var o in s.Orders)
            if (_rows.TryGetValue(o.Ticket, out var row) && s.Quotes.TryGetValue(o.Symbol, out var q)) row.Now.Text = $"Now {PriceAxis.FormatPrice(o.IsBuy ? q.Ask : q.Bid, TradeActions.Digits(s, o.Symbol, o.Price))}";
        foreach (var (g, money) in _groups) Paint(money, s.Positions.Where(p => g.Trades.Any(t => t.Ticket == p.Ticket)).Sum(p => p.Net), s.Currency);
        foreach (var (symbol, price) in _quotes)
            if (s.Quotes.TryGetValue(symbol, out var q)) { var d = TradeActions.Digits(s, symbol, q.Bid); price.Text = $"Bid {PriceAxis.FormatPrice(q.Bid, d)}, ask {PriceAxis.FormatPrice(q.Ask, d)}"; }
    }

    private void Paint(TextBlock t, double value, string currency)
    {
        t.Text = Money.Words(value, currency);
        if (Make.ResultColour(this, value) is { } c) t.Foreground = Ui.Brush(c);
        else t.ClearValue(TextBlock.ForegroundProperty);
    }

    private UIElement Card(Trading on, TradeRow t, bool can)
    {
        var digits = TradeActions.Digits(on.State, t.Symbol, t.Entry);
        var name = TradeActions.Name(t);
        var money = Make.Text("", "KRowTitle");
        var now = Make.Text("", "KReason");
        _rows[t.Ticket] = (money, now);
        string Level(double v) => v > 0 ? PriceAxis.FormatPrice(v, digits) : "None";
        Button Act(string words, Action go) => Make.Button(words, go, $"{words}: {name}", enabled: can);
        return Make.Card(
            Make.Row(Make.Stack(2, Make.Text(name, "KRowTitle"), Make.Line(10, Make.Text($"{(t.Pending ? "Waits for" : "From")} {PriceAxis.FormatPrice(t.Entry, digits)}", "KReason"), now, Make.Text($"#{t.Ticket}", "KReason"))), t.Pending ? null : money, line: false),
            Make.Figures(("Stop", Level(t.Sl), null), ("Target", Level(t.Tp), null), t.StopLimit > 0 ? ("Limit price", Level(t.StopLimit), null) : ("Size", $"{OrderDraft.Plain(t.Volume)} lots", null), t.Expiry > 0 ? ("Ends", Make.When(t.Expiry), null) : ("", "", null)),
            Make.Wrapped(
                Act(t.Pending ? "Edit" : "Stop and target", () => _ = TradeActions.EditAsync(XamlRoot, on, t)),
                t.Pending ? null : Act("Breakeven", () => _ = TradeActions.BreakevenAsync(XamlRoot, on, t)),
                t.Pending ? null : Act("Close part", () => _ = TradeActions.PartAsync(XamlRoot, on, t)),
                t.Pending ? null : Act("Trailing stop", () => _ = TrailAsync(on, t)),
                Make.Button("On the chart", () => DesktopSession.ShowMarket(EngineSnapshot.Plain(t.Symbol)), $"Open {name} on the chart"),
                Act(t.Pending ? "Cancel order" : "Close", () => _ = TradeActions.CloseAsync(XamlRoot, on, t))));
    }

    // ── Several at once ─────────────────────────────────────────────────────

    private UIElement Merged(Trading on, MergedTrade g, bool can)
    {
        var filled = g.Trades.Where(t => !t.Pending).ToList();
        var lots = filled.Sum(t => t.Volume);
        var digits = TradeActions.Digits(on.State, g.Symbol, g.Trades[0].Entry);
        var market = MarketNames.Friendly(EngineSnapshot.Plain(g.Symbol));
        var money = Make.Text("", "KRowTitle");
        _groups.Add((g, money));
        string Same(Func<TradeRow, double> of) => g.Trades.Select(of).Distinct().Count() > 1 ? "Different" : of(g.Trades[0]) is > 0 and var v ? PriceAxis.FormatPrice(v, digits) : "None";
        var each = Make.Stack(8, g.Trades.Select(t => (UIElement?)Card(on, t, can)).ToArray());
        return Make.Card(
            Make.Row(Make.Stack(2, Make.Text($"{(g.Buy ? "▲ Buy" : "▼ Sell")} {market}, merged", "KRowTitle"),
                Make.Text($"{OrderDraft.Plain(Math.Round(lots, 8))} lots in {filled.Count} {(filled.Count == 1 ? "trade" : "trades")}{(g.Trades.Count > filled.Count ? $", {g.Trades.Count - filled.Count} waiting" : "")}", "KReason")), money, line: false),
            Make.Figures(("Average entry", lots > 0 ? PriceAxis.FormatPrice(filled.Sum(t => t.Volume * t.Entry) / lots, digits) : "—", null), ("Stop", Same(t => t.Sl), null), ("Target", Same(t => t.Tp), null)),
            Make.Wrapped(
                Make.Button("Breakeven", () => _ = ManyAsync(on, $"Move all {market} stops to breakeven?", filled, "breakeven", "Move the stops"), $"Breakeven for merged {market}", enabled: can && filled.Count > 0),
                Make.Button("Stop and target", () => _ = LevelsAsync(on, g, digits), $"Stop and target for merged {market}", enabled: can),
                Make.Button("Close half", () => _ = ManyAsync(on, $"Close half of each {market} trade?", filled, "partial", "Close half", 50), $"Close half of merged {market}", enabled: can && filled.Count > 0),
                Make.Work("Split", async () =>
                {
                    await CoreAsync(HttpMethod.Post, "/trade-groups/split", new JsonObject { ["tickets"] = Tickets(g.Trades) }, on);
                    Say("Split. Each trade is on its own again.");
                }, Say, $"Split merged {market}"),
                Make.Button($"Close all {g.Trades.Count}", () => _ = ManyAsync(on, $"Close all {g.Trades.Count} {market} trades?", g.Trades, "close", $"Close all {g.Trades.Count}"), $"Close merged {market}", enabled: can)),
            new Expander { Header = "Each trade", Content = each, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch });
    }

    private static JsonArray Tickets(IEnumerable<TradeRow> trades) => new(trades.Select(t => (JsonNode?)t.Ticket).ToArray());

    /// <summary>The same change to each of these and no other, after one question that names them. Sent one by one; it stops at the first with no answer.</summary>
    private async Task ManyAsync(Trading on, string title, IReadOnlyList<TradeRow> trades, string action, string yes, double percent = 0, double? sl = null, double? tp = null)
    {
        var reach = trades.Count(t => TradeGroups.Operation(on.State, t, action, percent, sl, tp) is not null);
        if (reach == 0) { Say("None of these trades can be changed that way."); return; }
        var body = Make.Stack(8, Make.Text($"On {TradeActions.On(on.Account)}. {reach} of {trades.Count}, and nothing else is touched:"), Make.Text(string.Join("\n", trades.Select(t => $"{TradeActions.Name(t)}, #{t.Ticket}"))),
            action == "close" ? Make.Text("Open trades close at the market price.", "KReason") : null);
        if (!await Make.AskAsync(XamlRoot, title, body, yes, "Keep them", danger: true)) return;
        var result = await TradeGroups.RunAsync(trades, t => TradeGroups.Operation(on.State, t, action, percent, sl, tp), (t, op) => Account.SendAsync(on, OrderDesk.Change(on.Account.Id, on.State, t, op, $"{yes}: {TradeActions.Name(t)}")));
        Say(result.Words(trades.Count));
        Queue();
    }

    private async Task LevelsAsync(Trading on, MergedTrade g, int digits)
    {
        double sl = double.NaN, tp = double.NaN;
        var step = Math.Pow(10, -digits);
        var stop = new FigureBox("Stop", step) { PlaceholderText = "Leave as is" };
        var target = new FigureBox("Target", step) { PlaceholderText = "Leave as is" };
        stop.Changed += v => sl = v;
        target.Changed += v => tp = v;
        var note = Make.Says();
        string? Problem()
        {
            if (!double.IsFinite(sl) && !double.IsFinite(tp)) return "Type a stop or a target.";
            var q = on.State.Quotes.TryGetValue(g.Symbol, out var quote) ? quote : (Quote?)null;
            return g.Trades.Select(t => t.EditProblem(double.IsFinite(sl) ? sl : t.Sl, double.IsFinite(tp) ? tp : t.Tp, t.Entry, q)).FirstOrDefault(p => p is not null);
        }
        if (!await Make.AskAsync(XamlRoot, "Stop and target for all of them", Make.Stack(12, Make.Text("An empty box leaves each trade’s own."), Make.Wrapped(stop, target), note), "Review", ready: () => { Make.Say(note, Problem() ?? ""); return Problem() is null; })) return;
        await ManyAsync(on, "Change these levels?", g.Trades, "edit", "Change them", 0, double.IsFinite(sl) ? sl : null, double.IsFinite(tp) ? tp : null);
    }

    private UIElement Picker(Trading on, IReadOnlyList<TradeRow> all)
    {
        var chosen = all.Where(t => _picked.Contains(t.Ticket)).ToList();
        var boxes = all.Select(t =>
        {
            var box = new CheckBox { Content = $"{TradeActions.Name(t)} at {PriceAxis.FormatPrice(t.Entry, TradeActions.Digits(on.State, t.Symbol, t.Entry))}{(t.Pending ? " (waiting)" : "")} #{t.Ticket}", IsChecked = _picked.Contains(t.Ticket),
                IsEnabled = _picked.Contains(t.Ticket) || chosen.Count == 0 || chosen[0].Symbol == t.Symbol && chosen[0].Buy == t.Buy };
            box.Click += (_, _) => { if (!_picked.Remove(t.Ticket)) _picked.Add(t.Ticket); Live(); };
            return (UIElement?)box;
        }).ToArray();
        var problem = TradeGroups.Problem(chosen);
        return Make.Card(Make.Heading("Merge into one trade"), Make.Text(problem is not null && chosen.Count > 0 ? problem : "Same market, same direction. The account keeps them as separate tickets, and each channel still manages its own.", "KReason"), Make.Stack(2, boxes),
            Make.Wrapped(Make.Work(chosen.Count > 0 ? $"Merge {chosen.Count}" : "Merge", async () =>
            {
                // A trade already merged brings the rest of its group with it.
                var groups = TradeGroups.Merged(on.State);
                var tickets = chosen.SelectMany(t => groups.FirstOrDefault(g => g.Trades.Any(x => x.Ticket == t.Ticket))?.Trades ?? new[] { t }).DistinctBy(t => t.Ticket).ToList();
                await CoreAsync(HttpMethod.Post, "/trade-groups", new JsonObject { ["tickets"] = Tickets(tickets) }, on);
                _picking = false;
                _picked.Clear();
                Say($"{tickets.Count} trades now act as one. Nothing changed on the account.");
                Queue();
            }, Say, primary: true, enabled: problem is null), Make.Button("Cancel", () => { _picking = false; _picked.Clear(); Live(); })));
    }

    // ── Pausing and trailing ────────────────────────────────────────────────

    private async Task PauseAsync(Trading on, bool resume)
    {
        if (resume && !await Make.AskAsync(XamlRoot, "Resume new trades?", $"New trades can be opened again on {TradeActions.On(on.Account)}: yours, and automatic ones that are on.", "Resume", "Not now")) return;
        await CoreAsync(HttpMethod.Post, resume ? "/execution/resume" : "/execution/pause", resume ? new JsonObject { ["acknowledge"] = true } : new JsonObject { ["reason"] = "Paused from the desktop app" }, on);
        Say(resume ? "New trades are on again." : "New trades are paused. Open ones are still managed.");
        Again();
    }

    private async Task TrailAsync(Trading on, TradeRow t)
    {
        JsonNode? now;
        try { now = await CoreAsync(HttpMethod.Get, $"/positions/{t.Ticket}/trailing", on: on); }
        catch (Exception e) { Say(Make.Problem(e)); return; }
        if (J.S(now, "locked_channel") is { Length: > 0 } channel) { Say($"This trade came from {channel}, which does not allow trailing."); return; }
        var rule = J.O(now, "override");
        var how = rule is null ? "usual" : J.B(rule, "enabled") ? "own" : "never";
        var unit = J.S(J.O(rule, "start"), "unit") == "r" ? "r" : "pips";
        var after = J.N(J.O(rule, "start"), "value") ?? 30;
        var distance = J.N(rule, "distance_pips") ?? 20;
        var step = J.N(rule, "step_pips") ?? 5;
        FigureBox Box(string name, double v, Action<double> set) { var b = new FigureBox(name, 1); b.Set(v); b.Changed += set; return b; }
        var own = Make.Wrapped(Box("Start once it is ahead by", after, v => after = v), Make.Pick("Measured in", new[] { ("pips", "Pips"), ("r", "R (its first risk)") }, unit, v => unit = v),
            Box("Distance behind price (pips)", distance, v => distance = v), Box("Step (pips)", step, v => step = v));
        void Show() => own.Visibility = how == "own" ? Visibility.Visible : Visibility.Collapsed;
        var pick = Make.Pick("This trade", new[] { ("usual", "As set in Trade management"), ("own", "Trail it by its own distance"), ("never", "Never trail it") }, how, v => { how = v; Show(); }, 280);
        Show();
        var note = Make.Says();
        bool Ready()
        {
            var ok = how != "own" || after > 0 && distance > 0 && step > 0;
            Make.Say(note, ok ? "" : "Type a number above 0 in each box.");
            return ok;
        }
        var body = Make.Stack(12, Make.Text($"{TradeActions.Name(t)}. The app moves the stop behind the price {(DesktopSession.Account.Active is { Paper: true } ? "while it is open" : "while it is open and the account is armed")}. It only ever tightens."), pick, own, note);
        if (!await Make.AskAsync(XamlRoot, "Trailing stop", body, "Save", ready: Ready)) return;
        try
        {
            if (how == "usual") await CoreAsync(HttpMethod.Delete, $"/positions/{t.Ticket}/trailing", on: on);
            else
            {
                var next = rule is null ? new JsonObject() : (JsonObject)rule.DeepClone();
                next["enabled"] = how == "own";
                if (how == "own")
                {
                    next["start"] = new JsonObject { ["unit"] = unit, ["value"] = after };
                    next["distance_pips"] = distance;
                    next["step_pips"] = step;
                }
                await CoreAsync(HttpMethod.Put, $"/positions/{t.Ticket}/trailing", next, on);
            }
            Say(how switch { "own" => $"{TradeActions.Name(t)} trails by {OrderDraft.Plain(distance)} pips once it is ahead.", "never" => $"{TradeActions.Name(t)} is never trailed.", _ => $"{TradeActions.Name(t)} follows Trade management." });
        }
        catch (Exception e) { Say("Not saved. " + Make.Problem(e)); }
    }
}

/// <summary>A new order with every choice on one page. It is always looked at once more before it is sent.</summary>
internal sealed partial class TicketPage : Page
{
    /// <summary>The market to start with, by the broker's own name.</summary>
    public static string? Market;

    /// <summary>An idea to start the ticket from. Every part of it can be changed, and nothing is sent until the member sends it.</summary>
    public sealed record Idea(string Market, bool Buy, double Stop, double Target, double RiskPercent);
    public static Idea? From;

    private static readonly (string, string)[] Kinds =
    {
        ("market", "Now, at the market"), ("limit", "At a better price (limit)"), ("stop", "Once the price gets there (stop)"), ("stop_limit", "Stop, then limit"),
    };

    private readonly WaitingCard _waiting = new();
    private readonly StackPanel _form = new() { Spacing = 14 };
    private readonly TextBlock _sums = Make.Text("");
    private readonly StopWarningLine _warning = new();
    private readonly TextBlock _problem = Make.Text("");
    private readonly TextBlock _bid = Make.Text("—", "KRowTitle"), _ask = Make.Text("—", "KRowTitle"), _spread = Make.Text("", "KReason");
    private Button? _send;
    private string _symbol = "", _kind = "market", _mode = "lots", _shape = "";
    private bool _buy = true, _sending;
    private bool _priceTouched, _limitTouched;
    private double _size = double.NaN, _price = double.NaN, _limit = double.NaN, _sl, _tp;
    private DateTimeOffset? _ends;

    public TicketPage()
    {
        Body.Children.Add(Make.Wrapped(Make.Button("Back to trades", () => DesktopSession.Go("/trade"))));
        Body.Children.Add(_waiting);
        Body.Children.Add(_form);
        _waiting.Changed += () => { _shape = ""; Queue(); };
        if (Market is { } m) (_symbol, Market) = (m, null);
        if (From is { } idea)
        {
            From = null;
            (_symbol, _buy, _sl, _tp, _mode, _size) = (idea.Market, idea.Buy, idea.Stop, idea.Target, "percent", idea.RiskPercent);
        }
    }

    protected override void Live()
    {
        _waiting.Refresh();
        var on = Account.Now;
        if (on is not null && !on.State.Specs.ContainsKey(_symbol)) _symbol = on.State.BrokerSymbol(DesktopSession.State.Main.Symbol) ?? on.State.Specs.Keys.Order().FirstOrDefault() ?? "";
        var shape = on is null ? $"none{Account.Active?.Id}{Account.Status?.Title}" : string.Join("|", on.Account.Id, _symbol, _kind, _buy, _mode, _ends is null, on.State.Specs.Count, WaitingCard.Needed, on.State.Armed, on.Account.ViewOnly);
        if (shape != _shape) { _shape = shape; Draw(on); }
        if (on is not null) Sums(on);
    }

    private void Draw(Trading? on)
    {
        Ui.Free(_bid, _ask, _spread, _sums, _problem);
        _form.Children.Clear();
        _send = null;
        if (on is null) { _form.Children.Add(NeedsAccount("An order goes to the account in use.") ?? new Border()); return; }
        if (WaitingCard.Needed) return;
        if (on.State.Specs.Count == 0) { _form.Children.Add(Make.Text("Waiting for the account’s terms for its markets…")); return; }
        var spec = on.State.Specs[_symbol];
        if (!double.IsFinite(_size)) _size = DesktopSession.State.Lots.TryGetValue(EngineSnapshot.Plain(_symbol), out var kept) ? kept : spec.VolumeMin;
        var step = Math.Pow(10, -spec.Digits);
        FigureBox Box(string name, double by, double v, Action<double> set, string hint = "")
        {
            var b = new FigureBox(name, by, 150) { PlaceholderText = hint };
            b.Set(v > 0 ? v : double.NaN);
            b.Changed += x => { set(x); Live(); };
            return b;
        }
        // Emptied is none; anything typed that is not a price is not.
        FigureBox Level(string name, double v, Action<double> set) { FigureBox b = null!; b = Box(name, step, v, x => set(double.IsFinite(x) ? x : b.Text.Trim().Length == 0 ? 0 : double.NaN), "None"); return b; }

        Button Side(bool buy, string label, TextBlock price)
        {
            var b = new Button { Content = Make.Stack(2, Make.Text($"{(buy == _buy ? "✓ " : "")}{label}"), price), MinWidth = 150 };
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(b, $"{label}{(buy == _buy ? ", chosen" : "")}");
            if (buy == _buy) b.BorderThickness = new Thickness(2);
            b.Click += (_, _) => { _buy = buy; Live(); };
            return b;
        }
        var market = Make.Pick("Market", on.State.Specs.Keys.Order().Select(k => (k, MarketNames.WithSymbol(k))), _symbol, v => { _symbol = v; _price = _limit = double.NaN; _priceTouched = _limitTouched = false; _sl = _tp = 0; Live(); }, 240);
        var quick = _mode == "lots" ? new[] { 0.01, 0.05, 0.1, 0.25, 0.5, 1 }.Where(v => Math.Abs(OrderDraft.BrokerLots(v, spec) - v) < 1e-9) : _mode == "percent" ? new[] { 0.25, 0.5, 1, 2 } : Array.Empty<double>();
        var size = Box(_mode switch { "cash" => $"Cash at risk ({on.State.Currency})", "percent" => "Percent of equity at risk", _ => "Lots" }, _mode == "lots" ? spec.VolumeStep : _mode == "percent" ? 0.25 : 10, _size, v => _size = v);
        UIElement? ends = null;
        if (_kind != "market")
        {
            var date = new CalendarDatePicker { Header = "Ends on (optional)", Date = _ends, PlaceholderText = "No end", MinDate = DateTimeOffset.Now.Date };
            var time = new TimePicker { Header = "At", Time = _ends?.TimeOfDay ?? new TimeSpan(22, 0, 0), ClockIdentifier = "24HourClock", IsEnabled = _ends is not null };
            void Set() { _ends = date.Date is { } d ? new DateTimeOffset(d.Date + time.Time) : null; time.IsEnabled = _ends is not null; Live(); }
            date.DateChanged += (_, _) => Set();
            time.TimeChanged += (_, _) => Set();
            ends = Make.Wrapped(date, time);
        }
        // With 1-click on, this page is the look at it and the button sends.
        _send = Make.Work(DesktopSession.OneClick(on.Account.Id) ? $"{(_buy ? "▲ Place buy" : "▼ Place sell")}{(_kind == "market" ? "" : $" {_kind.Replace('_', ' ')}")}" : "Review the order", SendAsync, Say, primary: true);
        _problem.Visibility = Visibility.Visible;
        _form.Children.Add(Make.Card(
            Make.Text($"For {TradeActions.On(on.Account)}.", "KReason"), Make.Wrapped(market, Make.Pick("When", Kinds, _kind, v => { _kind = v; _priceTouched = _limitTouched = false; Live(); }, 260)),
            Make.Wrapped(Side(false, "▼ Sell at", _bid), Side(true, "▲ Buy at", _ask), _spread),
            _kind == "market" ? null : Make.Wrapped(Box(_kind == "stop_limit" ? "Price that sets it off" : "Price", step, _price, v => { _price = v; _priceTouched = true; }), _kind == "stop_limit" ? Box("Limit price", step, _limit, v => { _limit = v; _limitTouched = true; }) : null, ends),
            Make.Wrapped(Make.Pick("Size by", new[] { ("lots", "Lots"), ("cash", "Cash at risk"), ("percent", "Percent of equity") }, _mode, v => { _mode = v; _size = v == "lots" ? spec.VolumeMin : v == "percent" ? 1 : double.NaN; Live(); }), size),
            Make.Wrapped(quick.Select(v => (UIElement?)Make.Button(_mode == "percent" ? $"{OrderDraft.Plain(v)}%" : OrderDraft.Plain(v), () => { _size = v; size.Set(v); Live(); })).ToArray()),
            Make.Wrapped(Level("Stop (optional)", _sl, v => _sl = v), Level("Target (optional)", _tp, v => _tp = v)),
            _sums, _warning.Text, _problem, Make.Wrapped(_send)));
    }

    private (OrderDraft Draft, string? Problem, double Risk) Read(Trading on)
    {
        var spec = on.State.Specs[_symbol];
        var q = on.State.Quotes.TryGetValue(_symbol, out var found) ? found : default;
        var entry = _kind == "market" ? _buy ? q.Ask : q.Bid : _price;
        var (lots, risk, wrong) = _mode == "lots" ? (_size, 0, (string?)null) : OrderDraft.Sized(_mode, _size, on.State.Equity, entry, _sl, spec);
        var ends = _kind != "market" && _ends is { } e ? e.ToUnixTimeSeconds() : 0;
        var d = new OrderDraft(_symbol, _buy, _kind, _kind == "market" ? 0 : _price, _sl, _tp, lots) { LimitPrice = _kind == "stop_limit" ? _limit : 0, Expiry = ends };
        if (on.Account.ViewOnly) return (d, "This account is view only. It cannot trade.", risk);
        if (!on.State.Armed) return (d, Arming.Off(on.Account.Paper).Why, risk);
        if (!on.State.TransportUp) return (d, "Reconnecting to the account. Nothing can be sent until it is back.", risk);
        if (ends > 0 && ends < DateTimeOffset.UtcNow.ToUnixTimeSeconds() + 60) return (d, "The end must be later than now.", risk);
        return (d, wrong ?? d.Problem(q, spec, Account.StopRuleFor(_symbol)), risk);
    }

    private void Sums(Trading on)
    {
        if (_send is null || !on.State.Specs.TryGetValue(_symbol, out var spec)) return;
        var q = on.State.Quotes.TryGetValue(_symbol, out var found) ? found : default;
        _bid.Text = q.Bid > 0 ? PriceAxis.FormatPrice(q.Bid, spec.Digits) : "—";
        _ask.Text = q.Ask > 0 ? PriceAxis.FormatPrice(q.Ask, spec.Digits) : "—";
        _spread.Text = q.Ask > 0 && q.Bid > 0 ? $"Spread {PriceAxis.FormatPrice(q.Ask - q.Bid, spec.Digits)}" : "";
        var (d, problem, _) = Read(on);
        var entry = d.EntryAt(q);
        var words = new List<string> { entry > 0 ? $"Entry {PriceAxis.FormatPrice(entry, spec.Digits)}." : _kind == "market" ? "Waiting for a live price." : "No entry price yet." };
        if (d.Lots > 0) words.Add($"{OrderDraft.Plain(d.Lots)} lots.");
        words.Add(d.Sl > 0 && d.MoneyAt(d.Sl, q, spec) is { } loss ? $"At the stop: {Money.Words(loss, on.State.Currency)}." : d.Sl == 0 ? "No stop, so there is no set limit on the loss." : "");
        if (d.Tp > 0 && d.MoneyAt(d.Tp, q, spec) is { } gain) words.Add($"At the target: {Money.Words(gain, on.State.Currency)}.");
        if (d.Sl > 0 && d.Tp > 0 && entry > 0 && Math.Abs(entry - d.Sl) > 0) words.Add($"Reward to risk {Math.Abs(d.Tp - entry) / Math.Abs(entry - d.Sl):0.00} to 1.");
        _sums.Text = string.Join(' ', words.Where(w => w.Length > 0));
        if (entry > 0 && double.IsFinite(d.Sl)) _warning.Look(on, _symbol, d.Sl > 0 ? Math.Abs(entry - d.Sl) : 0);
        // A price box nobody has typed in yet is not a mistake.
        var yet = on.State.Armed && on.State.TransportUp && !on.Account.ViewOnly && _kind != "market" && ((!(_price > 0) && !_priceTouched) || (_kind == "stop_limit" && !(_limit > 0) && !_limitTouched));
        _problem.Text = problem is null ? "" : yet ? _price > 0 ? "Enter the limit price to go on." : "Enter the price to go on." : $"▲ {problem}";
        _send.IsEnabled = problem is null && !_sending;
    }

    private async Task SendAsync()
    {
        if (Account.Now is not { } on || _sending) return;
        var (d, problem, _) = Read(on);
        if (problem is not null) { Say(problem); return; }
        var spec = on.State.Specs[_symbol];
        string P(double v) => PriceAxis.FormatPrice(v, spec.Digits);
        var market = MarketNames.Friendly(EngineSnapshot.Plain(_symbol));
        var about = $"{d.Words}, {OrderDraft.Plain(d.Lots)} lots, {market}, on {TradeActions.On(on.Account)}";
        var body = Make.Stack(10, Make.Text($"{d.Words} {OrderDraft.Plain(d.Lots)} lots of {market}{(d.Kind == OrderDraft.Market ? "" : $" at {P(d.Entry)}")}{(d.LimitPrice > 0 ? $", then a limit at {P(d.LimitPrice)}" : "")}.", "KRowTitle"),
            Make.Text($"{(d.Sl > 0 ? $"Stop {P(d.Sl)}" : "No stop")}, {(d.Tp > 0 ? $"target {P(d.Tp)}" : "no target")}{(d.Expiry > 0 ? $", ends {Make.When(d.Expiry)}" : "")}."), Make.Text(_sums.Text, "KReason"),
            on.Account.RealMoney ? Make.Notice($"▲ Real money, on {on.Account.Name}.") : Make.Text($"On {TradeActions.On(on.Account)}."));
        if (!DesktopSession.OneClick(on.Account.Id) && !await Make.AskAsync(XamlRoot, "Send this order?", body, $"{(d.Buy ? "▲ Buy" : "▼ Sell")} {OrderDraft.Plain(d.Lots)} lots", "Not yet")) return;
        if (!await TradeActions.SizeAgreedAsync(XamlRoot, on, d.Symbol, d.Lots, atOnce: DesktopSession.OneClick(on.Account.Id))) return;
        // The price moved on while it was being read: it is checked once more as it leaves.
        if (Account.Now is not { } now || now.Account.Id != on.Account.Id) { Say("The account in use changed. Nothing was sent."); return; }
        var (again, late, _) = Read(now);
        if (late is not null) { Say(late); return; }
        if (_sending || again.Lots != d.Lots || again.Symbol != d.Symbol || again.Buy != d.Buy) { Say("The order changed while it was being read. Nothing was sent."); return; }
        _sending = true;
        OrderOutcome o;
        try { o = await Account.SendAsync(on, OrderDesk.Order(on.Account.Id, d, about)); }
        finally { _sending = false; }
        if (o.State == OrderState.Placed)
        {
            DesktopSession.Tell($"{o.Words} {about}.");
            DesktopSession.Go("/trade");
            return;
        }
        Say(o.Words);
        _shape = "";
        Live();
    }
}
