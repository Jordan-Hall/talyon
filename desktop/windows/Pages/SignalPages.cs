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

/// <summary>Signals, newest first, each in plain English with the channel's own words beside it.</summary>
internal sealed partial class SignalList : UserControl
{
    private readonly long _channel;
    private readonly StackPanel _rows = new() { Spacing = 10 };
    private readonly StackPanel _foot = new() { Spacing = 8 };
    private readonly HashSet<long> _seen = new();
    private long _oldest;
    private bool _busy;

    public SignalList(long channel = 0)
    {
        _channel = channel;
        Content = Make.Stack(12, _rows, _foot);
        Loaded += (_, _) => { if (_seen.Count == 0) _ = OlderAsync(); };
    }

    private string Path(long before) => $"/v1/signals?limit=30{(before > 0 ? $"&before={before}" : "")}{(_channel > 0 ? $"&channel={_channel}" : "")}";

    private async Task OlderAsync()
    {
        if (_busy) return;
        _busy = true;
        _foot.Children.Clear();
        _foot.Children.Add(Make.Text("Loading signals…", "KReason"));
        try
        {
            var list = J.List(await DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, Path(_oldest)), "events");
            foreach (var s in list) if (_seen.Add(J.L(s, "id"))) _rows.Children.Add(Card(s));
            if (list.Count > 0) _oldest = list.Min(s => J.L(s, "id"));
            _foot.Children.Clear();
            if (_seen.Count == 0)
                _foot.Children.Add(Make.Text(_channel > 0 ? "No signals from this channel yet. Each call it posts shows here, in plain English, the moment it arrives." : "No signals yet. When a channel is open to you, each call it posts shows here."));
            else _foot.Children.Add(list.Count >= 30 ? Make.Wrapped(Make.Button("Show older signals", () => _ = OlderAsync())) : Make.Text("That is everything.", "KReason"));
        }
        catch (Exception e)
        {
            _foot.Children.Clear();
            _foot.Children.Add(Make.Text($"▲ Could not load signals. {Make.Problem(e)}"));
            _foot.Children.Add(Make.Wrapped(Make.Button("Try again", () => _ = OlderAsync(), "Try again to load signals")));
        }
        finally { _busy = false; }
    }

    /// <summary>What arrived since, put on top.</summary>
    public async Task NewerAsync()
    {
        if (_busy || _seen.Count == 0) return;
        try
        {
            var list = J.List(await DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, Path(0)), "events");
            foreach (var s in list.AsEnumerable().Reverse()) if (_seen.Add(J.L(s, "id"))) _rows.Children.Insert(0, Card(s));
        }
        catch (Exception) { /* Looked for again in half a minute. */ }
    }

    private Border Card(JsonObject s)
    {
        var said = Make.Text(J.S(s, "text"), "KReason");
        said.IsTextSelectionEnabled = true;
        var symbol = J.S(J.O(s, "call"), "symbol");
        var channel = J.S(s, "channel");
        return Make.Card(
            Make.Row(Make.Text($"{SignalWords.Kind(s)}{(_channel == 0 && channel.Length > 0 ? $" from {channel}" : "")}", "KRowTitle"),
                Make.Text(Make.When(J.L(s, "at_ms") / 1000) + (J.B(s, "edited") ? ", edited" : "") + (J.B(s, "voice") ? ", voice note" : ""), "KReason"), line: false),
            Make.Stack(2, SignalWords.Lines(s).Select(l => (UIElement?)Make.Text(l)).ToArray()),
            said.Text.Length > 0 ? Make.Notice(Make.Stack(2, Make.Text("The channel’s own words", "KReason"), said)) : null,
            symbol.Length > 0 ? Make.Wrapped(Make.Button("Open its chart", () => DesktopSession.ShowMarket(symbol), $"Open {MarketNames.Friendly(symbol)} on the chart")) : null);
    }
}

internal sealed partial class InboxPage : Page
{
    private SignalList? _list;

    public InboxPage() : base("Every signal from your channels, newest first, with what it means in plain English.", 30)
    {
        Body.Children.Add(new WaitingSignals());
        if (NeedsSignIn("Your channels’ calls show here once you are signed in.") is { } none) Body.Children.Add(none);
        else Body.Children.Add(_list = new SignalList());
    }

    protected override void Again() => _ = _list?.NewerAsync();
}

/// <summary>Signals that wait for the member's yes or no on the account in use.</summary>
internal sealed partial class WaitingSignals : UserControl
{
    private readonly DispatcherTimer _again = new() { Interval = TimeSpan.FromSeconds(8) };
    private readonly StackPanel _place = new() { Spacing = 10 };
    private readonly TextBlock _note = Make.Says();
    private readonly bool _sayNone;
    private string _shape = "";

    public WaitingSignals(bool sayNone = false)
    {
        _sayNone = sayNone;
        Content = Make.Stack(10, _place, _note);
        _again.Tick += (_, _) => _ = LookAsync();
        Loaded += (_, _) => { _again.Start(); _ = LookAsync(); };
        Unloaded += (_, _) => _again.Stop();
    }

    private async Task LookAsync()
    {
        if (DesktopSession.Account.Now is not { } on) { _shape = ""; _place.Children.Clear(); return; }
        try
        {
            var a = await DesktopSession.Account.AskAsync(on, HttpMethod.Get, "/signals");
            if (a.Status != 200) return;
            var list = J.List(JsonNode.Parse(a.Body), "pending");
            var shape = on.Account.Id + on.State.Armed + string.Join(",", list.Select(p => p.ToJsonString()));
            if (shape == _shape) return;
            _shape = shape;
            _place.Children.Clear();
            if (list.Count > 0 || _sayNone) _place.Children.Add(Make.Heading($"Waiting for your answer on {on.Account.Name}"));
            if (list.Count == 0 && _sayNone) _place.Children.Add(Make.Text("No signals are waiting.", "KReason"));
            foreach (var p in list) _place.Children.Add(Card(on, p));
        }
        catch (Exception e) when (e is InvalidOperationException or HttpRequestException or TaskCanceledException or System.Text.Json.JsonException) { /* Asked again in a few seconds; the account's own card says when it is not connected. */ }
    }

    private Border Card(Trading on, JsonObject p)
    {
        var plan = J.O(p, "plan");
        var id = Uri.EscapeDataString(J.S(p, "id"));
        var what = J.S(p, "summary") is { Length: > 0 } s ? s : $"{(J.S(plan, "side").StartsWith("sell", StringComparison.OrdinalIgnoreCase) ? "▼ Sell" : "▲ Buy")} {MarketNames.Friendly(J.S(plan, "symbol"))}";
        async Task Answer(bool yes)
        {
            if (yes && !await Make.AskAsync(XamlRoot, "Place this signal?", Make.Stack(8, Make.Text(what), Make.Text($"It goes to {TradeActions.On(on.Account)}."),
                    J.N(plan, "risk_cash") is { } r ? Make.Text($"It risks {Money.Format(r, on.State.Currency)} if the stop is hit.", "KReason") : null), "Place it", "Not now")) return;
            var a = await DesktopSession.Account.AskAsync(on, HttpMethod.Post, $"/signals/{id}/{(yes ? "approve" : "reject")}", new JsonObject());
            if (a.Status is < 200 or >= 300) throw new InvalidOperationException((yes ? "Not placed. " : "Not declined. ") + EngineWords.Refusal(a));
            Make.Say(_note, yes ? "The signal was sent to the account. See Trades for how it filled." : "Declined.");
            _shape = "";
            await LookAsync();
        }
        void Say(string words) => Make.Say(_note, "▲ " + words);
        return Make.Card(Make.Text(J.S(p, "channel"), "KReason"), Make.Text(what, "KRowTitle"),
            J.N(plan, "risk_cash") is { } risk ? Make.Text($"Risks {Money.Format(risk, on.State.Currency)}.", "KReason") : null,
            on.State.Armed ? null : Make.Text("○ " + Arming.Off(on.Account.Paper).Why, "KReason"),
            Make.Wrapped(Make.Work("Place signal…", () => Answer(true), Say, $"Place the signal: {what}", primary: true, enabled: on.State.Armed && !on.Account.ViewOnly),
                Make.Work("Decline", () => Answer(false), Say, $"Decline the signal: {what}")));
    }
}

/// <summary>How a channel's calls turned out.</summary>
internal static class ChannelRecord
{
    public const string Note = "Records follow each call on live prices. They estimate how the channel did, not how any account did, and can miss a price touched for a few seconds.";

    public static UIElement Of(JsonObject? r, double days)
    {
        if (r is null) return Make.Text("No record yet. It builds as this channel’s calls reach a target or the stop.", "KReason");
        var settled = J.D(r, "won") + J.D(r, "lost");
        return Make.Stack(6, Make.Figures(("Trades called", J.D(r, "calls").ToString("0"), null), ("Reached a target", J.D(r, "won").ToString("0"), null), ("Hit the stop", J.D(r, "lost").ToString("0"), null),
            ("Win rate", J.N(r, "win_rate") is { } w && settled > 0 ? $"{w * 100:0}%" : "Not enough yet", null)), Make.Text($"Last {days:0} days.", "KReason"));
    }

    public static async Task<(List<JsonObject> Channels, Dictionary<long, JsonObject> Records, double Days)> LoadAsync()
    {
        var channels = DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, "/v1/channels");
        var records = await DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, "/v1/channels/records?days=30");
        return (J.List(await channels, "channels"), J.List(records, "records").GroupBy(r => J.L(r, "channel_id")).ToDictionary(g => g.Key, g => g.First()), J.N(records, "days") ?? 30);
    }
}

internal sealed partial class ChannelsPage : Page
{
    public ChannelsPage() : base("The signal channels you receive, and how their calls have turned out.")
    {
        if (NeedsSignIn("Your channels show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(new Loader("your channels", async () =>
        {
            var (channels, records, days) = await ChannelRecord.LoadAsync();
            if (channels.Count == 0) return Make.Text("No channel is open to you yet.");
            var cards = new Columns();
            foreach (var c in channels)
            {
                var id = J.L(c, "id");
                var name = J.S(c, "name") is { Length: > 0 } n ? n : "Channel";
                cards.Children.Add(Make.Card(Make.Row(Make.Heading(name), Make.Link("Open", () => DesktopSession.Go($"/channels/{id}"), $"Open {name}"), line: false),
                    J.S(c, "default_symbol") is { Length: > 0 } m ? Make.Text($"Mostly trades {MarketNames.Friendly(m)}.", "KReason") : null, ChannelRecord.Of(records.GetValueOrDefault(id), days)));
            }
            return Make.Stack(12, cards, Make.Text(ChannelRecord.Note, "KReason"));
        }));
        Body.Children.Add(Make.Wrapped(Make.Button("Choose how channels trade", () => DesktopSession.Go("/signals/settings"))));
    }
}

internal sealed partial class ChannelPage : Page
{
    public ChannelPage(long id)
    {
        Body.Children.Add(Make.Wrapped(Make.Link("← All channels", () => DesktopSession.Go("/signals/performance"))));
        if (NeedsSignIn("Your channels show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(new Loader("the channel", async () =>
        {
            var (channels, records, days) = await ChannelRecord.LoadAsync();
            if (channels.FirstOrDefault(c => J.L(c, "id") == id) is not { } c) return Make.Text("This channel is not one of yours, or it has closed.");
            return Make.Stack(14, Make.Card(Make.Heading(J.S(c, "name") is { Length: > 0 } n ? n : "Channel", 1), J.S(c, "default_symbol") is { Length: > 0 } m ? Make.Text($"Mostly trades {MarketNames.Friendly(m)}.", "KReason") : null,
                ChannelRecord.Of(records.GetValueOrDefault(id), days), Make.Text(ChannelRecord.Note, "KReason")), Make.Heading("Signals"), new SignalList(id));
        }));
    }
}

/// <summary>Which channels trade on the account, how, and what they have done there.</summary>
internal sealed partial class ChannelSettingsPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private string _for = "";
    private Loader? _channels;

    public ChannelSettingsPage() : base("Which channels trade on your account, how, and the signals waiting for your answer.") => Body.Children.Add(_place);

    protected override void Live()
    {
        var on = Account.Now;
        var key = on?.Account.Id ?? $"none{Account.Active?.Id}{Account.Status?.Title}";
        if (key == _for) return;
        _for = key;
        _place.Children.Clear();
        if (NeedsAccount("Each account has its own channel settings.") is { } none) { _place.Children.Add(none); return; }
        _place.Children.Add(new WaitingSignals(sayNone: true));
        _place.Children.Add(_channels = new Loader("your channels", () => ChannelsAsync(on!)));
        if (SignedIn) _place.Children.Add(Make.Card(Make.Heading("Brand channels and their setups"),
            Make.Text("Uses the brand’s current targets, stops and layers for a channel. Whether the channel is off, asks or trades by itself does not change; a new one starts off.", "KReason"),
            new Loader("the brand’s setups", () => SetupsAsync(on!))));
        _place.Children.Add(Performance(on!));
    }

    private async Task<UIElement?> SetupsAsync(Trading on)
    {
        var list = J.List(await HubAsync(HttpMethod.Get, "/v1/channels"), "channels").Where(c => J.O(c, "setup") is { Count: > 0 }).ToList();
        return list.Count == 0 ? Make.Text("The brand has no setups to use now.", "KReason") : Make.Stack(0, list.Select(c => (UIElement?)Make.Row(J.S(c, "name"), "", Make.Work("Use the brand’s setup", async () =>
        {
            if (!await Make.AskAsync(XamlRoot, $"Use the setup for {J.S(c, "name")}?", $"Its targets, stops and layers on {on.Account.Name} are replaced with the brand’s.", "Use it")) return;
            await ChangeSettingsAsync(on, s => ChannelRules.UseSetup(s, c));
            Say($"{J.S(c, "name")} now uses the brand’s setup.");
            await _channels!.ReloadAsync();
        }, Say, $"Use the brand’s setup for {J.S(c, "name")}"))).ToArray());
    }

    private async Task<UIElement?> ChannelsAsync(Trading on)
    {
        var settings = await CoreAsync(HttpMethod.Get, "/settings", on: on);
        var channels = J.List(settings, "signal_channels");
        if (channels.Count == 0) return Make.Card(Make.Heading("Channels"), Make.Text("No channel is set up on this account yet. Add one from the brand’s setups below."));
        var cards = Make.Stack(12, Make.Heading("Channels"), Make.Text($"Ask me: each call waits for your yes. Auto: calls are placed by themselves {Arming.While(DesktopSession.Account.Active is { Paper: true })}, within your own rules.", "KReason"));
        foreach (var c in channels) cards.Children.Add(Channel(on, c));
        return cards;
    }

    private Border Channel(Trading on, JsonObject channel)
    {
        var id = J.L(channel, "id");
        var name = J.S(channel, "name") is { Length: > 0 } n ? n : "Channel";
        var mode = J.S(channel, "mode") is { Length: > 0 } m ? m : "off";
        var draft = (JsonObject)channel.DeepClone();
        ComboBox? pick = null;
        var putting = false;
        async void Change(string to)
        {
            if (putting || to == mode) return;
            try
            {
                if (to == "auto" && !await Make.AskAsync(XamlRoot, $"Let {name} trade by itself?", Make.Stack(8, Make.Text($"Each of its calls is placed on {TradeActions.On(on.Account)}, without asking you, {Arming.While(on.Account.Paper)}."),
                        Make.Text("Your own rules and limits still apply. You can turn it off here at any time.", "KReason")), "Turn Auto on", "Leave it as it is")) { Back(); return; }
                await ChangeSettingsAsync(on, s => ChannelRules.SetMode(s, id, to));
                mode = to;
                Say($"{name} is now set to {to switch { "auto" => "Auto", "notify" => "Ask me", _ => "Off" }}.");
            }
            catch (Exception e) { Say("▲ Not changed. " + Make.Problem(e)); Back(); }
        }
        void Back() { putting = true; pick!.SelectedIndex = mode switch { "notify" => 1, "auto" => 2, _ => 0 }; putting = false; }
        pick = Make.Pick("", new[] { ("off", "Off"), ("notify", "Ask me"), ("auto", "Auto") }, mode, Change, 120);
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(pick, $"{name}: off, ask me or auto");
        var rules = new Expander { Header = "Trading rules", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        rules.Expanding += (_, _) => rules.Content ??= Rules(on, draft, name);
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(rules, $"Trading rules for {name}");
        return Make.Card(Make.Row(Make.Heading(name), pick, line: false), rules);
    }

    private StackPanel Rules(Trading on, JsonObject d, string name)
    {
        var note = Make.Says();
        FrameworkElement Number(string key, string label, double missing = 0) => Make.Field(label, OrderDraft.Plain(J.N(d, key) ?? missing), v => { if (OrderDraft.Typed(v) is { } x and >= 0) d[key] = x; }, width: 150);
        if (d["take_profit_plan"] is not JsonArray plan) plan = new JsonArray();
        var steps = Make.Stack(8);
        void Put() { if (plan.Parent is null) d["take_profit_plan"] = plan; }
        void Steps()
        {
            steps.Children.Clear();
            if (plan.Count == 0) steps.Children.Add(Make.Text("None: the channel’s own targets are used as they are.", "KReason"));
            foreach (var p in J.List(plan))
                steps.Children.Add(Make.Wrapped(
                    Make.Field("Target number", OrderDraft.Plain(J.D(p, "target")), v => { if (OrderDraft.Typed(v) is { } x) p["target"] = (long)x; }, width: 110),
                    Make.Field("Close, %", OrderDraft.Plain(J.D(p, "close_pct")), v => { if (OrderDraft.Typed(v) is { } x) p["close_pct"] = x; }, width: 100),
                    Make.Pick("Then the stop", new[] { ("keep", "Stays"), ("breakeven", "To breakeven"), ("previous_target", "To the target before") }, J.S(p, "stop_after"), v => p["stop_after"] = v, 190),
                    Make.Button("Remove", () => { plan.Remove(p); Put(); Steps(); }, "Remove this target step")));
        }
        Steps();
        var weights = Make.Field("Share of each layer, separated by commas", string.Join(", ", J.Numbers(d, "layer_weights").Select(OrderDraft.Plain)), v =>
            d["layer_weights"] = new JsonArray(v.Split(',').Select(x => OrderDraft.Typed(x)).OfType<double>().Select(x => (JsonNode?)x).ToArray()), "Equal", 300);
        return Make.Stack(12,
            Make.Wrapped(Make.Pick("Entry inside a zone", new[] { ("near_edge", "At the near edge"), ("middle", "In the middle"), ("far_edge", "At the far edge") }, J.S(d, "zone_entry") is { Length: > 0 } z ? z : "middle", v => d["zone_entry"] = v),
                Number("range_layers", "Orders across a zone"), Number("max_layers", "Most layers"), Number("ladder_layers", "Ladder layers"), Number("layer_gap_pips", "Gap between layers, pips"), Number("entry_offset_pips", "Entry offset, pips"),
                Make.Field("Target sent to the broker", OrderDraft.Plain(J.D(J.O(d, "exit"), "broker_target")), v =>
                {
                    if (OrderDraft.Typed(v) is not { } x) return;
                    if (d["exit"] is not JsonObject exit) d["exit"] = exit = new JsonObject();
                    exit["broker_target"] = (long)x;
                }, width: 180)),
            weights, Make.Switch("Follow added layers", "When the channel adds to a trade, add here too.", J.B(d, "accept_relayers", missing: true), v => d["accept_relayers"] = v),
            Make.Heading("Target steps"), steps, Make.Wrapped(Make.Button("+ Target step", () => { plan.Add(new JsonObject { ["target"] = plan.Count + 1, ["close_pct"] = 0, ["stop_after"] = "keep" }); Put(); Steps(); }, "Add a target step")),
            note, Make.Wrapped(Make.Work("Save", async () =>
            {
                if (ChannelRules.Problem(d) is { } wrong) throw new InvalidOperationException(wrong);
                await ChangeSettingsAsync(on, s => ChannelRules.Save(s, d));
                Make.Say(note, $"Saved for {name}.");
            }, w => Make.Say(note, "▲ " + w), $"Save the trading rules for {name}", primary: true, busy: "Saving…")));
    }

    /// <summary>What the account's own trades say about each channel, and tools that read them.</summary>
    private UIElement Performance(Trading on)
    {
        var box = Make.Stack(14);
        Expander Part(string title, string what, Func<Task<UIElement?>> load)
        {
            var e = new Expander { Header = title, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
            e.Expanding += (_, _) => e.Content ??= new Loader(what, load);
            return e;
        }
        string Cash(JsonNode? n, string key) => J.N(n, key) is { } v ? Money.Words(v, on.State.Currency) : "—";
        box.Children.Add(Make.Heading("On this account"));
        box.Children.Add(Part("Results by channel, 30 days", "the results", async () =>
        {
            var p = await CoreAsync(HttpMethod.Get, "/performance?days=30", on: on);
            var rows = J.List(p, "scores").Select(s => (UIElement?)Make.Row($"{J.S(s, "label")}, {MarketNames.Friendly(J.S(s, "symbol"))}",
                $"{J.S(s, "closed")} closed: {J.S(s, "wins")} won, {J.S(s, "losses")} lost, {J.S(s, "open")} open. Average {Cash(s, "expectancy")} a trade. Deepest fall {(J.N(s, "cash_drawdown") is { } dd ? Money.Format(Math.Abs(dd), on.State.Currency) : "—")}.{(J.D(s, "incomplete") > 0 ? $" {J.S(s, "incomplete")} with parts missing." : "")}",
                Result(J.D(s, "net"), on.State.Currency))).ToArray();
            return Make.Stack(8, rows.Length == 0 ? Make.Text("No closed trades from a channel or strategy in the last 30 days.") : Make.Stack(0, rows), J.S(p, "coverage") is { Length: > 0 } c ? Make.Text(c, "KReason") : null);
        }));
        Loader? quality = null;
        box.Children.Add(Part("Channel quality check", "the quality check", () =>
        {
            async Task<UIElement?> Load()
            {
                var list = J.List(await CoreAsync(HttpMethod.Get, "/standings", on: on), "channels");
                static string Mode(string m) => m switch { "auto" => "Auto", "notify" => "Ask me", _ => "Off" };
                async Task Hold(JsonObject c, bool hold)
                {
                    await CoreAsync(HttpMethod.Post, "/standings/hold", new JsonObject { ["channel_id"] = J.L(c, "id"), ["hold"] = hold }, on);
                    Say(hold ? $"{J.S(c, "name")} asks before placing for now." : $"{J.S(c, "name")} stays on Auto.");
                    await quality!.ReloadAsync();
                }
                return list.Count == 0 ? Make.Text("Nothing to check yet.") : Make.Stack(0, list.Select(c => (UIElement?)Make.Row(J.S(c, "name"),
                    $"Set to {Mode(J.S(c, "configured_mode"))}, working as {Mode(J.S(c, "effective_mode"))}. {J.S(c, "reason")}".Trim(),
                    J.B(c, "hold_suggested") || J.B(c, "held") ? Make.Wrapped(Make.Work("Ask before placing", () => Hold(c, true), Say), Make.Work("Keep on Auto", () => Hold(c, false), Say)) : null)).ToArray());
            }
            quality = new Loader("the quality check", Load);
            return Task.FromResult<UIElement?>(quality);
        }));
        box.Children.Add(Part("Trend across timeframes", "the scanner", async () =>
        {
            var m = await CoreAsync(HttpMethod.Get, "/scanner/matrix", on: on);
            var cells = J.List(m, "cells");
            var frames = J.Words(m, "timeframes");
            if (cells.Count == 0) return Make.Text("Open charts of your markets first: the scanner reads the candles they load.");
            return Make.Stack(0, J.Words(m, "symbols").Select(s => (UIElement?)Make.Row(MarketNames.Friendly(EngineSnapshot.Plain(s)), string.Join("   ", frames.Select(f => cells.FirstOrDefault(c => J.S(c, "symbol") == s && J.S(c, "timeframe") == f) is { } c
                ? $"{f}: {J.S(c, "bias") switch { "bullish" => "▲ up", "bearish" => "▼ down", _ => "– flat" }} {J.S(c, "score")}" : $"{f}: —")))).ToArray());
        }));
        box.Children.Add(Part("Exits, weak hours and broker fills", "the analysis", async () =>
        {
            var ex = J.O(await CoreAsync(HttpMethod.Get, "/analytics/excursion?days=30", on: on), "excursion");
            var hours = J.Numbers(J.O(await CoreAsync(HttpMethod.Get, "/analytics/heatmap?days=30", on: on), "heatmap"), "losing_utc_hours");
            var fills = J.List(await CoreAsync(HttpMethod.Get, "/diagnostics/execution-quality", on: on), "scorecards");
            var trades = J.List(ex, "rows").Count;
            return Make.Stack(10,
                Make.Text(trades == 0 ? "Exits: no closed trades to measure yet." : $"Exits: over {trades} trades you kept {J.D(ex, "avg_capture_pct"):0}% of the best price reached. Winners left {J.D(ex, "winners_avg_left_pips"):0.0} pips on the table on average."),
                Make.Text(hours.Count == 0 ? "Weak hours: none found." : $"Weak hours, UTC: {string.Join(", ", hours.Select(h => $"{h:00}:00"))}."),
                fills.Count == 0 ? Make.Text("Broker fills: no orders measured yet.") : Make.Stack(0, fills.Select(f => (UIElement?)Make.Row(MarketNames.Friendly(EngineSnapshot.Plain(J.S(f, "symbol"))),
                    $"{J.S(f, "filled_orders")} of {J.S(f, "total_orders")} filled, half within {J.D(f, "median_fill_ms"):0} ms. {(J.S(f, "priced_fills") == "0" ? "Slippage is not known." : $"Average slippage {(J.D(f, "avg_slippage_pips") < 0 ? "−" : "+")}{Math.Abs(J.D(f, "avg_slippage_pips")):0.00} pips.")}")).ToArray()));
        }));
        box.Children.Add(Part("Link two waiting orders", "this", () => Task.FromResult<UIElement?>(Pair(on))));
        box.Children.Add(Part("Signal history", "the signal history", async () =>
        {
            var list = (await CoreAsync(HttpMethod.Get, "/signals/history", on: on) as JsonArray)?.OfType<JsonObject>().Take(60).ToList() ?? new();
            string One(JsonObject h, string inner, params string[] keys) => keys.Select(k => J.S(J.O(h, inner), k)).FirstOrDefault(v => v.Length > 0) ?? "";
            return list.Count == 0 ? Make.Text("No signals have reached this account yet.") : Make.Stack(0, list.Select(h => (UIElement?)Make.Row(One(h, "message", "channel") is { Length: > 0 } c ? c : J.S(h, "channel"),
                $"{(One(h, "message", "text") is { Length: > 0 } t ? t : J.S(h, "text") + J.S(h, "summary"))}\n{One(h, "result", "summary", "reason", "outcome")}".Trim())).ToArray());
        }));
        return box;
    }

    /// <summary>When one of two waiting orders fills, the other is cancelled.</summary>
    private UIElement Pair(Trading on)
    {
        var orders = (Account.Now ?? on).State.Orders;
        if (orders.Count < 2) return Make.Text("When one fills, the other is cancelled. You need two waiting orders on the same market.");
        string Words(EngineOrder o) => $"#{o.Ticket}: {AccountView.OrderTitle(o, TradeActions.Digits(on.State, o.Symbol, o.Price))}";
        var (a, b) = ("", "");
        var choices = orders.Select(o => (o.Ticket.ToString(), Words(o))).ToList();
        return Make.Stack(10, Make.Text("When one fills, the other is cancelled.", "KReason"), Make.Wrapped(Make.Pick("First order", choices, a, v => a = v, 280), Make.Pick("Second order", choices, b, v => b = v, 280)),
            Make.Wrapped(Make.Work("Link them", async () =>
            {
                var (one, two) = (orders.FirstOrDefault(o => o.Ticket.ToString() == a), orders.FirstOrDefault(o => o.Ticket.ToString() == b));
                if (one is null || two is null || one.Ticket == two.Ticket) throw new InvalidOperationException("Choose two different orders.");
                if (one.Symbol != two.Symbol) throw new InvalidOperationException("Both orders must be on the same market.");
                await CoreAsync(HttpMethod.Post, "/orders/oco", new JsonObject { ["id"] = $"oco-{Guid.NewGuid():N}", ["symbol"] = one.Symbol, ["leg_a_ticket"] = one.Ticket, ["leg_b_ticket"] = two.Ticket }, on);
                Say($"Orders #{one.Ticket} and #{two.Ticket} are linked.");
            }, Say, primary: true)));
    }
}
