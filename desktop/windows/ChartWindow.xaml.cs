using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;

namespace Kedge.Desktop.Windows;

/// <summary>
/// A chart in its own top-level window, with its own market and timeframe.
/// It is an ordinary Windows window, and the app remembers it: which market,
/// which timeframe and where it sat, for the next start.
/// </summary>
public sealed partial class ChartWindow : Window
{
    private readonly DispatcherTimer _toast = new() { Interval = System.TimeSpan.FromSeconds(8) };

    internal WindowFrame Frame { get; }

    internal ChartWindow(string symbol, string timeframe, ScreenRect? bounds, bool maximised, ScreenRect fallback, ChartView? view = null)
    {
        InitializeComponent();
        Frame = new WindowFrame(this, Root, TitleBarArea);
        Frame.Place(bounds, maximised, fallback);
        Frame.PlacementChanged += DesktopSession.SaveSoon;

        Chart.ViewChanged += () =>
        {
            ShowTitle();
            DesktopSession.SaveSoon();
        };
        Chart.NewWindowRequested += () => DesktopSession.OpenChartWindow(Chart.Symbol, Chart.Timeframe, beside: Frame.RestoredBounds, view: Chart.View);
        Chart.Start(symbol, timeframe, view);
        ShowTitle();

        DesktopSession.Feed.StateChanged += OnFeedStateChanged;
        DesktopSession.Account.Changed += OnFeedStateChanged;
        DesktopSession.AppearanceChanged += Frame.ApplyTheme;
        DesktopSession.Notice += OnNotice;
        _toast.Tick += (_, _) => HideToast();
        Closed += (_, _) =>
        {
            DesktopSession.Feed.StateChanged -= OnFeedStateChanged;
            DesktopSession.Account.Changed -= OnFeedStateChanged;
            DesktopSession.AppearanceChanged -= Frame.ApplyTheme;
            DesktopSession.Notice -= OnNotice;
            _toast.Stop();
        };
        ShowStatus();
        // Start without a keyboard focus ring around the market picker.
        Root.Loaded += (_, _) => Chart.Focus(FocusState.Pointer);
    }

    /// <summary>This window's chart and place, for the record of what was open.</summary>
    internal ChartWindowState Snapshot() => new(Chart.Symbol, Chart.Timeframe, Frame.RestoredBounds, Frame.IsMaximised) { View = Chart.View };

    internal bool Shows(Controls.ChartPane pane) => ReferenceEquals(Chart, pane);

    private void ShowTitle()
    {
        Title = $"{MarketNames.WithSymbol(Chart.Symbol)} · {Chart.Timeframe} · {DesktopSession.Brand.Name} Desktop";
        TitleText.Text = Title;
    }

    private void OnFeedStateChanged() => DispatcherQueue.TryEnqueue(ShowStatus);

    private void ShowStatus()
    {
        var prices = DesktopSession.Feed.State switch
        {
            FeedState.Live => "● Live prices.",
            FeedState.Connecting => "○ Connecting to live prices…",
            _ => "▲ Live prices have stopped. Reconnecting…",
        };
        // Whose prices these are: the connected account's broker, or the public feed.
        var text = AccountView.StatusLine(DesktopSession.Account.Active, DesktopSession.Account.Status, prices);
        if (StatusText.Text != text) StatusText.Text = text;
    }

    private void OnNotice(string words) => DispatcherQueue.TryEnqueue(() =>
    {
        ToastText.Text = words;
        Toast.Visibility = Visibility.Visible;
        Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.FromElement(ToastText)?.RaiseAutomationEvent(Microsoft.UI.Xaml.Automation.Peers.AutomationEvents.LiveRegionChanged);
        _toast.Stop();
        _toast.Start();
    });

    private void OnToastClosed(object sender, RoutedEventArgs e) => HideToast();

    private void HideToast()
    {
        _toast.Stop();
        Toast.Visibility = Visibility.Collapsed;
    }

    private void OnShowMainClicked(object sender, RoutedEventArgs e) => DesktopSession.ShowMainWindow();
}
