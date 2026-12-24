using System;
using System.Collections.Generic;
using System.IO;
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

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The strategies the account in use runs, the ready-made ones, and ways to find or write more.</summary>
internal sealed partial class StrategiesPage : Page
{
    private static string _tab = "Mine";
    private readonly StackPanel _place = new() { Spacing = 12 }, _waiting = new() { Spacing = 12 };
    private string _for = "-", _setups = "";
    private Loader? _mine;

    public StrategiesPage() : base("A strategy watches a market for a setup you describe. It can tell you, or place the trade by itself. Yours to choose, for each one.", every: 15)
    {
        Body.Children.Add(_waiting);
        Body.Children.Add(_place);
    }

    protected override void Live()
    {
        var on = Account.Now;
        var key = on?.Account.Id ?? $"none{Account.Active?.Id}{Account.Status?.Title}{Account.Status?.Detail}";
        if (key == _for) return;
        (_for, _setups) = (key, "");
        _waiting.Children.Clear();
        Show();
        _ = SetupsAsync();
    }

    protected override void Again() => _ = SetupsAsync();

    private void Show()
    {
        _place.Children.Clear();
        _mine = null;
        if (NeedsAccount("Strategies are kept with each account, and its engine runs them.") is { } none) { _place.Children.Add(none); return; }
        var on = Account.Now!;
        _place.Children.Add(Make.Wrapped(new[] { "Mine", "Ready-made", "Find one for me", "Portfolio replay" }.Select(t => (UIElement?)Make.Chip(t, t == _tab, () => { _tab = t; Show(); })).ToArray()));
        switch (_tab)
        {
            case "Ready-made": ReadyMade(on); break;
            case "Find one for me": Find(on); break;
            case "Portfolio replay": Replay(on); break;
            default: Mine(on); break;
        }
    }

    // ── Setups waiting for an answer ────────────────────────────────────────

    private async Task SetupsAsync()
    {
        if (Account.Now is not { } on) return;
        List<JsonObject> waiting;
        try { waiting = J.List(await CoreAsync(HttpMethod.Get, "/strategies/alerts", on: on)).Where(a => J.S(a, "decided").Length == 0 && J.L(a, "expires_ms") > DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()).ToList(); }
        catch (Exception e) when (e is InvalidOperationException or HttpRequestException or TaskCanceledException) { return; }
        var shape = string.Join(",", waiting.Select(a => J.S(a, "id")));
        if (!Account.Still(on) || shape == _setups) return;
        _setups = shape;
        _waiting.Children.Clear();
        foreach (var a in waiting) _waiting.Children.Add(Setup(on, a));
    }

    private Border Setup(Trading on, JsonObject a)
    {
        var (id, symbol) = (J.S(a, "id"), J.S(a, "symbol"));
        var buy = !J.S(a, "side").Equals("sell", StringComparison.OrdinalIgnoreCase);
        var side = buy ? "▲ Buy" : "▼ Sell";
        string P(string key) => J.D(a, key) is > 0 and var p ? StrategyDraft.Plain(p) : "none";
        var words = $"{side} {symbol}, {OrderDraft.Plain(J.D(a, "volume"))} lots at about {P("price")}. Stop {P("sl")}, target {P("tp")}.";
        return Make.Notice(Make.Stack(8, Make.Heading($"{J.S(a, "name")} found a setup"), Make.Text(words), Make.Text($"It is good until {Ms(J.L(a, "expires_ms"))}.", "KReason"), Make.Wrapped(
            Make.Work("Place it", async () =>
            {
                if (!await Make.AskAsync(XamlRoot, $"{side} {symbol}?", $"{words} It goes to {on.Account.Name}{(on.Account.Paper ? ", a paper account" : "")}.", side)) return;
                EngineAnswer answer;
                // The engine sends one setup once: asked again, it gives the first answer again.
                try { answer = await Account.AskAsync(on, HttpMethod.Post, $"/strategies/alerts/{Uri.EscapeDataString(id)}/place"); }
                catch (Exception e) when (e is HttpRequestException or TaskCanceledException) { Say("▲ No answer yet. It may have gone through, so look at your trades. Pressing “Place it” again is safe: one setup is never placed twice."); return; }
                if (answer.Status is < 200 or >= 300) throw new InvalidOperationException("▲ Not placed. " + EngineWords.Refusal(answer));
                var body = JsonNode.Parse(answer.Body);
                Say(J.B(body, "ok") ? $"✓ {side} {symbol} is placed." : $"▲ Refused: {(J.S(body, "error") is { Length: > 0 } why ? why : "no reason was given")}");
                await SetupsAsync();
            }, Say, $"Place {side} {symbol}", primary: true),
            Make.Work("Leave it", async () => { await CoreAsync(HttpMethod.Post, $"/strategies/alerts/{Uri.EscapeDataString(id)}/dismiss", on: on); await SetupsAsync(); Say("Left. Nothing was placed."); }, Say, $"Leave the {symbol} setup"))));
    }

    // ── Mine ────────────────────────────────────────────────────────────────

    private void Mine(Trading on)
    {
        _place.Children.Add(Make.Wrapped(Make.Button("Build a strategy", () => StrategyBuilderPage.OpenNew(on), primary: true)));
        _place.Children.Add(_mine = new Loader("your strategies", async () =>
        {
            var settings = await CoreAsync(HttpMethod.Get, "/settings", on: on);
            var all = J.List(settings, "strategies");
            if (all.Count == 0) return Make.Card(Make.Text("None yet. Build one, step by step or in your own words, or take a ready-made one."));
            Dictionary<string, JsonObject> stats = new(), watch = new();
            // Their record and how near they are is extra: the list shows without it.
            try { stats = J.List(await CoreAsync(HttpMethod.Get, "/strategies/stats?days=30", on: on)).GroupBy(x => J.S(x, "id")).ToDictionary(g => g.Key, g => g.First()); } catch (InvalidOperationException) { }
            try { watch = J.List(await CoreAsync(HttpMethod.Get, "/strategies/watch", on: on)).GroupBy(x => J.S(x, "id")).ToDictionary(g => g.Key, g => g.First()); } catch (InvalidOperationException) { }
            return Make.Stack(12, StrategyDraft.Order(all).Select(x => (UIElement?)Card(on, x.Strategy, x.Copy, all, stats.GetValueOrDefault(J.S(x.Strategy, "id")), watch.GetValueOrDefault(J.S(x.Strategy, "id")))).ToArray());
        }));
    }

    private async Task PutAsync(Trading on, JsonObject strategy, string done)
    {
        await ChangeSettingsAsync(on, s => StrategyDraft.Put(s, strategy));
        Say(done);
        if (_mine is not null) await _mine.ReloadAsync();
    }

    /// <summary>Adds something found or read, off, and opens the builder on it.</summary>
    private static void Take(Trading on, JsonObject found, string name = "", string market = "") => StrategyBuilderPage.Open(on, StrategyDraft.Fresh(found, Guid.NewGuid().ToString(), name, market), fresh: true);

    /// <summary>Asks before a strategy may place trades by itself. The other ways to run place nothing.</summary>
    public static async Task<bool> SureAsync(XamlRoot root, Trading on, JsonObject s, string mode) => mode != "auto" || await Make.AskAsync(root, $"Let {J.S(s, "name")} place trades?",
        $"It places trades on {on.Account.Name}{(on.Account.Paper ? ", with pretend money," : on.Account.RealMoney ? ", with real money," : ", with practice money,")} without asking, {StrategyDraft.Plain(J.D(s, "risk_pct"))}% at risk each, {Arming.While(on.Account.Paper)}. Your non-negotiables still apply. You can turn it off at any time.", "Let it trade", danger: true);

    private Border Card(Trading on, JsonObject s, bool copy, List<JsonObject> all, JsonObject? stats, JsonObject? watch)
    {
        var (id, name) = (J.S(s, "id"), J.S(s, "name") is { Length: > 0 } n ? n : "Strategy");
        var mode = StrategyDraft.Mode(s);
        var summary = StrategyDraft.Summary(s);
        var place = Make.Stack(10);
        var record = stats is null || J.D(stats, "closed") + J.D(stats, "open") == 0 ? "No trades in the last 30 days."
            : $"Last 30 days: {J.D(stats, "closed"):0} closed, {J.D(stats, "wins"):0} won, {Money.Words(J.D(stats, "realised"), on.State.Currency)}.{(J.D(stats, "open") > 0 ? $" {J.D(stats, "open"):0} open now." : "")}";
        var why = new[] { J.S(stats, "notice"), J.S(stats, "blocked"), J.S(J.O(stats, "health"), "status") is "paused" or "caution" ? J.S(J.O(stats, "health"), "reason") : "", J.B(J.O(stats, "drift"), "outside") ? J.S(J.O(stats, "drift"), "words") is { Length: > 0 } d ? d : "Its live results are below its test." : "" }.Where(x => x.Length > 0).Distinct();
        var chips = Make.Wrapped(StrategyDraft.Modes.Select(m => (UIElement?)Make.Chip(m.Words, m.Key == mode, () => _ = ModeAsync(on, s, m.Key), $"{name}: {m.Words}. {m.Line}")).ToArray());
        var copies = all.Any(c => J.S(c, "split_from") == id);
        async Task Shown(Func<Task<UIElement>> work) { place.Children.Clear(); place.Children.Add(Make.Text("Working through the candles. This can take a minute.", "KReason")); try { var view = await work(); place.Children.Clear(); place.Children.Add(view); } catch { place.Children.Clear(); throw; } }
        var more = new MenuFlyout();
        void Item(string words, Func<Task> run) { var i = new MenuFlyoutItem { Text = words }; i.Click += async (_, _) => { try { await run(); } catch (Exception e) { Say("▲ " + Make.Problem(e)); } }; more.Items.Add(i); }
        Item("Check it on candles it has not seen", () => Shown(async () =>
        {
            var r = await CoreAsync(HttpMethod.Post, $"/strategies/{Uri.EscapeDataString(id)}/walkforward", on: on);
            JsonObject? T(string key) => J.O(r, key);
            string Line(JsonObject? x) => x is null ? "no figures" : $"{J.N(x, "trades") ?? J.D(x, "n"):0} trades{(J.N(x, "profit_factor") is { } pf ? $", won ÷ lost {pf:0.00}" : "")}{(J.N(x, "total_r") is { } t ? $", {TestWords.R(t)}" : "")}";
            return Make.Card(Make.Heading(J.B(r, "passed") ? "● It held up" : "▲ It did not hold up"), J.S(r, "reason") is { Length: > 0 } reason ? Make.Text(reason) : null, Make.Text($"Where it was set up: {Line(T("training"))}. On candles it had not seen: {Line(T("holdout"))}.", "KReason"));
        }));
        Item("Look for better settings", () => Shown(async () => Better(on, s, await CoreAsync(HttpMethod.Post, "/strategies/optimise", new JsonObject { ["strategy"] = s.DeepClone(), ["symbol"] = J.Words(s, "symbols").FirstOrDefault() ?? "" }, on))));
        if (!copy && !copies) Item("Make a copy for each session", async () =>
        {
            var made = await CoreAsync(HttpMethod.Post, $"/strategies/{Uri.EscapeDataString(id)}/split", on: on);
            var list = J.List(made, "copies");
            if (list.Count > 0) await ChangeSettingsAsync(on, x => { foreach (var c in list) StrategyDraft.Put(x, c); });
            Say(string.Join(" ", J.Words(made, "notes").Prepend(list.Count > 0 ? $"Added {list.Count} {(list.Count == 1 ? "copy" : "copies")}, all off." : "No copies were made.")));
            await _mine!.ReloadAsync();
        });
        else Item("Test the copies together", () => Shown(async () =>
        {
            var g = await CoreAsync(HttpMethod.Post, $"/strategies/{Uri.EscapeDataString(id)}/group_backtest?symbol={Uri.EscapeDataString(J.Words(s, "symbols").FirstOrDefault() ?? "")}&bars=1500", new JsonObject { ["start_balance"] = Start(on), ["compounding"] = false }, on);
            return Make.Stack(8, TestView.Of(J.O(g, "combined") ?? new JsonObject()), Make.Stack(2, J.List(g, "parts").Select(p => (UIElement?)Make.Text($"{J.S(all.FirstOrDefault(x => J.S(x, "id") == J.S(p, "id")), "name")}: {J.D(p, "trades"):0} trades, {TestWords.R(J.D(p, "total_r"))}")).ToArray()),
                Make.Text($"At most {J.D(g, "peak_open"):0} open at once across the copies. The limit is {J.D(g, "max_positions"):0}.", "KReason"));
        }));
        Item("Remove", async () =>
        {
            if (!await Make.AskAsync(XamlRoot, $"Remove {name}?", "Its settings are deleted. Trades it has open stay open, and nothing manages them for it any more.", "Remove", danger: true)) return;
            await ChangeSettingsAsync(on, x => StrategyDraft.Remove(x, id));
            Say($"{name} is removed.");
            await _mine!.ReloadAsync();
        });
        var menu = new DropDownButton { Content = "More", Flyout = more };
        AutomationProperties.SetName(menu, $"More for {name}");
        var card = Make.Card(Make.Heading(copy ? $"↳ {name}" : name), Make.Text(summary[0] + ". " + summary[1] + ".", "KReason"), chips, Make.Text(StrategyDraft.Modes.First(m => m.Key == mode).Line + (mode == "auto" && !on.State.Armed ? $" ▲ {Arming.Off(on.Account.Paper).Why} It places nothing now." : ""), "KReason"),
            Make.Stack(2, why.Select(w => (UIElement?)Make.Text("▲ " + w)).ToArray()), watch is not null && mode != "off" ? Make.Text(J.S(watch, "line"), "KReason") : null, Make.Text(record, "KReason"),
            Make.Wrapped(Make.Button("Change", () => StrategyBuilderPage.Open(on, s, fresh: false), $"Change {name}"),
                Make.Work("Test", () => Shown(async () => TestView.Of(await TestAsync(on, s, Start(on), false), hours => Take(on, TestWords.HoursCopy(s, hours, "")))), w => Say("▲ " + w), $"Test {name} on recent candles", busy: "Testing…"), menu), place);
        if (copy) card.Margin = new Thickness(24, 0, 0, 0);
        return card;
    }

    private async Task ModeAsync(Trading on, JsonObject s, string mode)
    {
        if (StrategyDraft.Mode(s) == mode) return;
        try
        {
            if (!await SureAsync(XamlRoot, on, s, mode)) return;
            var next = (JsonObject)s.DeepClone();
            StrategyDraft.SetMode(next, mode);
            await PutAsync(on, next, $"{J.S(s, "name")}: {StrategyDraft.Modes.First(m => m.Key == mode).Words.ToLowerInvariant()}.");
        }
        catch (Exception e) { Say("▲ Not changed. " + Make.Problem(e)); }
    }

    public static double Start(Trading on) => on.State.Balance is > 0 and <= 1e9 and var b ? b : 10_000;

    /// <summary>Replays a strategy as it stands, saved or not.</summary>
    public static async Task<JsonObject> TestAsync(Trading on, JsonObject s, double balance, bool compounding) => await CoreAsync(HttpMethod.Post, "/strategies/test", new JsonObject
    {
        ["strategy"] = s.DeepClone(), ["symbol"] = J.Words(s, "symbols").FirstOrDefault() ?? "", ["bars"] = 1500, ["start_balance"] = balance, ["compounding"] = compounding,
    }, on) as JsonObject ?? throw new InvalidOperationException("The test gave no result.");

    private Border Better(Trading on, JsonObject s, JsonNode? r)
    {
        var ranked = J.List(r, "ranked");
        UIElement Line(JsonObject x, string mark, UIElement? act) => Make.Row(mark + J.S(x, "label"), $"{J.D(x, "trades"):0} trades, {TestWords.R(J.D(x, "total_r"))}. First half {TestWords.R(J.D(x, "first_half_r"))}, second half {TestWords.R(J.D(x, "second_half_r"))}. {(J.B(x, "holds") ? "● Held in both" : "▲ Did not hold in both")}", act);
        var best = (int?)J.N(r, "best");
        var rows = ranked.Select((x, i) => (UIElement?)Line(x, i == best ? "★ " : "", J.O(x, "strategy") is { } better ? Make.Button("Look at it", () =>
        {
            // Its own name, id and way to run stay: only the settings that were tried change.
            var next = (JsonObject)better.DeepClone();
            foreach (var key in new[] { "id", "name", "enabled", "alert", "split_from" }) if (s[key] is { } v) next[key] = v.DeepClone(); else next.Remove(key);
            StrategyBuilderPage.Open(on, next, fresh: false);
        }, $"Look at {J.S(x, "label")}") : null));
        return Make.Card(new UIElement?[] { Make.Heading("Other settings, tried"), Make.Text(J.S(r, "summary")), J.O(r, "current") is { } now ? Line(now, "Now: ", null) : null }.Concat(rows).ToArray());
    }

    // ── Ready-made ──────────────────────────────────────────────────────────

    private string _market = "XAUUSD";

    private void ReadyMade(Trading on)
    {
        Loader? packs = null;
        var list = new Loader("the ready-made strategies", async () =>
        {
            var library = await CoreAsync(HttpMethod.Get, "/strategies/library", on: on);
            var markets = J.List(library, "markets").Select(m => (J.S(m, "symbol"), J.S(m, "label") is { Length: > 0 } l ? l : J.S(m, "symbol"))).ToList();
            if (markets.All(m => m.Item1 != _market) && markets.Count > 0) _market = markets[0].Item1;
            var place = Make.Stack(12);
            void Fill()
            {
                place.Children.Clear();
                foreach (var s in J.List(library, "strategies"))
                    if (J.List(s, "results").Concat(J.List(s, "by_timeframe")).Where(r => J.S(r, "symbol") == _market).ToList() is { Count: > 0 } tested) place.Children.Add(Ready(on, s, tested));
                if (place.Children.Count == 0) place.Children.Add(Make.Text("None was tested on this market."));
            }
            Fill();
            return Make.Stack(12, Make.Wrapped(Make.Pick("Market", markets, _market, m => { _market = m; Fill(); _ = packs!.ReloadAsync(); })), J.S(library, "note") is { Length: > 0 } note ? Make.Text(note, "KReason") : null, packs, place);
        });
        packs = new Loader("the best set for this market", async () =>
        {
            var pack = J.List(await CoreAsync(HttpMethod.Get, $"/strategies/packs?symbol={_market}", on: on), "packs").FirstOrDefault(p => J.S(p, "symbol") == _market);
            var chosen = J.List(pack, "setups").Where(x => J.Words(pack, "pack_ids").Contains(J.S(x, "library_id"))).ToList();
            if (chosen.Count == 0) return null;
            var curve = J.Numbers(pack, "pack_curve");
            return Make.Card(Make.Heading($"A set for {(J.S(pack, "label") is { Length: > 0 } l ? l : _market)}"), Make.Text($"{string.Join(", ", chosen.Select(c => $"{J.S(c, "name")} on {J.S(c, "timeframe")}"))}. Together in the test: {TestWords.R(J.D(pack, "pack_total_r"))}, largest drop {J.D(pack, "pack_max_dd_r"):0.0}R."),
                curve.Count > 1 ? new Curve(curve, 90) : null, Make.Text("Past results do not promise future ones.", "KReason"),
                Make.Wrapped(Make.Work("Add the set, off", async () =>
                {
                    await ChangeSettingsAsync(on, x => { foreach (var c in chosen) if (J.O(c, "strategy") is { } st) StrategyDraft.Put(x, StrategyDraft.Fresh(st, Guid.NewGuid().ToString(), $"{J.S(c, "name")}, {_market} {J.S(c, "timeframe")}", on.State.BrokerSymbol(_market) ?? _market)); });
                    Say($"Added {chosen.Count} strategies. They are off until you turn them on.");
                    (_tab, _) = ("Mine", 0);
                    Show();
                }, w => Say("▲ " + w), $"Add the set for {_market}, switched off")));
        });
        _place.Children.Add(list);
    }

    private Border Ready(Trading on, JsonObject s, List<JsonObject> tested)
    {
        var name = J.S(s, "name");
        var box = Make.Stack(8);
        foreach (var r in tested.DistinctBy(r => J.S(r, "timeframe")))
        {
            var frame = J.S(r, "timeframe");
            box.Children.Add(Make.Row($"{frame}: {TestWords.R(J.D(r, "total_r"))}", $"{J.D(r, "trades"):0} trades, {(J.D(r, "trades") > 0 ? $"{J.D(r, "wins") * 100 / J.D(r, "trades"):0}% won" : "none won")}, won ÷ lost {J.D(r, "profit_factor"):0.00}, largest drop {J.D(r, "max_drawdown_r"):0.0}R. {(J.B(r, "proven") ? "● Passed on candles it had not seen" : J.S(r, "verdict") switch { "holds" => "● Made money in both halves", var v => "▲ " + (v.Length > 0 ? char.ToUpperInvariant(v[0]) + v[1..].Replace('_', ' ') : "Not proven") })}",
                Make.Button("Use it", () =>
                {
                    var found = (JsonObject)(J.O(J.O(s, "variants"), frame) ?? J.O(s, "strategy")!).DeepClone();
                    if (J.O(J.O(s, "on_timeframe"), frame) is { } over) foreach (var (k, v) in over) found[k] = v?.DeepClone();
                    found["timeframe"] = frame;
                    Take(on, found, name, on.State.BrokerSymbol(_market) ?? _market);
                }, $"Use {name} on {_market} {frame}")));
        }
        return Make.Card(Make.Heading(name), Make.Text(J.S(s, "line")), Make.Text($"{J.S(s, "family")}. {J.S(s, "verdict")}".Trim(), "KReason"),
            new Expander { Header = $"How it works, and its results on {_market}", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = Make.Stack(8, Make.Stack(2, J.Words(s, "how").Select(h => (UIElement?)Make.Text("• " + h)).ToArray()), J.S(s, "origin") is { Length: > 0 } o ? Make.Text("From: " + o, "KReason") : null, box) });
    }

    // ── Found, read and replayed ────────────────────────────────────────────

    private void Find(Trading on)
    {
        var ask = Make.Field("What are you after?", "", hint: "Example: steady gold breakouts in the London session", width: 340);
        var symbol = Make.Field("Market", on.State.BrokerSymbol(DesktopSession.State.Main.Symbol) ?? "XAUUSD", width: 120);
        var (frame, style) = ("H1", "auto");
        var place = Make.Stack(12);
        _place.Children.Add(Make.Card(Make.Heading("Find a strategy for me"), Make.Text("The engine builds several, tests each on your broker’s candles, and puts the ones that lasted first.", "KReason"), ask,
            Make.Wrapped(symbol, Make.Pick("Timeframe", Timeframes.All.Select(t => (t, t)), frame, t => frame = t, 100), Make.Pick("Kind", new[] { ("auto", "Any"), ("smooth", "Steady"), ("trend", "Trend"), ("breakout", "Breakout"), ("reversal", "Reversal"), ("scalp", "Quick trades") }, style, t => style = t, 140)),
            Make.Wrapped(Make.Work("Find and test", async () =>
            {
                place.Children.Clear();
                var r = await CoreAsync(HttpMethod.Post, "/ai/strategy/discover", new JsonObject { ["prompt"] = ask.Text.Trim(), ["symbol"] = symbol.Text.Trim(), ["timeframe"] = frame, ["style"] = style, ["risk_pct"] = 0.5 }, on);
                var best = (int?)J.N(r, "best_index");
                place.Children.Add(Make.Text(J.S(r, "summary")));
                foreach (var (c, i) in J.List(r, "candidates").Select((c, i) => (c, i)))
                {
                    var curve = J.Numbers(c, "curve");
                    place.Children.Add(Make.Card(Make.Heading((i == best ? "★ " : "") + J.S(c, "label")), Make.Text(J.S(c, "why")),
                        Make.Figures(("Result", TestWords.R(J.D(c, "total_r")), Make.ResultColour(this, J.D(c, "total_r"))), ("Trades", $"{J.D(c, "trades"):0}", null), ("Won", $"{J.D(c, "win_rate_pct"):0}%", null), ("Won ÷ lost", $"{J.D(c, "profit_factor"):0.00}", null), ("Largest drop", $"{J.D(c, "max_drawdown_r"):0.0}R", null)),
                        curve.Count > 1 ? new Curve(curve, 90) : null, Make.Text($"First half {TestWords.R(J.D(c, "first_half_r"))}, second half {TestWords.R(J.D(c, "second_half_r"))}. {(J.B(c, "holds") ? "● Held in both" : "▲ Did not hold in both")}", "KReason"),
                        J.O(c, "strategy") is { } st ? Make.Wrapped(Make.Button("Use it", () => Take(on, st, J.S(c, "label")), $"Use {J.S(c, "label")}")) : null));
                }
            }, w => Say("▲ " + w), primary: true, busy: "Testing. This can take a few minutes…"))));
        _place.Children.Add(place);
    }

    private void Replay(Trading on)
    {
        var place = Make.Stack(10);
        _place.Children.Add(Make.Card(Make.Heading("Portfolio replay"), Make.Text("Compares markets and strategies on imported bid and ask data, sharing one account’s money. It never sends an order.", "KReason"), Make.Wrapped(Make.Work("Choose a research file", async () =>
        {
            if (await Files.PickAsync(".json") is not { } path) return;
            if (new FileInfo(path).Length > 16 * 1024 * 1024) throw new InvalidOperationException("That file is larger than 16 MB. Use the research command line for it.");
            JsonNode? input;
            try { input = JsonNode.Parse(await File.ReadAllTextAsync(path)); }
            catch (System.Text.Json.JsonException) { throw new InvalidOperationException("That is not a research file."); }
            var r = await CoreAsync(HttpMethod.Post, "/research/portfolio", input, on);
            var checkedOn = J.S(r, "version") == "native-validation-v1";
            var replay = checkedOn ? J.O(r, "holdout") : r as JsonObject;
            var curve = J.List(replay, "curve").Select(p => J.D(p, "equity")).ToList();
            place.Children.Clear();
            place.Children.Add(Make.Card(Make.Heading(checkedOn ? "On candles kept back" : "First look"), checkedOn ? Make.Text($"Chosen: {(J.S(r, "selected") is { Length: > 0 } s ? s : "none, no strategy was good enough")}") : null,
                Make.Text($"Result {J.S(replay, "net")} {J.S(replay, "currency")}, largest drop {J.S(replay, "max_drawdown_pct")}%, {J.List(replay, "trades").Count} closed trades."), curve.Count > 1 ? new Curve(curve) : null,
                J.S(J.O(r, "stressed_holdout"), "net") is { Length: > 0 } hard ? Make.Text($"With higher costs: {hard}.") : null,
                Make.Stack(4, J.List(J.O(replay, "diagnostics"), "by_strategy_symbol").Select(g => (UIElement?)Make.Row($"{J.S(g, "symbol")}, {J.S(g, "strategy")}", $"Result {J.S(J.O(g, "summary"), "net")}, before costs {J.S(J.O(g, "summary"), "gross")}, commission {J.S(J.O(g, "summary"), "commission")}, overnight {J.S(J.O(g, "summary"), "financing")}")).ToArray()),
                Make.Stack(2, J.Words(replay, "limitations").Select(l => (UIElement?)Make.Text("• " + l, "KReason")).ToArray()),
                Make.Wrapped(Make.Work("Save the full report", async () => { if (await Files.SaveAsync("portfolio-research", "Report", ".json") is { } to) { await File.WriteAllTextAsync(to, r!.ToJsonString(new System.Text.Json.JsonSerializerOptions { WriteIndented = true })); Say("Saved."); } }, w => Say("▲ " + w)))));
        }, w => Say("▲ " + w), primary: true, busy: "Replaying…"))));
        _place.Children.Add(place);
    }
}

/// <summary>What the engine found when it replayed a strategy.</summary>
internal static class TestView
{
    public static FrameworkElement Of(JsonObject r, Action<JsonArray>? keep = null)
    {
        var balance = TestWords.Balance(r);
        var split = J.O(r, "by_session");
        var trades = J.List(r, "sample");
        var box = Make.Stack(10, Make.Text($"{J.D(r, "trades"):0} trades, {TestWords.R(J.D(r, "total_r"))}, won {TestWords.Won(r)}", "KRowTitle"), Make.Text($"{TestWords.Prices(r)}. {TestWords.Costs(r)}", "KReason"));
        foreach (var note in new[] { J.S(r, "data_note"), J.S(r, "flow_note"), TestWords.Money(r) }) if (note.Length > 0) box.Children.Add(Make.Text(note));
        if (balance.Count > 1) { box.Children.Add(new Curve(balance, 110)); box.Children.Add(Make.Text("Balance after each closed trade.", "KReason")); }
        if (TestWords.Trust(r) is { Count: > 0 } trust) box.Children.Add(Make.Stack(2, trust.Select(t => (UIElement?)Make.Text(t)).Prepend(Make.Heading("How far to trust it")).ToArray()));
        if (J.List(split, "sessions") is { Count: > 0 } sessions && J.D(r, "trades") > 0)
        {
            box.Children.Add(Rows("By session, UK time", sessions));
            box.Children.Add(Make.Text(TestWords.Lost(r)));
            box.Children.Add(new Expander { Header = "Hours and days", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = Make.Stack(10, Rows("Hours, UK time", J.List(split, "blocks")), Rows("Days", J.List(split, "days").Where(d => J.D(d, "trades") > 0).ToList())) });
            if (keep is not null) box.Children.Add(TestWords.Hours(r) is { } hours ? Make.Wrapped(Make.Button("Make a copy that trades only the best hours", () => keep(hours))) : Make.Text("No hours made money on 5 trades or more, so there are none to keep yet.", "KReason"));
        }
        if (trades.Count > 0)
        {
            var list = new ListView { MaxHeight = 320, SelectionMode = ListViewSelectionMode.None };
            foreach (var t in trades) list.Items.Add(Make.Row(Make.Text(TestWords.Trade(t), "KReason"), Make.Text(TestWords.R(J.D(t, "r")), "KRowTitle"), line: false));
            box.Children.Add(new Expander { Header = J.B(r, "trades_listed_all") ? $"All {trades.Count} trades" : $"The {trades.Count} trades listed", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = list });
        }
        return Make.Card(box);
    }

    private static StackPanel Rows(string title, List<JsonObject> rows) => Make.Stack(2, rows.Select(x => (UIElement?)Make.Row(Make.Text(J.S(x, "label")), Make.Text(J.D(x, "trades") > 0 ? $"{J.D(x, "trades"):0} trades, won {TestWords.Won(x)}, {TestWords.R(J.D(x, "total_r"))}" : "no trades", "KReason"))).Prepend(Make.Text(title, "KRowTitle")).ToArray());

    /// <summary>Total R for every pair of two settings.</summary>
    public static FrameworkElement Grid(JsonNode? r)
    {
        var (across, down) = (J.Numbers(J.O(r, "x"), "values"), J.Numbers(J.O(r, "y"), "values"));
        var cells = (r as JsonObject)?["cells"] as JsonArray ?? new JsonArray();
        var best = (int?)J.N(r, "best");
        var grid = new Grid { ColumnSpacing = 14, RowSpacing = 6 };
        void Put(string words, int row, int column, string style)
        {
            var t = Make.Text(words, style);
            t.TextWrapping = TextWrapping.NoWrap;
            Microsoft.UI.Xaml.Controls.Grid.SetRow(t, row);
            Microsoft.UI.Xaml.Controls.Grid.SetColumn(t, column);
            grid.Children.Add(t);
        }
        for (var i = 0; i <= across.Count; i++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        for (var i = 0; i <= down.Count; i++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        for (var c = 0; c < across.Count; c++) Put(StrategyDraft.Plain(Math.Round(across[c], 2)), 0, c + 1, "KReason");
        for (var y = 0; y < down.Count; y++)
        {
            Put(StrategyDraft.Plain(Math.Round(down[y], 2)), y + 1, 0, "KReason");
            for (var x = 0; x < across.Count; x++) { var at = y * across.Count + x; Put((at == best ? "★ " : "") + TestWords.Cell(at < cells.Count ? cells[at] as JsonObject : null), y + 1, x + 1, "KBody"); }
        }
        return Make.Card(Make.Heading("Result for each pair, times the risk"), Make.Text($"{J.S(r, "x_label")} goes across. {J.S(r, "y_label")} goes down. ★ is the best. — could not be tried.", "KReason"), new ScrollViewer { HorizontalScrollMode = ScrollMode.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, VerticalScrollMode = ScrollMode.Disabled, Content = grid },
            Make.Stack(2, J.Words(r, "words").Select(w => (UIElement?)Make.Text(w)).ToArray()));
    }
}

/// <summary>Builds or changes one strategy, step by step. Nothing is saved until the last step says so.</summary>
internal sealed partial class StrategyBuilderPage : Page
{
    private sealed class Draft
    {
        public required string Account { get; init; }
        public required JsonObject Strategy { get; set; }
        public required bool Fresh { get; init; }
        /// <summary>Started from nothing, so how to start it is still to be chosen.</summary>
        public bool Blank { get; set; }
        public string Way { get; set; } = BuildWays.Steps;
        /// <summary>What was typed or pasted for each way, and what the engine made of it.</summary>
        public Dictionary<string, string> Typed { get; } = new();
        public Dictionary<string, JsonNode?> Read { get; } = new();
        public int Step { get; set; }
        public bool Touched { get; set; }
    }

    /// <summary>The one being worked on: looking at another page and coming back does not lose it.</summary>
    private static Draft? _draft;

    private readonly StackPanel _place = new() { Spacing = 14 }, _step = new() { Spacing = 12 };
    private readonly TextBlock _problem = Make.Says();
    private readonly DispatcherTimer _ask = new() { Interval = TimeSpan.FromMilliseconds(400) };
    private readonly Dictionary<string, string> _typed = new();
    private int _asked;

    public static void Open(Trading on, JsonObject strategy, bool fresh)
    {
        _draft = new Draft { Account = on.Account.Id, Strategy = (JsonObject)strategy.DeepClone(), Fresh = fresh };
        DesktopSession.Go("/strategies/build");
    }

    private static Draft New(Trading on) => new()
    {
        Account = on.Account.Id, Fresh = true, Blank = true,
        Strategy = StrategyDraft.New(Guid.NewGuid().ToString(), new[] { DesktopSession.State.Main.Symbol is { Length: > 0 } s ? on.State.BrokerSymbol(s) ?? s : "XAUUSD" }),
    };

    /// <summary>A new strategy, or the new one that was being worked on and is not saved yet.</summary>
    public static void OpenNew(Trading on)
    {
        if (_draft is not { Fresh: true, Touched: true } d || d.Account != on.Account.Id) _draft = New(on);
        DesktopSession.Go("/strategies/build");
    }

    public StrategyBuilderPage()
    {
        _ask.Tick += (_, _) => { _ask.Stop(); _ = CheckAsync(); };
        Body.Children.Add(_place);
        Begin();
    }

    protected override void Live() { if (_draft is null) Begin(); }

    /// <summary>Opened from the search there is nothing to work on yet, so a new one is started.</summary>
    private void Begin()
    {
        if (_draft is null && Account.Now is { } on) _draft = New(on);
        if (_draft is not null) { Show(); return; }
        _place.Children.Clear();
        if (NeedsAccount("Strategies are kept with each account, and its engine runs them.") is { } none) _place.Children.Add(none);
    }

    protected override void Gone() => _ask.Stop();

    private static JsonObject S => _draft!.Strategy;
    private static Trading? On => Account.Now is { } on && on.Account.Id == _draft?.Account ? on : null;

    private void Show()
    {
        var d = _draft!;
        _typed.Clear();
        _place.Children.Clear();
        var writing = d.Blank && d.Step == 0 && d.Way != BuildWays.Steps;
        _place.Children.Add(Make.Row(Make.Heading(writing ? "Build a strategy" : $"Step {d.Step + 1} of {StrategyDraft.Steps.Length}: {StrategyDraft.Steps[d.Step]}"), Make.Button("Leave without saving", async () =>
        {
            if (d.Touched && !await Make.AskAsync(XamlRoot, "Leave without saving?", d.Fresh ? "This strategy is not saved yet, so it is lost." : "Your changes are lost. The saved strategy stays as it was.", "Leave", "Stay", danger: true)) return;
            _draft = null;
            DesktopSession.Go("/strategies");
        }), line: false));
        if (d.Blank && d.Step == 0)
            _place.Children.Add(Make.Wrapped(BuildWays.All.Select(w => (UIElement?)Make.Chip(w.Label, w.Key == d.Way, () => { d.Way = w.Key; Show(); }, $"Build it: {w.Label}")).ToArray()));
        if (writing) { Write(d); return; }
        _place.Children.Add(Make.Wrapped(StrategyDraft.Steps.Select((s, i) => (UIElement?)Make.Chip($"{i + 1}. {s}", i == d.Step, () => Move(i))).ToArray()));
        _place.Children.Add(_step);
        _place.Children.Add(_problem);
        _place.Children.Add(Make.Wrapped(Make.Button("Back", () => Move(d.Step - 1), enabled: d.Step > 0), d.Step < StrategyDraft.Steps.Length - 1 ? Make.Button("Next", () => Move(d.Step + 1), primary: true) : null));
        Fill();
        _ = CheckAsync();
    }

    /// <summary>In words or from Pine: what was typed, a way to have it read, and exactly what was taken from it and what was not.</summary>
    private void Write(Draft d)
    {
        var (way, pine) = (d.Way, d.Way == BuildWays.Pine);
        TextBox box = pine ? StudioPage.Editor("") : new TextBox { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, PlaceholderText = "Example: " + BuildWays.Example };
        box.Height = pine ? 240 : 130;
        box.Header = pine ? "Pine strategy" : "In your own words";
        AutomationProperties.SetName(box, (string)box.Header);
        box.Text = d.Typed.GetValueOrDefault(way, "");
        var answer = Make.Stack(12);
        void Told()
        {
            answer.Children.Clear();
            if (!d.Read.TryGetValue(way, out var r)) return;
            var (taken, left, found) = BuildWays.Of(way, r);
            answer.Children.Add(Make.Card(found is null ? Make.Notice("▲ " + BuildWays.Nothing(way)) : null,
                taken.Count == 0 ? null : Make.Heading("What we read"), taken.Count == 0 ? null : Make.Stack(3, taken.Select(x => (UIElement?)Make.Text("✓ " + x)).ToArray()),
                left.Count == 0 ? null : Make.Heading(pine ? "Could not be converted" : "Not understood. Nothing was taken from these"), left.Count == 0 ? null : Make.Stack(3, left.Select(x => (UIElement?)Make.Text("▲ " + x)).ToArray()),
                found is null ? null : Make.Text("It starts switched off. You can change every part of it in the steps before you save it.", "KReason"),
                found is null ? null : Make.Wrapped(Make.Button("Review, test and save", () =>
                {
                    d.Strategy = StrategyDraft.Fresh(found, Guid.NewGuid().ToString());
                    // From here it is a strategy to change: reading it again would undo what is changed in the steps.
                    (d.Way, d.Touched, d.Blank) = (BuildWays.Steps, true, false);
                    Show();
                }, primary: true))));
        }
        box.TextChanged += (_, _) =>
        {
            if (box.Text == d.Typed.GetValueOrDefault(way, "")) return;
            d.Typed[way] = box.Text;
            d.Touched = true;
            // What was read is of the words as they were.
            if (d.Read.Remove(way)) Told();
        };
        _place.Children.Add(Make.Card(Make.Text(BuildWays.Line(way), "KReason"), box, Make.Wrapped(Make.Work(pine ? "Convert it" : "Read it", async () =>
        {
            var typed = pine ? ScriptWords.Code(box.Text) : box.Text;
            if (typed.Trim().Length == 0) throw new InvalidOperationException(pine ? "Paste the script first." : "Write the strategy first.");
            if (On is not { } on) throw new InvalidOperationException("The account this strategy belongs to is not connected. Go back to it first.");
            var asked = box.Text;
            var r = await CoreAsync(HttpMethod.Post, pine ? "/strategies/import-pine" : "/strategies/read", new JsonObject { [pine ? "source" : "text"] = pine ? typed : typed.Trim() }, on);
            if (box.Text != asked) return;
            d.Read[way] = r;
            Say("");
            Told();
        }, w => Say("▲ " + w), primary: true, busy: "Reading…"), pine ? Make.Button("Open Pine Studio", () => DesktopSession.Go("/scripts/studio")) : null)));
        _place.Children.Add(answer);
        Told();
    }

    private void Move(int step)
    {
        if (_typed.Values.FirstOrDefault(p => p.Length > 0) is { } wrong) { Make.Say(_problem, "▲ " + wrong); return; }
        _draft!.Step = Math.Clamp(step, 0, StrategyDraft.Steps.Length - 1);
        Show();
    }

    /// <summary>Something changed: the engine is asked whether it would run this.</summary>
    private void Changed(bool redraw = false)
    {
        _draft!.Touched = true;
        if (redraw) { _typed.Clear(); Fill(); }
        _ask.Stop();
        _ask.Start();
    }

    private async Task<bool> CheckAsync()
    {
        if (_draft is null) return false;
        if (_typed.Values.FirstOrDefault(p => p.Length > 0) is { } wrong) { Make.Say(_problem, "▲ " + wrong); return false; }
        if (J.Words(S, "symbols").Count == 0) { Make.Say(_problem, "▲ Choose at least one market."); return false; }
        if (On is not { } on) { Make.Say(_problem, "▲ The account this strategy belongs to is not connected. Go back to it to save."); return false; }
        var turn = ++_asked;
        try
        {
            var r = await CoreAsync(HttpMethod.Post, "/strategies/check", S.DeepClone(), on);
            if (turn != _asked) return false;
            Make.Say(_problem, J.B(r, "ok") ? "" : "▲ " + J.S(r, "problem"));
            return J.B(r, "ok");
        }
        catch (Exception e) { if (turn == _asked) Make.Say(_problem, "▲ It could not be checked. " + Make.Problem(e)); return false; }
    }

    // ── What a step asks ────────────────────────────────────────────────────

    private UIElement Ask(JsonObject doc, StrategyField f, bool redraw = false)
    {
        if (f.IsSwitch) return Make.Switch(f.Label, f.Line, J.B(doc, f.Key, f.Usual.GetValue<bool>()), on => { f.Set(doc, JsonValue.Create(on)); Changed(redraw); }, line: false);
        if (f.Choices is { } choices)
        {
            var now = f.Words(doc);
            return Make.Pick(f.Label, choices.Any(c => c.Key == now) ? choices : choices.Append((now, now)), now, v => { f.Set(doc, JsonValue.Create(v)); Changed(redraw); }, 200);
        }
        var key = $"{doc.GetHashCode()}{f.Key}";
        var box = Make.Field(f.Label, f.Words(doc), typed =>
        {
            var (value, problem) = f.Typed(typed);
            _typed[key] = problem ?? "";
            if (value is not null) f.Set(doc, value);
            Changed();
        }, width: 170);
        // On its own in a card it would stretch the whole way across.
        box.HorizontalAlignment = HorizontalAlignment.Left;
        return f.Line.Length > 0 ? Make.Stack(2, box, Make.Text(f.Line, "KReason")) : box;
    }

    /// <summary>Numbers and choices side by side, switches under them.</summary>
    private StackPanel Asks(JsonObject doc, IEnumerable<StrategyField> fields)
    {
        var all = fields.ToList();
        return Make.Stack(8, all.Any(f => !f.IsSwitch) ? Make.Wrapped(all.Where(f => !f.IsSwitch).Select(f => (UIElement?)Ask(doc, f)).ToArray()) : null, Make.Stack(0, all.Where(f => f.IsSwitch).Select(f => (UIElement?)Ask(doc, f)).ToArray()));
    }

    private UIElement Ticks(string title, IEnumerable<(string Key, string Words)> choices, IReadOnlyList<string> on, Action<List<string>> set, bool redraw = false)
    {
        var chosen = on.ToList();
        return Make.Stack(4, title.Length > 0 ? Make.Text(title) : null, Make.Wrapped(choices.Select(c =>
        {
            var tick = new CheckBox { Content = c.Words, IsChecked = chosen.Contains(c.Key), MinWidth = 0 };
            tick.Click += (_, _) => { if (tick.IsChecked == true) chosen.Add(c.Key); else chosen.Remove(c.Key); set(chosen); Changed(redraw); };
            return (UIElement?)tick;
        }).ToArray()));
    }

    private void Fill()
    {
        _step.Children.Clear();
        foreach (var part in (_draft!.Step switch { 0 => Where(), 1 => Entry(), 2 => Checks(), 3 => StopAndTarget(), 4 => Exits(), 5 => HoursAndRisk(), _ => Finish() }).OfType<UIElement>()) _step.Children.Add(part);
    }

    private IEnumerable<UIElement?> Where()
    {
        yield return Make.Wrapped(Make.Field("Name", J.S(S, "name"), t => { S["name"] = t; Changed(); }, width: 240), Make.Pick("Timeframe", StrategyDraft.Frames, J.S(S, "timeframe"), t => { S["timeframe"] = t; Changed(); }, 110));
        var own = J.Words(S, "symbols");
        var usual = (On is { } on ? on.State.Specs.Keys : Enumerable.Empty<string>()).ToList();
        // What it trades, what is watched, and gold, bitcoin and the indices by this broker's names. Any other is a search away.
        var offered = own.Concat(new[] { "XAUUSD", "BTCUSD", "NAS100", "SP500", "GER40" }.Concat(DesktopSession.Brand.Symbols).Select(m => On?.State.BrokerSymbol(m) ?? (usual.Count == 0 ? m : ""))).Where(m => m.Length > 0).Distinct(StringComparer.OrdinalIgnoreCase).Take(40);
        yield return Ticks("Markets. It never trades one you have not ticked.", offered.Select(m => (m, m)), own, m => S["symbols"] = StrategyDraft.Strings(m));
        var other = Make.Field("Another market", "", width: 160);
        yield return Make.Wrapped(other, Make.Button("Add it", () =>
        {
            var name = other.Text.Trim();
            if (name.Length == 0) return;
            var real = On?.State.BrokerSymbol(name) ?? (usual.Count == 0 ? name.ToUpperInvariant() : null);
            if (real is null) { Make.Say(_problem, $"▲ This account has no market called {name}."); return; }
            if (!own.Contains(real)) S["symbols"] = StrategyDraft.Strings(own.Append(real));
            Changed(redraw: true);
        }));
    }

    private IEnumerable<UIElement?> Entry()
    {
        var all = StrategyDraft.AllTriggers(S);
        foreach (var (e, i) in all.Select((e, i) => (e, i)))
        {
            var kind = J.S(e, "kind");
            yield return Make.Card(Make.Row(Make.Heading(StrategyDraft.Words(e)), i > 0 ? Make.Button("Remove", () => { StrategyDraft.RemoveTrigger(S, i); Changed(true); }, $"Remove trigger {i + 1}") : null, line: false),
                Make.Pick(i == 0 ? "Main trigger" : $"Trigger {i + 1}", StrategyDraft.Triggers(i == 0, kind), kind, k => { StrategyDraft.SetTrigger(S, i, StrategyDraft.Entry(k)); Changed(true); }, 260),
                kind == "structure_break" ? Ticks("Which breaks", StrategyDraft.Breaks, J.Words(e, "kinds"), k => e["kinds"] = StrategyDraft.Strings(k)) : null,
                kind == "research" ? Setup(e) : null,
                kind == "pine" ? Make.Text("Its code is the script you added. Change it in the script editor and add it again.", "KReason") : null,
                Asks(e, StrategyDraft.EntryFields(kind)));
        }
        yield return Make.Wrapped(Make.Button("Add another trigger", () => { StrategyDraft.AddTrigger(S); Changed(true); }, enabled: all.Count < StrategyDraft.MostTriggers));
        if (all.Count > 1) yield return Make.Card(Make.Wrapped(Ask(S, StrategyDraft.Combine, true), J.S(S, "combine") == "any" ? null : Ask(S, StrategyDraft.Within)));
        yield return Make.Switch("Only with the market’s direction", "It takes buys only while the bigger trend is up, and sells only while it is down.", J.B(S, "with_bias_only", true), on => { S["with_bias_only"] = on; Changed(); }, line: false);
    }

    private StackPanel Setup(JsonObject e)
    {
        if (e["model"] is not JsonObject model) e["model"] = model = new JsonObject { ["setup"] = "trend_pullback" };
        var setup = J.S(model, "setup") is { Length: > 0 } s ? s : "trend_pullback";
        return Make.Stack(8, Make.Pick("Setup", StrategyDraft.SetupsFor(S, setup), setup, k => { StrategyDraft.ChooseSetup(e, k); Changed(true); }, 260), Asks(model, StrategyDraft.SetupFields(setup)));
    }

    private IEnumerable<UIElement?> Checks()
    {
        var frame = J.S(S, "timeframe");
        var list = J.List(S, "confirmations");
        yield return Make.Text(list.Count == 0 ? "None: the entry alone decides. Add one if a setup should also agree with something else." : "Every one must agree on the signal candle, or the trade is not taken.", "KReason");
        void Put(int at, JsonObject? with)
        {
            var next = list.Select(c => (JsonObject)c.DeepClone()).ToList();
            if (with is null) next.RemoveAt(at);
            else if (at == next.Count) next.Add(with);
            else next[at] = with;
            StrategyDraft.SetChecks(S, next);
            Changed(true);
        }
        foreach (var (c, i) in list.Select((c, i) => (c, i))) yield return Make.Card(Make.Row(Make.Heading(StrategyDraft.CheckWords(c, frame)), Make.Button("Remove", () => Put(i, null), $"Remove confirmation {i + 1}"), line: false), Check(c, frame, k => Put(i, StrategyDraft.Check(k, frame))));
        yield return Make.Wrapped(Make.Button("Add a confirmation", () => Put(list.Count, StrategyDraft.Check("ema_trend", frame)), enabled: list.Count < StrategyDraft.MostChecks));
    }

    private StackPanel Check(JsonObject c, string frame, Action<string> kind, bool inside = false)
    {
        var now = J.S(c, "kind");
        var box = Make.Stack(8, Make.Pick("Check", StrategyDraft.ChecksFor(S, now).Where(k => !inside || k.Key is not ("when_near" or "any_of")), now, kind, 240), Asks(c, StrategyDraft.CheckFields(now, frame)));
        if (now == "when_near")
        {
            box.Children.Add(Ticks("Zones", StrategyDraft.Zones, J.Words(c, "zones"), z => c["zones"] = StrategyDraft.Strings(z)));
            if (J.O(c, "require") is { } then) { box.Children.Add(Make.Text("Then this must agree:")); box.Children.Add(Check(then, frame, k => { c["require"] = StrategyDraft.Check(k, frame); Changed(true); }, true)); }
        }
        if (now == "any_of")
        {
            var checks = J.List(c, "checks");
            foreach (var (x, i) in checks.Select((x, i) => (x, i)))
                box.Children.Add(Make.Card(Check(x, frame, k => { ((JsonArray)c["checks"]!)[i] = StrategyDraft.Check(k, frame); Changed(true); }, true), checks.Count > 2 ? Make.Link("Remove this one", () => { ((JsonArray)c["checks"]!).RemoveAt(i); Changed(true); }) : null));
            box.Children.Add(Make.Wrapped(Make.Button("Add one to choose from", () => { ((JsonArray)c["checks"]!).Add(StrategyDraft.Check("candle", frame)); Changed(true); }, enabled: checks.Count < 6)));
        }
        return box;
    }

    private IEnumerable<UIElement?> StopAndTarget()
    {
        if (S["stop"] is not JsonObject stop) S["stop"] = stop = StrategyDraft.Stop("last_swing");
        var mode = J.S(stop, "mode");
        yield return Make.Card(Make.Heading("Stop"), Make.Text("A strategy works out its size from its stop, so each one has its own. This has nothing to do with the orders you place yourself.", "KReason"),
            Make.Pick("Where the stop goes", StrategyDraft.Stops, mode, m => { S["stop"] = StrategyDraft.Stop(m); Changed(true); }, 260), mode == "level" ? Ticks("Levels it may sit beyond", StrategyDraft.Levels, J.Words(stop, "kinds") is { Count: > 0 } k ? k : StrategyDraft.StopLevels, x => stop["kinds"] = StrategyDraft.Strings(x)) : null, Asks(stop, StrategyDraft.StopFields(mode)));
        var next = StrategyDraft.AtNextLevel(S);
        var pick = Make.Pick("Where the target goes", new[] { ("r", "A number of times the risk"), ("level", "At the next level") }, next ? "level" : "r", v => { StrategyDraft.ChooseTarget(S, v == "level"); Changed(true); }, 260);
        if (next && J.O(S, "target") is { } target) yield return Make.Card(Make.Heading("Target"), pick, Ticks("Levels it may stop short of", StrategyDraft.Levels, J.Words(target, "kinds") is { Count: > 0 } k2 ? k2 : StrategyDraft.TargetLevels, x => target["kinds"] = StrategyDraft.Strings(x)), Asks(target, StrategyDraft.TargetFields));
        else
        {
            var own = StrategyDraft.OwnAim(S);
            yield return Make.Card(Make.Heading("Target"), pick, Make.Wrapped(Make.Field("Times the risk", StrategyDraft.Plain(StrategyDraft.TargetR(S)), typed =>
            {
                var v = OrderDraft.Typed(typed);
                _typed["target"] = v is >= 0 and <= 20 ? "" : "Target: a number from 0 to 20.";
                if (v is >= 0 and <= 20) StrategyDraft.SetTargetR(S, v.Value);
                Changed();
            }, width: 170)), own is null ? null : Make.Text($"0 aims for {own}.", "KReason"));
        }
    }

    private IEnumerable<UIElement?> Exits()
    {
        yield return Make.Text(S["exits"] is null ? "None are on, so the account’s trade management looks after its trades." : "These replace the account’s breakeven and trailing for this strategy’s trades.", "KReason");
        foreach (var x in StrategyDraft.Exits)
        {
            var on = StrategyDraft.ExitOn(S, x);
            var card = Make.Card(Make.Switch(x.Label, x.Line, on, v => { StrategyDraft.SetExit(S, x, v); Changed(true); }, line: false), on ? Asks(StrategyDraft.ExitPart(S, x), x.Fields) : null);
            if (on && x.Key == "pyramid") ((StackPanel)card.Child).Children.Add(Ask(StrategyDraft.ExitPart(S, x), new StrategyField("require_protected", "Only after breakeven", JsonValue.Create(true))));
            yield return card;
        }
    }

    private IEnumerable<UIElement?> HoursAndRisk()
    {
        if (S["session"] is not JsonObject session) S["session"] = session = new JsonObject { ["start_minute"] = 0, ["end_minute"] = 0, ["days"] = new JsonArray(true, true, true, true, true, false, false) };
        UIElement Time(string label, string key) => Make.Field(label, StrategyDraft.Clock((int)J.D(session, key)), typed =>
        {
            var m = StrategyDraft.Minute(typed);
            _typed[key] = m is null ? $"{label}: write it as 08:30." : "";
            if (m is not null) session[key] = m.Value;
            Changed();
        }, width: 120);
        var days = StrategyDraft.DaysOf(S);
        yield return Make.Card(Make.Heading("Hours"), session["uk_hours"] is null ? Make.Stack(6, Make.Wrapped(Time("From, broker time", "start_minute"), Time("To, broker time", "end_minute")), Make.Text("The same time in both means all day.", "KReason"))
                : Make.Stack(6, Make.Text("It trades only the UK hours that a test picked out."), Make.Wrapped(Make.Button("Use a start and an end instead", () => { session.Remove("uk_hours"); Changed(true); }))),
            Ticks("Days", StrategyDraft.Days.Select((d, i) => ($"{i}", d)), Enumerable.Range(0, 7).Where(i => days[i]).Select(i => $"{i}").ToList(), on => session["days"] = new JsonArray(Enumerable.Range(0, 7).Select(i => (JsonNode?)on.Contains($"{i}")).ToArray())));
        yield return Make.Card(Make.Heading("Risk"), Asks(S, StrategyDraft.Risk));
        var used = StrategyDraft.Guards.Count(g => J.D(S, g.Key) != 0) + (J.B(S, "rollover_guard") ? 1 : 0);
        yield return new Expander { Header = $"When to stay out{(used > 0 ? $", {used} on" : "")}", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = Make.Stack(10, Make.Text("0 is off.", "KReason"), Asks(S, StrategyDraft.Guards), Ask(S, StrategyDraft.Rollover)) };
    }

    private IEnumerable<UIElement?> Finish()
    {
        var d = _draft!;
        yield return Make.Card(StrategyDraft.Summary(S).Select(l => (UIElement?)Make.Text("• " + l)).Prepend(Make.Heading(J.S(S, "name"))).ToArray());
        var place = Make.Stack(10);
        var balance = Make.Field("Start balance", StrategyDraft.Plain(On is { } now ? StrategiesPage.Start(now) : 10_000), width: 150);
        var compounding = new CheckBox { Content = "Each trade risks a share of the balance at the time" };
        double Balance() => OrderDraft.Typed(balance.Text) is > 0 and <= 1e9 and { } b ? b : throw new InvalidOperationException("Start balance: a number above 0.");
        void Tell(string words) => Make.Say(_problem, "▲ " + words);
        Trading Now() => On ?? throw new InvalidOperationException("The account this strategy belongs to is not connected.");
        yield return Make.Card(Make.Heading("Test it"), Make.Text("Replays it on the last 1,500 candles, as it stands here. Nothing is placed.", "KReason"), Make.Wrapped(balance, compounding), Make.Wrapped(
            Make.Work("Test on recent candles", async () =>
            {
                if (!await CheckAsync()) return;
                var r = await StrategiesPage.TestAsync(Now(), S, Balance(), compounding.IsChecked == true);
                place.Children.Clear();
                place.Children.Add(TestView.Of(r, hours => Open(Now(), TestWords.HoursCopy(S, hours, Guid.NewGuid().ToString()), fresh: true)));
            }, Tell, primary: true, busy: "Testing…"),
            Make.Work("Try a range of settings", async () =>
            {
                if (!await CheckAsync()) return;
                var on = Now();
                var market = J.Words(S, "symbols")[0];
                var choices = J.List(await CoreAsync(HttpMethod.Post, "/strategies/sweep/choices", new JsonObject { ["strategy"] = S.DeepClone(), ["symbol"] = market }, on)).Where(c => J.Numbers(c, "values").Count > 0).ToList();
                if (choices.Count < 2) throw new InvalidOperationException("This strategy has nothing to vary.");
                var (x, y) = (J.S(choices[0], "key"), J.S(choices[1], "key"));
                var names = choices.Select(c => (J.S(c, "key"), J.S(c, "label"))).ToList();
                var grid = Make.Stack(8);
                JsonObject Axis(string key) => new() { ["key"] = key, ["values"] = new JsonArray(J.Numbers(choices.First(c => J.S(c, "key") == key), "values").Take(6).Select(v => (JsonNode?)v).ToArray()) };
                place.Children.Clear();
                place.Children.Add(Make.Card(Make.Heading("Try a range of settings"), Make.Text("Replays it on the same candles for each pair of values.", "KReason"), Make.Wrapped(Make.Pick("Across", names, x, k => x = k), Make.Pick("Down", names, y, k => y = k)), Make.Wrapped(Make.Work("Try them", async () =>
                {
                    if (x == y) throw new InvalidOperationException("Choose two different settings.");
                    var r = await CoreAsync(HttpMethod.Post, "/strategies/sweep", new JsonObject { ["strategy"] = S.DeepClone(), ["symbol"] = market, ["bars"] = 1500, ["start_balance"] = Balance(), ["compounding"] = compounding.IsChecked == true, ["x"] = Axis(x), ["y"] = Axis(y) }, on);
                    grid.Children.Clear();
                    grid.Children.Add(TestView.Grid(r));
                }, Tell, busy: "Trying…")), grid));
            }, Tell)), place);
        var mode = StrategyDraft.Mode(S);
        yield return Make.Card(Make.Heading("When the setup appears"), Make.Wrapped(StrategyDraft.Modes.Select(m => (UIElement?)Make.Chip(m.Words, m.Key == mode, () => { StrategyDraft.SetMode(S, m.Key); Changed(true); }, $"{m.Words}. {m.Line}")).ToArray()), Make.Text(StrategyDraft.Modes.First(m => m.Key == mode).Line, "KReason"),
            Make.Wrapped(Make.Work(d.Fresh ? "Add the strategy" : "Save the changes", async () =>
            {
                if (!await CheckAsync()) return;
                var on = Now();
                if (!await StrategiesPage.SureAsync(XamlRoot, on, S, StrategyDraft.Mode(S))) return;
                await ChangeSettingsAsync(on, s => StrategyDraft.Put(s, S));
                var name = J.S(S, "name");
                _draft = null;
                DesktopSession.Go("/strategies");
                DesktopSession.Tell($"✓ {name} is saved on {on.Account.Name}.");
            }, Tell, primary: true, busy: "Saving…")));
    }
}
