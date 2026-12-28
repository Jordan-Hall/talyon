using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>
/// What is on this chart and how it is laid out (web/src/chart/ChartControls.tsx):
/// the list of studies with hide, settings and remove, the one menu, the
/// drawing tools down the side, the Layout sheet, and where Buy and Sell sits.
/// </summary>
public sealed partial class ChartPane
{
    private ChartOrders _orders = null!;
    private bool _legendOpen;
    private string _laidOut = "";
    private Flyout? _sheet;

    private static readonly Dictionary<string, (string Words, string Hint)> ShowWords = new()
    {
        ["switches"] = ("Account beside the market", ""),
        ["tools"] = ("Drawing tools down the side", ""),
        ["trades"] = ("My trades and orders", ""),
        ["alerts"] = ("My alerts", ""),
        ["drawings"] = ("My drawings", ""),
        ["quotes"] = ("Bid and ask lines", ""),
        ["grid"] = ("Grid", ""),
        ["countdown"] = ("Time left on the candle", ""),
        ["crosshair"] = ("Crosshair", ""),
        ["range"] = ("Where price is likely to end up", "Shaded behind the candles for the next 1, 4 and 24 hours the market is open. It can go further on the way"),
        ["warn_stuck"] = ("Warn when a market has stopped moving", "On the order ticket. It never holds an order back"),
        ["warn_shuts"] = ("Warn when a market shuts soon", "Where it has opened again further away than your stop before"),
        ["warn_roll"] = ("Warn when currency spreads often jump", "Around 17:00 New York, on the order ticket"),
        ["warn_size"] = ("Ask again before an unusually large order", "10 times your usual size or more, or more than your account can carry"),
        ["warn_tiny"] = ("Warn when a stop is very close", ""),
        ["warn_range"] = ("Warn when a stop is closer than price usually ends after 1 hour", ""),
    };

    private static readonly (string Key, string Words)[] VolumeWords =
        { ("right", "At each price, on the right"), ("left", "At each price, on the left"), ("bottom", "Along the bottom"), ("off", "Off") };

    private static readonly (string Key, string Words)[] BarWords = { ("top", "At the top"), ("bottom", "At the bottom"), ("chart", "On the chart"), ("hidden", "Hidden") };

    private void StartLayout()
    {
        _orders = new ChartOrders(this, Chart, CardHost);
        Chart.BoxMoved += (key, box) => Change(key == "volume" ? View with { VolumeBox = box } : View.Place(key, box));
        Chart.RightTapped += (_, e) => OnChartMenu(e);
        PriceChanged += () => _orders.Refresh();
    }

    private void WatchOrders(bool on)
    {
        if (on)
        {
            DesktopSession.Account.Changed += OnOrdersChanged;
            DesktopSession.Alerts.Changed += OnOrdersChanged;
        }
        else
        {
            DesktopSession.Account.Changed -= OnOrdersChanged;
            DesktopSession.Alerts.Changed -= OnOrdersChanged;
        }
    }

    private bool _ordersQueued;

    private void OnOrdersChanged()
    {
        if (_ordersQueued) return;
        _ordersQueued = true;
        if (!DispatcherQueue.TryEnqueue(() => { _ordersQueued = false; if (_started) { _orders.Refresh(); ShowAccountLine(); } })) _ordersQueued = false;
    }

    /// <summary>The chart drawn another way, and kept.</summary>
    internal void Change(ChartView view)
    {
        View = view;
        Chart.SetView(View.Drawn());
        ShowLayout();
        // A picked study may have been put back, renamed or removed by this.
        ShowHint();
        DesktopSession.SaveSoon();
    }

    internal static string StudyName(ChartView view, string key) => key switch
    {
        "vwap" => "VWAP",
        "levels" => "Yesterday’s high and low",
        "volume" => "Volume, " + VolumeWords.First(v => v.Key == view.Volume).Words.ToLowerInvariant(),
        _ => StudySettings.NameOf(view.StudySet, key),
    };

    private bool OwnPane(string key) => key is "rsi" or "macd" || EngineStudies.Catalogue.Any(s => s.Key == key && s.OwnPane);

    /// <summary>Everything around the candles, redrawn only when what it is made of changed.</summary>
    private void ShowLayout()
    {
        var shape = $"{View}|{_legendOpen}|{Replaying}|{ActualTheme}|{_scriptsStamp}";
        if (shape == _laidOut) return;
        _laidOut = shape;

        // Buy and Sell, in the place chosen for it.
        Ui.Free(_orders.Bar);
        TopBarHost.Child = BottomBarHost.Child = FloatBarHost.Child = null;
        var place = View.TradeBar.Length > 0 ? View.TradeBar : "top";
        var host = place switch { "bottom" => BottomBarHost, "chart" => FloatBarHost, "hidden" => null, _ => TopBarHost };
        if (host is not null) host.Child = _orders.Bar;
        foreach (var h in new[] { TopBarHost, BottomBarHost, FloatBarHost }) h.Visibility = h.Child is null ? Visibility.Collapsed : Visibility.Visible;

        // The note at the top goes under Buy and Sell when they are there too.
        HintBar.Margin = new Thickness(0, host == FloatBarHost ? 84 : 12, 0, 0);

        ShowAccountLine();
        DrawRail.Visibility = View.Shows("tools") ? Visibility.Visible : Visibility.Collapsed;
        if (DrawRail.Child is null) DrawRail.Child = Rail();
        LegendHost.Child = Legend();
        _orders.Refresh();
    }

    // ── The one menu ────────────────────────────────────────────────────────

    /// <summary>Where a button's own list opens: at the button, or at the menu when the button has moved into it.</summary>
    private FrameworkElement At(FrameworkElement button) => button.Visibility == Visibility.Visible ? button : MoreButton;

    private void OnMoreClicked(object sender, RoutedEventArgs e)
    {
        var menu = Make.Stack(2);
        void Title(string words)
        {
            var t = GroupTitle(words);
            t.Margin = new Thickness(8, menu.Children.Count == 0 ? 0 : 10, 0, 2);
            menu.Children.Add(t);
        }
        Grid Pairs(IReadOnlyList<FrameworkElement> items)
        {
            var grid = new Grid { ColumnSpacing = 4, RowSpacing = 0, ColumnDefinitions = { new ColumnDefinition(), new ColumnDefinition() } };
            for (var i = 0; i < items.Count; i++)
            {
                if (i % 2 == 0) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                Grid.SetRow(items[i], i / 2);
                Grid.SetColumn(items[i], i % 2);
                grid.Children.Add(items[i]);
            }
            return grid;
        }
        Button Plain(object content, string name, Action act)
        {
            var b = Make.Button("", act, name);
            b.Content = content;
            b.Background = new Microsoft.UI.Xaml.Media.SolidColorBrush(Microsoft.UI.Colors.Transparent);
            b.BorderThickness = new Thickness(0);
            b.HorizontalAlignment = b.HorizontalContentAlignment = HorizontalAlignment.Stretch;
            b.Padding = new Thickness(8, 6, 8, 7);
            return b;
        }
        FrameworkElement Item(ChartMenuItem i) => Plain(i.Words, i.Words, () => { _sheet?.Hide(); Do(i.Key); });
        // The menu and its folded groups take turns in the same sheet. The way back returns to the row it came from.
        void Front(string? from = null)
        {
            menu.Children.Clear();
            foreach (var (title, items) in ChartMenu.Front(ChartMenu.Plan(ActualWidth).InMenu))
            {
                if (title == "Trade") Ticks();
                Title(title);
                menu.Children.Add(Pairs(items.Select(Item).ToList()));
            }
            menu.Children.Add(new Border { Height = 1, Margin = new Thickness(8, 8, 8, 4), Style = Make.Style("KRule") });
            foreach (var fold in ChartMenu.Folds(Replaying))
            {
                var row = Plain(Make.Row(Make.Stack(1, Make.Text(fold.Title, "KRowTitle"), Make.Text(fold.Line, "KReason")), Make.Text("›", "KReason"), line: false), $"{fold.Title}. {fold.Line}", () => Fold(fold));
                menu.Children.Add(row);
                if (fold.Title == from) row.Loaded += (_, _) => row.Focus(FocusState.Programmatic);
            }
        }
        void Fold(ChartMenuFold fold)
        {
            menu.Children.Clear();
            var back = Plain(Make.Text($"‹ {fold.Title}", "KRowTitle"), $"Back. {fold.Title}", () => Front(fold.Title));
            menu.Children.Add(back);
            foreach (var i in fold.Items) menu.Children.Add(Item(i));
            back.Loaded += (_, _) => back.Focus(FocusState.Programmatic);
        }
        void Ticks()
        {
            Title("Show on the chart");
            menu.Children.Add(Pairs(ChartMenu.Shows.Select(s =>
            {
                var tick = new CheckBox { Content = s.Words, IsChecked = Showing(s.Kind), Margin = new Thickness(8, 0, 0, 0), MinWidth = 0 };
                tick.Click += (_, _) => Show(s.Kind, tick.IsChecked == true);
                return (FrameworkElement)tick;
            }).ToList()));
        }
        Front();
        AutomationProperties.SetName(menu, "Everything else on this chart");
        ShowSheet(menu, MoreButton, 372, FlyoutPlacementMode.BottomEdgeAlignedRight);
    }

    private bool Showing(string kind) => kind == "volume" ? View.Volume != "off" && !View.IsHidden("volume") : View.Shows(kind);

    private void Show(string kind, bool on) =>
        Change(kind != "volume" ? View.Show(kind, on) : !on ? View.Hide("volume", true) : View.Volume == "off" ? View.Switch("volume", true) : View.Hide("volume", false));

    private void Do(string key)
    {
        switch (key)
        {
            case "studies": StudiesFlyout.ShowAt(MoreButton); break;
            case "draw": DrawFlyout.ShowAt(MoreButton); break;
            case "askai": ShowAi(AiDock.Visibility != Visibility.Visible); break;
            case "ticket": OpenTicket(); break;
            case "order": ShowOrderKinds(); break;
            case "trades": DesktopSession.Go("/trade"); break;
            case "settings": LookFlyout.ShowAt(MoreButton); break;
            case "layout": ShowLayoutSheet(MoreButton); break;
            case "views": ShowViews(); break;
            case "fit": Chart.FitPrices(); break;
            case "latest": Chart.GoToLatest(); break;
            case "replay": SwitchReplay(); break;
            case "window": NewWindowRequested?.Invoke(); break;
            default: DesktopSession.Go(key); break;
        }
    }

    /// <summary>A setting of the chart found by the search: its sheet opens with that setting in view.</summary>
    internal async void ShowSetting(string setting)
    {
        // The chart has only just come back on screen; the sheet needs somewhere to stand.
        await Task.Delay(120);
        if (IsLoaded && ActualWidth > 1) await Pages.Finder.ShowAsync(ShowLayoutSheet(MoreButton), setting);
    }

    internal void ShowAccounts(FrameworkElement at) => ShowSheet(new Pages.AccountSheet(() => _sheet?.Hide()), at, 400);

    private StackPanel Rail()
    {
        var rail = new StackPanel { Spacing = 4, Padding = new Thickness(4) };
        AutomationProperties.SetName(rail, "Drawing tools");
        void Add(string mark, string name, Action act)
        {
            var b = Make.Button(mark, act, name);
            b.Width = 38;
            b.Height = 36;
            b.Padding = new Thickness(0);
            ToolTipService.SetToolTip(b, name);
            ToolTipService.SetPlacement(b, PlacementMode.Right);
            rail.Children.Add(b);
        }
        void Tool(DrawingKind? kind)
        {
            // A drawing made while they are hidden would vanish as it is finished.
            if (kind is not null && !View.Shows("drawings")) Change(View.Show("drawings", true));
            Chart.Tool = kind;
            ShowHint();
        }
        Add("✥", "Move the chart", () => Tool(null));
        Add("╱", "Trend line", () => Tool(DrawingKind.Trend));
        Add("─", "Price level", () => Tool(DrawingKind.Horizontal));
        Add("▭", "Rectangle", () => Tool(DrawingKind.Rectangle));
        Add("≡", "Fibonacci", () => Tool(DrawingKind.Fibonacci));
        Add("T", "Words", () => Tool(DrawingKind.Text));
        Add("↶", "Undo", () => { if (Drawn.CanUndo) Edit(d => d.Undo()); });
        Add("↷", "Redo", () => { if (Drawn.CanRedo) Edit(d => d.Redo()); });
        return rail;
    }

    // ── The list of what is on the chart ────────────────────────────────────

    private StackPanel Legend()
    {
        var keys = View.OnChart();
        var count = keys.Count + ScriptIds().Count;
        var head = Make.Button($"{(count == 0 ? "Nothing added" : $"{count} on the chart")} {(_legendOpen ? "▴" : "▾")}", () => { _legendOpen = !_legendOpen; ShowLayout(); },
            $"{count} on the chart. {(_legendOpen ? "Close" : "Open")} the list");
        head.Padding = new Thickness(10, 3, 10, 4);
        head.FontSize = 12;
        var panel = Make.Stack(4, head);
        if (!_legendOpen) return panel;
        var list = new StackPanel { Spacing = 0 };
        static Button Small(string glyph, string label, Action act)
        {
            var b = Make.Button("", act, label);
            b.Content = new FontIcon { Glyph = glyph, FontSize = 12 };
            b.Padding = new Thickness(7, 5, 7, 5);
            b.Background = null;
            b.BorderThickness = new Thickness(0);
            ToolTipService.SetToolTip(b, label);
            return b;
        }
        foreach (var key in keys)
        {
            var name = StudyName(View, key);
            var hidden = View.IsHidden(key);
            var words = Make.Text(name + (hidden ? " (hidden)" : ""), hidden ? "KReason" : "KBody");
            words.MinWidth = 150;
            words.MaxWidth = 230;
            var boxed = View.StudyBoxes.ContainsKey(key);
            Button? set = null;
            if (key == "volume" || StudySettings.Fields(View.StudySet, key).Count > 0)
                set = Small("\uE713", $"{name} settings", () => ShowStudySettings(key, LegendHost));
            list.Children.Add(Make.Line(0, words,
                OwnPane(key) ? Small(boxed ? "\uE73F" : "\uE740", boxed ? $"Back to its own pane: {name}" : $"Place on the chart: {name}", () =>
                {
                    Change(View.Place(key, boxed ? null : ChartBox.First(View.StudyBoxes.Count)));
                    if (!boxed) Chart.PickBox(key);
                }) : null,
                Small(hidden ? "\uED1A" : "\uE7B3", $"{(hidden ? "Show" : "Hide")} {name}", () => Change(View.Hide(key, !hidden))),
                set,
                Small("\uE711", $"Remove {name}", () => Change(View.Switch(key, false).Place(key, null)))));
        }
        foreach (var row in ScriptRows(Small)) list.Children.Add(row);
        list.Children.Add(Make.Link("+ Add a study or script", () => StudiesFlyout.ShowAt(At(StudiesButton))));
        var card = Make.Card(new ScrollViewer { Content = list, MaxHeight = 320, HorizontalScrollMode = ScrollMode.Disabled });
        card.Padding = new Thickness(10, 6, 6, 6);
        panel.Children.Add(card);
        return panel;
    }

    private void ShowSheet(UIElement content, FrameworkElement at, double width = 344, FlyoutPlacementMode placement = FlyoutPlacementMode.BottomEdgeAlignedLeft)
    {
        _sheet?.Hide();
        // It opens under what was pressed, so it may only be as tall as the room left there.
        var below = at.XamlRoot is { } root ? root.Size.Height - at.TransformToVisual(null).TransformPoint(new global::Windows.Foundation.Point(0, at.ActualHeight)).Y - 60 : 560;
        _sheet = new Flyout { Content = new ScrollViewer { Content = content, MaxHeight = Math.Clamp(below, 280, 720), Width = width, HorizontalScrollMode = ScrollMode.Disabled, Padding = new Thickness(4, 4, 12, 4) }, Placement = placement };
        _sheet.ShowAt(at);
    }

    /// <summary>A study's own lengths and widths. Each is used once it is a whole value.</summary>
    private void ShowStudySettings(string key, FrameworkElement at)
    {
        if (key == "volume")
        {
            ShowSheet(Make.Stack(10, Make.Heading("Volume"),
                Make.Pick("Where it is drawn", VolumeWords, View.Volume, v => Change(View with { Volume = v })),
                Make.Text("Along the bottom, press its name to pick it up, then drag it or its edges to anywhere on the chart.", "KReason"),
                View.VolumeBox is null ? null : Make.Button("Back to its usual place", () => { Change(View with { VolumeBox = null }); _sheet?.Hide(); })), at);
            return;
        }
        var fields = Make.Stack(10, Make.Heading($"{StudyName(View, key)} settings"));
        var note = Make.Says();
        void Set(string name, JsonNode? value)
        {
            if (StudySettings.Set(View.StudySet, key, name, value) is not { } next) { Make.Say(note, "▲ That value cannot be used. The last one is kept."); return; }
            Make.Say(note, "");
            Change(View.WithSettings(next));
        }
        foreach (var f in StudySettings.Fields(View.StudySet, key))
        {
            if (f.Kind == "bool") { fields.Children.Add(Make.Switch(f.Label, "", (bool)f.Value!, on => Set(f.Name, on), line: false)); continue; }
            if (f.Options is { } options)
            {
                fields.Children.Add(Make.Pick(f.Label, options.Select(o => (o, char.ToUpperInvariant(o[0]) + o[1..])), (string)f.Value!, v => Set(f.Name, v)));
                continue;
            }
            var box = Make.Field(f.Label, OrderDraft.Plain(ChartBox.Num(f.Value) ?? 0));
            var last = box.Text;
            void Keep()
            {
                if (box.Text == last) return;
                if (OrderDraft.Typed(box.Text) is not { } v) { box.Text = last; return; }
                last = box.Text;
                Set(f.Name, v == Math.Floor(v) ? JsonValue.Create((long)v) : JsonValue.Create(v));
            }
            box.LostFocus += (_, _) => Keep();
            box.KeyDown += (_, e) => { if (e.Key == global::Windows.System.VirtualKey.Enter) Keep(); };
            fields.Children.Add(box);
        }
        fields.Children.Add(note);
        fields.Children.Add(Make.Text("Changes show on the chart when you leave the box.", "KReason"));
        fields.Children.Add(Make.Button("Back to its usual settings", () =>
        {
            var all = View.StudySet;
            all.Remove(key);
            Change(View.WithSettings(all));
            _sheet?.Hide();
        }));
        ShowSheet(fields, at);
    }

    /// <summary>The page is changing: nothing of the chart stays open over the next one.</summary>
    internal void CloseSheet()
    {
        foreach (var f in new FlyoutBase?[] { _sheet, _viewsFlyout, StudiesFlyout, DrawFlyout, LookFlyout }) f?.Hide();
    }

    private StackPanel ShowLayoutSheet(FrameworkElement at)
    {
        var why = _orders.CanSwitchOneClick ? "Buy and Sell are sent at once, with no confirmation. A stop and target can still be added" : _orders.Blocked().Why ?? "";
        var sheet = Make.Stack(4, Make.Heading("Where Buy and Sell sits"),
            Make.Pick("", BarWords, View.TradeBar.Length > 0 ? View.TradeBar : "top", v => Change(View with { TradeBar = v }), 300),
            // Turning it on is asked about on the chart itself, where the account is named.
            Make.Switch("1-click trading", why, _orders.OneClick, _ => { _sheet?.Hide(); _orders.ToggleOneClick(); }, enabled: _orders.CanSwitchOneClick, line: false),
            Make.Heading("Show on the chart"));
        AutomationProperties.SetName(sheet.Children[1], "Where Buy and Sell sits");
        foreach (var kind in ChartView.Kinds.Where(k => !ChartView.NeedsRange.Contains(k) || LocalEdgeAiService.RangeOn))
            sheet.Children.Add(Make.Switch(ShowWords[kind].Words, ShowWords[kind].Hint, View.Shows(kind), on => Change(View.Show(kind, on)), line: false));
        sheet.Children.Add(Make.Pick("Volume", VolumeWords, View.Volume, v => Change(View with { Volume = v }), 300));
        sheet.Children.Add(Make.Wrapped(Make.Button("Fit the price scale", Chart.FitPrices), Make.Button("Back to standard", () =>
        {
            Change(View with { Off = "", TradeBar = "", Boxes = "", VolumeBox = null });
            _sheet?.Hide();
        })));
        sheet.Children.Add(Make.Text("Drag the price scale or the time scale to stretch it. Double-click the price scale to fit it again.", "KReason"));
        ShowSheet(sheet, at, placement: at == MoreButton ? FlyoutPlacementMode.BottomEdgeAlignedRight : FlyoutPlacementMode.BottomEdgeAlignedLeft);
        return sheet;
    }

    // ── Orders and alerts at a price ────────────────────────────────────────

    internal void ShowOrderKinds()
    {
        var why = _orders.Blocked().Why ?? (_orders.Quote is null ? "Waiting for a live price." : null);
        var kinds = Make.Stack(8, Make.Heading("Limit or stop order"), Make.Text(why ?? "Pick one, then press its price on the chart. You can drag its lines before it is sent.", "KReason"));
        foreach (var (buy, kind, words, when) in new[]
                 {
                     (true, OrderDraft.Limit, "▲ Buy limit", "Buy lower than now"), (false, OrderDraft.Limit, "▼ Sell limit", "Sell higher than now"),
                     (true, OrderDraft.Stop, "▲ Buy stop", "Buy if it breaks up"), (false, OrderDraft.Stop, "▼ Sell stop", "Sell if it breaks down"),
                 })
        {
            var b = Make.Button("", () => { _sheet?.Hide(); PickOrderPrice(buy, kind, words); }, $"{words}. {when}", enabled: why is null);
            b.Content = Make.Stack(0, Make.Text(words, "KRowTitle"), Make.Text(when, "KReason"));
            b.HorizontalAlignment = HorizontalAlignment.Stretch;
            b.HorizontalContentAlignment = HorizontalAlignment.Left;
            kinds.Children.Add(b);
        }
        kinds.Children.Add(Make.Text("Quicker still: drag Buy or Sell onto the chart and let go at your price.", "KReason"));
        kinds.Children.Add(Make.Link("Full ticket, with stop limit and expiry", () => { _sheet?.Hide(); OpenTicket(); }));
        ShowSheet(kinds, At(OrderButton), placement: FlyoutPlacementMode.BottomEdgeAlignedRight);
    }

    private void OnOrderClicked(object sender, RoutedEventArgs e) => ShowOrderKinds();

    /// <summary>The ticket on this chart's own market: another window may be on a different one.</summary>
    private void OpenTicket()
    {
        Pages.TicketPage.Market = _orders.BrokerSymbol;
        DesktopSession.ShowMainWindow();
        DesktopSession.Go("/trade/new");
    }

    private void OnStopPicking(object sender, RoutedEventArgs e) { StopPickingPrice(); ShowHint(); }

    private void StopPickingPrice()
    {
        _picking = "";
        Chart.PickPrice = null;
    }

    private void PickOrderPrice(bool buy, string kind, string words)
    {
        Chart.Tool = null;
        // An order cannot be watched while orders are hidden.
        if (!View.Shows("trades")) Change(View.Show("trades", true));
        _orders.Clear();
        var plain = words[2..].ToLowerInvariant();
        _picking = $"Press the price for your {plain}.";
        Chart.PickPrice = price =>
        {
            if (_orders.Quote is { } q && OrderDraft.KindAt(buy, price, q) != kind)
            {
                // Still picking: the next press is another try.
                _picking = $"A {plain} goes {((kind == OrderDraft.Limit) == buy ? "below" : "above")} the price now. Press again.";
                ShowHint();
                return;
            }
            StopPickingPrice();
            ShowHint();
            // Its lines are dragged first, so it always waits for the button on its card.
            _orders.Start(buy, price, look: true);
        };
        ShowHint();
    }

    private string _picking = "";

    private void OnChartMenu(Microsoft.UI.Xaml.Input.RightTappedRoutedEventArgs e)
    {
        if (Chart.PriceAt(e.GetPosition(Chart)) is not { } price) return;
        var at = PriceAxis.FormatPrice(price, _digits);
        var menu = new MenuFlyout();
        void Add(string words, Action act, bool on = true)
        {
            var item = new MenuFlyoutItem { Text = words, IsEnabled = on };
            item.Click += (_, _) => act();
            menu.Items.Add(item);
        }
        if (_orders.Quote is { } q)
        {
            var can = _orders.Blocked().Why is null;
            Add($"▲ Buy {OrderDraft.KindAt(true, price, q)} at {at}", () => _orders.Start(true, price, look: true), can);
            Add($"▼ Sell {OrderDraft.KindAt(false, price, q)} at {at}", () => _orders.Start(false, price, look: true), can);
            menu.Items.Add(new MenuFlyoutSeparator());
        }
        Add($"Price alert at {at}", () => _ = AddAlertAsync(price), DesktopSession.Account.Auth.SignedIn);
        Add("Fit the price scale", Chart.FitPrices);
        Add("Jump to the latest candle", Chart.GoToLatest);
        menu.ShowAt(Chart, e.GetPosition(Chart));
        e.Handled = true;
    }

    private async Task AddAlertAsync(double price)
    {
        try
        {
            await DesktopSession.Alerts.SaveAsync(PriceAlert.At(Symbol, price));
            DesktopSession.Tell($"Alert set for {MarketNames.Friendly(Symbol)} at {PriceAxis.FormatPrice(price, _digits)}.");
        }
        catch (Exception e) { DesktopSession.Tell("The alert was not set. " + Make.Problem(e)); }
    }

    // ── The picked drawing's looks ──────────────────────────────────────────

    private static readonly (string Key, string Words)[] DrawColours =
        { ("#38BDF8", "Blue"), ("#F59E0B", "Orange"), ("#22C55E", "Green"), ("#EF4444", "Red"), ("#A78BFA", "Purple"), ("#94A3B8", "Grey") };

    private void ShowDrawingLooks()
    {
        if (Chart.Selected is not { } picked) { DrawingLooks.Child = null; return; }
        var colour = Make.Pick("", DrawColours, picked.Colour.ToUpperInvariant(), c => Chart.Restyle(colour: c), 100);
        colour.PlaceholderText = "Colour";
        AutomationProperties.SetName(colour, "Colour of this drawing");
        var width = Make.Pick("", new[] { ("1", "Thin"), ("2", "Medium"), ("4", "Thick") }, picked.Width.ToString(), w => Chart.Restyle(width: int.Parse(w)), 90);
        width.PlaceholderText = "Width";
        AutomationProperties.SetName(width, "Width of this drawing");
        DrawingLooks.Child = Make.Line(6, colour, picked.Kind == DrawingKind.Text ? null : width, Make.Button("Words…", () => _ = WriteAsync(null), picked.Words.Length > 0 ? "Change its words" : "Write words on it"), Make.Button("Delete", Chart.DeleteSelected, "Delete this drawing"));
    }
}
