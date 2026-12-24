using System;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>Save this chart under a name, and open any view saved here or on the user's other apps.</summary>
internal sealed partial class ViewsMenu : StackPanel
{
    private readonly ChartPane _pane;
    private readonly Action _close;
    private readonly TextBox _name = new() { Header = "Save this chart as", PlaceholderText = "Gold morning", MaxLength = 60 };
    private readonly Button _save = new() { Content = "Save view", IsEnabled = false };
    private readonly CheckBox _windows = new() { Content = "Include the other chart windows" };
    private readonly TextBlock _note = new() { FontSize = 12, TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
    private readonly Button _adopt = new() { HorizontalAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
    private readonly StackPanel _list = new() { Spacing = 2 };
    private bool _busy;
    private int _load;

    public ViewsMenu(ChartPane pane, Action close)
    {
        _pane = pane;
        _close = close;
        Spacing = 10;
        Width = 320;
        AutomationProperties.SetLiveSetting(_note, AutomationLiveSetting.Polite);
        Children.Add(_name);
        Children.Add(_windows);
        Children.Add(_save);
        Children.Add(_note);
        Children.Add(_adopt);
        Children.Add(new ScrollViewer { Content = _list, MaxHeight = 360 });
        _name.TextChanged += (_, _) => _save.IsEnabled = !_busy && _name.Text.Trim().Length > 0;
        _name.KeyDown += (_, e) =>
        {
            if (e.Key != global::Windows.System.VirtualKey.Enter) return;
            e.Handled = true;
            _ = SaveAsync();
        };
        _save.Click += (_, _) => _ = SaveAsync();
        _adopt.Click += (_, _) => _ = DoAsync(async () =>
        {
            await SavedViewsService.AdoptAsync();
            return SavedViewsService.LocalCount == 0
                ? "Added. They are on all your apps now."
                : $"You have {SavedViews.Max} views, the most there can be. Delete one to add the rest.";
        });
    }

    public void Refresh()
    {
        Say("");
        _windows.Visibility = DesktopSession.HasChartWindows ? Visibility.Visible : Visibility.Collapsed;
        _ = ShowAsync();
    }

    private async Task ShowAsync()
    {
        var load = ++_load;
        if (_list.Children.Count == 0) _list.Children.Add(Muted("Loading your views…"));
        try
        {
            var saved = await SavedViewsService.LoadAsync();
            if (load != _load) return;
            _list.Children.Clear();
            var active = SavedViews.Active(saved);
            foreach (var view in SavedViews.List(saved)) _list.Children.Add(Row(view, view.Id == active));
            if (_list.Children.Count == 0) _list.Children.Add(Muted("No saved views yet. Name this chart above to keep it."));
            if (!SavedViewsService.SignedIn) _list.Children.Add(Muted("Saved on this PC. Sign in to use them on your other apps."));
        }
        catch (Exception)
        {
            if (load != _load) return;
            _list.Children.Clear();
            _list.Children.Add(Muted("Your views could not be loaded. Check your connection and open this menu again."));
        }
        var local = SavedViewsService.SignedIn ? SavedViewsService.LocalCount : 0;
        _adopt.Visibility = local > 0 ? Visibility.Visible : Visibility.Collapsed;
        _adopt.Content = local == 1 ? "Add the view saved on this PC" : $"Add {local} views saved on this PC";
    }

    private Grid Row(SavedView view, bool active)
    {
        var words = new StackPanel();
        words.Children.Add(new TextBlock
        {
            Text = view.Name,
            TextTrimming = TextTrimming.CharacterEllipsis,
            FontWeight = active ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
        });
        var more = view.Windows switch { 0 => "", 1 => ", 1 more window", _ => $", {view.Windows} more windows" };
        words.Children.Add(Muted($"{view.Symbol} {view.Timeframe}{more}{(active ? ", in use" : "")}"));
        var open = new Button
        {
            Content = words,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Left,
            Background = Ui.Brush(0),
            BorderThickness = new Thickness(0),
        };
        AutomationProperties.SetName(open, $"Open {view.Name}");
        open.Click += (_, _) => _ = OpenAsync(view);

        var update = new MenuFlyoutItem { Text = "Save this chart over it" };
        update.Click += (_, _) => _ = KeepAsync(view.Id, view.Name);
        var delete = new MenuFlyoutItem { Text = "Delete view" };
        delete.Click += (_, _) => _ = DoAsync(async () =>
        {
            await SavedViewsService.EditAsync(saved =>
            {
                SavedViews.Delete(saved, view.Id);
                return true;
            });
            return $"{view.Name} deleted.";
        });
        var menu = new MenuFlyout();
        menu.Items.Add(update);
        menu.Items.Add(delete);
        var options = new Button
        {
            Content = new FontIcon { Glyph = "", FontSize = 14 },
            Flyout = menu,
            Background = Ui.Brush(0),
            BorderThickness = new Thickness(0),
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetName(options, $"More for {view.Name}");
        Grid.SetColumn(options, 1);

        var row = new Grid();
        row.ColumnDefinitions.Add(new ColumnDefinition());
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.Children.Add(open);
        row.Children.Add(options);
        return row;
    }

    private Task SaveAsync() => _name.Text.Trim().Length == 0 ? Task.CompletedTask : KeepAsync(null, _name.Text.Trim());

    private Task KeepAsync(string? id, string name) => DoAsync(async () =>
    {
        // Drawings not sent yet go first, so the view holds them.
        await DesktopSession.SyncNowAsync();
        var (symbol, timeframe, view) = (_pane.Symbol, _pane.Timeframe, _pane.View);
        var windows = _windows.IsChecked == true && DesktopSession.HasChartWindows ? DesktopSession.OpenCharts(_pane) : null;
        var kept = await SavedViewsService.EditAsync(saved =>
            SavedViews.Save(saved, id, name, symbol, timeframe, view, windows, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()));
        if (kept is null)
            return id is null ? $"You have {SavedViews.Max} views, the most there can be. Delete one first." : "That view was deleted on another app.";
        if (id is null) _name.Text = "";
        return $"{name} saved.";
    });

    private Task OpenAsync(SavedView view) => DoAsync(async () =>
    {
        var (chart, windows) = await SavedViewsService.EditAsync(saved =>
        {
            var found = SavedViews.Open(saved, view.Id, _pane.View);
            SavedViews.RestoreDrawings(saved, view.Id);
            return (found, SavedViews.Windows(saved, view.Id));
        });
        if (chart is null) return "That view was deleted on another app.";
        _close();
        if (windows.Count > 0) DesktopSession.ShowCharts(chart, windows);
        else _pane.ShowChart(chart);
        await DesktopSession.SyncNowAsync();
        return "";
    });

    private async Task DoAsync(Func<Task<string>> work)
    {
        if (_busy) return;
        _busy = true;
        _save.IsEnabled = false;
        try
        {
            Say(await work());
        }
        catch (Exception)
        {
            Say("That did not go through. Check your connection and try again.");
        }
        finally
        {
            _busy = false;
            _save.IsEnabled = _name.Text.Trim().Length > 0;
        }
        await ShowAsync();
    }

    private void Say(string text)
    {
        _note.Text = text;
        _note.Visibility = text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private static TextBlock Muted(string text) => new()
    {
        Text = text,
        FontSize = 12,
        TextWrapping = TextWrapping.Wrap,
        Opacity = 0.75,
    };
}
