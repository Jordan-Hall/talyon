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
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The account's own closed trades: what they add up to, each one to play again, and every deal behind them (web pages/trading.tsx History).</summary>
internal sealed partial class ClosedTradesPage : Page
{
    private static readonly (string Key, string Words, string Over)[] Periods =
        { ("today", "Today", "today"), ("7", "Week", "in the last week"), ("30", "Month", "in the last month"), ("90", "3 months", "in the last 3 months"), ("365", "Year", "in the last year"), ("dates", "Choose dates", "") };
    // Kept while the app runs, so coming back from a replay finds the same list.
    private static string _period = "30";
    private static HistoryFilter _filter = new();
    private static (DateTimeOffset From, DateTimeOffset To) _dates = (DateTimeOffset.Now.AddDays(-30), DateTimeOffset.Now);

    private readonly StackPanel _place = new() { Spacing = 14 };
    private string _for = "", _open = "";
    private Loader? _loader;

    public ClosedTradesPage() => Body.Children.Add(_place);

    protected override void Live()
    {
        var on = Account.Now;
        var key = $"{on?.Account.Id ?? $"none{Account.Active?.Id}{Account.Status?.Title}"}|{_period}|{(_period == "dates" ? _dates : default)}";
        var open = string.Join(',', on?.State.Positions.Select(p => p.Ticket).Order() ?? Enumerable.Empty<long>());
        if (key == _for)
        {
            // A trade opened or closed: the list may have a new one.
            if (open != _open) { _open = open; _ = _loader?.ReloadAsync(); }
            return;
        }
        if (_for.Length > 0 && _for.Split('|')[0] != key.Split('|')[0]) _filter = new();
        (_for, _open) = (key, open);
        _place.Children.Clear();
        _loader = null;
        if (NeedsAccount("Closed trades come from an account.") is { } none) { _place.Children.Add(none); return; }
        _place.Children.Add(Make.Wrapped(Periods.Select(p => (UIElement?)Make.Chip(p.Words, p.Key == _period, () => { _period = p.Key; _for = ""; Live(); })).ToArray()));
        if (_period == "dates") _place.Children.Add(Dates());
        _place.Children.Add(_loader = new Loader("your closed trades", async () =>
        {
            var (since, to, over) = Span();
            // A trade belongs to the period it closed in; its opening may be older, so 30 more days are read for it.
            var a = await Account.AskAsync(on!, HttpMethod.Get, $"/deals?from={since - 30 * 86_400L}&to={to}");
            if (a.Status != 200) throw new InvalidOperationException(EngineWords.Refusal(a));
            var deals = Deal.Read(a.Body);
            return Show(on!, ClosedTrade.From(deals).Where(t => t.CloseTime >= since).ToList(), deals.Where(d => d.Time >= since).OrderByDescending(d => d.Time).ToList(), over);
        }));
    }

    private static (long Since, long To, string Over) Span()
    {
        static long Midnight(DateTimeOffset d) => new DateTimeOffset(d.LocalDateTime.Date).ToUnixTimeSeconds();
        var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var over = Periods.First(p => p.Key == _period).Over;
        // An account's clock can be ahead of this PC's, so the end is a day on.
        if (_period == "today") return (Midnight(DateTimeOffset.Now), now + 86_400, over);
        if (_period != "dates") return (now - int.Parse(_period) * 86_400L, now + 86_400, over);
        var (from, to) = _dates.From <= _dates.To ? _dates : (_dates.To, _dates.From);
        return (Midnight(from), Midnight(to) + 86_399, $"from {Make.Day(Midnight(from))} to {Make.Day(Midnight(to))}");
    }

    private UIElement Dates()
    {
        CalendarDatePicker Pick(string name, DateTimeOffset at, Action<DateTimeOffset> set)
        {
            var d = new CalendarDatePicker { Header = name, Date = at, MaxDate = DateTimeOffset.Now, FirstDayOfWeek = global::Windows.Globalization.DayOfWeek.Monday };
            d.DateChanged += (_, e) => { if (e.NewDate is { } v && v != e.OldDate) set(v); };
            return d;
        }
        var (from, to) = _dates;
        return Make.Wrapped(Pick("From", from, v => from = v), Pick("To", to, v => to = v), Make.Button("Show these dates", () => { _dates = (from, to); _for = _for.Split('|')[0] + "|"; Live(); }, primary: true));
    }

    private UIElement Show(Trading on, List<ClosedTrade> trades, List<Deal> deals, string over)
    {
        var currency = on.State.Currency;
        if (_filter.Market.Length > 0 && trades.All(t => t.Symbol != _filter.Market)) _filter = _filter with { Market = "" };
        var (head, bar, list, sums) = (Make.Stack(2), Make.Wrapped(), Make.Stack(0), Make.Stack(10));

        void Filters()
        {
            bar.Children.Clear();
            if (trades.Count == 0) return;
            void Set(HistoryFilter f) { _filter = f; Fill(); if (bar.Children.Count > 0 && bar.Children[^1] is Button clear) clear.IsEnabled = f.Any; }
            bar.Children.Add(Make.Pick("Market", trades.Select(t => t.Symbol).Distinct().Select(m => (m, MarketNames.Friendly(EngineSnapshot.Plain(m)))).OrderBy(m => m.Item2).Prepend(("", "All")), _filter.Market, v => Set(_filter with { Market = v }), 150));
            bar.Children.Add(Make.Pick("Side", new[] { ("", "Both"), ("buy", "▲ Buys"), ("sell", "▼ Sells") }, _filter.Side, v => Set(_filter with { Side = v }), 110));
            bar.Children.Add(Make.Pick("Result", new[] { ("", "All"), ("won", "Won"), ("lost", "Lost") }, _filter.Result, v => Set(_filter with { Result = v }), 100));
            bar.Children.Add(Make.Pick("Placed by", TradeSource.All.Select(s => (s, s)).Prepend(("", "Anything")), _filter.From, v => Set(_filter with { From = v }), 150));
            bar.Children.Add(Make.Button("Clear", () => { _filter = new(); Filters(); Fill(); }, "Clear the filter", enabled: _filter.Any));
        }

        // The total is of what is listed, so the two never disagree.
        void Fill()
        {
            var shown = _filter.Of(trades);
            var s = HistorySums.Of(shown);
            head.Children.Clear();
            var net = Result(s.Net, currency, "KSectionTitle");
            net.FontSize = 30;
            net.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            head.Children.Add(net);
            head.Children.Add(Make.Text(s.Words(over) + ".", "KReason"));
            List(shown);
            sums.Children.Clear();
            if (s.Count == 0) return;
            sums.Children.Add(Make.Heading("This period"));
            sums.Children.Add(Make.Figures(("Won", $"{Money.Words(s.Gained, currency)} over {s.Won}", Make.ResultColour(this, s.Gained)), ("Lost", $"{Money.Words(-s.Given, currency)} over {s.Lost}", Make.ResultColour(this, -s.Given)),
                ("Average trade", Money.Words(s.Net / s.Count, currency), Make.ResultColour(this, s.Net / s.Count)), ("Won for each 1 lost", s.Factor is { } f ? f.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture) : "—", null)));
            sums.Children.Add(Make.Wrapped(Make.Work("Save as a file (CSV)…", async () =>
            {
                if (await Files.SaveAsync($"trades-{DateTime.Now:yyyy-MM-dd}", "CSV", ".csv") is not { } path) return;
                await File.WriteAllTextAsync(path, HistorySums.Csv(shown), new System.Text.UTF8Encoding(true));
                Say($"Saved {shown.Count} {(shown.Count == 1 ? "trade" : "trades")}.");
            }, w => Say("▲ " + w), "Save the trades shown as a CSV file")));
        }

        void List(List<ClosedTrade> shown)
        {
            list.Children.Clear();
            if (shown.Count == 0)
            {
                list.Children.Add(Make.Text(trades.Count == 0 ? "No trades closed in this period." : "No trades match. Clear the filter to see all of them.", "KReason"));
                return;
            }
            var days = shown.GroupBy(t => Make.Day(t.CloseTime)).ToDictionary(g => g.Key, g => g.Sum(t => t.Net));
            var (count, day) = (0, "");
            var more = Make.Wrapped();
            more.Margin = new Thickness(0, 10, 0, 0);
            void Next()
            {
                list.Children.Remove(more);
                foreach (var t in shown.Skip(count).Take(50))
                {
                    if (Make.Day(t.CloseTime) is var d && d != day)
                    {
                        day = d;
                        var top = Make.Row(Make.Text(DateTimeOffset.FromUnixTimeSeconds(t.CloseTime).ToLocalTime().ToString("dddd d MMMM yyyy", System.Globalization.CultureInfo.InvariantCulture), "KSectionTitle"), Result(days[d], currency, "KReason"));
                        if (count > 0 || list.Children.Count > 0) top.Margin = new Thickness(0, 14, 0, 0);
                        list.Children.Add(top);
                    }
                    list.Children.Add(Trade(t));
                }
                count += 50;
                if (count < shown.Count) list.Children.Add(more);
            }
            more.Children.Add(Make.Button("Show older trades", Next));
            Next();
        }

        UIElement Trade(ClosedTrade t)
        {
            var digits = TradeActions.Digits(on.State, t.Symbol, t.Open);
            var market = MarketNames.Friendly(EngineSnapshot.Plain(t.Symbol));
            var time = DateTimeOffset.FromUnixTimeSeconds(t.CloseTime).ToLocalTime().ToString("HH:mm", System.Globalization.CultureInfo.InvariantCulture);
            return Make.Row(Make.Stack(2, Make.Text($"{market}  {(t.Buy ? "▲ Buy" : "▼ Sell")} {OrderDraft.Plain(t.Volume)}", "KRowTitle"),
                    Make.Text($"{time}, {PriceAxis.FormatPrice(t.Open, digits)} to {PriceAxis.FormatPrice(t.Close, digits)}, open for {Held(t.CloseTime - t.OpenTime)}{(t.Comment.Length > 0 ? $". {t.Comment}" : "")}", "KReason")),
                Make.Line(14, Result(t.Net, currency), Make.Button("▶ Replay", () => Replay(on, t), $"Replay {(t.Buy ? "buy" : "sell")} {market}, {Money.Words(t.Net, currency)}, closed {Make.When(t.CloseTime)}")));
        }

        Filters();
        Fill();
        var booked = new Expander { Header = $"Every deal from the broker ({deals.Count})", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        booked.Expanding += (_, _) => booked.Content ??= Make.Stack(0, deals.Take(400).Select(d => (UIElement?)Make.Row(
            d.Symbol.Length == 0 ? "Money in or out" : $"{(d.Side == "buy" ? "▲ Buy" : "▼ Sell")} {OrderDraft.Plain(d.Volume)} {MarketNames.Friendly(EngineSnapshot.Plain(d.Symbol))}, {d.Entry switch { "in" => "opened", "inout" => "reversed", _ => "closed" }}",
            $"{Make.When(d.Time)}{(d.Symbol.Length > 0 ? $", at {PriceAxis.FormatPrice(d.Price, TradeActions.Digits(on.State, d.Symbol, d.Price))}" : "")}{(d.Comment.Length > 0 ? $". {d.Comment}" : "")}", Result(d.Profit + d.Swap + d.Commission, currency)))
            .Append(deals.Count > 400 ? Make.Text($"The newest 400 of {deals.Count}. Choose a shorter period to see the others.", "KReason") : null).ToArray());
        return Make.Stack(14, head, bar, Make.Card(list), trades.Count == 0 ? null : Make.Card(sums), booked);
    }

    private static void Replay(Trading on, ClosedTrade t)
    {
        if (TradeReview.FromDeals(t.Deals) is { } review) ReviewPage.Open(review, on, t.Comment, "/history/account");
    }

    private static string Held(long s) => s < 3600 ? $"{Math.Max(1, s / 60)} min" : s < 86_400 ? $"{s / 3600} h {s % 3600 / 60} min" : $"{s / 86_400} days {s % 86_400 / 3600} h";
}

/// <summary>The member's journal: figures, trades, how they felt, notes, starting balances and sharing.</summary>
internal sealed partial class JournalPage : Page
{
    private static readonly string[] Tabs = { "Dashboard", "Trades", "Mindset", "Notes", "Balances and sharing" };
    private readonly Wrap _bar = Make.Wrapped();
    private readonly StackPanel _place = new() { Spacing = 14 };
    private string _tab = "Dashboard", _account = "", _setup = "", _tag = "", _source = "";
    private List<string> _accounts = new();

    public JournalPage() : base("Your trades, how they went and what you thought. Only you see it unless you share it.")
    {
        if (NeedsSignIn("Your journal is kept with your account, on every device.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(Make.Wrapped(Make.Button("Log a trade", () => DesktopSession.Go("/journal/new"), primary: true), Make.Button("Account history", () => DesktopSession.Go("/history/account"))));
        Body.Children.Add(_bar);
        Body.Children.Add(_place);
        Show();
        _ = AccountsAsync();
    }

    private async Task AccountsAsync()
    {
        try { _accounts = J.List(await HubAsync(HttpMethod.Get, "/v1/me/journal/accounts"), "accounts").Select(a => J.S(a, "account")).ToList(); }
        catch (Exception) { return; /* Without the list there is simply no account to filter by. */ }
        if (_accounts.Count > 0) Bar();
    }

    private void Bar()
    {
        _bar.Children.Clear();
        foreach (var t in Tabs) _bar.Children.Add(Make.Chip(t, t == _tab, () => { _tab = t; Show(); }));
        if (_accounts.Count == 0) return;
        var pick = Make.Pick("", _accounts.Select(a => (a, a)).Prepend(("", "All accounts")), _account, v => { _account = v; Show(); }, 150);
        AutomationProperties.SetName(pick, "Account");
        _bar.Children.Add(pick);
    }

    private void Show()
    {
        Bar();
        _place.Children.Clear();
        var account = _account.Length > 0 ? $"&account={_account}" : "";
        switch (_tab)
        {
            case "Dashboard":
                _place.Children.Add(Loader.Hub("your journal", $"/v1/me/journal/summary?tz={(int)DateTimeOffset.Now.Offset.TotalMinutes}{account}", n => JournalFigures.Of(this, J.O(n, "summary"))));
                break;
            case "Trades":
                _place.Children.Add(Make.Wrapped(Make.Field("Setup", _setup, v => _setup = v, "Any", 140), Make.Field("Tag", _tag, v => _tag = v, "Any", 140),
                    Make.Pick("From", new[] { ("", "Everywhere"), ("trade", "Your accounts"), ("manual", "Logged by hand") }, _source, v => _source = v, 150), Make.Button("Show these", Show)));
                string Filter(string key, string v) => v.Trim().Length > 0 ? $"&{key}={Uri.EscapeDataString(v.Trim())}" : "";
                _place.Children.Add(new EntryList(account + Filter("setup", _setup) + Filter("tag", _tag) + Filter("source", _source), _ => "", "No trades match."));
                break;
            case "Mindset":
                _place.Children.Add(new EntryList(account, e => J.N(e, "mindset_before") is null && J.N(e, "mindset_after") is null && J.Words(e, "emotions").Count == 0 ? null
                    : $"Before {JournalWords.Mood(J.N(e, "mindset_before"))}, after {JournalWords.Mood(J.N(e, "mindset_after"))}. {string.Join(", ", J.Words(e, "emotions"))}".TrimEnd(), "No check-ins yet. Open a trade and rate how you felt before and after it."));
                break;
            case "Notes":
                _place.Children.Add(new EntryList(account, e => J.S(e, "notes").Trim() is { Length: > 0 } n ? n : null, "No notes yet. Open a trade and write what you saw, what you did and what you would change."));
                break;
            default:
                _place.Children.Add(Balances());
                _place.Children.Add(Sharing());
                break;
        }
    }

    private Border Balances()
    {
        var (number, amount, currency) = (Make.Field("Account number", "", width: 160), Make.Field("Starting balance", ""), Make.Field("Currency", "GBP", width: 90));
        currency.MaxLength = 3;
        Loader? list = null;
        list = Loader.Hub("your starting balances", "/v1/me/journal/accounts", n => J.List(n, "accounts") is { Count: > 0 } all
            ? Make.Stack(0, all.Select(b => (UIElement?)Make.Row(J.S(b, "account"), Money.Format(J.D(b, "starting_balance"), J.S(b, "currency")), Make.Wrapped(
                Make.Button("Change", () => { number.Text = J.S(b, "account"); amount.Text = OrderDraft.Plain(J.D(b, "starting_balance")); currency.Text = J.S(b, "currency"); }, $"Change the starting balance of {J.S(b, "account")}"),
                Make.Work("Remove", async () => { await HubAsync(HttpMethod.Delete, $"/v1/me/journal/accounts/{J.S(b, "account")}"); await list!.ReloadAsync(); }, Say, $"Remove the starting balance of {J.S(b, "account")}")))).ToArray())
            : Make.Text("None set yet.", "KReason"));
        return Make.Card(Make.Heading("Starting balances"), Make.Text("The balance line starts from here. Set one for each account you trade.", "KReason"), list, Make.Wrapped(number, amount, currency),
            Make.Wrapped(Make.Work("Set a starting balance", async () =>
            {
                if (!long.TryParse(number.Text.Trim(), out var login) || login <= 0) throw new InvalidOperationException("Enter the account number.");
                if (OrderDraft.Typed(amount.Text) is not { } start) throw new InvalidOperationException("Enter the balance the account started with.");
                await HubAsync(HttpMethod.Put, $"/v1/me/journal/accounts/{login}", new JsonObject { ["starting_balance"] = start, ["currency"] = currency.Text.Trim().ToUpperInvariant() });
                Say($"Starting balance for {login} saved.");
                await list.ReloadAsync();
            }, Say, primary: true)));
    }

    private Border Sharing()
    {
        Loader? shares = null;
        shares = new Loader("who can read your journal", async () =>
        {
            var n = await HubAsync(HttpMethod.Get, "/v1/me/journal/shares");
            var with = J.List(n, "shared_with");
            var people = new List<JsonObject>();
            // There is no search for members: only the brand's traders and chart sharers are listed by the hub.
            foreach (var (path, key) in new[] { ("/v1/traders", "traders"), ("/v1/providers", "providers") })
                try { people.AddRange(J.List(await HubAsync(HttpMethod.Get, path), key)); } catch (HubError) { /* That section is closed here. */ }
            static string Name(JsonObject p) => J.S(p, "name") is { Length: > 0 } s ? s : $"Member {J.S(p, "id")}";
            var me = Account.Auth.State is HubAuthState.SignedIn s ? s.UserId : 0;
            var offer = people.DistinctBy(p => J.L(p, "id")).Where(p => J.L(p, "id") != me && with.All(w => J.L(w, "id") != J.L(p, "id"))).Select(p => (J.S(p, "id"), Name(p))).ToList();
            var chosen = "";
            return Make.Stack(10,
                with.Count == 0 ? Make.Text("Nobody can read your journal. It is private to you.") : Make.Stack(0, with.Select(p => (UIElement?)Make.Row(Name(p), "Can read your journal", Make.Work("Stop sharing", async () =>
                {
                    await HubAsync(HttpMethod.Delete, $"/v1/me/journal/shares/{J.S(p, "id")}");
                    await shares!.ReloadAsync();
                }, Say, $"Stop sharing with {Name(p)}"))).ToArray()),
                offer.Count == 0 ? Make.Text("You can share with the brand’s traders once they are listed.", "KReason") : Make.Wrapped(Make.Pick("Share with", offer, "", v => chosen = v, 220), Make.Work("Share my journal", async () =>
                {
                    if (chosen.Length == 0) throw new InvalidOperationException("Choose who to share with.");
                    var who = offer.First(o => o.Item1 == chosen).Item2;
                    if (!await Make.AskAsync(XamlRoot, $"Share your journal with {who}?", "They can read every trade, note and screenshot in it. They cannot change it, and you can stop at any time.", "Share it")) return;
                    await HubAsync(HttpMethod.Put, $"/v1/me/journal/shares/{chosen}", new JsonObject());
                    await shares!.ReloadAsync();
                }, Say)),
                Make.Heading("Shared with you"),
                J.List(n, "shared_to_me") is { Count: > 0 } mine ? Make.Stack(0, mine.Select(p => (UIElement?)Make.Row(Name(p), "", Make.Button("Read it", () => Theirs(J.S(p, "id")), $"Read the journal of {Name(p)}"))).ToArray()) : Make.Text("Nobody has shared their journal with you.", "KReason"));
        });
        return Make.Card(Make.Heading("Sharing"), Make.Text("Let a coach or a trader read your journal. They cannot change it.", "KReason"), shares);
    }

    private void Theirs(string id)
    {
        _place.Children.Clear();
        _place.Children.Add(Make.Wrapped(Make.Link("← Back to your journal", Show)));
        _place.Children.Add(Loader.Hub("the shared journal", $"/v1/journals/{Uri.EscapeDataString(id)}?by=closed&limit=100&tz={(int)DateTimeOffset.Now.Offset.TotalMinutes}", n =>
        {
            var summary = J.O(n, "summary");
            var entries = J.List(n, "entries");
            return Make.Stack(14, Make.Heading($"{J.S(J.O(n, "owner"), "name")}: their journal", 1), Make.Text("Shared with you to read. Only they can change it.", "KReason"), JournalFigures.Of(this, summary),
                entries.Count == 0 ? Make.Text("No trades in it yet.") : Make.Stack(10, entries.Select(e => (UIElement?)EntryList.Card(this, e, J.S(e, "notes"),
                    J.List(e, "images").Select(i => (UIElement)new Picture($"/v1/journals/{Uri.EscapeDataString(id)}/images/{J.S(i, "id")}", "Screenshot")).ToArray())).ToArray()));
        }));
    }
}

/// <summary>What a journal adds up to.</summary>
internal static class JournalFigures
{
    public static UIElement Of(FrameworkElement at, JsonObject? s)
    {
        if (s is null) return Make.Text("The journal had no figures in it.");
        if (J.D(s, "trades") == 0 && J.D(s, "open") == 0) return Make.Text("No closed trades yet. This PC and your phone add the ones they see, and you can log a trade here. What closed on the account in use is under Account history.");
        var currency = J.Words(s, "currencies") is { Count: 1 } one ? one[0] : "";
        (string, string, uint?) Cash(string name, string key) => J.N(s, key) is { } v ? (name, Money.Words(v, currency), Make.ResultColour(at, v)) : (name, "—", null);
        var figures = Make.Figures(Cash("Net", "net"), ("Win rate", JournalWords.Rate(J.N(s, "win_rate")), null), ("Won, lost, breakeven", $"{J.D(s, "wins")}, {J.D(s, "losses")}, {J.D(s, "breakeven")}", null),
            ("Won for each 1 lost", J.N(s, "profit_factor") is { } f ? f.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture) : "—", null), Cash("Average win", "average_win"), Cash("Average loss", "average_loss"), ("Average R", JournalWords.R(J.N(s, "average_r")), null),
            Cash("Best", "best"), Cash("Worst", "worst"), ("Balance", J.N(s, "balance") is { } b ? Money.Format(b, currency) : "Set a starting balance", null));
        var points = J.List(s, "equity").Select(e => J.D(e, "balance")).ToList();
        if (J.N(s, "starting_balance") is { } start) points.Insert(0, start);
        UIElement? By(string title, string key, string name)
        {
            var rows = J.List(s, key);
            return rows.Count == 0 ? null : Make.Card(Make.Heading(title), Make.Stack(0, rows.Take(40).Select(r =>
            {
                var net = Make.Text(Money.Words(J.D(r, "net"), currency), "KRowTitle");
                if (Make.ResultColour(at, J.D(r, "net")) is { } c) net.Foreground = Ui.Brush(c);
                return (UIElement?)Make.Row(J.S(r, name) is { Length: > 0 } k ? k : "None", $"{J.D(r, "trades")} {(J.D(r, "trades") == 1 ? "trade" : "trades")}, {JournalWords.Rate(J.N(r, "win_rate"))} won", net);
            }).ToArray()));
        }
        var by = new Columns();
        foreach (var card in new[] { By("By setup", "by_setup", "setup"), By("By tag", "by_tag", "tag"), By("By day", "by_day", "day") }) if (card is not null) by.Children.Add(card);
        return Make.Stack(14, Make.Card(figures, J.D(s, "open") > 0 ? Make.Text($"{J.D(s, "open")} still open: they count once they close.", "KReason") : null,
            J.D(s, "r_trades") > 0 ? Make.Text($"Average R is over {J.D(s, "r_trades")} trades that had a stop.", "KReason") : null),
            points.Count < 2 ? null : Make.Card(Make.Heading("Balance after each closed trade"), new Curve(points),
                Make.Text($"From {Money.Format(points[0], currency)} to {Money.Format(points[^1], currency)}. Lowest {Money.Format(points.Min(), currency)}, highest {Money.Format(points.Max(), currency)}.", "KReason")), by);
    }
}

/// <summary>One line through some values, in the colour of the text.</summary>
internal sealed partial class Curve : UserControl
{
    public Curve(IReadOnlyList<double> values, double height = 150)
    {
        var line = new Microsoft.UI.Xaml.Shapes.Polyline { StrokeThickness = 2, Style = Make.Style("KCurve"), StrokeLineJoin = PenLineJoin.Round };
        Height = height;
        AutomationProperties.SetName(this, $"A line from {values[0]:0.##} to {values[^1]:0.##}, lowest {values.Min():0.##}, highest {values.Max():0.##}");
        var canvas = new Canvas();
        canvas.Children.Add(line);
        Content = canvas;
        SizeChanged += (_, e) =>
        {
            var (low, span) = (values.Min(), Math.Max(values.Max() - values.Min(), 1e-9));
            var points = new PointCollection();
            for (var i = 0; i < values.Count; i++) points.Add(new global::Windows.Foundation.Point(2 + (e.NewSize.Width - 4) * i / Math.Max(1, values.Count - 1), 4 + (height - 8) * (1 - (values[i] - low) / span)));
            line.Points = points;
        };
    }
}

/// <summary>A picture kept by the hub, fetched with the member's sign-in.</summary>
internal sealed partial class Picture : UserControl
{
    public Picture(string path, string name, double width = 260)
    {
        Content = Make.Text("Loading the picture…", "KReason");
        Loaded += async (_, _) =>
        {
            if (Content is Image) return;
            try
            {
                var bytes = await DesktopSession.Account.Hub.PictureAsync(path);
                var source = new BitmapImage();
                using var stream = new MemoryStream(bytes);
                await source.SetSourceAsync(stream.AsRandomAccessStream());
                var image = new Image { Source = source, Width = width, Stretch = Stretch.Uniform };
                AutomationProperties.SetName(image, name);
                Content = image;
            }
            catch (Exception e) { Content = Make.Text($"▲ The picture did not load. {Make.Problem(e)}", "KReason"); }
        };
    }
}

/// <summary>Journal entries, newest first, a page at a time. <c>show</c> gives the words under one, or null to leave it out.</summary>
internal sealed partial class EntryList : UserControl
{
    private readonly string _filter, _empty;
    private readonly Func<JsonObject, string?> _show;
    private readonly StackPanel _rows = new() { Spacing = 10 };
    private readonly StackPanel _foot = new() { Spacing = 8 };
    private JsonObject? _next;
    private bool _started;

    public EntryList(string filter, Func<JsonObject, string?> show, string empty)
    {
        (_filter, _show, _empty) = (filter, show, empty);
        Content = Make.Stack(12, _rows, _foot);
        Loaded += (_, _) => { if (!_started) { _started = true; _ = MoreAsync(); } };
    }

    private async Task MoreAsync()
    {
        _foot.Children.Clear();
        _foot.Children.Add(Make.Text("Loading your journal…", "KReason"));
        try
        {
            var page = await DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, $"/v1/me/journal?by=closed&limit=50{_filter}{(_next is { } n ? $"&before_ms={J.L(n, "before_ms")}&before_id={J.L(n, "before_id")}" : "")}");
            foreach (var e in J.List(page, "entries")) if (_show(e) is { } words) _rows.Children.Add(Card(this, e, words, open: true));
            _next = J.O(page, "next");
            _foot.Children.Clear();
            if (_next is not null) _foot.Children.Add(Make.Wrapped(Make.Button("Show older entries", () => _ = MoreAsync())));
            else if (_rows.Children.Count == 0) _foot.Children.Add(Make.Text(_empty));
        }
        catch (Exception e)
        {
            _foot.Children.Clear();
            _foot.Children.Add(Make.Text($"▲ Could not load your journal. {Make.Problem(e)}"));
            _foot.Children.Add(Make.Wrapped(Make.Button("Try again", () => _ = MoreAsync(), "Try again to load your journal")));
        }
    }

    public static Border Card(FrameworkElement at, JsonObject e, string words, UIElement[]? more = null, bool open = false)
    {
        var profit = J.N(e, "profit");
        var name = $"{JournalWords.Side(J.S(e, "side"))} {MarketNames.Friendly(EngineSnapshot.Plain(J.S(e, "symbol")))}";
        var result = Make.Text(profit is { } p ? Money.Words(p, "") : "—", "KRowTitle");
        if (profit is { } v && Make.ResultColour(at, v) is { } c) result.Foreground = Ui.Brush(c);
        var closed = J.L(e, "closed_ms");
        var line = string.Join(", ", new[] { JournalWords.Result(J.S(e, "result")), J.S(e, "setup"), string.Join(", ", J.Words(e, "tags")), closed > 0 ? $"closed {Make.When(closed / 1000)}" : $"opened {Make.When(J.L(e, "opened_ms") / 1000)}", JournalWords.Source(J.S(e, "source")).ToLowerInvariant() }.Where(x => x.Length > 0));
        return Make.Card(new UIElement?[] { Make.Row(Make.Stack(2, Make.Text(name, "KRowTitle"), Make.Text(line, "KReason")), Make.Line(12, result, open ? Make.Button("Open", () => DesktopSession.Go($"/journal/{J.S(e, "id")}"), $"Open {name}") : null), line: false),
            words.Trim().Length > 0 ? Make.Text(words) : null }.Concat(more ?? Array.Empty<UIElement>()).ToArray());
    }
}

/// <summary>One trade in the journal, to write up; or a new one logged by hand.</summary>
internal sealed partial class JournalEntryPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };

    public JournalEntryPage(long id)
    {
        Body.Children.Add(Make.Wrapped(Make.Link("← Back to your journal", () => DesktopSession.Go("/history"))));
        if (NeedsSignIn("Your journal is kept with your account.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_place);
        if (id == 0) New();
        else _place.Children.Add(new Loader("this entry", async () => { var n = await HubAsync(HttpMethod.Get, $"/v1/me/journal/{id}"); return Editor(J.O(n, "entry") ?? n as JsonObject ?? throw new InvalidOperationException("The entry could not be read.")); }));
    }

    private static TextBox Notes(string text)
    {
        var box = Make.Field("Notes", text, width: 420);
        box.AcceptsReturn = true;
        box.TextWrapping = TextWrapping.Wrap;
        box.MinHeight = 120;
        box.MaxLength = 8000;
        return box;
    }

    /// <summary>Puts the typed figures in a request. Null is written for an emptied box when changing an entry.</summary>
    private static void Figures(JsonObject to, bool blanks, params (string Key, TextBox Box)[] boxes)
    {
        foreach (var (key, box) in boxes)
        {
            var v = JournalWords.Figure(box.Text);
            if (v is { } n && double.IsNaN(n)) throw new InvalidOperationException($"{box.Header} must be a number, or empty.");
            if (v is not null || blanks) to[key] = v;
        }
    }

    private void New()
    {
        var side = "";
        var sides = Make.Wrapped();
        void Sides()
        {
            sides.Children.Clear();
            sides.Children.Add(Make.Chip("▲ Buy", side == "buy", () => { side = "buy"; Sides(); }));
            sides.Children.Add(Make.Chip("▼ Sell", side == "sell", () => { side = "sell"; Sides(); }));
        }
        Sides();
        var market = Make.Field("Market", "", hint: "Such as EURUSD");
        var (day, time) = (new CalendarDatePicker { Header = "Opened on", Date = DateTimeOffset.Now }, new TimePicker { Header = "at", ClockIdentifier = "24HourClock", Time = DateTime.Now.TimeOfDay });
        var (endDay, endTime) = (new CalendarDatePicker { Header = "Closed on", PlaceholderText = "Still open" }, new TimePicker { Header = "at", ClockIdentifier = "24HourClock", Time = DateTime.Now.TimeOfDay });
        var (account, lots, open, close, stop, target, profit) = (Make.Field("Account number (optional)", ""), Make.Field("Lots", "", width: 110), Make.Field("Open price", "", width: 130), Make.Field("Close price", "", width: 130), Make.Field("Stop", "", width: 130), Make.Field("Target", "", width: 130), Make.Field("Profit or loss", "", hint: "− for a loss", width: 130));
        var (setup, tags, notes, result) = (Make.Field("Setup", "", hint: "Such as Breakout"), Make.Field("Tags, separated by commas", "", hint: "London, A+", width: 260), Notes(""), "");
        setup.MaxLength = 60;
        static long? At(CalendarDatePicker d, TimePicker t) => d.Date is { } x ? new DateTimeOffset(x.LocalDateTime.Date + t.Time).ToUnixTimeMilliseconds() : null;
        var note = Make.Says();
        _place.Children.Add(Make.Card(Make.Heading("Log a trade"), Make.Text("For a trade that is not in your journal yet. This PC and your phone add the ones they see on your accounts.", "KReason"), Make.Wrapped(market), sides, Make.Wrapped(day, time), Make.Wrapped(endDay, endTime),
            Make.Wrapped(lots, open, close, stop, target, profit), Make.Text("Profit or loss is net, in the account’s currency.", "KReason"), Make.Wrapped(setup, tags, Make.Pick("Result", JournalWords.Results, "", v => result = v, 200)), account, notes, note,
            Make.Wrapped(Make.Work("Log this trade", async () =>
            {
                if (market.Text.Trim().Length == 0) throw new InvalidOperationException("Enter the market, such as EURUSD.");
                if (side.Length == 0) throw new InvalidOperationException("Choose ▲ Buy or ▼ Sell.");
                if (At(day, time) is not { } opened) throw new InvalidOperationException("Enter when the trade opened.");
                var closed = At(endDay, endTime);
                if (closed < opened) throw new InvalidOperationException("It cannot close before it opened.");
                var body = new JsonObject { ["origin"] = "manual", ["symbol"] = market.Text.Trim().ToUpperInvariant(), ["side"] = side, ["opened_ms"] = opened };
                if (closed is not null) body["closed_ms"] = closed;
                Figures(body, false, ("lots", lots), ("open_price", open), ("close_price", close), ("stop_loss", stop), ("take_profit", target), ("profit", profit));
                if (account.Text.Trim().Length > 0) body["account"] = long.TryParse(account.Text.Trim(), out var n) && n > 0 ? n : throw new InvalidOperationException("The account number is digits only.");
                if (setup.Text.Trim().Length > 0) body["setup"] = setup.Text.Trim();
                if (result.Length > 0) body["result"] = result;
                if (notes.Text.Trim().Length > 0) body["notes"] = notes.Text;
                if (JournalWords.Split(tags.Text) is { Count: > 0 } t) body["tags"] = new JsonArray(t.Select(x => (JsonNode?)x).ToArray());
                var made = await HubAsync(HttpMethod.Post, "/v1/me/journal", body);
                DesktopSession.Go($"/journal/{J.S(J.O(made, "entry") ?? made, "id")}");
            }, w => Make.Say(note, "▲ " + w), primary: true, busy: "Logging…"))));
    }

    private UIElement Editor(JsonObject e)
    {
        var id = J.S(e, "id");
        var manual = J.S(e, "source") == "manual";
        string N(string key) => J.N(e, key) is { } v ? OrderDraft.Plain(v) : "";
        var profit = J.N(e, "profit");
        var name = $"{JournalWords.Side(J.S(e, "side"))} {MarketNames.Friendly(EngineSnapshot.Plain(J.S(e, "symbol")))}";
        var notes = Notes(J.S(e, "notes"));
        var setup = Make.Field("Setup", J.S(e, "setup"), hint: "Such as Breakout or Retest");
        setup.MaxLength = 60;
        var result = J.B(e, "result_set") ? J.S(e, "result") : "";
        var tags = Make.Field("Tags, separated by commas", string.Join(", ", J.Words(e, "tags")), width: 260);
        var felt = Make.Field("How you felt, separated by commas", string.Join(", ", J.Words(e, "emotions")), hint: "calm, rushed", width: 300);
        var (before, after) = (J.N(e, "mindset_before"), J.N(e, "mindset_after"));
        StackPanel Mood(string label, Func<double?> get, Action<double?> set)
        {
            var row = Make.Wrapped();
            void Draw() { row.Children.Clear(); for (var i = 1; i <= 5; i++) { var v = i; row.Children.Add(Make.Chip(i.ToString(), get() == v, () => { set(get() == v ? null : v); Draw(); }, $"{label}: {v} of 5")); } }
            Draw();
            return Make.Stack(4, Make.Text(label, "KReason"), row);
        }
        var boxes = new[] { ("lots", "Lots"), ("open_price", "Open price"), ("close_price", "Close price"), ("stop_loss", "Stop"), ("take_profit", "Target"), ("profit", "Profit or loss") }.Select(b => (b.Item1, Make.Field(b.Item2, N(b.Item1), width: 130))).ToArray();
        var note = Make.Says();
        void Say(string w) => Make.Say(note, w);
        var pictures = Make.Stack(10);
        var images = J.List(e, "images");
        void Pictures()
        {
            pictures.Children.Clear();
            if (images.Count == 0) pictures.Children.Add(Make.Text("None yet. Add the chart as you saw it: PNG, JPEG or WebP, up to 2 MB, six at most.", "KReason"));
            var wrap = Make.Wrapped(images.Select(i => (UIElement?)Make.Stack(4, new Picture(J.S(i, "url"), $"Screenshot added {Ms(J.L(i, "created_ms"))}"), Make.Work("Remove this screenshot", async () =>
            {
                if (!await Make.AskAsync(XamlRoot, "Remove this screenshot?", "It cannot be brought back.", "Remove it", "Keep it", danger: true)) return;
                await HubAsync(HttpMethod.Delete, $"/v1/me/journal/images/{J.S(i, "id")}");
                images.Remove(i);
                Pictures();
            }, w => Say("▲ " + w)))).ToArray());
            pictures.Children.Add(wrap);
            if (images.Count < 6) pictures.Children.Add(Make.Wrapped(Make.Work("Add a screenshot…", async () =>
            {
                if (await Files.PickAsync(".png", ".jpg", ".jpeg", ".webp") is not { } path) return;
                if (JournalWords.PictureProblem(path, new FileInfo(path).Length, images.Count) is { } wrong) throw new InvalidOperationException(wrong);
                var made = await Hub.SendPictureAsync($"/v1/me/journal/{id}/images", await File.ReadAllBytesAsync(path), JournalWords.PictureType(path)!);
                if (J.O(made, "image") is { } image) images.Add((JsonObject)image.DeepClone());
                Pictures();
            }, w => Say("▲ " + w), busy: "Adding…")));
        }
        Pictures();
        var review = TradeReview.FromJournal(e, DateTimeOffset.UtcNow.ToUnixTimeSeconds());
        var account = Account.Now is { } on && on.Account.MtLogin.ToString() == J.S(e, "account") ? on : null;
        return Make.Stack(14,
            Make.Card(Make.Heading(name, 1), Make.Text($"{JournalWords.Source(J.S(e, "source"))}. Opened {Ms(J.L(e, "opened_ms"))}{(J.L(e, "closed_ms") > 0 ? $", closed {Ms(J.L(e, "closed_ms"))}" : ", still open")}.{(J.S(e, "open_comment") is { Length: > 0 } c ? $" Signal: {c}." : "")}", "KReason"),
                Make.Figures(("Profit", profit is { } p ? Money.Words(p, "") : "—", profit is { } q ? Make.ResultColour(this, q) : null), ("Result", JournalWords.Result(J.S(e, "result")), null), ("R", JournalWords.R(J.N(e, "r")), null), ("Lots", N("lots") is { Length: > 0 } l ? l : "—", null),
                    ("From and to", $"{(N("open_price") is { Length: > 0 } a ? a : "—")} to {(N("close_price") is { Length: > 0 } b ? b : "—")}", null), ("Stop", N("stop_loss") is { Length: > 0 } sl ? sl : "None recorded", null)),
                review is null ? null : Make.Wrapped(Make.Button("▶ Replay on the chart", () => ReviewPage.Open(review, account, J.S(e, "open_comment"), $"/journal/{id}")))),
            Make.Card(Make.Heading("Your notes"), manual ? null : Make.Text("The figures come from your account and change only when it syncs. Everything below is yours to write.", "KReason"), notes,
                Make.Wrapped(setup, Make.Pick("Result", JournalWords.Results, result, v => result = v, 200), tags), Mood("Mindset before, 1 low to 5 high", () => before, v => before = v), Mood("Mindset after", () => after, v => after = v), felt,
                manual ? Make.Stack(6, Make.Heading("The trade’s figures"), Make.Wrapped(boxes.Select(b => (UIElement?)b.Item2).ToArray())) : null, note,
                Make.Wrapped(Make.Work("Save", async () =>
                {
                    static JsonArray Words(string text) => new(JournalWords.Split(text).Select(x => (JsonNode?)x).ToArray());
                    // An emptied mindset is sent as null, which clears it. A synced trade's own figures are never sent.
                    var body = new JsonObject { ["setup"] = setup.Text.Trim(), ["result"] = result, ["mindset_before"] = before, ["mindset_after"] = after, ["emotions"] = Words(felt.Text), ["notes"] = notes.Text, ["tags"] = Words(tags.Text) };
                    if (manual) Figures(body, true, boxes);
                    await HubAsync(HttpMethod.Patch, $"/v1/me/journal/{id}", body);
                    Say("Saved.");
                }, w => Say("▲ " + w), primary: true, busy: "Saving…"),
                manual ? Make.Work("Delete…", async () =>
                {
                    if (!await Make.AskAsync(XamlRoot, "Delete this entry?", "Its notes and screenshots go with it. This can't be undone.", "Delete it", "Keep it", danger: true)) return;
                    await HubAsync(HttpMethod.Delete, $"/v1/me/journal/{id}");
                    DesktopSession.Go("/history");
                }, w => Say("▲ " + w)) : null)),
            Make.Card(Make.Heading("Screenshots"), pictures));
    }
}

/// <summary>Windows' own boxes for choosing a file to open or to save.</summary>
internal static class Files
{
    public static async Task<string?> PickAsync(params string[] types)
    {
        var picker = new global::Windows.Storage.Pickers.FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, DesktopSession.WindowHandle);
        foreach (var t in types) picker.FileTypeFilter.Add(t);
        return (await picker.PickSingleFileAsync())?.Path;
    }

    public static async Task<string?> SaveAsync(string name, string kind, string type)
    {
        var picker = new global::Windows.Storage.Pickers.FileSavePicker { SuggestedFileName = name };
        WinRT.Interop.InitializeWithWindow.Initialize(picker, DesktopSession.WindowHandle);
        picker.FileTypeChoices.Add(kind, new List<string> { type });
        return (await picker.PickSaveFileAsync())?.Path;
    }
}
