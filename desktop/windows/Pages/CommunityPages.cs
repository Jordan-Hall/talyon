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

/// <summary>Live sessions with the traders: coming up, past, joining, recordings and reminders.</summary>
internal sealed partial class LiveCallsPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 12 };
    private bool _past;

    public LiveCallsPage() : base("Live sessions with the traders. Reminders tell you a day and 15 minutes before each call you can join.")
    {
        if (NeedsSignIn("The schedule shows here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(Loader.Hub("your reminders", "/v1/me/live-alerts", n =>
        {
            ToggleSwitch? toggle = null;
            var putting = false;
            var row = Make.Switch("Remind me", "On your phone and by email, as your details allow.", J.B(n, "on"), async on =>
            {
                if (putting) return;
                try { await HubAsync(HttpMethod.Put, "/v1/me/live-alerts", new JsonObject { ["on"] = on }); Say(on ? "Reminders are on." : "Reminders are off."); }
                catch (Exception e) { Say("▲ Not changed. " + Make.Problem(e)); putting = true; toggle!.IsOn = !on; putting = false; }
            }, line: false);
            toggle = ((Grid)row.Child).Children.OfType<ToggleSwitch>().First();
            return Make.Card(row);
        }));
        Body.Children.Add(_place);
        Show();
    }

    private void Show()
    {
        _place.Children.Clear();
        _place.Children.Add(Make.Wrapped(Make.Chip("Coming up", !_past, () => { _past = false; Show(); }), Make.Chip("Past calls", _past, () => { _past = true; Show(); })));
        _place.Children.Add(Loader.Hub("the live calls", $"/v1/live-calls{(_past ? "?past=true" : "")}", n =>
        {
            var list = J.List(n, "sessions");
            return list.Count == 0 ? Make.Text(_past ? "No calls have ended yet. Recordings appear here after each call." : "No call is scheduled yet. The next one appears here, and on Home, as soon as it is.")
                : Make.Stack(12, list.Select(c => (UIElement?)Call(c)).ToArray());
        }));
    }

    private static Border Call(JsonObject c)
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var (start, minutes) = (J.L(c, "starts_ms"), J.D(c, "duration_min"));
        var end = start + (long)(minutes * 60_000);
        var cancelled = J.S(c, "status") == "cancelled";
        var title = J.S(c, "title");
        var words = cancelled ? "Cancelled" : now >= end ? "Ended" : now >= start ? "● Live now" : $"Starts in {In(start - now)}";
        var may = J.B(c, "entitled");
        var (join, recording) = (J.S(c, "join_url"), J.S(c, "recording_url"));
        return Make.Card(Make.Row(title, $"{(J.S(J.O(c, "educator"), "name") is { Length: > 0 } who ? $"With {who}. " : "")}{Ms(start)}, {minutes:0} min.{(J.B(c, "members_only") ? " Members only." : "")}", Make.Text(words, "KRowTitle"), line: false),
            J.S(c, "description") is { Length: > 0 } d ? Make.Text(d) : null,
            Make.Wrapped(may && join.Length > 0 && !cancelled && now < end ? Make.Button("Join the call", () => Open(join), $"Join {title}. Opens your browser", primary: true) : null,
                may && recording.Length > 0 ? Make.Button("Watch the recording", () => Open(recording), $"Watch the recording of {title}. Opens your browser") : null),
            !may ? Make.Text("This call is for members. Link an MT5 account under the brand to get its join link and recording.", "KReason")
                : join.Length == 0 && !cancelled && now < start ? Make.Text("The join link appears here before the call starts.", "KReason") : null);
    }

    public static string In(long ms)
    {
        var m = Math.Max(1, ms / 60_000);
        return m < 60 ? $"{m} min" : m < 1440 ? $"{m / 60} h {m % 60} min" : $"{m / 1440} {(m / 1440 == 1 ? "day" : "days")} {m % 1440 / 60} h";
    }
}

/// <summary>Meet-ups and online events: booking, the waiting list, and a link for the member's own calendar.</summary>
internal sealed partial class EventsPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 12 };
    private string _tab = "Coming up";
    private Loader? _list;

    public EventsPage() : base("Meet-ups at the hubs and online events. Book a place, or join the waiting list when one is full.")
    {
        if (NeedsSignIn("Events show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_place);
        Show();
    }

    private void Show()
    {
        _place.Children.Clear();
        _place.Children.Add(Make.Wrapped(new[] { "Coming up", "Your bookings", "Past events", "Hubs", "Your own calendar" }.Select(t => (UIElement?)Make.Chip(t, t == _tab, () => { _tab = t; Show(); })).ToArray()));
        UIElement Events(string what, string path, string none) => _list = Loader.Hub(what, path, n => J.List(n, "events") is { Count: > 0 } all ? Make.Stack(12, all.Select(e => (UIElement?)Event(e)).ToArray()) : Make.Text(none));
        _place.Children.Add(_tab switch
        {
            "Your bookings" => Events("your bookings", "/v1/me/rsvps", "You have not booked anything yet."),
            "Past events" => Events("the past events", "/v1/events?past=true", "No events have ended yet."),
            "Hubs" => Loader.Hub("the hubs", "/v1/hubs", n => J.List(n, "hubs") is { Count: > 0 } all ? Make.Stack(12, all.Select(h => (UIElement?)Make.Card(Make.Heading(J.S(h, "name")),
                Make.Text(J.B(h, "locked") ? $"{J.S(h, "city")}. The address is shown to members." : string.Join(", ", new[] { J.S(h, "address"), J.S(h, "city") }.Where(x => x.Length > 0)), "KReason"),
                J.S(h, "description") is { Length: > 0 } d ? Make.Text(d) : null, Make.Text($"{J.D(h, "upcoming")} coming up.", "KReason"))).ToArray()) : Make.Text("No hubs are listed yet.")),
            "Your own calendar" => Feed(),
            _ => Events("the events", "/v1/events", "Nothing is scheduled yet. The next event appears here, and on Home, as soon as it is."),
        });
    }

    private Loader Feed()
    {
        Loader? feed = null;
        JsonNode? made = null;
        feed = new Loader("your calendar link", async () =>
        {
            var n = made ?? await HubAsync(HttpMethod.Get, "/v1/me/calendar-feed");
            made = null;
            var active = J.B(n, "active");
            var link = J.S(n, "path") is { Length: > 0 } p ? Hub.Base + p : "";
            return Make.Card(Make.Heading("Your bookings in your own calendar"), Make.Text("A private link that keeps your calendar app up to date. Anyone who has it can see your bookings, so keep it to yourself.", "KReason"),
                link.Length > 0 ? Make.Notice(Make.Stack(8, Make.Text("Copy it now. It is shown only once.", "KRowTitle"), Selectable(link), Make.Wrapped(Make.Button("Copy the link", () => { Clipping.Copy(link); Say("Copied."); }))))
                    : Make.Text(active ? "A link is in use. It is not shown again; make a new one if you have lost it." : "No link yet."),
                Make.Wrapped(Make.Work(active ? "Make a new link" : "Make a link", async () =>
                {
                    if (active && !await Make.AskAsync(XamlRoot, "Make a new link?", "The old one stops working, so any calendar that uses it stops updating.", "Make a new one")) return;
                    made = await HubAsync(HttpMethod.Post, "/v1/me/calendar-feed", new JsonObject());
                    await feed!.ReloadAsync();
                }, Say), active ? Make.Work("Stop the link", async () => { await HubAsync(HttpMethod.Delete, "/v1/me/calendar-feed"); await feed!.ReloadAsync(); Say("The link no longer works."); }, Say) : null));
        });
        return feed;
    }

    private static TextBlock Selectable(string text) { var t = Make.Text(text); t.IsTextSelectionEnabled = true; return t; }

    private Border Event(JsonObject e)
    {
        var id = J.L(e, "id");
        var title = J.S(e, "title");
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var end = J.L(e, "ends_ms") is > 0 and { } x ? x : J.L(e, "starts_ms");
        var booking = J.S(e, "my_booking") is { Length: > 0 } b ? b : J.B(e, "rsvp") ? "booked" : "";
        var left = J.N(e, "spots_left");
        var over = J.S(e, "status") == "cancelled" || end <= now;
        var full = left is <= 0;
        var places = $"{J.D(e, "going")} going{(J.N(e, "capacity") is null ? "" : full ? ", full" : $", {left ?? J.D(e, "capacity"):0} {(left == 1 ? "place" : "places")} left")}{(J.D(e, "waiting") > 0 ? $", {J.D(e, "waiting")} waiting" : "")}";
        var where = J.S(e, "kind") == "online" ? "Online" : string.Join(", ", new[] { J.S(e, "location"), J.S(J.O(e, "hub"), "name") }.Where(s => s.Length > 0)) is { Length: > 0 } w ? w : J.B(e, "locked") ? "Place shown to members" : "Place to be confirmed";
        async Task Change(HttpMethod method, string query, string done)
        {
            try { await HubAsync(method, $"/v1/events/{id}/rsvp{query}", method == HttpMethod.Put ? new JsonObject() : null); }
            catch (HubError x) when (x.Code == 403 && x.Message.Contains("full", StringComparison.OrdinalIgnoreCase)) { throw new InvalidOperationException("This event is full. You can join its waiting list."); }
            catch (HubError x) when (x.Code == 403) { throw new InvalidOperationException("This event is for members only. Link an MT5 account under the brand to join."); }
            Say(done);
            await _list!.ReloadAsync();
        }
        UIElement? act = over ? Make.Text(J.S(e, "status") == "cancelled" ? "Cancelled" : J.B(e, "attended") ? "✓ You were there" : "Ended", "KReason")
            : booking == "booked" ? Make.Work("Cancel my place", async () =>
            {
                if (await Make.AskAsync(XamlRoot, $"Cancel your place at {title}?", "Someone on the waiting list may take it.", "Cancel my place", "Keep it", danger: true)) await Change(HttpMethod.Delete, "", "Your place is cancelled.");
            }, Say, $"Cancel my place at {title}")
            : booking == "waiting" ? Make.Work("Leave the waiting list", () => Change(HttpMethod.Delete, "", "You left the waiting list."), Say, $"Leave the waiting list for {title}")
            : J.B(e, "locked") ? Make.Text("Members only", "KReason")
            : !J.B(e, "booking_open", missing: true) ? Make.Text("Booking is closed", "KReason")
            : full ? Make.Work("Join the waiting list", () => Change(HttpMethod.Put, "?waitlist=true", "You are on the waiting list."), Say, $"Join the waiting list for {title}")
            : Make.Work("Book a place", () => Change(HttpMethod.Put, "", "Your place is booked."), Say, $"Book a place at {title}", primary: true);
        var join = J.S(e, "join_url");
        return Make.Card(Make.Row(title, $"{Ms(J.L(e, "starts_ms"))}. {where}. {places}.{(J.S(e, "repeat_every") is { Length: > 0 } r ? $" Every {r}." : "")}", act, line: false),
            J.S(e, "description") is { Length: > 0 } d ? Make.Text(d) : null,
            booking == "booked" ? Make.Text("✓ You have a place.") : booking == "waiting" ? Make.Text($"○ You are {(J.N(e, "waiting_position") is { } p ? $"number {p:0} " : "")}on the waiting list.") : null,
            Make.Wrapped(join.Length > 0 && !over ? Make.Button("Join online", () => Open(join), $"Join {title}. Opens your browser") : null,
                booking == "booked" && !over ? Make.Work("Save for my calendar…", async () =>
                {
                    if (await Files.SaveAsync("event", "Calendar file", ".ics") is not { } path) return;
                    await File.WriteAllBytesAsync(path, await Hub.PictureAsync($"/v1/events/{id}/ics"));
                    Say("Saved. Open the file to add it to your calendar.");
                }, Say, $"Save {title} for my calendar") : null));
    }
}

internal static class Clipping
{
    public static void Copy(string text)
    {
        var data = new global::Windows.ApplicationModel.DataTransfer.DataPackage();
        data.SetText(text);
        global::Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(data);
    }
}

/// <summary>The brand's traders: who they are, what they teach, and following them.</summary>
internal sealed partial class TradersPage : Page
{
    private readonly ContentControl _place = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };

    public TradersPage() : base("The brand’s traders and teachers. Following one shows you the charts they share.")
    {
        if (NeedsSignIn("The traders show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_place);
        All();
    }

    private void All()
    {
        Loader? list = null;
        list = Loader.Hub("the traders", "/v1/traders", n =>
        {
            var all = J.List(n, "traders");
            if (all.Count == 0) return Make.Text("No traders are listed yet.");
            var cards = new Columns();
            foreach (var t in all) cards.Children.Add(Make.Card(Make.Heading(J.S(t, "name")), J.S(t, "headline") is { Length: > 0 } h ? Make.Text(h) : null, Make.Text($"{string.Join(", ", J.Words(t, "specialities"))}\n{Followers(t)}".Trim(), "KReason"),
                Make.Wrapped(Make.Button("See their page", () => One(J.L(t, "id")), $"See the page of {J.S(t, "name")}"), Follow(t, () => list!.ReloadAsync()))));
            return cards;
        });
        _place.Content = list;
    }

    private static string Followers(JsonObject t) => $"{J.D(t, "followers")} {(J.D(t, "followers") == 1 ? "follower" : "followers")}";

    private Button Follow(JsonObject t, Func<Task> then)
    {
        var on = J.B(t, "following");
        return Make.Work(on ? "✓ Following. Stop" : "Follow", async () =>
        {
            await HubAsync(on ? HttpMethod.Delete : HttpMethod.Put, $"/v1/follows/{J.S(t, "id")}", on ? null : new JsonObject());
            await then();
        }, Say, $"{(on ? "Stop following" : "Follow")} {J.S(t, "name")}");
    }

    private void One(long id)
    {
        Loader? page = null;
        page = Loader.Hub("this trader", $"/v1/traders/{id}", n =>
        {
            if (J.O(n, "trader") is not { } t) return Make.Text("This trader is no longer listed.");
            var path = J.List(t, "path");
            return Make.Stack(14, Make.Card(J.S(t, "avatar_url") is { Length: > 0 } a && a.StartsWith('/') ? new Picture(a, $"Photo of {J.S(t, "name")}", 96) : null, Make.Heading(J.S(t, "name"), 1), J.S(t, "headline") is { Length: > 0 } h ? Make.Text(h) : null,
                    Make.Text($"{string.Join(", ", J.Words(t, "specialities"))}. {Followers(t)}.".TrimStart('.', ' '), "KReason"), J.S(t, "bio") is { Length: > 0 } b ? Make.Text(b) : null, Make.Wrapped(Follow(t, () => page!.ReloadAsync()), Make.Button("Charts they share", () => DesktopSession.Go("/shared-charts")))),
                J.S(t, "learning_notes") is { Length: > 0 } l ? Make.Card(Make.Heading("How they suggest you learn"), Make.Text(l)) : null,
                path.Count == 0 ? null : Make.Card(Make.Heading("Their learning path"), Make.Stack(0, path.Select((p, i) => (UIElement?)Make.Row($"{i + 1}. {J.S(p, "title")}", J.S(p, "note"),
                    J.S(p, "url").StartsWith("https://", StringComparison.Ordinal) ? Make.Button("Open", () => Open(J.S(p, "url")), $"Open {J.S(p, "title")} in your browser") : J.S(p, "course_id") is { Length: > 0 } c ? Make.Button("Open the course", () => DesktopSession.Go("/training/" + Uri.EscapeDataString(c)), $"Open {J.S(p, "title")}") : null)).ToArray())));
        });
        _place.Content = Make.Stack(12, Make.Wrapped(Make.Link("← All traders", All)), page);
    }
}
