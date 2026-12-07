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
/// account; otherwise the shared public price feed. It cannot trade.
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
        foreach (var tf in Timeframes.All) TimeframeBox.Items.Add(tf);
        Chart.FollowLatestChanged += () => LatestButton.Visibility = Chart.FollowLatest ? Visibility.Collapsed : Visibility.Visible;
        _clock.Tick += (_, _) => OnClock();
        ActualThemeChanged += (_, _) => ShowPrice();
        Chart.DrawingChanged += OnDrawingChanged;
        _replayTimer.Tick += (_, _) => StepReplay(1);
        Unloaded += (_, _) => Stop();
    }

    public string Symbol { get; private set; } = DesktopState.DefaultSymbol;
    public string Timeframe { get; private set; } = Timeframes.Default;

    /// <summary>The live price of this chart's market, when one has arrived.</summary>
    public Quote? LatestQuote => _quote;
    public int Digits => _digits;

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
    private void OnAiClicked(object sender, RoutedEventArgs e)
    {
        var open = AiButton.IsChecked == true;
        AiDock.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
        AiDock.Child = !open ? null : new ComputerDock(
            () => _symbols,
            (symbol, v) => PriceAxis.FormatPrice(v, symbol == Symbol ? _digits : PriceAxis.FeedDigits(new[] { v })),
            () => Suggestions.Context(Symbol, Timeframe, _replay is not null, _replay is { } at ? _bars.Take(at).ToList() : _bars, View),
            AcceptAsync,
            () =>
            {
                AiButton.IsChecked = false;
                OnAiClicked(AiButton, e);
            });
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

    private void OnViewsOpening(object sender, object e)
    {
        _views ??= new ViewsMenu(this, ViewsFlyout.Hide);
        ViewsFlyout.Content = _views;
        _views.Refresh();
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
            if (SymbolBox.Items.Count != symbols.Count || !symbols.Select(MarketNames.WithSymbol).SequenceEqual(SymbolBox.Items.Cast<string>()))
            {
                SymbolBox.Items.Clear();
                foreach (var s in symbols) SymbolBox.Items.Add(MarketNames.WithSymbol(s));
            }
            _symbols = symbols;
            SymbolBox.SelectedIndex = symbols.IndexOf(Symbol);
            _compareChoices = symbols.Where(s => s != Symbol).Prepend("").ToList();
            if (View.Compare.Length > 0 && View.Compare != Symbol && !_compareChoices.Contains(View.Compare)) _compareChoices.Add(View.Compare);
            CompareBox.Items.Clear();
            foreach (var s in _compareChoices) CompareBox.Items.Add(s.Length == 0 ? "No other market" : MarketNames.WithSymbol(s));
            CompareBox.SelectedIndex = Math.Max(0, _compareChoices.IndexOf(View.Compare));
            StyleBox.SelectedIndex = (int)View.Style;
            Ema20Box.IsChecked = View.Ema20;
            Ema50Box.IsChecked = View.Ema50;
            Ema200Box.IsChecked = View.Ema200;
            BollingerBox.IsChecked = View.Bollinger;
            RsiBox.IsChecked = View.Rsi;
            LogBox.IsChecked = View.Log;
            foreach (var box in StudyList.Children.OfType<CheckBox>()) box.IsChecked = View.Has((string)box.Tag);
            Chart.SetView(View);
            TimeframeBox.SelectedItem = Timeframe;
            var spoken = $"Timeframe {Timeframes.Spoken(Timeframe)}. Change timeframe";
            AutomationProperties.SetName(TimeframeBox, spoken);
            ToolTipService.SetToolTip(TimeframeBox, spoken);
        }
        finally
        {
            _settingPickers = false;
        }
    }

    private void OnSymbolChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_settingPickers || SymbolBox.SelectedIndex < 0 || SymbolBox.SelectedIndex >= _symbols.Count) return;
        ShowSymbol(_symbols[SymbolBox.SelectedIndex]);
    }

    private void OnTimeframeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_settingPickers || TimeframeBox.SelectedItem is not string tf || tf == Timeframe) return;
        Timeframe = tf;
        SetPickers();
        ViewChanged?.Invoke();
        _ = LoadAsync(freshView: true);
    }

    /// <summary>
    /// A narrow window keeps what matters most: the market, the timeframe and
    /// the price stay; bid and ask, the button's words and then the day's
    /// change give way as the space goes.
    /// </summary>
    private void OnToolbarSizeChanged(object sender, SizeChangedEventArgs e)
    {
        var width = e.NewSize.Width;
        BidAskText.Visibility = width >= 1320 ? Visibility.Visible : Visibility.Collapsed;
        ViewsLabel.Visibility = StudiesLabel.Visibility = DrawLabel.Visibility = ReplayLabel.Visibility = AiLabel.Visibility = width >= 1180 ? Visibility.Visible : Visibility.Collapsed;
        NewWindowLabel.Visibility = width >= 1180 ? Visibility.Visible : Visibility.Collapsed;
        ChangeText.Visibility = width >= 820 ? Visibility.Visible : Visibility.Collapsed;
        CountdownText.Visibility = width >= 720 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnNewWindowClicked(object sender, RoutedEventArgs e) => NewWindowRequested?.Invoke();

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
                ? $"Loading {MarketNames.Friendly(symbol)} candles from your broker…"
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
                    ? $"Could not load {MarketNames.Friendly(symbol)} candles from your broker. Your broker may not offer this market. Trying again shortly."
                    : $"Could not load {MarketNames.Friendly(symbol)} candles. Check your internet connection. Trying again shortly.", busy: false, retry: true);
            _nextRetry = DateTime.UtcNow + RetryAfter;
            return;
        }
        if (version != _loadVersion) return;

        if (bars.Count == 0)
        {
            if (_bars.Count == 0)
                ShowMessage(broker
                    ? $"Your broker has no {timeframe} candles for {MarketNames.Friendly(symbol)} right now."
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
        Chart.SetLastPrice(_quote?.Mid ?? 0);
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
        Chart.SetLastPrice(quote.Mid);
        ShowPrice();
    }

    private void OnClock()
    {
        var countdown = ChartScene.Countdown(_bars, Timeframes.Seconds(Timeframe), DateTimeOffset.UtcNow.ToUnixTimeSeconds());
        CountdownText.Text = countdown ?? "";
        ToolTipService.SetToolTip(CountdownText, countdown is null ? null : $"Candle closes in {countdown}");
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
            BidAskText.Text = "";
            return;
        }
        PriceText.Text = PriceAxis.FormatPrice(last, _digits);
        BidAskText.Text = _quote is { } q
            ? $"Bid {PriceAxis.FormatPrice(q.Bid, _digits)}  ·  Ask {PriceAxis.FormatPrice(q.Ask, _digits)}{(q.Note.Length > 0 ? $"  ·  {q.Note}" : "")}"
            : _fromBroker ? "" : "Last candle close, no live price";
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
            Ema20 = Ema20Box.IsChecked == true,
            Ema50 = Ema50Box.IsChecked == true,
            Ema200 = Ema200Box.IsChecked == true,
            Bollinger = BollingerBox.IsChecked == true,
            Rsi = RsiBox.IsChecked == true,
            Compare = compare,
        };
        Chart.SetView(View);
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
        var shown = EngineStudies.Catalogue
            .Where(s => s.Listed || View.Has(s.Key))
            .Where(s => $"{s.Name} {s.About} {s.Group}".Contains(wanted, StringComparison.OrdinalIgnoreCase)).ToList();
        StudyList.Children.Clear();
        if (shown.Count == 0)
            StudyList.Children.Add(Quiet(EngineStudies.Catalogue.Count == 0 ? "The other studies could not be loaded. Reinstall the app to get them back." : "No study matches that."));
        foreach (var group in shown.GroupBy(s => s.Group))
        {
            var heading = new TextBlock { Text = group.Key, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new Thickness(0, 10, 0, 2) };
            AutomationProperties.SetHeadingLevel(heading, Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level2);
            StudyList.Children.Add(heading);
            foreach (var study in group)
            {
                var words = new StackPanel();
                words.Children.Add(new TextBlock { Text = study.Name });
                words.Children.Add(Quiet(study.About + (study.Volume ? ". Needs volume" : "")));
                var box = new CheckBox { Content = words, Tag = study.Key, IsChecked = View.Has(study.Key) };
                AutomationProperties.SetName(box, study.Name);
                box.Click += (_, _) =>
                {
                    View = View.With(study.Key, box.IsChecked == true);
                    Chart.SetView(View);
                    DesktopSession.SaveSoon();
                };
                StudyList.Children.Add(box);
            }
        }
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
    private void OnEscapeKey(Microsoft.UI.Xaml.Input.KeyboardAccelerator s, Microsoft.UI.Xaml.Input.KeyboardAcceleratorInvokedEventArgs e) => OnKey(e, Chart.Tool is not null || Chart.Selected is not null, Chart.CancelDrawing);

    private void ShowHint()
    {
        var text = Chart.Tool switch
        {
            DrawingKind.Trend => "Drag from one end of the line to the other. Esc to cancel.",
            DrawingKind.Horizontal => "Click the price for the level. Esc to cancel.",
            DrawingKind.Rectangle => "Drag from one corner to the other. Esc to cancel.",
            DrawingKind.Fibonacci => "Drag from the start of the move to its end. Esc to cancel.",
            _ => Chart.Selected is not null ? "Drawing selected. Press Delete to remove it." : "",
        };
        if (text.Length == 0 && _replay is { } at && at <= _bars.Count)
            text = "Replay: " + DateTimeOffset.FromUnixTimeSeconds(_bars[at - 1].Time).ToLocalTime()
                .ToString(Timeframe == "D1" ? "d MMM yyyy" : "d MMM HH:mm", System.Globalization.CultureInfo.InvariantCulture);
        HintText.Text = text;
        ReplayControls.Visibility = _replay is null ? Visibility.Collapsed : Visibility.Visible;
        HintBar.Visibility = text.Length > 0 || _replay is not null ? Visibility.Visible : Visibility.Collapsed;
    }

    // ── Replay ──────────────────────────────────────────────────────────────

    private readonly DispatcherTimer _replayTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    /// <summary>How many candles the replay shows, or null when it is off.</summary>
    private int? _replay;
    private long _replayTime;

    private void OnReplayClicked(object sender, RoutedEventArgs e)
    {
        if (_replay is not null || _bars.Count < 30)
        {
            StopReplay(redraw: true);
            return;
        }
        _replay = Math.Clamp(Chart.MiddleIndex + 1, 20, _bars.Count - 1);
        _replayTime = _bars[_replay.Value - 1].Time;
        ReplayButton.IsChecked = true;
        Chart.Replaying = true;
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
        ReplayButton.IsChecked = false;
        if (_replay is null) return;
        _replay = null;
        Chart.Replaying = false;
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
