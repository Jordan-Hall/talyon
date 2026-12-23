using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// The running app: its brand, the shared live price feed, the user's saved
/// choices and every open window. It opens the windows that were open last
/// time, each where it was, and keeps that record up to date as windows move,
/// open and close.
/// </summary>
internal static class DesktopSession
{
    private static readonly List<ChartWindow> ChartWindows = new();
    private static MainWindow? _main;
    private static DispatcherQueueTimer? _saveTimer;
    private static ChartSyncService? _sync;
    private static JournalSyncService? _journal;
    private static bool _exiting;

    public static DesktopBrand Brand { get; private set; } = null!;
    public static PublicMarketFeed Feed { get; private set; } = null!;

    /// <summary>The member's accounts on this PC, and the engine of the one in use.</summary>
    public static AccountService Account { get; private set; } = null!;
    public static DesktopState State { get; private set; } = new();

    /// <summary>What the brand has opened for the signed-in member.</summary>
    public static Member Member { get; private set; } = null!;

    /// <summary>The member's price alerts, as the hub holds them.</summary>
    public static AlertBook Alerts { get; private set; } = null!;

    /// <summary>The scripts every chart draws.</summary>
    public static ScriptBook Scripts { get; private set; } = null!;

    /// <summary>Other members' drawings the member copies onto their charts.</summary>
    public static CopiedCharts Copied { get; private set; } = null!;

    /// <summary>The profit and loss palette, or the dark/light choice, changed.</summary>
    public static event Action? AppearanceChanged;

    /// <summary>The user's palette, or the brand's default until they choose.</summary>
    public static ChartPalette Palette =>
        State.Palette ?? (Brand.ColourBlindDefault ? ChartPalette.ColourBlind : ChartPalette.Standard);

    /// <summary>The app's own folder. KEDGE_DESKTOP_DATA points a test run at another, for everything it keeps.</summary>
    public static string DataFolder =>
        Environment.GetEnvironmentVariable("KEDGE_DESKTOP_DATA") is { } custom && !string.IsNullOrWhiteSpace(custom) ? custom : BrandThemeService.DataFolder(Brand);

    private static string StatePath => Path.Combine(DataFolder, "desktop-state.json");

    /// <summary>Something to tell the member on whichever window they are looking at. May be raised on any thread.</summary>
    public static event Action<string>? Notice;

    public static void Tell(string words) => Notice?.Invoke(words);

    public static void Start()
    {
        Brand = BrandThemeService.LoadActive();
        TradingAccount.BrokersViewOnly = Native.GdDesktopBridge.BrokersViewOnly();
        State = LoadState();
        ApplyBrandAccent();
        Feed = new PublicMarketFeed(Brand.HubUrl, Brand.AppVersion);
        Feed.Start();
        Account = new AccountService(Brand);
        // A paper account trades at the public feed's prices.
        Feed.Tick += Account.OnPublicTick;
        Account.Notice += Tell;
        Alerts = new AlertBook(Account);
        Member = new Member(Account);
        Scripts = new ScriptBook(Account);
        Copied = new CopiedCharts(Account);
        Account.Start();
        _journal = new JournalSyncService(Account);

        _saveTimer = DispatcherQueue.GetForCurrentThread().CreateTimer();
        _saveTimer.Interval = TimeSpan.FromMilliseconds(600);
        _saveTimer.IsRepeating = false;
        _saveTimer.Tick += (_, _) => SaveNow();

        var remembered = State.ChartWindows.ToList();
        foreach (var window in remembered) OpenChartWindow(window.Symbol, window.Timeframe, window.Bounds, window.Maximised, view: window.View);
        ShowMainWindow();
        _sync = new ChartSyncService();
    }

    /// <summary>The main window, for Windows' own file boxes.</summary>
    public static nint WindowHandle => _main is null ? 0 : WinRT.Interop.WindowNative.GetWindowHandle(_main);

    /// <summary>Brings the main window forward, opening it again if it was closed.</summary>
    public static void ShowMainWindow()
    {
        if (_main is null)
        {
            _main = new MainWindow();
            var opened = _main;
            _main.Closed += (_, _) =>
            {
                // Remember where it was before letting go of it.
                if (!_exiting) State.Main = opened.Snapshot();
                _main = null;
                OnWindowClosed();
            };
            SaveSoon();
        }
        _main.Activate();
    }

    /// <summary>Opens another chart in its own window, next to <paramref name="beside"/> when given.</summary>
    public static void OpenChartWindow(string symbol, string timeframe, ScreenRect? bounds = null, bool maximised = false, ScreenRect? beside = null, ChartView? view = null)
    {
        if (ChartWindows.Count >= DesktopState.MaxChartWindows) return;
        var fallback = WindowFrame.DefaultBounds(0.5, 0.6, 1100, 760);
        if (bounds is null)
        {
            var from = beside ?? ChartWindows.LastOrDefault()?.Frame.RestoredBounds;
            var areas = WindowFrame.WorkAreas();
            if (from is { } f && areas.Count > 0)
            {
                var area = areas.FirstOrDefault(a => f.X >= a.X && f.X < a.Right && f.Y >= a.Y && f.Y < a.Bottom, areas[0]);
                fallback = WindowPlacement.Cascade(new ScreenRect(f.X, f.Y, fallback.Width, fallback.Height), area);
            }
        }
        var window = new ChartWindow(symbol, timeframe, bounds, maximised, fallback, view);
        ChartWindows.Add(window);
        window.Closed += (_, _) =>
        {
            if (!_exiting) ChartWindows.Remove(window);
            OnWindowClosed();
        };
        window.Activate();
        SaveSoon();
    }

    public static bool HasChartWindows => ChartWindows.Count > 0;

    /// <summary>Every open chart but <paramref name="except"/>: with a view saved from a chart window, the main chart goes along.</summary>
    public static List<ChartWindowState> OpenCharts(Controls.ChartPane except)
    {
        var open = ChartWindows.Where(w => !w.Shows(except)).Select(w => w.Snapshot()).ToList();
        if (_main is not null && !_main.Shows(except)) open.Insert(0, _main.Snapshot());
        return open.Take(DesktopState.MaxChartWindows).ToList();
    }

    /// <summary>A saved set of windows: its chart in the main window, and its other charts in theirs.</summary>
    public static void ShowCharts(ChartWindowState main, IReadOnlyList<ChartWindowState> others)
    {
        ShowMainWindow();
        _main!.ShowChart(main);
        foreach (var window in ChartWindows.ToList()) window.Close();
        foreach (var w in others) OpenChartWindow(w.Symbol, w.Timeframe, w.Bounds, w.Maximised, view: w.View);
        _main.Activate();
    }

    /// <summary>Opens a page of the main window, bringing it forward.</summary>
    public static void Go(string to, string? setting = null)
    {
        ShowMainWindow();
        _main!.Go(to, setting);
    }

    /// <summary>A market on the main window's chart.</summary>
    public static void ShowMarket(string symbol)
    {
        ShowMainWindow();
        _main!.ShowMarket(symbol);
    }

    public static bool CanOpenChartWindow => ChartWindows.Count < DesktopState.MaxChartWindows;

    /// <summary>Closes every window, remembering all of them for next time.</summary>
    public static void ExitAll()
    {
        SaveNow();
        _exiting = true;
        foreach (var window in ChartWindows.ToList()) window.Close();
        _main?.Close();
        Feed.Dispose();
        _sync?.Dispose();
        _journal?.Dispose();
        Alerts.Dispose();
        Account.Dispose();
    }

    public static void SetPalette(ChartPalette palette)
    {
        if (State.Palette == palette) return;
        State.Palette = palette;
        AppearanceChanged?.Invoke();
        SaveSoon();
    }

    /// <summary>The places on the side bar changed.</summary>
    public static event Action? TabsChanged;

    public static void SetTabs(IEnumerable<string> tabs)
    {
        State.Tabs = Places.Tabs(tabs);
        TabsChanged?.Invoke();
        SaveSoon();
    }

    /// <summary>Whether orders on this account are sent without asking first. Off until the member turns it on.</summary>
    public static bool OneClick(string accountId) => State.OneClick.Contains(accountId);

    public static void SetOneClick(string accountId, bool on)
    {
        if (on) State.OneClick.Add(accountId);
        else State.OneClick.Remove(accountId);
        SaveSoon();
    }

    public static void SetTheme(ThemeChoice theme)
    {
        if (State.Theme == theme) return;
        State.Theme = theme;
        AppearanceChanged?.Invoke();
        SaveSoon();
    }

    private static readonly Dictionary<string, DrawingSet> DrawingSets = new();

    /// <summary>A market's drawings: one set, shared by every window that shows it.</summary>
    public static DrawingSet DrawingsFor(string symbol)
    {
        symbol = ChartSync.Market(symbol);
        if (DrawingSets.TryGetValue(symbol, out var set)) return set;
        set = new DrawingSet();
        if (State.Drawings.TryGetValue(symbol, out var saved)) set.Load(saved);
        DrawingSets[symbol] = set;
        return set;
    }

    /// <summary>A market's drawings changed in some window.</summary>
    public static event Action<string>? DrawingsChanged;

    public static void OnDrawingsChanged(string symbol)
    {
        symbol = ChartSync.Market(symbol);
        State.Drawings[symbol] = DrawingsFor(symbol).Items.ToList();
        DrawingsChanged?.Invoke(symbol);
        SaveSoon();
    }

    /// <summary>Another of the user's apps changed this market's drawings.</summary>
    public static void ReplaceDrawings(string symbol, List<Drawing> drawings)
    {
        DrawingsFor(symbol).Load(drawings);
        OnDrawingsChanged(symbol);
    }

    /// <summary>The main chart's style and indicators, or null while its window is closed.</summary>
    public static ChartView? MainView => _main?.Snapshot().View;

    public static void ShowMainView(ChartView view) => _main?.ShowView(view);

    /// <summary>Drawings and chart settings go to and come from the user's other apps now, not at the next look.</summary>
    public static Task SyncNowAsync() => _sync?.SyncAsync() ?? Task.CompletedTask;

    /// <summary>Saves shortly: many moves and resizes in a row become one write.</summary>
    public static void SaveSoon()
    {
        if (_exiting || _saveTimer is null) return;
        _saveTimer.Stop();
        _saveTimer.Start();
    }

    private static void OnWindowClosed()
    {
        if (_exiting) return;
        SaveNow();
        if (_main is null && ChartWindows.Count == 0)
        {
            Feed.Dispose();
            _sync?.Dispose();
            _journal?.Dispose();
            Alerts.Dispose();
            Account.Dispose();
        }
    }

    private static void SaveNow()
    {
        if (_exiting) return;
        if (_main is not null) State.Main = _main.Snapshot();
        State.ChartWindows.Clear();
        State.ChartWindows.AddRange(ChartWindows.Select(w => w.Snapshot()));
        try
        {
            var path = StatePath;
            Directory.CreateDirectory(Path.GetDirectoryName(path)!);
            var temp = path + ".tmp";
            File.WriteAllText(temp, State.ToJson());
            File.Move(temp, path, overwrite: true);
        }
        catch (Exception)
        {
            // A full or read-only disk only costs the remembered layout.
        }
    }

    private static DesktopState LoadState()
    {
        try
        {
            return File.Exists(StatePath) ? DesktopState.FromJson(File.ReadAllText(StatePath)) : new DesktopState();
        }
        catch (Exception)
        {
            return new DesktopState();
        }
    }

    /// <summary>The brand's accent replaces the default one in the app's theme colours.</summary>
    private static void ApplyBrandAccent()
    {
        var themes = Application.Current.Resources.ThemeDictionaries;
        // Windows' own controls (a chosen chip, a switch, a tick) take the brand's accent too, not the colour this PC is set to.
        Own(Brand.AccentDark, "SystemAccentColor", "SystemAccentColorLight1", "SystemAccentColorLight2", "SystemAccentColorLight3");
        Own(Brand.AccentLight, "SystemAccentColorDark1", "SystemAccentColorDark2", "SystemAccentColorDark3");
        void Own(string colour, params string[] keys)
        {
            try { foreach (var k in keys) Application.Current.Resources[k] = Ui.Colour(Argb.Parse(colour)); }
            catch (FormatException) { /* As below. */ }
        }
        Set("Dark", Brand.AccentDark, Brand.OnAccentDark);
        Set("Light", Brand.AccentLight, Brand.OnAccentLight);

        void Set(string theme, string accent, string onAccent)
        {
            if (!themes.TryGetValue(theme, out var found) || found is not ResourceDictionary dictionary) return;
            try
            {
                dictionary["KAccentBrush"] = new SolidColorBrush(Ui.Colour(Argb.Parse(accent)));
                dictionary["KOnAccentBrush"] = new SolidColorBrush(Ui.Colour(Argb.Parse(onAccent)));
            }
            catch (FormatException)
            {
                // A brand colour that is not #RRGGBB: keep the default accent.
            }
        }
    }
}
