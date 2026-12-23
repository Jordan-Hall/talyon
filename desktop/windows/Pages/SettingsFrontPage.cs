using System;
using System.Collections.Generic;
using System.Linq;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The front of Settings: every page with settings on it, in groups, each with what it is set to now (Android's SettingsHome.kt).</summary>
internal sealed partial class SettingsFrontPage : Page
{
    private readonly List<(SettingsRow Row, Button Button, TextBlock Line)> _rows = new();

    public SettingsFrontPage()
    {
        // As wide as there is room for, up to a width that is easy to read, and to the left.
        Content = null;
        Content = new Grid { ColumnDefinitions = { new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star), MaxWidth = 760 } }, Children = { Body } };
        foreach (var (title, rows) in SettingsFront.For(DesktopSession.Member.Places))
        {
            var list = new StackPanel();
            foreach (var row in rows)
            {
                if (list.Children.Count > 0) list.Children.Add(new Border { Height = 1, Margin = new Thickness(48, 0, 0, 0), Style = Make.Style("KRule") });
                list.Children.Add(Row(row));
            }
            var card = Make.Card(list);
            card.Padding = new Thickness(6);
            Body.Children.Add(Make.Stack(6, Make.Heading(title), card));
        }
    }

    private Button Row(SettingsRow row)
    {
        var line = Make.Text(row.Line, "KReason");
        var words = Make.Stack(1, Make.Text(row.Label, "KRowTitle"), line);
        words.VerticalAlignment = VerticalAlignment.Center;
        var icon = new FontIcon { Glyph = row.Glyph, FontSize = 18, Width = 24 };
        var go = new FontIcon { Glyph = "\uE76C", FontSize = 11, Opacity = 0.6 };
        var grid = new Grid { ColumnSpacing = 14, ColumnDefinitions = { new ColumnDefinition { Width = GridLength.Auto }, new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) }, new ColumnDefinition { Width = GridLength.Auto } } };
        Grid.SetColumn(words, 1);
        Grid.SetColumn(go, 2);
        foreach (var part in new UIElement[] { icon, words, go }) grid.Children.Add(part);
        var button = new Button
        {
            Content = grid, Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), BorderThickness = new Thickness(0), MinHeight = 54, Padding = new Thickness(10, 7, 12, 8),
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
        };
        AutomationProperties.SetName(button, $"{row.Label}. {row.Line}");
        button.Click += (_, _) => DesktopSession.Go(row.To, row.Setting);
        _rows.Add((row, button, line));
        return button;
    }

    protected override void Live()
    {
        foreach (var (row, button, line) in _rows)
        {
            var now = Now(row);
            if (line.Text == now && AutomationProperties.GetName(button) == $"{row.Label}. {now}") continue;
            line.Text = now;
            AutomationProperties.SetName(button, $"{row.Label}. {now}");
        }
    }

    /// <summary>What it is set to now, where a few words can say it; otherwise what it is for.</summary>
    private static string Now(SettingsRow row)
    {
        var a = Account.Active;
        return (row.To, row.Setting) switch
        {
            ("/settings/accounts", null) => SettingsFront.Account(a?.Name, a?.Paper == true, a?.ViewOnly == true),
            ("/settings/accounts", _) => SettingsFront.Connection(a is not null, a?.Paper == true, a?.ViewOnly == true, Account.Status?.Link == Link.Connected, Account.TradingOn),
            ("/account/details", _) => Account.Auth.State is HubAuthState.SignedIn who ? SettingsFront.Who(true, who.Name, who.Email) : SettingsFront.Who(false, "", ""),
            ("/settings/appearance", null) => SettingsFront.Appearance(DesktopSession.State.Theme.ToString(), DesktopSession.Palette == ChartPalette.ColourBlind),
            ("/settings/appearance", _) => SettingsFront.Bar(Places.Tabs(DesktopSession.State.Tabs)),
            ("/chart", _) => SettingsFront.Chart(DesktopSession.MainView?.TradeBar ?? "", a is not null && DesktopSession.OneClick(a.Id)),
            ("/settings/about", _) => $"Version {DesktopSession.Brand.AppVersion}",
            _ => row.Line,
        };
    }
}
