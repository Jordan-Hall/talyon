using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>
/// The candle chart, drawn natively to look and read like the Android chart:
/// candles in the profit and loss colours, a grid with price labels on round
/// steps and the market's digits, a dashed current-price line with its tag and
/// candle countdown, and the previous day's high and low as tagged lines.
///
/// Drag to scroll back, turn the wheel to zoom, double-click to return to the
/// latest candle. Drag either scale to stretch it. Lines, drawings and studies
/// that can move are dragged where they are. What is drawn is worked out by <see cref="ChartScene"/>
/// (plain, tested code); this control paints it and places the text.
/// </summary>
public sealed class PriceChart : Grid
{
    private const double AxisFontSize = 12;
    private static readonly FontFamily AxisFont = new("Segoe UI Variable Text, Segoe UI");

    private readonly Image _image = new() { Stretch = Stretch.Fill };
    private readonly Canvas _overlay = new();
    private readonly List<TextBlock> _labels = new();
    private readonly List<Border> _pills = new();
    private readonly TextBlock _tagPrice = TagText();
    private readonly TextBlock _tagCountdown = TagText();
    private readonly Line _crossH = CrosshairLine();
    private readonly Line _crossV = CrosshairLine();
    private readonly Border _crossPrice = new() { Padding = new Thickness(5, 1, 5, 2), Visibility = Visibility.Collapsed };
    private readonly Border _crossTime = new() { Padding = new Thickness(6, 1, 6, 2), Visibility = Visibility.Collapsed };
    private readonly Dictionary<string, double> _textWidths = new();
    private readonly TextBlock _measure = new() { FontSize = AxisFontSize, FontFamily = AxisFont };
    private readonly RectangleGeometry _clip = new();

    private IReadOnlyList<Bar> _bars = Array.Empty<Bar>();
    private int _digits = 2;
    private long _timeframeSeconds = 900;
    private double _lastPrice;
    private DayLevels? _levels;
    private ChartColours _colours = ChartColours.For(true, ChartPalette.Standard);
    private ChartScene? _scene;
    private uint[] _pixels = Array.Empty<uint>();
    private WriteableBitmap? _bitmap;
    private double _lineHeight = 16;
    private bool _redrawQueued;
    private bool _freshViewPending;
    private bool _dragging;
    private Point? _pointer;
    private ChartView _view = new();
    private DrawingSet _drawings = new();
    private IReadOnlyList<Bar> _compareBars = Array.Empty<Bar>();
    private DrawingKind? _tool;
    private Drawing? _draft;
    private Drawing? _selected;
    private Drawing? _moved;
    private IReadOnlyList<ChartLine> _lines = Array.Empty<ChartLine>();
    private bool _fit;
    private Quote? _quote;
    private string _pickedBox = "";
    private Action<double>? _pickPrice;
    private InputSystemCursorShape? _cursor;
    private readonly Ellipse _endA = EndMark();
    private readonly Ellipse _endB = EndMark();
    private bool _replaying;
    private List<DrawnStudy> _studies = new();
    private bool _studiesStale = true;
    private Bar _studiesEnd;
    private long _studiesAt;

    public PriceChart()
    {
        Children.Add(_image);
        Children.Add(_overlay);
        _overlay.Clip = _clip;
        _overlay.Children.Add(_tagPrice);
        _overlay.Children.Add(_tagCountdown);
        _overlay.Children.Add(_endA);
        _overlay.Children.Add(_endB);
        _overlay.Children.Add(_crossH);
        _overlay.Children.Add(_crossV);
        _crossPrice.Child = new TextBlock { FontSize = AxisFontSize, FontFamily = AxisFont };
        _crossTime.Child = new TextBlock { FontSize = AxisFontSize, FontFamily = AxisFont };
        _overlay.Children.Add(_crossPrice);
        _overlay.Children.Add(_crossTime);
        // A ground under the bitmap, so the pointer is seen everywhere on the chart.
        Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent);

        Loaded += (_, _) =>
        {
            DesktopSession.AppearanceChanged += OnAppearanceChanged;
            UpdateColours();
        };
        Unloaded += (_, _) => DesktopSession.AppearanceChanged -= OnAppearanceChanged;
        ActualThemeChanged += (_, _) => UpdateColours();
        SizeChanged += (_, e) =>
        {
            _clip.Rect = new global::Windows.Foundation.Rect(0, 0, e.NewSize.Width, e.NewSize.Height);
            if (_freshViewPending)
            {
                _freshViewPending = false;
                Viewport.Reset(_bars.Count, PlotWidthGuess());
            }
            else if (Viewport.FollowLatest)
            {
                Viewport.GoToLatest(_bars.Count);
            }
            Redraw();
        };
        PointerPressed += OnPointerPressed;
        PointerMoved += OnPointerMoved;
        PointerReleased += OnPointerReleased;
        PointerCaptureLost += (_, _) => LetGo();
        PointerExited += (_, _) =>
        {
            _pointer = null;
            UpdateCrosshair();
        };
        PointerWheelChanged += OnPointerWheelChanged;
        DoubleTapped += OnDoubleTapped;
        KeyDown += OnKeyDown;
        IsTabStop = true;
        UseSystemFocusVisuals = true;
    }

    /// <summary>The drawing in hand was finished, or a drawing was picked or let go.</summary>
    public event Action? DrawingChanged;

    /// <summary>A place was pressed for words, which are still to be written.</summary>
    internal event Action<Drawing>? WordsWanted;

    /// <summary>The picked drawing with other words.</summary>
    internal void Reword(string words)
    {
        if (_selected is { } picked) Change(picked, picked with { Words = words });
    }

    public Drawing? Selected => _selected;

    /// <summary>The drawing tool in hand; null moves the chart.</summary>
    public DrawingKind? Tool
    {
        get => _tool;
        set
        {
            _tool = value;
            _draft = null;
            _selected = null;
            _pickPrice = null;
            SetCursor(value is null ? null : InputSystemCursorShape.Cross);
            Invalidate();
        }
    }

    public void SetView(ChartView view)
    {
        if (view.Studies != _view.Studies || view.Settings != _view.Settings) _studiesStale = true;
        // While a study is being dragged, where the pointer has it wins.
        _view = _hold is { Kind: "box" } h ? (h.Hit.Key == "volume" ? view with { VolumeBox = BoxOf("volume") } : view.Place(h.Hit.Key, BoxOf(h.Hit.Key))) : view;
        if (_pickedBox.Length > 0 && !(_pickedBox == "volume" ? view.Volume == "bottom" : view.StudyBoxes.ContainsKey(_pickedBox))) _pickedBox = "";
        Invalidate();
    }

    public void SetCompare(IReadOnlyList<Bar> bars)
    {
        _compareBars = bars;
        Invalidate();
    }

    private IReadOnlyList<PriceRange> _ranges = Array.Empty<PriceRange>();

    public void SetRanges(IReadOnlyList<PriceRange> ranges)
    {
        _ranges = ranges;
        Invalidate();
    }

    public void SetDrawings(DrawingSet drawings)
    {
        _drawings = drawings;
        _draft = null;
        _selected = null;
        Invalidate();
    }

    /// <summary>While replaying, the chart ends at the replayed candle: no live price, no countdown.</summary>
    public bool Replaying
    {
        set
        {
            _replaying = value;
            _studiesStale = true;
            Invalidate();
        }
    }

    /// <summary>The candle in the middle of the view, where a replay starts.</summary>
    public int MiddleIndex => (int)Math.Clamp(Viewport.FirstVisible + Viewport.BarsVisible / 2, 0, Math.Max(0, _bars.Count - 1));

    /// <summary>Removes the picked drawing.</summary>
    public void DeleteSelected()
    {
        if (_selected is not { } picked) return;
        _selected = null;
        _moved = null;
        _drawings.Remove(picked);
        DrawingChanged?.Invoke();
        Invalidate();
    }

    /// <summary>Puts down the tool, the half-made drawing and the pick.</summary>
    public void CancelDrawing()
    {
        Tool = null;
        DrawingChanged?.Invoke();
    }

    private (long Time, double Price) AnchorAt(double x, double y)
    {
        var scene = _scene!;
        x = Math.Clamp(x, 0, scene.PlotWidth);
        y = Math.Clamp(y, 0, scene.PlotHeight);
        return (ChartDrawings.TimeAt(_bars, Viewport.IndexAt(x, scene.PlotWidth) - 0.5, _timeframeSeconds), Math.Max(1e-9, scene.PriceOf(y)));
    }

    private double XOfTime(long time) =>
        Viewport.XOf(ChartDrawings.IndexOf(_bars, time, _timeframeSeconds) + 0.5, _scene!.PlotWidth);

    public ChartViewport Viewport { get; } = new();

    /// <summary>True while the chart scrolls along with new candles.</summary>
    public bool FollowLatest => Viewport.FollowLatest;

    /// <summary>The chart started or stopped following the latest candle.</summary>
    public event Action? FollowLatestChanged;

    /// <summary>
    /// New candles for the chart. <paramref name="freshView"/> shows the latest
    /// candles at the opening zoom (a new market or timeframe); otherwise the
    /// view stays where the user left it.
    /// </summary>
    public void SetBars(IReadOnlyList<Bar> bars, int digits, long timeframeSeconds, bool freshView)
    {
        _bars = bars;
        _studiesStale = true;
        _digits = digits;
        _timeframeSeconds = timeframeSeconds;
        var wasFollowing = Viewport.FollowLatest;
        if (freshView)
        {
            // Before the chart has a size, the opening zoom waits for it.
            _freshViewPending = ActualWidth < 2;
            Viewport.Reset(bars.Count, PlotWidthGuess());
        }
        else
        {
            Viewport.OnBarsChanged(bars.Count);
        }
        if (wasFollowing != Viewport.FollowLatest) FollowLatestChanged?.Invoke();
        Invalidate();
        BarsChanged?.Invoke();
    }

    /// <summary>The candles being shown, up to where a replay has got to.</summary>
    internal IReadOnlyList<Bar> Bars => _bars;

    /// <summary>Other candles are shown.</summary>
    internal event Action? BarsChanged;

    private IReadOnlyList<DrawnStudy> _scripts = Array.Empty<DrawnStudy>();

    /// <summary>What the scripts on this chart draw, worked out by the pane it is in.</summary>
    internal void SetScripts(IReadOnlyList<DrawnStudy> scripts)
    {
        _scripts = scripts;
        Invalidate();
    }

    /// <summary>The live price for the current-price line, or 0 to use the last close.</summary>
    public void SetLastPrice(double price, Quote? quote = null)
    {
        _lastPrice = price;
        _quote = quote;
        Viewport.OnBarsChanged(_bars.Count);
        Invalidate();
    }

    public void SetLevels(DayLevels? levels)
    {
        _levels = levels;
        Invalidate();
    }

    public void GoToLatest()
    {
        var was = Viewport.FollowLatest;
        Viewport.GoToLatest(_bars.Count);
        if (!was) FollowLatestChanged?.Invoke();
        Redraw();
    }

    /// <summary>Shows these candles and stays there, whatever size the chart gets.</summary>
    internal void Frame(double from, double to)
    {
        var was = Viewport.FollowLatest;
        _freshViewPending = false;
        Viewport.FitPrices();
        Viewport.Show(from, to);
        if (was) FollowLatestChanged?.Invoke();
        Invalidate();
    }

    /// <summary>Redraws soon. Many changes in a row (a burst of live prices) become one redraw.</summary>
    public void Invalidate()
    {
        if (_redrawQueued) return;
        _redrawQueued = true;
        if (!DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, Redraw)) _redrawQueued = false;
    }

    private double PlotWidthGuess() => Math.Max(200, ActualWidth - (_scene?.PriceAxisWidth ?? 80));

    private void OnAppearanceChanged() => UpdateColours();

    private void UpdateColours()
    {
        _colours = ChartColours.For(ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
        _measure.FontSize = AxisFontSize;
        _measure.Text = "0";
        _measure.Measure(new global::Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
        if (_measure.DesiredSize.Height > 0) _lineHeight = _measure.DesiredSize.Height;
        var cross = Ui.Brush(_colours.Crosshair);
        _crossH.Stroke = cross;
        _crossV.Stroke = cross;
        _crossPrice.Background = cross;
        _crossTime.Background = cross;
        ((TextBlock)_crossPrice.Child).Foreground = Ui.Brush(_colours.OnCrosshair);
        ((TextBlock)_crossTime.Child).Foreground = Ui.Brush(_colours.OnCrosshair);
        _tagPrice.Foreground = Ui.Brush(_colours.OnLastPrice);
        _tagCountdown.Foreground = Ui.Brush(_colours.OnLastPrice);
        Redraw();
    }

    private double MeasureText(string text)
    {
        if (_textWidths.TryGetValue(text, out var known)) return known;
        _measure.Text = text;
        _measure.Measure(new global::Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
        var width = _measure.DesiredSize.Width;
        if (_textWidths.Count > 4000) _textWidths.Clear();
        _textWidths[text] = width;
        return width;
    }

    private void Redraw()
    {
        _redrawQueued = false;
        var width = ActualWidth;
        var height = ActualHeight;
        if (width < 2 || height < 2 || XamlRoot is null) return;

        var scene = ChartScene.Build(new ChartSceneInput
        {
            Bars = _bars,
            Viewport = Viewport,
            Width = width,
            Height = height,
            Digits = _digits,
            TimeframeSeconds = _timeframeSeconds,
            LastPrice = _replaying ? 0 : _lastPrice,
            // The day levels are today's: during a replay they would show what had not happened yet.
            Levels = _replaying ? null : _levels,
            View = _view,
            Drawings = DrawingsToShow(),
            CompareBars = _compareBars,
            Ranges = _replaying ? Array.Empty<PriceRange>() : _ranges,
            Studies = _scripts.Count == 0 ? StudiesNow() : StudiesNow().Concat(_scripts).ToList(),
            // What is open now was not open then: a replay shows none of it.
            FitLines = _fit,
            Lines = _replaying ? Array.Empty<ChartLine>() : LinesToShow(),
            Quote = _replaying ? null : _quote,
            PickedBox = _pickedBox,
            Colours = _colours,
            FontSize = AxisFontSize,
            Measure = MeasureText,
            NowUnix = DateTimeOffset.UtcNow.ToUnixTimeSeconds(),
        });
        _scene = scene;

        Paint(scene, width, height);
        PlaceText(scene);
        MarkEnds(scene);
        UpdateCrosshair();
        AutomationProperties.SetName(this, scene.LastTag is { } tag ? $"Candle chart. Last price {tag.Price}." : "Candle chart.");
    }

    /// <summary>The studies for the candles on the chart. Other candles draw them anew; the forming one moving, at most twice a second.</summary>
    private IReadOnlyList<DrawnStudy> StudiesNow()
    {
        if (_view.Studies.Length == 0 || _bars.Count == 0) return Array.Empty<DrawnStudy>();
        var moved = _bars[^1] != _studiesEnd && Environment.TickCount64 - _studiesAt >= 500;
        if (!_studiesStale && !moved) return _studies;
        _studiesStale = false;
        _studiesEnd = _bars[^1];
        _studiesAt = Environment.TickCount64;
        return _studies = StudyEngine.Draw(_bars, _view.StudyKeys, _view.StudySet);
    }

    private IReadOnlyList<Drawing> _copied = Array.Empty<Drawing>();

    /// <summary>Drawings copied from other members: under the member's own, and not theirs to move.</summary>
    internal void SetCopied(IReadOnlyList<Drawing> drawings)
    {
        _copied = drawings;
        Invalidate();
    }

    private IReadOnlyList<Drawing> DrawingsToShow() => _copied.Count == 0 ? OwnDrawings() : _copied.Concat(OwnDrawings()).ToList();

    private IReadOnlyList<Drawing> OwnDrawings() =>
        _draft is { } draft ? new List<Drawing>(_drawings.Items) { draft }
        : _moved is { } moved ? _drawings.Items.Select(d => ReferenceEquals(d, _hold?.Drawing) ? moved : d).ToList() : _drawings.Items;

    private static Ellipse EndMark() => new() { Width = 9, Height = 9, StrokeThickness = 2, IsHitTestVisible = false, Visibility = Visibility.Collapsed };

    /// <summary>Round marks on the ends of the picked drawing: what to drag.</summary>
    private void MarkEnds(ChartScene scene)
    {
        var picked = scene.HasPrices && _view.Shows("drawings") ? _moved ?? _selected : null;
        foreach (var (mark, first) in new[] { (_endA, true), (_endB, false) })
        {
            var show = picked is not null && (first || !picked.OnePoint);
            if (show)
            {
                var x = picked!.Kind == DrawingKind.Horizontal ? scene.PlotWidth / 2 : XOfTime(first ? picked.Time1 : picked.Time2);
                var y = scene.YOf(first ? picked.Price1 : picked.Price2);
                show = x >= 0 && x <= scene.PlotWidth && y >= 0 && y <= scene.PlotHeight;
                mark.Fill = Ui.Brush(_colours.Background);
                mark.Stroke = Ui.Brush(_colours.LastPrice);
                Canvas.SetLeft(mark, x - 4.5);
                Canvas.SetTop(mark, y - 4.5);
            }
            mark.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        }
    }

    private void Paint(ChartScene scene, double width, double height)
    {
        var scale = XamlRoot.RasterizationScale;
        var pw = Math.Max(1, (int)Math.Round(width * scale));
        var ph = Math.Max(1, (int)Math.Round(height * scale));
        if (_pixels.Length < pw * ph) _pixels = new uint[pw * ph];
        ChartRaster.Paint(scene.Rects, _pixels, pw, ph, scale);
        if (_bitmap is null || _bitmap.PixelWidth != pw || _bitmap.PixelHeight != ph)
        {
            _bitmap = new WriteableBitmap(pw, ph);
            _image.Source = _bitmap;
        }
        // 0xAARRGGBB in memory is B, G, R, A: the bitmap's own layout. Every pixel is opaque.
        using (var stream = _bitmap.PixelBuffer.AsStream())
        {
            stream.Write(MemoryMarshal.AsBytes(_pixels.AsSpan(0, pw * ph)));
        }
        _bitmap.Invalidate();
    }

    private void PlaceText(ChartScene scene)
    {
        var axisBrush = Ui.Brush(_colours.AxisText);
        for (var i = 0; i < scene.Texts.Count; i++)
        {
            if (i == _labels.Count)
            {
                var created = new TextBlock { FontSize = AxisFontSize, FontFamily = AxisFont, IsHitTestVisible = false };
                _labels.Add(created);
                _overlay.Children.Insert(0, created);
            }
            var label = _labels[i];
            var text = scene.Texts[i];
            label.Text = text.Text;
            label.Foreground = axisBrush;
            label.Visibility = Visibility.Visible;
            Canvas.SetLeft(label, text.X);
            Canvas.SetTop(label, text.Y - _lineHeight / 2);
        }
        for (var i = scene.Texts.Count; i < _labels.Count; i++) _labels[i].Visibility = Visibility.Collapsed;

        for (var i = 0; i < scene.Pills.Count; i++)
        {
            if (i == _pills.Count)
            {
                var created = NewPill();
                _pills.Add(created);
                _overlay.Children.Insert(0, created);
            }
            var pill = scene.Pills[i];
            var border = _pills[i];
            var accent = Argb.WithAlpha(pill.Accent, pill.Taken ? 0.4 : 0.9);
            var grid = (Grid)border.Child;
            ((Border)grid.Children[0]).Background = Ui.Brush(accent);
            var textBlock = (TextBlock)grid.Children[1];
            textBlock.Text = pill.Text;
            textBlock.Foreground = Ui.Brush(pill.Taken ? Argb.WithAlpha(_colours.LevelPillText, 0.7) : _colours.LevelPillText);
            border.Background = Ui.Brush(_colours.LevelPill);
            border.BorderBrush = Ui.Brush(Argb.WithAlpha(pill.Accent, pill.Taken ? 0.3 : 0.55));
            border.Visibility = Visibility.Visible;
            var pillWidth = 1 + 3 + 7 + MeasureText(pill.Text) + 7 + 1;
            var pillHeight = _lineHeight + 6;
            Canvas.SetLeft(border, Math.Max(4, pill.Right - pillWidth));
            Canvas.SetTop(border, pill.Y - pillHeight / 2);
        }
        for (var i = scene.Pills.Count; i < _pills.Count; i++) _pills[i].Visibility = Visibility.Collapsed;

        if (scene.LastTag is { } tag)
        {
            _tagPrice.Text = tag.Price;
            _tagPrice.Visibility = Visibility.Visible;
            Canvas.SetLeft(_tagPrice, scene.PlotWidth + 5);
            Canvas.SetTop(_tagPrice, tag.Y - _lineHeight / 2);
            if (tag.Countdown is { } countdown)
            {
                _tagCountdown.Text = countdown;
                _tagCountdown.Visibility = Visibility.Visible;
                Canvas.SetLeft(_tagCountdown, scene.PlotWidth + 5);
                Canvas.SetTop(_tagCountdown, tag.Y + AxisFontSize * 1.15 - _lineHeight / 2);
            }
            else
            {
                _tagCountdown.Visibility = Visibility.Collapsed;
            }
        }
        else
        {
            _tagPrice.Visibility = Visibility.Collapsed;
            _tagCountdown.Visibility = Visibility.Collapsed;
        }
    }

    private Border NewPill()
    {
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(3) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.Children.Add(new Border { CornerRadius = new CornerRadius(5, 0, 0, 5) });
        var text = new TextBlock { FontSize = AxisFontSize, FontFamily = AxisFont, Margin = new Thickness(7, 2, 7, 2), VerticalAlignment = VerticalAlignment.Center };
        Grid.SetColumn(text, 1);
        grid.Children.Add(text);
        return new Border { CornerRadius = new CornerRadius(6), BorderThickness = new Thickness(1), Child = grid, IsHitTestVisible = false };
    }

    private static TextBlock TagText() => new()
    {
        FontSize = AxisFontSize,
        FontFamily = AxisFont,
        FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
        IsHitTestVisible = false,
        Visibility = Visibility.Collapsed,
    };

    private static Line CrosshairLine() => new()
    {
        StrokeThickness = 1,
        StrokeDashArray = new DoubleCollection { 4, 4 },
        IsHitTestVisible = false,
        Visibility = Visibility.Collapsed,
    };

    /// <summary>The crosshair: dashed lines through the pointer, its price in the price strip and its candle's time below.</summary>
    private void UpdateCrosshair()
    {
        var scene = _scene;
        var show = scene is not null && scene.HasPrices && !_dragging && _view.Shows("crosshair") && _pointer is { } at
                   && at.X >= 0 && at.X <= scene.PlotWidth && at.Y >= 0 && at.Y <= scene.PlotHeight;
        var visibility = show ? Visibility.Visible : Visibility.Collapsed;
        _crossH.Visibility = visibility;
        _crossV.Visibility = visibility;
        _crossPrice.Visibility = visibility;
        _crossTime.Visibility = Visibility.Collapsed;
        if (!show) return;

        var p = _pointer!.Value;
        var y = Math.Round(p.Y) + 0.5;
        // The upright line sits on the middle of the candle under the pointer.
        var barWidth = Viewport.BarWidth(scene!.PlotWidth);
        var index = (int)Math.Floor(Viewport.IndexAt(p.X, scene.PlotWidth));
        var x = Math.Floor(Viewport.XOf(index, scene.PlotWidth) + barWidth / 2) + 0.5;
        _crossH.X1 = 0;
        _crossH.X2 = scene.PlotWidth;
        _crossH.Y1 = _crossH.Y2 = y;
        _crossV.Y1 = 0;
        _crossV.Y2 = scene.AxisTop;
        _crossV.X1 = _crossV.X2 = x;

        ((TextBlock)_crossPrice.Child).Text = PriceAxis.FormatPrice(scene.PriceOf(p.Y), _digits);
        Canvas.SetLeft(_crossPrice, scene.PlotWidth + 1);
        Canvas.SetTop(_crossPrice, y - (_lineHeight + 3) / 2);

        if (index >= 0 && index < _bars.Count)
        {
            var when = DateTimeOffset.FromUnixTimeSeconds(_bars[index].Time).ToLocalTime();
            var text = when.ToString(_timeframeSeconds >= 86_400 ? "d MMM yyyy" : "d MMM HH:mm", CultureInfo.InvariantCulture);
            ((TextBlock)_crossTime.Child).Text = text;
            var width = MeasureText(text) + 12;
            _crossTime.Visibility = Visibility.Visible;
            Canvas.SetLeft(_crossTime, Math.Clamp(x - width / 2, 0, Math.Max(0, scene.PlotWidth - width)));
            Canvas.SetTop(_crossTime, scene.AxisTop + 1);
        }
    }

    // ── What the pointer holds ──────────────────────────────────────────────

    /// <summary>What a press took hold of, until it is let go.</summary>
    /// <param name="Kind">"pan", "price", "time", "line", "box" or "drawing".</param>
    private sealed record Hold(string Kind, double X, double Y)
    {
        public ChartHit Hit { get; init; } = new("plot");
        public double Price { get; init; }
        public ChartBox Box { get; init; }
        public Drawing? Drawing { get; init; }
        /// <summary>For a drawing: "first", "second", or "" for all of it.</summary>
        public string End { get; init; } = "";
        public bool Moved { get; init; }
    }

    private Hold? _hold;

    private void OnPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        var point = e.GetCurrentPoint(this);
        if (point.PointerDeviceType == PointerDeviceType.Mouse && !point.Properties.IsLeftButtonPressed) return;
        Focus(FocusState.Pointer);
        var (x, y) = (point.Position.X, point.Position.Y);
        if (_scene is not { HasPrices: true } scene || _bars.Count == 0) return;
        var hit = scene.Hit(x, y, _pickedBox);
        if (_tool is { } tool && x <= scene.PlotWidth && y <= scene.PlotHeight)
        {
            var (time, price) = AnchorAt(x, y);
            _draft = new Drawing(tool, time, price, time, price);
            CapturePointer(e.Pointer);
            Redraw();
            return;
        }
        if (_pickPrice is { } pick && x <= scene.PlotWidth && y <= scene.PlotHeight)
        {
            PickPrice = null;
            pick(Rounded(scene.PriceOf(y)));
            return;
        }
        var hold = new Hold(hit.Kind == "plot" ? "pan" : hit.Kind, x, y) { Hit = hit };
        if (hit.Kind == "line")
        {
            // The lines may have changed since the last frame was drawn.
            if (_lines.FirstOrDefault(l => l.Id == hit.Key && l.Part == hit.Part) is not { } line) return;
            hold = hold with { Price = line.Price };
        }
        if (hit.Kind == "box") hold = hold with { Box = BoxOf(hit.Key) };
        if (hit.Kind != "box") PickBox("");
        else if (hit.Key != _pickedBox) PickBox(hit.Key);
        if (hit.Kind == "plot" && y <= scene.PlotHeight)
        {
            var picked = _view.Shows("drawings") ? ChartDrawings.At(_drawings.Items, XOfTime, scene.YOf, x, y) : null;
            if (picked is not null)
            {
                bool Near(long t, double p) => Math.Abs(XOfTime(t) - x) <= 9 && Math.Abs(scene.YOf(p) - y) <= 9;
                hold = hold with
                {
                    Kind = "drawing", Drawing = picked,
                    End = picked.OnePoint ? "" : Near(picked.Time1, picked.Price1) ? "first" : Near(picked.Time2, picked.Price2) ? "second" : "",
                };
            }
            if (!ReferenceEquals(picked, _selected))
            {
                _selected = picked;
                DrawingChanged?.Invoke();
            }
        }
        _hold = hold;
        _dragging = true;
        CapturePointer(e.Pointer);
        SetCursor(hold.Kind == "pan" ? InputSystemCursorShape.SizeWestEast : CursorFor(hit) ?? InputSystemCursorShape.SizeAll);
        Redraw();
    }

    private void OnPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        var position = e.GetCurrentPoint(this).Position;
        _pointer = new Point(position.X, position.Y);
        if (_scene is not { } scene) return;
        if (_draft is { } draft)
        {
            var (time, price) = AnchorAt(position.X, position.Y);
            _draft = draft.OnePoint
                ? draft with { Time1 = time, Price1 = price, Time2 = time, Price2 = price }
                : draft with { Time2 = time, Price2 = price };
            Redraw();
            return;
        }
        if (_hold is not { } hold)
        {
            if (_tool is null && _pickPrice is null)
            {
                var over = scene.HasPrices ? scene.Hit(position.X, position.Y, _pickedBox) : new ChartHit("plot");
                var still = over.Kind == "line" && !_lines.Any(l => l.Id == over.Key && l.Part == over.Part && l.Drag);
                SetCursor(still ? InputSystemCursorShape.Hand : CursorFor(over));
            }
            UpdateCrosshair();
            return;
        }
        var (dx, dy) = (position.X - hold.X, position.Y - hold.Y);
        if (!hold.Moved && Math.Abs(dx) < 3 && Math.Abs(dy) < 3) return;
        switch (hold.Kind)
        {
            case "price":
                Viewport.ScalePrices(dy, scene.PlotHeight, (scene.PriceMin, scene.PriceMax), scene.Log);
                _hold = hold with { X = position.X, Y = position.Y, Moved = true };
                break;
            case "time":
                Follow(() => Viewport.ScaleTime(dx, scene.PlotWidth, _bars.Count));
                _hold = hold with { X = position.X, Y = position.Y, Moved = true };
                break;
            case "line" when !_lines.Any(l => l.Id == hold.Hit.Key && l.Part == hold.Hit.Part && l.Drag):
                return;
            case "line":
                _hold = hold with { Moved = true, Price = Rounded(scene.PriceOf(Math.Clamp(position.Y, 0, scene.PlotHeight))) };
                LineDragged?.Invoke(hold.Hit.Key, hold.Hit.Part, _hold.Price);
                break;
            case "box":
                _hold = hold with { Moved = true };
                ShowBox(hold.Hit.Key, hold.Box.Drag(hold.Hit.Grip, dx, dy, scene.PlotWidth, scene.PlotHeight));
                break;
            case "drawing" when hold.Drawing is { } was:
                _hold = hold with { Moved = true };
                var (toTime, toPrice) = AnchorAt(position.X, position.Y);
                var (fromTime, fromPrice) = AnchorAt(hold.X, hold.Y);
                _moved = hold.End.Length > 0 ? was.WithEnd(hold.End == "first", toTime, toPrice) : was.Moved(toTime - fromTime, toPrice - fromPrice);
                break;
            default:
                Follow(() => Viewport.Pan(dx, scene.PlotWidth, _bars.Count));
                // A price window set by hand moves up and down with the pointer too.
                Viewport.PanPrices(dy, scene.PlotHeight, scene.Log);
                _hold = hold with { X = position.X, Y = position.Y, Moved = true };
                break;
        }
        Redraw();
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (_draft is { } draft)
        {
            _draft = null;
            ReleasePointerCapture(e.Pointer);
            // A click without a drag makes nothing, except a level, which needs only the one point.
            if (draft.Kind == DrawingKind.Text)
            {
                Tool = null;
                WordsWanted?.Invoke(draft);
            }
            else if (draft.OnePoint || draft.Time1 != draft.Time2 || draft.Price1 != draft.Price2)
            {
                _drawings.Add(draft);
                Tool = null;
            }
            DrawingChanged?.Invoke();
            Redraw();
            return;
        }
        if (_hold is not { } hold) return;
        // Let go of first: losing the pointer means "never mind".
        _hold = null;
        _dragging = false;
        var moved = _moved;
        _moved = null;
        ReleasePointerCapture(e.Pointer);
        SetCursor(null);
        if (hold.Moved)
        {
            if (hold.Kind == "line") LineDropped?.Invoke(hold.Hit.Key, hold.Hit.Part, hold.Price);
            if (hold.Kind == "box") BoxMoved?.Invoke(hold.Hit.Key, BoxOf(hold.Hit.Key));
            if (hold.Kind == "drawing" && moved is not null) Change(hold.Drawing!, moved);
        }
        else if (hold.Kind == "line") LinePressed?.Invoke(hold.Hit.Key);
        Redraw();
    }

    private void LetGo()
    {
        var hold = _hold;
        _hold = null;
        _dragging = false;
        _moved = null;
        if (hold is { Moved: true, Kind: "line" }) LineDragged?.Invoke(hold.Hit.Key, hold.Hit.Part, null);
        if (hold is { Moved: true, Kind: "box" }) ShowBox(hold.Hit.Key, hold.Box);
        if (hold is null && _draft is null) return;
        _draft = null;
        Invalidate();
    }

    private void Follow(Action change)
    {
        var was = Viewport.FollowLatest;
        change();
        if (was != Viewport.FollowLatest) FollowLatestChanged?.Invoke();
    }

    private double Rounded(double price) => Math.Max(1e-9, Math.Round(price, Math.Clamp(_digits, 0, 10), MidpointRounding.AwayFromZero));

    private void SetCursor(InputSystemCursorShape? shape)
    {
        if (_cursor == shape) return;
        _cursor = shape;
        ProtectedCursor = shape is { } s ? InputSystemCursor.Create(s) : null;
    }

    private static InputSystemCursorShape? CursorFor(ChartHit hit) => hit.Kind switch
    {
        "price" or "line" => InputSystemCursorShape.SizeNorthSouth,
        "time" => InputSystemCursorShape.SizeWestEast,
        "box" => hit.Grip switch
        {
            "n" or "s" => InputSystemCursorShape.SizeNorthSouth,
            "e" or "w" => InputSystemCursorShape.SizeWestEast,
            "nw" or "se" => InputSystemCursorShape.SizeNorthwestSoutheast,
            "ne" or "sw" => InputSystemCursorShape.SizeNortheastSouthwest,
            _ => InputSystemCursorShape.SizeAll,
        },
        _ => null,
    };

    // ── Orders and other lines ──────────────────────────────────────────────

    /// <summary>Trades, orders, alerts and an order being drawn.</summary>
    public void SetLines(IReadOnlyList<ChartLine> lines, bool fit = false)
    {
        (_lines, _fit) = (lines, fit);
        Invalidate();
    }

    /// <summary>A line is being dragged: its id, its part and the price it is at; null when it was let go of without a move.</summary>
    public event Action<string, string, double?>? LineDragged;

    /// <summary>A line's words were pressed and not dragged.</summary>
    public event Action<string>? LinePressed;

    /// <summary>A line was put down at a new price.</summary>
    public event Action<string, string, double>? LineDropped;

    /// <summary>The next click on the candles gives its price here, and nothing else. Null: clicks are the chart's own.</summary>
    public Action<double>? PickPrice
    {
        get => _pickPrice;
        set
        {
            _pickPrice = value;
            SetCursor(value is null ? null : InputSystemCursorShape.Cross);
        }
    }

    /// <summary>The price at a point over the candles, or null anywhere else.</summary>
    public double? PriceAt(global::Windows.Foundation.Point at) =>
        _scene is { HasPrices: true } s && at.X >= 0 && at.X <= s.PlotWidth && at.Y >= 0 && at.Y <= s.PlotHeight ? Rounded(s.PriceOf(at.Y)) : null;

    /// <summary>How far down the candles a price is, from 0 at the top to 1; null when nothing is drawn.</summary>
    public double? Fraction(double price) => _scene is { HasPrices: true } s ? s.YOf(price) / Math.Max(1, s.PlotHeight) : null;

    /// <summary>How much price the chart shows from top to bottom.</summary>
    public double PriceSpan => _scene is { HasPrices: true } s ? s.PriceMax - s.PriceMin : 0;

    private IReadOnlyList<ChartLine> LinesToShow() => _hold is { Kind: "line", Moved: true } h
        ? _lines.Select(l => l.Id == h.Hit.Key && l.Part == h.Hit.Part ? l with { Price = h.Price, Firm = true } : l).ToList() : _lines;

    // ── Studies on the chart ────────────────────────────────────────────────

    /// <summary>A study on the candles was moved or sized.</summary>
    public event Action<string, ChartBox>? BoxMoved;

    /// <summary>The study box picked to be moved or sized, or empty.</summary>
    public string PickedBox => _pickedBox;

    public void PickBox(string key)
    {
        if (_pickedBox == key) return;
        _pickedBox = key;
        DrawingChanged?.Invoke();
        Invalidate();
    }

    private ChartBox BoxOf(string key) => key == "volume" ? _view.VolumeBox ?? ChartBox.Volume : _view.StudyBoxes.GetValueOrDefault(key);

    private void ShowBox(string key, ChartBox box)
    {
        _view = key == "volume" ? _view with { VolumeBox = box } : _view.Place(key, box);
        Invalidate();
    }

    // ── Keys ────────────────────────────────────────────────────────────────

    private void OnKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (_scene is not { HasPrices: true } scene) return;
        static bool Down(global::Windows.System.VirtualKey key) =>
            InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(global::Windows.UI.Core.CoreVirtualKeyStates.Down);
        var shift = Down(global::Windows.System.VirtualKey.Shift);
        var (dx, dy) = e.Key switch
        {
            global::Windows.System.VirtualKey.Left => (-1, 0), global::Windows.System.VirtualKey.Right => (1, 0),
            global::Windows.System.VirtualKey.Up => (0, -1), global::Windows.System.VirtualKey.Down => (0, 1), _ => (0, 0),
        };
        if (dx != 0 || dy != 0)
        {
            if (_pickedBox.Length > 0)
            {
                // Arrows move it; with Shift they size it.
                ShowBox(_pickedBox, BoxOf(_pickedBox).Drag(shift ? (dx != 0 ? "e" : "s") : "move", dx * 12, dy * 12, scene.PlotWidth, scene.PlotHeight));
                BoxMoved?.Invoke(_pickedBox, BoxOf(_pickedBox));
            }
            else if (_selected is { } picked)
            {
                Change(picked, picked.Moved(dx * _timeframeSeconds, -dy * (scene.PriceMax - scene.PriceMin) / 100));
            }
            else if (dx != 0) Follow(() => Viewport.Pan(-dx * 60, scene.PlotWidth, _bars.Count));
            else Viewport.ScalePrices(dy * 24, scene.PlotHeight, (scene.PriceMin, scene.PriceMax), scene.Log);
        }
        else if (e.Key is global::Windows.System.VirtualKey.Add or (global::Windows.System.VirtualKey)187)
            Follow(() => Viewport.Zoom(1.15, scene.PlotWidth, scene.PlotWidth, _bars.Count));
        else if (e.Key is global::Windows.System.VirtualKey.Subtract or (global::Windows.System.VirtualKey)189)
            Follow(() => Viewport.Zoom(1 / 1.15, scene.PlotWidth, scene.PlotWidth, _bars.Count));
        else if (e.Key == global::Windows.System.VirtualKey.End) GoToLatest();
        else if (e.Key == global::Windows.System.VirtualKey.Home) FitPrices();
        else return;
        e.Handled = true;
        Redraw();
    }

    /// <summary>The price scale fits the candles again.</summary>
    public void FitPrices()
    {
        Viewport.FitPrices();
        Redraw();
    }

    /// <summary>The picked drawing in another colour or width.</summary>
    public void Restyle(string? colour = null, int? width = null)
    {
        if (_selected is { } picked) Change(picked, picked with { Colour = colour ?? picked.Colour, Width = width ?? picked.Width });
    }

    private void Change(Drawing was, Drawing now)
    {
        _drawings.Replace(was, now);
        _selected = now;
        DrawingChanged?.Invoke();
        Invalidate();
    }

    private void OnDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        var at = e.GetPosition(this);
        var hit = _scene?.Hit(at.X, at.Y, _pickedBox).Kind;
        if (hit == "price") FitPrices();
        else if (hit is "plot" or "time") GoToLatest();
    }

    private void OnPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_scene is null) return;
        var point = e.GetCurrentPoint(this);
        var delta = point.Properties.MouseWheelDelta;
        if (delta == 0) return;
        var was = Viewport.FollowLatest;
        Viewport.Zoom(delta > 0 ? 1.15 : 1 / 1.15, point.Position.X, _scene.PlotWidth, _bars.Count);
        if (was != Viewport.FollowLatest) FollowLatestChanged?.Invoke();
        e.Handled = true;
        Redraw();
    }

    private readonly record struct Point(double X, double Y);
}
