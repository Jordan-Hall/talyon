using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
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
/// latest candle. What is drawn is worked out by <see cref="ChartScene"/>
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
    private double _dragX;
    private Point? _pointer;
    private ChartView _view = new();
    private DrawingSet _drawings = new();
    private IReadOnlyList<Bar> _compareBars = Array.Empty<Bar>();
    private DrawingKind? _tool;
    private Drawing? _draft;
    private Drawing? _selected;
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
        PointerCaptureLost += (_, _) =>
        {
            _dragging = false;
            if (_draft is null) return;
            _draft = null;
            Invalidate();
        };
        PointerExited += (_, _) =>
        {
            _pointer = null;
            UpdateCrosshair();
        };
        PointerWheelChanged += OnPointerWheelChanged;
        DoubleTapped += (_, _) => GoToLatest();
    }

    /// <summary>The drawing in hand was finished, or a drawing was picked or let go.</summary>
    public event Action? DrawingChanged;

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
            ProtectedCursor = value is null ? null : InputSystemCursor.Create(InputSystemCursorShape.Cross);
            Invalidate();
        }
    }

    public void SetView(ChartView view)
    {
        if (view.Studies != _view.Studies) _studiesStale = true;
        _view = view;
        Invalidate();
    }

    public void SetCompare(IReadOnlyList<Bar> bars)
    {
        _compareBars = bars;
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
    }

    /// <summary>The live price for the current-price line, or 0 to use the last close.</summary>
    public void SetLastPrice(double price)
    {
        _lastPrice = price;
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
            Studies = StudiesNow(),
            Colours = _colours,
            FontSize = AxisFontSize,
            Measure = MeasureText,
            NowUnix = DateTimeOffset.UtcNow.ToUnixTimeSeconds(),
        });
        _scene = scene;

        Paint(scene, width, height);
        PlaceText(scene);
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
        return _studies = StudyEngine.Draw(_bars, _view.StudyKeys);
    }

    private IReadOnlyList<Drawing> DrawingsToShow() =>
        _draft is { } draft ? new List<Drawing>(_drawings.Items) { draft } : _drawings.Items;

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
        var show = scene is not null && scene.HasPrices && !_dragging && _pointer is { } at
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

    private void OnPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        var point = e.GetCurrentPoint(this);
        if (point.PointerDeviceType == PointerDeviceType.Mouse && !point.Properties.IsLeftButtonPressed) return;
        if (_scene is { HasPrices: true } scene && _bars.Count > 0
            && point.Position.X <= scene.PlotWidth && point.Position.Y <= scene.PlotHeight)
        {
            if (_tool is { } tool)
            {
                var (time, price) = AnchorAt(point.Position.X, point.Position.Y);
                _draft = new Drawing(tool, time, price, time, price);
                CapturePointer(e.Pointer);
                Redraw();
                return;
            }
            var picked = ChartDrawings.At(_drawings.Items, XOfTime, scene.YOf, point.Position.X, point.Position.Y);
            if (!ReferenceEquals(picked, _selected))
            {
                _selected = picked;
                DrawingChanged?.Invoke();
            }
        }
        _dragging = true;
        _dragX = point.Position.X;
        CapturePointer(e.Pointer);
        ProtectedCursor = InputSystemCursor.Create(InputSystemCursorShape.SizeWestEast);
        UpdateCrosshair();
    }

    private void OnPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        var position = e.GetCurrentPoint(this).Position;
        _pointer = new Point(position.X, position.Y);
        if (_draft is { } draft && _scene is not null)
        {
            var (time, price) = AnchorAt(position.X, position.Y);
            _draft = draft.Kind == DrawingKind.Horizontal
                ? draft with { Price1 = price, Price2 = price }
                : draft with { Time2 = time, Price2 = price };
            Redraw();
            return;
        }
        if (!_dragging || _scene is null)
        {
            UpdateCrosshair();
            return;
        }
        var dx = position.X - _dragX;
        if (Math.Abs(dx) < 0.5) return;
        _dragX = position.X;
        var was = Viewport.FollowLatest;
        Viewport.Pan(dx, _scene.PlotWidth, _bars.Count);
        if (was != Viewport.FollowLatest) FollowLatestChanged?.Invoke();
        Redraw();
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (_draft is { } draft)
        {
            _draft = null;
            ReleasePointerCapture(e.Pointer);
            // A click without a drag makes nothing, except a level, which needs only the one point.
            if (draft.Kind == DrawingKind.Horizontal || draft.Time1 != draft.Time2 || draft.Price1 != draft.Price2)
            {
                _drawings.Add(draft);
                Tool = null;
            }
            DrawingChanged?.Invoke();
            Redraw();
            return;
        }
        if (!_dragging) return;
        _dragging = false;
        ReleasePointerCapture(e.Pointer);
        ProtectedCursor = null;
        UpdateCrosshair();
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
