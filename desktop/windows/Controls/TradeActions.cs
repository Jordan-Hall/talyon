using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>A price or a size being typed. Emptied, it is "not entered yet", never zero: zero would mean no stop.</summary>
internal sealed partial class FigureBox : TextBox
{
    private bool _setting;
    private double _value = double.NaN;

    public FigureBox(string header, double step, double width = 120)
    {
        Header = header;
        Step = step;
        MinWidth = width;
        InputScope = new InputScope { Names = { new InputScopeName(InputScopeNameValue.Number) } };
        TextChanged += (_, _) =>
        {
            if (_setting) return;
            _value = OrderDraft.Typed(Text) is { } v && v > 0 ? v : double.NaN;
            Changed?.Invoke(_value);
        };
        // The up and down arrows step it; Shift steps by ten.
        PreviewKeyDown += (_, e) =>
        {
            var by = e.Key == global::Windows.System.VirtualKey.Up ? 1 : e.Key == global::Windows.System.VirtualKey.Down ? -1 : 0;
            if (by == 0 || !double.IsFinite(_value)) return;
            e.Handled = true;
            var shift = Microsoft.UI.Input.InputKeyboardSource.GetKeyStateForCurrentThread(global::Windows.System.VirtualKey.Shift).HasFlag(global::Windows.UI.Core.CoreVirtualKeyStates.Down);
            var next = Math.Round(_value + by * Step * (shift ? 10 : 1), 10);
            if (next <= 0) return;
            Set(next);
            Changed?.Invoke(next);
        };
    }

    public double Step { get; set; }
    public event Action<double>? Changed;

    /// <summary>What was typed stays as typed until the number changes from elsewhere, such as a dragged line.</summary>
    public void Set(double value)
    {
        if (_value.Equals(value)) return;
        _value = value;
        _setting = true;
        Text = double.IsFinite(value) && value > 0 ? OrderDraft.Plain(value) : "";
        SelectionStart = Text.Length;
        _setting = false;
    }
}

/// <summary>Changes to an open trade or a waiting order, each looked at and confirmed before it is sent.</summary>
internal static class TradeActions
{
    private static AccountService Account => DesktopSession.Account;

    public static string Name(TradeRow t) =>
        $"{(t.Buy ? "▲" : "▼")} {char.ToUpperInvariant(t.Direction[0])}{t.Direction[1..].Replace('_', ' ')} {OrderDraft.Plain(t.Volume)} {MarketNames.Friendly(EngineSnapshot.Plain(t.Symbol))}";

    public static int Digits(EngineSnapshot s, string symbol, double price) => s.Specs.TryGetValue(symbol, out var spec) ? spec.Digits : PriceAxis.DigitsBySize(price);

    /// <summary>"Gold trades, Demo" or "10k personal, pretend money": where the change goes.</summary>
    public static string On(TradingAccount a) => $"{a.Name}, {(a.Paper ? "pretend money" : a.RealMoney ? "real money" : "practice money")}";

    private static string _sizeReady = "";
    /// <summary>Has the engine look a size up when it or the market changes, so 1-click is answered at once.</summary>
    public static async void SizeReady(Trading on, string symbol, double lots)
    {
        var ask = $"{on.Account.Id}|{symbol}|{lots}";
        if (ask == _sizeReady || !(lots > 0)) return;
        _sizeReady = ask;
        try { await DesktopSession.Account.AskAsync(on, HttpMethod.Get, SizeQuestion.Path(symbol, lots)); }
        catch (Exception) { _sizeReady = ""; }
    }

    /// <summary>True when an order this large may go: nothing to ask, or the trader said yes.</summary>
    /// <param name="atOnce">Sent by 1-click, with nobody having looked it over.</param>
    public static async Task<bool> SizeAgreedAsync(XamlRoot root, Trading on, string symbol, double lots, bool atOnce)
    {
        var asks = (DesktopSession.MainView ?? new ChartView()).Shows("warn_size");
        var question = atOnce && asks ? SizeQuestion.Unknown : null;
        try
        {
            var asked = DesktopSession.Account.AskAsync(on, HttpMethod.Get, SizeQuestion.Path(symbol, lots));
            if (await Task.WhenAny(asked, Task.Delay(3000)) == asked) { var a = await asked; question = SizeQuestion.Of(a.Status, a.Body, DesktopSession.MainView ?? new ChartView()); }
        }
        catch (Exception) { /* No answer: 1-click asks, and an order that was looked over goes. */ }
        return question is null || await Make.AskAsync(root, $"Send {OrderDraft.Plain(lots)} lots?", question, "Yes, send it", "Go back", danger: true);
    }

    /// <summary>Sends one change and says what became of it.</summary>
    public static async Task<OrderOutcome> SendAsync(Trading on, TradeRow t, JsonObject operation, string about)
    {
        var outcome = await Account.SendAsync(on, OrderDesk.Change(on.Account.Id, on.State, t, operation, about));
        DesktopSession.Tell(outcome.Words);
        return outcome;
    }

    public static async Task CloseAsync(XamlRoot root, Trading on, TradeRow t)
    {
        var digits = Digits(on.State, t.Symbol, t.Entry);
        if (t.Pending)
        {
            if (await Make.AskAsync(root, "Cancel this order?", $"{Name(t)} at {PriceAxis.FormatPrice(t.Entry, digits)}, on {On(on.Account)}.", "Cancel the order", "Keep it", danger: true))
                await SendAsync(on, t, TradeRow.Cancel, $"Cancel {Name(t)}");
            return;
        }
        var now = on.State.Positions.FirstOrDefault(p => p.Ticket == t.Ticket);
        var body = $"{Name(t)} from {PriceAxis.FormatPrice(t.Entry, digits)}, on {On(on.Account)}. It closes at the market price{(now is null ? "" : $", now about {Money.Words(now.Net, on.State.Currency)}")}.";
        if (await Make.AskAsync(root, "Close this trade?", body, $"Close {OrderDraft.Plain(t.Volume)} lots", "Keep it", danger: true))
            await SendAsync(on, t, TradeRow.Close, $"Close {Name(t)}");
    }

    public static async Task BreakevenAsync(XamlRoot root, Trading on, TradeRow t)
    {
        var price = PriceAxis.FormatPrice(t.Entry, Digits(on.State, t.Symbol, t.Entry));
        if (await Make.AskAsync(root, "Move the stop to breakeven?", $"{Name(t)}, on {On(on.Account)}. The stop moves to where it opened, {price}. Costs are not included.", "Move the stop"))
            await SendAsync(on, t, t.Breakeven, $"Breakeven for {Name(t)}");
    }

    public static async Task PartAsync(XamlRoot root, Trading on, TradeRow t)
    {
        var spec = on.State.Specs.GetValueOrDefault(t.Symbol);
        if (spec is null) { DesktopSession.Tell("Waiting for the account’s terms for this market."); return; }
        var lots = OrderDraft.Part(t.Volume, 50, spec);
        if (lots is null) { DesktopSession.Tell($"This trade is too small to split. The smallest size is {OrderDraft.Plain(spec.VolumeMin)} lots."); return; }
        var size = lots.Value;
        var box = new FigureBox("Lots to close", spec.VolumeStep);
        box.Set(size);
        var note = Make.Says();
        string? Problem() => !(size > 0) || Math.Abs(OrderDraft.BrokerLots(size, spec) - size) > 1e-8 ? $"Use steps of {OrderDraft.Plain(spec.VolumeStep)} lots, from {OrderDraft.Plain(spec.VolumeMin)}."
            : t.Volume - size < spec.VolumeMin - 1e-9 ? "That leaves less than the smallest size. Close the whole trade instead." : null;
        box.Changed += v => { size = v; Make.Say(note, Problem() ?? ""); };
        var quick = Make.Wrapped(new[] { 25.0, 50, 75 }.Select(p => (UIElement?)(OrderDraft.Part(t.Volume, p, spec) is { } part ? Make.Button($"{p}%", () => { size = part; box.Set(part); Make.Say(note, ""); }) : null)).ToArray());
        if (await Make.AskAsync(root, "Close part of this trade", Make.Stack(12, Make.Text($"{Name(t)}, on {On(on.Account)}."), box, quick, note), "Close this part", ready: () => { Make.Say(note, Problem() ?? ""); return Problem() is null; }))
            await SendAsync(on, t, TradeRow.PartOf(size), $"Close {OrderDraft.Plain(size)} lots of {Name(t)}");
    }

    /// <summary>The stop and target of a trade, and the price of a waiting order. Either level may be left out.</summary>
    public static async Task EditAsync(XamlRoot root, Trading on, TradeRow t)
    {
        var digits = Digits(on.State, t.Symbol, t.Entry);
        var step = Math.Pow(10, -digits);
        var spec = on.State.Specs.GetValueOrDefault(t.Symbol);
        var (sl, tp, entry) = (t.Sl, t.Tp, t.Entry);
        var note = Make.Says();
        var money = Make.Text("", "KReason");
        FigureBox Box(string name, double value, Action<double> set, bool blankIsNone)
        {
            var b = new FigureBox(name, step) { PlaceholderText = blankIsNone ? "None" : "" };
            b.Set(value > 0 ? value : double.NaN);
            b.Changed += v => { set(double.IsFinite(v) ? v : blankIsNone && b.Text.Trim().Length == 0 ? 0 : double.NaN); Show(); };
            return b;
        }
        string? Problem() => t.EditProblem(sl, tp, entry, on.State.Quotes.TryGetValue(t.Symbol, out var q) ? q : null)
            ?? (sl == t.Sl && tp == t.Tp && entry == t.Entry ? "Nothing has changed yet." : null);
        void Show()
        {
            string At(string what, double level) => OrderDraft.MoneyAtLevel(t.Buy, entry, level, t.Volume, spec) is { } m ? $"At the {what}: {Money.Words(m, on.State.Currency)}. " : "";
            money.Text = (sl > 0 ? At("stop", sl) : "No stop, so there is no set limit on the loss. ") + (tp > 0 ? At("target", tp) : "");
            Make.Say(note, sl == t.Sl && tp == t.Tp && entry == t.Entry ? "" : Problem() ?? "");
        }
        Show();
        var fields = Make.Wrapped(t.Pending ? Box("Price", entry, v => entry = v, false) : null, Box("Stop", sl, v => sl = v, true), Box("Target", tp, v => tp = v, true));
        if (await Make.AskAsync(root, t.Pending ? "Edit this order" : "Stop and target",
                Make.Stack(12, Make.Text($"{Name(t)}, on {On(on.Account)}. Leave a box empty for none."), fields, money, note), "Save", ready: () => { Make.Say(note, Problem() ?? ""); return Problem() is null; }))
            await SendAsync(on, t, t.Edit(sl, tp, entry), $"New levels for {Name(t)}");
    }

    // ── Arming ──────────────────────────────────────────────────────────────

    /// <summary>What arming means, then the engine is asked. It is off again whenever the account is opened.</summary>
    public static async Task ArmAsync(XamlRoot root)
    {
        if (Account.Now is not { } on) { DesktopSession.Tell("The account is not connected yet."); return; }
        if (on.Account.ViewOnly) { DesktopSession.Tell("This account is view only. It cannot trade."); return; }
        if (on.Account.Paper)
        {
            // Pretend money: nothing to read or tick. This only undoes a pause.
            try { await Account.ArmAsync(on); DesktopSession.Tell($"Trading is on for {on.Account.Name}."); }
            catch (Exception e) { DesktopSession.Tell("Trading is still paused. " + Make.Problem(e)); }
            return;
        }
        var name = $"{on.Account.Name} ({on.Account.MtLogin})";
        var other = "";
        {
            try
            {
                var lease = await Account.Hub.AskAsync(HttpMethod.Get, $"/v1/me/account-lease?login={on.Account.MtLogin}&server={Uri.EscapeDataString(on.Account.MtServer)}");
                if (lease?["device_name"] is JsonValue v && v.TryGetValue<string>(out var device) && device.Trim().Length > 0)
                    other = $"Armed now on {device.Trim()}. Disarm it there first, or arming here can be refused.";
            }
            catch (Exception e) when (e is HubError or InvalidOperationException)
            {
                other = "Could not check whether another device is armed. The engine checks again as it arms.";
            }
        }
        var read = new CheckBox { Content = "I have read this" };
        var real = new CheckBox { Content = "I understand this is real money", Visibility = on.Account.RealMoney ? Visibility.Visible : Visibility.Collapsed };
        var note = Make.Says();
        var body = Make.Stack(12,
            Make.Text($"Orders you place go to {name}. Signals set to Auto, strategies that are on, breakeven and trailing will place and change orders on it without asking."),
            Make.Notice("▲ Losses at the broker can be larger than you planned."),
            other.Length > 0 ? Make.Text(other, "KReason") : null, read, real, note);
        bool Ready()
        {
            var ok = read.IsChecked == true && (!on.Account.RealMoney || real.IsChecked == true);
            Make.Say(note, ok ? "" : "Tick to say you have read it first.");
            return ok;
        }
        if (!await Make.AskAsync(root, $"Arm {on.Account.Name}?", body, "Arm it", "Not now", Ready)) return;
        if (await Security.WindowsHelloGate.ConfirmAsync(DesktopSession.WindowHandle, $"Arm {on.Account.Name} in {DesktopSession.Brand.Name}") == false)
        {
            DesktopSession.Tell("Not armed. Windows Hello did not confirm it was you.");
            return;
        }
        try
        {
            await Account.ArmAsync(on);
            DesktopSession.Tell($"{on.Account.Name} is armed.");
        }
        catch (Exception e) { DesktopSession.Tell("Not armed. " + Make.Problem(e)); }
    }

    public static async Task DisarmAsync()
    {
        if (Account.Now is not { } on) return;
        try
        {
            await Account.DisarmHereAsync(on);
            DesktopSession.Tell($"{on.Account.Name} is disarmed. Stops at the broker still hold.");
        }
        catch (Exception e) { DesktopSession.Tell("▲ Not disarmed. " + Make.Problem(e)); }
    }
}

/// <summary>
/// A request was sent and nothing came back. The only safe thing is to look at
/// the account for that same one; it is offered to be sent again only once it
/// is nowhere to be found, and always as the same request.
/// </summary>
internal sealed partial class WaitingCard : UserControl
{
    private readonly TextBlock _words = Make.Text("");
    private readonly TextBlock _says = Make.Says();
    private readonly Button _again;
    private readonly Button _letGo;
    private string _for = "";

    public WaitingCard()
    {
        void Say(string s) => Make.Say(_says, s);
        var check = Make.Work("Check again", CheckAsync, Say, busy: "Checking…");
        _again = Make.Work("Send the same one again", async () =>
        {
            if (DesktopSession.Account.Now is not { } on || DesktopSession.Account.Orders.Waiting(on.Account.Id) is not { } held) { Say("The account is not connected."); return; }
            // The market has moved since the first try, so it asks like any other order.
            if (!await Make.AskAsync(XamlRoot, "Send the same one again?", $"{held.About.TrimEnd('.')}. It uses the price now, which may differ from your first try.", "Send it")) return;
            if (DesktopSession.Account.Orders.Waiting(on.Account.Id)?.Id != held.Id) { Say("That request is settled already."); return; }
            Told(await DesktopSession.Account.AgainAsync(on));
        }, Say, busy: "Sending…");
        _letGo = Make.Button("Let it go", () =>
        {
            if (DesktopSession.Account.Active is { } a) DesktopSession.Account.Orders.LetGo(a.Id);
            Refresh();
        });
        Content = Make.Notice(Make.Stack(10, Make.Heading("No answer yet"), _words, _says, Make.Wrapped(check, _again, _letGo)));
        Refresh();
    }

    /// <summary>Settled, or another account came into use: whoever shows this looks again.</summary>
    public event Action? Changed;

    public static bool Needed => DesktopSession.Account.Active is { } a && DesktopSession.Account.Orders.Waiting(a.Id) is not null;

    public void Refresh()
    {
        var held = DesktopSession.Account.Active is { } a ? DesktopSession.Account.Orders.Waiting(a.Id) : null;
        var key = held?.Id ?? "";
        if (key != _for)
        {
            _for = key;
            Make.Say(_says, "");
            _again.Visibility = _letGo.Visibility = Visibility.Collapsed;
            _words.Text = held is null ? "" : $"{held.About.TrimEnd('.')}. It may have gone through. Checking only reads your account, so nothing can be placed twice.";
            Changed?.Invoke();
        }
        Visibility = held is null ? Visibility.Collapsed : Visibility.Visible;
    }

    private async Task CheckAsync()
    {
        if (DesktopSession.Account.Now is not { } on) { Make.Say(_says, "The account cannot be read now. Check again once it is connected."); return; }
        var found = await DesktopSession.Account.CheckAsync(on);
        if (found.State == Lookup.Settled) { DesktopSession.Tell(found.Words); Refresh(); return; }
        Make.Say(_says, found.Words);
        _again.Visibility = _letGo.Visibility = found.State == Lookup.NotFound ? Visibility.Visible : Visibility.Collapsed;
    }

    private void Told(OrderOutcome o)
    {
        if (o.State != OrderState.Unknown) DesktopSession.Tell(o.Words);
        Make.Say(_says, o.Words);
        Refresh();
    }
}
