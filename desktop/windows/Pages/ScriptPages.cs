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
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The member's scripts, and the marketplace of everyone's.</summary>
internal sealed partial class ScriptsPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 12 };
    private string _query = "", _kind = "", _sort = "trending";
    private bool _verified;
    private Loader? _list;

    public ScriptsPage(string which) : base("Scripts draw on your charts. They cannot place orders by themselves.")
    {
        var market = which == "market";
        Body.Children.Add(Make.Wrapped(Make.Button("Write a script", () => DesktopSession.Go("/scripts/studio"), primary: true)));
        Body.Children.Add(_place);
        if (market) Market(); else Mine();
    }

    private void Mine()
    {
        _place.Children.Add(OnCharts());
        if (!SignedIn) { _place.Children.Add(Make.Text("Sign in to see the scripts saved with your account and to install others.", "KReason")); return; }
        _place.Children.Add(_list = Loader.Hub("your saved scripts", "/v1/scripts?scope=mine&q=", n => Make.Card(new UIElement?[] { Make.Heading("Saved with your account"), Make.Text("Scripts you published or keep on the hub. They can be shared with others.", "KReason") }
            .Concat(J.List(n, "scripts") is { Count: > 0 } all ? all.Select(MineRow) : new UIElement?[] { Make.Text("None yet. Write a script, then choose “Save with my account”.") }).ToArray())));
        _place.Children.Add(Loader.Hub("the examples", "/v1/scripts/examples", n =>
        {
            var examples = J.List(n, "pine_examples");
            return examples.Count == 0 ? null : Make.Card(examples.Select(e => (UIElement?)Make.Row(J.S(e, "name"), J.S(e, "description"), Make.Button("Open", () => StudioPage.Begin(J.S(e, "source")), $"Open the example {J.S(e, "name")}"))).Prepend(Make.Heading("Examples to start from")).ToArray());
        }));
    }

    protected override void Shown() => DesktopSession.Scripts.Changed += Again2;
    protected override void Gone() => DesktopSession.Scripts.Changed -= Again2;

    /// <summary>The scripts on the charts changed, here or in another app.</summary>
    private void Again2() => DispatcherQueue.TryEnqueue(() => { if (IsLoaded && _place.Children.Count > 0 && _place.Children[0] is Border { Tag: "charts" }) _place.Children[0] = OnCharts(); });

    private Border OnCharts()
    {
        var book = DesktopSession.Scripts;
        var rows = new List<UIElement?> { Make.Heading("On your charts") };
        void Try(Action change) { try { change(); } catch (InvalidOperationException e) { Say("▲ " + e.Message); } }
        foreach (var (s, on) in book.Own.Select(s => (s, true)).Concat(book.Shelf.Select(s => (s, false))))
            rows.Add(Make.Row(s.Title, on ? s.Enabled ? "Yours. On every chart" : "Yours. On the chart, hidden" : "Yours. Not on the chart", Make.Line(6,
                Make.Button("Edit", () => DesktopSession.Go("/scripts/studio/own/" + s.Id), $"Edit {s.Title}"),
                Make.Button(on ? "Take off" : "Add", () => Try(() => { if (on) book.TakeOff(s.Id); else book.Save(s with { Enabled = true }); }), on ? $"Take {s.Title} off the charts" : $"Add {s.Title} to the charts"),
                Make.Work("Delete", async () => { if (await Make.AskAsync(XamlRoot, $"Delete {s.Title}?", "Its code is deleted from all your apps. This cannot be undone.", "Delete", danger: true)) book.Delete(s.Id); }, Say, $"Delete {s.Title}"))));
        foreach (var s in book.Installed)
            rows.Add(Make.Row(s.Title, "Installed from the marketplace", Make.Work("Take off", async () => { await book.InstallAsync(ScriptShelf.HubId(s.Id)!.Value, false); Say($"{s.Title} is off your charts."); }, Say, $"Take {s.Title} off the charts")));
        if (rows.Count == 1) rows.Add(Make.Text("None yet. Write one, or add one from the marketplace."));
        var card = Make.Card(rows.ToArray());
        card.Tag = "charts";
        return card;
    }

    private Border MineRow(JsonObject s)
    {
        var (id, name) = (J.L(s, "id"), J.S(s, "name"));
        return Make.Row(name, $"{ScriptWords.Kind(s)}. Version {J.D(s, "version"):0}. Seen by: {ScriptWords.Audiences.FirstOrDefault(a => a.Key == J.S(s, "visibility")).Words ?? J.S(s, "visibility")}. {ScriptWords.Tier(s)}.", Make.Line(6,
            Make.Button("Edit", () => DesktopSession.Go($"/scripts/studio/{id}"), $"Edit {name}"),
            Make.Work("Delete", async () =>
            {
                if (!await Make.AskAsync(XamlRoot, $"Delete {name}?", "Members who installed it lose it too. This cannot be undone.", "Delete", danger: true)) return;
                await HubAsync(HttpMethod.Delete, $"/v1/scripts/{id}");
                await _list!.ReloadAsync();
                await DesktopSession.Scripts.RefreshAsync();
                Say($"{name} is deleted.");
            }, Say, $"Delete {name}")));
    }

    private void Market()
    {
        if (NeedsSignIn("The marketplace shows here once you are signed in.") is { } none) { _place.Children.Add(none); return; }
        var search = Make.Field("Search the marketplace", "", hint: "Name, or what it draws", width: 260);
        var wait = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(350) };
        wait.Tick += (_, _) => { wait.Stop(); _query = search.Text.Trim(); _ = _list!.ReloadAsync(); };
        search.TextChanged += (_, _) => { wait.Stop(); wait.Start(); };
        _list = new Loader("the marketplace", async () =>
        {
            var found = J.List(await HubAsync(HttpMethod.Get, $"/v1/scripts/marketplace?q={Uri.EscapeDataString(_query)}{(_kind.Length > 0 ? "&kind=" + _kind : "")}&sort={_sort}{(_verified ? "&verified_only=true" : "")}"), "scripts");
            return found.Count == 0 ? Make.Text(_query.Trim().Length == 0 && _kind.Length == 0 && !_verified ? "Nothing is published yet. Yours can be the first." : "No script matches. Try fewer words, or show all.") : Make.Stack(12, found.Select(s => (UIElement?)Card(s)).ToArray());
        });
        _place.Children.Add(Make.Wrapped(search,
            Make.Pick("Kind", new[] { ("", "All"), ("indicator", "Indicators"), ("strategy", "Strategies") }, _kind, k => { _kind = k; _ = _list.ReloadAsync(); }, 140),
            Make.Pick("In order of", new[] { ("trending", "Most popular"), ("top_rated", "Best rated"), ("newest", "Newest") }, _sort, k => { _sort = k; _ = _list.ReloadAsync(); }, 160)));
        _place.Children.Add(Make.Switch("Only scripts with a checked test", "", false, on => { _verified = on; _ = _list.ReloadAsync(); }));
        _place.Children.Add(_list);
    }

    private Border Card(JsonObject s)
    {
        var (id, name, installed) = (J.L(s, "id"), J.S(s, "name"), J.B(s, "installed"));
        var trial = J.D(s, "trial_days");
        var standing = ScriptWords.Standing(s);
        var more = new StackPanel { Spacing = 10 };
        var open = false;
        HyperlinkButton? link = null;
        link = Make.Link("More about it", () =>
        {
            open = !open;
            link!.Content = open ? "Show less" : "More about it";
            more.Children.Clear();
            if (open) more.Children.Add(Loader.Hub("this script", $"/v1/scripts/{id}", n => About(n, id, name)));
        }, $"More about {name}");
        return Make.Card(Make.Row(name, $"By {J.S(J.O(s, "owner"), "name")}. {ScriptWords.Kind(s)}. {ScriptWords.Tier(s)}.{(trial > 0 && !J.B(s, "entitled", true) ? $" {trial:0} days to try it." : "")}",
                Make.Work(installed ? "Take off my charts" : trial > 0 && !J.B(s, "entitled", true) ? "Try it on my charts" : "Add to my charts", async () =>
                {
                    await DesktopSession.Scripts.InstallAsync(id, !installed);
                    Say(installed ? $"{name} is off your charts." : $"{name} is on your charts.");
                    await _list!.ReloadAsync();
                }, Say, $"{(installed ? "Take" : "Add")} {name} {(installed ? "off" : "to")} my charts", primary: !installed), line: false),
            J.S(s, "description") is { Length: > 0 } d ? Make.Text(d) : null, standing.Length > 0 ? Make.Text(standing, "KReason") : null, link, more);
    }

    private StackPanel About(JsonNode? n, long id, string name)
    {
        var script = J.O(n, "script");
        var versions = J.List(n, "versions");
        var box = Make.Stack(10);
        if (J.S(n, "source") is { Length: > 0 } source)
        {
            var code = StudioPage.Editor(source, readOnly: true);
            box.Children.Add(Make.Pick("Version", versions.Select(v => (J.S(v, "version"), $"{J.S(v, "version")}, {Ms(J.L(v, "created_ms"))}")), J.S(script, "version"), async v =>
            {
                try { code.Text = J.S(await HubAsync(HttpMethod.Get, $"/v1/scripts/{id}/versions/{v}"), "source"); }
                catch (Exception e) { Say("▲ That version did not open. " + Make.Problem(e)); }
            }, 200));
            box.Children.Add(code);
        }
        else box.Children.Add(Make.Text("Its author keeps the code hidden. It still runs on your charts.", "KReason"));
        var words = Make.Field("Your words about it, if you like", "", width: 280);
        var stars = "5";
        box.Children.Add(Make.Wrapped(
            J.S(n, "source").Length > 0 ? Make.Work("Make my own copy", async () => { var made = await HubAsync(HttpMethod.Post, $"/v1/scripts/{id}/fork", new JsonObject()); DesktopSession.Go($"/scripts/studio/{J.L(J.O(made, "script"), "id")}"); }, Say, $"Make my own copy of {name}") : null,
            J.B(script, "mine") ? Make.Button("Edit", () => DesktopSession.Go($"/scripts/studio/{id}"), $"Edit {name}") : null));
        if (!J.B(script, "mine")) box.Children.Add(Make.Wrapped(Make.Pick("Your rating", new[] { "5", "4", "3", "2", "1" }.Select(x => (x, x + " out of 5")), stars, x => stars = x, 120), words,
            Make.Work("Boost it", async () => { await HubAsync(HttpMethod.Post, $"/v1/scripts/{id}/boost", new JsonObject { ["rating"] = int.Parse(stars), ["review"] = words.Text.Trim() }); Say($"You boosted {name}."); await _list!.ReloadAsync(); }, Say, $"Boost {name}"),
            Make.Work("Take back my boost", async () => { await HubAsync(HttpMethod.Delete, $"/v1/scripts/{id}/boost"); Say("Your boost is taken back."); await _list!.ReloadAsync(); }, Say)));
        return box;
    }
}

/// <summary>The script editor: write or describe a script, see it drawn, test it, put it on the charts, share it, or have the account watch it.</summary>
internal sealed partial class StudioPage : Page
{
    /// <summary>What was typed and not saved, by script, so opening another page does not lose it.</summary>
    private static readonly Dictionary<string, string> Unsaved = new();
    private static (string Source, bool Practice)? _begin;

    private readonly string _own;
    private readonly long _hub;
    private readonly bool _practice;
    private readonly TextBox _code;
    private readonly StackPanel _inputs = new() { Spacing = 8 }, _result = new() { Spacing = 12 };
    private readonly TextBlock _said = Make.Says();
    private readonly PriceChart _chart = new() { Height = 340 };
    private readonly Border _drawn;
    private JsonObject _values = new();
    private string _symbol, _timeframe, _name = "", _about = "", _audience = "private", _tier = "open", _kept = "", _id = "";
    private bool _ticks = true;
    private double _balance = 10_000, _spread = 0.25;

    private string Key => _own.Length > 0 ? _own : _hub.ToString(System.Globalization.CultureInfo.InvariantCulture);

    /// <summary>Opens a new script with this code in it.</summary>
    public static void Begin(string source) { _begin = (source, false); DesktopSession.Go("/scripts/studio"); }

    /// <summary>A lesson's script, on recorded candles so everyone sees the same.</summary>
    public static void Practise(string source) { _begin = (source, true); DesktopSession.Go("/scripts/studio"); }

    public StudioPage(long id) : this("", id) { }
    public StudioPage(string own) : this(own, 0) { }

    private StudioPage(string own, long hub) : base("Write a script, or say what you want and have it written. For learning and testing only: a script and its test can both be wrong.")
    {
        (_own, _hub, _id) = (own, hub, own);
        var start = hub == 0 && own.Length == 0 ? _begin : null;
        _begin = null;
        _practice = start?.Practice == true;
        var chart = DesktopSession.State.Main;
        (_symbol, _timeframe) = _practice ? ("XAUUSD", "H1") : (chart.Symbol.Length > 0 ? chart.Symbol : "XAUUSD", Timeframes.IsKnown(chart.Timeframe) ? chart.Timeframe : "H1");
        var mine = own.Length > 0 ? DesktopSession.Scripts.Find(own) : null;
        if (mine is not null) (_name, _values) = (mine.Title, (JsonObject)mine.Inputs.DeepClone());
        _kept = start?.Source ?? mine?.Source ?? ScriptWords.Starter;
        _code = Editor(start is null && Unsaved.TryGetValue(Key, out var typed) ? typed : _kept);
        _code.TextChanged += (_, _) => { if (Code == _kept) Unsaved.Remove(Key); else if (!_practice) Unsaved[Key] = Code; };
        AutomationProperties.SetName(_chart, "What the script draws");
        _drawn = Make.Card(_chart);
        _drawn.Visibility = Visibility.Collapsed;
        if (own.Length > 0 && mine is null) { Body.Children.Add(Make.Text("▲ That script is no longer on this PC. It may have been deleted in another app.")); return; }
        if (hub > 0) Body.Children.Add(new Loader("the script", async () =>
        {
            var n = await HubAsync(HttpMethod.Get, $"/v1/scripts/{hub}");
            var s = J.O(n, "script");
            if (!J.B(s, "mine") || J.S(n, "source").Length == 0) return Make.Text("▲ Only a script’s author can edit it. Open it in the marketplace to make your own copy.");
            (_name, _about, _audience, _tier) = (J.S(s, "name"), J.S(s, "description"), J.S(s, "visibility"), J.S(s, "access_tier") is { Length: > 0 } t ? t : "open");
            _kept = J.S(n, "source");
            if (!Unsaved.ContainsKey(Key)) _code.Text = _kept;
            return Everything();
        }));
        else Body.Children.Add(Everything());
    }

    private string Code => ScriptWords.Code(_code.Text);

    /// <summary>A box for code: every letter the same width, no spelling marks.</summary>
    public static TextBox Editor(string source, bool readOnly = false)
    {
        var box = new TextBox
        {
            AcceptsReturn = true, Text = source, IsReadOnly = readOnly, IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, TextWrapping = TextWrapping.NoWrap, FontFamily = new FontFamily("Cascadia Mono, Consolas"), FontSize = 13, Height = readOnly ? 220 : 360,
        };
        AutomationProperties.SetName(box, readOnly ? "The script’s code" : "The script’s code, to edit");
        ScrollViewer.SetHorizontalScrollBarVisibility(box, ScrollBarVisibility.Auto);
        ScrollViewer.SetVerticalScrollBarVisibility(box, ScrollBarVisibility.Auto);
        return box;
    }

    private StackPanel Everything()
    {
        void Tell(string words) => Make.Say(_said, words);
        var market = Make.Field("Market", _symbol, x => _symbol = x.Trim().ToUpperInvariant(), width: 120);
        market.IsEnabled = !_practice;
        var frame = Make.Pick("Timeframe", Timeframes.All.Select(t => (t, t)), _timeframe, t => _timeframe = t, 100);
        frame.IsEnabled = !_practice;
        var all = Make.Stack(14,
            Make.Link("Back to my scripts", () => DesktopSession.Go("/scripts")),
            _practice ? Make.Notice("A lesson: it runs on recorded gold candles, one hour each. Run it, change a number, and run it again.") : null,
            Describe(),
            _code,
            _inputs,
            Make.Wrapped(market, frame),
            Make.Wrapped(
                Make.Work("Run it", RunAsync, Tell, primary: true, busy: "Running…"),
                Make.Work("Test it", TestAsync, Tell, busy: "Testing…"),
                Make.Work(_own.Length > 0 ? "Update on my charts" : "Add to my charts", AddAsync, Tell),
                Make.Work("Use as a strategy", StrategyAsync, Tell)),
            _said, _result, _drawn, TestSettings());
        if (!_practice) all.Children.Add(Publish());
        return all;
    }

    private Expander Describe()
    {
        var ask = Make.Field("Say what you want", "", hint: "Example: buy when price breaks the last 20 candles’ high", width: 320);
        var change = new CheckBox { Content = "Change the script below instead of starting again" };
        var summary = Make.Stack(2);
        async Task Write()
        {
            if (!SignedIn) throw new InvalidOperationException("Sign in first: the hub writes the script.");
            if (ask.Text.Trim().Length == 0) throw new InvalidOperationException("Say what the script should do.");
            var body = new JsonObject { ["prompt"] = ask.Text.Trim() };
            if (change.IsChecked == true) body["current_source"] = Code;
            var made = await HubAsync(HttpMethod.Post, "/v1/pine/generate", body);
            if (J.S(made, "source").Trim().Length == 0) throw new InvalidOperationException("No script came back. Say it another way.");
            _code.Text = J.S(made, "source");
            _values = new JsonObject();
            _inputs.Children.Clear();
            summary.Children.Clear();
            foreach (var line in J.Words(made, "summary")) summary.Children.Add(Make.Text("• " + line, "KReason"));
            Make.Say(_said, "Written. Read it, then run it to see what it draws.");
        }
        var chips = Make.Wrapped(ScriptWords.Ideas.Select(i => (UIElement?)Make.Chip(i.Label, false, () => ask.Text = i.Ask)).ToArray());
        return new Expander
        {
            Header = "Describe it and have it written", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = Make.Stack(10, ask, chips, change, Make.Wrapped(Make.Work("Write it", Write, w => Make.Say(_said, "▲ " + w), primary: true, busy: "Writing…")), summary),
        };
    }

    private async Task<IReadOnlyList<Bar>> BarsAsync()
    {
        if (_practice) return DrillCandles.GoldH1;
        if (_symbol.Length == 0) throw new InvalidOperationException("Choose a market first.");
        var bars = Account.ShowsBroker ? await Account.GetBarsAsync(_symbol, _timeframe, 1500) : await DesktopSession.Feed.GetBarsAsync(_symbol, _timeframe, 500);
        return bars.Count > 20 ? bars : throw new InvalidOperationException($"There are not enough candles for {_symbol} yet.");
    }

    private async Task<(ScriptRun Run, IReadOnlyList<Bar> Bars)> DrawAsync()
    {
        var bars = await BarsAsync();
        var run = await ScriptBook.RunAsync(new ChartScript(_id.Length > 0 ? _id : "studio", _name.Length > 0 ? _name : "Script", Code, _values), _symbol, _timeframe, bars);
        Ask(run.Inputs);
        if (run.Problem is { } why) throw new InvalidOperationException("▲ " + why);
        ShowChart(run, bars);
        return (run, bars);
    }

    private void ShowChart(ScriptRun run, IReadOnlyList<Bar> bars)
    {
        _chart.SetView(new ChartView { Volume = "off", Levels = false });
        _chart.SetBars(bars, PriceAxis.DigitsBySize(bars[^1].Close), Timeframes.Seconds(_timeframe), freshView: true);
        _chart.SetScripts(run.Drawn);
        _drawn.Visibility = Visibility.Visible;
    }

    /// <summary>The script's own settings, once a run has said what they are.</summary>
    private void Ask(IReadOnlyList<ScriptInput> inputs)
    {
        _inputs.Children.Clear();
        if (inputs.Count == 0) return;
        _inputs.Children.Add(Make.Text("The script’s settings. Run it again after a change.", "KReason"));
        _inputs.Children.Add(Make.Wrapped(inputs.Select(i => (UIElement?)ScriptField.For(i with { Value = _values[i.Name]?.DeepClone() ?? i.Value }, v =>
        {
            if (v is null) Make.Say(_said, $"▲ {i.Name} takes a number.");
            else _values[i.Name] = v.DeepClone();
        })).ToArray()));
    }

    private async Task RunAsync()
    {
        var (run, bars) = await DrawAsync();
        Make.Say(_said, $"✓ It runs. {run.Title} on {_symbol} {_timeframe}, {bars.Count} candles.{Repaints(run.Repaints)}");
        if (_practice && SignedIn)
        {
            try { await HubAsync(HttpMethod.Post, $"/v1/training/drills/{Uri.EscapeDataString(Drills.ScriptId)}/submit", new JsonObject { ["passed"] = true, ["score_pct"] = 100, ["summary"] = $"Ran {run.Title}", ["max_risk_pct"] = 0 }); }
            catch (Exception e) when (e is HubError or HttpRequestException or InvalidOperationException) { Make.Say(_said, _said.Text + " This was not added to your training record: " + Make.Problem(e)); }
        }
    }

    private static string Repaints(IReadOnlyList<string> warnings) => warnings.Count == 0 ? " It does not change its past signals." : $" ▲ It may change its past signals: {string.Join(" ", warnings)}";

    private async Task TestAsync()
    {
        var (run, bars) = await DrawAsync();
        var n = await ScriptBook.BacktestAsync(Code, _values, _symbol, _timeframe, bars, _ticks, _balance, _spread);
        if (ScriptRun.ProblemIn(J.O(n, "chart")) is { } why) throw new InvalidOperationException("▲ " + why);
        _result.Children.Clear();
        if (J.O(n, "report") is not { } r)
        {
            Make.Say(_said, "This script only draws, so there are no trades to test. A script that starts with strategy(…) can be tested.");
            return;
        }
        var net = J.D(r, "net_profit");
        var curve = (r["equity_curve"] as JsonArray ?? new JsonArray()).Select(p => p is JsonArray { Count: >= 2 } pair ? ChartBox.Num(pair[1]) : ChartBox.Num(p) ?? J.N(p, "equity")).OfType<double>().ToList();
        var card = Make.Stack(10, Make.Heading($"Test on {_symbol} {_timeframe}, {bars.Count} candles"),
            Make.Figures(("Result", $"{Money.Words(net, "")} ({Percent(J.D(r, "return_pct"))})", Make.ResultColour(this, net)), ("Trades", $"{J.D(r, "total_trades"):0}", null), ("Won", $"{J.D(r, "win_rate_pct"):0.0}%", null),
                ("Won ÷ lost", $"{J.D(r, "profit_factor"):0.00}", null), ("Largest drop", $"−{Math.Abs(J.D(r, "max_drawdown_pct")):0.0}%", null), ("Sharpe", $"{J.D(r, "sharpe_daily"):0.00}", null), ("Sortino", $"{J.D(r, "sortino_daily"):0.00}", null)),
            curve.Count > 1 ? new Curve(curve, 110) : null,
            Make.Text(Repaints(run.Repaints).Trim(), "KReason"));
        if (J.O(n, "excursions") is { } x)
            card.Children.Add(Make.Text($"Before closing, trades moved {J.D(x, "edge_ratio"):0.00} times as far for you as against you. Nine in ten winners never went more than {Math.Abs(J.D(x, "suggested_stop_mae_p90_pct")):0.00}% against you, and half the trades reached {J.D(x, "suggested_tp_mfe_p50_pct"):0.00}% in profit.", "KReason"));
        card.Children.Add(Make.Text(_ticks ? "Filled along each candle’s likely path, with the spread below." : "Filled on whole candles, with the spread below. Real fills are usually worse.", "KReason"));
        _result.Children.Add(Make.Card(card));
        Make.Say(_said, "The test is done.");
    }

    private static string Percent(double v) => v >= 0.05 ? $"+{v:0.0}%" : v <= -0.05 ? $"−{Math.Abs(v):0.0}%" : "0.0%";

    private Expander TestSettings()
    {
        void Number(string typed, Action<double> set, double low) { if (OrderDraft.Typed(typed) is { } v && v >= low) set(v); }
        return new Expander
        {
            Header = "How it is tested", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left,
            Content = Make.Wrapped(Make.Pick("Fills", new[] { ("ticks", "Along the price path"), ("bars", "Whole candles") }, "ticks", k => _ticks = k == "ticks", 180),
                Make.Field("Start balance", "10000", t => Number(t, v => _balance = v, 1), width: 130), Make.Field("Spread, in price", "0.25", t => Number(t, v => _spread = v, 0), width: 130)),
        };
    }

    private async Task AddAsync()
    {
        var (run, _) = await DrawAsync();
        var id = _id.Length > 0 ? _id : ChartScript.IdFor(run.Title);
        var had = DesktopSession.Scripts.Find(id);
        if (_id.Length == 0 && had is not null && had.Source != Code && !await Make.AskAsync(XamlRoot, $"Replace {had.Title}?", "You already have a script with this name. Its code is replaced by this one. To keep both, give this one another name in its first line.", "Replace it")) return;
        DesktopSession.Scripts.Save(new ChartScript(id, run.Title, Code, (JsonObject)_values.DeepClone(), true, run.Overlay));
        Unsaved.Remove(Key);
        (_id, _kept) = (id, Code);
        Make.Say(_said, $"✓ {run.Title} is {(had is null ? "on your charts" : "updated on your charts")}, here and in your other apps.");
    }

    private async Task StrategyAsync()
    {
        var on = Account.Now ?? throw new InvalidOperationException("Connect an account first: a strategy runs in its engine.");
        var (run, _) = await DrawAsync();
        if (!run.Strategy) throw new InvalidOperationException("This script only draws. One that starts with strategy(…) and enters trades can be used as a strategy.");
        if (!await Make.AskAsync(XamlRoot, $"Watch {_symbol} with {run.Title}?", $"It is added to {on.Account.Name}’s strategies, on {_symbol} {_timeframe}. It only tells you when it finds a setup. It places nothing unless you change that on the Strategies page.", "Add it")) return;
        await ChangeSettingsAsync(on, s => ScriptWords.AddStrategy(s, ScriptWords.AsStrategy($"pine-{DateTimeOffset.UtcNow.ToUnixTimeMilliseconds():x}", run.Title, Code, _values, _symbol, _timeframe)));
        Make.Say(_said, $"✓ {run.Title} now watches {_symbol} {_timeframe} on {on.Account.Name}. It only tells you.");
    }

    private Border Publish()
    {
        if (!SignedIn) return Make.Card(Make.Heading("Keep or share it"), Make.Text("Sign in to save a script with your account or share it."));
        var name = Make.Field("Name", _name, t => _name = t, width: 220);
        var price = Make.Field("Price in US dollars", "", width: 130);
        price.Visibility = _tier == "paid" ? Visibility.Visible : Visibility.Collapsed;
        return Make.Card(Make.Heading(_hub > 0 ? "Saved with your account" : "Keep or share it"), name, Make.Field("What it does", _about, t => _about = t, width: 320),
            Make.Wrapped(Make.Pick("Who can see it", ScriptWords.Audiences, _audience, a => _audience = a), Make.Pick("Its code", ScriptWords.Tiers, _tier, t => { _tier = t; price.Visibility = t == "paid" ? Visibility.Visible : Visibility.Collapsed; }, 240), price),
            Make.Wrapped(Make.Work(_hub > 0 ? "Save a new version" : "Save with my account", async () =>
            {
                if (_name.Trim().Length == 0) throw new InvalidOperationException("▲ Give it a name.");
                var body = new JsonObject { ["name"] = _name.Trim(), ["description"] = _about.Trim(), ["source"] = Code, ["visibility"] = _audience, ["language"] = "pine", ["access_tier"] = _tier };
                if (_tier == "paid" && price.Text.Trim().Length > 0) body["price_cents"] = OrderDraft.Typed(price.Text) is > 0 and < 100_000 and { } p ? (long)Math.Round(p * 100) : throw new InvalidOperationException("▲ Write the price as a number, such as 25.");
                var saved = await HubAsync(_hub > 0 ? HttpMethod.Patch : HttpMethod.Post, _hub > 0 ? $"/v1/scripts/{_hub}" : "/v1/scripts", body);
                Unsaved.Remove(Key);
                _kept = Code;
                Say($"✓ {_name.Trim()} is saved. {(_audience == "private" ? "Only you can see it." : $"It can be seen by: {ScriptWords.Audiences.First(a => a.Key == _audience).Words.ToLowerInvariant()}.")}");
                if (_hub == 0 && J.L(J.O(saved, "script"), "id") is > 0 and var id) DesktopSession.Go($"/scripts/studio/{id}");
            }, w => Say(w), primary: true)));
    }
}

/// <summary>Drawings shared between members: follow a trader's, copy them onto your own charts, or share yours.</summary>
internal sealed partial class SharedChartsPage : Page
{
    private readonly Loader? _list;
    private readonly StackPanel _one = new() { Spacing = 12 };
    private string _scope = "all", _query = "";
    private long _open;
    private Loader? _detail;

    public SharedChartsPage() : base("Share drawings with your brand or your followers. Your trades, balance and account stay private.", every: 20)
    {
        if (NeedsSignIn("Shared charts show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        var search = Make.Field("Search shared charts", "", hint: "Trader, market or timeframe", width: 260);
        _list = new Loader("the shared charts", ListAsync);
        search.TextChanged += (_, _) => { _query = search.Text.Trim(); Filter(); };
        Body.Children.Add(Make.Wrapped(search, Make.Pick("Show", new[] { ("all", "All I can see"), ("mine", "My charts"), ("copied", "Copied to my charts") }, _scope, s => { _scope = s; Filter(); })));
        Body.Children.Add(_one);
        Body.Children.Add(_list);
        Body.Children.Add(Create());
        Body.Children.Add(_traders = Loader.Hub("the traders", "/v1/providers", n => J.List(n, "providers") is { Count: > 0 } all ? Make.Card(all.Select(p => (UIElement?)Trader(p)).Prepend(Make.Heading("Traders to follow")).ToArray()) : null));
    }

    private readonly Loader? _traders;
    private List<JsonObject> _all = new();
    private readonly StackPanel _shown = new() { Spacing = 0 };

    protected override void Again()
    {
        _ = _list?.ReloadAsync();
        // An open chart is not drawn again under someone who is typing in it.
        if (_open > 0 && !Typing()) _ = _detail?.ReloadAsync();
    }

    private bool Typing() => Microsoft.UI.Xaml.Input.FocusManager.GetFocusedElement(XamlRoot) is TextBox or ComboBox || VisualTreeHelper.GetOpenPopupsForXamlRoot(XamlRoot).Count > 0;

    private long Me => Account.Auth.State is HubAuthState.SignedIn s ? s.UserId : 0;

    private async Task<UIElement?> ListAsync()
    {
        _all = J.List(await HubAsync(HttpMethod.Get, "/v1/charts"), "charts");
        Filter();
        return _shown.Parent is null ? Make.Card(_shown) : _list!.Content as UIElement;
    }

    private void Filter()
    {
        _shown.Children.Clear();
        var found = _all.Where(c => (J.L(J.O(c, "owner"), "id") == Me) is var mine && _scope switch { "mine" => mine, "copied" => J.B(c, "copying") && !mine, _ => true }
            && $"{J.S(c, "symbol")} {J.S(c, "timeframe")} {J.S(J.O(c, "owner"), "name")}".Contains(_query, StringComparison.OrdinalIgnoreCase)).ToList();
        if (found.Count == 0) _shown.Children.Add(Make.Text(_all.Count == 0 ? "Nothing is shared yet. Make the first chart below." : "No chart matches. Try fewer words, or show all."));
        foreach (var c in found)
        {
            var (id, title) = (J.L(c, "id"), $"{J.S(c, "symbol")} {J.S(c, "timeframe")}");
            var who = J.L(J.O(c, "owner"), "id") == Me ? "Yours" : $"By {J.S(J.O(c, "owner"), "name")}";
            _shown.Children.Add(Make.Row(title, $"{who}. {SharedCharts.Audience(J.S(c, "visibility"))}.{(J.B(c, "copying") ? " ✓ Copied to your charts." : "")}", Make.Button("Open", () => Show(id, title), $"Open {title}, {who}")));
        }
    }

    private Border Trader(JsonObject p)
    {
        var (following, name) = (J.B(p, "following"), J.S(p, "name"));
        return Make.Row(name, $"{J.D(p, "charts"):0} shared {(J.D(p, "charts") == 1 ? "chart" : "charts")}{(following ? ". ✓ You follow them" : "")}", Make.Work(following ? "Stop following" : "Follow", async () =>
        {
            await HubAsync(following ? HttpMethod.Delete : HttpMethod.Put, $"/v1/follows/{J.L(p, "id")}");
            await Task.WhenAll(_traders!.ReloadAsync(), _list!.ReloadAsync());
        }, Say, $"{(following ? "Stop following" : "Follow")} {name}"));
    }

    private Border Create()
    {
        var symbol = Make.Field("Market", DesktopSession.State.Main.Symbol is { Length: > 0 } s ? s : "XAUUSD", width: 120);
        var (frame, seen) = ("M15", "private");
        return Make.Card(Make.Heading("Share a chart"), Make.Text("Make it first, then add drawings from your own chart of that market.", "KReason"),
            Make.Wrapped(symbol, Make.Pick("Timeframe", Timeframes.All.Select(t => (t, t)), frame, t => frame = t, 100), Make.Pick("Who can see it", SharedCharts.Audiences, seen, v => seen = v)),
            Make.Wrapped(Make.Work("Make the chart", async () =>
            {
                if (symbol.Text.Trim().Length == 0) throw new InvalidOperationException("▲ Choose a market.");
                var made = J.O(await HubAsync(HttpMethod.Post, "/v1/charts", new JsonObject { ["symbol"] = symbol.Text.Trim().ToUpperInvariant(), ["timeframe"] = frame, ["visibility"] = seen, ["live"] = true }), "chart");
                await _list!.ReloadAsync();
                Show(J.L(made, "id"), $"{J.S(made, "symbol")} {J.S(made, "timeframe")}");
            }, Say, primary: true)));
    }

    private void Show(long id, string title)
    {
        _open = id;
        _one.Children.Clear();
        _one.Children.Add(_detail = Loader.Hub(title, $"/v1/charts/{id}", n => Detail(n, id, title)));
        _one.StartBringIntoView();
    }

    /// <summary>Changes the chart as it was shown. If it changed elsewhere meanwhile, nothing is sent over that: it is read again first.</summary>
    private async Task ChangeAsync(HttpMethod method, string path, JsonNode? body, string done)
    {
        try { await HubAsync(method, path, body); Say(done); }
        catch (HubError e) when (e.Code == 409) { Say("▲ Not changed: the chart changed somewhere else meanwhile. The newest version is below. Look at it, then try again."); }
        await Task.WhenAll(_detail!.ReloadAsync(), _list!.ReloadAsync(), DesktopSession.Copied.RefreshAsync());
    }

    private Border Detail(JsonNode? n, long id, string title)
    {
        var chart = J.O(n, "chart");
        var version = J.L(n, "version");
        var symbol = J.S(chart, "symbol");
        var mine = J.L(J.O(chart, "owner"), "id") == Me;
        var at = $"expected_version={version}";
        var drawings = J.List(n, "drawings");
        var rows = new List<UIElement?>
        {
            Make.Row(Make.Heading($"{title}, {(mine ? "yours" : "by " + J.S(J.O(chart, "owner"), "name"))}"), Make.Button("Close", () => { _open = 0; _one.Children.Clear(); }, $"Close {title}"), line: false),
            Make.Wrapped(Make.Button("Open this market", () => DesktopSession.ShowMarket(symbol)), mine ? null : Make.Work(J.B(n, "copying") ? "Stop copying" : "Copy to my charts",
                () => ChangeAsync(J.B(n, "copying") ? HttpMethod.Delete : HttpMethod.Put, $"/v1/charts/{id}/copy{(J.B(n, "copying") ? "" : "?" + at)}", null, J.B(n, "copying") ? "These drawings are off your charts." : $"These drawings are on your {symbol} charts, and follow every change."), Say, primary: !J.B(n, "copying"))),
        };
        if (drawings.Count == 0) rows.Add(Make.Text("No drawings yet."));
        foreach (var d in drawings) rows.Add(DrawingRow(d, id, at, mine));
        if (mine)
        {
            var (seen, live) = (J.S(chart, "visibility"), J.B(chart, "live"));
            var own = DesktopSession.DrawingsFor(symbol).Items.Where(d => SharedCharts.Body(d, "", "") is not null && drawings.All(x => J.S(x, "id") != d.Id)).ToList();
            rows.Add(Make.Heading($"Add from my {symbol} chart"));
            if (own.Count == 0) rows.Add(Make.Text($"There is nothing to add. Draw a line or a zone, or write words, on your {symbol} chart, then come back.", "KReason"));
            foreach (var d in own)
            {
                var body = SharedCharts.Body(d, "", "")!;
                var name = SharedCharts.Name(body);
                rows.Add(Make.Row(name, SharedCharts.Words(body), Make.Work("Share it", () => ChangeAsync(HttpMethod.Put, $"/v1/charts/{id}/drawings/{d.Id}?{at}", body, "Shared."), Say, $"Share {name} {SharedCharts.Words(body)}")));
            }
            var price = Make.Field("Price", "", width: 120);
            var label = Make.Field("Label", "", width: 160);
            rows.Add(Make.Wrapped(price, label, Make.Work("Add a line at this price", async () =>
            {
                if (OrderDraft.Typed(price.Text) is not { } p) throw new InvalidOperationException("▲ Write the price as a number.");
                var body = SharedCharts.Body(new Drawing(DrawingKind.Horizontal, DateTimeOffset.UtcNow.ToUnixTimeSeconds(), p, 0, p), label.Text.Trim(), "")!;
                if (SharedCharts.Problem(body) is { } why) throw new InvalidOperationException("▲ " + why);
                await ChangeAsync(HttpMethod.Put, $"/v1/charts/{id}/drawings/{Guid.NewGuid()}?{at}", body, "Added.");
            }, Say)));
            rows.Add(Make.Heading("Sharing"));
            rows.Add(Make.Wrapped(Make.Pick("Who can see it", SharedCharts.Audiences, seen, v => seen = v)));
            rows.Add(Make.Switch("Send changes as they happen", "Off: others see a change when they next open the chart.", live, v => live = v));
            rows.Add(Make.Wrapped(
                Make.Work("Save sharing", () => ChangeAsync(HttpMethod.Patch, $"/v1/charts/{id}?{at}", new JsonObject { ["visibility"] = seen, ["live"] = live, ["timeframe"] = J.S(chart, "timeframe") }, "Saved."), Say),
                Make.Work("Delete this chart", async () =>
                {
                    if (!await Make.AskAsync(XamlRoot, $"Delete {title}?", "Its shared drawings go too, also for everyone who copied them. The drawings on your own chart stay.", "Delete", danger: true)) return;
                    try { await HubAsync(HttpMethod.Delete, $"/v1/charts/{id}?{at}"); }
                    catch (HubError e) when (e.Code == 409) { Say("▲ Not deleted: the chart changed somewhere else meanwhile. Look at it again first."); await _detail!.ReloadAsync(); return; }
                    _open = 0;
                    _one.Children.Clear();
                    Say($"{title} is deleted.");
                    await _list!.ReloadAsync();
                }, Say)));
        }
        return Make.Card(rows.ToArray());
    }

    private Border DrawingRow(JsonObject d, long chart, string at, bool mine)
    {
        var name = SharedCharts.Name(d);
        var path = $"/v1/charts/{chart}/drawings/{Uri.EscapeDataString(J.S(d, "id"))}?{at}";
        return Make.Row(name, SharedCharts.Words(d) + (J.B(d, "estimated") ? ". Estimated from a picture" : "") + (J.B(d, "alert") ? ". Alerts when price gets there" : ""), !mine ? null : Make.Line(6, Make.Work("Edit", async () =>
        {
            var (words, colour, width) = (Make.Field("Label", J.S(d, "text")), Make.Field("Colour", J.S(d, "colour") is { Length: > 0 } c ? c : SharedCharts.UsualColour), Make.Field("Line width", J.S(d, "width")));
            var (frame, alert) = (J.S(d, "timeframe"), J.B(d, "alert"));
            var problem = Make.Says();
            JsonObject? body = null;
            var box = Make.Stack(10, words, colour, width, Make.Pick("Shown on", Timeframes.All.Select(x => (x, x)).Prepend(("", "Every timeframe")), frame, x => frame = x),
                SharedCharts.CanAlert(J.S(d, "shape")) ? Make.Switch("Alert when price gets there", "", alert, x => alert = x) : null, problem);
            if (!await Make.AskAsync(XamlRoot, $"Edit {name}", box, "Save", ready: () =>
            {
                body = SharedCharts.Edited(d, words.Text.Trim(), colour.Text.Trim().ToLowerInvariant(), OrderDraft.Typed(width.Text) ?? 0, frame, alert);
                if (SharedCharts.Problem(body) is not { } why) return true;
                Make.Say(problem, "▲ " + why);
                return false;
            })) return;
            await ChangeAsync(HttpMethod.Put, path, body, "Saved.");
        }, Say, $"Edit {name}"), Make.Work("Remove", async () =>
        {
            if (await Make.AskAsync(XamlRoot, $"Remove {name}?", "Everyone who follows or copied this chart loses it too.", "Remove", danger: true)) await ChangeAsync(HttpMethod.Delete, path, null, "Removed.");
        }, Say, $"Remove {name}")));
    }
}
