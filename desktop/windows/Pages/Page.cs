using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>
/// One page of the main window. It is made when it is opened and let go of when
/// another is, so nothing on it can be left over from another account.
/// </summary>
internal abstract class Page : UserControl
{
    private readonly DispatcherTimer _again = new();
    private bool _queued;

    protected Page(string intro = "", double every = 0)
    {
        if (intro.Length > 0) Body.Children.Add(Make.Text(intro, "KReason"));
        Body.Children.Add(Note);
        Content = Body;
        if (every > 0)
        {
            _again.Interval = TimeSpan.FromSeconds(every);
            _again.Tick += (_, _) => Again();
        }
        Loaded += (_, _) =>
        {
            Account.Changed += Queue;
            DesktopSession.AppearanceChanged += Queue;
            ActualThemeChanged += OnTheme;
            if (every > 0) _again.Start();
            Shown();
            Live();
        };
        Unloaded += (_, _) =>
        {
            Account.Changed -= Queue;
            DesktopSession.AppearanceChanged -= Queue;
            ActualThemeChanged -= OnTheme;
            _again.Stop();
            Gone();
        };
    }

    protected StackPanel Body { get; } = new() { Spacing = 14 };
    protected TextBlock Note { get; } = Make.Says();
    protected static AccountService Account => DesktopSession.Account;
    protected static HubClient Hub => DesktopSession.Account.Hub;
    protected static bool SignedIn => DesktopSession.Account.Auth.SignedIn;

    /// <summary>The words of the last thing done here.</summary>
    /// <summary>What this page scrolls in, while it is on screen.</summary>
    private ScrollViewer? Around
    {
        get
        {
            DependencyObject? around = IsLoaded ? this : null;
            while (around is not null and not ScrollViewer) around = Microsoft.UI.Xaml.Media.VisualTreeHelper.GetParent(around);
            return around as ScrollViewer;
        }
    }

    protected void ToTop() => Around?.ChangeView(null, 0, null, true);

    /// <summary>Says how something went at the top of the page, and as a note over it when the top is scrolled out of sight.</summary>
    protected void Say(string words)
    {
        Make.Say(Note, words);
        if (words.Length > 0 && Around is { } view && Note.TransformToVisual(view).TransformPoint(new()).Y < 0) DesktopSession.Tell(words);
    }

    /// <summary>The page is on screen.</summary>
    protected virtual void Shown() { }
    protected virtual void Gone() { }
    /// <summary>The account in use changed, or its prices or trades did. On the page's thread, a few times a second at most.</summary>
    protected virtual void Live() { }
    /// <summary>Time to look again at what does not announce itself.</summary>
    protected virtual void Again() { }

    private void OnTheme(FrameworkElement sender, object args) => Live();

    protected void Queue()
    {
        if (_queued) return;
        _queued = true;
        if (!DispatcherQueue.TryEnqueue(() => { _queued = false; if (IsLoaded) Live(); })) _queued = false;
    }

    protected static Task<JsonNode?> HubAsync(HttpMethod method, string path, JsonNode? body = null) => Hub.AskAsync(method, path, body);

    /// <summary>The engine of the account in use. What it refuses is an exception with its reason in words.</summary>
    protected static async Task<JsonNode?> CoreAsync(HttpMethod method, string path, JsonNode? body = null, Trading? on = null)
    {
        on ??= Account.Now ?? throw new InvalidOperationException("The account is not connected yet.");
        var a = await Account.AskAsync(on, method, path, body);
        if (a.Status is < 200 or >= 300) throw new InvalidOperationException(EngineWords.Refusal(a));
        try { return string.IsNullOrWhiteSpace(a.Body) ? null : JsonNode.Parse(a.Body); }
        catch (System.Text.Json.JsonException) { throw new InvalidOperationException("The answer could not be read."); }
    }

    /// <summary>Changes part of the account's settings over the engine's newest copy, so nothing changed elsewhere meanwhile is put back.</summary>
    protected static async Task ChangeSettingsAsync(Trading on, Action<JsonObject> change)
    {
        var settings = await CoreAsync(HttpMethod.Get, "/settings", on: on) as JsonObject ?? throw new InvalidOperationException("The answer had no settings.");
        change(settings);
        await CoreAsync(HttpMethod.Put, "/settings", settings, on);
    }

    /// <summary>What to show in place of an account's page while there is none to show, or null when there is.</summary>
    protected static UIElement? NeedsAccount(string words)
    {
        if (Account.Active is not { } a)
            return Make.Card(Make.Heading("No account in use"), Make.Text(words), Make.Wrapped(Make.Button("Add an account", () => DesktopSession.Go("/settings/accounts"), primary: true)));
        if (Account.Now is not null) return null;
        var status = Account.Status;
        return Make.Card(Make.Heading($"{a.Name}: {status?.Title}"), Make.Text(status?.Detail is { Length: > 0 } why ? why : words), Make.Wrapped(Make.Button("Open accounts", () => DesktopSession.Go("/settings/accounts"))));
    }

    protected static UIElement? NeedsSignIn(string words) => SignedIn ? null
        : Make.Card(Make.Heading("You are signed out"), Make.Text(words), Make.Wrapped(Make.Button("Sign in", () => DesktopSession.Go("/settings/accounts", "sign-in"), primary: true)));

    protected static void Open(string url)
    {
        if (Uri.TryCreate(url, UriKind.Absolute, out var uri) && uri.Scheme is "https" or "http" or "mailto") _ = global::Windows.System.Launcher.LaunchUriAsync(new Uri(url));
    }

    /// <summary>A page of the brand's website, for the few things that are only there.</summary>
    protected static string Site(string path) => (DesktopSession.Brand.HubUrl.Length > 0 ? HubAddress.BaseUrl(DesktopSession.Brand.HubUrl) : Hub.Base).TrimEnd('/') + path;

    protected static string Ms(long ms) => Make.When(ms / 1000);

    /// <summary>▲ or ▼ with the sign, so a result never rests on colour.</summary>
    protected TextBlock Result(double value, string currency, string style = "KRowTitle")
    {
        var t = Make.Text(Money.Words(value, currency), style);
        if (Make.ResultColour(this, value) is { } c) t.Foreground = Ui.Brush(c);
        return t;
    }

    /// <summary>A share of a limit: a bar, with its figure in words beside it.</summary>
    protected static StackPanel Gauge(string label, double percent, string words)
    {
        var bar = new ProgressBar { Minimum = 0, Maximum = 100, Value = Math.Clamp(percent, 0, 100) };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(bar, $"{label}: {words}");
        return Make.Stack(4, Make.Row(Make.Text(label), Make.Text(words, "KRowTitle"), line: false), bar);
    }
}

/// <summary>Something that has to be fetched: it says so while it loads, and says why with a way to try again when it does not.</summary>
internal sealed partial class Loader : UserControl
{
    private readonly string _what;
    private readonly Func<Task<UIElement?>> _load;
    private int _version;
    private bool _has;

    public Loader(string what, Func<Task<UIElement?>> load, bool now = true)
    {
        _what = what;
        _load = load;
        if (now) Loaded += (_, _) => { if (!_has) _ = ReloadAsync(); };
    }

    public static Loader Hub(string what, string path, Func<JsonNode?, UIElement?> show) =>
        new(what, async () => show(await DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, path)));

    /// <summary>Fetches again. What is showing stays until the new answer is there; when that fails, it says the old one is old.</summary>
    public async Task ReloadAsync()
    {
        var version = ++_version;
        if (!_has) Content = Make.Text($"Loading {_what}…", "KReason");
        try
        {
            var shown = await _load();
            if (version != _version) return;
            Content = shown;
            _has = true;
        }
        catch (Exception e)
        {
            if (version != _version) return;
            if (_has) { DesktopSession.Tell($"Could not refresh {_what}. {Make.Problem(e)}"); return; }
            Content = Make.Stack(8, Make.Text($"▲ Could not load {_what}. {Make.Problem(e)}"), Make.Wrapped(Make.Button("Try again", () => _ = ReloadAsync(), $"Try again to load {_what}")));
        }
    }
}
