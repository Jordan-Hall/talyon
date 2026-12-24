using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The longer staff jobs: pictures, reports, courses, the Telegram bot, partners, web addresses, and acting for another brand.</summary>
internal sealed partial class AdminPage
{
    // ---- whose brand ----------------------------------------------------------------------

    private readonly StackPanel _whose = new() { Spacing = 6 };
    /// <summary>The other brand being changed; null for the member's own.</summary>
    private JsonObject? _acting;
    private long _member;
    private Func<Task>? _brands;

    private static long Me => Account.Auth.State is HubAuthState.SignedIn s ? s.UserId : 0;
    private Task BrandsAsync() => _brands?.Invoke() ?? Task.CompletedTask;

    /// <summary>Only the brand's own admin is asked for another brand. The platform's lists never are.</summary>
    private string? For(string path) => _acting is not null && path.StartsWith("/v1/admin/", StringComparison.Ordinal) ? J.S(_acting, "id") : null;

    private new Task<JsonNode?> HubAsync(HttpMethod method, string path, JsonNode? body = null) => Hub.AskAsync(method, path, body, For(path));

    private Loader Read(string what, string path, Func<JsonNode?, UIElement?> show) => new(what, async () => show(await HubAsync(HttpMethod.Get, path)));

    /// <summary>Asks first, and says whose brand it is when it is not the member’s own.</summary>
    private Task<bool> SureAsync(string title, string body, string yes, bool danger = false) =>
        Make.AskAsync(XamlRoot, title, _acting is null ? body : $"For {J.S(_acting, "name")}, not your own brand. {body}", yes, danger: danger);

    /// <summary>Whose brand this is. Someone from the platform may choose another.</summary>
    private void Whose()
    {
        _member = Me;
        _acting = null;
        _brands = null;
        _whose.Children.Clear();
        _whose.Visibility = Visibility.Collapsed;
        var said = Make.Text("");
        said.Visibility = Visibility.Collapsed;
        var all = new Loader("the brands you may act for", async () =>
        {
            var me = await Hub.AskAsync(HttpMethod.Get, "/v1/me/capabilities");
            if (!J.B(me, "acts_on_other_brands")) return null;
            var own = J.O(me, "tenant");
            var others = J.List(await Hub.AskAsync(HttpMethod.Get, "/v1/platform/tenants"), "tenants").Select(r => J.O(r, "tenant")).OfType<JsonObject>().Where(t => J.S(t, "id") != J.S(own, "id")).ToList();
            // The brand being changed is read again after its name or features are.
            if (_acting is not null) _acting = others.FirstOrDefault(t => J.S(t, "id") == J.S(_acting, "id")) ?? _acting;
            if (others.Count == 0) return null;
            _whose.Visibility = Visibility.Visible;
            return Make.Pick("Brand to manage", others.Select(t => (J.S(t, "id"), J.S(t, "name"))).Prepend(("", $"{J.S(own, "name")} (yours)")), _acting is null ? "" : J.S(_acting, "id"), id =>
            {
                _acting = others.FirstOrDefault(t => J.S(t, "id") == id);
                said.Text = _acting is null ? "" : $"▲ You are changing {J.S(_acting, "name")}, not your own brand.";
                said.Visibility = _acting is null ? Visibility.Collapsed : Visibility.Visible;
                Say("");
                Menu();
            }, 260);
        });
        _brands = all.ReloadAsync;
        // Out of sight until there is another brand, so it does not load itself.
        _ = all.ReloadAsync();
        _whose.Children.Add(all);
        _whose.Children.Add(said);
    }

    // ---- a list the form adds to -------------------------------------------------------------

    private sealed record Blank(string Header, string Hint = "", double Width = 220, bool Long = false, (string Key, string Words)[]? Choices = null);

    /// <summary>Several of the same small form, in an order: steps, lessons or groups.</summary>
    private sealed partial class Several : UserControl
    {
        private sealed record Part(StackPanel Row, TextBlock Title, List<Func<string>> Values, JsonObject? Was, List<Button> Buttons);

        private readonly StackPanel _rows = new() { Spacing = 12 };
        private readonly List<Part> _parts = new();
        private readonly string _what;
        private readonly Blank[] _blanks;
        private readonly Button _add;
        private readonly int _most;

        public Several(string what, int most, Blank[] blanks, IEnumerable<(string[] Values, JsonObject? Was)> now)
        {
            (_what, _most, _blanks) = (what, most, blanks);
            _add = Make.Button($"Add a {what.ToLowerInvariant()}", () => { Add(new string[blanks.Length], null); Renumber(); });
            foreach (var (values, was) in now) Add(values, was);
            Renumber();
            Content = Make.Stack(10, _rows, Make.Wrapped(_add));
        }

        public int Count => _parts.Count;

        public List<JsonObject> Read(Func<int, string[], JsonObject?, JsonObject> make) => _parts.Select((p, i) => make(i + 1, p.Values.Select(v => v()).ToArray(), p.Was)).ToList();

        private void Add(string[] values, JsonObject? was)
        {
            var gets = new List<Func<string>>();
            List<UIElement?> small = new(), large = new();
            for (var i = 0; i < _blanks.Length; i++)
            {
                var b = _blanks[i];
                var v = values[i] ?? "";
                if (b.Choices is { } choices)
                {
                    var chosen = choices.Any(c => c.Key == v) ? v : choices[0].Key;
                    small.Add(Make.Pick(b.Header, choices, chosen, k => chosen = k));
                    gets.Add(() => chosen);
                }
                else if (b.Long) { var box = Long(b.Header, v); large.Add(box); gets.Add(() => Lines(box)); }
                else { var box = Make.Field(b.Header, v, hint: b.Hint, width: b.Width); small.Add(box); gets.Add(() => box.Text); }
            }
            var title = Make.Text("", "KRowTitle");
            Part? part = null;
            void Move(int by)
            {
                var (from, to) = (_parts.IndexOf(part!), _parts.IndexOf(part!) + by);
                if (to < 0 || to >= _parts.Count) return;
                _parts.RemoveAt(from); _parts.Insert(to, part!);
                _rows.Children.RemoveAt(from); _rows.Children.Insert(to, part!.Row);
                Renumber();
            }
            var buttons = new List<Button> { Make.Button("↑ Earlier", () => Move(-1)), Make.Button("↓ Later", () => Move(1)), Make.Button("Remove", () => { _rows.Children.Remove(part!.Row); _parts.Remove(part); Renumber(); }) };
            var row = Make.Stack(8, title, Make.Wrapped(small.ToArray()), large.Count > 0 ? Make.Stack(8, large.ToArray()) : null, Make.Wrapped(buttons.Select(b => (UIElement?)b).ToArray()));
            _parts.Add(part = new Part(row, title, gets, was, buttons));
            _rows.Children.Add(row);
        }

        private void Renumber()
        {
            for (var i = 0; i < _parts.Count; i++)
            {
                var name = $"{_what} {i + 1}";
                _parts[i].Title.Text = name;
                var b = _parts[i].Buttons;
                (b[0].IsEnabled, b[1].IsEnabled) = (i > 0, i < _parts.Count - 1);
                AutomationProperties.SetName(b[0], $"Move {name} earlier");
                AutomationProperties.SetName(b[1], $"Move {name} later");
                AutomationProperties.SetName(b[2], $"Remove {name}");
            }
            _add.IsEnabled = _parts.Count < _most;
        }
    }

    private static JsonArray Array(IEnumerable<JsonObject> all) => new(all.Select(o => (JsonNode?)o).ToArray());

    // ---- pictures and reports -----------------------------------------------------------------

    private Button PictureButton(string words, string ask, string path, int most, string done, string name) => Make.Work(words, async () =>
    {
        if (await Files.PickAsync(".png", ".jpg", ".jpeg", ".webp") is not { } file) return;
        var type = StaffForms.PictureType(file) ?? throw new InvalidOperationException("Choose a PNG, JPEG or WebP picture.");
        StaffForms.PictureFits(new FileInfo(file).Length, most);
        if (!await SureAsync($"{words}?", $"{Path.GetFileName(file)}. {ask}", words)) return;
        await Hub.SendPictureAsync(path, await File.ReadAllBytesAsync(file), type, HttpMethod.Put, For(path));
        Good(done);
        await RefreshAsync();
    }, Bad, name);

    private UIElement Logo(JsonObject? t)
    {
        var (id, name) = (J.S(t, "id"), J.S(t, "name"));
        return Make.Stack(6, Make.Text("Logo", "KRowTitle"), J.B(t, "has_logo") ? new Picture($"/v1/tenants/{Seg(id)}/logo", $"The logo of {name}", 120) : Make.Text("None yet. The brand’s name is shown instead.", "KReason"),
            Make.Text("PNG, JPEG or WebP, up to 256 KB.", "KReason"),
            Make.Wrapped(PictureButton("Change the logo", $"Every member of {name} sees it.", "/v1/admin/branding/logo", 256 * 1024, "Logo changed.", $"Change the logo of {(name.Length > 0 ? name : id)}")));
    }

    private UIElement Face(JsonObject t, string path)
    {
        var (name, at) = (J.S(t, "name"), J.S(t, "avatar_url"));
        return Make.Stack(6, at.Length == 0 ? Make.Text("No picture yet.", "KReason") : _acting is null ? new Picture(at, $"The picture of {name}", 96) : Make.Text("✓ Has a picture.", "KReason"),
            Make.Wrapped(PictureButton(at.Length == 0 ? "Add a picture" : "Change the picture", $"Members see it on {name}’s profile.", $"{path}/avatar", 512 * 1024, "Picture changed.", $"Change the picture of {name}"),
                at.Length == 0 ? null : Do("Remove the picture", $"{name}’s profile has no picture until one is added.", HttpMethod.Delete, $"{path}/avatar", null, "Picture removed.", danger: true, who: name)));
    }

    /// <summary>A report as a file for a spreadsheet.</summary>
    private Button Report(string words, Func<string> path, Func<string> file, string name) => Make.Work(words, async () =>
    {
        var from = path();
        var text = await Hub.TextAsync(from, For(from));
        if (await Files.SaveAsync(file(), "Table", ".csv") is not { } to) return;
        await File.WriteAllTextAsync(to, text, new UTF8Encoding(true));
        Good("Saved.");
    }, Bad, name);

    private void Usage()
    {
        var month = Make.Field("Month", StaffForms.LastMonth(DateTimeOffset.UtcNow), hint: "2027-03", width: 140);
        _place.Children.Add(Fold("Order-flow use", Make.Stack(8, Make.Text("Who used order flow in a month, as the exchanges ask for it.", "KReason"),
            Make.Wrapped(month, Report("Save as CSV", () => $"/v1/admin/orderflow/usage?month={StaffForms.Month(month.Text)}", () => $"orderflow-usage-{month.Text.Trim()}", "Save order-flow use as CSV")))));
    }

    // ---- events and traders -----------------------------------------------------------------------

    private static JsonObject Repeating(Dictionary<string, string> f, bool members, bool edit, bool series, string every, string dates)
    {
        var o = Staff.Event(f, members, edit, series);
        if (!edit && StaffForms.Repeat(o["starts_ms"]!.GetValue<long>(), every, dates, TimeZoneInfo.Local) is { } repeat) o["repeat"] = repeat;
        return o;
    }

    private static Several Steps(JsonObject t) => new("Learning step", StaffForms.MostSteps, new Blank[]
    {
        new("Kind", Choices: new[] { ("note", "Note"), ("course", "Course"), ("lesson", "Lesson"), ("link", "Link") }), new("Title"), new("Link", "https://", 260), new("Course ID", "None"), new("Note", Long: true),
    }, J.List(t, "path").Select(s => (new[] { J.S(s, "kind"), J.S(s, "title"), J.S(s, "url"), J.S(s, "course_id"), J.S(s, "note") }, (JsonObject?)s)));

    // ---- courses -----------------------------------------------------------------------------------

    private void Courses()
    {
        Loader? all = null;
        UIElement Form(JsonObject? c)
        {
            var id = Make.Field("Course ID", J.S(c, "id") is { Length: > 0 } x ? x["custom:".Length..] : "", hint: "london-gold", width: 200);
            id.IsEnabled = c is null;
            var (title, summary) = (Make.Field("Course title", J.S(c, "title"), width: 320), Make.Field("Summary", J.S(c, "subtitle"), hint: "Shown in the list of courses", width: 320));
            var lessons = new Several("Lesson", 60, new Blank[] { new("Title", Width: 280), new("Minutes", "5", 90), new("Summary", Width: 280), new("Video link", "https://", 280), new("What it teaches", Long: true) },
                J.List(c, "lessons").Select(l => (new[] { J.S(l, "title"), J.D(l, "minutes").ToString("0"), J.S(l, "summary"), J.S(l, "video_url"), J.S(l, "body_md") }, (JsonObject?)l)));
            // The hub does not say whether a course is published, so a change always asks.
            var shown = "";
            var show = Make.Pick("Members", new[] { ("", "Choose"), ("yes", "Can see it"), ("no", "Cannot see it yet") }, "", v => shown = v);
            var name = c is null ? "a new course" : J.S(c, "title");
            async Task Change(Func<Task> go, string done) { await go(); Good(done); await all!.ReloadAsync(); }
            return Make.Stack(10, Make.Wrapped(id, title, summary), lessons, show, Make.Wrapped(Make.Work("Save course", async () =>
            {
                if (shown.Length == 0) throw new InvalidOperationException("Choose whether members can see it.");
                var key = StaffForms.CourseId(id.Text);
                // Saving over a course with the same ID would replace it.
                if (c is null && J.List(await HubAsync(HttpMethod.Get, "/v1/admin/training/courses"), "tracks").Any(t => J.S(t, "id") == $"custom:{key}")) throw new InvalidOperationException("There is already a course with that ID. Open it below to change it.");
                long? order = c is not null && long.TryParse(J.S(c, "number"), out var n) ? n : null;
                var body = StaffForms.Course(key, title.Text, summary.Text, shown == "yes", order, lessons.Read((i, v, was) => StaffForms.Lesson(key, i, v[0], v[1], v[2], v[4], v[3], was)));
                if (!await SureAsync($"Save {title.Text.Trim()}?", shown == "yes" ? "Every learner of the brand can see it at once." : "Learners cannot see it until you change that.", "Save course")) return;
                await Change(() => HubAsync(HttpMethod.Put, "/v1/admin/training/courses", body), "Course saved.");
            }, Bad, $"Save {name}", primary: c is null), c is null ? null : Make.Work("Delete course", async () =>
            {
                if (!await SureAsync($"Delete {name}?", "It is removed for every learner, with its lessons.", "Delete course", danger: true)) return;
                await Change(() => HubAsync(HttpMethod.Delete, $"/v1/admin/training/courses/{Seg(J.S(c, "id"))}", new JsonObject()), "Course deleted.");
            }, Bad, $"Delete {name}")));
        }
        _place.Children.Add(Make.Heading("The brand’s own courses"));
        _place.Children.Add(all = Read("the courses", "/v1/admin/training/courses", n =>
        {
            var own = J.List(n, "tracks").Where(t => J.B(t, "custom")).ToList();
            return Make.Stack(10, new UIElement?[] { Fold("Add a course", Form(null)), own.Count == 0 ? Make.Text("No courses of your own yet. Members see the built-in ones.") : null }
                .Concat(own.Select(c => (UIElement?)Later($"{J.S(c, "title")} · {J.List(c, "lessons").Count} {(J.List(c, "lessons").Count == 1 ? "lesson" : "lessons")}", () => Form(c)))).ToArray());
        }));
    }

    /// <summary>A fold whose contents are made when it is opened.</summary>
    private static Expander Later(string words, Func<UIElement> make)
    {
        var fold = Fold(words, new Border());
        fold.Expanding += (_, _) => { if (fold.Content is Border) fold.Content = make(); };
        return fold;
    }

    // ---- the Telegram bot -----------------------------------------------------------------------------

    private void Telegram() => _place.Children.Add(_list = Read("the bot’s settings", "/v1/admin/telegram", n =>
    {
        var (bot, version) = (J.S(n, "username"), J.S(n, "version"));
        // With no bot there is nothing to keep or remove.
        var action = bot.Length > 0 ? "preserve" : "change";
        var token = new PasswordBox { Header = "Bot token", MinWidth = 320, HorizontalAlignment = HorizontalAlignment.Left, Visibility = bot.Length > 0 ? Visibility.Collapsed : Visibility.Visible };
        var groups = new Several("Group", StaffForms.MostGroups, new Blank[] { new("Chat ID", "-1001234567890"), new("Title"), new("Invite link", "https://t.me/…", 280) },
            J.List(n, "groups").Select(g => (new[] { J.S(g, "chat_id"), J.S(g, "title"), J.S(g, "invite_link") }, (JsonObject?)null)));
        var clears = Make.Text("▲ This removes the bot’s token and every group.");
        clears.Visibility = Visibility.Collapsed;
        var pick = Make.Pick("The bot’s token", new[] { ("preserve", "Keep it as it is"), ("change", "Replace it"), ("clear", "Remove the bot") }, action, v =>
        {
            action = v;
            token.Password = "";
            token.Visibility = v == "change" ? Visibility.Visible : Visibility.Collapsed;
            (groups.Visibility, clears.Visibility) = v == "clear" ? (Visibility.Collapsed, Visibility.Visible) : (Visibility.Visible, Visibility.Collapsed);
        }, 220);
        var unsure = false;
        return Make.Card(Make.Text(bot.Length > 0 ? $"✓ The bot is @{bot}." : "No bot is set up yet.", "KRowTitle"), bot.Length > 0 ? pick : Make.Text("Telegram’s @BotFather gives you the token when you make a bot.", "KReason"), token, clears, groups, Make.Wrapped(Make.Work("Save bot", async () =>
        {
            if (unsure) throw new InvalidOperationException("Read the settings again first, then check them before you save.");
            var body = StaffForms.Bot(action, token.Password, groups.Read((i, v, _) => StaffForms.Group(i, v[0], v[1], v[2])));
            var list = J.List(body, "groups");
            var words = $"{(action == "clear" ? "The bot is removed." : action == "change" ? bot.Length > 0 ? "The token is replaced." : "The bot is set up with the token you gave." : "The token stays as it is.")} {(list.Count == 0 ? "No groups." : $"Groups: {string.Join("; ", list.Select(g => $"{(J.S(g, "title") is { Length: > 0 } t ? t : "no title")} ({J.S(g, "chat_id")}), {(J.S(g, "invite_link") is { Length: > 0 } l ? l : "no invite link")}"))}.")}";
            if (!await SureAsync("Save the bot?", words, "Save bot", danger: action == "clear")) return;
            // From here the settings may have changed whatever the answer says.
            unsure = true;
            JsonNode? answer;
            try { answer = await HubAsync(HttpMethod.Put, $"/v1/admin/telegram?expected_version={Seg(version)}", body); }
            finally { token.Password = ""; }
            if (!StaffForms.Newer(version, J.S(answer, "version"))) throw new InvalidOperationException("The change could not be confirmed. Read the settings again and check them.");
            Good("Bot saved.");
            await RefreshAsync();
        }, Bad, primary: true), Make.Work("Read the settings again", () => RefreshAsync(), Bad)));
    }));

    // ---- brands and channels ------------------------------------------------------------------------------

    private UIElement Addresses(string brand, string name) => Later("Web addresses", () =>
    {
        var path = $"/v1/platform/tenants/{Seg(brand)}/domains";
        Loader? all = null;
        return all = Read("the web addresses", path, n =>
        {
            var host = Make.Field("Web address", "", hint: "app.brand.com", width: 260);
            var target = J.S(n, "cname_target");
            var fixed_ = J.Words(n, "config_domains");
            return Make.Stack(10, target.Length > 0 ? Make.Text($"At the address’s own provider, add a CNAME record that points to {target}. Then add the address here and check it.") : null,
                fixed_.Count > 0 ? Make.Text($"Set on the server: {string.Join(", ", fixed_)}.", "KReason") : null,
                J.List(n, "domains") is { Count: > 0 } rows ? Make.Stack(0, rows.Select(d =>
                {
                    var at = J.S(d, "host");
                    return (UIElement?)Make.Row(at, J.L(d, "verified_ms") is > 0 and var when ? $"✓ Checked {Ms(when)}" : "▲ Not pointing here yet", Make.Line(8, Make.Work("Check", async () =>
                    {
                        var r = await HubAsync(HttpMethod.Post, $"{path}/{Seg(at)}/verify", new JsonObject());
                        if (J.B(r, "ok")) Good($"{at} points here."); else Bad(J.S(r, "error") is { Length: > 0 } why ? why : $"{at} does not point here yet.");
                        await all!.ReloadAsync();
                    }, Bad, $"Check {at}"), Make.Work("Remove", async () =>
                    {
                        if (!await SureAsync($"Remove {at}?", $"{name} no longer opens there.", "Remove", danger: true)) return;
                        await HubAsync(HttpMethod.Delete, $"{path}/{Seg(at)}", new JsonObject());
                        Good($"{at} removed.");
                        await all!.ReloadAsync();
                    }, Bad, $"Remove {at}")));
                }).ToArray()) : Make.Text("No addresses added yet.", "KReason"),
                Make.Wrapped(host, Make.Work("Add address", async () =>
                {
                    var to = StaffForms.Host(host.Text);
                    await HubAsync(HttpMethod.Post, path, new JsonObject { ["host"] = to });
                    Good($"{to} added. Check it once its record is in place.");
                    await all!.ReloadAsync();
                }, Bad, $"Add a web address for {name}")));
        });
    });

    private void PlatformChannels()
    {
        _place.Children.Add(Fold("Bring channels in from the desk", Make.Stack(8, Make.Text("Choose the settings file the desk exported. Channels already here stay on or off as they are; new ones start off.", "KReason"), Make.Wrapped(Make.Work("Choose the file", async () =>
        {
            if (await Files.PickAsync(".json") is not { } file) return;
            var settings = StaffForms.Settings(await File.ReadAllTextAsync(file));
            if (!await SureAsync("Bring these channels in?", $"From {Path.GetFileName(file)}.", "Bring in")) return;
            var n = J.D(await HubAsync(HttpMethod.Post, "/v1/platform/channels/import", settings), "imported");
            if (n > 0) Good($"{n:0} {(n == 1 ? "channel" : "channels")} brought in."); else Bad("The file had no channels in it.");
            await RefreshAsync();
        }, Bad)))));
        _place.Children.Add(Make.Text("Each topic of a forum group is a channel of its own. New ones start off.", "KReason"));
        _place.Children.Add(_list = new Loader("the channels", async () =>
        {
            var rows = J.List(await HubAsync(HttpMethod.Get, "/v1/platform/channels"), "channels");
            var brands = new List<(string, string)>();
            if (May("channels.offer") && May("tenants.manage")) brands = J.List(await HubAsync(HttpMethod.Get, "/v1/platform/tenants"), "tenants").Select(r => (J.S(J.O(r, "tenant"), "id"), J.S(J.O(r, "tenant"), "name"))).ToList();
            return rows.Count == 0 ? Make.Text("No channels yet.") : Make.Stack(10, StaffForms.Channels(rows).Select(c => (UIElement?)PlatformChannel(c, StaffForms.Topic(c, rows), brands)).ToArray());
        }));
    }

    private UIElement Offer(long id, string name, List<(string Id, string Name)> brands) => Later("Offer to a brand", () =>
    {
        var to = "";
        var label = Make.Field("The brand’s name for it", "", hint: name, width: 240);
        string Path() => to.Length > 0 ? $"/v1/platform/tenants/{Seg(to)}/channels/{id}" : throw new InvalidOperationException("Choose a brand first.");
        string Who() => brands.First(b => b.Id == to).Name;
        return Make.Stack(10, Make.Wrapped(Make.Pick("Brand", brands.Select(b => (b.Id, b.Name)).Prepend(("", "Choose")), "", v => to = v), label), Make.Wrapped(
            Make.Work("Offer", async () =>
            {
                var path = Path();
                if (!await SureAsync($"Offer {name} to {Who()}?", "The brand can give it to its members.", "Offer")) return;
                await HubAsync(HttpMethod.Put, path, new JsonObject { ["access"] = "grant", ["label"] = label.Text.Trim() });
                Good($"{name} offered to {Who()}.");
            }, Bad, $"Offer {name}"),
            Make.Work("Withdraw", async () =>
            {
                var path = Path();
                if (!await SureAsync($"Withdraw {name} from {Who()}?", "Its members stop getting the signals.", "Withdraw", danger: true)) return;
                await HubAsync(HttpMethod.Delete, path, new JsonObject());
                Good($"{name} withdrawn from {Who()}.");
            }, Bad, $"Withdraw {name}")));
    });

    // ---- partners -----------------------------------------------------------------------------------------

    private void Partners() => _place.Children.Add(_list = new Loader("the applications", async () =>
    {
        var apps = J.List(await HubAsync(HttpMethod.Get, "/v1/platform/partners"), "applications");
        var n = await HubAsync(HttpMethod.Get, "/v1/platform/affiliates");
        var (partners, payments) = (J.List(n, "partners"), J.List(n, "payments"));
        return Make.Stack(12, new UIElement?[] { Make.Heading("White-label brands"), apps.Count == 0 ? Make.Text("No one has applied yet. You are emailed about each application.") : null }
            .Concat(apps.Select(a => (UIElement?)Application(a, payments.Where(p => J.L(p, "application") == J.L(a, "id")).ToList())))
            .Append(Make.Heading("Partners")).Append(partners.Count == 0 ? Make.Text("No one has asked to be a partner yet.") : null)
            .Concat(partners.Select(p => (UIElement?)Partner(p, partners))).ToArray());
    }));

    private UIElement Application(JsonObject a, List<JsonObject> payments)
    {
        var (brand, email, status) = (J.S(a, "brand"), J.S(a, "email"), J.S(a, "status"));
        var path = $"/v1/platform/partners/{J.L(a, "id")}";
        var parts = new List<UIElement?>
        {
            Make.Row(brand, $"{StaffForms.Standing(status)}, {Ms(J.L(a, "decided_ms") is > 0 and var d ? d : J.L(a, "created_ms"))}", line: false),
            Make.Text(StaffForms.Terms(J.O(a, "terms"), J.S(a, "billing"))),
            Make.Text(string.Join(" · ", new[] { J.S(a, "contact"), email, J.S(a, "website"), J.S(a, "introduced_by") is { Length: > 0 } code ? $"partner code {code}" : "" }.Where(x => x.Length > 0)), "KReason"),
            J.S(a, "message") is { Length: > 0 } said ? Make.Text(said) : null,
        };
        if (status == "waiting")
        {
            var id = Make.Field("Brand ID", StaffForms.BrandId(brand), hint: "Small letters and numbers", width: 220);
            parts.Add(Make.Wrapped(id, Make.Work("Approve", async () =>
            {
                var key = Staff.Need(id.Text, "Brand ID");
                if (!await SureAsync($"Approve {brand}?", $"This creates the brand {brand} ({key}) and an owner’s sign-in for {email}, who is emailed at once. The ID cannot be changed later.", "Approve")) return;
                await HubAsync(HttpMethod.Post, $"{path}/approve", new JsonObject { ["tenant"] = key });
                Good($"{brand} approved.");
                await RefreshAsync();
            }, Bad, $"Approve {brand}"), Do("Turn down", $"{email} is emailed at once.", HttpMethod.Post, $"{path}/reject", () => new JsonObject(), $"{brand} turned down.", danger: true, who: brand)));
        }
        if (status == "approved")
        {
            var host = Make.Field("Web address", J.S(a, "address"), hint: "app.brand.com", width: 260);
            parts.Add(Make.Text($"Brand ID: {J.S(a, "tenant_id")}. Collect payment yourself: it is only recorded here. The apps in the plan are built by the platform.", "KReason"));
            parts.Add(Make.Wrapped(host, Make.Work("Save web address", async () =>
            {
                var to = host.Text.Trim().Length == 0 ? null : StaffForms.Host(host.Text);
                if (!await SureAsync(to is null ? $"Take the web address away from {brand}?" : $"Open {brand} at {to}?", to is null ? "It no longer opens there." : $"Its record and the server’s route must be in place first. {email} is emailed.", "Save web address", danger: to is null)) return;
                await HubAsync(HttpMethod.Put, $"{path}/address", new JsonObject { ["address"] = to });
                Good("Web address saved.");
                await RefreshAsync();
            }, Bad, $"Save the web address of {brand}")));
            parts.Add(Fold($"Payments ({payments.Count})", Payments(brand, path, payments)));
        }
        return Make.Card(parts.ToArray());
    }

    private UIElement Payments(string brand, string path, List<JsonObject> payments)
    {
        var (reference, amount, day) = (Make.Field("Invoice or bank reference", "", width: 220), Make.Field("Amount without tax, in pounds", "", hint: "250.00"), Make.Field("Date paid", DateTimeOffset.UtcNow.ToString("yyyy-MM-dd", System.Globalization.CultureInfo.InvariantCulture)));
        return Make.Stack(10, payments.Count == 0 ? Make.Text("None recorded.", "KReason") : Make.Stack(0, payments.Select(p =>
        {
            var (what, much, back) = (J.S(p, "reference"), StaffForms.Pounds(J.D(p, "amount")), J.L(p, "refunded_ms") > 0);
            return (UIElement?)Make.Row($"{much} · {what}", $"{Ms(J.L(p, "paid_ms"))}{(back ? " · given back" : "")}", back ? null : Do("Given back", $"Was {what} ({much}) given back? Any commission on it is taken back too.", HttpMethod.Post, $"/v1/platform/payments/{J.L(p, "id")}/refund", () => new JsonObject(), "Recorded as given back.", danger: true, who: what));
        }).ToArray()), Make.Wrapped(reference, amount, day, Make.Work("Record payment", async () =>
        {
            var (r, pence, when) = (Staff.Need(reference.Text, "The reference"), StaffForms.Pence(amount.Text), StaffForms.Day(day.Text));
            if (!await SureAsync($"Has {brand} paid {StaffForms.Pounds(pence)}?", "This only records it. Commission is worked out from it.", "Record payment")) return;
            await HubAsync(HttpMethod.Post, $"{path}/payments", new JsonObject { ["reference"] = r, ["amount"] = pence, ["paid_ms"] = when });
            Good("Payment recorded.");
            await RefreshAsync();
        }, Bad, $"Record a payment from {brand}")));
    }

    private UIElement Partner(JsonObject p, List<JsonObject> all)
    {
        var (status, code, owed) = (J.S(p, "status"), J.S(p, "code"), J.L(p, "owed"));
        var name = J.S(p, "name") is { Length: > 0 } n ? n : $"Partner {code}";
        var path = $"/v1/platform/affiliates/{J.L(p, "id")}";
        Button Decide(string words, string ask, string to, string done, bool danger) => Do(words, ask, HttpMethod.Post, $"{path}/decide", () => new JsonObject { ["status"] = to }, done, danger, name);
        var by = J.N(p, "upline") is null ? null : all.FirstOrDefault(x => J.L(x, "id") == J.L(p, "upline"));
        return Make.Card(Make.Row(name, $"{StaffForms.Standing(status)} · code {code}", line: false),
            Make.Text(string.Join(" · ", new[] { J.S(p, "email"), J.S(p, "website"), by is null ? "" : $"introduced by partner {J.S(by, "code")}" }.Where(x => x.Length > 0)), "KReason"),
            status == "waiting" ? null : Make.Text($"Earned {StaffForms.Pounds(J.D(p, "earned"))}, {StaffForms.Pounds(owed)} owed."),
            Make.Wrapped(status != "waiting" ? null : Decide("Approve", $"{name} may sell for commission, and is emailed their code.", "approved", $"{name} approved.", false),
                status != "waiting" ? null : Decide("Turn down", $"{name} is emailed at once.", "rejected", $"{name} turned down.", true),
                owed <= 0 ? null : Do("Mark as paid", $"Have you paid {name} {StaffForms.Pounds(owed)}? This only records it.", HttpMethod.Post, $"{path}/paid", () => new JsonObject { ["amount"] = owed }, "Recorded as paid.", who: name),
                status != "approved" || owed > 0 ? null : Decide("Close", $"{name}’s partner account is closed and their details removed.", "closed", $"{name}’s account closed.", true)));
    }
}
