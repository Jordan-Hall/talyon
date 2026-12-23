using System;
using System.Collections.Generic;
using Kedge.Desktop.Windows.Core;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// What every window of the app shares: a title bar drawn in the app's own
/// colours, dark or light as chosen, and a remembered place on the desktop.
/// The windows stay ordinary Windows windows, so snapping, moving between
/// monitors and minimising all work as usual.
/// </summary>
internal sealed class WindowFrame
{
    private readonly Window _window;
    private readonly FrameworkElement _root;
    private ScreenRect? _restoredBounds;

    public WindowFrame(Window window, FrameworkElement root, UIElement titleBar)
    {
        _window = window;
        _root = root;
        window.ExtendsContentIntoTitleBar = true;
        window.SetTitleBar(titleBar);
        root.ActualThemeChanged += (_, _) => ColourCaptionButtons();
        ApplyTheme();
        window.AppWindow.Changed += OnAppWindowChanged;
    }

    /// <summary>The window moved, was resized, maximised or restored.</summary>
    public event Action? PlacementChanged;

    /// <summary>Where the window sits when it is not maximised or minimised.</summary>
    public ScreenRect? RestoredBounds => _restoredBounds;

    /// <summary>Kept up to date as the window changes, so it can still be read while the window closes.</summary>
    public bool IsMaximised { get; private set; }

    /// <summary>Dark, light or following Windows, from the user's setting.</summary>
    public void ApplyTheme()
    {
        _root.RequestedTheme = DesktopSession.State.Theme switch
        {
            ThemeChoice.Dark => ElementTheme.Dark,
            ThemeChoice.Light => ElementTheme.Light,
            _ => ElementTheme.Default,
        };
        ColourCaptionButtons();
    }

    private void ColourCaptionButtons()
    {
        var dark = _root.ActualTheme == ElementTheme.Dark;
        var colours = ChartColours.For(dark, ChartPalette.Standard);
        var bar = _window.AppWindow.TitleBar;
        bar.ButtonBackgroundColor = Colors.Transparent;
        bar.ButtonInactiveBackgroundColor = Colors.Transparent;
        bar.ButtonForegroundColor = Ui.Colour(colours.Text);
        bar.ButtonInactiveForegroundColor = Ui.Colour(colours.TextMuted);
        bar.ButtonHoverBackgroundColor = Ui.Colour(colours.SurfaceRaised);
        bar.ButtonHoverForegroundColor = Ui.Colour(colours.Text);
        bar.ButtonPressedBackgroundColor = Ui.Colour(colours.Outline);
        bar.ButtonPressedForegroundColor = Ui.Colour(colours.Text);
    }

    /// <summary>
    /// Puts the window where it was, pulled back onto a monitor if that place
    /// is no longer visible; with nothing remembered, <paramref name="fallback"/>.
    /// </summary>
    public void Place(ScreenRect? remembered, bool maximised, ScreenRect fallback)
    {
        var bounds = WindowPlacement.Fit(remembered ?? fallback, WorkAreas());
        _window.AppWindow.MoveAndResize(new global::Windows.Graphics.RectInt32(bounds.X, bounds.Y, bounds.Width, bounds.Height));
        _restoredBounds = bounds;
        if (maximised && _window.AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.Maximize();
            IsMaximised = true;
        }
    }

    private void OnAppWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (!args.DidPositionChange && !args.DidSizeChange && !args.DidPresenterChange) return;
        if (sender.Presenter is not OverlappedPresenter presenter) return;
        // Minimised keeps what it was before: the window comes back that way.
        if (presenter.State != OverlappedPresenterState.Minimized) IsMaximised = presenter.State == OverlappedPresenterState.Maximized;
        if (presenter.State == OverlappedPresenterState.Restored)
        {
            var p = sender.Position;
            var s = sender.Size;
            if (s.Width > 0 && s.Height > 0) _restoredBounds = new ScreenRect(p.X, p.Y, s.Width, s.Height);
        }
        PlacementChanged?.Invoke();
    }

    /// <summary>The usable area of every monitor, the main one first.</summary>
    public static List<ScreenRect> WorkAreas()
    {
        var areas = new List<ScreenRect>();
        try
        {
            var primary = DisplayArea.Primary.WorkArea;
            areas.Add(new ScreenRect(primary.X, primary.Y, primary.Width, primary.Height));
            var all = DisplayArea.FindAll();
            for (var i = 0; i < all.Count; i++)
            {
                var a = all[i].WorkArea;
                var rect = new ScreenRect(a.X, a.Y, a.Width, a.Height);
                if (!areas.Contains(rect)) areas.Add(rect);
            }
        }
        catch (Exception)
        {
            // No monitor list: the window is placed as remembered.
        }
        return areas;
    }

    /// <summary>A window size that suits the main monitor: a share of its work area, within limits.</summary>
    public static ScreenRect DefaultBounds(double widthShare, double heightShare, int maxWidth, int maxHeight)
    {
        var areas = WorkAreas();
        var area = areas.Count > 0 ? areas[0] : new ScreenRect(0, 0, 1600, 900);
        var w = Math.Clamp((int)(area.Width * widthShare), WindowPlacement.MinWidth, Math.Max(WindowPlacement.MinWidth, Math.Min(maxWidth, area.Width)));
        var h = Math.Clamp((int)(area.Height * heightShare), WindowPlacement.MinHeight, Math.Max(WindowPlacement.MinHeight, Math.Min(maxHeight, area.Height)));
        return new ScreenRect(area.X + (area.Width - w) / 2, area.Y + (area.Height - h) / 2, w, h);
    }
}

/// <summary>Small conversions between the app's colours and WinUI's.</summary>
internal static class Ui
{
    public static global::Windows.UI.Color Colour(uint argb) =>
        global::Windows.UI.Color.FromArgb(Argb.A(argb), Argb.R(argb), Argb.G(argb), Argb.B(argb));

    public static Microsoft.UI.Xaml.Media.SolidColorBrush Brush(uint argb) => new(Colour(argb));

    /// <summary>
    /// Takes parts that are kept from one drawing to the next out of the old
    /// one. Call it before the old drawing is cleared: a part still held by it
    /// cannot be put anywhere else, and trying closes the app.
    /// </summary>
    public static void Free(params FrameworkElement?[] kept)
    {
        foreach (var e in kept)
            switch (e is null ? null : e.Parent ?? Microsoft.UI.Xaml.Media.VisualTreeHelper.GetParent(e))
            {
                case Microsoft.UI.Xaml.Controls.Panel p: p.Children.Remove(e); break;
                case Microsoft.UI.Xaml.Controls.Border b: b.Child = null; break;
                case Microsoft.UI.Xaml.Controls.ContentControl c: c.Content = null; break;
            }
    }
}
