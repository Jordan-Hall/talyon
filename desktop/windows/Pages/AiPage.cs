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
/// What the brand's AI makes of a market, and questions to it. It never
/// places anything: an idea opens the ordinary order ticket, where the member
/// changes it, confirms it, and it is sent once like any other order.
/// </summary>
internal sealed partial class AiPage : Page
{
    private static readonly string[] Quick =
    {
        "What is XAUUSD doing right now?",
        "Mark support and resistance on NAS100",
        "What size fits a $1,000 account?",
        "I lost three trades in a row. What should I do?",
        "How do I test a strategy properly?",
    };

    private readonly AiLimits _limits = new();
    private readonly ContentControl _view = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ContentControl _scan = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly StackPanel _answers = new() { Spacing = 10 };
    private string _symbol = "GER40", _mode = "auto";
    private int _asked;

    public AiPage() : base("What a market is doing, where its levels are, what size fits your account, and answers to your questions. It can be wrong, and it never places a trade.")
    {
        if (NeedsSignIn("Ask AI opens once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(Loader.Hub("the AI’s markets", "/v1/ai/models", Desk));
    }

    private UIElement Desk(JsonNode? n)
    {
        var symbols = J.Words(n, "supported_symbols");
        if (symbols.Count == 0) return Make.Text("The AI covers no markets at the moment.");
        if (!symbols.Contains(_symbol)) _symbol = symbols[0];
        _view.Content = Make.Text("Choose a market, then ask for its view.", "KReason");
        var market = Make.Pick("Market", symbols.Select(s => (s, MarketNames.WithSymbol(s))), _symbol, v => _symbol = v, 220);
        var mode = Make.Pick("How long to hold", new[] { ("auto", "Auto (15 minutes)"), ("scalp", "Scalp (5 minutes)"), ("swing", "Swing (1 hour)") }, _mode, v => _mode = v, 200);
        var question = Make.Field("Your question", "", hint: "What is GER40 doing?", width: 420);
        question.AcceptsReturn = false;
        async Task Ask(string words)
        {
            if (words.Trim().Length == 0) throw new InvalidOperationException("Type a question first.");
            var a = J.O(await HubAsync(HttpMethod.Post, "/v1/ai/ask", new JsonObject { ["question"] = words.Trim(), ["symbol"] = _symbol, ["mode"] = _mode, ["discipline"] = _limits.Body() }), "answer");
            question.Text = "";
            _answers.Children.Insert(0, Make.Card(Make.Text($"You: {J.S(a, "question")}", "KReason"), Make.Text(J.S(a, "answer")), Bullets(J.Words(a, "bullets")), J.S(a, "discipline_tip") is { Length: > 0 } tip ? Make.Text(tip, "KReason") : null));
            while (_answers.Children.Count > 12) _answers.Children.RemoveAt(12);
            if (AiView.Read(J.O(a, "decision")) is { } d) { _asked++; _view.Content = View(d); }
        }
        var ask = Make.Work("Ask", () => Ask(question.Text), w => Say("▲ " + w), "Ask the AI", busy: "Thinking…");
        question.KeyDown += (_, e) => { if (e.Key == global::Windows.System.VirtualKey.Enter && ask.IsEnabled) { e.Handled = true; new Microsoft.UI.Xaml.Automation.Peers.ButtonAutomationPeer(ask).Invoke(); } };
        return Make.Stack(14,
            Make.Card(Make.Heading("The AI’s view"), Make.Wrapped(market, mode), Make.Wrapped(
                Make.Work("Get its view", async () =>
                {
                    var mine = ++_asked;
                    var symbol = _symbol;
                    var d = J.O(await HubAsync(HttpMethod.Post, "/v1/ai/decide", new JsonObject { ["symbol"] = symbol, ["mode"] = _mode, ["discipline"] = _limits.Body() }), "decision");
                    if (mine == _asked) _view.Content = AiView.Read(d) is { } v ? View(v) : Make.Text("The AI gave no view.");
                }, w => Say("▲ " + w), primary: true, busy: "Looking…"),
                Make.Work("Look at every market", async () => _scan.Content = Scan(J.List(await HubAsync(HttpMethod.Get, "/v1/ai/scan"), "decisions")), w => Say("▲ " + w), busy: "Looking at each…"),
                Make.Button("Open its chart", () => DesktopSession.ShowMarket(Account.Now?.State.BrokerSymbol(_symbol) ?? _symbol))), _view),
            _scan,
            Make.Card(Make.Heading("Ask a question"), Make.Wrapped(Quick.Select(q => (UIElement?)Make.Work(q, () => Ask(q), w => Say("▲ " + w))).ToArray()), question, Make.Wrapped(ask), _answers),
            TrackRecord(), Limits(), Record(n));
    }

    private static UIElement? Bullets(IEnumerable<string> words)
    {
        var list = words.ToList();
        return list.Count == 0 ? null : Make.Stack(4, list.Select(w => (UIElement?)Make.Text("• " + w)).ToArray());
    }

    private UIElement View(AiView d)
    {
        var plan = J.O(d.Raw, "exit_plan");
        var limits = J.O(d.Raw, "discipline");
        string Level(string price, string rr, string why) => $"{AiView.Price(J.D(plan, price))}{(rr.Length > 0 ? $" ({J.D(plan, rr):0.00} R)" : "")}. {J.S(plan, why)}";
        var call = Make.Text($"{MarketNames.WithSymbol(d.Symbol)}: {d.Call}", "KRowTitle");
        var blocks = J.Words(limits, "blocks");
        return Make.Stack(10, call, Make.Text(J.S(d.Raw, "explanation")),
            d.Action is not ("BUY" or "SELL") ? null : Make.Figures(("Chance: buy / sell / flat", d.Chances, null), ("Entry", AiView.Price(d.Entry), null), ("Stop", AiView.Price(d.Stop), null), ($"Target ({d.Rr:0.00} R)", AiView.Price(d.Target), null),
                ("Discipline", $"{J.D(limits, "score"):0} of 100", null)),
            plan is null ? null : Make.Stack(4, Make.Text("Where it would get out", "KRowTitle"), Make.Text("Stop: " + Level("sl", "", "sl_reason")), Make.Text("First target: " + Level("tp1", "tp1_rr", "tp1_reason")), Make.Text("Second target: " + Level("tp2", "tp2_rr", "tp2_reason")),
                Make.Text("Breakeven: " + J.S(plan, "breakeven_trigger")), Make.Text("Trailing: " + J.S(plan, "trailing_rule"))),
            J.S(d.Raw, "matched_rule") is { Length: > 0 } rule ? Make.Text("Rule that fits now: " + rule) : null,
            blocks.Count == 0 ? null : Make.Notice(Make.Stack(4, Make.Text("▲ Why it holds back", "KRowTitle"), Bullets(blocks))),
            J.List(d.Raw, "top_drivers") is { Count: > 0 } why ? new Expander { Header = "What moved it most", HorizontalAlignment = HorizontalAlignment.Stretch, Content = Bullets(why.Select(w => $"{J.S(w, "feature")} ({J.D(w, "value"):+0.###;−0.###;0}): {J.S(w, "note")}")) } : null,
            Try(d));
    }

    private UIElement? Try(AiView d)
    {
        if (d.Action is not ("BUY" or "SELL")) return null;
        if (Account.Active is not { Paper: true } a) return Make.Text("To try this without real money, switch to a paper account.", "KReason");
        if (!d.Allowed) return Make.Text("It is held back by the limits below, so it is not offered as a trade.", "KReason");
        var symbol = Account.Now?.State.BrokerSymbol(d.Symbol);
        if (symbol is null) return Make.Text($"{a.Name} does not offer {d.Symbol}.", "KReason");
        return Make.Stack(4, Make.Wrapped(Make.Button("Open a ticket with these levels", () =>
        {
            TicketPage.From = new(symbol, d.Action == "BUY", d.Stop, d.Target, _limits["risk_per_trade_pct"]);
            DesktopSession.Go("/trade/new");
        })), Make.Text($"For {a.Name}. You can change every part of it, and nothing is sent until you send it.", "KReason"));
    }

    private UIElement Scan(List<JsonObject> rows) => Make.Card(new UIElement?[] { Make.Heading("Every market") }.Concat(rows.Select(AiView.Read).OfType<AiView>().OrderBy(d => d.Action == "WAIT").Select(d =>
        (UIElement?)Make.Row($"{MarketNames.WithSymbol(d.Symbol)}: {d.Call}", d.Action == "WAIT" ? J.S(d.Raw, "explanation") : $"Entry {AiView.Price(d.Entry)}, stop {AiView.Price(d.Stop)}, target {AiView.Price(d.Target)} ({d.Rr:0.00} R)",
            Make.Button("Show", () => { _asked++; _view.Content = View(d); _view.StartBringIntoView(); }, $"Show the view on {d.Symbol}")))).Append(rows.Count == 0 ? Make.Text("Nothing came back.") : null).ToArray());

    private UIElement Limits() => new Expander
    {
        Header = "Limits for the AI’s ideas", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
        Content = Make.Stack(10, Make.Text("They decide when the AI says wait. They are not your trading rules: those are on the Rules page.", "KReason"),
            Make.Wrapped(AiLimits.All.Select(l => (UIElement?)Make.Field(l.Words, OrderDraft.Plain(_limits[l.Key]), v => Say(_limits.Set(l.Key, v) is { } why ? "▲ " + why : ""))).ToArray())),
    };

    /// <summary>Every call the AI made on the hub and how each turned out. A hub from before it kept them has nothing to show.</summary>
    private static UIElement TrackRecord() => new Loader("how the AI’s calls turned out", async () =>
    {
        JsonNode? n;
        try { n = await HubAsync(HttpMethod.Get, "/v1/ai/record"); }
        catch (HubError e) when (e.Code == 404) { return null; }
        var total = J.O(n, "total");
        if (total is null) return null;
        UIElement? Part(string title, IEnumerable<(string Title, string Detail)> rows)
        {
            var all = rows.Select(r => (UIElement?)Make.Row(r.Title, r.Detail)).ToArray();
            return all.Length == 0 ? null : new Expander { Header = $"{title} ({all.Length})", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = Make.Stack(0, all) };
        }
        return Make.Card(Make.Heading("How its calls turned out"), Make.Text(J.S(total, "verdict"), "KRowTitle"),
            Make.Text($"The AI is asked about {J.Words(n, "swept_markets").Count} markets every {J.L(n, "sweep_minutes")} minutes, and whenever somebody asks it. Every buy or sell it gives is followed on live prices to its target, its stop or its time limit; the same call again while it is open counts once. The spread is counted; commission and overnight fees are not. 1 R is what the call risked.", "KReason"),
            J.L(total, "calls") > 0 ? Make.Figures(AiRecord.Figures(total)) : null,
            Part("By market", J.List(n, "groups").Select(AiRecord.Group)), Part("Open now", J.List(n, "open").Select(AiRecord.Call)), Part("Latest to finish", J.List(n, "finished").Select(AiRecord.Call)));
    });

    private UIElement Record(JsonNode? n)
    {
        UIElement? Part(string title, List<JsonObject> rows, Func<JsonObject, UIElement?> row) => rows.Count == 0 ? null : new Expander
        {
            Header = $"{title} ({rows.Count})", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = Make.Stack(0, rows.Select(row).ToArray()),
        };
        static string Tested(JsonObject o) => J.S(o, "tested") is { Length: > 0 } t ? $"It {t}." : "";
        static string Way(JsonObject o) => J.S(o, "side").ToLowerInvariant() is "buy" or "long" ? "▲ Buy" : "▼ Sell";
        if (J.List(n, "models").Count + J.List(n, "rules").Count == 0)
            return Make.Card(Make.Heading("Models and rules that may make calls"), Make.Text("None of its models or rules has proven that it makes money, so none of them gives buy or sell calls. It still describes markets, levels, risk and size."));
        return Make.Card(Make.Heading("Models and rules that may make calls"), Make.Text("Past results do not promise future ones.", "KReason"),
            Part("Models", J.List(n, "models"), m => Make.Row($"{J.S(m, "symbol")}, {J.S(m, "horizon")}", $"{Tested(m)} {J.D(m, "params"):0} settings.")),
            Part("Rules it found", J.List(n, "rules"), r => Make.Row($"{J.S(r, "symbol")} {Way(r)}, {J.S(r, "horizon_tag")}", $"{J.S(r, "rule_text")} {Tested(r)}")),
            Part("Strategies to learn from", J.List(n, "teachings"), t => Make.Row(Make.Stack(4, Make.Text($"{J.S(t, "symbol")} {Way(t)}, {J.S(t, "horizon")}", "KRowTitle"), Make.Text(J.S(t, "plain_english")), Make.Text(Tested(t), "KReason"),
                Make.Wrapped(J.S(t, "pine_script") is { Length: > 0 } pine ? Make.Button("Copy its Pine script", () => { Clipping.Copy(pine); Say("Copied. Paste it in Pine Studio to run it."); }, $"Copy the Pine script for {J.S(t, "symbol")}") : null,
                    J.S(t, "rust_code") is { Length: > 0 } rust ? Make.Button("Copy its Rust code", () => { Clipping.Copy(rust); Say("Copied."); }, $"Copy the Rust code for {J.S(t, "symbol")}") : null)))));
    }
}
