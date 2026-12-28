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
/// The member's non-negotiables for the account in use (web/src/pages/rules.tsx).
/// The engine checks every order against them. A rule is free to change for its
/// first day; after that a change waits 24 hours and can be called off.
/// </summary>
internal sealed partial class RulesPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private readonly TextBlock _lost = Make.Text("", "KRowTitle");
    private readonly ProgressBar _meter = new() { Minimum = 0 };
    private JsonNode? _book;
    private string _for = "", _said = "", _drawn = "";
    private double? _most;
    private int _version;

    public RulesPage() : base("Promises you make to yourself. Every order is checked against them, by hand or automatic. None are set for you.", every: 60) => Body.Children.Add(_place);

    protected override void Again() => _ = LoadAsync();

    protected override void Live()
    {
        var on = Account.Now;
        var key = on is null ? $"none|{Account.Active?.Id}|{Account.Status?.Title}|{Account.Status?.Detail}" : on.Account.Id;
        if (key != _for)
        {
            _for = key;
            _book = null;
            _drawn = "";
            _place.Children.Clear();
            if (on is null) _place.Children.Add(NeedsAccount("Your non-negotiables are kept with each account.") ?? new Border());
            else { _place.Children.Add(Make.Text("Loading your rules…", "KReason")); _ = LoadAsync(); }
        }
        if (on?.State.Today is { StartEquity: > 0 } day && _most is { } most)
        {
            var lost = Math.Max(0, (day.ForPercent - on.State.Equity) / day.ForPercent * 100);
            _lost.Text = $"{lost:0.0}% of {OrderDraft.Plain(most)}%";
            _meter.Maximum = most;
            _meter.Value = Math.Min(most, lost);
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(_meter, $"Lost today against your limit: {_lost.Text}");
        }
    }

    private async Task LoadAsync()
    {
        if (Account.Now is not { } on) return;
        var version = ++_version;
        try
        {
            var book = await CoreAsync(HttpMethod.Get, "/rulebook", on: on);
            if (version == _version && Account.Still(on)) Show(book);
        }
        catch (Exception e)
        {
            if (version != _version || !Account.Still(on)) return;
            if (_book is not null) { Say($"Not up to date: {Make.Problem(e)}"); return; }
            _place.Children.Clear();
            _place.Children.Add(Make.Text($"▲ Your rules did not load. {Make.Problem(e)}"));
            _place.Children.Add(Make.Wrapped(Make.Button("Try again", () => _ = LoadAsync())));
        }
    }

    private static string IdOf(JsonObject line) => J.S(J.O(line, "rule"), "id");
    private static string Left(long ms) { var m = Math.Max(1, (long)Math.Ceiling(ms / 60_000.0)); return m >= 60 ? $"{m / 60} h {m % 60} min" : $"{m} min"; }

    private void Show(JsonNode? book)
    {
        _version++;
        _book = book;
        var text = book?.ToJsonString() ?? "";
        var now = J.L(book, "now_ms");
        // The minutes left are on screen; anything else that is the same is not drawn again.
        var shape = $"{text.Replace(now.ToString(), "")}|{now / 60_000}";
        if (shape == _drawn) return;
        _drawn = shape;
        Ui.Free(_lost, _meter);
        _place.Children.Clear();
        _place.Children.Add(Make.Wrapped(Make.Button("Add rules", () => _ = AddAsync(), primary: true)));
        var lines = J.List(book, "rules");
        var waiting = J.List(book, "pending");
        var limits = lines.Select(l => J.O(J.O(l, "rule"), "limit")).Where(l => J.S(l, "metric") == "day_pnl_pct" && J.N(l, "value") < 0).Select(l => -J.D(l, "value")).ToList();
        _most = limits.Count > 0 ? limits.Min() : null;
        if (_most is not null)
        {
            _lost.Text = "Reading…";
            _place.Children.Add(Make.Card(Make.Row(Make.Text("Lost today"), _lost, line: false), _meter));
        }
        if (lines.Count == 0) _place.Children.Add(Make.Card(Make.Heading("None set yet"), Make.Text("Start with a pack, or say your rules in your own words.")));
        else
        {
            var cards = new Columns { Least = 420 };
            foreach (var l in lines) cards.Children.Add(Card(l, waiting.FirstOrDefault(p => J.S(p, "id") == IdOf(l)), now));
            _place.Children.Add(cards);
        }
        _place.Children.Add(Make.Card(Make.Heading("Quick packs"), Packs(p => _ = PackAsync(p))));
        Live();
    }

    private Border Card(JsonObject line, JsonObject? waiting, long now)
    {
        var links = J.Words(line, "links");
        var progress = J.O(line, "progress");
        var fired = (int)J.D(progress, "fired");
        var text = J.S(line, "text");
        var body = links.Count > 1
            ? Make.Stack(4, links.Select((w, i) => (UIElement?)Make.Text($"{(i < fired ? "✓ " : "")}{i + 1}. {w}", i == 0 ? "KRowTitle" : "KBody")).ToArray())
            : Make.Stack(0, Make.Text(text, "KRowTitle"));
        if (progress is not null && links.Count > 1)
            body.Children.Add(Make.Text($"{(fired == 0 ? "No step reached today." : $"Step {Math.Min(fired, links.Count)} of {links.Count} reached today.")} Starts over at midnight UTC.", "KReason"));
        if (waiting is not null)
            return Make.Card(body, Make.Text($"◷ {(waiting["to"] is null ? "Comes off" : "Changes")} in {Left(J.L(waiting, "effective_ms") - now)}{(J.S(waiting, "text") is { Length: > 0 } to ? $" to: {to}" : "")}"),
                Make.Wrapped(Make.Work("Keep it as it is", async () => { Show(await CoreAsync(HttpMethod.Delete, $"/rulebook/pending/{Uri.EscapeDataString(IdOf(line))}")); Say("The rule stays as it is."); }, Say, $"Keep as it is: {text}")));
        var free = J.L(line, "free_until_ms");
        var draft = J.O(line, "rule") is { } rule ? RuleDraft.FromRule(rule) : null;
        return Make.Card(body, Make.Text(now < free ? $"Free to change for {Left(free - now)} more" : "Changes take 24 hours", "KReason"),
            Make.Wrapped(draft is null ? null : Make.Button("Edit", () => _ = FormAsync(draft), $"Edit: {text}"), Make.Button("Remove", () => _ = RemoveAsync(line, free), $"Remove: {text}"),
                draft is null ? Make.Text("This one was written on another device and can only be removed here.", "KReason") : null));
    }

    private static StackPanel Packs(Action<(string Name, string About, IReadOnlyList<RuleDraft> Rules)> pick) =>
        Make.Stack(0, RuleDraft.Packs.Select(p => (UIElement?)Make.Row(p.Name, p.About, Make.Button("Look", () => pick(p), $"Look at {p.Name}"))).ToArray());

    private static UIElement Preview(RuleDraft d) => Make.Notice(Make.Stack(4, d.Words().Select((w, i) => (UIElement?)Make.Text(d.Words().Count > 1 ? $"{i + 1}. {w}" : w)).ToArray()));

    // ── Adding ──────────────────────────────────────────────────────────────

    private async Task AddAsync()
    {
        ContentDialog? dialog = null;
        Action? next = null;
        void Then(Action go) { next = go; dialog?.Hide(); }
        var box = new TextBox { Header = "In your own words", AcceptsReturn = true, Text = _said, TextWrapping = TextWrapping.Wrap, MaxLength = 2000, Height = 120, PlaceholderText = "Never risk more than 1%. Stop after 3 losses in a row. No trades near big news." };
        box.TextChanged += (_, _) => _said = box.Text;
        var note = Make.Says();
        var read = Make.Work("Read them", async () =>
        {
            if (box.Text.Trim().Length == 0) { Make.Say(note, "Type a rule first."); return; }
            var reading = await CoreAsync(HttpMethod.Post, "/rulebook/read", new JsonObject { ["text"] = box.Text });
            Then(() => _ = ReadAsync(reading));
        }, w => Make.Say(note, w), primary: true, busy: "Reading…");
        dialog = Make.Dialog(XamlRoot, "Add non-negotiables", Make.Stack(12, box, note, Make.Wrapped(read, Make.Button("Build one step by step", () => Then(() => _ = FormAsync(RuleDraft.New("risk_pct") with { Value = "1" })))),
            Make.Heading("Or add a pack"), Packs(p => Then(() => _ = PackAsync(p)))));
        await Make.ShowAsync(dialog);
        next?.Invoke();
    }

    /// <summary>Adds each that is not there yet, one after another. How many went in is said, also when one did not.</summary>
    private async Task PutAsync(IReadOnlyList<JsonObject> wanted)
    {
        if (Account.Now is not { } on) throw new InvalidOperationException("The account is not connected yet.");
        var have = J.List(_book, "rules").Select(l => J.O(l, "rule")).OfType<JsonObject>().ToList();
        var rules = wanted.Where(r => !have.Any(h => RuleDraft.Same(h, r))).ToList();
        if (rules.Count == 0) { Say(wanted.Count == 1 ? "You already have that rule." : "You already have those rules."); return; }
        var done = 0;
        try
        {
            foreach (var r in rules)
            {
                Show(await CoreAsync(HttpMethod.Post, "/rulebook/rules", (JsonObject)r.DeepClone(), on));
                done++;
            }
        }
        catch (Exception e) when (done > 0)
        {
            Say($"{done} of {rules.Count} were added. The next one was not: {Make.Problem(e)}");
            return;
        }
        _said = "";
        Say($"{done} rule{(done == 1 ? "" : "s")} added. Every order is checked against {(done == 1 ? "it" : "them")} from now on.");
    }

    private async Task ReadAsync(JsonNode? reading)
    {
        var rules = J.List(reading, "rules");
        var off = new HashSet<int>();
        var unread = J.Words(reading, "unread");
        string? build = null;
        ContentDialog? dialog = null;
        var list = Make.Stack(0, rules.Select((r, i) => (UIElement?)Make.Switch(J.S(r, "text"), $"You said: “{J.S(r, "sentence")}”", true, on => { if (on) off.Remove(i); else off.Add(i); })).ToArray());
        var note = Make.Says();
        dialog = Make.Dialog(XamlRoot, "Is this what you meant?", Make.Stack(12, rules.Count > 0 ? list : Make.Text("None of that could be read as a rule. Set one up step by step instead."),
            unread.Count > 0 ? Make.Heading("Not read as a rule") : null, Make.Stack(0, unread.Select(s => (UIElement?)Make.Row(Make.Text($"“{s}”"), Make.Button("Set it up", () => { build = s; dialog!.Hide(); }, $"Set up: {s}"))).ToArray()), note));
        if (rules.Count > 0)
        {
            dialog.PrimaryButtonText = "Add the ones that are on";
            dialog.CloseButtonText = "Not now";
        }
        await SaveInAsync(dialog, note, () => PutAsync(rules.Where((_, i) => !off.Contains(i)).Select(r => J.O(r, "rule")).OfType<JsonObject>().ToList()));
        if (build is not null) await FormAsync(RuleDraft.New("risk_pct"), build);
    }

    private async Task PackAsync((string Name, string About, IReadOnlyList<RuleDraft> Rules) pack)
    {
        var note = Make.Says();
        var dialog = Make.Dialog(XamlRoot, pack.Name, Make.Stack(10, Make.Text(pack.About), Make.Stack(8, pack.Rules.Select(d => (UIElement?)Preview(d)).ToArray()), note));
        dialog.PrimaryButtonText = $"Add {pack.Rules.Count} rules";
        dialog.CloseButtonText = "Not now";
        await SaveInAsync(dialog, note, () => PutAsync(pack.Rules.Select(r => r.ToRule()).ToList()));
    }

    /// <summary>Saves from inside a dialog: it stays open, with the reason, when that does not work.</summary>
    private static async Task SaveInAsync(ContentDialog dialog, TextBlock note, Func<Task> save)
    {
        dialog.PrimaryButtonClick += async (d, e) =>
        {
            var wait = e.GetDeferral();
            d.IsPrimaryButtonEnabled = false;
            try { await save(); }
            catch (Exception x) { e.Cancel = true; Make.Say(note, Make.Problem(x)); }
            finally { d.IsPrimaryButtonEnabled = true; wait.Complete(); }
        };
        await Make.ShowAsync(dialog);
    }

    private async Task RemoveAsync(JsonObject line, long free)
    {
        var note = Make.Says();
        var dialog = Make.Dialog(XamlRoot, "Remove this rule?", Make.Stack(10, Make.Text(J.S(line, "text"), "KRowTitle"),
            Make.Text(DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() < free ? "It is less than a day old, so it comes off now." : "It comes off in 24 hours. You can change your mind until then."), note));
        dialog.PrimaryButtonText = "Remove";
        dialog.CloseButtonText = "Keep it";
        dialog.DefaultButton = ContentDialogButton.Close;
        await SaveInAsync(dialog, note, async () =>
        {
            var next = await CoreAsync(HttpMethod.Delete, $"/rulebook/rules/{Uri.EscapeDataString(IdOf(line))}");
            Show(next);
            Say(J.List(next, "pending").Any(p => J.S(p, "id") == IdOf(line)) ? "The rule comes off in 24 hours." : "Rule removed.");
        });
    }

    // ── The form ────────────────────────────────────────────────────────────

    private async Task FormAsync(RuleDraft start, string? said = null)
    {
        var d = start;
        var note = Make.Says();
        var place = new StackPanel { Spacing = 12, MinWidth = 420 };
        var preview = new Border();
        var problem = Make.Text("", "KReason");
        void Words() { preview.Child = (FrameworkElement)Preview(d); problem.Text = d.Problem() is { } p ? $"▲ {p}" : ""; }
        void Set(RuleDraft next, bool redraw = false) { d = next; Words(); if (redraw) DispatcherQueue.TryEnqueue(Draw); }

        void Draw()
        {
            place.Children.Clear();
            var kind = RuleDraft.KindOf(d.Kind);
            if (said is not null) place.Children.Add(Make.Text($"You said: “{said}”", "KReason"));
            place.Children.Add(preview);
            place.Children.Add(Make.Pick("What to watch", RuleDraft.Kinds.Select(k => (k.Key, $"{k.Group}: {k.Label}")), d.Kind, v => Set(d.WithKind(v), true), 420));
            if (kind.Unit is { } unit)
            {
                var value = Make.Field(char.ToUpperInvariant(unit[0]) + unit[1..], d.Value, v => Set(d with { Value = v }), width: 200);
                place.Children.Add(value);
                place.Children.Add(Make.Wrapped((kind.Quick ?? Array.Empty<double>()).Select(q => (UIElement?)Make.Button(OrderDraft.Plain(q), () => value.Text = OrderDraft.Plain(q))).ToArray()));
            }
            var can = RuleDraft.DoesFor(d.Kind);
            string Does(string key) => RuleDraft.DoesWords.First(w => w.Key == key).Words;
            if (can.Count > 1) place.Children.Add(Make.Pick("What happens", can.Select(c => (c, Does(c))), d.Does, v => Set(d with { Does = v, Steps = Array.Empty<RuleStep>() }, true), 300));
            if (d.Does == "pause_minutes") place.Children.Add(Make.Field("Pause for how many minutes", d.Minutes, v => Set(d with { Minutes = v })));
            if (kind.Chain)
            {
                place.Children.Add(Make.Heading("And if it keeps going"));
                for (var i = 0; i < d.Steps.Count; i++)
                {
                    var (at, step, before) = (i, d.Steps[i], d.Above(i));
                    void Step(RuleStep s, bool redraw = false) => Set(d with { Steps = d.Steps.Select((x, j) => j == at ? s : x).ToList() }, redraw);
                    var names = new Dictionary<string, string> { ["losses"] = "More losses", ["down"] = "The day is down by", ["at_once"] = "Straight after" };
                    place.Children.Add(Make.Card(Make.Text($"Step {i + 2}", "KRowTitle"),
                        Make.Pick("If this happens next", RuleDraft.TriggersAfter(before).Select(t => (t, names[t])), step.On, v =>
                        {
                            var does = RuleDraft.DoesAfter(before, v);
                            Step(d.Steps[at] with { On = v, Value = v == "at_once" ? "" : d.Steps[at].Value.Length > 0 ? d.Steps[at].Value : "1", Does = does.Contains(d.Steps[at].Does) ? d.Steps[at].Does : does[0] }, true);
                        }),
                        step.On == "at_once" ? null : Make.Field(step.On == "losses" ? "How many more" : "Percent", step.Value, v => Step(d.Steps[at] with { Value = v })),
                        Make.Pick("Do this", RuleDraft.DoesAfter(before, step.On).Select(a => (a, Does(a))), step.Does, v => Step(d.Steps[at] with { Does = v }, true)),
                        step.Does == "pause_minutes" ? Make.Field("For how many minutes", step.Minutes, v => Step(d.Steps[at] with { Minutes = v })) : null,
                        Make.Wrapped(Make.Button("Remove this step", () => Set(d with { Steps = d.Steps.Take(at).ToList() }, true)))));
                }
                if (d.CanAddStep) place.Children.Add(Make.Wrapped(Make.Button("Add a step", () => Set(d with { Steps = d.Steps.Append(d.NextStep()).ToList() }, true))));
                else if (d.Steps.Count == 0) place.Children.Add(Make.Text("Nothing can follow this.", "KReason"));
            }
            place.Children.Add(Make.Pick("Whose trades", new[] { ("all", "All trades"), ("own", "Only ones placed by hand"), ("auto", "Only automatic ones") }, d.Who, v => Set(d with { Who = v }), 300));
            place.Children.Add(Make.Heading("Markets, days and hours"));
            place.Children.Add(Make.Field("Markets, separated by commas. Blank is all of them", d.Markets, v => Set(d with { Markets = v }), "XAUUSD, BTCUSD", 420));
            Button Hours(string name, RuleDraft next) => Make.Button(name, () => Set(next, true));
            place.Children.Add(Make.Wrapped(Hours("Weekdays", d with { Days = new[] { 1, 2, 3, 4, 5 } }), Hours("London 08:00 to 13:00", d with { From = "08:00", To = "13:00", Zone = "london" }),
                Hours("Overlap 13:00 to 17:00", d with { From = "13:00", To = "17:00", Zone = "london" }), Hours("London and New York 08:00 to 17:00", d with { From = "08:00", To = "17:00", Zone = "london" }),
                Hours("Clear", d with { Days = Array.Empty<int>(), From = "", To = "" })));
            place.Children.Add(Make.Wrapped(RuleDraft.DayNames.Select((name, i) => (UIElement?)Make.Chip(name, d.Days.Contains(i + 1),
                () => Set(d with { Days = d.Days.Contains(i + 1) ? d.Days.Where(x => x != i + 1).ToList() : d.Days.Append(i + 1).ToList() }, true))).ToArray()));
            place.Children.Add(Make.Wrapped(Make.Field("From", d.From, v => Set(d with { From = v.Trim() }), "08:00", 100), Make.Field("To", d.To, v => Set(d with { To = v.Trim() }), "17:00", 100),
                Make.Pick("Time zone", new[] { ("london", "London"), ("new_york", "New York"), ("fixed", "UTC") }, d.Zone, v => Set(d with { Zone = v }), 130)));
            place.Children.Add(problem);
            place.Children.Add(note);
            Words();
        }
        Draw();
        var dialog = Make.Dialog(XamlRoot, start.Base is null ? "Add a rule" : "Edit rule", place);
        dialog.PrimaryButtonText = start.Base is null ? "Add the rule" : "Save the change";
        dialog.CloseButtonText = "Cancel";
        // Enter in a box keeps what was typed; it does not save the rule.
        dialog.DefaultButton = ContentDialogButton.None;
        await SaveInAsync(dialog, note, async () =>
        {
            if (d.Problem() is { } wrong) throw new InvalidOperationException(wrong);
            if (start.Base is not { } was) { await PutAsync(new[] { d.ToRule() }); return; }
            var id = J.S(was, "id");
            var next = await CoreAsync(HttpMethod.Put, $"/rulebook/rules/{Uri.EscapeDataString(id)}", d.ToRule());
            Show(next);
            Say(J.List(next, "pending").Any(p => J.S(p, "id") == id) ? "The change comes in after 24 hours. The old rule stands until then." : "Rule changed.");
        });
    }
}

/// <summary>
/// Breakeven, trailing, layering, limits and the daily target. For the account
/// in use they are the engine's own on this PC; any other MT5 account's are the
/// copy the hub keeps for the device that trades it.
/// </summary>
internal sealed partial class ManagementPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private readonly Border _which = new();
    private string _for = "", _chosen = "here";

    public ManagementPage() : base("How open trades are looked after. Nothing here is on until you turn it on.")
    {
        Body.Children.Add(_which);
        Body.Children.Add(_place);
    }

    protected override void Live()
    {
        var on = Account.Now;
        var others = SignedIn ? Account.BrandAccounts : Array.Empty<HubAccount>();
        if (_chosen != "here" && !others.Any(a => a.Id.ToString() == _chosen)) _chosen = "here";
        var key = $"{_chosen}|{(on is null ? $"none{Account.Active?.Id}{Account.Status?.Title}" : on.Account.Id)}|{string.Join(",", others.Select(o => o.Id))}";
        if (key == _for) return;
        _for = key;
        _which.Child = others.Count == 0 ? null : Make.Pick("Account", others.Select(o => (o.Id.ToString(), $"{o.Login}, {o.Server}: its saved copy for your other devices"))
            .Prepend(("here", Account.Active is { } a ? $"{a.Name}, on this PC" : "The account in use on this PC")), _chosen, v => { _chosen = v; Live(); }, 420);
        _place.Children.Clear();
        if (_chosen != "here")
        {
            var account = others.First(o => o.Id.ToString() == _chosen);
            _place.Children.Add(new Loader("its settings", async () =>
            {
                var (version, settings) = await Hub.AccountConfigAsync(account.Id);
                return version == 0 || settings.Count == 0
                    ? Make.Text($"{account.Login} has no saved settings yet. Connect it once in the app that trades it; its settings then appear here.")
                    : new SettingsForm(new SavedSettings(settings), async edits =>
                    {
                        await Hub.SaveAccountConfigAsync(account.Id, edits);
                        return $"Saved for {account.Login}. Your devices pick it up when they are next online.";
                    });
            }));
            return;
        }
        if (NeedsAccount("Breakeven, trailing and layering are set for each account.") is { } none) { _place.Children.Add(none); return; }
        _place.Children.Add(new Loader("your settings", async () =>
        {
            var settings = await CoreAsync(HttpMethod.Get, "/settings", on: on) as JsonObject ?? throw new InvalidOperationException("The answer had no settings.");
            return new SettingsForm(new SavedSettings(settings), async edits =>
            {
                // Over the newest copy: a mode or a strategy changed meanwhile is not put back.
                var newest = await CoreAsync(HttpMethod.Get, "/settings", on: on) as JsonObject ?? throw new InvalidOperationException("The answer had no settings.");
                var next = edits.Over(newest);
                if (edits.Problem(next) is { } wrong) throw new InvalidOperationException(wrong);
                var saved = await CoreAsync(HttpMethod.Put, "/settings", next, on) as JsonObject;
                edits.Saved(saved ?? next);
                return $"Saved for {on!.Account.Name}. {(on.State.Armed ? "They apply from now on." : on.Account.Paper ? "They apply once trading is on again." : "They apply once the account is armed.")}";
            });
        }));
        if (on!.Account is { Paper: false }) _place.Children.Add(Make.Text("These are this PC’s own. A phone or another computer that trades the same account keeps its own copy, listed above when there is one.", "KReason"));
        _place.Children.Add(new SmallAccounts(on));
    }

    /// <summary>Strategies that a small account may only run once its owner accepts the larger share each trade risks.</summary>
    private sealed partial class SmallAccounts : UserControl
    {
        private readonly Trading _on;
        private bool _read;

        public SmallAccounts(Trading on)
        {
            _on = on;
            Loaded += async (_, _) =>
            {
                try { Show(await CoreAsync(HttpMethod.Get, "/execution/low-account-override", on: on)); }
                catch (Exception) { /* Only an account that runs strategies has these. */ }
            };
        }

        private void Show(JsonNode? status)
        {
            var list = J.List(status, "strategies");
            if (list.Count == 0) { Content = null; return; }
            var says = Make.Says();
            var read = new CheckBox { Content = "I accept the larger share of a small account each trade risks", IsChecked = _read };
            read.Click += (_, _) => _read = read.IsChecked == true;
            Content = Make.Card(Make.Heading("Small account strategies"), Make.Text($"Equity {J.S(status, "equity")} {J.S(J.O(status, "account"), "currency")}. These strategies are held back on an account this small unless you allow them.", "KReason"), read, says,
                Make.Stack(0, list.Select(s =>
                {
                    var on = J.B(s, "enabled");
                    return (UIElement?)Make.Row(J.S(s, "name"), $"{(J.B(s, "eligible") ? "Can be allowed" : "Not one that can be allowed")}. Held back below {J.S(s, "threshold_cash")} {J.S(s, "currency")}. {(on ? "✓ Allowed" : "Not allowed")}.",
                        Make.Work(on ? "Stop allowing" : "Allow", async () =>
                        {
                            if (!on && !_read) { Make.Say(says, "Tick to say you accept it first."); return; }
                            Show(await CoreAsync(HttpMethod.Put, "/execution/low-account-override", new JsonObject
                            {
                                ["account"] = J.O(status, "account")?.DeepClone(), ["strategy_id"] = J.S(s, "id"), ["enabled"] = !on, ["expected_enabled"] = on, ["acknowledge"] = _read,
                            }, _on));
                        }, w => Make.Say(says, w), $"{(on ? "Stop allowing" : "Allow")} {J.S(s, "name")}"));
                }).ToArray()));
        }
    }
}

/// <summary>The trade management settings, as the engine and the hub keep them.</summary>
internal sealed partial class SettingsForm : UserControl
{
    private readonly SavedSettings _edits;
    private readonly StackPanel _fields = new() { Spacing = 14 };
    private readonly TextBlock _says = Make.Says();
    private readonly Button _save;

    /// <param name="save">Saves the edits and says what became of it.</param>
    public SettingsForm(SavedSettings edits, Func<SavedSettings, Task<string>> save)
    {
        _edits = edits;
        _save = Make.Work("Save", async () =>
        {
            if (!_edits.Edited) return;
            if (_edits.Problem(_edits.Now) is { } wrong) { Make.Say(_says, $"▲ {wrong}"); return; }
            Make.Say(_says, await save(_edits));
            Fill();
        }, w => Make.Say(_says, "▲ " + w), primary: true, busy: "Saving…");
        Fill();
        Content = Make.Stack(14, _fields, _says, Make.Wrapped(_save));
    }

    private void Fill()
    {
        _fields.Children.Clear();
        var now = _edits.Now;
        foreach (var section in SavedSettings.Sections(now))
        {
            var card = Make.Stack(10, Make.Heading(section.Title), Make.Text(section.Words, "KReason"));
            var row = Make.Wrapped();
            row.Across = 16;
            void Flush() { if (row.Children.Count == 0) return; card.Children.Add(row); row = Make.Wrapped(); row.Across = 16; }
            foreach (var s in section.Settings)
            {
                void Edit(JsonNode? v)
                {
                    _edits.Edit(s.Path, v);
                    Make.Say(_says, "Not saved yet.");
                    if (s.Reshapes) DispatcherQueue.TryEnqueue(Fill);
                }
                if (s.Kind == SettingKind.Amount)
                {
                    var box = new NumberBox { Header = s.Label, Value = SavedSettings.Number(now, s) ?? double.NaN, MinWidth = 230 };
                    box.ValueChanged += (_, e) => Edit(double.IsFinite(e.NewValue) ? JsonValue.Create(e.NewValue) : null);
                    row.Children.Add(box);
                }
                else if (s.Kind == SettingKind.Choice)
                    row.Children.Add(Make.Pick(s.Label, s.Choices, SavedSettings.Choice(now, s), v => Edit(SavedSettings.ChoiceValue(s, v)), 230));
                else
                {
                    Flush();
                    card.Children.Add(Make.Switch(s.Label, "", SavedSettings.On(now, s), on => Edit(s.Kind == SettingKind.Optional ? on ? JsonValue.Create(0) : null : JsonValue.Create(on)), line: false));
                }
            }
            Flush();
            _fields.Children.Add(new Border { Style = Make.Style("KCard"), Child = card });
        }
    }
}

/// <summary>Keeps an account inside a prop firm's limits, and the way out of everything at once (web ModularGuardianPanel).</summary>
internal sealed partial class GuardianPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private readonly StackPanel _limits = new() { Spacing = 10 };
    private string _for = "";
    private bool _asked;
    /// <summary>Something typed is not saved yet, so the figures wait rather than wipe it.</summary>
    private bool _typing, _ownOpen;
    private string? _bestDay, _bestFor;
    private DateTime _bestAt;
    private TextBox? _start;
    private string _saved = "";

    public GuardianPage() : base("Keeps an account inside a prop firm’s limits. Off until you pick your firm.", every: 15) => Body.Children.Add(_place);

    protected override void Live()
    {
        var on = Account.Now;
        var key = on is null ? $"none{Account.Active?.Id}{Account.Status?.Title}{Account.Status?.Detail}" : $"{on.Account.Id}|{on.State.Armed}";
        if (key == _for) return;
        _for = key;
        _asked = false;
        _typing = _ownOpen = false;
        _bestDay = _bestFor = null;
        _start = null;
        Ui.Free(_limits);
        _place.Children.Clear();
        _limits.Children.Clear();
        if (NeedsAccount("The Guardian keeps an account inside a prop firm’s limits.") is { } none) { _place.Children.Add(none); return; }
        _limits.Children.Add(Make.Text("Reading the Guardian…", "KReason"));
        _place.Children.Add(Make.Card(Make.Heading("Prop firm limits"), _limits, on!.Account.Paper ? null : Make.Text("These limits are kept on this PC. Set them on every device you trade this account from.", "KReason")));
        var close = Make.Button("Close everything", () => _ = CloseAsync(), enabled: on.State.Armed && !on.Account.ViewOnly);
        _place.Children.Add(Make.Card(Make.Heading("Close everything"), Make.Text(on.Account.Paper ? "Closes every trade at the market, cancels every waiting order and pauses new trades. For when you need out now." : "Closes every trade at the market, cancels every waiting order and disarms. For when you need out now."),
            Make.Wrapped(close), on.State.Armed ? null : Make.Text(Arming.Off(on.Account.Paper).Why, "KReason")));
        Again();
    }

    protected override async void Again()
    {
        if (Account.Now is not { } on || Typing) return;
        try
        {
            var guard = await CoreAsync(HttpMethod.Get, "/propguard", on: on);
            var presets = J.List(await CoreAsync(HttpMethod.Get, "/propguard/presets", on: on), "presets");
            if (!Account.Still(on) || Typing) return;
            var rules = J.O(guard, "rules");
            var status = J.O(guard, "status");
            Show(on, rules, status, presets);
            _asked = true;
            // A year of history is slow to read, so once for each limit, and again every ten minutes.
            var asks = J.B(status, "custom_limits") && J.B(rules, "enabled") && J.D(rules, "consistency_cap_pct") > 0 ? $"{J.D(rules, "consistency_cap_pct")} {J.S(rules, "day_reset")}" : null;
            if (asks == _bestFor && DateTime.UtcNow - _bestAt < TimeSpan.FromMinutes(10)) return;
            if (asks != _bestFor) _bestDay = null;
            _bestFor = asks;
            _bestAt = DateTime.UtcNow;
            if (asks is null) return;
            string? said;
            try { said = OwnLimits.BestDay(J.O(await CoreAsync(HttpMethod.Get, "/propguard/best-day", on: on), "best_day"), v => Money.Format(v, on.State.Currency)); }
            catch (Exception) { said = "Best day: not known, because the trade history could not be read."; }
            if (!Account.Still(on) || _bestFor != asks) return;
            _bestDay = said;
            if (!Typing) Show(on, rules, status, presets);
        }
        catch (Exception e)
        {
            if (_asked || !Account.Still(on)) return;
            _limits.Children.Clear();
            _limits.Children.Add(Make.Text($"▲ The Guardian could not be read. {Make.Problem(e)}"));
        }
    }

    /// <summary>A starting balance is being typed: redrawing the page would throw it away.</summary>
    private bool Typing => _typing || _start is { } box && (box.FocusState != FocusState.Unfocused || box.Text != _saved);

    private void Show(Trading on, JsonObject? rules, JsonObject? status, List<JsonObject> presets)
    {
        _start = null;
        _limits.Children.Clear();
        var active = J.B(rules, "enabled");
        var name = J.S(rules, "preset_name");
        var level = J.S(status, "level") switch { "clear" => "✓ Within limits", "caution" => "▲ Close to a limit", "blocked" => "■ New trades are blocked", _ => "Off" };
        _limits.Children.Add(Make.Text(active ? $"{level}, using {name} limits." : "Off. Pick your firm to turn it on.", "KRowTitle"));
        if (active)
        {
            string Used(string used, string left) => GuardianWords.Used(status, used, left, v => Money.Format(v, on.State.Currency));
            _limits.Children.Add(Gauge("Daily loss used", J.D(status, "daily_loss_used_pct"), Used("daily_loss_used_pct", "daily_buffer_cash")));
            _limits.Children.Add(Gauge("Total drawdown used", J.D(status, "total_dd_used_pct"), Used("total_dd_used_pct", "total_buffer_cash")));
            if (J.N(status, "floor") is not null) _limits.Children.Add(Make.Text($"The lowest this account may go today: {Money.Format(J.D(status, "floor"), on.State.Currency)}.{(J.B(J.O(rules, "custom"), "trail_day_end") ? " Check it against the figure your firm shows." : "")}"));
            if (_bestDay is { } best) _limits.Children.Add(Make.Text(best));
            foreach (var why in J.Words(status, "blocked_reasons")) _limits.Children.Add(Make.Notice($"▲ {why}"));
        }
        _limits.Children.Add(presets.Count == 0 ? Make.Text("The firm limits are worked out from your balance, which is not known yet.", "KReason")
            : Make.Wrapped(presets.Select(p =>
            {
                var isOn = J.B(p, "enabled");
                var chosen = active ? J.S(p, "preset_name") == name : !isOn;
                return (UIElement?)Make.Chip(isOn ? J.S(p, "preset_name") : "Off", chosen, async () =>
                {
                    if (chosen) return;
                    try
                    {
                        await CoreAsync(HttpMethod.Put, "/propguard", p.DeepClone(), on);
                        _start = null;
                        _typing = false;
                        Say(isOn ? $"{J.S(p, "preset_name")} limits are on. Orders that would break them are refused." : "The Guardian is off.");
                        Again();
                    }
                    catch (Exception e) { Say("Not changed. " + Make.Problem(e)); }
                });
            }).ToArray()));
        _limits.Children.Add(Make.Text(GuardianWords.Moves, "KReason"));
        // An engine from before limits in money would ignore them, so they are not offered on one.
        if (J.B(status, "custom_limits")) _limits.Children.Add(Own(on, rules));
        if (active && rules is not null && J.O(rules, "custom") is null)
        {
            _saved = GuardianWords.Saved(rules);
            _start = Make.Field("Starting balance of the account", _saved, hint: "Not set", width: 230);
            _limits.Children.Add(Make.Wrapped(_start, Make.Button("Save starting balance", () => _ = SaveStartAsync(on, rules))));
            _limits.Children.Add(Make.Text(GuardianWords.StartHelp, "KReason"));
            _limits.Children.Add(Make.Text($"Loses at most {J.S(rules, "max_daily_loss_pct")}% in a day and {J.S(rules, "max_total_drawdown_pct")}% in total, and risks at most {J.S(rules, "max_trade_risk_pct")}% on a trade. Check these against your firm’s current rules.", "KReason"));
        }
    }

    private async Task SaveAsync(Trading on, JsonObject rules, string said)
    {
        await CoreAsync(HttpMethod.Put, "/propguard", rules, on);
        _typing = _ownOpen = false;
        // What was saved is what must show, whatever is left typed in the other box.
        _start = null;
        Say(said);
        Again();
    }

    private UIElement Own(Trading on, JsonObject? rules)
    {
        var own = new OwnLimits(rules);
        UIElement Box(string key) => Make.Field(OwnLimits.Fields.First(f => f.Key == key).Words, own[key], v => { if (own[key] == v) return; own[key] = v; _typing = true; }, hint: key is "start" or "high" ? "" : "No limit", width: 260);
        var trailing = Make.Wrapped(Box("lock"), Box("high"));
        trailing.Visibility = own.Trail ? Visibility.Visible : Visibility.Collapsed;
        var trail = new CheckBox { Content = "The lowest it may go moves up when a day ends on a new high", IsChecked = own.Trail };
        void Trail(bool yes) { own.Trail = yes; _typing = true; trailing.Visibility = yes ? Visibility.Visible : Visibility.Collapsed; }
        trail.Checked += (_, _) => Trail(true);
        trail.Unchecked += (_, _) => Trail(false);
        var fold = new Expander
        {
            IsExpanded = _ownOpen,
            Header = J.B(rules, "enabled") && J.O(rules, "custom") is not null ? "✓ My own limits" : "My own limits", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = Make.Stack(10, Make.Text("Copy these from your firm’s rules. Leave empty what it does not have. The best day only warns you: it never stops a trade.", "KReason"),
                Make.Wrapped(Box("start"), Box("daily"), Box("total")), trail, trailing,
                Make.Wrapped(Box("best"), Make.Pick("The firm’s day starts at", OwnLimits.Resets, own.Reset, v => { if (own.Reset == v) return; own.Reset = v; _typing = true; }, 320)),
                Make.Wrapped(Make.Work("Turn on my limits", async () =>
                {
                    var (sent, why) = own.Build();
                    if (sent is null) throw new InvalidOperationException(why);
                    await SaveAsync(on, sent, "Your limits are on. Orders that would break them are refused.");
                }, w => Say("▲ " + w), primary: true))),
        };
        fold.Expanding += (_, _) => _ownOpen = true;
        fold.Collapsed += (_, _) => _ownOpen = false;
        return fold;
    }

    private async Task SaveStartAsync(Trading on, JsonObject rules)
    {
        if (GuardianWords.Balance(_start?.Text ?? "") is not { } balance) { Say("Not saved. Enter the starting balance as a number above zero."); return; }
        try
        {
            var next = (JsonObject)rules.DeepClone();
            next["initial_balance"] = balance;
            await CoreAsync(HttpMethod.Put, "/propguard", next, on);
            _start = null;
            Say("Starting balance saved. The limits now use it.");
            Again();
        }
        catch (Exception e) { Say("Not saved. " + Make.Problem(e)); }
    }

    private async Task CloseAsync()
    {
        if (Account.Now is not { } on) return;
        var s = on.State;
        if (!await Make.AskAsync(XamlRoot, "Close everything?", $"On {TradeActions.On(on.Account)}: {s.Positions.Count} open {(s.Positions.Count == 1 ? "trade closes" : "trades close")} at the market price now, whatever the profit or loss, {s.Orders.Count} waiting {(s.Orders.Count == 1 ? "order is" : "orders are")} cancelled{(on.Account.Paper ? ", and new trades are paused until you resume them" : ", and the account is disarmed")}. This cannot be undone.",
                "Close everything", "Keep them open", danger: true)) return;
        Say("Closing…");
        Say((await WayOut.RunAsync((method, path, body) => CoreAsync(method, path, body, on), Make.Problem, paper: on.Account.Paper)).Words);
        Again();
    }
}
