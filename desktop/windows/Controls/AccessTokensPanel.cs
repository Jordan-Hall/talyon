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

namespace Kedge.Desktop.Windows.Controls;

/// <summary>Tokens a member gives to their own AI assistant: listed, created and deleted, as on the website.</summary>
internal sealed partial class AccessTokensPanel : StackPanel
{
    private readonly HubClient _hub;
    private readonly string _brand;
    private readonly StackPanel _made = new() { Spacing = 8 };
    private readonly StackPanel _list = new() { Spacing = 8 };
    private readonly StackPanel _form = new() { Spacing = 8 };
    private readonly Button _start = new() { Content = "Create access token" };
    private readonly TextBlock _note = AccountPane.Text("", "KReason");

    public AccessTokensPanel(HubClient hub, string brand)
    {
        _hub = hub;
        _brand = brand;
        Spacing = 12;
        MaxWidth = 560;
        HorizontalAlignment = HorizontalAlignment.Left;
        var address = hub.Base + "/v1/mcp";
        AutomationProperties.SetLiveSetting(_note, AutomationLiveSetting.Polite);
        Children.Add(AccountPane.Text("Let an assistant that supports MCP read your account, and change only what you allow. Give it this address and an access token.", "KReason"));
        Children.Add(AccountPane.Text(address, "KRowTitle"));
        Children.Add(CopyButton("Copy address", address, "Address"));
        Children.Add(_note);
        Children.Add(_made);
        Children.Add(_list);
        Children.Add(_start);
        Children.Add(_form);
        Children.Add(AccountPane.Text("Changing your password or signing out everywhere deletes every token.", "KReason"));
        _start.Click += (_, _) => ShowForm();
        Say("");
        _ = LoadAsync();
    }

    private async Task LoadAsync()
    {
        if (_list.Children.Count == 0) _list.Children.Add(AccountPane.Text("Loading your access tokens…", "KReason"));
        try
        {
            var tokens = await _hub.AccessTokensAsync();
            _list.Children.Clear();
            foreach (var t in tokens) _list.Children.Add(Row(t));
        }
        catch (Exception e)
        {
            _list.Children.Clear();
            _list.Children.Add(AccountPane.Text("Your access tokens could not be loaded. " + HubWords.Error(e, _brand), "KReason"));
        }
    }

    private UIElement Row(AccessToken token)
    {
        var words = new StackPanel { Spacing = 2 };
        words.Children.Add(AccountPane.Text(token.Name, "KRowTitle"));
        words.Children.Add(AccountPane.Text(token.Words, "KReason"));
        var delete = new Button { Content = "Delete", VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(delete, $"Delete {token.Name}");
        var keep = new Button { Content = "Keep it", Visibility = Visibility.Collapsed, VerticalAlignment = VerticalAlignment.Center };
        var asked = false;
        delete.Click += async (_, _) =>
        {
            if (!asked)
            {
                asked = true;
                delete.Content = "Delete it";
                keep.Visibility = Visibility.Visible;
                return;
            }
            delete.IsEnabled = keep.IsEnabled = false;
            try
            {
                await _hub.DeleteAccessTokenAsync(token.Id);
                Say($"{token.Name} can no longer use your account.");
            }
            catch (Exception e)
            {
                Say("The token was not deleted. " + HubWords.Error(e, _brand));
            }
            await LoadAsync();
        };
        keep.Click += (_, _) =>
        {
            asked = false;
            delete.Content = "Delete";
            keep.Visibility = Visibility.Collapsed;
        };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { keep, delete } };
        Grid.SetColumn(buttons, 1);
        var row = new Grid { ColumnSpacing = 8 };
        row.ColumnDefinitions.Add(new ColumnDefinition());
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.Children.Add(words);
        row.Children.Add(buttons);
        return row;
    }

    private void ShowForm()
    {
        Say("");
        _start.Visibility = Visibility.Collapsed;
        var name = new TextBox { Header = "Name", PlaceholderText = "What will use it", MaxLength = AccessTokens.MaxName };
        _form.Children.Add(name);
        _form.Children.Add(AccountPane.Text("It can read your account. Also allow it to:", "KReason"));
        var boxes = new List<(string Scope, CheckBox Box)>();
        foreach (var (scope, label, hint) in AccessTokens.Permissions)
        {
            var box = new CheckBox { Content = label };
            boxes.Add((scope, box));
            _form.Children.Add(box);
            if (hint.Length == 0) continue;
            AutomationProperties.SetHelpText(box, hint);
            _form.Children.Add(AccountPane.Text(hint, "KReason"));
        }
        var lasts = new ComboBox { Header = "Lasts", SelectedIndex = -1 };
        foreach (var (_, label) in AccessTokens.Lasts) lasts.Items.Add(label);
        lasts.SelectedIndex = 2;
        var password = new PasswordBox { Header = $"Current {_brand} password" };
        var error = AccountPane.Text("", "KReason");
        AutomationProperties.SetLiveSetting(error, AutomationLiveSetting.Assertive);
        var create = new Button { Content = "Create access token", IsEnabled = false };
        var cancel = new Button { Content = "Cancel" };
        void Ready() => create.IsEnabled = name.Text.Trim().Length > 0 && password.Password.Length > 0;
        name.TextChanged += (_, _) => Ready();
        password.PasswordChanged += (_, _) => Ready();
        cancel.Click += (_, _) => HideForm();
        create.Click += async (_, _) =>
        {
            create.IsEnabled = cancel.IsEnabled = false;
            create.Content = "Creating…";
            error.Text = "";
            try
            {
                var made = await _hub.CreateAccessTokenAsync(password.Password, name.Text.Trim(),
                    boxes.Where(b => b.Box.IsChecked == true).Select(b => b.Scope), AccessTokens.Lasts[lasts.SelectedIndex].Days);
                HideForm();
                ShowMade(made);
                await LoadAsync();
            }
            catch (Exception e)
            {
                error.Text = "▲ " + HubWords.Error(e, _brand);
                cancel.IsEnabled = true;
                create.Content = "Create access token";
                Ready();
            }
        };
        _form.Children.Add(lasts);
        _form.Children.Add(password);
        _form.Children.Add(error);
        _form.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { create, cancel } });
        name.Focus(FocusState.Programmatic);
    }

    private void HideForm()
    {
        _form.Children.Clear();
        _start.Visibility = _made.Children.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        if (_start.Visibility == Visibility.Visible) _start.Focus(FocusState.Programmatic);
    }

    private void ShowMade(NewAccessToken token)
    {
        _start.Visibility = Visibility.Collapsed;
        _made.Children.Add(AccountPane.Text("Copy your token now. It is shown only here; keep it as private as your password.", "KRowTitle"));
        var box = new TextBox { Text = token.Secret, IsReadOnly = true, IsSpellCheckEnabled = false, TextWrapping = TextWrapping.Wrap };
        AutomationProperties.SetName(box, "New access token");
        _made.Children.Add(box);
        var saved = new Button { Content = "I have saved it" };
        saved.Click += (_, _) =>
        {
            _made.Children.Clear();
            _start.Visibility = Visibility.Visible;
            _start.Focus(FocusState.Programmatic);
        };
        var copy = CopyButton("Copy token", token.Secret, "Token", secret: true);
        _made.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { copy, saved } });
        copy.Focus(FocusState.Programmatic);
    }

    private Button CopyButton(string label, string text, string what, bool secret = false)
    {
        var button = new Button { Content = label };
        button.Click += (_, _) =>
        {
            try
            {
                var data = new global::Windows.ApplicationModel.DataTransfer.DataPackage();
                data.SetText(text);
                // A token stays out of Windows' clipboard history and off the user's other PCs.
                global::Windows.ApplicationModel.DataTransfer.Clipboard.SetContentWithOptions(data,
                    new global::Windows.ApplicationModel.DataTransfer.ClipboardContentOptions { IsAllowedInHistory = !secret, IsRoamable = !secret });
                Say($"{what} copied.");
            }
            catch (Exception)
            {
                Say("Copying did not work: select the text and copy it.");
            }
        };
        return button;
    }

    private void Say(string text)
    {
        _note.Text = text;
        _note.Visibility = text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }
}
