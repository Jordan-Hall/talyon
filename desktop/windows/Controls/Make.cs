using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>The few pieces every page is put together from, so they look and read the same.</summary>
internal static class Make
{
    public static Style Style(string key) => (Style)Application.Current.Resources[key];

    public static TextBlock Text(string text, string style = "KBody") => new() { Text = text, Style = Style(style), TextWrapping = TextWrapping.Wrap };

    public static TextBlock Heading(string text, int level = 2)
    {
        var t = Text(text, level == 1 ? "KHeadline" : "KRowTitle");
        AutomationProperties.SetHeadingLevel(t, level == 1 ? AutomationHeadingLevel.Level1 : AutomationHeadingLevel.Level2);
        return t;
    }

    public static StackPanel Stack(double spacing, params UIElement?[] children) => Fill(new StackPanel { Spacing = spacing }, children);

    public static StackPanel Line(double spacing, params UIElement?[] children)
    {
        var line = Fill(new StackPanel { Spacing = spacing, Orientation = Orientation.Horizontal }, children);
        foreach (var c in line.Children.OfType<FrameworkElement>()) c.VerticalAlignment = VerticalAlignment.Center;
        return line;
    }

    private static StackPanel Fill(StackPanel panel, UIElement?[] children)
    {
        foreach (var c in children) if (c is not null) panel.Children.Add(c);
        return panel;
    }

    public static Border Card(params UIElement?[] children) => new() { Style = Style("KCard"), Child = Stack(10, children) };

    public static Border Notice(string text) => Notice(Text(text));
    public static Border Notice(UIElement child) => new() { Style = Style("KNotice"), Child = child };

    /// <summary>Things side by side that wrap onto the next line when the window is narrow.</summary>
    public static Wrap Wrapped(params UIElement?[] children)
    {
        var wrap = new Wrap();
        foreach (var c in children) if (c is not null) wrap.Children.Add(c);
        return wrap;
    }

    /// <summary>Words on the left, something on the right, with a line under it.</summary>
    public static Border Row(UIElement left, UIElement? right = null, bool line = true)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (left is FrameworkElement l) l.VerticalAlignment = VerticalAlignment.Center;
        grid.Children.Add(left);
        if (right is FrameworkElement r)
        {
            r.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(r, 1);
            grid.Children.Add(r);
        }
        return new Border { Style = Style("KDividerRow"), Child = grid, BorderThickness = new Thickness(0, 0, 0, line ? 1 : 0) };
    }

    public static Border Row(string title, string detail, UIElement? right = null, bool line = true) =>
        Row(Stack(2, Text(title, "KRowTitle"), detail.Length > 0 ? Text(detail, "KReason") : null), right, line);

    /// <summary>Equal columns that share the width; fewer of them when it is narrow.</summary>
    public static Wrap Figures(params (string Name, string Value, uint? Colour)[] figures)
    {
        var wrap = new Wrap { Across = 28 };
        foreach (var (name, value, colour) in figures)
        {
            var v = Text(value, "KRowTitle");
            v.TextWrapping = TextWrapping.NoWrap;
            if (colour is { } c) v.Foreground = Ui.Brush(c);
            wrap.Children.Add(Stack(2, Text(name, "KReason"), v));
        }
        return wrap;
    }

    public static Button Button(string text, Action click, string? name = null, bool primary = false, bool enabled = true)
    {
        var b = new Button { Content = text, IsEnabled = enabled };
        if (primary) b.Style = Style("KPrimaryButton");
        if (name is not null) AutomationProperties.SetName(b, name);
        b.Click += (_, _) => click();
        return b;
    }

    /// <summary>
    /// A button for something that takes a moment: it cannot be pressed twice
    /// while that runs, and what goes wrong is said by <paramref name="say"/>.
    /// </summary>
    public static Button Work(string text, Func<Task> work, Action<string> say, string? name = null, bool primary = false, bool enabled = true, string? busy = null)
    {
        var b = new Button { Content = text, IsEnabled = enabled };
        if (primary) b.Style = Style("KPrimaryButton");
        AutomationProperties.SetName(b, name ?? text);
        b.Click += async (_, _) =>
        {
            b.IsEnabled = false;
            if (busy is not null) b.Content = busy;
            try { await work(); }
            catch (Exception e) { say(Problem(e)); }
            finally
            {
                b.IsEnabled = true;
                if (busy is not null) b.Content = text;
            }
        };
        return b;
    }

    public static string Problem(Exception e) => e switch
    {
        HubError => HubWords.Error(e, DesktopSession.Brand.Name),
        InvalidOperationException => e.Message,
        System.Net.Http.HttpRequestException { StatusCode: not null } => "The account could not answer that just now. Try again in a moment.",
        System.Net.Http.HttpRequestException or TaskCanceledException => "The connection on this PC is not answering. Try again in a moment.",
        _ => "Something went wrong. Try again.",
    };

    public static HyperlinkButton Link(string text, Action click, string? name = null)
    {
        var b = new HyperlinkButton { Content = text, Style = Style("KLinkButton"), Padding = new Thickness(0, 4, 0, 4) };
        if (name is not null) AutomationProperties.SetName(b, name);
        b.Click += (_, _) => click();
        return b;
    }

    /// <summary>A setting that is on or off, with its name in front.</summary>
    public static Border Switch(string title, string detail, bool on, Action<bool> changed, bool enabled = true, bool line = true)
    {
        var s = new ToggleSwitch { IsOn = on, OnContent = "On", OffContent = "Off", IsEnabled = enabled, MinWidth = 0 };
        AutomationProperties.SetName(s, title);
        s.Toggled += (_, _) => changed(s.IsOn);
        return Row(title, detail, s, line);
    }

    public static TextBox Field(string header, string value, Action<string>? changed = null, string hint = "", double width = 180)
    {
        var box = new TextBox { Header = header, Text = value, PlaceholderText = hint, MinWidth = width };
        if (changed is not null) box.TextChanged += (_, _) => changed(box.Text);
        return box;
    }

    /// <summary>A list of choices by their own keys.</summary>
    public static ComboBox Pick(string header, IEnumerable<(string Key, string Words)> choices, string chosen, Action<string> changed, double width = 180)
    {
        var list = choices.ToList();
        var box = new ComboBox { MinWidth = width };
        if (header.Length > 0) box.Header = header;
        foreach (var c in list) box.Items.Add(c.Words);
        box.SelectedIndex = list.FindIndex(c => c.Key == chosen);
        box.SelectionChanged += (_, _) => { if (box.SelectedIndex >= 0) changed(list[box.SelectedIndex].Key); };
        return box;
    }

    /// <summary>A small button that shows whether it is chosen by its frame and to Narrator, not by colour alone.</summary>
    public static ToggleButtonEx Chip(string text, bool on, Action click, string? name = null)
    {
        var b = new ToggleButtonEx { Content = (on ? "✓ " : "") + text, IsChecked = on, Padding = new Thickness(10, 4, 10, 5), CornerRadius = new CornerRadius(14), FontSize = 13 };
        AutomationProperties.SetName(b, name ?? text);
        b.Click += (_, _) => click();
        return b;
    }

    /// <summary>Asks one question. False when it was closed any other way than by its yes.</summary>
    public static async Task<bool> AskAsync(XamlRoot root, string title, UIElement body, string yes, string no = "Cancel", Func<bool>? ready = null, bool danger = false)
    {
        var dialog = Dialog(root, title, body);
        dialog.PrimaryButtonText = yes;
        dialog.CloseButtonText = no;
        // Enter never says yes to something that cannot be undone.
        dialog.DefaultButton = danger ? ContentDialogButton.Close : ContentDialogButton.Primary;
        if (ready is not null) dialog.PrimaryButtonClick += (_, e) => e.Cancel = !ready();
        return await ShowAsync(dialog) == ContentDialogResult.Primary;
    }

    public static Task<bool> AskAsync(XamlRoot root, string title, string body, string yes, string no = "Cancel", bool danger = false) =>
        AskAsync(root, title, Text(body), yes, no, danger: danger);

    public static ContentDialog Dialog(XamlRoot root, string title, UIElement body) => new()
    {
        XamlRoot = root,
        Title = title,
        Content = new ScrollViewer { Content = body, HorizontalScrollMode = ScrollMode.Disabled, Padding = new Thickness(0, 0, 14, 0) },
        CloseButtonText = "Close",
        RequestedTheme = (root.Content as FrameworkElement)?.ActualTheme ?? ElementTheme.Default,
    };

    /// <summary>A dialog on the app's own surfaces, not Windows' grey.</summary>
    public static void Surface(ContentDialog dialog)
    {
        if (!Application.Current.Resources.ThemeDictionaries.TryGetValue(dialog.RequestedTheme == ElementTheme.Light ? "Light" : "Dark", out var found) || found is not ResourceDictionary look) return;
        dialog.Background = (Brush)look["KBackgroundBrush"];
        dialog.Resources["ContentDialogTopOverlay"] = look["KSurfaceBrush"];
        dialog.Resources["ContentDialogSeparatorBorderBrush"] = dialog.BorderBrush = (Brush)look["KOutlineBrush"];
    }

    private static ContentDialog? _open;

    /// <summary>Windows shows one of these at a time: a second one asked for meanwhile is not shown.</summary>
    public static async Task<ContentDialogResult> ShowAsync(ContentDialog dialog)
    {
        if (_open is not null) return ContentDialogResult.None;
        _open = dialog;
        Surface(dialog);
        if (dialog.DefaultButton == ContentDialogButton.None && dialog.PrimaryButtonText.Length > 0) dialog.DefaultButton = ContentDialogButton.Primary;
        try { return await dialog.ShowAsync(); }
        catch (System.Runtime.InteropServices.COMException) { return ContentDialogResult.None; }
        finally { _open = null; }
    }

    /// <summary>Where the words of the last thing done go. Read out by Narrator.</summary>
    public static TextBlock Says()
    {
        var t = Text("", "KBody");
        t.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(t, AutomationLiveSetting.Polite);
        return t;
    }

    public static void Say(TextBlock line, string words)
    {
        line.Text = words;
        line.Visibility = words.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        if (words.Length > 0) FrameworkElementAutomationPeer.FromElement(line)?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }

    public static ChartColours Colours(FrameworkElement at) => ChartColours.For(at.ActualTheme == ElementTheme.Dark, DesktopSession.Palette);

    /// <summary>The colour that goes with a result. Its arrow and sign say the same.</summary>
    public static uint? ResultColour(FrameworkElement at, double value) =>
        Math.Abs(value) < 0.005 ? null : value > 0 ? Colours(at).Up : Colours(at).Down;

    public static string Day(long unixSeconds) => DateTimeOffset.FromUnixTimeSeconds(unixSeconds).ToLocalTime().ToString("d MMM yyyy", System.Globalization.CultureInfo.InvariantCulture);
    public static string When(long unixSeconds) => DateTimeOffset.FromUnixTimeSeconds(unixSeconds).ToLocalTime().ToString("d MMM HH:mm", System.Globalization.CultureInfo.InvariantCulture);
}

/// <summary>A toggle that only changes when what it stands for does: the page draws it again.</summary>
internal sealed partial class ToggleButtonEx : Microsoft.UI.Xaml.Controls.Primitives.ToggleButton
{
    protected override void OnToggle() { }
}

/// <summary>Lays its children out in lines, starting a new one when the next does not fit.</summary>
internal sealed partial class Wrap : Panel
{
    public double Across { get; set; } = 8;
    public double Down { get; set; } = 8;

    protected override global::Windows.Foundation.Size MeasureOverride(global::Windows.Foundation.Size available) => Lay(available.Width, measure: true, available);

    protected override global::Windows.Foundation.Size ArrangeOverride(global::Windows.Foundation.Size final)
    {
        Lay(final.Width, measure: false, final);
        return final;
    }

    private global::Windows.Foundation.Size Lay(double width, bool measure, global::Windows.Foundation.Size room)
    {
        double x = 0, y = 0, tall = 0, wide = 0;
        var line = new System.Collections.Generic.List<(UIElement Child, double X)>();
        // Things share a middle. Beside a field that has its name above it, a button stands level with the field, not with the name.
        void Place()
        {
            var named = line.Exists(p => p.Child is TextBox { Header: not null } or ComboBox { Header: not null } or NumberBox { Header: not null } or PasswordBox { Header: not null } or CalendarDatePicker { Header: not null });
            if (!measure)
                foreach (var (c, at) in line)
                {
                    var spare = tall - c.DesiredSize.Height;
                    var down = !named ? spare / 2 : c is Microsoft.UI.Xaml.Controls.Primitives.ButtonBase ? spare : 0;
                    c.Arrange(new global::Windows.Foundation.Rect(at, y + down, c.DesiredSize.Width, c.DesiredSize.Height));
                }
            line.Clear();
        }
        foreach (var child in Children)
        {
            if (measure) child.Measure(new global::Windows.Foundation.Size(room.Width, double.PositiveInfinity));
            var s = child.DesiredSize;
            if (s.Width == 0 && s.Height == 0) continue;
            if (x > 0 && x + s.Width > width + 0.5)
            {
                Place();
                (x, y, tall) = (0, y + tall + Down, 0);
            }
            line.Add((child, x));
            x += s.Width + Across;
            tall = Math.Max(tall, s.Height);
            wide = Math.Max(wide, x - Across);
        }
        Place();
        return new global::Windows.Foundation.Size(wide, y + tall);
    }
}
