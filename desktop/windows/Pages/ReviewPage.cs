using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>
/// One trade on the chart as it was, played again candle by candle: nothing is
/// drawn before it had happened, and what it teaches is said once it is over
/// (web/src/trading/TradeReview.tsx).
/// </summary>
internal sealed partial class ReviewPage : Page
{
    public const string Address = "/history/replay";

    /// <summary>The trade this page is for. It is opened by what shows the trade, never by its address alone.</summary>
    private sealed record Asked(TradeReview Trade, Trading? On, string Comment, string Back);
    private static Asked? _asked;
    private static bool _averages, _vwap, _marks = true;

    /// <param name="on">The account to take prices from, or null for the platform's own.</param>
    /// <param name="comment">What the trade was opened with, which may name the message it came from.</param>
    /// <param name="back">Where Back goes.</param>
    public static void Open(TradeReview trade, Trading? on, string comment, string back)
    {
        _asked = new(trade, on, comment, back);
        DesktopSession.Go(Address);
    }

    private readonly Asked? _for = _asked;
    private readonly PriceChart _chart = new() { Height = 420 };
    private readonly Grid _stage = new();
    private readonly TextBlock _over = Make.Text("");
    private readonly Border _overBox;
    private readonly Button _centre, _play, _backOne, _onOne;
    private readonly Wrap _stepRow = Make.Wrapped();
    private readonly Slider _slider = new() { Minimum = 1, Maximum = 2, Value = 1, StepFrequency = 1, IsEnabled = false };
    private readonly TextBlock _now = Make.Text("", "KRowTitle"), _said = Make.Text("", "KReason"), _notes = Make.Text("", "KReason");
    private readonly StackPanel _lesson = new();
    private readonly ComboBox? _speed;
    private readonly DispatcherTimer _timer = new();
    private readonly int _digits;
    private string _timeframe = "M1";
    private int _version;
    private bool _setting, _follow = true, _lessonShown;
    private Replay? _replay;
    private ReviewWindow? _window;
    private List<Bar> _bars = new();
    private List<PlacedMark> _placed = new();
    private List<ReviewStep> _steps = new();
    private ReviewStructure? _structure;
    private Lesson? _learnt;
    private int? _entry, _exit;

    public ReviewPage()
    {
        _overBox = Make.Notice(_over);
        _centre = Make.Button("Centre the trade", () => { _follow = true; Draw(); });
        _play = Make.Button("▶ Play", () => Move(r => r.Toggle()), "Play", primary: true, enabled: false);
        _backOne = Make.Button("◀", () => Move(r => r.Step(-1)), "One candle back", enabled: false);
        _onOne = Make.Button("▶", () => Move(r => r.Step(1)), "One candle forward", enabled: false);
        if (_for is not { } asked)
        {
            Body.Children.Add(Make.Card(Make.Heading("No trade chosen"), Make.Text("Choose a trade in your history to see it again on the chart."), Make.Wrapped(Make.Button("Open history", () => DesktopSession.Go("/history/account"), primary: true))));
            return;
        }
        var t = asked.Trade;
        _digits = asked.On is { } on ? TradeActions.Digits(on.State, t.Symbol, t.Entry) : Account.DigitsFor(t.Symbol) ?? PriceAxis.DigitsBySize(t.Entry);
        _timeframe = ReviewWindow.TimeframeFor(t.OpenTime, t.CloseTime);
        string P(double v) => PriceAxis.FormatPrice(v, _digits);

        var title = Make.Heading(t.Title, 1);
        title.VerticalAlignment = VerticalAlignment.Center;
        Body.Children.Add(Make.Row(Make.Line(14, Make.Button("← Back", Leave), title, t.Net is { } net ? Result(net, asked.On?.State.Currency ?? "", "KSectionTitle") : null), Show(), line: false));
        Body.Children.Add(Make.Figures(("Entry", P(t.Entry), null), ("Exit", t.Exit is { } x ? P(x) : "Still open", null), ("Stop", t.Stop is { } s ? P(s) : "Not recorded", null),
            (t.Targets.Count > 1 ? "Targets" : "Target", t.Targets.Count > 0 ? string.Join(", ", t.Targets.Select(P)) : "None", null), ("Prices", asked.On is null ? "The platform’s own, which can differ a little" : "From the account it was on", null)));

        _stage.Children.Add(_chart);
        _overBox.HorizontalAlignment = HorizontalAlignment.Center;
        _overBox.VerticalAlignment = VerticalAlignment.Center;
        _centre.HorizontalAlignment = HorizontalAlignment.Center;
        _centre.VerticalAlignment = VerticalAlignment.Top;
        _centre.Margin = new Thickness(0, 10, 0, 0);
        _centre.Visibility = Visibility.Collapsed;
        _stage.Children.Add(_overBox);
        _stage.Children.Add(_centre);
        Body.Children.Add(_stage);
        AutomationProperties.SetName(_chart, $"{t.Title}, the chart as it was");
        AutomationProperties.SetName(_slider, "Replay position");
        AutomationProperties.SetLiveSetting(_over, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        // The chart handles these itself, so they are asked for even so.
        _chart.AddHandler(PointerPressedEvent, new PointerEventHandler((_, _) => LetGo()), true);
        _chart.AddHandler(PointerWheelChangedEvent, new PointerEventHandler((_, _) => LetGo()), true);

        _slider.ValueChanged += (_, e) => { if (!_setting) Move(r => r.Scrub(e.NewValue)); };
        _speed = Make.Pick("", Replay.Speeds.Select(s => (s.ToString(), s + "×")), "1", v => Change(r => r.At(int.Parse(v))), 80);
        AutomationProperties.SetName(_speed, "Speed");
        var candles = Make.Pick("", ReviewWindow.Timeframes.Select(f => (f.Name, f.Name)), _timeframe, v => { _timeframe = v; _ = LoadAsync(); }, 90);
        AutomationProperties.SetName(candles, "Candles");
        // Always here, so nothing moves when the prices arrive.
        var controls = Make.Wrapped(_backOne, _play, _onOne, Labelled("Speed", _speed), Labelled("Candles", candles), _now);
        _now.Margin = new Thickness(6, 6, 0, 0);
        Body.Children.Add(Make.Stack(8, _stepRow, _slider, controls, _said, _notes));
        Body.Children.Add(_lesson);
        Body.Children.Add(Make.Text("Space plays and pauses, the arrow keys step one candle. Studies show only what was known at that candle.", "KReason"));

        _timer.Tick += (_, _) => Change(r => r.Tick());
        PreviewKeyDown += OnKey;
        Steps(true);
        _ = LoadAsync();
    }

    private static StackPanel Labelled(string words, FrameworkElement what) => Make.Line(6, Make.Text(words, "KReason"), what);

    private void Leave() => DesktopSession.Go(_for!.Back);

    private Button Show()
    {
        CheckBox Tick(string words, bool on, Action<bool> set)
        {
            var b = new CheckBox { Content = words, IsChecked = on };
            b.Click += (_, _) => { set(b.IsChecked == true); Draw(); };
            return b;
        }
        var body = Make.Stack(4, Tick("Moving averages (20 and 50)", _averages, v => _averages = v), Tick("VWAP", _vwap, v => _vwap = v), Tick("Market structure", _marks, v => _marks = v),
            Make.Text("Market structure marks what explains this trade. BOS: price broke the last high or low, so the trend went on. CHoCH: it broke the other way, so the other side took control. Liquidity: highs or lows at one price, where stops collect. Sweep: price ran through them and came back. Support and resistance: the nearest levels below and above. ▲ is up, ▼ is down.", "KReason"));
        body.MaxWidth = 320;
        var b = new Button { Content = "What to show", Flyout = new Flyout { Content = body, Placement = FlyoutPlacementMode.BottomEdgeAlignedRight } };
        AutomationProperties.SetName(b, "What to show");
        return b;
    }

    protected override void Shown()
    {
        if (_for is null) return;
        XamlRoot.Changed += OnSize;
        Fit();
        _play.Focus(FocusState.Programmatic);
    }

    protected override void Gone()
    {
        _version++;
        _timer.Stop();
        if (XamlRoot is { } root) root.Changed -= OnSize;
    }

    protected override void Live() { if (_replay is not null) Marks(); }

    private void OnSize(XamlRoot sender, XamlRootChangedEventArgs args) => Fit();
    /// <summary>The chart takes the height the rest leaves it, so the controls stay in view.</summary>
    private void Fit() => _chart.Height = Math.Clamp(XamlRoot.Size.Height - 525, 150, 900); // Short enough that the controls stay in sight.

    private void LetGo()
    {
        if (_replay is null || !_follow) return;
        _follow = false;
        _centre.Visibility = Visibility.Visible;
    }

    private void OnKey(object sender, KeyRoutedEventArgs e)
    {
        if (_replay is null) return;
        // A control in use keeps its own keys: Space on a button presses that button.
        var at = FocusManager.GetFocusedElement(XamlRoot);
        if (at is Slider or ComboBox or ComboBoxItem or CheckBox or TextBox) return;
        Func<Replay, Replay>? act = e.Key switch
        {
            global::Windows.System.VirtualKey.Space when at is not ButtonBase => r => r.Toggle(),
            global::Windows.System.VirtualKey.Left => r => r.Step(-1),
            global::Windows.System.VirtualKey.Right => r => r.Step(1),
            _ => null,
        };
        if (act is null) return;
        e.Handled = true;
        Move(act);
    }

    private async Task LoadAsync()
    {
        var version = ++_version;
        var (t, on) = (_for!.Trade, _for.On);
        _timer.Stop();
        _replay = null;
        _follow = true;
        _centre.Visibility = Visibility.Collapsed;
        _notes.Text = _said.Text = "";
        _lesson.Children.Clear();
        _lessonShown = false;
        Enable(false);
        Over("Loading prices. Broker history can take up to half a minute.");
        var window = ReviewWindow.Of(_timeframe, t.OpenTime, t.CloseTime);
        try
        {
            var signal = SignalAsync();
            var bars = ReviewCandles.Clean(await BarsAsync(t, on, window), window.Before);
            if (version != _version) return;
            if (bars.Count == 0) throw new InvalidOperationException("No prices for this market at that time.");
            var marks = await signal is { } sent ? t.Marks.Prepend(new TradeMark(MarkKind.Signal, sent, null, 0)).ToList() : t.Marks;
            var placed = ReviewCandles.Place(marks, bars, window.Seconds);
            var (entry, exit) = (placed.FirstOrDefault(p => p.Mark.Kind == MarkKind.Entry)?.Index, placed.LastOrDefault(p => p.Mark.Kind == MarkKind.Exit)?.Index);
            var structure = entry is { } i ? await Task.Run(() => StudyEngine.Review(bars, t, i, exit, _digits)) : null;
            if (version != _version) return;
            (_bars, _placed, _entry, _exit, _structure, _window) = (bars, placed, entry, exit, structure, window);
            _learnt = t.Exit is null ? null : Lesson.Of(bars, t, entry, exit, structure?.Events ?? Array.Empty<StructureEvent>(), _digits);
            _steps = entry is { } e ? ReviewCandles.Steps(e, exit, bars.Count) : new();
            _replay = Replay.Over(bars, window.From).At(_speed is { SelectedIndex: >= 0 } s ? Replay.Speeds[s.SelectedIndex] : 1);
        }
        catch (Exception e)
        {
            if (version != _version) return;
            Over($"▲ Prices are not available. {Make.Problem(e)}", retry: true);
            return;
        }
        Over("");
        var notes = new List<string>();
        if (_window.Truncated) notes.Add($"This trade is longer than {_timeframe} history allows. Choose longer candles to see its start.");
        else if (_entry is null) notes.Add("The candles from when this trade was opened are no longer kept, so its parts cannot be marked.");
        if (_structure?.Problem is { } problem) notes.Add(problem);
        _notes.Text = string.Join(" ", notes);
        _notes.Visibility = notes.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        Enable(true);
        _setting = true;
        _slider.Maximum = Math.Max(2, _bars.Count);
        _setting = false;
        _chart.SetBars(_bars, _digits, _window.Seconds, freshView: true);
        Steps(false);
        Draw();
    }

    private static async Task<List<Bar>> BarsAsync(TradeReview t, Trading? on, ReviewWindow w)
    {
        if (on is null) return await Hub.BarsAsync(EngineSnapshot.Plain(t.Symbol), w.Timeframe, w.Count, w.Before);
        var a = await Account.AskAsync(on, HttpMethod.Get, $"/bars?symbol={Uri.EscapeDataString(t.Symbol)}&tf={w.Timeframe}&count={w.Count}&before={w.Before}");
        if (a.Status != 200) throw new InvalidOperationException(EngineWords.Refusal(a));
        return PublicFeedParser.ParseBars(a.Body);
    }

    /// <summary>When the message behind the trade was sent. The engine keeps only so many, so not finding it only leaves the mark out.</summary>
    private async Task<long?> SignalAsync()
    {
        if (_for is not { On: { } on } asked || !TradeReview.NamesMessage(asked.Comment)) return null;
        try { return TradeReview.SignalTime(asked.Comment, await CoreAsync(HttpMethod.Get, "/signals/history", on: on)); }
        catch (Exception) { return null; }
    }

    private void Over(string words, bool retry = false)
    {
        _over.Text = words;
        _overBox.Visibility = words.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        Ui.Free(_over);
        _overBox.Child = retry ? Make.Stack(8, _over, Make.Wrapped(Make.Button("Try again", () => _ = LoadAsync()))) : _over;
        _chart.Opacity = words.Length > 0 ? 0 : 1;
    }

    private void Enable(bool on)
    {
        foreach (var c in new Control[] { _play, _backOne, _onOne, _slider, _speed! }) c.IsEnabled = on;
        if (!on) { _now.Text = ""; Steps(true); }
    }

    private void Steps(bool waiting)
    {
        _stepRow.Children.Clear();
        if (waiting)
        {
            foreach (var w in new[] { "Before", "Entry", _for!.Trade.Exit is null ? "Now" : "Exit", "After" }.Take(_for.Trade.Exit is null ? 3 : 4))
            {
                var b = Make.Chip(w, false, () => { });
                b.IsEnabled = false;
                _stepRow.Children.Add(b);
            }
            return;
        }
        var at = ReviewCandles.StepAt(_steps, _replay!.Cursor);
        foreach (var s in _steps) _stepRow.Children.Add(Make.Chip(s.Label, s == at, () => Move(r => r.Pause().Scrub(s.Cursor))));
    }

    /// <summary>A move made by hand: the chart goes back to the trade.</summary>
    private void Move(Func<Replay, Replay> act)
    {
        _follow = true;
        Change(act);
    }

    private void Change(Func<Replay, Replay> act)
    {
        if (_replay is not { } was) return;
        _replay = act(was);
        _timer.Interval = TimeSpan.FromMilliseconds(_replay.IntervalMs);
        if (_replay.Playing != _timer.IsEnabled) { if (_replay.Playing) _timer.Start(); else _timer.Stop(); }
        // What the newest candle made known is said as it arrives, and stays until something else does.
        if (_replay.Cursor == was.Cursor + 1) { if (_marks && _structure?.Arrived(_replay.Cursor) is { Length: > 0 } said) _said.Text = said; }
        else if (_replay.Cursor != was.Cursor) _said.Text = "";
        Draw(was.Cursor != _replay.Cursor);
    }

    private void Draw(bool moved = true)
    {
        if (_replay is not { } r) return;
        _play.Content = r.Playing ? "❚❚ Pause" : "▶ Play";
        AutomationProperties.SetName(_play, r.Playing ? "Pause" : "Play");
        _setting = true;
        _slider.Value = r.Cursor;
        _setting = false;
        _now.Text = Utc(_bars[r.Cursor - 1].Time);
        AutomationProperties.SetHelpText(_slider, _now.Text);
        _centre.Visibility = _follow ? Visibility.Collapsed : Visibility.Visible;
        var at = ReviewCandles.StepAt(_steps, r.Cursor);
        for (var i = 0; i < _steps.Count && i < _stepRow.Children.Count; i++)
            if (_stepRow.Children[i] is ToggleButtonEx chip) (chip.IsChecked, chip.Content) = (_steps[i] == at, (_steps[i] == at ? "✓ " : "") + _steps[i].Label);
        if (moved) _chart.SetBars(_bars.Take(r.Cursor).ToList(), _digits, _window!.Seconds, freshView: false);
        Marks();
        if (_follow)
        {
            var (from, to) = ReviewCandles.Frame(r.Cursor, r.Total, _entry, _exit);
            _chart.Frame(from, to);
        }
        Teach(at);
    }

    private void Marks()
    {
        var (r, t) = (_replay!, _for!.Trade);
        _chart.SetView(new ChartView { Levels = false, Volume = "off", Ema20 = _averages, Ema50 = _averages, Vwap = _vwap });
        _chart.SetScripts(ReplayMarks.Draw(_bars, r.Cursor, t, _placed, _marks ? _structure : null, _digits, Make.Colours(this)));
        _chart.SetLines(ReplayMarks.Lines(t, _entry is { } i && r.Cursor > i), fit: true);
    }

    /// <summary>What the trade teaches, once it is over and nothing is moving.</summary>
    private void Teach(ReviewStep? at)
    {
        var show = _learnt is not null && at?.Id is "exit" or "after" && !_replay!.Playing;
        if (show == _lessonShown) return;
        _lessonShown = show;
        _lesson.Children.Clear();
        if (!show || _learnt is not { } l) return;
        string P(double v) => PriceAxis.FormatPrice(v, _digits);
        var more = Make.Stack(8, Make.Text(l.More));
        if (l.Others.Count > 0)
        {
            more.Children.Add(Make.Heading("Other set-ups in this window"));
            foreach (var o in l.Others)
                more.Children.Add(Make.Row(o.Label, $"At {P(o.Price)}, {Utc(o.Time)}. It ran {P(o.Ran)}.", Make.Button("Show", () => Move(r => r.Pause().Scrub(o.Index + 1)), $"Show {o.Label} at {Utc(o.Time)}")));
        }
        var head = Make.Text(l.Words, "KRowTitle");
        head.Margin = new Thickness(0, 10, 0, 10);
        var box = new Expander { Header = head, Content = more, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(box, "What this trade shows: " + l.Words);
        _lesson.Children.Add(box);
    }

    private static string Utc(long seconds) => DateTimeOffset.FromUnixTimeSeconds(seconds).ToString("d MMM yyyy, HH:mm", System.Globalization.CultureInfo.InvariantCulture) + " UTC";
}
