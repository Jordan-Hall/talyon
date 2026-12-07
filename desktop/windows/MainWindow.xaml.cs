using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows;

/// <summary>
/// The main window: the five tabs and the menu named as on every platform, the
/// chart with the account and order ticket beside it, and Settings. Places that
/// are not built on desktop yet are present and say "Coming to desktop".
///
/// The user's own MT5 account can be connected (Account) and is shown
/// read-only: balance and equity, the broker's prices on the chart, open
/// trades on Trades. Nothing here can trade: the order ticket is disabled and
/// says why, and there is no arm switch.
/// </summary>
public sealed partial class MainWindow : Window
{
    /// <summary>A place that exists on Android and the web and is still to be built here.</summary>
    private sealed record ComingPlace(string Title, string Body);

    private static readonly Dictionary<string, ComingPlace> Coming = new()
    {
        ["home"] = new("Home", "Whether it is safe to trade, today's result, signals waiting and your open trades, on one screen."),
        ["signals"] = new("Signals", "Signals from your channels as they arrive, and what was done with each one."),
        ["history"] = new("History", "Closed trades with your journal notes and trade replay."),
        ["price-alerts"] = new("Price alerts", "An alert when a market reaches a price you set."),
        ["calendar"] = new("Calendar & news", "Economic releases and the news that moves your markets."),
        ["strategy-lab"] = new("Strategy lab", "Build a strategy, test it on recent candles and run it."),
        ["markets"] = new("Markets", "Every market your broker offers, with live prices. Until then, the Chart lists the markets on the live price feed."),
        ["training"] = new("Training", "The structured course, one step at a time."),
        ["paper"] = new("Paper practice", "Practise placing trades with pretend money on live prices."),
    };

    private readonly DesktopBrand _brand;
    private readonly AutoUpdaterService _updater;
    private readonly DispatcherTimer _marketTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    private readonly List<(string Symbol, TextBlock Price)> _marketRows = new();
    private AvailableDesktopUpdate? _pendingUpdate;
    private string? _notice;
    private bool _navigating;
    private bool _settingChoices;
    private bool _accountQueued;
    private string _tradesShape = "";
    private string _accountShape = "";
    private string _place = "chart";

    internal WindowFrame Frame { get; }

    public MainWindow()
    {
        InitializeComponent();
        _brand = DesktopSession.Brand;
        Title = $"{_brand.Name} Desktop";
        TitleText.Text = Title;
        VersionText.Text = $"{_brand.Name} Desktop {_brand.AppVersion}";
        AboutText.Text = $"{_brand.Name} Desktop, version {_brand.AppVersion}. A native Windows app: charts open in their own windows, and the app remembers where you put them.";

        Frame = new WindowFrame(this, Root, TitleBarArea);
        var saved = DesktopSession.State.Main;
        Frame.Place(saved.Bounds, saved.Maximised, WindowFrame.DefaultBounds(0.82, 0.86, 1680, 1050));
        Frame.PlacementChanged += DesktopSession.SaveSoon;

        var winFeed = string.IsNullOrWhiteSpace(_brand.UpdateFeedUrl) && !string.IsNullOrWhiteSpace(_brand.HubUrl)
            ? $"{_brand.HubUrl.TrimEnd('/')}/pkg/windows/latest.json"
            : _brand.UpdateFeedUrl;
        _updater = new AutoUpdaterService(winFeed, _brand.AppVersion, _brand.AppVersionCode, _brand.Id);
        _updater.StartBackgroundChecks(update => DispatcherQueue.TryEnqueue(() => ShowAvailableUpdate(update)));

        Chart.ViewChanged += DesktopSession.SaveSoon;
        Chart.PriceChanged += ShowTicketPrices;
        Chart.NewWindowRequested += OpenChartWindow;
        Chart.Start(saved.Symbol, saved.Timeframe, saved.View);

        DesktopSession.Feed.StateChanged += OnFeedStateChanged;
        DesktopSession.Account.Changed += OnAccountChanged;
        AccountPaneView.Notice += Notify;
        DesktopSession.AppearanceChanged += OnAppearanceChanged;
        Root.ActualThemeChanged += (_, _) =>
        {
            ShowPaletteSamples();
            _tradesShape = "";
            _accountShape = "";
            ShowAccount();
        };
        // Start with the chart in focus, not a keyboard focus ring on the first tab.
        Root.Loaded += (_, _) => Chart.Focus(FocusState.Pointer);
        _marketTimer.Tick += (_, _) => ShowMarketPrices();
        _marketTimer.Start();
        Closed += (_, _) =>
        {
            _marketTimer.Stop();
            DesktopSession.Feed.StateChanged -= OnFeedStateChanged;
            DesktopSession.Account.Changed -= OnAccountChanged;
            DesktopSession.AppearanceChanged -= OnAppearanceChanged;
            _updater.Dispose();
        };

        ShowChoices();
        ShowStatus();
        ShowAccount();
        Show("chart");
        _ = LoadMarketListAsync();
    }

    internal void ShowView(Core.ChartView view) => Chart.ShowView(view);

    internal bool Shows(Controls.ChartPane pane) => ReferenceEquals(Chart, pane);

    internal void ShowChart(ChartWindowState chart)
    {
        Show("chart");
        Chart.ShowChart(chart);
    }

    /// <summary>This window's chart and place, for the record of what was open.</summary>
    internal ChartWindowState Snapshot() => new(Chart.Symbol, Chart.Timeframe, Frame.RestoredBounds, Frame.IsMaximised) { View = Chart.View };

    // ── Navigation ──────────────────────────────────────────────────────────

    private void OnTabChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (_navigating || sender.SelectedItem?.Tag is not string place) return;
        // The tab bar opens the tab the keyboard focus lands on. When Windows moved the focus there by itself
        // (the control that had it went away), nobody chose that tab: stay where we are.
        if (sender.SelectedItem.FocusState == FocusState.Programmatic && place != _place)
        {
            Show(_place);
            return;
        }
        Show(place);
    }

    private void OnMenuItemClicked(object sender, RoutedEventArgs e)
    {
        if (sender is not FrameworkElement { Tag: string place }) return;
        if (place == "trade-management")
        {
            Show("account");
            AccountPaneView.OpenSettings();
        }
        else Show(place);
    }

    private void OnAccountClicked(object sender, RoutedEventArgs e) => Show("account");

    /// <summary>
    /// The account switcher: every saved account by nickname with its login and
    /// server, the one in use marked. Choosing another opens the switch
    /// confirmation, which names the account being left: a switch is never one click.
    /// </summary>
    private void OnAccountButtonClicked(object sender, RoutedEventArgs e)
    {
        var book = DesktopSession.Account.Connector.Book;
        if (book.Accounts.Count == 0)
        {
            Show("account");
            return;
        }
        var menu = new MenuFlyout { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedRight };
        menu.Items.Add(new MenuFlyoutItem { Text = "Switch account", IsEnabled = false });
        foreach (var account in book.Accounts)
        {
            var inUse = account.Id == book.ActiveId;
            var item = new RadioMenuFlyoutItem
            {
                Text = $"{account.Name}  ·  {Accounts.Detail(account)}{(inUse ? "  (in use)" : "")}",
                IsChecked = inUse,
                GroupName = "accounts",
            };
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(item,
                inUse ? $"{account.Name}, {Accounts.Detail(account)}, in use" : $"Switch to {account.Name}, {Accounts.Detail(account)}");
            var id = account.Id;
            item.Click += (_, _) =>
            {
                Show("account");
                // The account in use opens the account screen; another one asks before switching.
                if (!inUse) AccountPaneView.OpenSwitch(id);
            };
            menu.Items.Add(item);
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        var connect = new MenuFlyoutItem { Text = "Connect an MT5 account" };
        connect.Click += (_, _) =>
        {
            Show("account");
            AccountPaneView.OpenConnect();
        };
        menu.Items.Add(connect);
        var manage = new MenuFlyoutItem { Text = "Open the account screen" };
        manage.Click += (_, _) => Show("account");
        menu.Items.Add(manage);
        menu.ShowAt(AccountButton);
    }

    private void OnOpenChartClicked(object sender, RoutedEventArgs e) => Show("chart");

    private void OnExitClicked(object sender, RoutedEventArgs e) => DesktopSession.ExitAll();

    /// <summary>Shows a place: the chart, Trades, Account, Settings, or the "Coming to desktop" card for one not built yet.</summary>
    private void Show(string place)
    {
        _place = place;
        var isChart = place == "chart";
        var isSettings = place == "settings";
        var isAccount = place == "account";
        var isTrades = place == "trades";
        var built = isChart || isSettings || isAccount || isTrades;
        ChartView.Visibility = isChart ? Visibility.Visible : Visibility.Collapsed;
        SettingsView.Visibility = isSettings ? Visibility.Visible : Visibility.Collapsed;
        AccountPaneView.Visibility = isAccount ? Visibility.Visible : Visibility.Collapsed;
        TradesView.Visibility = isTrades ? Visibility.Visible : Visibility.Collapsed;
        ComingView.Visibility = built ? Visibility.Collapsed : Visibility.Visible;
        if (isTrades)
        {
            _tradesShape = "";
            ShowTrades();
        }
        if (!built && Coming.TryGetValue(place, out var coming))
        {
            ComingTitle.Text = coming.Title;
            ComingBody.Text = coming.Body;
            ComingNote.Text = "It works today in the Android app and on the web.";
        }

        // The tab bar shows where you are; a place from the menu is not a tab, so none is marked.
        _navigating = true;
        try
        {
            SelectorBarItem? tab = place switch
            {
                "home" => HomeTab,
                "signals" => SignalsTab,
                "chart" => ChartTab,
                "trades" => TradesTab,
                "history" => HistoryTab,
                _ => null,
            };
            if (!ReferenceEquals(Tabs.SelectedItem, tab)) Tabs.SelectedItem = tab;
        }
        finally
        {
            _navigating = false;
        }
    }

    private void OpenChartWindow()
    {
        if (!DesktopSession.CanOpenChartWindow)
        {
            Notify($"{DesktopState.MaxChartWindows} chart windows are open, which is the most the app keeps. Close one to open another.");
            return;
        }
        DesktopSession.OpenChartWindow(Chart.Symbol, Chart.Timeframe, beside: Frame.RestoredBounds, view: Chart.View);
    }

    // ── Status ──────────────────────────────────────────────────────────────

    private void OnFeedStateChanged() => DispatcherQueue.TryEnqueue(ShowStatus);

    /// <summary>One short line: are prices live, and is an account connected.</summary>
    private void ShowStatus()
    {
        var prices = DesktopSession.Feed.State switch
        {
            FeedState.Live => "● Live prices.",
            FeedState.Connecting => "○ Connecting to live prices…",
            _ => "▲ Live prices have stopped. Reconnecting…",
        };
        // Whose prices are on screen: the connected account's broker, or the public feed.
        var line = AccountView.StatusLine(DesktopSession.Account.Active, DesktopSession.Account.Status, prices);
        var text = _notice is null ? line : $"{line} {_notice}";
        if (StatusText.Text != text) StatusText.Text = text;
    }

    // ── The connected account, read-only ────────────────────────────────────

    private void OnAccountChanged()
    {
        if (_accountQueued) return;
        _accountQueued = true;
        if (!DispatcherQueue.TryEnqueue(() =>
            {
                _accountQueued = false;
                ShowAccount();
                ShowStatus();
            })) _accountQueued = false;
    }

    /// <summary>The account button, the account card beside the chart and the Trades list, from what the engine last reported.</summary>
    private void ShowAccount()
    {
        var service = DesktopSession.Account;
        var account = service.Active;
        var status = service.Status;
        var snapshot = service.Snapshot;
        var shows = service.ShowsBroker && snapshot is not null;
        var colours = ChartColours.For(Root.ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
        if (_place == "trades") ShowTrades();

        // Asked every second while an engine runs: only what changed is drawn again.
        var shape = string.Join("|", account?.Id, account?.Name, account?.ViewOnly, status?.Link, status?.Title, status?.Detail, shows,
            shows ? Money.Format(snapshot!.Balance, snapshot.Currency) + Money.Format(snapshot.Equity, snapshot.Currency) : "",
            service.Connector.Book.Accounts.Count, Root.ActualTheme, DesktopSession.Palette);
        if (shape == _accountShape) return;
        _accountShape = shape;

        if (account is null || status is null)
        {
            var saved = service.Connector.Book.Accounts.Count;
            AccountButtonMark.Text = "○";
            AccountButtonMark.Foreground = Ui.Brush(colours.TextMuted);
            AccountButtonText.Text = "No account";
            Describe(AccountButton, "Account: no account connected", "No MT5 account is connected. Trading is off.");
            SideAccountTitle.Text = "○ No account connected";
            SideAccountLine.Visibility = Visibility.Collapsed;
            SideAccountMoney.Visibility = Visibility.Collapsed;
            SideAccountBody.Text = "Trading is off. The chart shows live public prices, not your broker's.";
            SideAccountButton.Content = saved > 0 ? "Open your accounts" : "Connect an MT5 account";
            TicketReason.Text = "Placing trades is not in this version of the desktop app. Connect an MT5 account to see its balance, prices and open trades.";
        }
        else
        {
            // A shape as well as a colour: filled for connected, hollow for waiting, a triangle for a problem.
            var (mark, colour) = status.Link switch
            {
                Link.Connected => ("●", colours.Up),
                Link.Connecting => ("○", colours.TextMuted),
                _ => ("▲", colours.Down),
            };
            AccountButtonMark.Text = mark;
            AccountButtonMark.Foreground = Ui.Brush(colour);
            AccountButtonText.Text = account.Name;
            Describe(AccountButton, $"Account: {account.Name}, {status.Title}", $"{account.Name}: {status.Title}. Trading is off.");
            SideAccountTitle.Text = $"{mark} {account.Name}: {status.Title}";
            SideAccountLine.Text = AccountWords.ByLine(account);
            SideAccountLine.Visibility = Visibility.Visible;
            SideAccountMoney.Visibility = shows ? Visibility.Visible : Visibility.Collapsed;
            if (shows)
            {
                // The account's own currency, and only ever this account's figures.
                SideBalanceText.Text = Money.Format(snapshot!.Balance, snapshot.Currency);
                SideEquityText.Text = Money.Format(snapshot.Equity, snapshot.Currency);
            }
            SideAccountBody.Text = shows
                ? "Trading is off. The chart shows your broker's prices for this account."
                : $"{status.Detail} The chart shows live public prices, not your broker's.";
            SideAccountButton.Content = status.Link == Link.Down ? "Log in again" : "Open the account";
            TicketReason.Text = account.ViewOnly
                ? "This account is view only: the app never places, changes or closes a trade on it."
                : "Placing trades is not in this version of the desktop app: it shows the account and cannot change it.";
        }
    }

    private static void Describe(Button button, string name, string tip)
    {
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(button, name);
        ToolTipService.SetToolTip(button, tip);
    }

    /// <summary>Open positions and pending orders for the connected account. To read: nothing here changes a trade.</summary>
    private void ShowTrades()
    {
        var service = DesktopSession.Account;
        var account = service.Active;
        var snapshot = service.Snapshot;
        var shows = service.ShowsBroker && snapshot is not null && account is not null;
        var shape = !shows
            ? $"none|{account?.Id}|{service.Status?.Title}"
            : $"{account!.Id}|{snapshot!.Currency}|" +
              string.Join(";", snapshot.Positions.Select(p => $"{p.Ticket}:{p.Volume}:{p.Sl}:{p.Tp}:{p.Net:F2}")) + "|" +
              string.Join(";", snapshot.Orders.Select(o => $"{o.Ticket}:{o.Volume}:{o.Price}:{o.Sl}:{o.Tp}"));
        if (shape == _tradesShape) return;
        _tradesShape = shape;
        TradesList.Children.Clear();

        if (!shows)
        {
            TradesIntro.Text = "Your open positions and pending orders, as your broker holds them.";
            var panel = new StackPanel { Spacing = 8 };
            if (account is null)
            {
                panel.Children.Add(Controls.AccountPane.Text("○ No account connected", "KRowTitle"));
                panel.Children.Add(Controls.AccountPane.Text("Connect an MT5 account to see its open trades here.", "KBody"));
            }
            else
            {
                var status = service.Status;
                panel.Children.Add(Controls.AccountPane.Text($"{account.Name}: {status?.Title}", "KRowTitle"));
                panel.Children.Add(Controls.AccountPane.Text($"{status?.Detail} Open trades show here once the account is connected.", "KBody"));
            }
            var open = new Button { Content = account is null ? "Connect an MT5 account" : "Open the account", Margin = new Thickness(0, 4, 0, 0) };
            open.Click += (_, _) => Show("account");
            panel.Children.Add(open);
            TradesList.Children.Add(Controls.AccountPane.Card(panel));
            return;
        }

        var colours = ChartColours.For(Root.ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
        TradesIntro.Text = $"{account!.Name}, {AccountWords.Where(account)}, as your broker holds it. To read only: this version cannot change or close a trade.";

        var positions = new StackPanel { Spacing = 0 };
        positions.Children.Add(Controls.AccountPane.Text($"Open positions ({snapshot!.Positions.Count})", "KSectionTitle"));
        if (snapshot.Positions.Count == 0) positions.Children.Add(Controls.AccountPane.Text("No open positions.", "KBody"));
        foreach (var p in snapshot.Positions)
        {
            var digits = snapshot.DigitsFor(EngineSnapshot.Plain(p.Symbol)) ?? PriceAxis.DigitsBySize(p.PriceOpen);
            var result = Controls.AccountPane.Text(AccountView.PositionResult(p, snapshot.Currency), "KRowTitle");
            // Never colour alone: the result carries its arrow and sign.
            result.Foreground = Ui.Brush(p.Net > 0 ? colours.Up : p.Net < 0 ? colours.Down : colours.TextMuted);
            positions.Children.Add(TradeRow(AccountView.PositionTitle(p, digits), $"{AccountView.PositionDetail(p, digits)} · {p.Symbol} · ticket {p.Ticket}", result));
        }
        TradesList.Children.Add(Controls.AccountPane.Card(positions));

        var orders = new StackPanel { Spacing = 0 };
        orders.Children.Add(Controls.AccountPane.Text($"Pending orders ({snapshot.Orders.Count})", "KSectionTitle"));
        if (snapshot.Orders.Count == 0) orders.Children.Add(Controls.AccountPane.Text("No pending orders.", "KBody"));
        foreach (var o in snapshot.Orders)
        {
            var digits = snapshot.DigitsFor(EngineSnapshot.Plain(o.Symbol)) ?? PriceAxis.DigitsBySize(o.Price);
            orders.Children.Add(TradeRow(AccountView.OrderTitle(o, digits), $"{AccountView.OrderDetail(o, digits)} · {o.Symbol} · ticket {o.Ticket}", null));
        }
        TradesList.Children.Add(Controls.AccountPane.Card(orders));
    }

    private static Border TradeRow(string title, string detail, TextBlock? result)
    {
        var row = new Grid { ColumnSpacing = 12 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var words = new StackPanel { Spacing = 2 };
        words.Children.Add(Controls.AccountPane.Text(title, "KRowTitle"));
        words.Children.Add(Controls.AccountPane.Text(detail, "KReason"));
        row.Children.Add(words);
        if (result is not null)
        {
            result.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(result, 1);
            row.Children.Add(result);
        }
        return new Border { Style = (Style)Application.Current.Resources["KDividerRow"], Child = row };
    }

    /// <summary>Adds a short note to the status line (the result of something the user asked for).</summary>
    private void Notify(string? notice)
    {
        _notice = notice;
        ShowStatus();
        if (notice is null) return;
        // A note is about something that just happened: it goes after a while, so it never contradicts the status beside it.
        var timer = DispatcherQueue.CreateTimer();
        timer.Interval = TimeSpan.FromSeconds(12);
        timer.IsRepeating = false;
        timer.Tick += (_, _) =>
        {
            if (!ReferenceEquals(_notice, notice)) return;
            _notice = null;
            ShowStatus();
        };
        timer.Start();
    }

    // ── Side panel: order ticket prices and the market list ─────────────────

    private void ShowTicketPrices()
    {
        if (Chart.LatestQuote is { } q)
        {
            SellPriceText.Text = PriceAxis.FormatPrice(q.Bid, Chart.Digits);
            BuyPriceText.Text = PriceAxis.FormatPrice(q.Ask, Chart.Digits);
        }
        else
        {
            SellPriceText.Text = "—";
            BuyPriceText.Text = "—";
        }
    }

    private async Task LoadMarketListAsync()
    {
        List<string> symbols;
        try
        {
            symbols = await DesktopSession.Feed.GetSymbolsAsync();
        }
        catch (Exception)
        {
            MarketListNote.Text = "Could not reach the live price feed. Check your internet connection.";
            await Task.Delay(TimeSpan.FromSeconds(20));
            _ = LoadMarketListAsync();
            return;
        }

        MarketList.Children.Clear();
        _marketRows.Clear();
        foreach (var symbol in symbols)
        {
            var name = new TextBlock { Text = MarketNames.Friendly(symbol), FontSize = 13 };
            var code = new TextBlock { Text = symbol, FontSize = 11, Opacity = 0.62 };
            var price = new TextBlock { Text = "—", FontSize = 13, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Right };
            var names = new StackPanel { Spacing = 0 };
            names.Children.Add(name);
            if (code.Text != name.Text) names.Children.Add(code);
            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(names);
            Grid.SetColumn(price, 1);
            row.Children.Add(price);
            var button = new Button
            {
                Content = row,
                Tag = symbol,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Padding = new Thickness(8, 5, 8, 6),
                Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
                BorderThickness = new Thickness(0),
            };
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(button, $"Show {MarketNames.Friendly(symbol)} on the chart");
            button.Click += (s, _) =>
            {
                if (s is FrameworkElement { Tag: string chosen }) Chart.ShowSymbol(chosen);
            };
            MarketList.Children.Add(button);
            _marketRows.Add((symbol, price));
        }
        MarketListNote.Text = "Live public prices. Choose a market to chart it.";
        ShowMarketPrices();
    }

    private void ShowMarketPrices()
    {
        foreach (var (symbol, price) in _marketRows)
        {
            if (DesktopSession.Feed.LatestQuote(symbol) is not { } q)
            {
                if (price.Text != "—") price.Text = "—";
                continue;
            }
            var text = PriceAxis.FormatPrice(q.Mid, PriceAxis.DigitsBySize(q.Mid));
            ToolTipService.SetToolTip(price, q.Note.Length > 0 ? q.Note : null);
            if (price.Text != text) price.Text = text;
        }
    }

    // ── Settings ────────────────────────────────────────────────────────────

    private void OnAppearanceChanged()
    {
        Frame.ApplyTheme();
        ShowChoices();
    }

    private void ShowChoices()
    {
        _settingChoices = true;
        try
        {
            PaletteChoice.SelectedIndex = DesktopSession.Palette == ChartPalette.ColourBlind ? 1 : 0;
            ThemeChoiceBox.SelectedIndex = DesktopSession.State.Theme switch { ThemeChoice.Dark => 1, ThemeChoice.Light => 2, _ => 0 };
        }
        finally
        {
            _settingChoices = false;
        }
        ShowPaletteSamples();
    }

    private void ShowPaletteSamples()
    {
        var colours = ChartColours.For(Root.ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
        PaletteUpSample.Foreground = Ui.Brush(colours.Up);
        PaletteDownSample.Foreground = Ui.Brush(colours.Down);
    }

    private void OnPaletteChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_settingChoices || PaletteChoice.SelectedIndex < 0) return;
        DesktopSession.SetPalette(PaletteChoice.SelectedIndex == 1 ? ChartPalette.ColourBlind : ChartPalette.Standard);
    }

    private void OnThemeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_settingChoices || ThemeChoiceBox.SelectedIndex < 0) return;
        DesktopSession.SetTheme(ThemeChoiceBox.SelectedIndex switch { 1 => ThemeChoice.Dark, 2 => ThemeChoice.Light, _ => ThemeChoice.System });
    }

    // ── Updates ─────────────────────────────────────────────────────────────

    private void ShowAvailableUpdate(AvailableDesktopUpdate update)
    {
        _pendingUpdate = update;
        var prefix = update.Mandatory ? "This update is needed to carry on" : "An update is ready";
        var summary = string.IsNullOrWhiteSpace(update.ReleaseNotes) ? "" : $" {update.ReleaseNotes}";
        UpdateBannerText.Text = $"{prefix}: {_brand.Name} Desktop {update.Version}.{summary}";
        UpdateLaterButton.Visibility = update.Mandatory ? Visibility.Collapsed : Visibility.Visible;
        UpdateBanner.Visibility = Visibility.Visible;
    }

    private async void OnCheckUpdatesClicked(object sender, RoutedEventArgs e)
    {
        Say("Checking for updates…");
        AvailableDesktopUpdate? found;
        try
        {
            found = await Task.Run(() => _updater.CheckNow());
        }
        catch (Exception)
        {
            Say("Could not check for updates. Check your internet connection, then try again.");
            return;
        }
        if (found is not null)
        {
            ShowAvailableUpdate(found);
            Say($"Version {found.Version} is ready to install.");
        }
        else
        {
            Say($"{_brand.Name} Desktop {_brand.AppVersion} is up to date.");
        }

        void Say(string text)
        {
            UpdateResultText.Text = text;
            Notify(text);
        }
    }

    private async void OnApplyUpdateClicked(object sender, RoutedEventArgs e)
    {
        if (_pendingUpdate is null) return;
        UpdateApplyButton.IsEnabled = false;
        UpdateBannerText.Text = $"Downloading version {_pendingUpdate.Version}…";
        var (ok, _) = await _updater.DownloadAndApplyAsync(_pendingUpdate);
        if (ok)
        {
            DesktopSession.ExitAll();
        }
        else
        {
            UpdateBannerText.Text = $"Could not install version {_pendingUpdate.Version}. Check your internet connection, then try again.";
            UpdateApplyButton.IsEnabled = true;
        }
    }

    private void OnDismissUpdateClicked(object sender, RoutedEventArgs e)
    {
        if (_pendingUpdate?.Mandatory == true) return;
        UpdateBanner.Visibility = Visibility.Collapsed;
    }
}
