using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>Which page is at an address.</summary>
internal static class PageMap
{
    /// <summary>Addresses that hang off a page of the menu: one channel, one trade of the journal.</summary>
    private static readonly (string Start, string Under)[] Inside =
    {
        ("/channels/", "/signals/performance"), (ReviewPage.Address, "/history/account"), ("/trade/new", "/trade"), ("/journal/", "/history"), ("/scripts/", "/scripts"), ("/strategies/", "/strategies"),
        ("/live-calls/", "/live-calls"), ("/events/", "/events"), ("/traders/", "/traders"), ("/training/", "/training"),
    };

    /// <summary>The page of the menu an address belongs to.</summary>
    public static string ViewOf(string to) => Places.Of(to) is not null ? to : Inside.FirstOrDefault(i => to.StartsWith(i.Start, StringComparison.Ordinal)).Under ?? to;
    public static Place? PlaceOf(string to) => Places.Of(ViewOf(to));

    public static FrameworkElement Open(string to, AutoUpdaterService updater, Action<AvailableDesktopUpdate> found) => to switch
    {
        "/" => new HomePage(),
        "/calendar" => new CalendarPage(),
        "/signals" => new InboxPage(),
        "/signals/performance" => new ChannelsPage(),
        "/signals/settings" => new ChannelSettingsPage(),
        "/markets" => new MarketsPage(),
        "/alerts" => new AlertsPage(),
        "/ai" => new AiPage(),
        "/shared-charts" => new SharedChartsPage(),
        "/trade" => new TradesPage(),
        "/trade/new" => new TicketPage(),
        "/history" => new JournalPage(),
        "/history/account" => new ClosedTradesPage(),
        ReviewPage.Address => new ReviewPage(),
        "/journal/new" => new JournalEntryPage(0),
        "/rules" => new RulesPage(),
        "/rules/management" => new ManagementPage(),
        "/rules/guardian" => new GuardianPage(),
        "/strategies" => new StrategiesPage(),
        "/strategies/build" => new StrategyBuilderPage(),
        "/scripts" => new ScriptsPage("mine"),
        "/scripts/marketplace" => new ScriptsPage("market"),
        "/scripts/studio" => new StudioPage(0),
        "/training" => new TrainingPage(),
        "/live-calls" => new LiveCallsPage(),
        "/events" => new EventsPage(),
        "/traders" => new TradersPage(),
        "/settings" => new SettingsFrontPage(),
        "/settings/accounts" => new AccountPane(),
        "/account/details" => new DetailsPage(),
        "/account/security" => new SecurityPage(),
        "/settings/appearance" => new AppearancePage(),
        "/settings/ai" => new AiAccessPage(),
        "/settings/data" => new DataPage(),
        "/app" => new GetAppPage(),
        "/settings/about" => new AboutPage(updater, found),
        "/admin" => new AdminPage(),
        "/monitor" => new MonitorPage(),
        _ when Number(to, "/channels/") is { } id => new ChannelPage(id),
        _ when Number(to, "/journal/") is { } id => new JournalEntryPage(id),
        _ when to.StartsWith("/scripts/studio/own/", StringComparison.Ordinal) => new StudioPage(to["/scripts/studio/own/".Length..]),
        _ when Number(to, "/scripts/studio/") is { } id => new StudioPage(id),
        _ when to.StartsWith("/training/", StringComparison.Ordinal) => new TrackPage(to["/training/".Length..]),
        _ => new HomePage(),
    };

    private static long? Number(string to, string start) => to.StartsWith(start, StringComparison.Ordinal) && long.TryParse(to[start.Length..], out var id) ? id : null;
}

/// <summary>Brings a setting into view once its page has it, and puts the keyboard there.</summary>
internal static class Finder
{
    public static async Task ShowAsync(FrameworkElement page, string label)
    {
        // A page that asks the hub first has its settings a moment later.
        for (var i = 0; i < 24; i++)
        {
            await Task.Delay(i == 0 ? 60 : 250);
            if (!page.IsLoaded) { if (i > 4) return; continue; }
            if (page is AccountPane accounts && accounts.Show(label)) return;
            if (Find(page, label) is not { } found) continue;
            found.StartBringIntoView(new BringIntoViewOptions { VerticalAlignmentRatio = 0.15, AnimationDesired = false });
            var near = found as DependencyObject;
            for (var up = 0; up < 4 && near is not null; up++, near = VisualTreeHelper.GetParent(near))
                if (near is Control { IsTabStop: true } c && c.Focus(FocusState.Programmatic)) return;
                else if (Microsoft.UI.Xaml.Input.FocusManager.FindFirstFocusableElement(near) is Control first && first.Focus(FocusState.Programmatic)) return;
            return;
        }
    }

    private static FrameworkElement? Find(DependencyObject at, string label)
    {
        for (var i = 0; i < VisualTreeHelper.GetChildrenCount(at); i++)
        {
            var child = VisualTreeHelper.GetChild(at, i);
            var words = child switch
            {
                TextBlock t => t.Text, TextBox b => b.Header as string, ComboBox b => b.Header as string, NumberBox b => b.Header as string,
                PasswordBox b => b.Header as string, ContentControl { Content: string s } => s, _ => null,
            };
            if (string.Equals(words?.TrimEnd('…', '.'), label, StringComparison.OrdinalIgnoreCase)) return (FrameworkElement)child;
            if (Find(child, label) is { } inside) return inside;
        }
        return null;
    }
}

/// <summary>The search on every settings screen: it opens the page a setting is on, with that setting in view (web SettingsSearch.tsx).</summary>
internal sealed partial class SettingsSearch : UserControl
{
    public SettingsSearch(IReadOnlyList<Place> places)
    {
        var box = new TextBox { PlaceholderText = "Search settings" };
        AutomationProperties.SetName(box, "Search settings");
        var results = new StackPanel();
        var found = new List<Found>();
        void Open(Found f) => DesktopSession.Go(f.To, f.Setting);
        box.TextChanged += (_, _) =>
        {
            found = Places.FindSettings(box.Text, places);
            results.Children.Clear();
            if (box.Text.Trim().Length > 0 && found.Count == 0) results.Children.Add(Make.Text(Places.NoSetting(box.Text), "KReason"));
            foreach (var f in found) results.Children.Add(Row(f, () => Open(f)));
        };
        box.KeyDown += (_, e) =>
        {
            if (e.Key == global::Windows.System.VirtualKey.Escape) { e.Handled = true; box.Text = ""; }
            if (e.Key == global::Windows.System.VirtualKey.Enter && found.Count > 0) { e.Handled = true; Open(found[0]); }
        };
        Content = Make.Stack(6, box, results);
    }

    public static Button Row(Found f, Action open)
    {
        var b = new Button
        {
            Content = Make.Stack(0, Make.Text(f.Label, "KRowTitle"), f.Where.Length > 0 ? Make.Text(f.Where, "KReason") : null), Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left, BorderThickness = new Thickness(0), Padding = new Thickness(8, 6, 8, 7),
        };
        AutomationProperties.SetName(b, f.Where.Length > 0 ? $"{f.Label}, {f.Where}" : f.Label);
        b.Click += (_, _) => open();
        return b;
    }
}
