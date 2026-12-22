using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>
/// The Account screen: the MT5 account in use with its status, the other saved
/// accounts, connecting an account, logging in again, switching (which asks
/// first and names the account being left), nicknames, removing, and the brand
/// sign-in. The states and words follow docs/design/demos/account-connection.html
/// and the Android app's ConnectionsPanel.
///
/// Nothing here can trade. There is no arm switch: a connected account has
/// trading off.
/// </summary>
public sealed class AccountPane : UserControl
{
    // The whole width of the pane: on a wide window the cards and the form's fields spread out rather than sit in a narrow strip.
    private FrameworkElement? _settings;
    private readonly StackPanel _body = new() { Spacing = 16, HorizontalAlignment = HorizontalAlignment.Stretch, Padding = new Thickness(32, 24, 32, 32) };
    private AccountService Account => DesktopSession.Account;
    private string Brand => Account.BrandName;

    private string _shape = "";
    private bool _queued;
    private bool _dialogOpen;
    private TextBlock? _statusTitle;
    private TextBlock? _statusDetail;
    private TextBlock? _statusMark;
    private TextBlock? _balanceText;
    private TextBlock? _equityText;
    private TextBlock? _freeText;
    private FrameworkElement? _moneyRow;
    private StackPanel? _firstRunForm;
    private Button? _firstRunConnect;
    private TextBlock? _firstRunSignInNote;
    private readonly DispatcherTimer _armedTimer = new() { Interval = TimeSpan.FromSeconds(10) };

    public AccountPane()
    {
        Content = new ScrollViewer { VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Content = _body };
        // The pane can hold the keyboard focus itself while its contents are rebuilt (see KeepFocus).
        IsTabStop = true;
        UseSystemFocusVisuals = false;
        _armedTimer.Tick += (_, _) => _ = Account.RefreshArmedAsync();
        Loaded += (_, _) =>
        {
            _armedTimer.Start();
            _ = Account.RefreshArmedAsync();
            Account.Changed += OnChanged;
            DesktopSession.AppearanceChanged += ForceRebuild;
            ActualThemeChanged += OnThemeChanged;
            Render();
        };
        Unloaded += (_, _) =>
        {
            _armedTimer.Stop();
            Account.Changed -= OnChanged;
            DesktopSession.AppearanceChanged -= ForceRebuild;
            ActualThemeChanged -= OnThemeChanged;
        };
    }

    /// <summary>A short note for the status line: the result of something the user just did.</summary>
    public event Action<string>? Notice;

    private void OnThemeChanged(FrameworkElement sender, object args) => ForceRebuild();

    private void ForceRebuild()
    {
        _shape = "";
        Render();
    }

    private void OnChanged()
    {
        if (_queued) return;
        _queued = true;
        if (!DispatcherQueue.TryEnqueue(() =>
            {
                _queued = false;
                Render();
            })) _queued = false;
    }

    // ── Rendering ───────────────────────────────────────────────────────────

    /// <summary>Rebuilds the screen when what it is made of changed; otherwise only the live figures move.</summary>
    private void Render()
    {
        if (!IsLoaded) return;
        var book = Account.Connector.Book;
        var status = Account.Status;
        var auth = Account.Auth.State;
        var shape = string.Join("|",
            book.ActiveId, string.Join(",", book.Accounts.Select(a => a.Id + ":" + a.Name + ":" + a.ViewOnly)),
            auth.ToString(), status?.Link.ToString() ?? "", status?.Title ?? "", Account.ShowsBroker,
            string.Join(",", Account.Armed), string.Join(",", Account.BrandAccounts.Select(a => a.Id)),
            string.Join(",", Accounts.NotOnThisPc(Account.BrandAccounts, book.Accounts).Select(a => a.Id)));
        if (shape != _shape && !_dialogOpen)
        {
            _shape = shape;
            Build(book, auth);
        }
        ShowLive(status);
    }

    private void ShowLive(AccountStatus? status)
    {
        if (status is null || _statusTitle is null || _statusDetail is null || _statusMark is null) return;
        var colours = ChartColours.For(ActualTheme == ElementTheme.Dark, DesktopSession.Palette);
        // A shape as well as a colour: filled for connected, hollow for waiting, a triangle for a problem.
        var (mark, colour) = status.Link switch
        {
            Link.Connected => ("●", colours.Up),
            Link.Connecting => ("○", colours.TextMuted),
            _ => ("▲", colours.Down),
        };
        _statusMark.Text = mark;
        _statusMark.Foreground = Ui.Brush(colour);
        _statusTitle.Text = status.Title;
        _statusDetail.Text = status.Detail;

        var snapshot = Account.Snapshot;
        var shows = Account.ShowsBroker && snapshot is not null;
        if (_moneyRow is not null) _moneyRow.Visibility = shows ? Visibility.Visible : Visibility.Collapsed;
        if (shows && _balanceText is not null && _equityText is not null && _freeText is not null)
        {
            _balanceText.Text = Money.Format(snapshot!.Balance, snapshot.Currency);
            _equityText.Text = Money.Format(snapshot.Equity, snapshot.Currency);
            _freeText.Text = Money.Format(snapshot.MarginFree, snapshot.Currency);
        }
    }

    /// <summary>
    /// Rebuilding removes the control that has the focus. Windows would then
    /// move the focus to the first control in the window, the tab bar, which
    /// opens the tab it lands on. So the pane takes the focus first, and gives
    /// it to its first control once the new contents are in place.
    /// </summary>
    private bool KeepFocus()
    {
        if (XamlRoot is null) return false;
        for (var e = FocusManager.GetFocusedElement(XamlRoot) as DependencyObject; e is not null; e = VisualTreeHelper.GetParent(e))
        {
            if (!ReferenceEquals(e, this)) continue;
            Focus(FocusState.Programmatic);
            return true;
        }
        return false;
    }

    private void Build(AccountBook book, HubAuthState auth)
    {
        if (KeepFocus())
            DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
            {
                if (FocusManager.FindFirstFocusableElement(_body) is Control first) first.Focus(FocusState.Programmatic);
            });
        _body.Children.Clear();
        _statusTitle = _statusDetail = _statusMark = _balanceText = _equityText = _freeText = null;
        _moneyRow = null;

        var head = new StackPanel { Spacing = 4 };
        head.Children.Add(Text("Account", "KHeadline"));
        head.Children.Add(Text("Your MT5 account on this PC. Connecting never places a trade, and trading is off on desktop in this version.", "KReason"));
        _body.Children.Add(head);

        var signedIn = auth is HubAuthState.SignedIn;
        if (signedIn && Account.Armed.Count > 0) _body.Children.Add(ArmedCard(Account.Armed));
        var current = book.Active;

        // Accounts the brand already knows for this member: one press and the password.
        var registered = signedIn ? Accounts.NotOnThisPc(Account.BrandAccounts, book.Accounts) : new List<HubAccount>();

        if (book.Accounts.Count == 0)
        {
            if (!signedIn) _body.Children.Add(SignedOutCard(auth, firstRun: true));
            if (registered.Count > 0) _body.Children.Add(RegisteredCard(registered));
            var card = new StackPanel { Spacing = 10 };
            card.Children.Add(Text(registered.Count > 0 ? "Connect a different MT5 account" : "Connect an MT5 account", "KRowTitle"));
            card.Children.Add(Text(registered.Count > 0
                ? "For an account that is not listed above."
                : "No MT5 accounts yet. The first one you connect shows here.", "KReason"));
            // The same form across rebuilds: signing in must not lose what was typed.
            _firstRunForm ??= BuildConnectForm(signedIn, onConnected: null, out _);
            (_firstRunForm.Parent as Panel)?.Children.Remove(_firstRunForm);
            if (_firstRunConnect is not null && (string)_firstRunConnect.Content == "Connect account") _firstRunConnect.IsEnabled = signedIn;
            if (_firstRunSignInNote is not null) _firstRunSignInNote.Visibility = signedIn ? Visibility.Collapsed : Visibility.Visible;
            card.Children.Add(_firstRunForm);
            _body.Children.Add(Card(card));
        }
        else
        {
            _firstRunForm = null;
            _firstRunConnect = null;
            _firstRunSignInNote = null;
            if (current is not null) _body.Children.Add(CurrentCard(current));
            var others = book.Accounts.Where(a => a.Id != current?.Id).ToList();
            if (others.Count > 0)
            {
                var list = new StackPanel { Spacing = 0 };
                list.Children.Add(Text(current is not null ? "Other accounts" : "Saved accounts", "KSectionTitle"));
                foreach (var account in others) list.Children.Add(OtherRow(account, current));
                list.Children.Add(Gap(Text("Switching to another account disarms the one you leave. Check the account number and server before arming the new one.", "KReason"), 10));
                _body.Children.Add(Card(list));
            }
            if (registered.Count > 0) _body.Children.Add(RegisteredCard(registered));
            var add = new Button { Content = "Connect an MT5 account" };
            add.Click += async (_, _) => await ShowConnectDialogAsync();
            _body.Children.Add(add);
        }

        if (signedIn && Account.BrandAccounts.Count > 0) _body.Children.Add(_settings = SettingsCard(Account.BrandAccounts));
        _body.Children.Add(signedIn ? SignedInCard((HubAuthState.SignedIn)auth) : book.Accounts.Count > 0 ? SignedOutCard(auth, firstRun: false) : new Border());
    }

    /// <summary>The accounts the member's devices trade now, each with a Disarm that reaches that device.</summary>
    private UIElement ArmedCard(IReadOnlyList<ArmedAccount> armed)
    {
        var list = new StackPanel { Spacing = 0 };
        list.Children.Add(Text("Trading now", "KSectionTitle"));
        foreach (var account in armed)
        {
            var row = new Grid { ColumnSpacing = 8 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var words = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(Text(account.Login.ToString(), "KRowTitle"));
            words.Children.Add(Text(account.Words, "KReason"));
            row.Children.Add(words);
            var disarm = new Button { Content = account.Disarming ? "Disarming…" : "Disarm", IsEnabled = !account.Disarming, MinWidth = 96, VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetName(disarm, $"Disarm {account.Login}");
            disarm.Click += async (_, _) =>
            {
                disarm.IsEnabled = false;
                try
                {
                    await Account.DisarmAsync(account);
                }
                catch (Exception e)
                {
                    disarm.IsEnabled = true;
                    Notice?.Invoke("Not disarmed. " + e.Message);
                }
            };
            Grid.SetColumn(disarm, 1);
            row.Children.Add(disarm);
            list.Children.Add(new Border { Style = (Style)Application.Current.Resources["KDividerRow"], Child = row });
        }
        return Card(list);
    }

    /// <summary>Each account's trade management, whichever device trades it.</summary>
    private FrameworkElement SettingsCard(IReadOnlyList<HubAccount> accounts)
    {
        var list = new StackPanel { Spacing = 0 };
        list.Children.Add(Text("Trade management", "KSectionTitle"));
        list.Children.Add(Gap(Text("What you save here reaches every device that trades the account.", "KReason"), 4));
        foreach (var account in accounts)
        {
            var row = new Grid { ColumnSpacing = 8 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var words = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(Text(account.Login.ToString(), "KRowTitle"));
            words.Children.Add(Text(account.Server, "KReason"));
            row.Children.Add(words);
            var open = new Button { Content = "Settings…", MinWidth = 96, VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetName(open, $"Trade management for {account.Login}");
            open.Click += async (_, _) =>
            {
                open.IsEnabled = false;
                try
                {
                    var (version, settings) = await Account.Hub.AccountConfigAsync(account.Id);
                    if (version == 0 || settings.Count == 0) Notice?.Invoke($"{account.Login} has no saved settings yet. Connect it once in the app that trades it; its settings then appear here.");
                    else await ShowSettingsDialogAsync(account, new SavedSettings(settings));
                }
                catch (Exception e)
                {
                    Notice?.Invoke("Could not load the settings. " + SettingsError(e));
                }
                finally
                {
                    open.IsEnabled = true;
                }
            };
            Grid.SetColumn(open, 1);
            row.Children.Add(open);
            list.Children.Add(new Border { Style = (Style)Application.Current.Resources["KDividerRow"], Child = row });
        }
        return Card(list);
    }

    private string SettingsError(Exception e) => e is InvalidOperationException ? e.Message : HubWords.Error(e, Brand);

    private async Task ShowSettingsDialogAsync(HubAccount account, SavedSettings edits)
    {
        var fields = new StackPanel { Spacing = 18, Margin = new Thickness(0, 0, 16, 0) };
        var error = Text("", "KBody");
        error.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(error, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);

        var scroll = new ScrollViewer { Content = fields, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, IsTabStop = true };

        void Fill(Setting? changed = null)
        {
            // Removing the control in use would throw the keyboard out of the dialog: hold it, then give it back.
            if (changed is not null) scroll.Focus(FocusState.Programmatic);
            FrameworkElement? again = null;
            fields.Children.Clear();
            var now = edits.Now;
            foreach (var section in SavedSettings.Sections(now))
            {
                var part = new StackPanel { Spacing = 8 };
                part.Children.Add(Text(section.Title, "KSectionTitle"));
                part.Children.Add(Text(section.Words, "KReason"));
                foreach (var setting in section.Settings)
                {
                    var field = SettingField(setting, now, value =>
                    {
                        edits.Edit(setting.Path, value);
                        error.Visibility = Visibility.Collapsed;
                        if (setting.Reshapes) DispatcherQueue.TryEnqueue(() => Fill(setting));
                    });
                    if (changed is not null && setting.Path == changed.Path && setting.Kind == changed.Kind) again = field;
                    part.Children.Add(field);
                }
                fields.Children.Add(part);
            }
            fields.UpdateLayout();
            (again as Control)?.Focus(FocusState.Programmatic);
        }
        Fill();

        var panel = new Grid { MinWidth = 420, RowSpacing = 10 };
        panel.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        panel.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        panel.Children.Add(scroll);
        Grid.SetRow(error, 1);
        panel.Children.Add(error);

        var dialog = Dialog($"Trade management for {account.Login}", panel, "Save");
        // Enter in a field keeps its number; it does not save everything.
        dialog.DefaultButton = ContentDialogButton.None;
        dialog.PrimaryButtonClick += async (d, args) =>
        {
            if (!edits.Edited) return;
            var deferral = args.GetDeferral();
            d.PrimaryButtonText = "Saving…";
            d.IsPrimaryButtonEnabled = false;
            fields.IsHitTestVisible = false;
            try
            {
                await Account.Hub.SaveAccountConfigAsync(account.Id, edits);
                Notice?.Invoke($"Saved for {account.Login}. Your devices pick it up when they are next online.");
            }
            catch (Exception e)
            {
                error.Text = "▲ " + SettingsError(e);
                error.Visibility = Visibility.Visible;
                args.Cancel = true;
            }
            finally
            {
                fields.IsHitTestVisible = true;
                d.IsPrimaryButtonEnabled = true;
                d.PrimaryButtonText = "Save";
                deferral.Complete();
            }
        };
        await ShowAsync(dialog);
    }

    private static FrameworkElement SettingField(Setting setting, JsonObject now, Action<JsonNode?> edit)
    {
        switch (setting.Kind)
        {
            case SettingKind.Amount:
                var number = new NumberBox { Header = setting.Label, Value = SavedSettings.Number(now, setting) ?? double.NaN, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Hidden };
                number.ValueChanged += (_, e) => edit(double.IsFinite(e.NewValue) ? JsonValue.Create(e.NewValue) : null);
                return number;
            case SettingKind.Choice:
                var choice = new ComboBox { Header = setting.Label, HorizontalAlignment = HorizontalAlignment.Stretch };
                foreach (var (_, label) in setting.Choices) choice.Items.Add(label);
                choice.SelectedIndex = setting.Choices.ToList().FindIndex(c => c.Value == SavedSettings.Choice(now, setting));
                choice.SelectionChanged += (_, _) =>
                {
                    if (choice.SelectedIndex >= 0) edit(SavedSettings.ChoiceValue(setting, setting.Choices[choice.SelectedIndex].Value));
                };
                return choice;
            default:
                var box = new CheckBox { Content = setting.Label, IsChecked = SavedSettings.On(now, setting) };
                box.Click += (_, _) => edit(setting.Kind == SettingKind.Optional
                    ? box.IsChecked == true ? JsonValue.Create(0) : null
                    : JsonValue.Create(box.IsChecked == true));
                return box;
        }
    }

    private UIElement CurrentCard(TradingAccount account)
    {
        var panel = new StackPanel { Spacing = 8 };
        panel.Children.Add(Text("In use", "KSectionTitle"));

        var top = new Grid { ColumnSpacing = 8 };
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var name = Text(account.Name, "KRowTitle");
        name.FontSize = 20;
        top.Children.Add(name);
        var nickname = new HyperlinkButton { Style = (Style)Application.Current.Resources["KLinkButton"], Content = "Nickname", Padding = new Thickness(8, 4, 8, 4) };
        AutomationProperties.SetName(nickname, $"Nickname for {account.Name}");
        nickname.Click += async (_, _) => await ShowNicknameDialogAsync(account);
        Grid.SetColumn(nickname, 1);
        top.Children.Add(nickname);
        panel.Children.Add(top);
        panel.Children.Add(Text(AccountWords.ByLine(account), "KReason"));

        var statusRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 4, 0, 0) };
        _statusMark = new TextBlock { FontSize = 15, VerticalAlignment = VerticalAlignment.Center };
        _statusTitle = Text("", "KRowTitle");
        AutomationProperties.SetLiveSetting(_statusTitle, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        statusRow.Children.Add(_statusMark);
        statusRow.Children.Add(_statusTitle);
        panel.Children.Add(statusRow);
        _statusDetail = Text("", "KBody");
        panel.Children.Add(_statusDetail);

        var money = new Grid { ColumnSpacing = 24, Margin = new Thickness(0, 4, 0, 0) };
        for (var i = 0; i < 3; i++) money.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        _balanceText = Figure(money, 0, "Balance");
        _equityText = Figure(money, 1, "Equity");
        _freeText = Figure(money, 2, "Free margin");
        _moneyRow = money;
        panel.Children.Add(money);

        var status = Account.Status;
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 6, 0, 0) };
        var login = new Button { Content = "Log in again" };
        if (status?.Link != Link.Connected) login.Style = (Style)Application.Current.Resources["KPrimaryButton"];
        login.Click += async (_, _) => await ShowLoginDialogAsync(account, inUse: true);
        buttons.Children.Add(login);
        var remove = new HyperlinkButton { Style = (Style)Application.Current.Resources["KLinkButton"], Content = "Remove this account…" };
        remove.Click += async (_, _) => await ShowRemoveDialogAsync(account, inUse: true);
        buttons.Children.Add(remove);
        panel.Children.Add(buttons);

        panel.Children.Add(Text(account.ViewOnly
            ? "View only: the app never places, changes or closes a trade on this account. Stops and targets already at the broker still hold."
            : "Trading is off: this version of the desktop app shows the account and cannot place, change or close a trade. Stops and targets already at the broker still hold.", "KReason"));
        return Card(panel);
    }

    private static TextBlock Figure(Grid grid, int column, string label)
    {
        var cell = new StackPanel { Spacing = 2 };
        cell.Children.Add(Text(label, "KReason"));
        var value = Text("—", "KRowTitle");
        value.FontSize = 18;
        cell.Children.Add(value);
        Grid.SetColumn(cell, column);
        grid.Children.Add(cell);
        return value;
    }

    private UIElement OtherRow(TradingAccount account, TradingAccount? current)
    {
        var row = new Grid { ColumnSpacing = 8 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var names = new StackPanel { Spacing = 2 };
        names.Children.Add(Text(account.Name, "KRowTitle"));
        names.Children.Add(Text(AccountWords.ByLine(account), "KReason"));
        row.Children.Add(names);

        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
        var nickname = new HyperlinkButton { Style = (Style)Application.Current.Resources["KLinkButton"], Content = "Nickname" };
        AutomationProperties.SetName(nickname, $"Nickname for {account.Name}");
        nickname.Click += async (_, _) => await ShowNicknameDialogAsync(account);
        var remove = new HyperlinkButton { Style = (Style)Application.Current.Resources["KLinkButton"], Content = "Remove…" };
        AutomationProperties.SetName(remove, $"Remove {account.Name}");
        remove.Click += async (_, _) => await ShowRemoveDialogAsync(account, inUse: false);
        var go = new Button { Content = current is null ? "Log in" : "Switch account" };
        AutomationProperties.SetName(go, current is null ? $"Log in to {account.Name}" : $"Switch to {account.Name}");
        go.Click += async (_, _) => await ShowLoginDialogAsync(account, inUse: false);
        actions.Children.Add(nickname);
        actions.Children.Add(remove);
        actions.Children.Add(go);
        Grid.SetColumn(actions, 1);
        row.Children.Add(actions);
        return new Border { Style = (Style)Application.Current.Resources["KDividerRow"], Child = row };
    }

    /// <summary>The member's MT5 accounts the brand already has: each with "Log in", which asks only for the password.</summary>
    private UIElement RegisteredCard(List<HubAccount> registered)
    {
        var list = new StackPanel { Spacing = 0 };
        list.Children.Add(Text($"Your MT5 accounts at {Brand}", "KSectionTitle"));
        list.Children.Add(Gap(Text($"{Brand} already knows these accounts. Log in with the MT5 password: there is nothing else to fill in.", "KReason"), 4));
        foreach (var account in registered)
        {
            var row = new Grid { ColumnSpacing = 8 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var words = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(Text(account.Login.ToString(), "KRowTitle"));
            words.Children.Add(Text($"{account.Server}, {(account.Mode is "demo" or "contest" ? account.Mode : "real money")}", "KReason"));
            row.Children.Add(words);
            var go = new Button { Content = "Log in", Style = (Style)Application.Current.Resources["KPrimaryButton"], VerticalAlignment = VerticalAlignment.Center, MinWidth = 96 };
            AutomationProperties.SetName(go, $"Log in to {account.Login} on {account.Server}");
            go.Click += async (_, _) => await ShowRegisteredLoginDialogAsync(account);
            Grid.SetColumn(go, 1);
            row.Children.Add(go);
            list.Children.Add(new Border { Style = (Style)Application.Current.Resources["KDividerRow"], Child = row });
        }
        return Card(list);
    }

    /// <summary>
    /// Logging in to an account the brand already has: the account number and
    /// server are known, the connection details come from the brand's hub by
    /// themselves, so the only thing asked for is the MT5 password (and, for a
    /// live account, whether to watch it view only).
    /// </summary>
    private async Task ShowRegisteredLoginDialogAsync(HubAccount account)
    {
        var leaving = Account.Active;
        var name = $"{account.Login} on {account.Server}";
        var panel = new StackPanel { Spacing = 10, MinWidth = 400 };
        panel.Children.Add(Text(Accounts.Detail(account), "KReason"));
        var password = PasswordField(out var passwordRow, "MT5 password", "the MT5 password");
        panel.Children.Add(passwordRow);
        panel.Children.Add(Text($"Stays on this PC, encrypted. {Brand} never sees it.", "KReason"));
        var viewOnly = new CheckBox { Content = "View only" };
        if (AccountWords.LooksReal(account.Server))
        {
            panel.Children.Add(viewOnly);
            panel.Children.Add(Text("Watch this live account without the app ever placing, changing or closing a trade on it.", "KReason"));
        }
        var switching = AccountWords.Switch(leaving is null, leaving?.Name, name, Account.Snapshot?.Armed == true);
        if (switching is not null)
            panel.Children.Add(switching.Loud
                ? new Border { Style = (Style)Application.Current.Resources["KNotice"], Child = Text("▲ " + switching.Warning, "KBody") }
                : Text(switching.Warning, "KBody"));
        var error = Text("", "KBody");
        error.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(error, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);
        panel.Children.Add(error);
        panel.Children.Add(Text("Logging in never places a trade. The account starts disarmed.", "KReason"));

        var action = switching?.Action ?? "Log in";
        var dialog = Dialog($"Log in to {account.Login}", panel, action);
        dialog.PrimaryButtonClick += async (d, args) =>
        {
            var deferral = args.GetDeferral();
            d.PrimaryButtonText = "Logging in…";
            try
            {
                error.Visibility = Visibility.Collapsed;
                if (password.Password.Length == 0) throw new InvalidOperationException("Enter your MT5 password");
                var done = await Account.ConnectNewAsync(account.Login, account.Server, password.Password, "", viewOnly.IsChecked == true);
                password.Password = "";
                Notice?.Invoke($"Account saved on this PC. Logging in to the broker… ({done.Name})");
            }
            catch (Exception e)
            {
                error.Text = "▲ " + (string.IsNullOrWhiteSpace(e.Message) ? "Could not log in. Check the password and try again." : e.Message);
                error.Visibility = Visibility.Visible;
                args.Cancel = true;
            }
            finally
            {
                d.PrimaryButtonText = action;
                deferral.Complete();
            }
        };
        await ShowAsync(dialog);
    }

    /// <summary>A password box with its Show and Hide button beside it.</summary>
    private static PasswordBox PasswordField(out Grid row, string header, string what)
    {
        row = new Grid { ColumnSpacing = 8 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var password = new PasswordBox { Header = header, PasswordRevealMode = PasswordRevealMode.Hidden };
        var show = new Button { Content = "Show", VerticalAlignment = VerticalAlignment.Bottom, MinWidth = 64 };
        AutomationProperties.SetName(show, $"Show {what}");
        show.Click += (_, _) => ToggleReveal(password, show, what);
        row.Children.Add(password);
        Grid.SetColumn(show, 1);
        row.Children.Add(show);
        return password;
    }

    /// <summary>
    /// Lays cells out side by side, two to a row, when there is room, and one
    /// under another when there is not: a wide window is used, a narrow one still fits.
    /// </summary>
    private static Grid TwoUp(params FrameworkElement[] cells)
    {
        var grid = new Grid { ColumnSpacing = 24, RowSpacing = 10 };
        foreach (var cell in cells) grid.Children.Add(cell);
        var columns = 0;
        void Arrange(double width)
        {
            var wanted = width >= 720 ? 2 : 1;
            if (wanted == columns) return;
            columns = wanted;
            grid.ColumnDefinitions.Clear();
            grid.RowDefinitions.Clear();
            for (var c = 0; c < columns; c++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (var r = 0; r < (cells.Length + columns - 1) / columns; r++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            for (var i = 0; i < cells.Length; i++)
            {
                Grid.SetColumn(cells[i], i % columns);
                Grid.SetRow(cells[i], i / columns);
            }
        }
        Arrange(0);
        grid.SizeChanged += (_, e) => Arrange(e.NewSize.Width);
        return grid;
    }

    private static StackPanel Cell(params UIElement[] parts)
    {
        var cell = new StackPanel { Spacing = 6 };
        foreach (var part in parts) cell.Children.Add(part);
        return cell;
    }

    /// <summary>Opens the switch confirmation for a saved account (from the account switcher in the top bar).</summary>
    public void OpenSwitch(string accountId) => DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, async () =>
    {
        var book = Account.Connector.Book;
        var account = book.Accounts.FirstOrDefault(a => a.Id == accountId);
        if (account is not null) await ShowLoginDialogAsync(account, inUse: account.Id == book.ActiveId);
    });

    /// <summary>Opens "Connect an MT5 account" (from the account switcher in the top bar).</summary>
    /// <summary>Menu, Trade management: the card, once the screen is laid out.</summary>
    public void OpenSettings() => DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
    {
        if (_settings is { IsLoaded: true } card) card.StartBringIntoView(new BringIntoViewOptions { VerticalAlignmentRatio = 0 });
        else if (Account.Auth.SignedIn) Notice?.Invoke("No accounts with saved settings yet. Connect an MT5 account first.");
    });

    public void OpenConnect() => DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, async () =>
    {
        if (Account.Connector.Book.Accounts.Count > 0) await ShowConnectDialogAsync();
    });

    private UIElement SignedInCard(HubAuthState.SignedIn who)
    {
        var panel = new StackPanel { Spacing = 8 };
        panel.Children.Add(Text($"{Brand} account", "KSectionTitle"));
        panel.Children.Add(Text($"Signed in as {who.Email}.", "KRowTitle"));
        panel.Children.Add(Text($"Your {Brand} account tells this PC how to reach your broker's server. Your MT5 password is never sent to {Brand}.", "KReason"));
        var signOut = new Button { Content = "Sign out", Margin = new Thickness(0, 4, 0, 0) };
        AutomationProperties.SetName(signOut, $"Sign out of {Brand}");
        signOut.Click += async (_, _) =>
        {
            signOut.IsEnabled = false;
            await Account.SignOutAsync();
        };
        var assistants = new Button { Content = "AI assistants…", Margin = new Thickness(0, 4, 0, 0) };
        AutomationProperties.SetHelpText(assistants, "Access tokens that let your own AI assistant use your account");
        assistants.Click += async (_, _) =>
        {
            var tokens = new ScrollViewer { Content = new AccessTokensPanel(Account.Hub, Brand), Padding = new Thickness(0, 0, 16, 0) };
            var dialog = Dialog("AI assistants", tokens, "");
            dialog.CloseButtonText = "Close";
            dialog.DefaultButton = ContentDialogButton.None;
            await ShowAsync(dialog);
        };
        panel.Children.Add(assistants);
        var computers = new Button { Content = "Your computers' AI…", Margin = new Thickness(0, 4, 0, 0) };
        AutomationProperties.SetHelpText(computers, "Computers of yours whose AI answers on your other devices");
        computers.Click += async (_, _) =>
        {
            var own = new ScrollViewer { Content = new ComputersPanel(Account.Hub, Brand), Padding = new Thickness(0, 0, 16, 0) };
            var dialog = Dialog("Your computers' AI", own, "");
            dialog.CloseButtonText = "Close";
            dialog.DefaultButton = ContentDialogButton.None;
            await ShowAsync(dialog);
        };
        panel.Children.Add(computers);
        panel.Children.Add(signOut);
        return Card(panel);
    }

    private UIElement SignedOutCard(HubAuthState auth, bool firstRun)
    {
        var panel = new StackPanel { Spacing = 8 };
        panel.Children.Add(Text($"▲ Signed out of {Brand}", "KRowTitle"));
        if (auth is HubAuthState.Ended ended) panel.Children.Add(Text(ended.Reason, "KBody"));
        panel.Children.Add(Text(firstRun
            ? AccountWords.NeedsSignIn(Brand)
            : $"The accounts already on this PC keep working. Sign in to connect another account. Your MT5 password is never sent to {Brand}.", "KBody"));
        var signIn = new Button { Content = "Sign in", Style = (Style)Application.Current.Resources["KPrimaryButton"], Margin = new Thickness(0, 4, 0, 0) };
        AutomationProperties.SetName(signIn, $"Sign in to {Brand}");
        signIn.Click += async (_, _) => await ShowSignInDialogAsync();
        panel.Children.Add(signIn);
        var create = new HyperlinkButton { Content = "Create an account" };
        create.Click += async (_, _) => await ShowSignInDialogAsync(create: true);
        panel.Children.Add(create);
        return Card(panel);
    }

    // ── Connect an MT5 account ──────────────────────────────────────────────

    private const string ServerHint = "Type your broker's name and pick the server. It is in the email from your broker, and in MT5 under your account name.";

    /// <summary>
    /// The form: account number, server (search by broker and pick it, or type one that is
    /// not listed), password with show and hide, View only for a live server, and
    /// a nickname. One way to connect: straight to the broker from this PC.
    /// </summary>
    private StackPanel BuildConnectForm(bool signedIn, Action? onConnected, out Func<Task<bool>> submit)
    {
        var form = new StackPanel { Spacing = 10 };
        form.Children.Add(Text("Connects this PC directly to your MT5 broker.", "KReason"));

        var login = new TextBox { Header = "MT5 account number", PlaceholderText = "For example 50123456", InputScope = Scope(Microsoft.UI.Xaml.Input.InputScopeNameValue.Number), MaxLength = 18 };
        login.BeforeTextChanging += (_, e) => e.Cancel = e.NewText.Any(ch => !char.IsAsciiDigit(ch));

        // Type the broker's name and pick the server. One wrong character in a server name reads as a wrong
        // password, so the name is taken from the broker's own list, and only typed when the list lacks it.
        var server = new AutoSuggestBox { Header = "Broker or server", PlaceholderText = "Type your broker, for example IC Markets", HorizontalAlignment = HorizontalAlignment.Stretch, MaxSuggestionListHeight = 360, TextMemberPath = "Name" };
        var serverWhy = Text(ServerHint, "KReason");
        AutomationProperties.SetLiveSetting(serverWhy, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        Mt5Server? picked = null;
        var lookup = 0;
        AutomationProperties.SetName(server, "Broker or server");

        var password = PasswordField(out var passwordRow, "MT5 password", "the MT5 password");

        var name = new TextBox { Header = "Nickname (optional)", MaxLength = Accounts.NicknameMax };

        form.Children.Add(TwoUp(
            Cell(login, Text("The number your broker gave you.", "KReason")),
            Cell(server, serverWhy),
            Cell(passwordRow, Text($"Stays on this PC, encrypted. {Brand} never sees it.", "KReason")),
            Cell(name, Text("For example Main, Demo or Challenge. Left blank, it shows the account number and server.", "KReason"))));

        var viewOnly = new CheckBox { Content = "View only", Visibility = Visibility.Collapsed };
        var viewOnlyWhy = Text("Watch this live account without the app ever placing, changing or closing a trade on it.", "KReason");
        viewOnlyWhy.Visibility = Visibility.Collapsed;
        form.Children.Add(viewOnly);
        form.Children.Add(viewOnlyWhy);

        string ServerText() => (server.Text ?? "").Trim();
        // What the list said counts only while the box still holds that server.
        Mt5Server? Picked() => picked?.Name == ServerText() ? picked : null;
        void ShowViewOnly()
        {
            var live = ServerText().Length > 0 && (Picked() is { } p ? !p.Demo : AccountWords.LooksReal(ServerText()));
            viewOnly.Visibility = viewOnlyWhy.Visibility = live ? Visibility.Visible : Visibility.Collapsed;
            if (!live) viewOnly.IsChecked = false;
        }
        async Task Look(string query, int wait)
        {
            var mine = ++lookup;
            if (wait > 0) await Task.Delay(wait);
            if (mine != lookup) return;
            if (!Account.Auth.SignedIn)
            {
                serverWhy.Text = $"Sign in to {Brand} to search brokers.";
                return;
            }
            if (query.Length > 0) serverWhy.Text = "Searching…";
            try
            {
                var found = await Account.Hub.SearchMt5ServersAsync(query);
                if (mine != lookup) return;
                server.ItemsSource = found.Servers.Count > 0 ? found.Servers.Cast<object>().ToList() : found.Suggested.Cast<object>().ToList();
                server.IsSuggestionListOpen = server.FocusState != FocusState.Unfocused;
                serverWhy.Text = query.Length == 0 ? ServerHint
                    // Two letters find only a broker whose whole name that is, like XM.
                    : found.Servers.Count == 0 && query.Length < 3 ? "Type at least 3 letters."
                    : found.Servers.Count == 0 ? $"No MT5 server found for “{query}”. Try the broker's company name, or the exact server name from its email."
                    : found.Truncated ? "Many matches. Type more of the name to narrow them."
                    : ServerHint;
            }
            catch (Exception e)
            {
                if (mine == lookup) serverWhy.Text = $"Could not search brokers: {e.Message} You can type the exact server name.";
            }
        }
        // The first look, with nothing typed, only offers brokers to start from.
        server.GotFocus += (_, _) => { if (ServerText().Length == 0 && server.ItemsSource is null) _ = Look("", 0); };
        server.TextChanged += (box, e) =>
        {
            if (e.Reason != AutoSuggestionBoxTextChangeReason.UserInput) return;
            picked = null;
            ShowViewOnly();
            var typed = ServerText();
            if (typed.Length is 0 or >= 2) _ = Look(typed, typed.Length == 0 ? 0 : 300);
        };
        server.QuerySubmitted += (box, e) =>
        {
            switch (e.ChosenSuggestion)
            {
                case SuggestedBroker broker:
                    server.Text = broker.Name;
                    _ = Look(broker.Query, 0);
                    break;
                case Mt5Server found:
                    lookup++;
                    picked = found;
                    server.Text = found.Name;
                    serverWhy.Text = found.Reachable ? $"{found.Company} · {(found.Demo ? "Demo" : "Real money")}" : $"{found.Company} lists no address for this server, so it may not connect.";
                    break;
            }
            ShowViewOnly();
        };
        server.LostFocus += (_, _) => ShowViewOnly();

        var leaving = Account.Active;
        if (leaving is not null)
            form.Children.Add(Text($"This leaves {leaving.Name}: connecting a new account disconnects it first. The new account starts with trading off.", "KBody"));

        var error = Text("", "KBody");
        error.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(error, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);
        form.Children.Add(error);

        async Task<bool> Submit()
        {
            error.Visibility = Visibility.Collapsed;
            string? problem = null;
            if (!Account.Auth.SignedIn) problem = $"Sign in to {Brand} first. What you have typed is kept.";
            else if (!long.TryParse(login.Text, out var number) || number <= 0) problem = "Enter your MT5 account number";
            else if (ServerText().Length == 0) problem = "Choose your server";
            else if (password.Password.Length == 0) problem = "Enter your MT5 password";
            if (problem is null)
            {
                try
                {
                    var account = await Account.ConnectNewAsync(long.Parse(login.Text), ServerText(), password.Password, name.Text, viewOnly.IsChecked == true, Picked()?.Company ?? "");
                    password.Password = "";
                    Notice?.Invoke($"Account saved on this PC. Logging in to the broker… ({account.Name})");
                    onConnected?.Invoke();
                    return true;
                }
                catch (Exception e)
                {
                    problem = string.IsNullOrWhiteSpace(e.Message) ? "Could not connect. Check the account number, server and password, then try again." : e.Message;
                }
            }
            error.Text = "▲ " + problem;
            error.Visibility = Visibility.Visible;
            return false;
        }
        submit = Submit;

        if (onConnected is null)
        {
            // Inline (first run): the form has its own button, last.
            var connect = new Button { Content = "Connect account", Style = (Style)Application.Current.Resources["KPrimaryButton"], IsEnabled = signedIn, MinWidth = 200 };
            connect.Click += async (_, _) =>
            {
                connect.IsEnabled = false;
                connect.Content = "Connecting…";
                var ok = await Submit();
                connect.Content = "Connect account";
                connect.IsEnabled = !ok && Account.Auth.SignedIn;
            };
            form.Children.Add(connect);
            _firstRunConnect = connect;
            _firstRunSignInNote = Text($"Sign in to {Brand} first. What you have typed is kept.", "KReason");
            _firstRunSignInNote.Visibility = signedIn ? Visibility.Collapsed : Visibility.Visible;
            form.Children.Add(_firstRunSignInNote);
        }
        form.Children.Add(Text("Connecting never places a trade. The account starts disarmed.", "KReason"));
        return form;
    }

    private async Task ShowConnectDialogAsync()
    {
        if (!Account.Auth.SignedIn)
        {
            await ShowSignInDialogAsync();
            if (!Account.Auth.SignedIn) return;
        }
        var form = BuildConnectForm(signedIn: true, onConnected: () => { }, out var submit);
        form.MinWidth = Math.Clamp(ActualWidth - 160, 420, 900);
        var dialog = Dialog("Connect an MT5 account", new ScrollViewer { Content = form, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, MaxHeight = 560 }, "Connect account");
        dialog.Resources["ContentDialogMaxWidth"] = 1000.0;
        dialog.PrimaryButtonClick += async (d, args) =>
        {
            var deferral = args.GetDeferral();
            d.PrimaryButtonText = "Connecting…";
            try
            {
                if (!await submit()) args.Cancel = true;
            }
            finally
            {
                d.PrimaryButtonText = "Connect account";
                deferral.Complete();
            }
        };
        await ShowAsync(dialog);
    }

    // ── Log in again, and switch account ────────────────────────────────────

    private async Task ShowLoginDialogAsync(TradingAccount account, bool inUse)
    {
        var leaving = Account.Active;
        var armed = Account.Snapshot?.Armed == true;
        // A switch is never silent: it names the account being left, and says so loudly when that one is armed.
        var switching = AccountWords.Switch(inUse || leaving is null, leaving?.Name, account.Name, armed);
        var status = inUse ? Account.Status : null;
        // What happened last time: a refused password must be typed again; a broker that was not reached need not be.
        var last = status is { Title: "Broker login failed" } && Account.Snapshot?.BrokerError is { } reason ? AccountWords.LastLogin(reason) : ((bool PasswordRefused, string Line)?)null;
        var refused = last?.PasswordRefused == true;
        var saved = Account.Connector.HasSavedPassword(account.Id) && !refused;

        var panel = new StackPanel { Spacing = 10, MinWidth = 380 };
        panel.Children.Add(Text(AccountWords.ByLine(account), "KReason"));
        if (last is not null) panel.Children.Add(Text("▲ " + last.Value.Line, "KBody"));

        var passwordRow = new Grid { ColumnSpacing = 8 };
        passwordRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        passwordRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var password = new PasswordBox { Header = "MT5 password", PasswordRevealMode = PasswordRevealMode.Hidden };
        var show = new Button { Content = "Show", VerticalAlignment = VerticalAlignment.Bottom, MinWidth = 64 };
        AutomationProperties.SetName(show, "Show the MT5 password");
        show.Click += (_, _) => ToggleReveal(password, show, "the MT5 password");
        passwordRow.Children.Add(password);
        Grid.SetColumn(show, 1);
        passwordRow.Children.Add(show);
        panel.Children.Add(passwordRow);
        panel.Children.Add(Text(
            (refused ? "The saved password was refused, so type the current one. " : saved ? "Leave it empty to use the saved one. " : "") +
            $"Stays on this PC. {Brand} never sees it.", "KReason"));

        if (switching is not null)
        {
            if (switching.Loud)
            {
                panel.Children.Add(new Border { Style = (Style)Application.Current.Resources["KNotice"], Child = Text("▲ " + switching.Warning, "KBody") });
            }
            else panel.Children.Add(Text(switching.Warning, "KBody"));
        }

        var error = Text("", "KBody");
        error.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(error, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);
        panel.Children.Add(error);
        panel.Children.Add(Text($"{(switching is null ? "Logging in" : "Switching")} never places a trade. The account starts disarmed.", "KReason"));

        var action = switching?.Action ?? "Log in";
        var dialog = Dialog(switching is null ? $"Log in to {account.Name}" : $"Switch to {account.Name}", panel, action);
        dialog.PrimaryButtonClick += async (d, args) =>
        {
            var deferral = args.GetDeferral();
            d.PrimaryButtonText = switching is null ? "Logging in…" : "Switching…";
            try
            {
                error.Visibility = Visibility.Collapsed;
                if (password.Password.Length == 0 && !saved) throw new InvalidOperationException("Enter your MT5 password");
                var done = await Account.LogInAsync(account, password.Password);
                password.Password = "";
                Notice?.Invoke(switching is null ? $"Logging in to the broker… ({done.Name})" : $"Switched to {done.Name}. Trading is off. Logging in to the broker…");
            }
            catch (Exception e)
            {
                error.Text = "▲ " + (string.IsNullOrWhiteSpace(e.Message) ? "Could not log in. Check the password and try again." : e.Message);
                error.Visibility = Visibility.Visible;
                args.Cancel = true;
            }
            finally
            {
                d.PrimaryButtonText = action;
                deferral.Complete();
            }
        };
        await ShowAsync(dialog);
    }

    // ── Nickname and remove ─────────────────────────────────────────────────

    private async Task ShowNicknameDialogAsync(TradingAccount account)
    {
        var panel = new StackPanel { Spacing = 8, MinWidth = 340 };
        var typed = new TextBox { Header = "What you call it", Text = account.Name, MaxLength = Accounts.NicknameMax };
        panel.Children.Add(typed);
        panel.Children.Add(Text($"{AccountWords.Where(account)}. Left blank, it shows the login and server.", "KReason"));
        var dialog = Dialog("Nickname", panel, "Save nickname");
        dialog.PrimaryButtonClick += (_, _) => Account.Rename(account.Id, typed.Text);
        await ShowAsync(dialog);
    }

    private async Task ShowRemoveDialogAsync(TradingAccount account, bool inUse)
    {
        var panel = new StackPanel { Spacing = 8, MaxWidth = 460 };
        panel.Children.Add(Text(AccountWords.Remove(account), "KBody"));
        if (inUse) panel.Children.Add(Text("This is the account in use: this PC disconnects from it first.", "KBody"));
        var dialog = Dialog($"Remove {account.Name}?", panel, $"Remove {account.Name}");
        // Enter must not remove: Cancel is the default.
        dialog.DefaultButton = ContentDialogButton.Close;
        dialog.PrimaryButtonClick += (_, _) =>
        {
            Account.Remove(account.Id);
            Notice?.Invoke($"Removed {account.Name} from this PC. The broker account was not touched.");
        };
        await ShowAsync(dialog);
    }

    // ── Brand sign-in ───────────────────────────────────────────────────────

    private enum BrandStep { SignIn, Create, Forgot, Reset }

    /// <summary>Sign in (with a code when the hub asks for a second step), create an account, or reset a password.</summary>
    public async Task ShowSignInDialogAsync(bool create = false)
    {
        var step = create ? BrandStep.Create : BrandStep.SignIn;
        var name = new TextBox { Header = "Your name" };
        var toCreate = new HyperlinkButton { Content = "Create an account" };
        var toForgot = new HyperlinkButton { Content = "Forgot your password?" };
        var toSignIn = new HyperlinkButton { Content = "Back to sign in" };
        var panel = new StackPanel { Spacing = 10, MinWidth = 380 };
        var email = new TextBox { Header = "Email", InputScope = Scope(Microsoft.UI.Xaml.Input.InputScopeNameValue.EmailSmtpAddress) };
        var passwordRow = new Grid { ColumnSpacing = 8 };
        passwordRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        passwordRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var password = new PasswordBox { Header = $"{Brand} password", PasswordRevealMode = PasswordRevealMode.Hidden };
        var show = new Button { Content = "Show", VerticalAlignment = VerticalAlignment.Bottom, MinWidth = 64 };
        AutomationProperties.SetName(show, $"Show the {Brand} password");
        show.Click += (_, _) => ToggleReveal(password, show, $"the {Brand} password");
        passwordRow.Children.Add(password);
        Grid.SetColumn(show, 1);
        passwordRow.Children.Add(show);
        var passwordNote = Text($"Your {Brand} password. This is not your MT5 password.", "KReason");

        // The second step, shown only when the hub asks for it.
        var method = new ComboBox { Header = "How to confirm it is you", HorizontalAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
        var sendCode = new Button { Content = "Email me a code", Visibility = Visibility.Collapsed };
        var code = new TextBox { Header = "Code", Visibility = Visibility.Collapsed, MaxLength = 40 };
        var error = Text("", "KBody");
        error.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(error, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);

        panel.Children.Add(name);
        panel.Children.Add(email);
        panel.Children.Add(passwordRow);
        panel.Children.Add(passwordNote);
        panel.Children.Add(method);
        panel.Children.Add(sendCode);
        panel.Children.Add(code);
        panel.Children.Add(error);
        panel.Children.Add(toForgot);
        panel.Children.Add(toCreate);
        panel.Children.Add(toSignIn);

        HubChallenge? challenge = null;
        var methods = new List<string>();
        string Chosen() => method.SelectedIndex >= 0 && method.SelectedIndex < methods.Count ? methods[method.SelectedIndex] : "totp";
        void Say(string text)
        {
            error.Text = text;
            error.Visibility = Visibility.Visible;
        }
        void ShowMethod()
        {
            sendCode.Visibility = challenge is not null && Chosen() == "email" ? Visibility.Visible : Visibility.Collapsed;
            code.Header = Chosen() switch { "email" => "Code from the email", "recovery" => "Recovery code", _ => "Code from your authenticator app" };
        }
        method.SelectionChanged += (_, _) => ShowMethod();
        sendCode.Click += async (_, _) =>
        {
            if (challenge is null) return;
            sendCode.IsEnabled = false;
            try
            {
                await Account.EmailCodeAsync(challenge);
                Say("A code is on its way to your email.");
            }
            catch (Exception e)
            {
                Say("▲ " + HubWords.Error(e, Brand));
            }
            sendCode.IsEnabled = true;
        };

        var dialog = Dialog($"Sign in to {Brand}", panel, "Sign in");
        string Primary() => step switch
        {
            BrandStep.Create => "Create account",
            BrandStep.Forgot => "Email me a code",
            BrandStep.Reset => "Save new password",
            _ => challenge is null ? "Sign in" : "Verify",
        };
        static Visibility When(bool yes) => yes ? Visibility.Visible : Visibility.Collapsed;
        void Note() => passwordNote.Text = step is BrandStep.Create or BrandStep.Reset
            ? AccountWords.NewPasswordHelp(password.Password)
            : $"Your {Brand} password. This is not your MT5 password.";
        void Go(BrandStep to)
        {
            step = to;
            dialog.Title = to switch
            {
                BrandStep.Create => $"Create your {Brand} account",
                BrandStep.Forgot => "Reset your password",
                BrandStep.Reset => "Choose a new password",
                _ => $"Sign in to {Brand}",
            };
            name.Visibility = When(to == BrandStep.Create);
            passwordRow.Visibility = passwordNote.Visibility = When(to != BrandStep.Forgot);
            password.Header = to == BrandStep.Reset ? "New password" : $"{Brand} password";
            code.Visibility = When(to == BrandStep.Reset);
            code.Header = "Code from the email";
            toForgot.Visibility = toCreate.Visibility = When(to == BrandStep.SignIn);
            toSignIn.Visibility = When(to != BrandStep.SignIn);
            error.Visibility = Visibility.Collapsed;
            dialog.PrimaryButtonText = Primary();
            Note();
        }
        password.PasswordChanged += (_, _) => Note();
        toCreate.Click += (_, _) => Go(BrandStep.Create);
        toForgot.Click += (_, _) => Go(BrandStep.Forgot);
        toSignIn.Click += (_, _) =>
        {
            password.Password = code.Text = "";
            challenge = null;
            email.IsEnabled = true;
            method.Visibility = sendCode.Visibility = Visibility.Collapsed;
            Go(BrandStep.SignIn);
        };
        Go(step);
        dialog.PrimaryButtonClick += async (d, args) =>
        {
            var deferral = args.GetDeferral();
            error.Visibility = Visibility.Collapsed;
            try
            {
                static void Check(string? problem)
                {
                    if (problem is not null) throw new InvalidOperationException(problem);
                }
                if (step == BrandStep.Create)
                {
                    Check(AccountWords.NameProblem(name.Text) ?? AccountWords.EmailProblem(email.Text) ?? AccountWords.NewPasswordProblem(password.Password));
                    d.PrimaryButtonText = "Creating your account…";
                    await Account.RegisterAsync(name.Text, email.Text, password.Password);
                    Notice?.Invoke($"Your {Brand} account is ready. Next, connect your MT5 account.");
                    return;
                }
                if (step == BrandStep.Forgot)
                {
                    Check(AccountWords.EmailProblem(email.Text));
                    args.Cancel = true;
                    d.PrimaryButtonText = "Sending…";
                    await Account.ForgotPasswordAsync(email.Text);
                    password.Password = code.Text = "";
                    Go(BrandStep.Reset);
                    Say($"If {email.Text.Trim()} has an account, we have emailed it a code.");
                    return;
                }
                if (step == BrandStep.Reset)
                {
                    Check((string.IsNullOrWhiteSpace(code.Text) ? "Enter the code from the email." : null) ?? AccountWords.NewPasswordProblem(password.Password));
                    args.Cancel = true;
                    d.PrimaryButtonText = "Saving…";
                    await Account.ResetPasswordAsync(email.Text, code.Text, password.Password);
                    password.Password = code.Text = "";
                    Go(BrandStep.SignIn);
                    Say("Password changed, and every device signed out. Sign in with the new one.");
                    return;
                }
                if (challenge is null)
                {
                    Check(AccountWords.EmailProblem(email.Text));
                    if (password.Password.Length == 0) throw new InvalidOperationException($"Enter your {Brand} password");
                    d.PrimaryButtonText = "Signing in…";
                    challenge = await Account.SignInAsync(email.Text, password.Password);
                    password.Password = "";
                    if (challenge is not null)
                    {
                        // A code is still needed: keep the dialog and ask for it.
                        args.Cancel = true;
                        methods.Clear();
                        methods.AddRange(challenge.Methods.Count > 0 ? challenge.Methods : new[] { "totp" });
                        method.Items.Clear();
                        foreach (var m in methods)
                            method.Items.Add(m switch { "totp" => "Authenticator app", "email" => "A code by email", "recovery" => "A recovery code", _ => m });
                        method.SelectedIndex = 0;
                        email.IsEnabled = false;
                        passwordRow.Visibility = passwordNote.Visibility = Visibility.Collapsed;
                        method.Visibility = methods.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
                        code.Visibility = Visibility.Visible;
                        toForgot.Visibility = toCreate.Visibility = Visibility.Collapsed;
                        toSignIn.Visibility = Visibility.Visible;
                        ShowMethod();
                        Say("One more step: enter your code.");
                        d.PrimaryButtonText = "Verify";
                        code.Focus(FocusState.Programmatic);
                        return;
                    }
                }
                else
                {
                    if (string.IsNullOrWhiteSpace(code.Text)) throw new InvalidOperationException("Enter the code");
                    d.PrimaryButtonText = "Verifying…";
                    await Account.AnswerAsync(challenge, Chosen(), code.Text);
                }
                Notice?.Invoke($"Signed in to {Brand}.");
            }
            catch (Exception e)
            {
                Say("▲ " + (e is HubError ? HubWords.Error(e, Brand) : e.Message));
                args.Cancel = true;
            }
            finally
            {
                if (args.Cancel) d.PrimaryButtonText = Primary();
                deferral.Complete();
            }
        };
        await ShowAsync(dialog);
    }

    // ── Small pieces ────────────────────────────────────────────────────────

    private ContentDialog Dialog(string title, UIElement content, string primary)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            RequestedTheme = ActualTheme,
            Title = title,
            Content = content,
            PrimaryButtonText = primary,
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        // The dialog's main button in the brand's accent, not the Windows one.
        var brand = DesktopSession.Brand;
        var dark = ActualTheme == ElementTheme.Dark;
        try
        {
            var accent = Ui.Colour(Argb.Parse(dark ? brand.AccentDark : brand.AccentLight));
            var onAccent = new SolidColorBrush(Ui.Colour(Argb.Parse(dark ? brand.OnAccentDark : brand.OnAccentLight)));
            dialog.Resources["AccentButtonBackground"] = new SolidColorBrush(accent);
            dialog.Resources["AccentButtonBackgroundPointerOver"] = new SolidColorBrush(accent) { Opacity = 0.9 };
            dialog.Resources["AccentButtonBackgroundPressed"] = new SolidColorBrush(accent) { Opacity = 0.8 };
            dialog.Resources["AccentButtonForeground"] = onAccent;
            dialog.Resources["AccentButtonForegroundPointerOver"] = onAccent;
            dialog.Resources["AccentButtonForegroundPressed"] = onAccent;
        }
        catch (FormatException)
        {
            // A brand colour that is not #RRGGBB: keep the default accent.
        }
        return dialog;
    }

    /// <summary>One dialog at a time; the screen behind is rebuilt when it closes.</summary>
    private async Task ShowAsync(ContentDialog dialog)
    {
        if (_dialogOpen) return;
        _dialogOpen = true;
        try
        {
            await dialog.ShowAsync();
        }
        finally
        {
            _dialogOpen = false;
            ForceRebuild();
        }
    }

    private static void ToggleReveal(PasswordBox box, Button button, string what)
    {
        var showing = box.PasswordRevealMode == PasswordRevealMode.Visible;
        box.PasswordRevealMode = showing ? PasswordRevealMode.Hidden : PasswordRevealMode.Visible;
        button.Content = showing ? "Show" : "Hide";
        AutomationProperties.SetName(button, $"{(showing ? "Show" : "Hide")} {what}");
    }

    private static Microsoft.UI.Xaml.Input.InputScope Scope(Microsoft.UI.Xaml.Input.InputScopeNameValue value)
    {
        var scope = new Microsoft.UI.Xaml.Input.InputScope();
        scope.Names.Add(new Microsoft.UI.Xaml.Input.InputScopeName(value));
        return scope;
    }

    internal static TextBlock Text(string text, string style) =>
        new() { Text = text, Style = (Style)Application.Current.Resources[style], TextWrapping = TextWrapping.Wrap };

    internal static Border Card(UIElement child) => new() { Style = (Style)Application.Current.Resources["KCard"], Child = child };

    private static FrameworkElement Gap(FrameworkElement element, double top)
    {
        element.Margin = new Thickness(0, top, 0, 0);
        return element;
    }
}
