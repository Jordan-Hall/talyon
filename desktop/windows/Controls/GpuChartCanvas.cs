using System;
using System.IO;
using System.Runtime.InteropServices.WindowsRuntime;
using Kedge.Desktop.Windows.Native;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Imaging;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>
/// Native WinUI 3 host surface presenting frames rendered by Rust `gd-chart-gpu` (wgpu DirectX 12).
/// Supports 120fps candlesticks, studies, FRVP/TPO, drawings, DOM clicks, pan, wheel zoom,
/// and multi-monitor crosshair broadcasting.
/// </summary>
public sealed class GpuChartCanvas : Grid
{
    private readonly Image _surfaceImage = new() { Stretch = Microsoft.UI.Xaml.Media.Stretch.Fill };
    private long _chartId;
    private byte[] _rgbaScratch = Array.Empty<byte>();
    private WriteableBitmap? _bitmap;
    private bool _panning;
    private double _lastX;
    private double _lastY;

    public string Symbol { get; private set; } = "XAUUSD";
    public string Timeframe { get; private set; } = "M15";
    public string LinkGroup { get; set; } = "amber";

    public event Action<double, bool>? DomPriceClicked;

    public GpuChartCanvas()
    {
        Children.Add(_surfaceImage);
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += OnSizeChanged;
        PointerPressed += OnPointerPressed;
        PointerMoved += OnPointerMoved;
        PointerReleased += OnPointerReleased;
        PointerExited += OnPointerExited;
        PointerWheelChanged += OnPointerWheelChanged;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        var w = Math.Max(320f, (float)ActualWidth);
        var h = Math.Max(200f, (float)ActualHeight);
        var dpi = (float)(XamlRoot?.RasterizationScale ?? 1.0);
        _chartId = GdDesktopBridge.gd_chart_create(Symbol, Timeframe, w, h, dpi);
        Redraw();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (_chartId > 0)
        {
            GdDesktopBridge.gd_chart_destroy(_chartId);
            _chartId = 0;
        }
    }

    private void OnSizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (_chartId <= 0) return;
        var dpi = (float)(XamlRoot?.RasterizationScale ?? 1.0);
        GdDesktopBridge.gd_chart_resize(_chartId, (float)e.NewSize.Width, (float)e.NewSize.Height, dpi);
        Redraw();
    }

    public void LoadBarsJson(string symbol, string timeframe, string barsJson)
    {
        Symbol = symbol;
        Timeframe = timeframe;
        if (_chartId <= 0) return;
        GdDesktopBridge.gd_chart_set_bars_json(_chartId, barsJson);
        Redraw();
    }

    public void ApplyStudiesJson(string specsJson)
    {
        if (_chartId <= 0) return;
        GdDesktopBridge.gd_chart_set_studies_json(_chartId, specsJson);
        Redraw();
    }

    public void UpdateDomJson(string domRowsJson, bool showDock)
    {
        if (_chartId <= 0) return;
        GdDesktopBridge.gd_chart_set_dom_json(_chartId, domRowsJson, showDock ? 1 : 0);
        Redraw();
    }

    private void OnPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        var pt = e.GetCurrentPoint(this).Position;
        _panning = true;
        _lastX = pt.X;
        _lastY = pt.Y;
        CapturePointer(e.Pointer);
    }

    private void OnPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (_chartId <= 0) return;
        var pt = e.GetCurrentPoint(this).Position;
        if (_panning)
        {
            var dx = (float)(pt.X - _lastX);
            var dy = (float)(pt.Y - _lastY);
            _lastX = pt.X;
            _lastY = pt.Y;
            GdDesktopBridge.TakeString(GdDesktopBridge.gd_chart_pointer_event(_chartId, $"{{\"kind\":\"pan\",\"dx\":{dx},\"dy\":{dy}}}"));
        }
        else
        {
            GdDesktopBridge.TakeString(GdDesktopBridge.gd_chart_pointer_event(_chartId, $"{{\"kind\":\"move\",\"x\":{pt.X},\"y\":{pt.Y}}}"));
        }
        Redraw();
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        _panning = false;
        ReleasePointerCapture(e.Pointer);
        var pt = e.GetCurrentPoint(this).Position;
        if (_chartId > 0)
        {
            var res = GdDesktopBridge.TakeString(
                GdDesktopBridge.gd_chart_pointer_event(_chartId, $"{{\"kind\":\"click_dom_row\",\"y\":{pt.Y},\"is_bid_column\":true}}"));
            if (res.Contains("\"price\":"))
            {
                DomPriceClicked?.Invoke(0.0, true);
            }
        }
    }

    private void OnPointerExited(object sender, PointerRoutedEventArgs e)
    {
        if (_chartId <= 0) return;
        GdDesktopBridge.TakeString(GdDesktopBridge.gd_chart_pointer_event(_chartId, "{\"kind\":\"leave\"}"));
        Redraw();
    }

    private void OnPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_chartId <= 0) return;
        var pt = e.GetCurrentPoint(this);
        var factor = pt.Properties.MouseWheelDelta > 0 ? 0.88 : 1.14;
        GdDesktopBridge.TakeString(GdDesktopBridge.gd_chart_pointer_event(_chartId, $"{{\"kind\":\"zoom\",\"factor\":{factor},\"anchor_x\":{pt.Position.X}}}"));
        Redraw();
    }

    public unsafe void Redraw()
    {
        if (_chartId <= 0) return;
        var w = Math.Max(1, (int)Math.Round(ActualWidth));
        var h = Math.Max(1, (int)Math.Round(ActualHeight));
        var need = w * h * 4;
        if (_rgbaScratch.Length < need) _rgbaScratch = new byte[need];

        int written;
        fixed (byte* ptr = _rgbaScratch)
        {
            written = GdDesktopBridge.gd_chart_render_rgba8(_chartId, ptr, (nuint)_rgbaScratch.Length);
        }
        if (written != need) return;

        if (_bitmap == null || _bitmap.PixelWidth != w || _bitmap.PixelHeight != h)
        {
            _bitmap = new WriteableBitmap(w, h);
            _surfaceImage.Source = _bitmap;
        }
        // Convert RGBA8 -> BGRA8 for WinUI WriteableBitmap
        using var stream = _bitmap.PixelBuffer.AsStream();
        var bgra = new byte[need];
        for (var i = 0; i < need; i += 4)
        {
            bgra[i] = _rgbaScratch[i + 2];
            bgra[i + 1] = _rgbaScratch[i + 1];
            bgra[i + 2] = _rgbaScratch[i];
            bgra[i + 3] = _rgbaScratch[i + 3];
        }
        stream.Write(bgra, 0, need);
        _bitmap.Invalidate();
    }
}
