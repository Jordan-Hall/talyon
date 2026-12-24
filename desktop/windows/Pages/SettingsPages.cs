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
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The member's name and how the brand reaches them.</summary>
internal sealed partial class DetailsPage : Page
{
    public DetailsPage()
    {
        if (NeedsSignIn("Your name and contacts show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(Loader.Hub("your details", "/v1/me", n =>
        {
            var user = J.O(n, "user");
            var name = Make.Field("Name", J.S(user, "name"), width: 320);
            var phone = Make.Field("WhatsApp number", J.S(user, "whatsapp"), hint: "Include the country code", width: 320);
            var telegram = Make.Field("Telegram username", J.S(user, "telegram"), width: 320);
            return Make.Card(name, phone, telegram, Make.Wrapped(Make.Work("Save details", async () =>
            {
                await HubAsync(HttpMethod.Patch, "/v1/me/profile", new JsonObject { ["name"] = name.Text.Trim(), ["whatsapp"] = phone.Text.Trim(), ["telegram"] = telegram.Text.Trim() });
                Say("✓ Your details have been saved.");
            }, w => Say("▲ Not saved. " + w), primary: true, busy: "Saving…")));
        }));
        var link = new ContentControl();
        Body.Children.Add(Make.Card(Make.Heading("Link Telegram"), Make.Text("Open the brand’s bot to connect your Telegram account to your membership."),
            Make.Wrapped(Make.Work("Create Telegram link", async () =>
            {
                var n = await HubAsync(HttpMethod.Post, "/v1/me/telegram/link");
                if (MemberForms.TelegramLink(J.S(n, "url")) is not { } url) throw new InvalidOperationException("The Telegram link is not valid. Ask the brand’s staff.");
                link.Content = Make.Button("Open Telegram", () => Open(url), "Open Telegram. Opens your browser", primary: true);
            }, w => Say("▲ " + w))), link));
    }
}

/// <summary>
/// The password, the second step of signing in, and signing out. Passwords
/// and codes live only in their boxes and are emptied once they are sent.
/// </summary>
internal sealed partial class SecurityPage : Page
{
    private readonly StackPanel _place = new() { Spacing = 14 };
    private Loader? _status;

    public SecurityPage()
    {
        if (NeedsSignIn("Your password and two-step sign-in are here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(_place);
        if (DesktopSession.Member.MustChoosePassword) ShowPassword(first: true);
        else ShowMain();
    }

    private static PasswordBox Secret(string header) => new() { Header = header, MinWidth = 320, HorizontalAlignment = HorizontalAlignment.Left };

    private void Put(params UIElement[] shown)
    {
        _place.Children.Clear();
        foreach (var e in shown) _place.Children.Add(e);
    }

    private void ShowMain()
    {
        Put(Make.Card(Make.Heading("Password"), Make.Wrapped(Make.Button("Change password", () => ShowPassword(false)))), _status = Loader.Hub("your sign-in settings", "/v1/me/security", TwoStep), Leaving());
    }

    private UIElement TwoStep(JsonNode? n)
    {
        bool app = J.B(n, "totp"), mail = J.B(n, "email_codes"), ready = J.B(n, "email_ready");
        return Make.Card(Make.Heading("Two-step sign-in"), Make.Text("A code as well as your password, so a stolen password is not enough.", "KReason"),
            Make.Row("Authenticator app", app ? "✓ On" : "Off", app ? Make.Button("Turn off", () => TurnOff("totp"), "Turn off the authenticator app") : Make.Button("Set up", () => Start("totp"), "Set up an authenticator app")),
            Make.Row("Email codes", mail ? "✓ On" : ready ? "Off" : "Off. The brand has not set up sending email; ask its staff.",
                mail ? Make.Button("Turn off", () => TurnOff("email"), "Turn off email codes") : Make.Button("Set up", () => Start("email"), "Set up email codes", enabled: ready)),
            app || mail ? Make.Row("Recovery codes", $"{J.D(n, "recovery_left"):0} left. Each works once when you cannot get a code.", Make.Button("Make new ones", NewCodes, "Make new recovery codes")) : null);
    }

    /// <summary>A step that needs the current password.</summary>
    private void Ask(string title, string words, string yes, Func<string, Task> go)
    {
        Say("");
        var password = Secret("Current password");
        Put(Make.Card(Make.Heading(title), Make.Text(words), password, Make.Wrapped(Make.Work(yes, async () =>
        {
            if (password.Password.Length == 0) throw new InvalidOperationException("Enter your current password.");
            try { await go(password.Password); } finally { password.Password = ""; }
        }, w => Say("▲ " + w), primary: true, busy: "Working…"), Make.Button("Cancel", ShowMain))));
        password.Focus(FocusState.Programmatic);
    }

    private void Start(string method) => Ask(method == "totp" ? "Set up an authenticator app" : "Set up email codes",
        method == "totp" ? "You need an app such as Google Authenticator or 1Password." : "A code is sent to your email each time you sign in.", "Continue", async password =>
        {
            var n = await HubAsync(HttpMethod.Post, $"/v1/me/security/{method}/start", new JsonObject { ["password"] = password });
            Confirm(method, J.S(n, "secret"));
        });

    private void Confirm(string method, string key)
    {
        var app = method == "totp";
        var code = Make.Field(app ? "Authenticator code" : "Code from your email", "", width: 200);
        var words = Make.Text(key, "KRowTitle");
        words.IsTextSelectionEnabled = true;
        Put(Make.Card(Make.Heading("Confirm it works"), Make.Text(app ? "Add this setup key to your authenticator app, then enter the code it shows." : "Enter the code we sent you."),
            app ? words : null, app ? Make.Wrapped(Make.Button("Copy the key", () => { Clipping.Copy(key); Say("Copied. Clear your clipboard when you are done."); })) : null, code,
            Make.Wrapped(Make.Work("Turn on", async () =>
            {
                if (code.Text.Trim().Length == 0) throw new InvalidOperationException("Enter the code.");
                var n = await HubAsync(HttpMethod.Post, $"/v1/me/security/{method}/confirm", new JsonObject { ["code"] = code.Text.Trim() });
                Say(app ? "✓ The authenticator app is on." : "✓ Email codes are on.");
                Codes(J.Words(n, "recovery_codes"));
            }, w => Say("▲ " + w), primary: true, busy: "Checking…"), Make.Button("Cancel", ShowMain))));
        code.Focus(FocusState.Programmatic);
    }

    private void TurnOff(string method) => Ask(method == "totp" ? "Turn off the authenticator app" : "Turn off email codes", "Signing in will no longer ask for this code.", "Turn it off", async password =>
    {
        await HubAsync(HttpMethod.Post, "/v1/me/security/off", new JsonObject { ["password"] = password, ["method"] = method });
        Say("✓ Turned off.");
        ShowMain();
    });

    private void NewCodes() => Ask("Make new recovery codes", "The old ones stop working.", "Make new codes", async password =>
    {
        var n = await HubAsync(HttpMethod.Post, "/v1/me/security/recovery-codes", new JsonObject { ["password"] = password });
        Say("✓ Your old recovery codes no longer work.");
        Codes(J.Words(n, "recovery_codes"));
    });

    private void Codes(List<string> codes)
    {
        if (codes.Count == 0) { ShowMain(); return; }
        var list = Make.Text(string.Join("\n", codes), "KRowTitle");
        list.IsTextSelectionEnabled = true;
        Put(Make.Card(Make.Heading("Save your recovery codes"), Make.Text("Keep these somewhere private. Each works once. They are shown only here."), list,
            Make.Wrapped(Make.Button("Copy them", () => { Clipping.Copy(string.Join("\r\n", codes)); Say("Copied. Clear your clipboard once they are saved."); }), Make.Button("I have saved them", ShowMain, primary: true))));
    }

    private void ShowPassword(bool first)
    {
        Say("");
        var (now, next, again) = (Secret(first ? "One-time password" : "Current password"), Secret("New password"), Secret("Repeat new password"));
        Put(Make.Card(Make.Heading(first ? "Choose your own password" : "Change password"),
            Make.Text(first ? "You were set up with a one-time password. Choose your own to finish signing in; the one-time one stops working." : "Your other devices are signed out."),
            now, next, again, Make.Text($"At least {MemberForms.ShortestPassword} characters.", "KReason"), Make.Wrapped(Make.Work("Save my password", async () =>
            {
                if (MemberForms.NewPassword(now.Password, next.Password, again.Password) is { } why) throw new InvalidOperationException(why);
                await HubAsync(HttpMethod.Post, "/v1/me/password", new JsonObject { ["current"] = now.Password, ["new"] = next.Password });
                now.Password = next.Password = again.Password = "";
                if (first) DesktopSession.Member.Reload();
                Say(first ? "✓ Password saved. You are signed in." : "✓ Password changed. Your other devices have been signed out.");
                ShowMain();
            }, w => Say("▲ " + w), primary: true, busy: "Saving…"), first ? Make.Button("Sign out", () => _ = Account.SignOutAsync()) : Make.Button("Cancel", ShowMain))));
    }

    private Border Leaving() => Make.Card(Make.Heading("Sign out"), Make.Text("Signing out here stops trading on this PC. Trades that are open stay open at your broker.", "KReason"), Make.Wrapped(
        Make.Work("Sign out on this PC", async () =>
        {
            if (!await Make.AskAsync(XamlRoot, "Sign out on this PC?", "Trades that are open stay open. This app stops managing them until you sign in again.", "Sign out")) return;
            await Account.SignOutAsync();
            DesktopSession.Go("/settings/accounts");
        }, w => Say("▲ " + w)),
        Make.Work("Sign out everywhere", async () =>
        {
            if (!await Make.AskAsync(XamlRoot, "Sign out everywhere?", "Every phone, browser and computer is signed out, and every AI access token is deleted. Trades that are open stay open.", "Sign out everywhere", danger: true)) return;
            await HubAsync(HttpMethod.Post, "/v1/me/logout-all");
            await Account.SignOutAsync();
            DesktopSession.Go("/settings/accounts");
        }, w => Say("▲ Not signed out everywhere. " + w))));

    protected override void Live() { if (!SignedIn && _place.Children.Count > 0) { _place.Children.Clear(); Body.Children.Add(NeedsSignIn("You signed out.")!); } }
}

/// <summary>Light or dark, the colours of a result, and what is on the side bar.</summary>
internal sealed partial class AppearancePage : Page
{
    private readonly StackPanel _choices = new() { Spacing = 14 };

    public AppearancePage() { Body.Children.Add(_choices); Draw(); }

    private void Draw()
    {
        _choices.Children.Clear();
        var theme = DesktopSession.State.Theme;
        Border Theme(string words, ThemeChoice t) => new() { Child = Make.Chip(words, theme == t, () => { DesktopSession.SetTheme(t); Draw(); }, $"Theme: {words}") };
        var palette = DesktopSession.Palette;
        Border Colours(string words, ChartPalette p) => new() { Child = Make.Chip(words, palette == p, () => { DesktopSession.SetPalette(p); Draw(); }, $"Colours for profit and loss: {words}") };
        _choices.Children.Add(Make.Card(Make.Heading("Theme"), Make.Wrapped(Theme("As Windows is set", ThemeChoice.System), Theme("Dark", ThemeChoice.Dark), Theme("Light", ThemeChoice.Light))));
        _choices.Children.Add(Make.Card(Make.Heading("Colours for profit and loss"), Make.Text("A sign or an arrow always says the same as the colour.", "KReason"),
            Make.Wrapped(Colours("Green and red", ChartPalette.Standard), Colours("Blue and orange, for colour-blind eyes", ChartPalette.ColourBlind)),
            Make.Wrapped(Result(125.4, "USD"), Result(-80.25, "USD"))));
        var tabs = Places.Tabs(DesktopSession.State.Tabs);
        var list = new StackPanel();
        foreach (var p in Places.All.Where(p => Places.CanBeTab(p.Key)))
        {
            var box = new CheckBox { Content = p.FullName, IsChecked = tabs.Contains(p.Key) };
            box.Click += (_, _) =>
            {
                var (next, why) = MemberForms.Bar(tabs, p.Key, box.IsChecked == true);
                if (why is not null) { box.IsChecked = tabs.Contains(p.Key); Say(why); return; }
                DesktopSession.SetTabs(tabs = next);
                Say("");
            };
            list.Children.Add(box);
        }
        _choices.Children.Add(Make.Card(Make.Heading("What is on the bar"), Make.Text($"Up to {Places.MostTabs}. Everything else stays in the menu.", "KReason"), list,
            Make.Wrapped(Make.Button("Back to the usual five", () => { DesktopSession.SetTabs(Places.UsualTabs); Draw(); }))));
    }
}

/// <summary>The member's own computers that do AI work, and the tokens their assistants use.</summary>
internal sealed partial class AiAccessPage : Page
{
    public AiAccessPage()
    {
        if (NeedsSignIn("Your computers and access tokens show here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(Make.Card(Make.Heading("Your computers’ AI"), new ComputersPanel(Hub, DesktopSession.Brand.Name)));
        Body.Children.Add(Make.Card(Make.Heading("AI assistants"), new AccessTokensPanel(Hub, DesktopSession.Brand.Name)));
    }
}

/// <summary>A copy of the member's data, whether their results count in the platform's totals, and leaving for good.</summary>
internal sealed partial class DataPage : Page
{
    public DataPage()
    {
        var brand = DesktopSession.Brand;
        if (NeedsSignIn($"What {brand.Name} holds about you is here once you are signed in.") is { } none) { Body.Children.Add(none); return; }
        Body.Children.Add(Loader.Hub("your choice about statistics", "/v1/me/stats-consent", n =>
        {
            ToggleSwitch? toggle = null;
            var putting = false;
            var row = Make.Switch("Anonymised platform statistics", "Unless turned off, the results of your closed trades (market, lots, currency and profit or loss) count in anonymous platform totals. Never your name, email or account number.",
                J.B(n, "share_anonymized_stats"), async on =>
                {
                    if (putting) return;
                    try
                    {
                        await HubAsync(HttpMethod.Put, "/v1/me/stats-consent", new JsonObject { ["share_anonymized_stats"] = on });
                        Say(on ? "✓ On. Your closed trades count, anonymously." : "✓ Off. Your trades are left out of all platform statistics.");
                    }
                    catch (Exception e) { Say("▲ Not changed. " + Make.Problem(e)); putting = true; toggle!.IsOn = !on; putting = false; }
                }, line: false);
            toggle = ((Grid)row.Child).Children.OfType<ToggleSwitch>().First();
            return Make.Card(row);
        }));
        Body.Children.Add(Make.Card(Make.Heading("Download my data"),
            Make.Text($"A copy of everything {brand.Name} holds about you: your account, linked MT5 account numbers, journal, bookings, alerts and more. Passwords are never in it."),
            Make.Wrapped(Make.Work("Download my data", async () =>
            {
                var data = await HubAsync(HttpMethod.Get, "/v1/me/data");
                if (await Files.SaveAsync(MemberForms.DataFile(brand.Id, DateTime.UtcNow), "JSON file", ".json") is not { } path) return;
                await File.WriteAllTextAsync(path, data?.ToJsonString(new JsonSerializerOptions { WriteIndented = true }) ?? "{}");
                Say("✓ Your data was saved.");
            }, w => Say("▲ Not saved. " + w), busy: "Preparing…"))));
        Body.Children.Add(Make.Card(Make.Heading("Delete my account"),
            Make.Text($"Erases your sign-in, name, email and contacts, linked MT5 account numbers, journal, charts, scripts, event bookings, alerts and trader profile, and removes you from {brand.Name}’s Telegram groups. This cannot be undone."),
            Make.Text("Kept without your name, because the law requires it: a record that the account was erased (2 years), exchange data-usage records (24 months) and broker commission records (6 years). Backups drop your data within 30 days. Your broker account and any open trades are not touched: close those yourself first.", "KReason"),
            Make.Wrapped(Make.Work("Delete my account…", DeleteAsync, w => Say("▲ Your account was not deleted. " + w)))));
    }

    private async Task DeleteAsync()
    {
        var password = new PasswordBox { Header = "Your password" };
        var word = Make.Field($"Type {MemberForms.DeleteWord} to confirm", "");
        var why = Make.Says();
        if (!await Make.AskAsync(XamlRoot, "Delete my account?", Make.Stack(12, Make.Text("This cannot be undone."), password, word, why), "Delete my account", "Keep my account",
                () => { var w = MemberForms.Delete(password.Password, word.Text); Make.Say(why, w ?? ""); return w is null; }, danger: true)) { password.Password = ""; return; }
        try { await HubAsync(HttpMethod.Post, "/v1/me/delete", new JsonObject { ["password"] = password.Password, ["confirm"] = word.Text.Trim() }); }
        finally { password.Password = ""; }
        await Account.SignOutAsync();
        DesktopSession.Tell("Your account was deleted.");
        DesktopSession.Go("/settings/accounts");
    }
}

/// <summary>The brand's apps for other devices. Only what is really published is offered.</summary>
internal sealed partial class GetAppPage : Page
{
    public GetAppPage() : base("Sign in with the same details on each device. Your charts, alerts and settings follow you.")
    {
        var name = DesktopSession.Brand.Name;
        Body.Children.Add(Make.Card(Make.Row("This PC", $"You are using {name} Desktop {DesktopSession.Brand.AppVersion}.", line: false)));
        Body.Children.Add(Make.Card(Make.Row("Android", "Download the app on your phone from the website.", Make.Button("Open the download page", () => Open(Site("/app")), "Open the Android download page in your browser"), line: false)));
        Body.Children.Add(Make.Card(Make.Row("Any other phone or computer", $"{name} works in the browser with nothing to install. The website also lists its Mac and Linux launchers.",
            Make.Button("Open the website", () => Open(Site("/app")), $"Open {name} in your browser"), line: false)));
    }
}

/// <summary>What this is: its version, updates, terms and licences.</summary>
internal sealed partial class AboutPage : Page
{
    public AboutPage(AutoUpdaterService updater, Action<AvailableDesktopUpdate> found)
    {
        var brand = DesktopSession.Brand;
        Body.Children.Add(Make.Card(Make.Heading($"{brand.Name} Desktop"), Make.Text($"Version {brand.AppVersion}")));
        Body.Children.Add(Make.Card(Make.Heading("Updates"), Make.Text(brand.UpdateFeedUrl.Length > 0 ? "Checked on its own while the app is open. You are asked before anything is installed." : "This build has no update address, so it cannot look for updates."),
            brand.UpdateFeedUrl.Length == 0 ? null : Make.Wrapped(Make.Work("Check now", async () =>
            {
                Say("");
                var update = await Task.Run(updater.CheckNow);
                if (update is null) Say(updater.LastProblem is { Length: > 0 } ? "▲ The update address did not answer. Try again later." : "✓ No newer version was found.");
                else found(update);
            }, w => Say("▲ " + w), busy: "Checking…"))));
        Body.Children.Add(Make.Card(Make.Heading("Terms and licences"), Make.Row("Terms and privacy", "On the website.", Make.Button("Open", () => Open(Site("/terms")), "Open terms and privacy in your browser")),
            Make.Row("Fraunces", "The heading font. SIL Open Font License 1.1.", Make.Button("Open", () => Open("https://openfontlicense.org"), "Open the font licence in your browser")),
            Make.Row("Charts", "Drawn by the app’s own chart engine.")));
        var partners = new StackPanel();
        Body.Children.Add(partners);
        _ = PartnersAsync(partners);
    }

    /// <summary>Only a brand that offers them has these pages.</summary>
    private static async Task PartnersAsync(StackPanel place)
    {
        try
        {
            var n = await Hub.PublicAsync($"/v1/tenants/{Uri.EscapeDataString(DesktopSession.Brand.HubTenant)}");
            if (!J.B(J.O(n, "site"), "partners")) return;
            place.Children.Add(Make.Card(Make.Heading("Work with us"), Make.Row("White label", "Run this under your own brand.", Make.Button("Open", () => Open(Site("/partners")), "Open white label in your browser")),
                Make.Row("Partner programme", "Earn for the members you introduce.", Make.Button("Open", () => Open(Site("/affiliates")), "Open the partner programme in your browser"))));
        }
        catch (HubError) { /* Not offered when it cannot be known. */ }
    }
}
