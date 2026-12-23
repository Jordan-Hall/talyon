using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>
/// The brand's own admin. Each part is shown to those the hub lets use it, and
/// the hub checks again on every change. A platform member may act for another
/// brand; the page then says whose brand it is changing.
/// </summary>
internal sealed partial class AdminPage : Page
{
    private readonly StackPanel _menu = new() { Spacing = 8 };
    private readonly StackPanel _place = new() { Spacing = 12 };
    private string _at = "", _drawn = "";
    private Loader? _list;

    public AdminPage()
    {
        if (NeedsSignIn("Sign in with a staff account to manage the brand.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_whose);
        // The parts stand beside what they open where there is room, and above it where there is not.
        _sides.Children.Add(_menu);
        _sides.Children.Add(_place);
        Body.Children.Add(_sides);
        _sides.SizeChanged += (_, e) => { if (e.NewSize.Width >= 820 != _beside) { _beside = !_beside; Sides(); Menu(redraw: false); } };
        Sides();
        Whose();
        Menu();
    }

    private readonly Grid _sides = new() { ColumnSpacing = 24, RowSpacing = 14 };
    private bool _beside = true;

    private void Sides()
    {
        _sides.ColumnDefinitions.Clear();
        _sides.RowDefinitions.Clear();
        if (_beside) { _sides.ColumnDefinitions.Add(new() { Width = new GridLength(210) }); _sides.ColumnDefinitions.Add(new()); }
        else { _sides.RowDefinitions.Add(new() { Height = GridLength.Auto }); _sides.RowDefinitions.Add(new() { Height = GridLength.Auto }); }
        Grid.SetColumn(_place, _beside ? 1 : 0);
        Grid.SetRow(_place, _beside ? 0 : 1);
    }

    protected override void Shown() => DesktopSession.Member.Changed += Queue;
    protected override void Gone() => DesktopSession.Member.Changed -= Queue;
    protected override void Live()
    {
        if (_member != Me) Whose();
        else if (_drawn == Powers) return;
        Menu();
    }

    private static string Powers => string.Join(",", DesktopSession.Member.Capabilities.Order());
    private static bool May(string power) => DesktopSession.Member.Capabilities.Contains(power);
    private void Bad(string words) => Say("▲ " + words);
    private void Good(string words) => Say("✓ " + words);

    private void Menu(bool redraw = true)
    {
        _drawn = Powers;
        _menu.Children.Clear();
        var open = StaffForms.While(Staff.For(DesktopSession.Member.Capabilities.ToList()), _acting is not null);
        if (open.Count == 0) { _place.Children.Clear(); _menu.Children.Add(Make.Text("Your role has nothing to manage here.")); return; }
        if (open.All(s => s.Key != _at)) _at = open[0].Key;
        foreach (var group in open.GroupBy(s => s.Group))
        {
            var parts = group.Select(s => (UIElement?)Make.Chip(s.Title, s.Key == _at, () => { _at = s.Key; Say(""); Menu(); ToTop(); })).ToArray();
            _menu.Children.Add(Make.Stack(4, Make.Text(group.Key, "KReason"), _beside ? Make.Stack(4, parts) : Make.Wrapped(parts)));
        }
        if (redraw) Show(open.First(s => s.Key == _at));
    }

    private void Show(StaffSection s)
    {
        _place.Children.Clear();
        _list = null;
        _place.Children.Add(Make.Stack(2, Make.Heading(s.Title), Make.Text(s.Purpose, "KReason")));
        switch (s.Key)
        {
            case "members": People("members", Member, May("users.manage") ? AddMember() : null); break;
            case "users": Usage(); People("users", User, May("users.manage") ? AddUser() : null); break;
            case "roles": Roles(); break;
            case "accounts": List("the accounts", "/v1/admin/accounts", "accounts", "No accounts yet.", a => Make.Card(Make.Row($"{J.L(a, "login")} · {J.S(a, "server")}", $"{Capital(J.S(a, "mode"))}. User {J.L(a, "user_id")}.", line: false))); break;
            case "channels": List("the channels", "/v1/admin/channels", "channels", "No channels yet.", Channel); break;
            case "profiles": List("the broker profiles", "/v1/admin/native-profiles", "profiles", "No profiles have been supplied.", Profile); break;
            case "live": Timed("live-calls", "sessions", "calls", LiveForm); break;
            case "events": Events(); break;
            case "traders": List("the traders", "/v1/admin/traders", "traders", "No trader profiles yet. Make a user a provider first.", TraderForm); break;
            case "training": Training(); break;
            case "branding": Branding(); break;
            case "telegram": Telegram(); break;
            case "partners": Partners(); break;
            case "audit": Audit("/v1/admin/audit", null, false); break;
            case "platform-audit": Audit("/v1/platform/audit", null, true); break;
            case "brands": Brands(); break;
            case "platform-channels": PlatformChannels(); break;
        }
    }

    private static string Capital(string s) => s.Length == 0 ? s : char.ToUpperInvariant(s[0]) + s[1..];
    private static string Seg(string s) => Uri.EscapeDataString(s);
    private Task RefreshAsync() => _list?.ReloadAsync() ?? Task.CompletedTask;

    private void List(string what, string path, string key, string none, Func<JsonObject, UIElement?> row) =>
        _place.Children.Add(_list = Read(what, path, n => J.List(n, key) is { Count: > 0 } rows ? Make.Stack(10, rows.Select(row).ToArray()) : Make.Text(none)));

    /// <summary>A change to something of someone else's: it is asked about first when it matters, then the list is read again.</summary>
    private Button Do(string words, string? ask, HttpMethod method, string path, Func<JsonNode?>? body, string done, bool danger = false, string? who = null) => Make.Work(words, async () =>
    {
        if (ask is not null && !await SureAsync($"{words}?", ask, words, danger: danger)) return;
        await HubAsync(method, path, body?.Invoke());
        Good(done);
        await RefreshAsync();
    }, Bad, who is null ? null : $"{words}: {who}");

    private static Expander Fold(string words, UIElement content, bool open = false) => new() { Header = words, IsExpanded = open, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = content };

    private static CheckBox Tick(string words, bool on) => new() { Content = words, IsChecked = on };

    // ---- people -------------------------------------------------------------------------

    private void People(string kind, Func<JsonObject, UIElement?> row, UIElement? add)
    {
        var typed = "";
        var find = Make.Field($"Search {kind}", "", v => typed = v, "Name or email", 280);
        if (add is not null) _place.Children.Add(add);
        var go = Make.Work("Search", () => RefreshAsync(), Bad);
        find.KeyDown += (_, e) => { if (e.Key == global::Windows.System.VirtualKey.Enter) { e.Handled = true; _ = RefreshAsync(); } };
        _place.Children.Add(Make.Wrapped(find, go));
        _place.Children.Add(_list = new Loader($"the {kind}", async () => J.List(await HubAsync(HttpMethod.Get, $"/v1/admin/{kind}?q={Seg(typed.Trim())}"), kind) is { Count: > 0 } rows
            ? Make.Stack(10, rows.Select(row).ToArray()) : Make.Text(typed.Trim().Length > 0 ? $"Nobody matches “{typed.Trim()}”." : $"No {kind} yet.")));
    }

    private UIElement Member(JsonObject m)
    {
        var (id, email) = (J.L(m, "id"), J.S(m, "email"));
        var who = J.S(m, "name") is { Length: > 0 } name ? name : email;
        var gone = J.S(m, "member_status") == "removed";
        string Or(string key) => J.S(m, key) is { Length: > 0 } v ? v : "not set";
        var logins = J.List(m, "accounts").Select(a => J.L(a, "login").ToString()).ToList();
        UIElement? edit = null;
        if (May("users.manage"))
        {
            var (n, w, t) = (Make.Field("Name", J.S(m, "name")), Make.Field("WhatsApp", J.S(m, "whatsapp"), hint: "Full international number"), Make.Field("Telegram username", J.S(m, "telegram")));
            edit = Fold("Edit", Make.Stack(10, Make.Wrapped(n, w, t), Make.Wrapped(
                Do("Save", null, HttpMethod.Patch, $"/v1/admin/members/{id}", () => new JsonObject { ["name"] = n.Text.Trim(), ["whatsapp"] = w.Text.Trim(), ["telegram"] = t.Text.Trim() }, $"{who} saved.", who: who),
                gone ? Do("Restore member", $"{who} gets their access back.", HttpMethod.Post, $"/v1/admin/members/{id}/restore", () => new JsonObject(), $"{who} restored.", who: who)
                    : Do("Remove member", $"{who} loses signals and the Telegram groups.", HttpMethod.Post, $"/v1/admin/members/{id}/remove", () => new JsonObject(), $"{who} removed.", danger: true, who: who))));
        }
        return Make.Card(Make.Row(who, $"{email} · {Capital(J.S(m, "member_status"))} · {(J.B(m, "entitled") ? "receives signals" : "no signal access")}", line: false),
            Make.Text($"WhatsApp: {Or("whatsapp")} · Telegram: {Or("telegram")}, {(J.B(m, "telegram_linked") ? "linked" : "not linked")} · MT5: {(logins.Count > 0 ? string.Join(", ", logins) : "none")}", "KReason"), edit);
    }

    /// <summary>A password made by the hub, shown this once.</summary>
    private UIElement? Once(JsonNode? n)
    {
        if (J.S(n, "temporary_password") is not { Length: > 0 } password) return null;
        var t = Make.Text(password, "KRowTitle");
        t.IsTextSelectionEnabled = true;
        return Make.Notice(Make.Stack(6, Make.Text("One-time password. Give it to them securely: it is shown only here, once."), t));
    }

    private UIElement AddMember()
    {
        var (n, e, w, t, a) = (Make.Field("Name", ""), Make.Field("Email", ""), Make.Field("WhatsApp", "", hint: "Full international number"), Make.Field("Telegram username", ""), Make.Field("MT5 account numbers", "", hint: "Spaces or commas between"));
        var made = new ContentControl();
        return Fold("Add a member", Make.Stack(10, Make.Wrapped(n, e, w, t, a), Make.Wrapped(Make.Work("Save member", async () =>
        {
            var answer = await HubAsync(HttpMethod.Post, "/v1/admin/members", new JsonObject { ["name"] = Staff.Need(n.Text, "Name"), ["email"] = e.Text.Trim(), ["whatsapp"] = w.Text.Trim(), ["telegram"] = t.Text.Trim(), ["accounts"] = Staff.Logins(a.Text) });
            made.Content = Once(answer);
            Good($"{n.Text.Trim()} added.");
            n.Text = e.Text = w.Text = t.Text = a.Text = "";
            await RefreshAsync();
        }, Bad, primary: true)), made));
    }

    private UIElement AddUser()
    {
        var (n, e, t) = (Make.Field("Name", ""), Make.Field("Email", ""), Make.Field("Telegram username", ""));
        var role = "customer";
        var made = new ContentControl();
        var pick = new ContentControl();
        if (May("users.promote")) pick.Content = Read("the roles", "/v1/admin/roles", r => RolePick(J.List(r, "roles"), "customer", "Customer", v => role = v));
        return Fold("Add a user", Make.Stack(10, Make.Wrapped(n, e, t), pick, Make.Wrapped(Make.Work("Create user", async () =>
        {
            made.Content = Once(await HubAsync(HttpMethod.Post, "/v1/admin/users", new JsonObject { ["name"] = Staff.Need(n.Text, "Name"), ["email"] = Staff.Need(e.Text, "Email"), ["telegram"] = t.Text.Trim(), ["role"] = role }));
            Good($"{n.Text.Trim()} added.");
            n.Text = e.Text = t.Text = "";
            await RefreshAsync();
        }, Bad, primary: true)), made));
    }

    private static ComboBox RolePick(List<JsonObject> roles, string now, string words, Action<string> set) =>
        Make.Pick("Role", roles.Where(r => J.B(r, "editable_by_you") && J.S(r, "key") != now).Select(r => (J.S(r, "key"), J.S(r, "name") is { Length: > 0 } n ? n : J.S(r, "key"))).Prepend((now, words)), now, set);

    private UIElement User(JsonObject u)
    {
        var id = J.L(u, "id");
        var who = J.S(u, "name") is { Length: > 0 } name ? name : J.S(u, "email");
        var roleName = J.S(u, "role_name") is { Length: > 0 } r ? r : J.S(u, "role");
        var fold = Fold("Manage", new Border());
        fold.Expanding += (_, _) => { if (fold.Content is Border) fold.Content = UserTools(u, id, who, roleName); };
        return Make.Card(Make.Row(who, $"{J.S(u, "email")} · {roleName} · {(J.S(u, "status") == "active" ? "can sign in" : "sign-in off")}{(J.B(u, "provider") ? " · provider" : "")}", line: false), fold);
    }

    private UIElement UserTools(JsonObject u, long id, string who, string roleName)
    {
        var path = $"/v1/admin/users/{id}";
        var on = J.S(u, "status") == "active";
        var provider = J.B(u, "provider");
        var parts = new List<UIElement?>();
        if (May("users.promote"))
        {
            var role = J.S(u, "role");
            parts.Add(Read("the roles", "/v1/admin/roles", n => Make.Wrapped(RolePick(J.List(n, "roles"), role, roleName, v => role = v),
                Make.Work("Save role", async () =>
                {
                    if (role == J.S(u, "role")) { Say("Choose another role first."); return; }
                    if (!await SureAsync($"Change {who}’s role?", $"From {roleName} to {role}. It changes what they may do at once.", "Change role")) return;
                    await HubAsync(HttpMethod.Put, $"{path}/role", new JsonObject { ["role"] = role });
                    Good("Role changed.");
                    await RefreshAsync();
                }, Bad))));
        }
        if (May("channels.grant")) parts.Add(Grants(id, path));
        if (May("users.manage"))
            parts.Add(Make.Wrapped(
                Do(provider ? "Remove provider status" : "Make provider", $"This changes whether {who} is one of the brand’s traders.", HttpMethod.Patch, path, () => new JsonObject { ["provider"] = !provider }, "Changed.", who: who),
                Do(on ? "Turn sign-in off" : "Turn sign-in on", on ? $"{who} is not able to sign in until it is turned on again." : $"{who} can sign in again.", HttpMethod.Patch, path, () => new JsonObject { ["status"] = on ? "disabled" : "active" }, "Changed.", who: who),
                Do("Email a password reset", null, HttpMethod.Post, $"{path}/send-reset", () => new JsonObject(), "Reset sent.", who: who),
                Do("Reset two-step sign-in", "This turns off their authenticator, email codes and recovery codes and signs out every device. Check it is really them first.", HttpMethod.Post, $"{path}/reset-2fa", () => new JsonObject(), "Two-step sign-in reset.", danger: true, who: who),
                Make.Work("Save their data", async () =>
                {
                    if (!await SureAsync("Save their data?", "Everything held about them. Check the request came from them first, and send it to them securely.", "Save their data")) return;
                    var data = await HubAsync(HttpMethod.Get, $"{path}/data");
                    if (await Files.SaveAsync($"user-{id}-data", "JSON file", ".json") is not { } to) return;
                    await File.WriteAllTextAsync(to, data?.ToJsonString(new JsonSerializerOptions { WriteIndented = true }) ?? "{}");
                    Good("Saved.");
                }, Bad, $"Save their data: {who}"),
                Do("Erase this user", "Erases their sign-in, name, email and contacts, MT5 numbers, journal, charts, scripts, bookings, alerts and trader profile, and removes them from the Telegram groups. It cannot be undone. Kept without their name, as the law requires: a record of the erasure (2 years), exchange data-usage records (24 months) and broker commission records (6 years). Check the request came from them first.",
                    HttpMethod.Post, $"{path}/erase", () => new JsonObject { ["confirm"] = "ERASE" }, "Erased.", danger: true, who: who)));
        if (May("sessions.revoke")) parts.Add(Make.Wrapped(Do("Sign out all devices", $"Every sign-in of {who} ends.", HttpMethod.Post, $"{path}/sessions/revoke", () => new JsonObject(), "Signed out.", who: who)));
        if (May("push.manage"))
        {
            Loader? devices = null;
            devices = Read("their devices", $"{path}/devices", n => J.List(n, "devices") is { Count: > 0 } all ? Make.Stack(0, all.Select(d => (UIElement?)Make.Row($"{Capital(J.S(d, "kind"))} device", $"Added {Ms(J.L(d, "created_ms"))}.", Make.Work("Remove", async () =>
            {
                await HubAsync(HttpMethod.Delete, $"{path}/devices/{J.L(d, "id")}", new JsonObject());
                Good("Device removed.");
                await devices!.ReloadAsync();
            }, Bad))).ToArray()) : Make.Text("No devices get notifications.", "KReason"));
            parts.Add(devices);
        }
        return Make.Stack(12, parts.ToArray());
    }

    private UIElement Grants(long id, string path)
    {
        Loader? all = null;
        all = new Loader("their channels", async () =>
        {
            var channels = J.List(await HubAsync(HttpMethod.Get, "/v1/admin/channels"), "channels");
            var n = await HubAsync(HttpMethod.Get, $"{path}/grants");
            var said = J.List(n, "grants").ToDictionary(g => J.L(g, "channel_id"), g => J.B(g, "allow"));
            var gets = J.Numbers(n, "entitled_channels").Select(x => (long)x).ToHashSet();
            if (channels.Count == 0) return Make.Text("The brand has no channels.", "KReason");
            return Make.Stack(0, channels.Select(c =>
            {
                var channel = J.L(c, "channel_id");
                var name = J.S(c, "label") is { Length: > 0 } l ? l : J.S(c, "name");
                Button Set(string words, HttpMethod method, bool allow) => Make.Work(words, async () =>
                {
                    await HubAsync(method, $"{path}/grants/{channel}", new JsonObject { ["allow"] = allow });
                    Good("Changed.");
                    await all!.ReloadAsync();
                }, Bad, $"{words} {name}");
                var state = said.TryGetValue(channel, out var allow) ? allow ? "✓ Granted" : "✕ Blocked" : gets.Contains(channel) ? "✓ Gets it" : "Not granted";
                return (UIElement?)Make.Row(name, state, Make.Line(8, said.ContainsKey(channel) ? Set("Clear", HttpMethod.Delete, true) : Set("Grant", HttpMethod.Put, true), said.TryGetValue(channel, out var b) && !b ? null : Set("Block", HttpMethod.Put, false)));
            }).ToArray());
        });
        return all;
    }

    private void Roles()
    {
        var powers = new Loader("your powers", async () =>
        {
            var me = await HubAsync(HttpMethod.Get, "/v1/me/capabilities");
            var can = Staff.Grantable(J.Words(me, "capabilities"), J.B(_acting ?? J.O(me, "tenant"), "platform"));
            var ticks = can.Select(c => (Key: c, Box: Tick(Staff.PowerWords(c), false))).ToList();
            var (key, name) = (Make.Field("Short name, for the records", "", hint: "for example support"), Make.Field("Role name", ""));
            List("the roles", "/v1/admin/roles", "roles", "No roles yet.", r => Role(r, can));
            return Fold("Add a role", Make.Stack(10, Make.Wrapped(key, name), Make.Wrapped(ticks.Select(t => (UIElement?)t.Box).ToArray()), Make.Wrapped(Make.Work("Create role", async () =>
            {
                await HubAsync(HttpMethod.Post, "/v1/admin/roles", new JsonObject { ["key"] = Staff.Need(key.Text, "Short name"), ["name"] = Staff.Need(name.Text, "Role name"), ["capabilities"] = Chosen(ticks) });
                Good("Role created.");
                await RefreshAsync();
            }, Bad, primary: true))));
        });
        _place.Children.Add(powers);
    }

    private static JsonArray Chosen(IEnumerable<(string Key, CheckBox Box)> ticks) => new(ticks.Where(t => t.Box.IsChecked == true).Select(t => (JsonNode?)JsonValue.Create(t.Key)).ToArray());

    private UIElement Role(JsonObject r, List<string> can)
    {
        var (key, name, has) = (J.S(r, "key"), J.S(r, "name"), J.Words(r, "capabilities"));
        var plain = key == "customer" && J.B(r, "builtin");
        UIElement? edit = null;
        if (J.B(r, "editable_by_you"))
        {
            var box = Make.Field("Role name", name);
            // A power this member cannot give is kept as it is.
            var ticks = can.Union(has).Select(c => (Key: c, Box: Tick(Staff.PowerWords(c), has.Contains(c)))).ToList();
            foreach (var t in ticks) t.Box.IsEnabled = can.Contains(t.Key) && !plain;
            edit = Fold("Edit", Make.Stack(10, box, plain ? Make.Text("The sign-up role never has staff powers. Add another role for those.", "KReason") : Make.Wrapped(ticks.Select(t => (UIElement?)t.Box).ToArray()), Make.Wrapped(
                Make.Work("Save role", async () =>
                {
                    var body = new JsonObject { ["name"] = Staff.Need(box.Text, "Role name") };
                    if (!plain) body["capabilities"] = Chosen(ticks);
                    if (!await SureAsync($"Change {name}?", $"For everyone with this role ({J.D(r, "users"):0} now). It will have: {(plain || body["capabilities"]!.AsArray().Count == 0 ? "no staff powers" : Staff.PowerList(J.Words(body, "capabilities")))}.", "Save role")) return;
                    await HubAsync(HttpMethod.Patch, $"/v1/admin/roles/{Seg(key)}", body);
                    Good("Role saved.");
                    await RefreshAsync();
                }, Bad, $"Save role {name}"),
                J.B(r, "builtin") ? null : Do("Delete role", $"{name} is removed.", HttpMethod.Delete, $"/v1/admin/roles/{Seg(key)}", () => new JsonObject(), "Role deleted.", danger: true, who: name))));
        }
        return Make.Card(Make.Row(name.Length > 0 ? name : key, $"{J.D(r, "users"):0} {(J.D(r, "users") == 1 ? "user" : "users")}. {(has.Count > 0 ? Staff.PowerList(has) : "No staff powers")}.", line: false), edit);
    }

    // ---- channels and brokers -----------------------------------------------------------

    private UIElement Channel(JsonObject c)
    {
        var (id, name, trail) = (J.L(c, "channel_id"), J.S(c, "name"), J.B(c, "trailing_allowed", true));
        var label = Make.Field("Name members see", J.S(c, "label"), width: 260);
        return Make.Card(Make.Row(name, $"{(J.B(c, "live") ? "✓ Live" : "Off")} · {J.S(c, "default_symbol")} · trailing stops {(trail ? "allowed" : "not allowed")}", line: false),
            May("channels.label") ? Make.Wrapped(label, Do("Save name", null, HttpMethod.Put, $"/v1/admin/channels/{id}", () => new JsonObject { ["label"] = label.Text.Trim() }, "Channel saved.", who: name)) : null,
            May("channels.trailing") ? Make.Wrapped(Do(trail ? "Stop trailing" : "Allow trailing", trail ? $"Members’ apps stop trailing stops on trades from {name}." : $"Members’ apps may trail stops on trades from {name}.", HttpMethod.Put, $"/v1/admin/channels/{id}/trailing", () => new JsonObject { ["trailing_allowed"] = !trail }, "Channel saved.", who: name)) : null);
    }

    private UIElement PlatformChannel(JsonObject c, string topic, List<(string Id, string Name)> brands)
    {
        var (id, name, on) = (J.L(c, "id"), J.S(c, "name"), J.B(c, "enabled"));
        var (n, s) = (Make.Field("Name", name, width: 240), Make.Field("Usual market", J.S(c, "default_symbol")));
        return Make.Card(Make.Row(name, $"{(topic.Length > 0 ? topic : id.ToString())} · {(J.S(c, "default_symbol") is { Length: > 0 } usual ? usual : "no usual market")} · {(on ? "✓ On" : "Off")}", line: false), Fold("Edit", Make.Stack(10, Make.Wrapped(n, s), Make.Wrapped(
            Do("Save channel", null, HttpMethod.Put, $"/v1/platform/channels/{id}", () => new JsonObject { ["name"] = Staff.Need(n.Text, "Name"), ["default_symbol"] = s.Text.Trim() }, "Channel saved.", who: name),
            Do(on ? "Turn off" : "Turn on", $"This changes whether every brand with this channel gets its signals.", HttpMethod.Put, $"/v1/platform/channels/{id}", () => new JsonObject { ["enabled"] = !on }, "Changed.", danger: on, who: name),
            Do("Remove channel", "It goes from every list, and nothing it posts is read or sent again. Its past signals are kept.", HttpMethod.Delete, $"/v1/platform/channels/{id}", null, "Channel removed.", danger: true, who: name)))),
            brands.Count > 0 ? Offer(id, name, brands) : null);
    }

    private UIElement Profile(JsonObject p) => Make.Card(Make.Row(J.S(p, "server"), $"{J.S(p, "broker")} · changed {Ms(J.L(p, "updated_ms"))}",
        Do("Delete", "Members can no longer use this profile to connect to this server.", HttpMethod.Delete, $"/v1/admin/native-profiles/{Seg(J.S(p, "server"))}?expected_updated_ms={J.L(p, "updated_ms")}", () => new JsonObject(), "Profile deleted.", danger: true, who: J.S(p, "server")), line: false));

    // ---- community ----------------------------------------------------------------------

    private void Timed(string path, string key, string words, Func<JsonObject?, UIElement> form)
    {
        var past = false;
        var holder = new StackPanel { Spacing = 10 };
        void Draw()
        {
            holder.Children.Clear();
            holder.Children.Add(Make.Wrapped(Make.Chip("Coming up", !past, () => { past = false; Draw(); }), Make.Chip($"Past {words}", past, () => { past = true; Draw(); })));
            holder.Children.Add(_list = Read($"the {words}", $"/v1/admin/{path}?past={(past ? "true" : "false")}", n => J.List(n, key) is { Count: > 0 } rows
                ? Make.Stack(10, rows.Select(r => (UIElement?)Fold($"{J.S(r, "title")} · {Ms(J.L(r, "starts_ms"))} · {Capital(J.S(r, "status"))}", form(r))).ToArray()) : Make.Text($"No {words} here.")));
        }
        _place.Children.Add(Fold($"Add {(path == "events" ? "an event" : "a call")}", form(null)));
        _place.Children.Add(holder);
        Draw();
    }

    private static TextBox Long(string header, string value)
    {
        var b = Make.Field(header, value.Replace("\r\n", "\r").Replace('\n', '\r'), width: 420);
        b.AcceptsReturn = true;
        b.TextWrapping = TextWrapping.Wrap;
        b.MinHeight = 90;
        return b;
    }

    private static string Lines(TextBox b) => b.Text.Replace("\r\n", "\n").Replace('\r', '\n');

    private UIElement LiveForm(JsonObject? c)
    {
        var (title, about) = (Make.Field("Call title", J.S(c, "title"), width: 320), Long("Description", J.S(c, "description")));
        var (starts, minutes, who) = (Make.Field("Starts", c is null ? "" : Staff.Time(J.L(c, "starts_ms")), hint: "2027-03-31 18:30"), Make.Field("Minutes", c is null ? "60" : J.D(c, "duration_min").ToString("0")), Make.Field("Trader’s user number", J.L(J.O(c, "educator"), "id") is > 0 and var e ? e.ToString() : ""));
        var (join, recording) = (Make.Field("Join link", J.S(c, "join_url"), width: 320), Make.Field("Recording link", J.S(c, "recording_url"), width: 320));
        var members = Tick("Members only", c is null || J.B(c, "members_only"));
        var status = c is null ? "scheduled" : J.S(c, "status");
        var path = $"/v1/admin/live-calls{(c is null ? "" : $"/{J.L(c, "id")}")}";
        return Make.Stack(10, title, about, Make.Wrapped(starts, minutes, who), join, recording, members, c is null ? null : Status(status, v => status = v), Make.Wrapped(
            Do("Save call", null, c is null ? HttpMethod.Post : HttpMethod.Patch, path, () => Staff.LiveCall(new Dictionary<string, string>
            {
                ["title"] = title.Text, ["description"] = Lines(about), ["starts"] = starts.Text, ["duration"] = minutes.Text, ["educator"] = who.Text, ["join"] = join.Text, ["recording"] = recording.Text, ["status"] = status,
            }, members.IsChecked == true, c is not null), "Call saved."),
            c is null ? null : Do("Delete call", "It is removed for everyone.", HttpMethod.Delete, path, () => new JsonObject(), "Call deleted.", danger: true, who: J.S(c, "title"))));
    }

    private static ComboBox Status(string now, Action<string> set) => Make.Pick("Status", new[] { ("scheduled", "Going ahead"), ("cancelled", "Cancelled") }, now, set);

    private void Events()
    {
        Loader? venues = null;
        UIElement Venue(JsonObject? v)
        {
            var (name, city, address, about, members) = (Make.Field("Hub name", J.S(v, "name")), Make.Field("City", J.S(v, "city")), Make.Field("Address", J.S(v, "address"), width: 320), Long("Description", J.S(v, "description")), Tick("Members only", v is null || J.B(v, "members_only")));
            var path = $"/v1/admin/hubs{(v is null ? "" : $"/{J.L(v, "id")}")}";
            Button Save(string words, Func<Task> go) => Make.Work(words, async () => { await go(); await venues!.ReloadAsync(); }, Bad);
            return Make.Stack(10, Make.Wrapped(name, city), address, about, members, Make.Wrapped(
                Save("Save hub", async () =>
                {
                    await HubAsync(v is null ? HttpMethod.Post : HttpMethod.Patch, path, new JsonObject { ["name"] = Staff.Need(name.Text, "Hub name"), ["city"] = city.Text.Trim(), ["address"] = address.Text.Trim(), ["description"] = Lines(about), ["members_only"] = members.IsChecked == true });
                    Good("Hub saved.");
                }),
                v is null ? null : Save("Delete hub", async () =>
                {
                    if (!await SureAsync($"Delete {J.S(v, "name")}?", "Its events stay, without a hub.", "Delete hub", danger: true)) return;
                    await HubAsync(HttpMethod.Delete, path, new JsonObject());
                    Good("Hub deleted.");
                })));
        }
        _place.Children.Add(venues = Read("the hubs", "/v1/admin/hubs", n => Make.Card(new UIElement?[] { Make.Heading("Hubs") }.Concat(J.List(n, "hubs").Select(v => (UIElement?)Fold($"{J.S(v, "name")} · {J.S(v, "city")} · number {J.L(v, "id")}", Venue(v)))).Append(Fold("Add a hub", Venue(null))).ToArray())));
        _place.Children.Add(Make.Heading("Events"));
        Timed("events", "events", "events", EventForm);
    }

    private UIElement EventForm(JsonObject? e)
    {
        var (title, about) = (Make.Field("Event title", J.S(e, "title"), width: 320), Long("Description", J.S(e, "description")));
        var kind = J.S(e, "kind") == "online" ? "online" : "in_person";
        var where = Make.Pick("Where it happens", new[] { ("in_person", "In person"), ("online", "Online") }, kind, v => kind = v);
        var (hub, room, join) = (Make.Field("Hub number", J.L(J.O(e, "hub"), "id") is > 0 and var h ? h.ToString() : "", hint: "None"), Make.Field("Room or address", J.S(e, "location"), width: 240), Make.Field("Join link (online)", J.S(e, "join_url"), hint: "https://", width: 320));
        var (starts, ends) = (Make.Field("Starts", e is null ? "" : Staff.Time(J.L(e, "starts_ms")), hint: "2027-03-31 18:30"), Make.Field("Ends", e is null ? "" : Staff.Time(J.L(e, "ends_ms")), hint: "2027-03-31 20:00"));
        var (places, cut) = (Make.Field("Places", J.D(e, "capacity") is > 0 and var p ? p.ToString("0") : "", hint: "No limit"), Make.Field("Bookings close (hours before)", J.N(e, "cutoff_min") is { } m ? OrderDraft.Plain(m / 60) : "", hint: "At the end"));
        var (members, series) = (Tick("Members only", e is null || J.B(e, "members_only")), Tick("This and later dates in the series", false));
        var status = e is null ? "scheduled" : J.S(e, "status");
        var every = "";
        var dates = Make.Field("How many dates, with the first", "4", width: 220);
        dates.Visibility = Visibility.Collapsed;
        var repeats = Make.Pick("Repeats", new[] { ("", "Once only"), ("week", "Every week"), ("month", "Every month") }, "", v => { every = v; dates.Visibility = v.Length > 0 ? Visibility.Visible : Visibility.Collapsed; });
        var path = $"/v1/admin/events{(e is null ? "" : $"/{J.L(e, "id")}")}";
        return Make.Stack(10, title, about, where, Make.Wrapped(hub, room), join, Make.Wrapped(starts, ends, places, cut), members, e is null ? Make.Wrapped(repeats, dates) : Status(status, v => status = v),
            J.N(e, "series_id") is not null ? series : null, Make.Wrapped(
                Do("Save event", null, e is null ? HttpMethod.Post : HttpMethod.Patch, path, () => Repeating(new Dictionary<string, string>
                {
                    ["title"] = title.Text, ["description"] = Lines(about), ["kind"] = kind, ["location"] = room.Text.Trim(), ["hub"] = hub.Text, ["join"] = join.Text, ["starts"] = starts.Text, ["ends"] = ends.Text, ["capacity"] = places.Text, ["cutoff"] = cut.Text, ["status"] = status,
                }, members.IsChecked == true, e is not null, series.IsChecked == true, every, dates.Text), "Event saved."),
                e is null ? null : Do("Delete event", "It is removed for everyone, with its bookings.", HttpMethod.Delete, path, () => new JsonObject(), "Event deleted.", danger: true, who: J.S(e, "title"))),
            e is null ? null : Attendees(J.L(e, "id"), $"{J.D(e, "going"):0} booked, {J.D(e, "waiting"):0} waiting"),
            e is null ? null : Make.Wrapped(Report("Save the list as CSV", () => $"/v1/admin/events/{J.L(e, "id")}/attendees.csv", () => $"event-{J.L(e, "id")}-attendees", $"Save who is coming to {J.S(e, "title")} as CSV")));
    }

    private UIElement Attendees(long id, string words)
    {
        var fold = Fold($"Who is coming: {words}", new Border());
        Loader? all = null;
        fold.Expanding += (_, _) =>
        {
            if (fold.Content is not Border) return;
            fold.Content = all = Read("who is coming", $"/v1/admin/events/{id}/rsvps", n =>
            {
                var rows = J.List(n, "attendees");
                var message = Long("Message them", "");
                var to = "booked";
                return Make.Stack(8, Make.Stack(0, rows.Count == 0 ? new UIElement?[] { Make.Text("Nobody yet.") } : rows.Select(a =>
                {
                    var here = J.B(a, "attended");
                    var name = J.S(a, "name") is { Length: > 0 } x ? x : $"User {J.L(a, "user_id")}";
                    var waits = J.S(a, "state") == "waiting";
                    return (UIElement?)Make.Row(name, waits ? $"Waiting, number {J.D(a, "position"):0}" : here ? "✓ Checked in" : "Booked", waits ? null : Make.Work(here ? "Undo check-in" : "Check in", async () =>
                    {
                        await HubAsync(HttpMethod.Post, $"/v1/admin/events/{id}/check-in", new JsonObject { ["user_id"] = J.L(a, "user_id"), ["attended"] = !here });
                        await all!.ReloadAsync();
                    }, Bad, $"{(here ? "Undo check-in" : "Check in")} {name}"));
                }).ToArray()), rows.Count == 0 ? null : Make.Stack(8, message, Make.Wrapped(Make.Pick("To", new[] { ("booked", "People with a place"), ("waiting", "The waiting list"), ("everyone", "Everyone") }, to, v => to = v), Make.Work("Send", async () =>
                {
                    var text = Staff.Need(Lines(message), "The message");
                    if (!await SureAsync("Send this message?", text, "Send")) return;
                    var sent = await HubAsync(HttpMethod.Post, $"/v1/admin/events/{id}/message", new JsonObject { ["text"] = text, ["to"] = to });
                    message.Text = "";
                    Good($"Sent to {J.D(sent, "recipients"):0}.");
                }, Bad, "Send the message"))));
            });
        };
        return fold;
    }

    private UIElement TraderForm(JsonObject t)
    {
        var (head, bio, best, notes) = (Make.Field("Headline", J.S(t, "headline"), width: 320), Long("Biography", J.S(t, "bio")), Make.Field("Specialities", string.Join(", ", J.Words(t, "specialities")), hint: "Commas between", width: 320), Long("Learning notes", J.S(t, "learning_notes")));
        var steps = Steps(t);
        var path = $"/v1/admin/traders/{J.L(t, "id")}";
        return Fold(J.S(t, "name"), Make.Stack(10, Face(t, path), head, bio, best, notes, steps, Make.Wrapped(Do("Save profile", null, HttpMethod.Patch, path, () => new JsonObject
        {
            ["headline"] = head.Text.Trim(), ["bio"] = Lines(bio), ["specialities"] = new JsonArray(best.Text.Split(',').Select(x => x.Trim()).Where(x => x.Length > 0).Select(x => (JsonNode?)JsonValue.Create(x)).ToArray()), ["learning_notes"] = Lines(notes), ["path"] = Array(steps.Read((n, v, _) => StaffForms.Step(n, v[0], v[1], v[2], v[3], v[4]))),
        }, "Profile saved.", who: J.S(t, "name")))));
    }

    private void Training()
    {
        if (May("users.view")) _place.Children.Add(_list = Read("the training holds", "/v1/admin/training/risk-reviews", n => Make.Card(Make.Text($"{J.D(n, "cleared_learners"):0} cleared, {J.D(n, "hold_learners"):0} held."), Make.Stack(0, J.List(n, "holds").Select(h =>
        {
            var id = J.L(h, "user_id");
            var who = J.S(h, "name") is { Length: > 0 } x ? x : J.S(h, "email") is { Length: > 0 } y ? y : $"User {id}";
            return (UIElement?)Make.Row(who, string.Join(", ", J.Words(h, "reasons")), Do("Clear the hold", $"Only once you have spoken with {who} and are sure they are safe to go on.", HttpMethod.Post, $"/v1/admin/training/risk-reviews/{id}/clear", () => new JsonObject(), "Hold cleared.", danger: true, who: who));
        }).ToArray()))));
        Courses();
    }

    // ---- the brand and the platform ----------------------------------------------------------

    private void Branding() => _place.Children.Add(_list = Read("the brand", "/v1/me/capabilities", me =>
    {
        var t = _acting ?? J.O(me, "tenant");
        var owner = J.B(me, "owner");
        var (name, accent) = (Make.Field("Brand name", J.S(t, "name"), width: 260), Make.Field("Accent colour", J.S(t, "accent"), hint: "#d9a441"));
        var open = J.S(t, "registration");
        var on = J.O(t, "switches");
        var ticks = Staff.BrandSwitches.Select(k => (Key: k, Box: Tick(Staff.SwitchWords(k), J.B(on, k)))).ToList();
        return Make.Card(Make.Wrapped(name, accent, Make.Pick("New members", new[] { ("open", "Anyone can sign up"), ("closed", "Only staff add them") }, open, v => open = v)),
            owner ? Make.Stack(6, Make.Text("What members can use", "KRowTitle"), Make.Wrapped(ticks.Select(x => (UIElement?)x.Box).ToArray())) : null,
            Logo(t), Make.Wrapped(Make.Work("Save branding", async () =>
            {
                if (!System.Text.RegularExpressions.Regex.IsMatch(accent.Text.Trim(), "^#[0-9a-fA-F]{6}$")) throw new InvalidOperationException("Accent colour: # and six letters or numbers, as #d9a441.");
                var body = new JsonObject { ["name"] = Staff.Need(name.Text, "Brand name"), ["accent"] = accent.Text.Trim(), ["registration"] = open };
                if (owner) { var s = new JsonObject(); foreach (var (k, b) in ticks) s[k] = b.IsChecked == true; body["switches"] = s; }
                if (!await SureAsync("Save branding?", $"Every member of {name.Text.Trim()} sees this.", "Save branding")) return;
                await HubAsync(HttpMethod.Patch, "/v1/admin/branding", body);
                Good("Brand saved.");
                if (_acting is null) DesktopSession.Member.Reload(); else await BrandsAsync();
                await RefreshAsync();
            }, Bad, primary: true)));
    }));

    private void Brands()
    {
        var (id, name, accent) = (Make.Field("Brand ID", ""), Make.Field("Brand name", ""), Make.Field("Accent colour", "#d9a441"));
        _place.Children.Add(Fold("Create a brand", Make.Stack(10, Make.Wrapped(id, name, accent), Make.Wrapped(Do("Create brand", null, HttpMethod.Post, "/v1/platform/tenants", () => new JsonObject { ["id"] = Staff.Need(id.Text, "Brand ID"), ["name"] = Staff.Need(name.Text, "Brand name"), ["accent"] = accent.Text.Trim() }, "Brand created.")))));
        List("the brands", "/v1/platform/tenants", "tenants", "No brands yet.", row =>
        {
            var t = J.O(row, "tenant");
            var (key, on) = (J.S(t, "id"), J.S(t, "status") == "active");
            var (n, e, made) = (Make.Field("Owner’s name", ""), Make.Field("Owner’s email", ""), new ContentControl());
            return Make.Card(Make.Row($"{J.S(t, "name")} · {key}", $"{(on ? "✓ Active" : "Suspended")} · {(J.List(row, "channels") is { Count: > 0 } c ? string.Join(", ", c.Select(x => J.S(x, "name"))) : "no channels")}", J.B(t, "platform") ? null
                    : Do(on ? "Suspend brand" : "Activate brand", on ? "None of its members can sign in or get signals." : "Its members can sign in and get signals again.", HttpMethod.Patch, $"/v1/platform/tenants/{Seg(key)}", () => new JsonObject { ["status"] = on ? "suspended" : "active" }, "Brand changed.", danger: on, who: J.S(t, "name")), line: false),
                Fold("Appoint an owner", Make.Stack(10, Make.Wrapped(n, e), Make.Wrapped(Make.Work("Create owner", async () =>
                {
                    made.Content = Once(await HubAsync(HttpMethod.Post, $"/v1/platform/tenants/{Seg(key)}/users", new JsonObject { ["name"] = Staff.Need(n.Text, "Name"), ["email"] = Staff.Need(e.Text, "Email"), ["role"] = "owner" }));
                    Good("Owner created.");
                }, Bad, $"Create an owner for {J.S(t, "name")}")), made)), Addresses(key, J.S(t, "name")));
        });
    }

    private void Audit(string path, long? before, bool all) => _place.Children.Add(_list = Read("the log", $"{path}?limit=100{(before is { } b ? $"&before={b}" : "")}", n =>
    {
        var rows = J.List(n, "audit");
        void Page(long? to) { _place.Children.RemoveAt(_place.Children.Count - 1); Audit(path, to, all); }
        return Make.Card(Make.Wrapped(Make.Button("Newest", () => Page(null), enabled: before is not null), Make.Button("Older", () => Page(J.L(rows[^1], "id")), enabled: rows.Count == 100)),
            rows.Count == 0 ? Make.Text("Nothing here yet.") : Make.Stack(0, rows.Select(a => (UIElement?)Make.Row($"{J.S(a, "action")} {J.S(a, "target")}".Trim(), $"{Ms(J.L(a, "at_ms"))} · {(J.N(a, "actor") is { } who ? $"User {who:0}" : "System")}{(all ? $" · {J.S(a, "tenant_id")}" : "")}")).ToArray()));
    }));
}

/// <summary>Whether the platform works: services, speed, members' connections, and the anonymous totals. Names stay hidden until they are asked for.</summary>
internal sealed partial class MonitorPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private readonly List<Loader> _live = new();
    private int _hours = 24, _days = 30;
    private string _source = "trade", _find = "", _drawn = "";
    private bool _hide = true;

    public MonitorPage() : base("Service health, speed and connections. Looked at again every 15 seconds.", every: 15)
    {
        if (NeedsSignIn("Sign in with a staff account to see this.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_place);
    }

    private static string Powers => string.Join(",", DesktopSession.Member.Capabilities.Order());
    private static bool May(string power) => DesktopSession.Member.Capabilities.Contains(power);
    private static string Num(double v, string shape = "0.##") => v.ToString(shape, System.Globalization.CultureInfo.InvariantCulture);
    private static long Now => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

    protected override void Live() { if (SignedIn && _drawn != Powers) Draw(); }
    protected override void Again() { foreach (var l in _live) _ = l.ReloadAsync(); }

    private void Add(Loader l) { _live.Add(l); _place.Children.Add(l); }

    private void Draw()
    {
        _drawn = Powers;
        _live.Clear();
        _place.Children.Clear();
        if (!May("channels.manage") && !May("tenants.manage") && !May("audit.view_all")) { _place.Children.Add(Make.Text("Your role cannot see this.")); return; }
        _place.Children.Add(Make.Wrapped(new[] { (1, "1 hour"), (6, "6 hours"), (24, "24 hours"), (168, "7 days") }.Select(w => (UIElement?)Make.Chip(w.Item2, _hours == w.Item1, () => { _hours = w.Item1; Draw(); }, $"The last {w.Item2}"))
            .Append(Make.Chip("Hide names and numbers", _hide, () => { _hide = !_hide; Draw(); })).Append(Make.Button("Open traces", () => Open(Hub.Base + "/telemetry/"), "Open traces in your browser")).ToArray()));
        if (May("channels.manage"))
        {
            Add(new Loader("the services", async () =>
            {
                var services = J.List(await HubAsync(HttpMethod.Get, "/v1/platform/status"), "services");
                JsonObject? sent = null;
                if (May("users.view")) try { sent = await HubAsync(HttpMethod.Get, "/v1/admin/telemetry/status") as JsonObject; } catch (HubError) { /* Said as not known. */ }
                return Make.Card(Make.Heading("Services"), Make.Text(Staff.Health(services, sent), "KRowTitle"), Make.Stack(0, services.Select(s =>
                    (UIElement?)Make.Row(Staff.Service(J.S(s, "service")), $"{J.S(s, "detail")} Seen {Staff.Ago(J.L(s, "seen_ms"), Now)}.{(!J.B(s, "up") && J.L(s, "down_since_ms") is > 0 and var d ? $" Down since {Ms(d)}." : "")}".Trim(), Make.Text(J.B(s, "up") ? "✓ Working" : "✕ Not working", "KRowTitle"))).ToArray()),
                    sent is null ? null : Make.Figures(("Trace spans sent", Num(J.D(sent, "sent_spans"), "#,0"), null), ("Batches failed", Num(J.D(sent, "failed_batches")), null)), J.S(sent, "last_error") is { Length: > 0 } e ? Make.Text("▲ " + e, "KReason") : null);
            }));
            Add(Loader.Hub("the speed", $"/v1/platform/speed?hours={_hours}", n => Make.Card(Make.Heading("Speed"), J.List(n, "summaries") is { Count: > 0 } all
                ? Make.Stack(0, all.Select(s => (UIElement?)Make.Row($"{J.S(s, "kind").Replace('_', ' ')} · {J.S(s, "who")}", $"{J.D(s, "count"):0} times", Make.Text($"Half within {J.D(s, "p50_ms"):0} ms, 95% within {J.D(s, "p95_ms"):0} ms, longest {J.D(s, "max_ms"):0} ms"))).ToArray()) : Make.Text("Nothing was measured in this time."))));
        }
        Add(new Loader("the totals", async () =>
        {
            async Task<string> Count(string power, string path, string key) { if (!May(power)) return "—"; try { return J.List(await HubAsync(HttpMethod.Get, path), key).Count.ToString(); } catch (HubError) { return "—"; } }
            return Make.Card(Make.Heading("How many"), Make.Figures(("Brands", await Count("tenants.manage", "/v1/platform/tenants", "tenants"), null), ("Channels", await Count("channels.manage", "/v1/platform/channels", "channels"), null),
                ("Users", await Count("users.view", "/v1/admin/users?q=", "users"), null), ("MT5 accounts", await Count("accounts.view", "/v1/admin/accounts", "accounts"), null)));
        }));
        if (!May("audit.view_all")) return;
        var find = Make.Field("Search connections", _find, v => _find = v, "Name, brand, number or error", 280);
        Loader? lines = null;
        find.KeyDown += (_, e) => { if (e.Key == global::Windows.System.VirtualKey.Enter) { e.Handled = true; _ = lines!.ReloadAsync(); } };
        _place.Children.Add(Make.Wrapped(find, Make.Button("Search", () => _ = lines!.ReloadAsync(), "Search connections")));
        Add(lines = new Loader("the connections", async () => Connections(await HubAsync(HttpMethod.Get, $"/v1/platform/diagnostics?hours={_hours}&limit=80&anonymize={(_hide ? "true" : "false")}{(_find.Trim().Length > 0 ? $"&q={Uri.EscapeDataString(_find.Trim())}" : "")}"))));
        _place.Children.Add(Make.Wrapped(new[] { (7, "7 days"), (30, "30 days"), (90, "90 days"), (0, "All time") }.Select(w => (UIElement?)Make.Chip(w.Item2, _days == w.Item1, () => { _days = w.Item1; Draw(); }, $"Results over {w.Item2}"))
            .Append(Make.Chip("Broker trades", _source == "trade", () => { _source = "trade"; Draw(); })).Append(Make.Chip("All journal", _source == "all", () => { _source = "all"; Draw(); })).ToArray()));
        Add(Loader.Hub("the anonymous results", $"/v1/platform/performance?days={_days}&source={_source}", Results));
    }

    private UIElement Connections(JsonNode? n)
    {
        var s = J.O(n, "summary");
        string Who(JsonObject o) => J.S(o, "user_name") is { Length: > 0 } x ? x : J.S(o, "user_email") is { Length: > 0 } y ? y : $"User {J.L(o, "user_id")}";
        return Make.Card(Make.Heading("MT5 connections"), Make.Figures(("Login errors", Num(J.D(s, "mt5_login_errors")), null), ("Lines dropped", Num(J.D(s, "broker_disconnects")), null), ("Sign-ins ended", Num(J.D(s, "revoked_sessions")), null),
                ("Orders refused", Num(J.D(s, "order_refusals")), null), ("Trading now", Num(J.D(s, "active_leases")), null)),
            Make.Stack(0, J.List(n, "accounts").Select(a =>
            {
                var state = J.S(a, "session_state") == "revoked" ? "✕ Sign-in ended" : J.D(a, "login_errors_window") is > 0 and var bad ? $"✕ {bad:0} login errors" : J.B(a, "lease_live") ? "✓ Trading now" : J.S(a, "session_state") is { Length: > 0 } x ? char.ToUpperInvariant(x[0]) + x[1..] : "—";
                var login = _hide ? J.S(a, "login_masked") is { Length: > 0 } m ? m : "••••" : J.L(a, "login").ToString();
                return (UIElement?)Make.Row($"{Who(a)} ({J.S(a, "tenant_id")}) · {login} · {J.S(a, "server")}", $"{J.S(a, "diagnosis")}{(J.S(a, "last_device") is { Length: > 0 } d ? $" · {d}" : "")}{(J.S(a, "app_version") is { Length: > 0 } v ? $" v{v}" : "")}{(J.D(a, "drops_window") > 0 ? $" · dropped {J.D(a, "drops_window"):0} times" : "")}", Make.Text(state, "KRowTitle"));
            }).ToArray()),
            new Expander
            {
                Header = $"What went wrong ({J.List(n, "incidents").Count})", HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Content = Make.Stack(0, J.List(n, "incidents").Take(50).Select(i => (UIElement?)Make.Row($"{Staff.Cause(J.S(i, "category"))} · {Who(i)} ({J.S(i, "tenant_id")})", $"{Staff.Ago(J.L(i, "at_ms"), Now)} · {J.S(i, "message")}{(J.S(i, "device_model") is { Length: > 0 } d ? $" · {d}" : "")}",
                    J.S(i, "trace_id") is { Length: > 0 } t ? Make.Button("Trace", () => Open($"{Hub.Base}/telemetry/trace/{Uri.EscapeDataString(t)}"), "Open its trace in your browser") : null)).ToArray()),
            });
    }

    private UIElement Results(JsonNode? n)
    {
        var (s, p) = (J.O(n, "summary"), J.O(n, "privacy"));
        string Usd(string key, double sign = 1) => Money.Format(J.D(s, key) * sign, "USD", signed: true);
        var words = $"{DesktopSession.Brand.Name} anonymous results ({(_days == 0 ? "all time" : $"last {_days} days")}): {J.D(s, "trades"):#,0} closed trades over {J.D(s, "total_lots"):0.00} lots, {J.D(s, "win_rate_pct"):0.0}% won, profit factor {J.D(s, "profit_factor"):0.00}. Won {Usd("total_won_usd")}, lost {Usd("total_lost_usd", -1)}, net {Usd("net_pnl_usd")} in US dollars. At an equal 0.10 lots each: {Usd("equal_weight_0_10_lot_net_usd")}. From members who share anonymously; they can stop at any time. Past results do not promise future ones.";
        return Make.Card(Make.Heading("Anonymous results"), Make.Text($"{J.D(p, "contributing_traders"):0} traders counted. {J.D(p, "opted_in_users"):0} share, {J.D(p, "opted_out_users"):0} do not.", "KReason"),
            Make.Figures(("Won", Usd("total_won_usd"), null), ("Lost", Usd("total_lost_usd", -1), null), ("Net", Usd("net_pnl_usd"), Make.ResultColour(this, J.D(s, "net_pnl_usd"))), ("Trades won", $"{J.D(s, "win_rate_pct"):0.0}%", null), ("Profit factor", Num(J.D(s, "profit_factor"), "0.00"), null),
                ("Lots", $"{J.D(s, "total_lots"):0.00}, {J.D(s, "avg_lot_size"):0.00} each", null), ("At 0.10 lots each", Usd("equal_weight_0_10_lot_net_usd"), null), ("At 1.00 lot each", Usd("equal_weight_1_00_lot_net_usd"), null), ("Average R", J.D(s, "r_tracked_trades") > 0 ? $"{J.D(s, "avg_r"):+0.00;−0.00;0} R" : "—", null)),
            Table("By account currency", J.List(n, "by_currency"), c => ($"{J.S(c, "currency")} · {J.D(c, "trades"):0} trades, {J.D(c, "win_rate_pct"):0.0}% won", $"{Money.Format(J.D(c, "net_pnl"), J.S(c, "currency"), signed: true)} over {J.D(c, "total_lots"):0.00} lots")),
            Table("By market", J.List(n, "by_symbol").Take(10).ToList(), c => ($"{J.S(c, "symbol")} · {J.D(c, "trades"):0} trades, {J.D(c, "win_rate_pct"):0.0}% won", $"{Money.Format(J.D(c, "net_pnl_usd"), "USD", signed: true)} over {J.D(c, "total_lots"):0.00} lots")),
            Make.Wrapped(Make.Button("Copy a summary", () => { Clipping.Copy(words); Say("Copied."); })), J.S(p, "fx_rates_note") is { Length: > 0 } note ? Make.Text(note, "KReason") : null);
    }

    private static UIElement? Table(string title, List<JsonObject> rows, Func<JsonObject, (string, string)> row) => rows.Count == 0 ? null : new Expander
    {
        Header = title, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = Make.Stack(0, rows.Select(r => { var (a, b) = row(r); return (UIElement?)Make.Row(a, "", Make.Text(b)); }).ToArray()),
    };
}
