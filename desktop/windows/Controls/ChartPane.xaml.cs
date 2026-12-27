using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>
/// One chart with its toolbar: the market, the timeframe, the live price and
/// the candles. Every window has one. While the user's MT5 account is
/// connected it shows the broker's own candles, prices and digits for that
/// account; otherwise the shared public price feed.
/// </summary>
public sealed partial class ChartPane : UserControl
{
    private const int BarCount = 500;
    private static readonly TimeSpan RefreshEvery = TimeSpan.FromMinutes(5);
    private static readonly TimeSpan RetryAfter = TimeSpan.FromSeconds(15);

    private readonly DispatcherTimer _clock = new() { Interval = TimeSpan.FromSeconds(1) };
    private List<string> _symbols = new();
    private List<Bar> _bars = new();
    private int _digits = 2;
    private DayLevels? _levels;
    private Quote? _quote;
    private int _loadVersion;
    private bool _settingPickers;
    private bool _started;
    private bool _tickQueued;
    private bool _fromBroker;
    private bool _sourceQueued;
    private IDisposable? _watch;
    private DateTime _nextRefresh = DateTime.MaxValue;
    private DateTime _nextRetry = DateTime.MaxValue;

    public ChartPane()
    {
        InitializeComponent();
        StudyEngine.Load();
        foreach (var tf in Timeframes.All)
        {
            var item = new RadioMenuFlyoutItem { Text = $"{tf}, {Timeframes.Spoken(tf)}", Tag = tf, GroupName = "timeframe" };
            item.Click += (_, _) => PickTimeframe(tf);
            TimeframeFlyout.Items.Add(item);
        }
        Chart.FollowLatestChanged += () => LatestButton.Visibility = Chart.FollowLatest ? Visibility.Collapsed : Visibility.Visible;
        _clock.Tick += (_, _) => OnClock();
        ActualThemeChanged += (_, _) => ShowPrice();
        Chart.DrawingChanged += OnDrawingChanged;
        Chart.WordsWanted += at => _ = WriteAsync(at);
        _replayTimer.Tick += (_, _) => StepReplay(1);
        Unloaded += (_, _) => Stop();
        StartLayout();
        ActualThemeChanged += (_, _) => ShowLayout();
    }

    public string Symbol { get; private set; } = DesktopState.DefaultSymbol;
    public string Timeframe { get; private set; } = Timeframes.Default;

    /// <summary>Live candles currently loaded on this chart, for zero-fetch on-device AI.</summary>
    public IReadOnlyList<Bar> LoadedBars => _bars;

    /// <summary>The live price of this chart's market, when one has arrived.</summary>
    public Quote? LatestQuote => _quote;
    public int Digits => _digits;
    public bool Replaying => _replay is not null;

    /// <summary>The market or the timeframe changed.</summary>
    public event Action? ViewChanged;

    /// <summary>A new live price for this chart's market.</summary>
    public event Action? PriceChanged;

    /// <summary>Shows a market and timeframe and starts following live prices.</summary>
    public void Start(string symbol, string timeframe, ChartView? view = null)
    {
        if (view is not null) View = view;
        Symbol = symbol.Trim().ToUpperInvariant();
        Timeframe = Timeframes.IsKnown(timeframe) ? timeframe.Trim().ToUpperInvariant() : Timeframes.Default;
        if (!_started)
        {
            _started = true;
            DesktopSession.Feed.Tick += OnFeedTick;
            DesktopSession.Account.Tick += OnBrokerTick;
            DesktopSession.Account.SourceChanged += OnSourceChanged;
            _watch = DesktopSession.Account.Watch(() => Symbol);
            WatchOrders(true);
            StartScripts();
            DesktopSession.AppearanceChanged += ShowPrice;
            DesktopSession.DrawingsChanged += OnDrawingsEdited;
            _clock.Start();
            _ = LoadSymbolsAsync();
        }
        SetPickers();
        _ = LoadAsync(freshView: true);
    }

    /// <summary>Switches this chart to another market.</summary>
    public void ShowSymbol(string symbol)
    {
        symbol = symbol.Trim().ToUpperInvariant();
        if (symbol == Symbol || symbol.Length == 0) return;
        Symbol = symbol;
        _orders.Clear();
        SetPickers();
        ViewChanged?.Invoke();
        _ = LoadAsync(freshView: true);
    }

    /// <summary>A saved view: its market, timeframe, style and indicators together.</summary>
    public void ShowChart(ChartWindowState chart)
    {
        var moved = chart.Symbol != Symbol || chart.Timeframe != Timeframe;
        Symbol = chart.Symbol;
        Timeframe = chart.Timeframe;
        ShowView(chart.View);
        if (!moved) return;
        ViewChanged?.Invoke();
        _ = LoadAsync(freshView: true);
    }

    /// <summary>The AI on the member's own computer, beside the chart.</summary>
    private void ShowAi(bool open)
    {
        AiDock.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
        AiDock.Child = !open ? null : new ComputerDock(
            () => _symbols,
            (symbol, v) => PriceAxis.FormatPrice(v, symbol == Symbol ? _digits : PriceAxis.FeedDigits(new[] { v })),
            () => Suggestions.Context(Symbol, Timeframe, _replay is not null, _replay is { } at ? _bars.Take(at).ToList() : _bars, View),
            AcceptAsync,
            () => ShowAi(false));
    }

    private async Task AcceptAsync(Suggestion suggestion)
    {
        switch (suggestion)
        {
            case Suggestion.Study s:
                ShowView(Suggestions.Studies.First(x => x.Key == s.Key).Add(View));
                ViewChanged?.Invoke();
                break;
            case Suggestion.Chart c:
                ShowChart(new ChartWindowState(c.Symbol, c.Timeframe, null, false) { View = View });
                SetPickers();
                break;
            case Suggestion.Draw d:
                Draw(d.Symbol, new[] { d.Drawing });
                break;
            case Suggestion.Order o:
                Draw(o.Symbol, Suggestions.Levels(o, NowMs() / 1000));
                break;
            case Suggestion.Alert a:
                await DesktopSession.Account.Hub.AddAlertAsync(a.Symbol, a.Price);
                break;
        }
    }

    private static void Draw(string symbol, IEnumerable<Drawing> drawings)
    {
        foreach (var d in drawings)
            if (!DesktopSession.DrawingsFor(symbol).Add(d)) throw new HubError(400, $"{symbol} has {DrawingSet.MaxDrawings} drawings, the most there can be. Delete some first.");
        DesktopSession.OnDrawingsChanged(symbol);
    }

    private ViewsMenu? _views;

    private Flyout? _viewsFlyout;

    private void ShowViews()
    {
        _viewsFlyout ??= new Flyout { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedRight };
        _viewsFlyout.Content = _views ??= new ViewsMenu(this, _viewsFlyout.Hide);
        _views.Refresh();
        _viewsFlyout.ShowAt(MoreButton);
    }

    private void Stop()
    {
        if (!_started) return;
        _started = false;
        _clock.Stop();
        DesktopSession.Feed.Tick -= OnFeedTick;
        DesktopSession.Account.Tick -= OnBrokerTick;
        DesktopSession.Account.SourceChanged -= OnSourceChanged;
        _watch?.Dispose();
        WatchOrders(false);
        StopScripts();
        _watch = null;
        DesktopSession.AppearanceChanged -= ShowPrice;
        DesktopSession.DrawingsChanged -= OnDrawingsEdited;
        _replayTimer.Stop();
        _loadVersion++;
    }

    /// <summary>The market list comes from the feed; the brand's own list stands in while the feed cannot be reached.</summary>
    private async Task LoadSymbolsAsync()
    {
        _symbols = DesktopSession.Brand.Symbols.Select(s => s.ToUpperInvariant()).Distinct().ToList();
        SetPickers();
        try
        {
            var fromFeed = await DesktopSession.Feed.GetSymbolsAsync();
            if (fromFeed.Count > 0) _symbols = fromFeed;
        }
        catch (Exception)
        {
            // Offline: keep the brand's list; candles will say what is wrong.
        }
        SetPickers();
    }

    private void SetPickers()
    {
        _settingPickers = true;
        try
        {
            // The chart's own market is always in the list, even if the feed no longer names it.
            var symbols = _symbols.Contains(Symbol) ? _symbols : _symbols.Prepend(Symbol).ToList();
            _symbols = symbols;
            MarketText.Text = MarketNames.WithSymbol(Symbol);
            ShowAccountLine();
            _compareChoices = symbols.Where(s => s != Symbol).Prepend("").ToList();
            if (View.Compare.Length > 0 && View.Compare != Symbol && !_compareChoices.Contains(View.Compare)) _compareChoices.Add(View.Compare);
            CompareBox.Items.Clear();
            foreach (var s in _compareChoices) CompareBox.Items.Add(s.Length == 0 ? "No other market" : MarketNames.WithSymbol(s));
            CompareBox.SelectedIndex = Math.Max(0, _compareChoices.IndexOf(View.Compare));
            StyleBox.SelectedIndex = (int)View.Style;
            LogBox.IsChecked = View.Log;
            foreach (var box in StudyList.Children.OfType<CheckBox>()) box.IsChecked = View.OnChart().Contains((string)box.Tag);
            Chart.SetView(View.Drawn());
            ShowLayout();
            TimeframeText.Text = Timeframe;
            foreach (var item in TimeframeFlyout.Items.OfType<RadioMenuFlyoutItem>()) item.IsChecked = (string)item.Tag == Timeframe;
            var spoken = $"Timeframe {Timeframes.Spoken(Timeframe)}. Change timeframe";
            AutomationProperties.SetName(TimeframeButton, spoken);
            ToolTipService.SetToolTip(TimeframeButton, spoken);
        }
        finally
        {
            _settingPickers = false;
        }
    }

    /// <summary>The account under the market: a shape and words, filled only when an order could go there.</summary>
    internal void ShowAccountLine()
    {
        var a = DesktopSession.Account.Active;
        var word = a is null ? "" : DesktopSession.Account.Now is null ? "Not connected" : Arming.Word(a.Paper, a.ViewOnly, DesktopSession.Account.TradingOn);
        var words = a is null ? "○ No account" : $"{(DesktopSession.Account.TradingOn && !a.ViewOnly ? "●" : "○")} {a.Name} · {a.Kind}{(word.Length > 0 ? $" · {word}" : "")}";
        AccountText.Visibility = View.Shows("switches") ? Visibility.Visible : Visibility.Collapsed;
        var name = $"{MarketText.Text}. {(a is null ? "No account in use" : $"Orders go to {a.Name}, {a.Kind}{(word.Length > 0 ? $", {word}" : "")}")}. Change the market or the account";
        if (AccountText.Text == words && AutomationProperties.GetName(MarketButton) == name) return;
        AccountText.Text = words;
        AutomationProperties.SetName(MarketButton, name);
        ToolTipService.SetToolTip(MarketButton, words[2..]);
    }

    private void OnMarketsOpening(object? sender, object e)
    {
        var a = DesktopSession.Account.Active;
        var account = Make.Button("", () => { MarketFlyout.Hide(); ShowAccounts(MarketButton); }, a is null ? "Add an account" : $"{a.Name}, {a.Kind}. Switch account");
        account.Content = Make.Row(Make.Stack(1, Make.Text("Account", "KReason"), Make.Text(a is null ? "None in use" : $"{a.Name}, {a.Kind}", "KRowTitle")), Make.Text(a is null ? "Add one ›" : "Switch ›", "KReason"), line: false);
        account.HorizontalAlignment = HorizontalAlignment.Stretch;
        account.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        MarketAccount.Child = account;
        MarketSearch.Text = "";
        ListMarkets();
    }

    private void OnMarketsOpened(object? sender, object e) => MarketSearch.Focus(FocusState.Programmatic);

    private List<string> _listed = new();

    private void ListMarkets()
    {
        var typed = MarketSearch.Text.Trim();
        _listed = _symbols.Where(s => typed.Length == 0 || MarketNames.WithSymbol(s).Contains(typed, StringComparison.OrdinalIgnoreCase)).ToList();
        MarketList.ItemsSource = _listed.Select(MarketNames.WithSymbol).ToList();
        MarketList.SelectedIndex = _listed.IndexOf(Symbol);
        if (MarketList.SelectedItem is { } now) MarketList.ScrollIntoView(now);
    }

    private void OnMarketSearch(object sender, TextChangedEventArgs e) => ListMarkets();

    private void OnMarketSearchKey(object sender, Microsoft.UI.Xaml.Input.KeyRoutedEventArgs e)
    {
        if (e.Key != global::Windows.System.VirtualKey.Enter || _listed.Count == 0) return;
        e.Handled = true;
        MarketFlyout.Hide();
        ShowSymbol(_listed[0]);
    }

    private void OnMarketPicked(object sender, ItemClickEventArgs e)
    {
        var at = MarketList.Items.IndexOf(e.ClickedItem);
        MarketFlyout.Hide();
        if (at >= 0 && at < _listed.Count) ShowSymbol(_listed[at]);
    }

    private void PickTimeframe(string tf)
    {
        if (_settingPickers || tf == Timeframe) return;
        Timeframe = tf;
        SetPickers();
        ViewChanged?.Invoke();
        _ = LoadAsync(freshView: true);
    }

    /// <summary>
    /// A narrow window keeps what matters most: the market and the timeframe
    /// stay; the price, which the chart's own tag shows too, and the buttons'
    /// words give way as the space goes, and then buttons move into the menu.
    /// </summary>
    private void OnToolbarSizeChanged(object sender, SizeChangedEventArgs e)
    {
        var width = e.NewSize.Width;
        var (shown, _, words) = ChartMenu.Plan(width);
        StudiesLabel.Visibility = DrawLabel.Visibility = words ? Visibility.Visible : Visibility.Collapsed;
        foreach (var (tool, button) in new (ChartTool, FrameworkElement)[] { (ChartTool.Studies, StudiesButton), (ChartTool.Draw, DrawButton), (ChartTool.Order, OrderButton) })
            button.Visibility = shown.Contains(tool) ? Visibility.Visible : Visibility.Collapsed;
        PricePart.Visibility = width >= 880 ? Visibility.Visible : Visibility.Collapsed;
        ChangeText.Visibility = width >= 1120 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnNewWindowKey(Microsoft.UI.Xaml.Input.KeyboardAccelerator s, Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e)
    {
        if (ActualWidth < 1) return;
        e.Handled = true;
        NewWindowRequested?.Invoke();
    }

    /// <summary>The user asked for another chart window.</summary>
    public event Action? NewWindowRequested;

    private void OnLatestClicked(object sender, RoutedEventArgs e) => Chart.GoToLatest();

    private void OnRetryClicked(object sender, RoutedEventArgs e) => _ = LoadAsync(freshView: _bars.Count == 0);

    /// <summary>
    /// Fetches candles (and daily candles for the previous day's levels).
    /// A fresh view clears the chart first; a refresh keeps what is showing
    /// until the new candles arrive.
    /// </summary>
    private async Task LoadAsync(bool freshView)
    {
        var version = ++_loadVersion;
        var symbol = Symbol;
        var timeframe = Timeframe;
        var seconds = Timeframes.Seconds(timeframe);
        // Whose prices this load shows: the connected account's broker, or the public feed. Never a mix.
        var account = DesktopSession.Account;
        var broker = account.ShowsBroker;
        if (broker != _fromBroker) freshView = true;
        _fromBroker = broker;
        _nextRetry = DateTime.MaxValue;
        if (freshView)
        {
            StopReplay(redraw: false);
            Chart.SetDrawings(DesktopSession.DrawingsFor(symbol));
            Chart.SetCopied(DesktopSession.Copied.For(symbol, Timeframe));
            Chart.SetCompare(Array.Empty<Bar>());
            _ = LoadCompareAsync();
            _bars = new List<Bar>();
            _levels = null;
            _quote = broker ? account.LatestQuote(symbol) : DesktopSession.Feed.LatestQuote(symbol);
            Chart.SetLevels(null);
            Chart.SetLastPrice(0);
            Chart.SetBars(_bars, _digits, seconds, freshView: true);
            ShowPrice();
            ShowMessage(broker
                ? $"Loading {MarketNames.Friendly(symbol)} candles for this account…"
                : $"Loading {MarketNames.Friendly(symbol)} candles…", busy: true, retry: false);
        }

        List<Bar> bars;
        List<Bar> daily;
        try
        {
            var feed = DesktopSession.Feed;
            var barsTask = broker ? account.GetBarsAsync(symbol, timeframe, BarCount) : feed.GetBarsAsync(symbol, timeframe, BarCount);
            var dailyTask = timeframe == "D1" ? barsTask : broker ? account.GetBarsAsync(symbol, "D1", 10) : feed.GetBarsAsync(symbol, "D1", 10);
            bars = await barsTask;
            try
            {
                daily = await dailyTask;
            }
            catch (Exception)
            {
                daily = new List<Bar>(); // candles without day levels are still a chart
            }
        }
        catch (Exception)
        {
            if (version != _loadVersion) return;
            if (_bars.Count == 0)
                ShowMessage(broker
                    ? $"Could not load {MarketNames.Friendly(symbol)} candles for this account. It may not offer this market. Trying again shortly."
                    : $"Could not load {MarketNames.Friendly(symbol)} candles. Check your internet connection. Trying again shortly.", busy: false, retry: true);
            _nextRetry = DateTime.UtcNow + RetryAfter;
            return;
        }
        if (version != _loadVersion) return;

        if (bars.Count == 0)
        {
            if (_bars.Count == 0)
                ShowMessage(broker
                    ? $"This account has no {timeframe} candles for {MarketNames.Friendly(symbol)} right now."
                    : $"The price feed has no {timeframe} candles for {MarketNames.Friendly(symbol)} right now.", busy: false, retry: true);
            _nextRetry = DateTime.UtcNow + RetryAfter * 4;
            return;
        }

        // Keep candles already on the chart that the feed's window no longer reaches.
        if (!freshView && _bars.Count > 0)
        {
            var firstNew = bars[0].Time;
            var lastNew = bars[^1].Time;
            var merged = _bars.Where(b => b.Time < firstNew).ToList();
            merged.AddRange(bars);
            merged.AddRange(_bars.Where(b => b.Time > lastNew));
            bars = merged;
        }
        _bars = bars;
        // The broker's own digits for this account's symbol. The public feed has no
        // symbol spec, so there the digits are the ones its prices arrive with.
        _digits = (broker ? account.DigitsFor(symbol) : null)
                  ?? PriceAxis.FeedDigits(bars.Skip(Math.Max(0, bars.Count - 200)).SelectMany(b => new[] { b.Open, b.High, b.Low, b.Close }).ToList());
        if (broker) _quote = account.LatestQuote(symbol) ?? _quote;
        _levels = PeriodLevels.PreviousDay(daily, DateTimeOffset.UtcNow.ToUnixTimeSeconds());
        if (_quote is { } q) LiveBars.ApplyTick(_bars, seconds, q.Mid, q.UpdatedMs);

        HideMessage();
        Chart.SetLevels(_levels);
        Chart.SetLastPrice(_quote?.Mid ?? 0, _quote);
        // A replay keeps its place while the candles behind it are refreshed.
        if (_replay is null) Chart.SetBars(_bars, _digits, seconds, freshView);
        else ShowReplay();
        LatestButton.Visibility = Chart.FollowLatest ? Visibility.Collapsed : Visibility.Visible;
        ShowPrice();
        _nextRefresh = DateTime.UtcNow + RefreshEvery;
    }

    /// <summary>A price from the shared stream, on a background thread: keep ours and hand over to the window's thread.</summary>
    private void OnFeedTick(Quote quote)
    {
        if (_fromBroker || !string.Equals(quote.Symbol, Symbol, StringComparison.Ordinal) || !quote.IsLive(NowMs())) return;
        TakeTick(quote);
    }

    /// <summary>A price from the connected account's broker, named as the broker names the market ("XAUUSD+").</summary>
    private void OnBrokerTick(Quote quote)
    {
        var symbol = Symbol;
        if (!_fromBroker || !EngineSnapshot.SameMarket(quote.Symbol, symbol)) return;
        TakeTick(quote with { Symbol = symbol });
    }

    /// <summary>The account connected, disconnected or changed: draw this chart again from the right prices.</summary>
    private void OnSourceChanged()
    {
        if (_sourceQueued) return;
        _sourceQueued = true;
        if (!DispatcherQueue.TryEnqueue(() =>
            {
                _sourceQueued = false;
                if (_started) _ = LoadAsync(freshView: true);
            })) _sourceQueued = false;
    }

    private static long NowMs() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

    private void TakeTick(Quote quote)
    {
        _quote = quote;
        if (_tickQueued) return;
        _tickQueued = true;
        if (!DispatcherQueue.TryEnqueue(ApplyLatestTick)) _tickQueued = false;
    }

    private void ApplyLatestTick()
    {
        _tickQueued = false;
        if (!_started || _quote is not { } quote || quote.Symbol != Symbol) return;
        var before = _bars.Count;
        LiveBars.ApplyTick(_bars, Timeframes.Seconds(Timeframe), quote.Mid, quote.UpdatedMs);
        if (_bars.Count != before && _replay is null) Chart.SetBars(_bars, _digits, Timeframes.Seconds(Timeframe), freshView: false);
        Chart.SetLastPrice(quote.Mid, quote);
        ShowPrice();
    }

    private void OnClock()
    {
        var countdown = ChartScene.Countdown(_bars, Timeframes.Seconds(Timeframe), DateTimeOffset.UtcNow.ToUnixTimeSeconds());
        // A closed market has no candle counting down; a dash keeps the button's height.
        CountdownText.Text = countdown ?? "–";
        ToolTipService.SetToolTip(CountdownText, countdown is null ? null : $"Candle closes in {countdown}");
        ScriptsClock();
        if (countdown is not null) Chart.Invalidate(); // the tag on the chart counts down too

        // A shut market's last price is not its price now.
        if (!_fromBroker && _quote is { } old && !old.IsLive(NowMs()))
        {
            _quote = null;
            Chart.SetLastPrice(0);
            ShowPrice();
        }

        var now = DateTime.UtcNow;
        if (now >= _nextCompare) _ = LoadCompareAsync();
        // The range moves with each finished 15-minute candle, and is only asked for while it is shown.
        var range = View.Shows("range") && _fromBroker ? $"{DesktopSession.Account.Now?.Account.Id}|{Symbol}|{DateTimeOffset.UtcNow.ToUnixTimeSeconds() / 900}" : "";
        if (range != _rangeFor) _ = LoadRangeAsync(range);
        if (now >= _nextRetry) _ = LoadAsync(freshView: _bars.Count == 0);
        else if (now >= _nextRefresh)
        {
            _nextRefresh = now + RefreshEvery;
            _ = LoadAsync(freshView: false);
        }
    }

    /// <summary>The price line of the toolbar: the price, the change since the previous close with an arrow and a sign, bid and ask.</summary>
    private void ShowPrice()
    {
        PriceChanged?.Invoke();
        var last = _quote?.Mid ?? (_bars.Count > 0 ? _bars[^1].Close : 0);
        if (!(last > 0))
        {
            PriceText.Text = "—";
            ChangeText.Text = "";
            ToolTipService.SetToolTip(PriceText, null);
            return;
        }
        PriceText.Text = PriceAxis.FormatPrice(last, _digits);
        ToolTipService.SetToolTip(PriceText, _quote is { } q
            ? $"Bid {PriceAxis.FormatPrice(q.Bid, _digits)}  ·  Ask {PriceAxis.FormatPrice(q.Ask, _digits)}{(q.Note.Length > 0 ? $"  ·  {q.Note}" : "")}"
            : _fromBroker ? "" : "Last candle close, no live price");
        if (_levels is { Close: > 0 } levels)
        {
            var change = last - levels.Close;
            var percent = change / levels.Close * 100.0;
            var colours = ChartColours.For(ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
            // Never colour alone: an arrow and a sign say the direction too.
            var amount = PriceAxis.FormatPrice(Math.Abs(change), _digits);
            // A move too small to show at this market's digits is no move: no arrow, no sign.
            var flat = amount.All(ch => ch is '0' or '.');
            var (arrow, sign, colour) = flat ? ("", "", colours.TextMuted) : change > 0 ? ("▲", "+", colours.Up) : ("▼", "−", colours.Down);
            ChangeText.Text = $"{arrow} {sign}{amount} ({sign}{Math.Abs(percent).ToString("F2", System.Globalization.CultureInfo.InvariantCulture)}%)".Trim();
            ChangeText.Foreground = Ui.Brush(colour);
        }
        else
        {
            ChangeText.Text = "";
        }
    }

    // ── Style, indicators and comparison ────────────────────────────────────

    private static readonly TimeSpan CompareEvery = TimeSpan.FromSeconds(30);
    private List<string> _compareChoices = new() { "" };
    private DateTime _nextCompare = DateTime.MaxValue;
    private int _compareVersion;

    public ChartView View { get; private set; } = new();

    private void OnViewChoice(object sender, RoutedEventArgs e)
    {
        if (_settingPickers) return;
        var compare = CompareBox.SelectedIndex > 0 && CompareBox.SelectedIndex < _compareChoices.Count ? _compareChoices[CompareBox.SelectedIndex] : "";
        var changed = compare != View.Compare;
        View = View with
        {
            Style = (CandleStyle)Math.Max(0, StyleBox.SelectedIndex),
            Log = LogBox.IsChecked == true,
            Compare = compare,
        };
        Chart.SetView(View.Drawn());
        ShowLayout();
        DesktopSession.SaveSoon();
        if (!changed) return;
        Chart.SetCompare(Array.Empty<Bar>());
        _ = LoadCompareAsync();
    }

    private void OnStudiesOpening(object? sender, object e)
    {
        StudySearch.Text = "";
        ListStudies();
    }

    private void OnStudySearch(object sender, TextChangedEventArgs e) => ListStudies();

    /// <summary>The engine's studies in their groups, or those that match what was typed.</summary>
    private void ListStudies()
    {
        var wanted = StudySearch.Text.Trim();
        StudyList.Children.Clear();
        foreach (var (title, keys) in new[]
                 {
                     ("On the candles", new[] { "ema20", "ema50", "ema200", "sma20", "bollinger", "vwap", "levels" }),
                     ("Below them", new[] { "rsi", "macd" }), ("Volume", new[] { "volume" }),
                 })
        {
            var own = keys.Where(k => $"{(k == "volume" ? "Volume" : StudyName(View, k))} {title}".Contains(wanted, StringComparison.OrdinalIgnoreCase)).ToList();
            if (own.Count == 0) continue;
            StudyList.Children.Add(GroupTitle(title));
            foreach (var key in own)
            {
                var name = key == "volume" ? "Volume" : StudyName(View, key);
                var tick = new CheckBox { Content = name, IsChecked = View.OnChart().Contains(key), Tag = key };
                tick.Click += (_, _) => Change(View.Switch(key, tick.IsChecked == true));
                StudyList.Children.Add(tick);
            }
        }
        var shown = EngineStudies.Catalogue
            .Where(s => s.Listed || View.Has(s.Key))
            .Where(s => $"{s.Name} {s.About} {s.Group}".Contains(wanted, StringComparison.OrdinalIgnoreCase)).ToList();
        if (shown.Count == 0 && (StudyList.Children.Count == 0 || EngineStudies.Catalogue.Count == 0))
            StudyList.Children.Add(Quiet(EngineStudies.Catalogue.Count == 0 ? "The other studies could not be loaded. Reinstall the app to get them back." : "No study matches that."));
        foreach (var group in shown.GroupBy(s => s.Group))
        {
            StudyList.Children.Add(GroupTitle(group.Key));
            foreach (var study in group)
            {
                var words = new StackPanel();
                words.Children.Add(new TextBlock { Text = study.Name });
                words.Children.Add(Quiet(study.About + (study.Volume ? ". Needs volume" : "")));
                var box = new CheckBox { Content = words, Tag = study.Key, IsChecked = View.Has(study.Key) };
                AutomationProperties.SetName(box, study.Name);
                box.Click += (_, _) =>
                {
                    Change(View.Switch(study.Key, box.IsChecked == true));
                };
                StudyList.Children.Add(box);
            }
        }
        ListScripts(wanted);
    }

    private static TextBlock GroupTitle(string text)
    {
        var heading = new TextBlock { Text = text, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new Thickness(0, 10, 0, 2) };
        AutomationProperties.SetHeadingLevel(heading, Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level2);
        return heading;
    }

    private TextBlock Quiet(string text) => new()
    {
        Text = text,
        MaxWidth = 256,
        Style = (Style)Application.Current.Resources["KReason"],
    };

    /// <summary>Style and indicators chosen on another of the user's apps.</summary>
    public void ShowView(ChartView view)
    {
        var changed = view.Compare != View.Compare;
        View = view;
        SetPickers();
        DesktopSession.SaveSoon();
        if (!changed) return;
        Chart.SetCompare(Array.Empty<Bar>());
        _ = LoadCompareAsync();
    }

    private string _rangeFor = "";

    private async Task LoadRangeAsync(string wanted)
    {
        _rangeFor = wanted;
        Chart.SetRanges(Array.Empty<PriceRange>());
        if (wanted.Length == 0 || DesktopSession.Account.Now is not { } on) return;
        try
        {
            var a = await DesktopSession.Account.AskAsync(on, HttpMethod.Get, $"/price-range?symbol={Uri.EscapeDataString(Symbol)}");
            if (_rangeFor == wanted && a.Status is >= 200 and < 300) Chart.SetRanges(PriceRange.Read(System.Text.Json.Nodes.JsonNode.Parse(a.Body)));
        }
        catch (Exception) { /* No range is shown, as for any market without one. */ }
    }

    private async Task LoadCompareAsync()
    {
        var version = ++_compareVersion;
        var other = View.Compare;
        _nextCompare = DateTime.MaxValue;
        CompareNote.Text = "Both start level at the left edge";
        if (other.Length == 0 || other == Symbol) return;
        // The same prices as the chart itself: the broker's or the public feed's, never a mix.
        List<Bar> bars;
        try
        {
            bars = DesktopSession.Account.ShowsBroker
                ? await DesktopSession.Account.GetBarsAsync(other, Timeframe, BarCount)
                : await DesktopSession.Feed.GetBarsAsync(other, Timeframe, BarCount);
        }
        catch (Exception)
        {
            bars = new List<Bar>();
        }
        if (version != _compareVersion || !_started) return;
        if (bars.Count > 0) Chart.SetCompare(bars);
        else CompareNote.Text = $"No prices for {MarketNames.Friendly(other)} right now.";
        _nextCompare = DateTime.UtcNow + CompareEvery;
    }

    // ── Drawing ─────────────────────────────────────────────────────────────

    private DrawingSet Drawn => DesktopSession.DrawingsFor(Symbol);

    private void OnToolChosen(object sender, RoutedEventArgs e)
    {
        if (sender is not MenuFlyoutItem { Tag: string tag } || !Enum.TryParse<DrawingKind>(tag, out var kind)) return;
        if (!View.Shows("drawings")) Change(View.Show("drawings", true));
        Chart.Tool = kind;
        ShowHint();
    }

    private void OnDrawMenuOpening(object? sender, object e)
    {
        UndoItem.IsEnabled = Drawn.CanUndo;
        RedoItem.IsEnabled = Drawn.CanRedo;
        DeleteItem.IsEnabled = Chart.Selected is not null;
        ClearItem.IsEnabled = Drawn.Items.Count > 0;
    }

    private void OnDrawingChanged()
    {
        DesktopSession.OnDrawingsChanged(Symbol);
        ShowHint();
    }

    /// <summary>Another window showing this market drew on it.</summary>
    private void OnDrawingsEdited(string symbol)
    {
        if (symbol == ChartSync.Market(Symbol)) Chart.Invalidate();
    }

    /// <summary>Asks for the words of a place just pressed, or of the picked drawing when <paramref name="at"/> is null.</summary>
    private async System.Threading.Tasks.Task WriteAsync(Drawing? at)
    {
        var picked = at is null ? Chart.Selected : null;
        if (at is null && picked is null) return;
        var into = Drawn;
        var box = Make.Field("Words", picked?.Words ?? "", hint: "Such as Weekly high", width: 320);
        box.MaxLength = Drawing.MostWords;
        if (!await Make.AskAsync(XamlRoot, at is null ? "Words on this drawing" : "Write on the chart", Make.Wrapped(box), "Save", ready: () => Drawing.Plain(box.Text).Length > 0 || picked is { Kind: not DrawingKind.Text })) return;
        var words = Drawing.Plain(box.Text);
        // The chart may have been moved to another market meanwhile.
        if (!ReferenceEquals(into, Drawn)) return;
        if (at is not null) { into.Add(at with { Words = words }); OnDrawingChanged(); Chart.Invalidate(); }
        else if (ReferenceEquals(picked, Chart.Selected)) Chart.Reword(words);
    }

    private void Edit(Action<DrawingSet> change)
    {
        change(Drawn);
        Chart.CancelDrawing();
    }

    private void OnUndoClicked(object sender, RoutedEventArgs e) => Edit(d => d.Undo());
    private void OnRedoClicked(object sender, RoutedEventArgs e) => Edit(d => d.Redo());
    private void OnClearClicked(object sender, RoutedEventArgs e) => Edit(d => d.Clear());
    private void OnDeleteClicked(object sender, RoutedEventArgs e) => Chart.DeleteSelected();

    /// <summary>The keys belong to a text box while one is being typed in.</summary>
    private bool Typing => Microsoft.UI.Xaml.Input.FocusManager.GetFocusedElement(XamlRoot) is TextBox or PasswordBox or NumberBox;

    private void OnKey(Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e, bool able, Action act)
    {
        // Only the chart that is showing takes the key.
        if (!able || Typing || ActualWidth < 1) return;
        e.Handled = true;
        act();
    }

    private void OnUndoKey(Microsoft.UI.Xaml.Input.KeyboardAccelerator s, Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e) => OnKey(e, Drawn.CanUndo, () => Edit(d => d.Undo()));
    private void OnRedoKey(Microsoft.UI.Xaml.Input.KeyboardAccelerator s, Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e) => OnKey(e, Drawn.CanRedo, () => Edit(d => d.Redo()));
    private void OnDeleteKey(Microsoft.UI.Xaml.Input.KeyboardAccelerator s, Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e) => OnKey(e, Chart.Selected is not null, Chart.DeleteSelected);
    private void OnEscapeKey(Microsoft.UI.Xaml.Input.KeyboardAccelerator s, Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e) => OnKey(e, true, () =>
    {
        // The nearest thing first: a price being picked, an order card, then a tool or a picked drawing or study.
        if (_picking.Length > 0) StopPickingPrice();
        else if (_orders.Clear()) return;
        else Chart.PickBox("");
        Chart.CancelDrawing();
    });

    private void ShowHint()
    {
        var text = Chart.Tool switch
        {
            DrawingKind.Trend => "Drag from one end of the line to the other. Esc to cancel.",
            DrawingKind.Horizontal => "Click the price for the level. Esc to cancel.",
            DrawingKind.Rectangle => "Drag from one corner to the other. Esc to cancel.",
            DrawingKind.Fibonacci => "Drag from the start of the move to its end. Esc to cancel.",
            DrawingKind.Text => "Click where the words go. Esc to cancel.",
            _ => _picking.Length > 0 ? _picking : Chart.Selected is not null ? "Drawing picked. Drag it, or press Delete to remove it."
                : Chart.PickedBox.Length > 0 ? $"{StudyName(View, Chart.PickedBox)} picked. Drag it or its edges. Esc when done." : "",
        };
        ShowDrawingLooks();
        if (text.Length == 0 && _replay is { } at && at <= _bars.Count)
            text = "Replay: " + DateTimeOffset.FromUnixTimeSeconds(_bars[at - 1].Time).ToLocalTime()
                .ToString(Timeframe == "D1" ? "d MMM yyyy" : "d MMM HH:mm", System.Globalization.CultureInfo.InvariantCulture);
        HintText.Text = text;
        StopPicking.Visibility = _picking.Length > 0 && Chart.Tool is null ? Visibility.Visible : Visibility.Collapsed;
        ReplayControls.Visibility = _replay is null ? Visibility.Collapsed : Visibility.Visible;
        HintBar.Visibility = text.Length > 0 || _replay is not null ? Visibility.Visible : Visibility.Collapsed;
    }

    // ── Replay ──────────────────────────────────────────────────────────────

    private readonly DispatcherTimer _replayTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    /// <summary>How many candles the replay shows, or null when it is off.</summary>
    private int? _replay;
    private long _replayTime;

    private void SwitchReplay()
    {
        if (_replay is not null) { StopReplay(redraw: true); return; }
        if (_bars.Count < 30) { DesktopSession.Tell("There are not enough candles here to replay yet."); return; }
        _replay = Math.Clamp(Chart.MiddleIndex + 1, 20, _bars.Count - 1);
        _replayTime = _bars[_replay.Value - 1].Time;
        Chart.Replaying = true;
        _orders.Clear();
        ShowLayout();
        ShowReplay(jump: true);
    }

    private void ShowReplay(bool jump = false)
    {
        // Held by time, so candles arriving at either end never move it.
        var at = _bars.FindLastIndex(b => b.Time <= _replayTime);
        _replay = Math.Max(1, at + 1);
        Chart.SetBars(_bars.GetRange(0, _replay.Value), _digits, Timeframes.Seconds(Timeframe), freshView: false);
        if (jump) Chart.GoToLatest();
        ShowHint();
    }

    private void StepReplay(int by)
    {
        if (_replay is not { } at) return;
        var next = Math.Clamp(at + by, 1, _bars.Count);
        _replayTime = _bars[next - 1].Time;
        ShowReplay();
        if (next == _bars.Count) PauseReplay();
    }

    private void PauseReplay()
    {
        _replayTimer.Stop();
        ReplayPlay.Content = "Play";
    }

    private void StopReplay(bool redraw)
    {
        PauseReplay();
        if (_replay is null) return;
        _replay = null;
        Chart.Replaying = false;
        ShowLayout();
        ShowHint();
        if (!redraw) return;
        Chart.SetBars(_bars, _digits, Timeframes.Seconds(Timeframe), freshView: false);
        Chart.GoToLatest();
    }

    private void OnReplayBack(object sender, RoutedEventArgs e) => StepReplay(-1);
    private void OnReplayNext(object sender, RoutedEventArgs e) => StepReplay(1);
    private void OnReplayStop(object sender, RoutedEventArgs e) => StopReplay(redraw: true);

    private void OnReplayPlay(object sender, RoutedEventArgs e)
    {
        if (_replayTimer.IsEnabled)
        {
            PauseReplay();
            return;
        }
        _replayTimer.Start();
        ReplayPlay.Content = "Pause";
    }

    private void OnReplaySpeed(object sender, SelectionChangedEventArgs e)
    {
        if (ReplaySpeed is null) return;
        _replayTimer.Interval = TimeSpan.FromMilliseconds(ReplaySpeed.SelectedIndex switch { 1 => 333, 2 => 100, _ => 1000 });
    }

    private void ShowMessage(string text, bool busy, bool retry)
    {
        MessageText.Text = text;
        MessageRing.IsActive = busy;
        MessageRing.Visibility = busy ? Visibility.Visible : Visibility.Collapsed;
        RetryButton.Visibility = retry ? Visibility.Visible : Visibility.Collapsed;
        MessagePanel.Visibility = Visibility.Visible;
    }

    private void HideMessage()
    {
        MessageRing.IsActive = false;
        MessagePanel.Visibility = Visibility.Collapsed;
    }
}
