using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Pages;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows;

/// <summary>
/// The main window (web/src/app/Frame.tsx): the side bar of places the member
/// picked, one menu for everything else, the account in use and one search on
/// every page. The chart stays in place behind the other pages; each of those
/// is made when it is opened.
/// </summary>
public sealed partial class MainWindow : Window
{
    private readonly DesktopBrand _brand;
    private readonly AutoUpdaterService _updater;
    private readonly DispatcherTimer _marketTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    private readonly DispatcherTimer _toastTimer = new() { Interval = TimeSpan.FromSeconds(9) };
    private readonly List<(string Symbol, TextBlock Price)> _marketRows = new();
    private AvailableDesktopUpdate? _pendingUpdate;
    private bool _accountQueued;
    private string _accountShape = "";
    private string _at = "/chart";
    private bool _wide = true;
    private Flyout? _flyout;

    internal WindowFrame Frame { get; }

    public MainWindow()
    {
        InitializeComponent();
        _brand = DesktopSession.Brand;
        Title = $"{_brand.Name} Desktop";
        TitleText.Text = Title;
        VersionText.Text = $"{_brand.Name} Desktop {_brand.AppVersion}";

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
        Chart.NewWindowRequested += OpenChartWindow;
        Chart.Start(saved.Symbol, saved.Timeframe, saved.View);

        DesktopSession.Feed.StateChanged += OnFeedStateChanged;
        DesktopSession.Account.Changed += OnAccountChanged;
        DesktopSession.AppearanceChanged += OnAppearanceChanged;
        DesktopSession.Notice += OnNotice;
        DesktopSession.TabsChanged += ShowPlaces;
        DesktopSession.Member.Changed += OnMemberChanged;
        Root.ActualThemeChanged += (_, _) => { _accountShape = ""; ShowAccount(); };
        Root.SizeChanged += (_, e) =>
        {
            var wide = e.NewSize.Width >= 1080;
            ChartSide.Visibility = e.NewSize.Width >= 1240 ? Visibility.Visible : Visibility.Collapsed;
            SearchLabel.Visibility = wide ? Visibility.Visible : Visibility.Collapsed;
            if (wide == _wide) return;
            _wide = wide;
            ShowPlaces();
        };
        var exit = new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = global::Windows.System.VirtualKey.Q, Modifiers = global::Windows.System.VirtualKeyModifiers.Control };
        exit.Invoked += (_, e) => { e.Handled = true; DesktopSession.ExitAll(); };
        Root.KeyboardAccelerators.Add(exit);
        Root.KeyboardAcceleratorPlacementMode = Microsoft.UI.Xaml.Input.KeyboardAcceleratorPlacementMode.Hidden;
        // Start with the chart in focus, not a keyboard focus ring on the first place.
        Root.Loaded += (_, _) => { if (_at == "/chart") Chart.Focus(FocusState.Pointer); };
        _marketTimer.Tick += (_, _) => ShowMarketPrices();
        _marketTimer.Start();
        _toastTimer.Tick += (_, _) => HideToast();
        Closed += (_, _) =>
        {
            _marketTimer.Stop();
            _toastTimer.Stop();
            DesktopSession.Feed.StateChanged -= OnFeedStateChanged;
            DesktopSession.Account.Changed -= OnAccountChanged;
            DesktopSession.AppearanceChanged -= OnAppearanceChanged;
            DesktopSession.Notice -= OnNotice;
            DesktopSession.TabsChanged -= ShowPlaces;
            DesktopSession.Member.Changed -= OnMemberChanged;
            _updater.Dispose();
        };

        ShowStatus();
        ShowAccount();
        Go(DesktopSession.State.Page.Length > 0 ? DesktopSession.State.Page : "/chart");
        _ = LoadMarketListAsync();
    }

    internal void ShowView(Core.ChartView view) => Chart.ShowView(view);

    internal bool Shows(ChartPane pane) => ReferenceEquals(Chart, pane);

    internal void ShowChart(ChartWindowState chart)
    {
        Go("/chart");
        Chart.ShowChart(chart);
    }

    internal void ShowMarket(string symbol)
    {
        Go("/chart");
        Chart.ShowSymbol(symbol);
    }

    /// <summary>This window's chart and place, for the record of what was open.</summary>
    internal ChartWindowState Snapshot() => new(Chart.Symbol, Chart.Timeframe, Frame.RestoredBounds, Frame.IsMaximised) { View = Chart.View };

    // ── Where you are ───────────────────────────────────────────────────────

    /// <summary>Opens a page by its address, the same as on the website, and brings a setting on it into view.</summary>
    internal void Go(string to, string? setting = null)
    {
        _flyout?.Hide();
        var places = DesktopSession.Member.Places;
        // "/channels/5" belongs to the page it hangs off.
        var place = PageMap.PlaceOf(to);
        if (place is null || (place.Views.Any(v => v.To == to) && !places.Any(p => p.Views.Any(v => v.To == to)) && DesktopSession.Member.Switches is not null)) (to, place) = ("/", Places.Of("/"));
        _at = to;
        DesktopSession.State.Page = to;
        DesktopSession.SaveSoon();

        Chart.CloseSheet();
        var chart = to == "/chart";
        ChartView.Visibility = chart ? Visibility.Visible : Visibility.Collapsed;
        PageScroll.Visibility = chart ? Visibility.Collapsed : Visibility.Visible;
        var settings = place!.Key == "settings";
        // The front of Settings has the whole width; a page of it has the others beside it.
        var beside = settings && to != "/settings";
        PageTitle.Text = to == "/settings" ? place.Label : settings ? place.Views.FirstOrDefault(v => v.To == to)?.Label ?? place.Label : place.Key is "rules" or "scripts" or "learn" && place.Views.Count > 1 ? place.FullName : place.Label;
        if (!chart)
        {
            var page = PageMap.Open(to, _updater, ShowAvailableUpdate);
            PageHost.Child = page;
            PageScroll.ChangeView(null, 0, null, disableAnimation: true);
            if (setting is not null) _ = Finder.ShowAsync(page, setting);
        }
        else
        {
            PageHost.Child = null;
            if (setting is not null) Chart.ShowSetting(setting);
        }

        SettingsSide.Visibility = beside ? Visibility.Visible : Visibility.Collapsed;
        SettingsTop.Visibility = !beside && Places.HasSettings(to) ? Visibility.Visible : Visibility.Collapsed;
        SettingsSide.Children.Clear();
        SettingsTop.Child = null;
        if (beside)
        {
            SettingsSide.Children.Add(new SettingsSearch(places));
            SettingsSide.Children.Add(NavButton("All settings", "\uE72B", "/settings", false));
            foreach (var (title, rows) in SettingsFront.Beside(places))
            {
                SettingsSide.Children.Add(new TextBlock { Text = title, Style = Make.Style("KSectionTitle"), Margin = new Thickness(16, 8, 0, 0) });
                foreach (var r in rows) SettingsSide.Children.Add(NavButton(r.Label, "", r.To, r.To == to));
            }
        }
        else if (SettingsTop.Visibility == Visibility.Visible) SettingsTop.Child = new SettingsSearch(places);

        ShowPlaces();
    }

    private void OnMemberChanged() => DispatcherQueue.TryEnqueue(() =>
    {
        ShowPlaces();
        if (DesktopSession.Member.MustChoosePassword && _at != "/account/security") { Go("/account/security"); return; }
        // A page that has just closed to this member is not left open.
        if (DesktopSession.Member.Switches is not null && Places.Of(_at) is not null && !DesktopSession.Member.Places.Any(p => p.Views.Any(v => v.To == _at))) Go("/");
    });

    private Button NavButton(string words, string glyph, string to, bool here, bool labelled = true)
    {
        var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
        if (glyph.Length > 0) line.Children.Add(new FontIcon { Glyph = glyph, FontSize = 16 });
        if (labelled) line.Children.Add(new TextBlock { Text = words, FontWeight = here ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal });
        // The place you are in has a bar beside it and heavier words, not only another colour.
        var mark = new Border { Width = 3, CornerRadius = new CornerRadius(2), Margin = new Thickness(0, 2, 9, 2), Opacity = here ? 1 : 0, Style = Make.Style("KMark") };
        var button = new Button
        {
            Content = new StackPanel { Orientation = Orientation.Horizontal, Children = { mark, line } },
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left,
            Padding = new Thickness(4, 8, 10, 8), BorderThickness = new Thickness(0), MinHeight = 38,
        };
        if (!here) button.Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        AutomationProperties.SetName(button, here ? $"{words}, open now" : words);
        ToolTipService.SetToolTip(button, labelled ? null : words);
        button.Click += (_, _) => Go(to);
        return button;
    }

    /// <summary>The side bar, and the views of the place on screen.</summary>
    private void ShowPlaces()
    {
        var places = DesktopSession.Member.Places;
        var here = PageMap.PlaceOf(_at)?.Key;
        var tabs = Places.Tabs(DesktopSession.State.Tabs);
        SideBar.Children.Clear();
        SideBar.Width = _wide ? 176 : 60;
        void Add(Place p) => SideBar.Children.Add(NavButton(p.Label, p.Glyph, p.To, p.Key == here, _wide));
        foreach (var key in tabs) if (places.FirstOrDefault(p => p.Key == key) is { } p) Add(p);
        SideBar.Children.Add(new Border { Height = 1, Margin = new Thickness(6, 8, 6, 8), Style = Make.Style("KRule") });
        if (_wide) SideBar.Children.Add(new TextBlock { Text = "More", Style = Make.Style("KSectionTitle"), Margin = new Thickness(16, 0, 0, 4) });
        foreach (var p in places.Where(p => !tabs.Contains(p.Key))) Add(p);

        var place = places.FirstOrDefault(p => p.Key == here);
        var show = place is { Views.Count: > 1 } && here != "settings";
        ViewsBar.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        ViewsList.Children.Clear();
        if (!show) return;
        foreach (var v in place!.Views)
        {
            var on = v.To == PageMap.ViewOf(_at);
            var button = new Button
            {
                Content = new TextBlock { Text = v.Label, FontWeight = on ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal },
                Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), CornerRadius = new CornerRadius(0), Padding = new Thickness(12, 7, 12, 7),
                Style = Make.Style("KTab"), BorderThickness = new Thickness(0, 0, 0, on ? 3 : 0),
            };
            AutomationProperties.SetName(button, on ? $"{v.Label}, open now" : v.Label);
            button.Click += (_, _) => Go(v.To);
            ViewsList.Children.Add(button);
        }
    }

    // ── Menu, search and accounts ───────────────────────────────────────────

    private void Sheet(FrameworkElement at, UIElement content, bool left, double width = 380)
    {
        _flyout?.Hide();
        _flyout = new Flyout
        {
            Content = new ScrollViewer { Content = content, Width = width, MaxHeight = Math.Max(300, Root.ActualHeight - 130), HorizontalScrollMode = ScrollMode.Disabled, Padding = new Thickness(4, 4, 12, 4) },
            Placement = left ? Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedLeft : Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedRight,
        };
        _flyout.ShowAt(at);
    }

    private void OnMenuClicked(object sender, RoutedEventArgs e) => ShowMenu();

    /// <summary>
    /// The menu (Android's AppMenuUi.kt): one row for each group that is not on the
    /// bar. A group with several pages lists them in the same place, with a way back.
    /// </summary>
    private void ShowMenu()
    {
        var tabs = Places.Tabs(DesktopSession.State.Tabs);
        var here = PageMap.PlaceOf(_at)?.Key;
        var menu = Make.Stack(4);
        void Front(string? from)
        {
            menu.Children.Clear();
            menu.Children.Add(Make.Heading(_brand.Name));
            var search = Make.Button("Search markets, pages and features", ShowSearch);
            search.HorizontalAlignment = HorizontalAlignment.Stretch;
            menu.Children.Add(search);
            foreach (var p in DesktopSession.Member.Places.Where(p => !tabs.Contains(p.Key)))
            {
                var opens = p.Views.Count > 1 && p.Key != "settings";
                var row = MenuRow(p.FullName, p.Line, p.Glyph, p.Key == here, opens, opens ? () => Inside(p) : () => Go(p.To));
                menu.Children.Add(row);
                if (p.Key == from) FocusWhenShown(row);
            }
            menu.Children.Add(SignedIn(DesktopSession.Account));
            menu.Children.Add(Make.Button("Exit", DesktopSession.ExitAll, "Exit. Closes every window, Ctrl+Q"));
        }
        void Inside(Place p)
        {
            menu.Children.Clear();
            var back = Make.Button("‹ Menu", () => Front(p.Key), "Back to the menu");
            menu.Children.Add(back);
            menu.Children.Add(Make.Heading(p.FullName));
            foreach (var v in p.Views) menu.Children.Add(MenuRow(v.Label, v.Line, "", v.To == PageMap.ViewOf(_at), false, () => Go(v.To)));
            FocusWhenShown(back);
        }
        Front(null);
        Sheet(MenuButton, menu, left: true);

        // The row that was pressed is gone, so the keyboard is put on what replaced it.
        static void FocusWhenShown(Button b) => b.Loaded += (_, _) => b.Focus(FocusState.Programmatic);

        UIElement SignedIn(AccountService account) => account.Auth.State is HubAuthState.SignedIn who
            ? Make.Row(Make.Text($"Signed in as {(who.Name.Trim().Length > 0 ? who.Name : who.Email)}", "KReason"),
                Make.Work("Sign out", async () => { await account.SignOutAsync(); _flyout?.Hide(); }, DesktopSession.Tell, busy: "Signing out…"), line: false)
            : Make.Row(Make.Text("Signed out", "KReason"), Make.Button("Sign in", () => Go("/settings/accounts", "sign-in")), line: false);
    }

    private static Button MenuRow(string name, string line, string glyph, bool here, bool opens, Action open)
    {
        var words = Make.Stack(1, Make.Text(name, "KRowTitle"), line.Length > 0 ? Make.Text(line, "KReason") : null);
        words.VerticalAlignment = VerticalAlignment.Center;
        // The place you are in has a bar beside it, not only another colour.
        var mark = new Border { Width = 3, CornerRadius = new CornerRadius(2), Opacity = here ? 1 : 0, Style = Make.Style("KMark") };
        var grid = new Grid { ColumnSpacing = 12 };
        foreach (var part in new FrameworkElement?[] { mark, glyph.Length > 0 ? new FontIcon { Glyph = glyph, FontSize = 17, Width = 22 } : null, words, opens ? new FontIcon { Glyph = "\uE76C", FontSize = 11, Opacity = 0.6 } : null })
        {
            if (part is null) continue;
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = part == words ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
            Grid.SetColumn(part, grid.ColumnDefinitions.Count - 1);
            grid.Children.Add(part);
        }
        var button = new Button
        {
            Content = grid, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, BorderThickness = new Thickness(0),
            Padding = new Thickness(4, 6, 10, 7), MinHeight = 50, Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
        };
        AutomationProperties.SetName(button, $"{name}. {line}{(here ? ". Open now" : "")}{(opens ? ". Shows its pages" : "")}");
        button.Click += (_, _) => open();
        return button;
    }

    private void OnSearchClicked(object sender, RoutedEventArgs e) => ShowSearch();

    private void OnAskAiClicked(object sender, RoutedEventArgs e) => ShowQuickAi(startVoice: false);

    private void OnTalkAiClicked(object sender, RoutedEventArgs e) => ShowQuickAi(startVoice: true);

    private void ShowQuickAi(bool startVoice = false)
    {
        var symbol = !string.IsNullOrWhiteSpace(Chart.Symbol)
            ? Chart.Symbol
            : DesktopSession.Account.Snapshot?.Positions.FirstOrDefault()?.Symbol
              ?? _marketRows.FirstOrDefault().Symbol
              ?? "XAUUSD";
        var tf = Timeframes.IsKnown(Chart.Timeframe) ? Chart.Timeframe : "M15";
        var tfChoices = new[] { ("M5", "M5"), ("M15", "M15"), ("H1", "H1"), ("H4", "H4"), ("D1", "D1") };
        if (!tfChoices.Any(c => c.Item1.Equals(tf, StringComparison.OrdinalIgnoreCase))) tf = "M15";
        var prompt = new TextBox { PlaceholderText = $"Tap Talk or ask about {symbol}, a headline, or risk…", AcceptsReturn = false };
        AutomationProperties.SetName(prompt, "Ask AI prompt");
        var tfPick = Make.Pick("Timeframe", tfChoices, tf, v => tf = v, 110);
        var symBox = new TextBox { Text = symbol, Width = 110 };
        AutomationProperties.SetName(symBox, "Symbol");
        var speakReplies = true;
        var listening = false;
        var output = new StackPanel { Spacing = 8 };
        output.Children.Add(Make.Text(startVoice ? "Listening… speak your question now." : "Ask about the trend, the price, support and resistance, or how much to risk.", "KReason"));

        async Task RunRoute(string q, bool useHub = false, bool speakOut = false)
        {
            // Nothing asked, nothing answered.
            if (string.IsNullOrWhiteSpace(q)) return;
            output.Children.Clear();
            output.Children.Add(Make.Text(useHub ? "Routing via Hub server…" : "Running on-device local AI…", "KReason"));
            try
            {
                var snap = DesktopSession.Account.Snapshot;
                var activeSym = string.IsNullOrWhiteSpace(symBox.Text) ? symbol : symBox.Text.Trim().ToUpperInvariant();
                if (!useHub)
                {
                    var chartBars = activeSym.Equals(Chart.Symbol, StringComparison.OrdinalIgnoreCase)
                        && tf.Equals(Chart.Timeframe, StringComparison.OrdinalIgnoreCase)
                        && Chart.LoadedBars.Count >= 60
                        ? Chart.LoadedBars
                        : null;
                    // The range comes from the account's own broker, or not at all.
                    System.Text.Json.Nodes.JsonNode? ranges = null;
                    if (DesktopSession.Account.Now is { } trading)
                        try
                        {
                            var said = await DesktopSession.Account.AskAsync(trading, HttpMethod.Get, $"/price-range?symbol={Uri.EscapeDataString(activeSym)}");
                            if (said.Status is >= 200 and < 300) ranges = System.Text.Json.Nodes.JsonNode.Parse(said.Body);
                        }
                        catch (Exception) { /* The answer says there is none. */ }
                    var local = await LocalEdgeAiService.RouteLocalAsync(activeSym, tf, q, snap, preloadedBars: chartBars,
                        chartQuoteMs: activeSym.Equals(Chart.Symbol, StringComparison.OrdinalIgnoreCase) ? Chart.LatestQuote?.UpdatedMs : null, ranges: ranges);
                    ApplyLocalAiChartActions(local.Symbol, local.ChartActions);
                    var glyph = local.Action == "BUY" ? "▲ BUY" : local.Action == "SELL" ? "▼ SELL" : "No buy or sell call";
                    output.Children.Clear();
                    if (!string.IsNullOrWhiteSpace(q))
                        output.Children.Add(Make.Text($"“{q.Trim()}”", "KReason"));
                    if (local.AboutATrade) output.Children.Add(Make.Text($"{glyph}{(local.Action == "WAIT" ? "" : $" · {(int)Math.Round(local.Confidence * 100)}%")} ({local.Symbol} {local.Timeframe} · {local.PrimaryExpert})", "KSectionTitle"));
                    if (local.AboutATrade) output.Children.Add(Make.Text($"{local.Source} · {local.LatencyMs} ms · Margin Shield: {local.MarginStatus} — {local.MarginNote}", "KReason"));
                    output.Children.Add(Make.Text(local.Answer));
                    foreach (var b in local.Bullets)
                        output.Children.Add(Make.Text("• " + b, "KReason"));
                    if (speakOut && speakReplies && local.Intent != "unclear")
                        _ = LocalVoiceService.SpeakAsync(local.Action == "WAIT" ? local.Answer : $"{local.Action} on {local.Symbol} at {(int)Math.Round(local.Confidence * 100)} percent. {local.Answer}");
                    return;
                }
                var body = new JsonObject
                {
                    ["symbol"] = activeSym,
                    ["timeframe"] = tf,
                };
                if (!string.IsNullOrWhiteSpace(q)) body["prompt"] = q.Trim();
                if (snap?.Equity is > 0) body["account_equity"] = snap.Equity;
                if (snap?.MarginFree is >= 0) body["free_margin"] = snap.MarginFree;
                if (snap?.Margin is >= 0) body["used_margin"] = snap.Margin;
                var raw = await DesktopSession.Account.Hub.AskAsync(HttpMethod.Post, "/v1/ai/route", body);
                var action = J.S(raw, "action");
                var conf = (int)Math.Round(J.D(raw, "confidence") * 100);
                var expert = J.S(raw, "primary_expert");
                var mg = J.O(raw, "margin_guard");
                var mgStatus = J.S(mg, "status");
                var mgNote = J.S(mg, "note");
                var answer = J.S(raw, "answer");
                var hGlyph = action == "BUY" ? "▲ BUY" : action == "SELL" ? "▼ SELL" : "No buy or sell call";

                output.Children.Clear();
                var aboutATrade = J.S(raw, "intent") is "why_signal" or "draw_entry";
                if (aboutATrade) output.Children.Add(Make.Text($"{hGlyph}{(action == "WAIT" ? "" : $" · {conf}%")} ({J.S(raw, "symbol")} {J.S(raw, "timeframe")} · {expert})", "KSectionTitle"));
                if (aboutATrade) output.Children.Add(Make.Text($"Hub Route · Margin Shield: {mgStatus} — {mgNote}", "KReason"));
                if (!string.IsNullOrWhiteSpace(answer)) output.Children.Add(Make.Text(answer));
                foreach (var b in J.Words(raw, "bullets").Take(4))
                    output.Children.Add(Make.Text("• " + b, "KReason"));
            }
            catch (Exception ex)
            {
                output.Children.Clear();
                output.Children.Add(Make.Text($"AI router error: {ex.Message}", "KReason"));
            }
        }

        var talkBtn = new Button { Content = "Talk", Style = (Style)Application.Current.Resources["KPrimaryButton"] };
        async Task RunVoiceAsync()
        {
            if (listening) return;
            listening = true;
            LocalVoiceService.StopSpeaking();
            talkBtn.IsEnabled = false;
            talkBtn.Content = "Listening…";
            output.Children.Clear();
            output.Children.Add(Make.Text($"Listening… ask about {symBox.Text.Trim().ToUpperInvariant()} or any market.", "KReason"));
            try
            {
                var (heard, err) = await LocalVoiceService.ListenOnceAsync();
                if (!string.IsNullOrWhiteSpace(heard))
                {
                    prompt.Text = heard;
                    await RunRoute(heard, useHub: false, speakOut: true);
                }
                else if (!string.IsNullOrWhiteSpace(err))
                {
                    output.Children.Clear();
                    output.Children.Add(Make.Text(err, "KReason"));
                }
            }
            finally
            {
                listening = false;
                talkBtn.IsEnabled = true;
                talkBtn.Content = "Talk";
            }
        }
        talkBtn.Click += async (_, _) => await RunVoiceAsync();

        var askBtn = new Button { Content = "Route" };
        askBtn.Click += async (_, _) => await RunRoute(prompt.Text, useHub: false);
        var hubBtn = new Button { Content = "Hub" };
        hubBtn.Click += async (_, _) => await RunRoute(prompt.Text, useHub: true);
        var voiceToggle = new Button { Content = "Voice on" };
        voiceToggle.Click += (_, _) =>
        {
            speakReplies = !speakReplies;
            voiceToggle.Content = speakReplies ? "Voice on" : "Muted";
            if (!speakReplies) LocalVoiceService.StopSpeaking();
        };
        prompt.KeyDown += async (_, ev) =>
        {
            if (ev.Key == global::Windows.System.VirtualKey.Enter) { ev.Handled = true; await RunRoute(prompt.Text, useHub: false); }
        };
        var fullDesk = new Button { Content = "Open full AI Desk" };
        fullDesk.Click += (_, _) => { LocalVoiceService.StopSpeaking(); _flyout?.Hide(); Go("/ai"); };

        var controls = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        controls.Children.Add(symBox);
        controls.Children.Add(tfPick);
        controls.Children.Add(talkBtn);
        controls.Children.Add(askBtn);
        controls.Children.Add(hubBtn);

        var drawBtn = new Button { Content = "Draw levels" };
        drawBtn.Click += async (_, _) => await RunRoute($"Draw entry, stop loss, and target lines for {symBox.Text.Trim().ToUpperInvariant()} {tf}", useHub: false);
        var clearBtn = new Button { Content = "Clear AI lines" };
        clearBtn.Click += async (_, _) => await RunRoute($"Clear AI lines on {symBox.Text.Trim().ToUpperInvariant()}", useHub: false);
        var quickRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        quickRow.Children.Add(drawBtn);
        quickRow.Children.Add(clearBtn);

        var footer = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        footer.Children.Add(voiceToggle);
        footer.Children.Add(fullDesk);

        Sheet(startVoice ? TalkAiButton : AskAiButton, Make.Stack(10, Make.Heading($"{_brand.Name} AI"), controls, quickRow, prompt, output, footer), left: false, width: 460);
        prompt.Loaded += (_, _) =>
        {
            prompt.Focus(FocusState.Programmatic);
            if (startVoice) _ = RunVoiceAsync();
        };
    }

    private static void ApplyLocalAiChartActions(string symbol, IReadOnlyList<LocalChartAction> actions)
    {
        if (actions.Count == 0) return;
        var set = DesktopSession.DrawingsFor(symbol);
        var nowSec = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var changed = false;
        foreach (var act in actions)
        {
            if (act.Type == "clear_ai_drawings")
            {
                var toRemove = set.Items.Where(d => d.Id.StartsWith("ai-", StringComparison.OrdinalIgnoreCase)).ToList();
                foreach (var d in toRemove) { set.Remove(d); changed = true; }
            }
            else if (act.Type == "draw_hline" && double.IsFinite(act.Price) && act.Price > 0)
            {
                var id = act.Id.StartsWith("ai-", StringComparison.OrdinalIgnoreCase) ? act.Id : $"ai-{act.Id}";
                var old = set.Items.FirstOrDefault(d => d.Id.Equals(id, StringComparison.OrdinalIgnoreCase));
                if (old is not null) set.Remove(old);
                set.Add(new Drawing(DrawingKind.Horizontal, nowSec, act.Price, nowSec, act.Price)
                {
                    Id = id,
                    Colour = Drawing.IsColour(act.ColorHex) ? act.ColorHex : "#D9A441",
                    Width = act.Dashed ? 1 : 2,
                    Words = Drawing.Plain(act.Label),
                });
                changed = true;
            }
        }
        if (changed) DesktopSession.OnDrawingsChanged(symbol);
    }

    private void ShowSearch()
    {
        var places = DesktopSession.Member.Places;
        var markets = (DesktopSession.Account.Snapshot?.Specs.Keys.Select(EngineSnapshot.Plain) ?? Enumerable.Empty<string>()).Concat(_marketRows.Select(r => r.Symbol)).Distinct().ToList();
        void Open(Found f)
        {
            _flyout?.Hide();
            if (f.Market is { } m) ShowMarket(m);
            else Go(f.To, f.Setting);
        }
        var box = new TextBox { PlaceholderText = "A market, a page or what you want to do" };
        AutomationProperties.SetName(box, "Search");
        var results = new StackPanel();
        var found = new List<Found>();
        void Show()
        {
            found = Places.Search(box.Text, places, markets);
            results.Children.Clear();
            if (found.Count == 0) results.Children.Add(Make.Text($"Nothing found for “{box.Text.Trim()}”. Try a market such as XAUUSD, or a word such as alerts."));
            foreach (var f in found) results.Children.Add(SettingsSearch.Row(f, () => Open(f)));
        }
        box.TextChanged += (_, _) => Show();
        box.KeyDown += (_, e) => { if (e.Key == global::Windows.System.VirtualKey.Enter && found.Count > 0) { e.Handled = true; Open(found[0]); } };
        Show();
        Sheet(SearchButton, Make.Stack(10, Make.Heading("Search"), box, results), left: false, width: 420);
        box.Loaded += (_, _) => box.Focus(FocusState.Programmatic);
    }

    private void OnAccountButtonClicked(object sender, RoutedEventArgs e) => Sheet(AccountButton, new AccountSheet(() => _flyout?.Hide()), left: false, width: 400);

    private void OpenChartWindow()
    {
        if (!DesktopSession.CanOpenChartWindow)
        {
            DesktopSession.Tell($"{DesktopState.MaxChartWindows} chart windows are open, which is the most the app keeps. Close one to open another.");
            return;
        }
        DesktopSession.OpenChartWindow(Chart.Symbol, Chart.Timeframe, beside: Frame.RestoredBounds, view: Chart.View);
    }

    // ── Status and notes ────────────────────────────────────────────────────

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
        var text = AccountView.StatusLine(DesktopSession.Account.Active, DesktopSession.Account.Status, prices);
        if (StatusText.Text != text) StatusText.Text = text;
    }

    private void OnNotice(string words) => DispatcherQueue.TryEnqueue(() =>
    {
        ToastText.Text = words;
        Toast.Visibility = Visibility.Visible;
        Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.FromElement(ToastText)?.RaiseAutomationEvent(Microsoft.UI.Xaml.Automation.Peers.AutomationEvents.LiveRegionChanged);
        _toastTimer.Stop();
        _toastTimer.Start();
    });

    private void OnToastClosed(object sender, RoutedEventArgs e) => HideToast();

    private void HideToast()
    {
        _toastTimer.Stop();
        Toast.Visibility = Visibility.Collapsed;
    }

    // ── The account in use ──────────────────────────────────────────────────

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

    /// <summary>The account button and the card beside the chart, from what the engine last reported.</summary>
    private void ShowAccount()
    {
        var service = DesktopSession.Account;
        var account = service.Active;
        var status = service.Status;
        var snapshot = service.Snapshot;
        var shows = service.ShowsBroker && snapshot is not null;
        var armed = shows && service.TradingOn;
        // Asked every second while an engine runs: only what changed is drawn again.
        var shape = string.Join("|", account?.Id, account?.Name, account?.ViewOnly, status?.Link, status?.Title, status?.Detail, shows, armed,
            shows ? Money.Format(snapshot!.Balance, snapshot.Currency) + Money.Format(snapshot.Equity, snapshot.Currency) : "", Root.ActualTheme, DesktopSession.Palette);
        if (shape == _accountShape) return;
        _accountShape = shape;
        var colours = ChartColours.For(Root.ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
        if (account is null || status is null)
        {
            AccountButtonMark.Text = "○";
            AccountButtonMark.Foreground = Ui.Brush(colours.TextMuted);
            AccountButtonText.Text = "No account";
            AutomationProperties.SetName(AccountButton, "Account: no account in use");
            SideAccount.Child = Make.Card(Make.Heading("○ No account in use"), Make.Text("The chart shows live public prices. Add your MT5 account, or a paper one with pretend money, to trade."),
                Make.Button("Add an account", () => Go("/settings/accounts"), primary: true));
            return;
        }
        // A shape as well as a colour: filled for connected, hollow for waiting, a triangle for a problem.
        var (mark, colour) = status.Link switch
        {
            Link.Connected => ("●", colours.Up),
            Link.Connecting => ("○", colours.TextMuted),
            _ => ("▲", colours.Down),
        };
        var trading = Arming.Word(account.Paper, account.ViewOnly, armed);
        AccountButtonMark.Text = mark;
        AccountButtonMark.Foreground = Ui.Brush(colour);
        AccountButtonText.Text = $"{account.Name} · {account.Kind} · {(shows ? trading.Length > 0 ? trading : "Pretend money" : status.Title.TrimEnd('…'))}";
        AutomationProperties.SetName(AccountButton, $"Account: {account.Name}, {account.Kind}, {status.Title}{(shows && trading.Length > 0 ? $", {trading}" : "")}");
        ToolTipService.SetToolTip(AccountButton, $"{account.Name}: {status.Title}");
        SideAccount.Child = Make.Card(
            Make.Heading($"{mark} {account.Name}"), Make.Text($"{account.Kind}. {status.Title}.", "KReason"),
            shows ? Make.Figures(("Balance", Money.Format(snapshot!.Balance, snapshot.Currency), null), ("Equity", Money.Format(snapshot.Equity, snapshot.Currency), null)) : Make.Text(status.Detail),
            !shows || account.ViewOnly ? null : account.Paper ? armed ? null : Make.Text($"{Arming.Off(true).Why} {service.PaperTrouble}".Trim()) : Make.Text(armed ? "● Armed: orders go to this account." : "○ Disarmed: nothing can be sent."),
            Make.Wrapped(
                !shows || account.ViewOnly ? null : armed ? account.Paper ? null : Make.Button("Disarm", () => _ = TradeActions.DisarmAsync()) : Make.Button(Arming.Off(account.Paper).Fix, () => _ = TradeActions.ArmAsync(Root.XamlRoot), primary: true),
                Make.Button(status.Link == Link.Down ? "Open accounts" : "Trades", () => Go(status.Link == Link.Down ? "/settings/accounts" : "/trade"))));
    }

    private void OnAppearanceChanged()
    {
        Frame.ApplyTheme();
        ShowAccount();
        ShowPlaces();
    }

    // ── The market list beside the chart ────────────────────────────────────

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
