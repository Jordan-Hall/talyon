using System;
using System.Collections.Generic;
using System.Globalization;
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

/// <summary>Economic releases by day, week or month (web TradingCalendar).</summary>
internal sealed partial class CalendarPage : Page
{
    private readonly Wrap _bar = Make.Wrapped();
    private readonly StackPanel _days = new() { Spacing = 14 };
    private readonly TextBlock _title = Make.Heading("");
    private readonly Loader? _loader;
    private NewsCalendar? _calendar;
    private string _span = "Week", _currency = "", _weight = "";
    private long _at = DateTimeOffset.UtcNow.ToUnixTimeSeconds();

    public CalendarPage() : base("Economic releases that can move your markets. Times are your own; days are UTC days.", 300)
    {
        if (NeedsSignIn("The calendar shows here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_bar);
        Body.Children.Add(_title);
        Body.Children.Add(_loader = new Loader("the calendar", async () =>
        {
            _calendar = NewsCalendar.Read(await HubAsync(HttpMethod.Get, "/v1/market/calendar"));
            Draw();
            return _days;
        }));
        Draw();
    }

    protected override void Again() => _ = _loader?.ReloadAsync();

    private static string Utc(long day, string format) => DateTimeOffset.FromUnixTimeSeconds(day).UtcDateTime.ToString(format, CultureInfo.InvariantCulture);

    private void Draw()
    {
        var all = _calendar?.Releases ?? Array.Empty<Release>();
        _bar.Children.Clear();
        foreach (var span in new[] { "Day", "Week", "Month" }) _bar.Children.Add(Make.Chip(span, span == _span, () => { _span = span; Draw(); }));
        _bar.Children.Add(Make.Button("‹", () => { _at = NewsCalendar.Step(_span, _at, -1); Draw(); }, $"The {_span.ToLowerInvariant()} before"));
        _bar.Children.Add(Make.Button("Today", () => { _at = DateTimeOffset.UtcNow.ToUnixTimeSeconds(); Draw(); }));
        _bar.Children.Add(Make.Button("›", () => { _at = NewsCalendar.Step(_span, _at, 1); Draw(); }, $"The next {_span.ToLowerInvariant()}"));
        var currencies = all.Select(r => r.Currency).Where(c => c.Length > 0).Distinct().Order().Select(c => (c, c)).Prepend(("", "All currencies"));
        var c1 = Make.Pick("", currencies, _currency, v => { _currency = v; Draw(); }, 150);
        AutomationProperties.SetName(c1, "Currency");
        var c2 = Make.Pick("", new[] { ("", "Every weight"), ("medium", "▲ Medium and ◆ high"), ("high", "◆ High only") }, _weight, v => { _weight = v; Draw(); }, 180);
        AutomationProperties.SetName(c2, "Weight");
        _bar.Children.Add(c1);
        _bar.Children.Add(c2);

        var days = NewsCalendar.Days(_span, _at);
        _title.Text = _span == "Month" ? Utc(days[0], "MMMM yyyy") : days.Count == 1 ? Utc(days[0], "dddd d MMMM yyyy") : $"{Utc(days[0], "d MMM")} to {Utc(days[^1], "d MMM yyyy")}";
        _days.Children.Clear();
        if (_calendar is null) return;
        if (!_calendar.Ok)
        {
            _days.Children.Add(Make.Notice($"▲ The calendar did not load, so check for news before you trade. {_calendar.Note}".Trim()));
            return;
        }
        var shown = all.Where(r => (_currency.Length == 0 || r.Currency == _currency) && (_weight.Length == 0 || r.Importance == "high" || (_weight == "medium" && r.Importance == "medium")))
            .GroupBy(r => NewsCalendar.DayOf(r.Time)).ToDictionary(g => g.Key, g => g.ToList());
        if (_span == "Month") _days.Children.Add(Month(days, shown));
        var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        foreach (var day in days)
        {
            if (!shown.TryGetValue(day, out var list)) { if (_span != "Month") _days.Children.Add(Make.Card(Make.Heading(Utc(day, "dddd d MMMM")), Make.Text("Nothing listed.", "KReason"))); continue; }
            _days.Children.Add(Make.Card(Make.Heading(Utc(day, "dddd d MMMM") + (day == NewsCalendar.DayOf(now) ? ", today" : "")), Make.Stack(0, list.Select(r =>
            {
                var figures = string.Join(", ", new[] { r.Actual.Length > 0 ? $"actual {r.Actual}" : "", r.Forecast.Length > 0 ? $"forecast {r.Forecast}" : "", r.Previous.Length > 0 ? $"previous {r.Previous}" : "" }.Where(x => x.Length > 0));
                return (UIElement?)Make.Row($"{DateTimeOffset.FromUnixTimeSeconds(r.Time).ToLocalTime():HH:mm}  {r.Currency} {r.Name}", $"{(figures.Length > 0 ? char.ToUpperInvariant(figures[0]) + figures[1..] + ". " : "")}{(r.Time <= now ? "Already out." : "")}".Trim(), Make.Text(r.Mark, "KReason"));
            }).ToArray())));
        }
        if (all.Count > 0 && !days.Any(shown.ContainsKey) && _span == "Month") _days.Children.Add(Make.Text("Nothing listed. The calendar covers the weeks around now.", "KReason"));
        if (!_calendar.HasActuals) _days.Children.Add(Make.Text("This feed gives forecast and previous only. Look at your news source for the actual figure.", "KReason"));
    }

    private Grid Month(List<long> days, Dictionary<long, List<Release>> shown)
    {
        var grid = new Grid { ColumnSpacing = 4, RowSpacing = 4 };
        for (var i = 0; i < 7; i++)
        {
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var name = Make.Text(new[] { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }[i], "KReason");
            Grid.SetColumn(name, i);
            grid.Children.Add(name);
        }
        var lead = NewsCalendar.Lead(_at);
        for (var r = 0; r <= (lead + days.Count + 6) / 7; r++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        foreach (var (day, i) in days.Select((d, i) => (d, i)))
        {
            var list = shown.GetValueOrDefault(day);
            var high = list?.Count(r => r.Importance == "high") ?? 0;
            var b = new Button
            {
                Content = Make.Stack(0, Make.Text((i + 1).ToString(), "KRowTitle"), Make.Text(list is null ? " " : high > 0 ? $"◆ {high} high" : $"{list.Count} listed", "KReason")),
                HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left, Padding = new Thickness(8, 4, 8, 6),
            };
            AutomationProperties.SetName(b, $"{Utc(day, "d MMMM")}: {(list is null ? "nothing listed" : $"{list.Count} listed, {high} high")}. Show the day");
            b.Click += (_, _) => { _span = "Day"; _at = day; Draw(); };
            Grid.SetColumn(b, (lead + i) % 7);
            Grid.SetRow(b, (lead + i) / 7 + 1);
            grid.Children.Add(b);
        }
        return grid;
    }
}

/// <summary>The member's markets with live prices, as a list or by how far each has moved (web pages/markets.tsx).</summary>
internal sealed partial class MarketsPage : Page
{
    private sealed record Line(string Symbol, TextBlock Bid, TextBlock Ask, TextBlock Spread, TextBlock Open, TextBlock Move);

    private readonly StackPanel _rows = new();
    private readonly Wrap _bar = Make.Wrapped();
    private readonly StackPanel _add = new() { Spacing = 8 };
    private readonly TextBlock _source = Make.Text("", "KReason");
    private readonly List<Line> _lines = new();
    private readonly Dictionary<string, double> _first = new();
    private readonly DispatcherTimer _tick = new() { Interval = TimeSpan.FromMilliseconds(700) };
    private string _kind = "All", _sort = "yours", _view = "list", _filter = "", _shape = "";
    private bool _adding;
    private List<string> _all = new();

    public MarketsPage() : base(every: 45)
    {
        Body.Children.Add(_source);
        var filter = Make.Field("", "", v => { _filter = v; Rebuild(); }, "Filter your markets", 240);
        AutomationProperties.SetName(filter, "Filter your markets");
        Button? add = null;
        add = Make.Button("+ Add a market", () => { _adding = !_adding; add!.Content = _adding ? "Done adding" : "+ Add a market"; Adding(); }, primary: true);
        Body.Children.Add(Make.Wrapped(filter, add));
        Body.Children.Add(_bar);
        Body.Children.Add(_add);
        Body.Children.Add(Make.Card(_rows));
        _tick.Tick += (_, _) => Prices();
    }

    protected override void Shown() { _tick.Start(); Rebuild(); Again(); _ = NamesAsync(); }
    protected override void Gone() => _tick.Stop();

    /// <summary>A broker sends prices only for the markets asked for, and the engine forgets them after a minute and a half.</summary>
    protected override void Again()
    {
        if (Account.Now is not { } on) return;
        var symbols = new JsonArray(List().Select(s => (JsonNode?)(on.State.BrokerSymbol(s) ?? s)).ToArray());
        _ = WatchAsync(on, symbols);
        static async Task WatchAsync(Trading on, JsonArray symbols)
        {
            try { await Account.AskAsync(on, HttpMethod.Post, "/watch", new JsonObject { ["symbols"] = symbols }); }
            catch (Exception) { /* The public price is shown instead; asked again in 45 seconds. */ }
        }
    }

    private async Task NamesAsync()
    {
        try { _all = await DesktopSession.Feed.GetSymbolsAsync(); if (_adding) Adding(); }
        catch (Exception) { /* The broker's own list, when there is one, is still offered. */ }
    }

    private List<string> List()
    {
        var s = Account.Now?.State;
        return s is null ? DesktopSession.State.Markets.ToList() : Markets.With(DesktopSession.State.Markets, s.Positions.Select(p => p.Symbol).Concat(s.Orders.Select(o => o.Symbol)).Select(EngineSnapshot.Plain).Distinct());
    }

    protected override void Live()
    {
        var s = Account.Now?.State;
        var shape = $"{Account.Active?.Id}|{s is null}|{ActualTheme}|{string.Join(",", List())}|{(s is null ? "" : string.Join(",", s.Positions.Select(p => p.Ticket)))}{s?.Orders.Count}";
        if (shape != _shape) { _shape = shape; Rebuild(); }
        else Prices();
    }

    private static Quote? QuoteFor(string symbol) => Account.LatestQuote(symbol) ?? DesktopSession.Feed.LatestQuote(symbol) ?? DesktopSession.Feed.LatestQuote(EngineSnapshot.Plain(symbol));
    private static int DigitsFor(string symbol, double price) => Account.DigitsFor(symbol) ?? PriceAxis.DigitsBySize(price);

    private void Rebuild()
    {
        _source.Text = Account.Active is { Paper: false } a && Account.ShowsBroker ? $"Prices from {a.MtServer}. Markets you trade are added for you." : "Live public prices. Your broker’s own may differ a little. Markets you trade are added for you.";
        _bar.Children.Clear();
        foreach (var k in Markets.Kinds) _bar.Children.Add(Make.Chip(k, k == _kind, () => { _kind = k; Rebuild(); }, k == "Open" ? "Markets with an open trade or order" : null));
        _bar.Children.Add(Make.Chip("List", _view == "list", () => { _view = "list"; Rebuild(); }, "Show as a list"));
        _bar.Children.Add(Make.Chip("Heatmap", _view == "map", () => { _view = "map"; Rebuild(); }, "Show as a heatmap"));
        var sort = Make.Pick("", new[] { ("yours", "Your order"), ("open", "Open trades first"), ("spread", "Tightest spread"), ("az", "A to Z") }, _sort, v => { _sort = v; Rebuild(); }, 160);
        AutomationProperties.SetName(sort, "Sort markets");
        _bar.Children.Add(sort);

        var state = Account.Now?.State;
        int Trades(string s) => state is null ? 0 : state.Positions.Count(p => EngineSnapshot.SameMarket(p.Symbol, s)) + state.Orders.Count(o => EngineSnapshot.SameMarket(o.Symbol, s));
        double Tight(string s) => QuoteFor(s) is { Bid: > 0 } q && q.Ask >= q.Bid ? (q.Ask - q.Bid) / q.Bid : double.MaxValue;
        var found = _filter.Trim().Length > 0 ? Markets.Find(List(), _filter).ToHashSet() : null;
        IEnumerable<string> list = List().Where(s => (_kind == "All" || (_kind == "Open" ? Trades(s) > 0 : Markets.Kind(s) == _kind)) && found?.Contains(s) != false);
        list = _sort switch { "open" => list.OrderByDescending(Trades), "spread" => list.OrderBy(Tight), "az" => list.OrderBy(s => s, StringComparer.Ordinal), _ => list };
        _rows.Children.Clear();
        _lines.Clear();
        var shown = list.ToList();
        if (shown.Count == 0) _rows.Children.Add(Make.Text(_kind == "Open" ? "Nothing open." : "None of your markets match.", "KReason"));
        if (_view == "map") { _rows.Children.Add(Make.Text("How far each market has moved since you opened this page.", "KReason")); _rows.Children.Add(Map(shown)); }
        else foreach (var s in shown) _rows.Children.Add(Row(s));
        Prices();
    }

    private Wrap Map(List<string> symbols)
    {
        var wrap = Make.Wrapped();
        foreach (var s in symbols)
        {
            var (price, move) = (Make.Text("—"), Make.Text("", "KRowTitle"));
            var tile = new Button { Content = Make.Stack(2, Make.Text(MarketNames.Friendly(s), "KRowTitle"), price, move), Width = 168, HorizontalContentAlignment = HorizontalAlignment.Left, Padding = new Thickness(12, 8, 12, 10) };
            AutomationProperties.SetName(tile, $"{MarketNames.Friendly(s)}. Open its chart");
            tile.Click += (_, _) => DesktopSession.ShowMarket(s);
            wrap.Children.Add(tile);
            _lines.Add(new Line(s, price, new TextBlock(), new TextBlock(), new TextBlock(), move) );
        }
        return wrap;
    }

    private Border Row(string symbol)
    {
        TextBlock Figure(double width) { var t = Make.Text("—", "KRowTitle"); t.Width = width; t.TextAlignment = TextAlignment.Right; return t; }
        var line = new Line(symbol, Figure(104), Figure(104), Make.Text("", "KReason"), Make.Text("", "KReason"), new TextBlock());
        line.Spread.Width = 72;
        line.Spread.TextAlignment = TextAlignment.Right;
        _lines.Add(line);
        var name = MarketNames.Friendly(symbol);
        var open = new Button
        {
            Content = Make.Stack(0, Make.Text(name, "KRowTitle"), name == symbol ? null : Make.Text(symbol, "KReason"), line.Open),
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), BorderThickness = new Thickness(0), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left,
        };
        AutomationProperties.SetName(open, $"{name}. Open its chart");
        open.Click += (_, _) => DesktopSession.ShowMarket(symbol);
        var side = Make.Line(12, line.Spread, Priced("▼ Sell", line.Bid), Priced("▲ Buy", line.Ask),
            Make.Button("×", () => Toggle(symbol), $"Take {name} off your markets"));
        return Make.Row(open, side);
    }

    /// <summary>A price under its word, both against the same edge.</summary>
    private static StackPanel Priced(string word, TextBlock price)
    {
        var name = Make.Text(word, "KReason");
        name.HorizontalAlignment = HorizontalAlignment.Right;
        return Make.Stack(0, name, price);
    }

    private void Prices()
    {
        var state = Account.Now?.State;
        foreach (var line in _lines)
        {
            if (QuoteFor(line.Symbol) is not { Bid: > 0 } q) continue;
            var digits = DigitsFor(line.Symbol, q.Bid);
            line.Bid.Text = PriceAxis.FormatPrice(q.Bid, digits);
            line.Ask.Text = PriceAxis.FormatPrice(q.Ask, digits);
            line.Spread.Text = Markets.Spread(line.Symbol, q, digits);
            _first.TryAdd(line.Symbol, q.Bid);
            var moved = (q.Bid / _first[line.Symbol] - 1) * 100;
            line.Move.Text = Math.Abs(moved) < 0.005 ? "– 0.00%" : $"{(moved > 0 ? "▲ +" : "▼ −")}{Math.Abs(moved).ToString("0.00", CultureInfo.InvariantCulture)}%";
            if (Make.ResultColour(this, Math.Abs(moved) < 0.005 ? 0 : moved) is { } c) line.Move.Foreground = Ui.Brush(c); else line.Move.ClearValue(TextBlock.ForegroundProperty);
            var open = state?.Positions.Where(p => EngineSnapshot.SameMarket(p.Symbol, line.Symbol)).ToList();
            var waiting = state?.Orders.Count(o => EngineSnapshot.SameMarket(o.Symbol, line.Symbol)) ?? 0;
            line.Open.Text = string.Join(", ", new[] { open is { Count: > 0 } ? $"{open.Count} open, {Money.Words(open.Sum(p => p.Net), state!.Currency)}" : "", waiting > 0 ? $"{waiting} waiting" : "" }.Where(x => x.Length > 0));
            line.Open.Visibility = line.Open.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        }
    }

    private void Toggle(string symbol)
    {
        var before = DesktopSession.State.Markets;
        var state = Account.Now?.State;
        if (before.Contains(symbol) && state is not null && (state.Positions.Any(p => EngineSnapshot.SameMarket(p.Symbol, symbol)) || state.Orders.Any(o => EngineSnapshot.SameMarket(o.Symbol, symbol))))
            Say($"{MarketNames.Friendly(symbol)} has a trade or an order, so it stays on the list until that is closed.");
        else if (before.Count == 1 && before[0] == symbol) Say("Keep at least one market on your list.");
        else Say("");
        DesktopSession.State.Markets = Markets.Toggle(before, symbol);
        DesktopSession.SaveSoon();
        Rebuild();
        Again();
        if (_adding) Adding();
    }

    private void Adding()
    {
        var typed = _add.Children.OfType<StackPanel>().FirstOrDefault()?.Children.OfType<TextBox>().FirstOrDefault()?.Text ?? "";
        _add.Children.Clear();
        if (!_adding) return;
        var state = Account.Now?.State;
        var pool = (state is { Specs.Count: > 0 } ? state.Specs.Keys.Select(EngineSnapshot.Plain) : _all).Concat(_all).Concat(Markets.Usual).ToList();
        var results = Make.Wrapped();
        void Find(string query)
        {
            results.Children.Clear();
            foreach (var s in Markets.Find(pool, query))
            {
                var on = DesktopSession.State.Markets.Contains(s);
                results.Children.Add(Make.Chip(MarketNames.WithSymbol(s), on, () => Toggle(s), on ? $"{MarketNames.Friendly(s)}, on your list. Take it off" : $"Add {MarketNames.Friendly(s)}"));
            }
            if (results.Children.Count == 0) results.Children.Add(Make.Text($"No market found for “{query.Trim()}”.", "KReason"));
        }
        var box = Make.Field("Search every market", typed, Find, "Such as EURUSD, NAS100 or oil", 320);
        Find(typed);
        _add.Children.Add(Make.Stack(8, box, results));
    }
}

/// <summary>Price alerts: the brand's server watches them, so they fire with this PC off.</summary>
internal sealed partial class AlertsPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private readonly StackPanel _list = new();
    private readonly ContentControl _form = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private string _shape = "";

    public AlertsPage() : base("Tells you when a price is reached. The server watches them, so they work with this PC off and reach your phone too.") => Body.Children.Add(_place);

    protected override void Shown() { DesktopSession.Alerts.Changed += Queue; _ = LookAsync(); }
    protected override void Gone() => DesktopSession.Alerts.Changed -= Queue;

    private async Task LookAsync()
    {
        if (!SignedIn) return;
        try { await DesktopSession.Alerts.RefreshAsync(); }
        catch (Exception e) { Say("▲ Could not refresh your alerts. " + Make.Problem(e)); }
    }

    protected override void Live()
    {
        var shape = $"{SignedIn}{DesktopSession.Alerts.Loaded}{string.Join("|", DesktopSession.Alerts.All.Select(a => a.Id + a.Status + a.Fired + a.Draft().ToJsonString()))}";
        if (shape == _shape) return;
        var first = _shape.Length == 0 || _place.Children.Count == 0 || !SignedIn;
        _shape = shape;
        if (first)
        {
            Ui.Free(_form, _list);
            _place.Children.Clear();
            if (NeedsSignIn("Alerts are kept with your account, so all your devices share them.") is { } none) { _place.Children.Add(none); return; }
            if (_form.Content is null) Edit(null);
            _place.Children.Add(_form);
            _place.Children.Add(Make.Card(Make.Heading("Your alerts"), _list));
        }
        _list.Children.Clear();
        var all = DesktopSession.Alerts.All;
        if (!DesktopSession.Alerts.Loaded) _list.Children.Add(Make.Text("Loading your alerts…", "KReason"));
        else if (all.Count == 0) _list.Children.Add(Make.Text("None yet.", "KReason"));
        foreach (var a in all.OrderByDescending(a => a.Live))
        {
            var words = a.Words(OrderDraft.Plain);
            var more = string.Join(". ", new[]
            {
                a.StatusWords, a.Every ? "Every time" : "Once", a.LastFiredMs is { } f ? $"Last fired {Ms(f)}" : "", a.ExpiresMs is { } x ? $"Until {Ms(x)}" : "", a.Side != "mid" ? $"Watches the {a.Side} price" : "", a.Note,
            }.Where(s => s.Length > 0));
            _list.Children.Add(Make.Row(words, more, Make.Wrapped(
                Make.Button("Edit", () => { Edit(a); _form.StartBringIntoView(); }, $"Edit: {words}"),
                Make.Work(a.Paused ? "Resume" : a.Live ? "Pause" : "Watch again", async () =>
                {
                    await DesktopSession.Alerts.SaveAsync(a.WithPaused(a.Live && !a.Paused), a.Id);
                    Say(a.Live && !a.Paused ? "Paused." : "Watching again.");
                }, Say, $"{(a.Paused ? "Resume" : a.Live ? "Pause" : "Watch again")}: {words}"),
                Make.Work("Remove", async () =>
                {
                    if (!await Make.AskAsync(XamlRoot, "Remove this alert?", words, "Remove it", "Keep it", danger: true)) return;
                    await DesktopSession.Alerts.RemoveAsync(a.Id);
                    Say("Removed.");
                }, Say, $"Remove: {words}"))));
        }
    }

    private void Edit(PriceAlert? alert)
    {
        var f = alert is null ? new AlertForm(DesktopSession.State.Main.Symbol) : AlertForm.Of(alert);
        var kind = Make.Stack(0);
        void Kind()
        {
            kind.Children.Clear();
            kind.Children.Add(Make.Wrapped(f.Kind switch
            {
                "cross" => new UIElement?[] { Make.Field("Price", f.Level, v => f = f with { Level = v }), Make.Pick("Direction", AlertForm.Directions, f.Direction, v => f = f with { Direction = v }, 130) },
                "pct_move" => new UIElement?[]
                {
                    Make.Field("Move, %", f.Percent, v => f = f with { Percent = v }, width: 110),
                    Make.Pick("Within", AlertForm.Windows.Select(w => (w.ToString(), PriceAlert.WindowWords(w))), f.WindowMs.ToString(), v => f = f with { WindowMs = long.Parse(v) }, 140),
                    Make.Pick("Direction", AlertForm.Directions, f.Direction, v => f = f with { Direction = v }, 130),
                },
                "orderflow" => new UIElement?[] { Make.Pick("Event", AlertForm.Events, f.Event, v => f = f with { Event = v }) },
                _ => new UIElement?[] { Make.Field("Price", f.Level, v => f = f with { Level = v }) },
            }));
        }
        Kind();
        var pause = Make.Field("Pause between, minutes", f.PauseMinutes, v => f = f with { PauseMinutes = v }, width: 160);
        pause.Visibility = f.Every ? Visibility.Visible : Visibility.Collapsed;
        var note = Make.Says();
        // The hub offers order-flow alerts only where it has the data for them.
        var kinds = AlertForm.Kinds.Where(k => k.Key != "orderflow" || DesktopSession.Alerts.OrderFlow || f.Kind == "orderflow");
        var expiry = new CalendarDatePicker { Header = "Until (optional)", PlaceholderText = "No end", Date = f.ExpiresMs is { } e ? DateTimeOffset.FromUnixTimeMilliseconds(e).ToLocalTime() : null };
        expiry.DateChanged += (_, d) => f = f with { ExpiresMs = d.NewDate is { } day ? new DateTimeOffset(day.LocalDateTime.Date.AddDays(1).AddSeconds(-1)).ToUnixTimeMilliseconds() : null };
        var market = Make.Field("Market", f.Symbol, v => f = f with { Symbol = v.Trim() }, "Such as EURUSD", 150);
        var more = new Expander
        {
            Header = "More options", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left,
            Content = Make.Stack(10, Make.Wrapped(Make.Pick("Price watched", new[] { ("mid", "Middle"), ("bid", "Bid (▼ Sell)"), ("ask", "Ask (▲ Buy)") }, f.Side, v => f = f with { Side = v }), expiry,
                Make.Pick("Sound on your phone", AlertForm.Sounds, f.Sound, v => f = f with { Sound = v })), Make.Field("Also send to this web address", f.Webhook, v => f = f with { Webhook = v }, "https://", 360)),
        };
        _form.Content = Make.Card(Make.Heading(alert is null ? "New alert" : "Edit this alert"),
            Make.Wrapped(market, Make.Pick("When the price", kinds, f.Kind, v => { f = f with { Kind = v }; Kind(); })), kind,
            Make.Switch("Every time", "Off: it fires once and stops.", f.Every, v => { f = f with { Every = v }; pause.Visibility = v ? Visibility.Visible : Visibility.Collapsed; }, line: false), pause,
            Make.Field("Note (optional)", f.Note, v => f = f with { Note = v }, "What you want to remember when it fires", 360), more, note,
            Make.Wrapped(Make.Work(alert is null ? "Set alert" : "Save", async () =>
            {
                if (f.Problem() is { } wrong) throw new InvalidOperationException(wrong);
                await DesktopSession.Alerts.SaveAsync(f.ToDraft(), alert?.Id);
                Edit(null);
                Say(alert is null ? "Alert set." : "Alert saved.");
            }, w => Make.Say(note, "▲ " + w), primary: true, busy: "Saving…"), alert is null ? null : Make.Button("Cancel", () => Edit(null))));
    }
}
