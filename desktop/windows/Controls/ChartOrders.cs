using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>
/// Trading on one chart (web/src/chart/OrderOnChart.tsx): the Buy and Sell bar,
/// the lines of open trades, waiting orders, alerts and an order being drawn,
/// and the card that says exactly what will be sent and where. Everything is
/// tied to the account that was on screen when it was started; if another
/// comes into use, it is put away and nothing is sent.
/// </summary>
internal sealed class ChartOrders
{
    private readonly ChartPane _pane;
    private readonly PriceChart _chart;
    private readonly Border _host;
    private readonly WaitingCard _waiting = new();
    private readonly TradeBar _bar;
    private readonly OrderCard _card;
    private Trading? _on;
    private OrderDraft? _draft;
    private string _refused = "";
    private bool _busy;
    /// <summary>A line of an open trade or order being dragged, or put down and waiting for a yes.</summary>
    private (long Ticket, string Part, double Price)? _moving;
    private (Trading On, TradeRow Trade, JsonObject Op, string Title, string Body, string Yes)? _change;
    private long? _picked;
    private bool _askingOneClick;
    private string _shape = "";

    public ChartOrders(ChartPane pane, PriceChart chart, Border cardHost)
    {
        _pane = pane;
        _chart = chart;
        _host = cardHost;
        _bar = new TradeBar(this);
        _card = new OrderCard(this);
        _waiting.Changed += Refresh;
        chart.LineDragged += OnLineDragged;
        chart.LineDropped += OnLineDropped;
        chart.LinePressed += OnLinePressed;
    }

    private static AccountService Account => DesktopSession.Account;
    public TradeBar Bar => _bar;
    public PriceChart Chart => _chart;
    public OrderDraft? Draft => _draft;
    public Trading? On => _on;
    public string Refused => _refused;
    public bool Busy => _busy;

    /// <summary>The account in use when it is connected, or null.</summary>
    private static Trading? Now => Account.Now;

    public string? BrokerSymbol => Now?.State.BrokerSymbol(_pane.Symbol);
    public EngineSpec? Spec => BrokerSymbol is { } s ? Now!.State.Specs.GetValueOrDefault(s) : null;

    /// <summary>The broker's own price: never the public feed's for a real account.</summary>
    public Quote? Quote => !Account.ShowsBroker ? null : _pane.LatestQuote is { } q && q.Bid > 0 && q.Ask > 0 ? q : null;

    public double Lots
    {
        // A size kept from before is shown as it is. One this broker does not take is refused, not moved into its range.
        get => DesktopSession.State.Lots.TryGetValue(_pane.Symbol, out var kept) ? kept : Spec?.VolumeMin ?? 0.01;
        set
        {
            DesktopSession.State.Lots[_pane.Symbol] = value;
            DesktopSession.SaveSoon();
            Refresh();
        }
    }

    public bool OneClick => Account.Active is { } a && DesktopSession.OneClick(a.Id);
    /// <summary>It is a setting of the account in use, so it needs no price and no open market.</summary>
    public bool CanSwitchOneClick => OneClick || Account.Active is { ViewOnly: false };
    public string? StopRule => BrokerSymbol is { } s ? Account.StopRuleFor(s) : null;

    /// <summary>Why nothing can be sent now, or null; and what puts it right when one press can.</summary>
    public (string? Why, string Fix, Action? Run) Blocked()
    {
        static void Accounts() => DesktopSession.Go("/settings/accounts");
        if (_pane.Replaying) return ("This is the past. Stop the replay to trade.", "", null);
        if (Account.Active is not { } a) return ("No account is connected.", "Add an account", Accounts);
        if (WaitingCard.Needed) return ("An earlier request has had no answer. Check it first.", "", null);
        if (Now is not { } on) return ($"{a.Name}: {Account.Status?.Title.TrimEnd('.', '…')}.", "Open accounts", Accounts);
        if (!on.State.TransportUp) return ("This account is not connected.", "", null);
        if (a.ViewOnly) return ("This account is view only. It cannot trade.", "", null);
        if (on.State.BrokerSymbol(_pane.Symbol) is null) return ($"{a.Name} has no terms for {MarketNames.Friendly(_pane.Symbol)} yet. Its broker may not offer it.", "", null);
        if (!on.State.Armed && a.Paper && Account.TradingOn) return ("Opening this paper account…", "", null);
        if (!on.State.Armed) return (Arming.Off(a.Paper).Why, Arming.Off(a.Paper).Fix, () => _ = TradeActions.ArmAsync(_chart.XamlRoot));
        return (null, "", null);
    }

    // ── Drawing an order ────────────────────────────────────────────────────

    /// <summary>Buy or Sell pressed: an order at the market, or at <paramref name="price"/>.</summary>
    /// <param name="look">Its lines are to be dragged before it goes, so it waits for the button on its card even with 1-click on.</param>
    public void Start(bool buy, double? price = null, bool look = false)
    {
        if (Blocked().Why is { } why) { DesktopSession.Tell(why); return; }
        if (Now is not { } on || Quote is not { } q || BrokerSymbol is not { } symbol || Spec is not { } spec) { DesktopSession.Tell("Waiting for a live price."); return; }
        Clear();
        _on = on;
        var draft = OrderDraft.New(symbol, buy, price, q, Lots, spec.Digits);
        // Where the trader's own rule asks for a stop, one is drawn to be moved. No one else gets one.
        if (StopRule is not null) draft = draft.AddLine(true, q, _chart.PriceSpan, spec.Digits);
        _draft = draft;
        if (OneClick && !look && StopRule is null && draft.Problem(q, spec) is null) _ = SendAsync(atOnce: true);
        else Refresh();
    }

    /// <summary>A side dragged off the bar: the order follows the pointer until it is let go.</summary>
    public void DragTo(bool buy, double? price)
    {
        if (Blocked().Why is not null || Now is not { } on || Quote is not { } q || BrokerSymbol is not { } symbol || Spec is not { } spec) return;
        if (price is null) { if (_draft is not null) Clear(); return; }
        _on = on;
        _draft = OrderDraft.New(symbol, buy, price, q, Lots, spec.Digits);
        Refresh();
    }

    public void DropDragged(bool buy)
    {
        if (_draft is { } d) Start(buy, d.Entry);
    }

    public void Change(OrderDraft draft)
    {
        if (_busy || _draft is null) return;
        _draft = draft;
        _refused = "";
        Refresh();
    }

    public void AddLine(bool stop)
    {
        if (_draft is { } d && Quote is { } q && Spec is { } t) Change(d.AddLine(stop, q, _chart.PriceSpan, t.Digits));
    }

    public string? Problem() => _draft is { } d && Quote is { } q && Spec is { } t ? Blocked().Why ?? d.Problem(q, t, StopRule) : Blocked().Why ?? "Waiting for a live price.";

    /// <param name="atOnce">1-click: nobody has looked it over.</param>
    public async Task SendAsync(bool atOnce = false)
    {
        if (_busy || _draft is not { } d || _on is not { } on || Problem() is not null) return;
        _busy = true;
        _refused = "";
        Refresh();
        var about = $"{d.Words}, {OrderDraft.Plain(d.Lots)} lots, {MarketNames.Friendly(EngineSnapshot.Plain(d.Symbol))}, on {TradeActions.On(on.Account)}";
        OrderOutcome o;
        var agreed = false;
        try { agreed = await TradeActions.SizeAgreedAsync(_chart.XamlRoot, on, d.Symbol, d.Lots, atOnce); }
        finally { if (!agreed) { _busy = false; Refresh(); } }
        // The price may have moved on while it was asked.
        if (!agreed || Problem() is not null) { _busy = false; Refresh(); return; }
        try { o = await Account.SendAsync(on, OrderDesk.Order(on.Account.Id, d, about)); }
        finally { _busy = false; }
        if (o.State == OrderState.Refused) _refused = o.Words;
        else
        {
            if (o.State == OrderState.Placed) DesktopSession.Tell($"{o.Words} {d.Words}, {OrderDraft.Plain(d.Lots)} lots.");
            _draft = null;
            _on = null;
        }
        _waiting.Refresh();
        Refresh();
    }

    /// <summary>Puts away whatever is being drawn or looked at. True when there was something.</summary>
    public bool Clear()
    {
        if (_busy) return false;
        var had = _draft is not null || _change is not null || _picked is not null || _askingOneClick;
        (_draft, _on, _change, _moving, _picked, _askingOneClick, _refused) = (null, null, null, null, null, false, "");
        if (had) Refresh();
        return had;
    }

    public void ToggleOneClick()
    {
        if (Account.Active is not { } a) return;
        if (OneClick)
        {
            DesktopSession.SetOneClick(a.Id, false);
            DesktopSession.Tell("1-click trading is off. You are asked before each order.");
        }
        else
        {
            Clear();
            _askingOneClick = true;
        }
        Refresh();
    }

    // ── Lines on the chart ──────────────────────────────────────────────────

    private void OnLineDragged(string id, string part, double? price)
    {
        if (id == "draft")
        {
            if (price is { } p && _draft is { } d && Quote is { } q && Spec is { } t) Change(d.MoveLine(part, p, t.Digits, q));
            return;
        }
        if (long.TryParse(id, out var ticket)) _moving = price is { } at ? (ticket, part, at) : null;
        ShowLines();
    }

    private void OnLineDropped(string id, string part, double price)
    {
        if (id == "draft")
        {
            OnLineDragged(id, part, price);
            return;
        }
        if (id.StartsWith("alert:", StringComparison.Ordinal))
        {
            _ = MoveAlertAsync(id[6..], price);
            return;
        }
        _moving = null;
        if (!long.TryParse(id, out var ticket) || Now is not { } on || Find(on, ticket) is not { } t) { Refresh(); return; }
        Propose(on, t, part, price);
    }

    private static async Task MoveAlertAsync(string id, double price)
    {
        var book = DesktopSession.Alerts;
        if (book.All.FirstOrDefault(a => a.Id == id) is not { } alert) return;
        try
        {
            await book.SaveAsync(alert.Moved(price), id);
            DesktopSession.Tell($"Alert moved to {OrderDraft.Plain(price)}.");
        }
        catch (Exception e) { DesktopSession.Tell("The alert was not moved. " + Make.Problem(e)); }
    }

    private static TradeRow? Find(Trading on, long ticket) =>
        on.State.Positions.FirstOrDefault(p => p.Ticket == ticket) is { } p ? TradeRow.Of(p) : on.State.Orders.FirstOrDefault(o => o.Ticket == ticket) is { } o ? TradeRow.Of(o) : null;

    /// <summary>A trade's line at a new price: asked about, or sent at once when the member turned 1-click on.</summary>
    private void Propose(Trading on, TradeRow t, string part, double price)
    {
        Clear();
        var (sl, tp, entry) = (part == "sl" ? price : t.Sl, part == "tp" ? price : t.Tp, part == "entry" ? price : t.Entry);
        var digits = TradeActions.Digits(on.State, t.Symbol, t.Entry);
        if (t.EditProblem(sl, tp, entry, Quote) is { } wrong)
        {
            DesktopSession.Tell(wrong + " Nothing was changed.");
            Refresh();
            return;
        }
        var name = part switch { "sl" => "stop", "tp" => "target", _ => "price" };
        var was = part switch { "sl" => t.Sl, "tp" => t.Tp, _ => t.Entry };
        var money = part == "entry" ? null : OrderDraft.MoneyAtLevel(t.Buy, t.Entry, price, t.Volume, on.State.Specs.GetValueOrDefault(t.Symbol));
        var body = $"{TradeActions.Name(t)}, {(was > 0 ? $"from {PriceAxis.FormatPrice(was, digits)} " : "")}to {PriceAxis.FormatPrice(price, digits)}."
                   + (money is { } m ? $" At the {name}: {Money.Words(m, on.State.Currency)}." : "") + $" {TradeActions.On(on.Account)}.";
        var op = t.Edit(sl, tp, entry);
        var about = $"New {name} for {TradeActions.Name(t)}";
        if (OneClick) { _ = SendChangeAsync(on, t, op, about); return; }
        _moving = (t.Ticket, part, price);
        _change = (on, t, op, was > 0 ? $"Move the {name}?" : $"Set this {name}?", body, was > 0 ? $"Move the {name}" : $"Set the {name}");
        Refresh();
    }

    private async Task SendChangeAsync(Trading on, TradeRow t, JsonObject op, string about)
    {
        _busy = true;
        Refresh();
        try { await TradeActions.SendAsync(on, t, op, about); }
        finally { _busy = false; }
        _waiting.Refresh();
        Clear();
        Refresh();
    }

    private void OnLinePressed(string id)
    {
        if (!long.TryParse(id, out var ticket)) return;
        var same = _picked == ticket;
        Clear();
        _picked = same ? null : ticket;
        Refresh();
    }

    private static string Result(double? money, string currency) => money is { } m ? $" {Money.Words(m, currency)}" : "";

    private void ShowLines()
    {
        var lines = new List<ChartLine>();
        var on = Now;
        if (on is not null && Account.ShowsBroker)
        {
            var can = Blocked().Why is null && !_busy;
            double At(long ticket, string part, double price) => _moving is { } m && m.Ticket == ticket && m.Part == part ? m.Price : price;
            foreach (var t in on.State.Positions.Select(TradeRow.Of).Concat(on.State.Orders.Select(TradeRow.Of)).Where(t => EngineSnapshot.SameMarket(t.Symbol, _pane.Symbol)))
            {
                var id = t.Ticket.ToString();
                var spec = on.State.Specs.GetValueOrDefault(t.Symbol);
                var entry = At(t.Ticket, "entry", t.Entry);
                var firm = _picked == t.Ticket;
                var net = t.Pending ? "" : Result(on.State.Positions.First(p => p.Ticket == t.Ticket).Net, on.State.Currency);
                var words = $"{(t.Buy ? "▲" : "▼")} {char.ToUpperInvariant(t.Direction[0])}{t.Direction[1..].Replace('_', ' ')} {OrderDraft.Plain(t.Volume)}{net}";
                lines.Add(new ChartLine(id, "entry", entry, words, LineLook.Entry, can && t.Pending, t.Buy, firm, Press: true));
                foreach (var (part, name, look, level) in new[] { ("sl", "Stop", LineLook.Stop, At(t.Ticket, "sl", t.Sl)), ("tp", "Target", LineLook.Target, At(t.Ticket, "tp", t.Tp)) })
                    if (level > 0) lines.Add(new ChartLine(id, part, level, name + Result(OrderDraft.MoneyAtLevel(t.Buy, entry, level, t.Volume, spec), on.State.Currency), look, can, t.Buy, firm, Press: true));
            }
        }
        foreach (var a in DesktopSession.Alerts.All.Where(a => a.Live && a.Level is not null && EngineSnapshot.SameMarket(EngineSnapshot.Plain(a.Symbol), _pane.Symbol)))
            lines.Add(new ChartLine("alert:" + a.Id, "level", a.Level!.Value, a.Paused ? "Alert, paused" : "Alert", LineLook.Alert, Drag: true));
        if (_draft is { } d && Quote is { } q && Spec is { } s)
        {
            string M(double level) => Result(d.MoneyAt(level, q, s), on?.State.Currency ?? "");
            if (d.Tp > 0) lines.Add(new ChartLine("draft", "tp", d.Tp, "Target" + M(d.Tp), LineLook.Target, !_busy, d.Buy, true));
            if (d.Sl > 0) lines.Add(new ChartLine("draft", "sl", d.Sl, "Stop" + M(d.Sl), LineLook.Stop, !_busy, d.Buy, true));
            var at = d.EntryAt(q);
            if (at > 0) lines.Add(new ChartLine("draft", "entry", at, $"{d.Words} {OrderDraft.Plain(d.Lots)}", LineLook.Entry, !_busy && d.Kind != OrderDraft.Market, d.Buy, true));
        }
        _chart.SetLines(lines);
    }

    // ── The card ────────────────────────────────────────────────────────────

    /// <summary>Everything again from the account, the price and what is being drawn.</summary>
    public void Refresh()
    {
        // Tied to one account: when another comes into use, what was drawn for the first is put away.
        if (!_busy && ((_on is { } on && !Account.Still(on)) || (_change is { } c && !Account.Still(c.On))))
        {
            Clear();
            DesktopSession.Tell("The account in use changed, so the order was put away. Nothing was sent.");
        }
        if (_draft is not null && !_busy && BrokerSymbol != _draft.Symbol && BrokerSymbol is not null) Clear();
        if (_picked is { } gone && (Now is not { } here || Find(here, gone) is null)) _picked = null;
        _bar.Refresh();
        ShowLines();
        ShowCard();
    }

    private void ShowCard()
    {
        _waiting.Refresh();
        var kind = WaitingCard.Needed && !_busy ? "waiting" : _askingOneClick ? "one" : _draft is not null ? "draft" : _change is not null ? "change" : _picked is not null ? "picked" : "";
        // Over the half of the chart the order is not in.
        if (_draft is { } d && _chart.Fraction(d.Entry) is { } far) _host.VerticalAlignment = far > 0.55 ? VerticalAlignment.Top : VerticalAlignment.Bottom;
        else if (_change is null) _host.VerticalAlignment = VerticalAlignment.Bottom;
        if (kind == "draft") _card.Refresh();
        var shape = kind switch { "change" => $"change{_change!.Value.Body}{_busy}", "picked" => Picked(), _ => kind };
        if (shape == _shape) return;
        _shape = shape;
        _host.Child = kind switch
        {
            "waiting" => _waiting,
            "one" => OneClickCard(),
            "draft" => _card,
            "change" => ChangeCard(),
            "picked" => TradeCard(),
            _ => null,
        };
        _host.Visibility = kind.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private string Picked() => Now is { } on && Find(on, _picked!.Value) is { } t ? $"picked{t}{Blocked().Why}" : "picked";

    private static Border Box(params UIElement?[] children)
    {
        var card = Make.Card(children);
        card.Padding = new Thickness(14, 12, 14, 12);
        return card;
    }

    private Border OneClickCard()
    {
        var a = Account.Active!;
        return Box(Make.Heading("Turn on 1-click trading?"),
            Make.Text($"{TradeActions.On(a)}. Buy and Sell, orders you drop on the chart and lines you drag are sent at once, with no confirmation. A stop and target can still be added. "
                      + (StopRule is { } rule ? $"Your rule still counts: {rule.TrimEnd('.')}. So here it will ask you for the stop first." : "Your own rules still apply.")),
            Make.Wrapped(Make.Button("Keep asking me", () => Clear()), Make.Button("Turn on 1-click", () =>
            {
                DesktopSession.SetOneClick(a.Id, true);
                Clear();
                DesktopSession.Tell($"1-click trading is on for {a.Name}.");
            })));
    }

    private Border ChangeCard()
    {
        var c = _change!.Value;
        return Box(Make.Heading(c.Title), Make.Text(c.Body),
            Make.Wrapped(Make.Button("Leave it", () => Clear(), enabled: !_busy),
                Make.Button(_busy ? "Sending…" : c.Yes, () => _ = SendChangeAsync(c.On, c.Trade, c.Op, c.Title.TrimEnd('?') + ": " + TradeActions.Name(c.Trade)), primary: true, enabled: !_busy)));
    }

    private Border? TradeCard()
    {
        if (Now is not { } on || Find(on, _picked!.Value) is not { } t) return null;
        var (why, fix, run) = Blocked();
        var can = why is null;
        var root = _chart.XamlRoot;
        // Each reads the trade again as it is pressed: it may have changed since the card was drawn.
        Action Act(Func<XamlRoot, Trading, TradeRow, Task> act) => async () =>
        {
            if (Now is { } now && Find(now, t.Ticket) is { } fresh) await act(root, now, fresh);
            Refresh();
        };
        void Add(bool stop)
        {
            if (Now is not { } now || Find(now, t.Ticket) is not { } fresh || Quote is not { } q) return;
            var from = fresh.Pending ? fresh.Entry : fresh.Buy ? q.Bid : q.Ask;
            var way = (fresh.Buy ? 1 : -1) * (stop ? -1 : 1);
            Propose(now, fresh, stop ? "sl" : "tp", Math.Round(from + way * _chart.PriceSpan * (stop ? 0.1 : 0.2), TradeActions.Digits(now.State, fresh.Symbol, fresh.Entry)));
        }
        var digits = TradeActions.Digits(on.State, t.Symbol, t.Entry);
        return Box(
            Make.Row(Make.Heading(TradeActions.Name(t)), Make.Button("×", () => Clear(), "Close this card"), line: false),
            Make.Text($"{(t.Pending ? "At" : "Opened at")} {PriceAxis.FormatPrice(t.Entry, digits)}. {(t.Sl > 0 ? $"Stop {PriceAxis.FormatPrice(t.Sl, digits)}" : "No stop")}, {(t.Tp > 0 ? $"target {PriceAxis.FormatPrice(t.Tp, digits)}" : "no target")}. Ticket {t.Ticket}.", "KReason"),
            can ? null : Make.Line(8, Make.Text(why!, "KReason"), run is null ? null : Make.Button(fix, run)),
            Make.Wrapped(
                t.Sl > 0 ? null : Make.Button("+ Stop", () => Add(true), enabled: can), t.Tp > 0 ? null : Make.Button("+ Target", () => Add(false), enabled: can),
                Make.Button("Edit…", Act(TradeActions.EditAsync), enabled: can),
                t.Pending ? null : Make.Button("Breakeven…", Act(TradeActions.BreakevenAsync), enabled: can),
                t.Pending ? null : Make.Button("Close part…", Act(TradeActions.PartAsync), enabled: can),
                Make.Button(t.Pending ? "Cancel order…" : "Close…", Act(TradeActions.CloseAsync), enabled: can)));
    }
}

/// <summary>Sell, the size and Buy. Press a side for an order now, or drag it onto the chart for one at a price.</summary>
internal sealed partial class TradeBar : UserControl
{
    private readonly ChartOrders _orders;
    private readonly Button _sell;
    private readonly Button _buy;
    private readonly TextBlock _sellPrice = Small();
    private readonly TextBlock _buyPrice = Small();
    private readonly TextBlock _lots = new() { MinWidth = 44, TextAlignment = TextAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
    private readonly Button _less;
    private readonly Button _more;
    private readonly TextBlock _why = Make.Text("", "KReason");
    private readonly Button _fix;
    private Action? _run;

    private static TextBlock Small() => new() { FontSize = 12, HorizontalAlignment = HorizontalAlignment.Center };

    public TradeBar(ChartOrders orders)
    {
        _orders = orders;
        AutomationProperties.SetName(this, "Buy and sell");
        _sell = Side(false, _sellPrice);
        _buy = Side(true, _buyPrice);
        _less = Make.Button("−", () => Step(-1), "Smaller size");
        _more = Make.Button("+", () => Step(1), "Bigger size");
        _fix = Make.Button("", () => _run?.Invoke());
        AutomationProperties.SetLiveSetting(_lots, AutomationLiveSetting.Polite);
        _why.VerticalAlignment = VerticalAlignment.Center;
        _why.MaxWidth = 340;
        var lots = Make.Stack(0, _lots, new TextBlock { Text = "lots", FontSize = 11, HorizontalAlignment = HorizontalAlignment.Center, Style = Make.Style("KReason") });
        var row = Make.Wrapped(_sell, _less, lots, _more, _buy, Make.Line(8, _why, _fix));
        Content = new Border { Child = row, Padding = new Thickness(10, 6, 10, 6) };
    }

    private Button Side(bool buy, TextBlock price)
    {
        var b = new Button
        {
            Content = Make.Stack(0, new TextBlock { Text = buy ? "▲ Buy" : "▼ Sell", FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center }, price),
            MinWidth = 104, Padding = new Thickness(12, 4, 12, 5),
        };
        global::Windows.Foundation.Point? held = null;
        var dragged = false;
        b.AddHandler(PointerPressedEvent, new PointerEventHandler((_, e) =>
        {
            held = e.GetCurrentPoint(b).Position;
            dragged = false;
        }), handledEventsToo: true);
        b.AddHandler(PointerMovedEvent, new PointerEventHandler((_, e) =>
        {
            if (held is not { } from) return;
            var at = e.GetCurrentPoint(b).Position;
            if (!dragged && Math.Abs(at.X - from.X) + Math.Abs(at.Y - from.Y) < 12) return;
            dragged = true;
            _orders.DragTo(buy, _orders.Chart.PriceAt(e.GetCurrentPoint(_orders.Chart).Position));
        }), handledEventsToo: true);
        b.AddHandler(PointerReleasedEvent, new PointerEventHandler((_, e) =>
        {
            var was = held is not null && dragged;
            held = null;
            if (was) _orders.DropDragged(buy);
        }), handledEventsToo: true);
        b.PointerCanceled += (_, _) => { held = null; if (dragged) _orders.Clear(); };
        // The press that ends a drag is not a press.
        b.Click += (_, _) => { if (dragged) dragged = false; else _orders.Start(buy); };
        return b;
    }

    private void Step(int by)
    {
        if (_orders.Spec is { } t) _orders.Lots = OrderDraft.Stepped(_orders.Lots, by, t);
    }

    public void Refresh()
    {
        if (Parent is null) return;
        var (why, fix, run) = _orders.Blocked();
        var quote = _orders.Quote;
        var spec = _orders.Spec;
        why ??= quote is null || spec is null ? "Waiting for a live price." : null;
        var on = why is null && !_orders.Busy;
        // The size can still be put right with plus and minus.
        var size = spec is { } t && quote is not null ? OrderDraft.SizeProblem(_orders.Lots, t) : null;
        why ??= size;
        if (on && size is null && _orders.OneClick && DesktopSession.Account.Now is { } now && _orders.BrokerSymbol is { } market) TradeActions.SizeReady(now, market, _orders.Lots);
        _sell.IsEnabled = _buy.IsEnabled = on && size is null;
        var digits = spec?.Digits ?? 2;
        _sellPrice.Text = quote is { } q ? PriceAxis.FormatPrice(q.Bid, digits) : "—";
        _buyPrice.Text = quote is { } p ? PriceAxis.FormatPrice(p.Ask, digits) : "—";
        var lots = _orders.Lots;
        if (_lots.Text != OrderDraft.Plain(lots)) _lots.Text = OrderDraft.Plain(lots);
        _less.IsEnabled = on && (size is not null || lots > spec!.VolumeMin);
        _more.IsEnabled = on && (size is not null || lots < spec!.VolumeMax);
        var how = _orders.OneClick ? "It is sent at once." : "You confirm before it is sent.";
        foreach (var (b, side) in new[] { (_sell, "Sell"), (_buy, "Buy") })
        {
            var name = why is null ? $"{side} {OrderDraft.Plain(lots)} lots. {how}" : $"{side}. Unavailable: {why}";
            if (AutomationProperties.GetName(b) == name) continue;
            AutomationProperties.SetName(b, name);
            ToolTipService.SetToolTip(b, $"Press to {side.ToLowerInvariant()} now, or drag onto the chart to set a price. {how}");
        }
        _why.Text = why ?? "";
        _why.Visibility = why is null ? Visibility.Collapsed : Visibility.Visible;
        _run = run;
        _fix.Content = fix;
        _fix.Visibility = run is null ? Visibility.Collapsed : Visibility.Visible;
    }
}

/// <summary>Says exactly what will be sent and where, and waits for a yes.</summary>
internal sealed partial class OrderCard : UserControl
{
    private readonly ChartOrders _orders;
    private readonly TextBlock _title = Make.Heading("");
    private readonly FigureBox _lots = new("Lots", 0.01, 90);
    private readonly FigureBox _price = new("Price", 0.01);
    private readonly FigureBox _stop = new("Stop", 0.01);
    private readonly FigureBox _target = new("Target", 0.01);
    private readonly FrameworkElement _addStop;
    private readonly FrameworkElement _addTarget;
    private readonly StackPanel _stopRow;
    private readonly StackPanel _targetRow;
    private readonly TextBlock _words = Make.Text("");
    private readonly StopWarningLine _warning = new();
    private readonly TextBlock _problem = Make.Says();
    private readonly Button _cancel;
    private readonly Button _send;

    public OrderCard(ChartOrders orders)
    {
        _orders = orders;
        AutomationProperties.SetName(this, "Confirm order");
        void Edit(Func<OrderDraft, OrderDraft> change) { if (_orders.Draft is { } d) _orders.Change(change(d)); }
        _lots.Changed += v => Edit(d => d with { Lots = v });
        _price.Changed += v => Edit(d => double.IsFinite(v) && _orders.Quote is { } q && _orders.Spec is { } t ? d.MoveLine("entry", v, t.Digits, q) : d with { Entry = v });
        _stop.Changed += v => Edit(d => d with { Sl = v });
        _target.Changed += v => Edit(d => d with { Tp = v });
        _addStop = Make.Button("+ Stop", () => _orders.AddLine(true));
        _addTarget = Make.Button("+ Target", () => _orders.AddLine(false));
        _addStop.VerticalAlignment = _addTarget.VerticalAlignment = VerticalAlignment.Bottom;
        _stopRow = Row(_stop, "Remove stop", () => Edit(d => d with { Sl = 0 }));
        _targetRow = Row(_target, "Remove target", () => Edit(d => d with { Tp = 0 }));
        _cancel = Make.Button("Cancel", () => _orders.Clear());
        _send = Make.Button("", () => _ = _orders.SendAsync(), primary: true);
        var card = Make.Card(_title, Make.Wrapped(_lots, _price, _addStop, _stopRow, _addTarget, _targetRow), _words, _warning.Text, _problem, Make.Wrapped(_cancel, _send));
        card.Padding = new Thickness(14, 12, 14, 12);
        Content = card;
    }

    private static StackPanel Row(FigureBox box, string remove, Action click)
    {
        var x = Make.Button("×", click, remove);
        x.VerticalAlignment = VerticalAlignment.Bottom;
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        row.Children.Add(box);
        row.Children.Add(x);
        return row;
    }

    public void Refresh()
    {
        if (_orders.Draft is not { } d || _orders.On is not { } on) return;
        var quote = _orders.Quote;
        var spec = _orders.Spec;
        var digits = spec?.Digits ?? 2;
        var market = MarketNames.Friendly(EngineSnapshot.Plain(d.Symbol));
        var at = quote is { } q ? d.EntryAt(q) : d.Entry;
        _title.Text = $"{d.Words} {(d.Lots > 0 ? $"{OrderDraft.Plain(d.Lots)} lots, " : "")}{market}{(at > 0 ? $" at {(d.Kind == OrderDraft.Market ? "about " : "")}{PriceAxis.FormatPrice(at, digits)}" : "")}";
        _lots.Step = spec?.VolumeStep ?? 0.01;
        _price.Step = _stop.Step = _target.Step = Math.Pow(10, -digits);
        _lots.Set(d.Lots);
        _price.Set(d.Entry);
        _stop.Set(d.Sl);
        _target.Set(d.Tp);
        static Visibility If(bool yes) => yes ? Visibility.Visible : Visibility.Collapsed;
        _price.Visibility = If(d.Kind != OrderDraft.Market);
        _addStop.Visibility = If(d.Sl == 0);
        _stopRow.Visibility = If(d.Sl != 0);
        _addTarget.Visibility = If(d.Tp == 0);
        _targetRow.Visibility = If(d.Tp != 0);
        var risk = quote is { } now && spec is not null && d.Sl > 0 ? d.MoneyAt(d.Sl, now, spec) : null;
        _words.Text = (d.Sl == 0 ? "No stop set, so there is no set limit on the loss." : risk is { } r ? $"At the stop: {Money.Words(r, on.State.Currency)}." : "The money at risk can’t be worked out for this market.")
                      + $" {TradeActions.On(on.Account)}.";
        if (at > 0 && double.IsFinite(d.Sl)) _warning.Look(on, d.Symbol, d.Sl > 0 ? Math.Abs(at - d.Sl) : 0);
        var problem = _orders.Problem();
        var said = problem ?? _orders.Refused;
        if (_problem.Text != said) Make.Say(_problem, said);
        foreach (var box in new[] { _lots, _price, _stop, _target }) box.IsEnabled = !_orders.Busy;
        _cancel.IsEnabled = !_orders.Busy;
        _send.IsEnabled = !_orders.Busy && problem is null;
        _send.Content = _orders.Busy ? "Sending…" : $"{(d.Buy ? "▲" : "▼")} Place {d.Words[2..].ToLowerInvariant().Replace(" now", "")}";
    }
}
