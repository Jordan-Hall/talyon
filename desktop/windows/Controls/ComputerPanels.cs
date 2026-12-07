using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>The member's own computers, whose AI answers on their other devices: listed, added and removed.</summary>
internal sealed partial class ComputersPanel : StackPanel
{
    private readonly OwnComputers _api;
    private readonly string _brand;
    private readonly string _hub;
    private readonly StackPanel _list = new() { Spacing = 8 };
    private readonly StackPanel _form = new() { Spacing = 8 };
    private readonly Button _start = new() { Content = "Add a computer" };
    private readonly TextBlock _note = AccountPane.Text("", "KReason");

    public ComputersPanel(HubClient hub, string brand)
    {
        _api = hub.Computers;
        _brand = brand;
        _hub = hub.Base;
        Spacing = 12;
        Width = 440;
        AutomationProperties.SetLiveSetting(_note, AutomationLiveSetting.Polite);
        Children.Add(AccountPane.Text("Ask the AI installed on your own computer from any of your devices. It uses your subscription; your sign-in stays on that computer.", "KReason"));
        Children.Add(_note);
        Children.Add(_list);
        Children.Add(_start);
        Children.Add(_form);
        _start.Click += (_, _) => ShowForm();
        Say("");
        _ = LoadAsync();
    }

    private async Task LoadAsync()
    {
        if (_list.Children.Count == 0) _list.Children.Add(AccountPane.Text("Loading your computers…", "KReason"));
        try
        {
            var computers = await _api.ListAsync();
            _list.Children.Clear();
            foreach (var c in computers) _list.Children.Add(Row(c));
        }
        catch (Exception e)
        {
            _list.Children.Clear();
            _list.Children.Add(AccountPane.Text("Your computers could not be loaded. " + HubWords.Error(e, _brand), "KReason"));
        }
    }

    private UIElement Row(OwnComputer computer)
    {
        var words = new StackPanel { Spacing = 2 };
        words.Children.Add(AccountPane.Text(computer.Name, "KRowTitle"));
        words.Children.Add(AccountPane.Text(computer.Words, "KReason"));
        var remove = new Button { Content = "Remove", VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(remove, $"Remove {computer.Name}");
        var keep = new Button { Content = "Keep it", Visibility = Visibility.Collapsed, VerticalAlignment = VerticalAlignment.Center };
        var asked = false;
        remove.Click += async (_, _) =>
        {
            if (!asked)
            {
                asked = true;
                remove.Content = "Remove it";
                keep.Visibility = Visibility.Visible;
                return;
            }
            remove.IsEnabled = keep.IsEnabled = false;
            try
            {
                await _api.RemoveAsync(computer.Id);
                Say($"{computer.Name} can no longer use your account.");
            }
            catch (Exception e)
            {
                Say("The computer was not removed. " + HubWords.Error(e, _brand));
            }
            await LoadAsync();
        };
        keep.Click += (_, _) =>
        {
            asked = false;
            remove.Content = "Remove";
            keep.Visibility = Visibility.Collapsed;
        };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { keep, remove } };
        Grid.SetColumn(buttons, 1);
        var row = new Grid { ColumnSpacing = 8 };
        row.ColumnDefinitions.Add(new ColumnDefinition());
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.Children.Add(words);
        row.Children.Add(buttons);
        return row;
    }

    /// <summary>The code a computer shows, then whose computer it is, then the password.</summary>
    private void ShowForm()
    {
        Say("");
        _start.Visibility = Visibility.Collapsed;
        var code = new TextBox { Header = "Code", PlaceholderText = "The code the computer app shows", MaxLength = 12, IsSpellCheckEnabled = false };
        var question = AccountPane.Text("", "KBody");
        var password = new PasswordBox { Header = $"Current {_brand} password" };
        question.Visibility = password.Visibility = Visibility.Collapsed;
        var error = AccountPane.Text("", "KReason");
        AutomationProperties.SetLiveSetting(error, AutomationLiveSetting.Assertive);
        var next = new Button { Content = "Continue", IsEnabled = false };
        var cancel = new Button { Content = "Cancel" };
        string? found = null;
        void Ready() => next.IsEnabled = found is null ? code.Text.Trim().Length > 0 : password.Password.Length > 0;
        code.TextChanged += (_, _) => Ready();
        password.PasswordChanged += (_, _) => Ready();
        cancel.Click += (_, _) => HideForm();
        next.Click += async (_, _) =>
        {
            next.IsEnabled = cancel.IsEnabled = false;
            error.Text = "";
            try
            {
                if (found is null)
                {
                    found = await _api.LookAsync(code.Text.Trim());
                    code.Visibility = Visibility.Collapsed;
                    question.Text = $"Add {found}? It will be able to read your account and journal. It cannot change settings, arm a device or trade. Only continue if this code is on a computer of yours.";
                    question.Visibility = password.Visibility = Visibility.Visible;
                    next.Content = "Add computer";
                    password.Focus(FocusState.Programmatic);
                }
                else
                {
                    await _api.PairAsync(code.Text.Trim(), password.Password);
                    HideForm();
                    Say($"{found} was added.");
                    await LoadAsync();
                }
            }
            catch (Exception e)
            {
                error.Text = "▲ " + HubWords.Error(e, _brand);
            }
            cancel.IsEnabled = true;
            Ready();
        };
        _form.Children.Add(InstallHelp());
        foreach (var c in new UIElement[] { code, question, password, error }) _form.Children.Add(c);
        _form.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { next, cancel } });
        code.Focus(FocusState.Programmatic);
    }

    private Expander InstallHelp()
    {
        var steps = new StackPanel { Spacing = 8 };
        steps.Children.Add(AccountPane.Text("On the computer that has Claude Code, run its command. It shows a code and waits. After that it starts by itself when you sign in to that computer.", "KReason"));
        foreach (var (name, where, command) in OwnComputers.InstallCommands(_hub))
        {
            var text = AccountPane.Text(command, "KReason");
            text.IsTextSelectionEnabled = true;
            var copy = new Button { Content = $"Copy the {name} command" };
            copy.Click += (_, _) =>
            {
                try
                {
                    var data = new global::Windows.ApplicationModel.DataTransfer.DataPackage();
                    data.SetText(command);
                    global::Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(data);
                    Say($"{name} command copied.");
                }
                catch (Exception)
                {
                    Say("Copying did not work: select the command and copy it.");
                }
            };
            steps.Children.Add(AccountPane.Text($"{name}, in {where}", "KBody"));
            steps.Children.Add(text);
            steps.Children.Add(copy);
        }
        steps.Children.Add(AccountPane.Text("There is no Mac version yet.", "KReason"));
        return new Expander { Header = "Set up the computer first", Content = steps, HorizontalAlignment = HorizontalAlignment.Stretch };
    }

    private void HideForm()
    {
        _form.Children.Clear();
        _start.Visibility = Visibility.Visible;
        _start.Focus(FocusState.Programmatic);
    }

    private void Say(string text)
    {
        _note.Text = text;
        _note.Visibility = text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }
}

/// <summary>
/// A conversation, beside the chart, with the AI on the member's own computer.
/// Anything it suggests waits for a click here.
/// </summary>
internal sealed partial class ComputerDock : Grid
{
    private readonly Func<IReadOnlyList<string>> _symbols;
    private readonly Func<string, double, string> _price;
    private readonly Func<JsonObject> _context;
    private readonly Func<Suggestion, Task> _accept;
    private readonly ComboBox _chat = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox _computer = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox _model = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly Button _delete = new() { Content = "Delete" };
    private readonly StackPanel _log = new() { Spacing = 10 };
    private readonly ScrollViewer _scroll;
    private readonly TextBlock _live = Line("");
    private readonly TextBlock _error = Line("");
    private readonly TextBox _text = new() { PlaceholderText = "Ask about this chart", AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MaxLength = 4000, MaxHeight = 120 };
    private readonly Button _send = new() { Content = "Send" };
    private readonly StackPanel _ask = new() { Spacing = 8 };
    private readonly StackPanel _pick = new() { Spacing = 6 };
    private readonly List<ComputerEvent> _events = new();
    private readonly Dictionary<string, Button[]> _waiting = new();
    private List<OwnComputer> _computers = new();
    private List<ComputerThread> _threads = new();
    private OwnComputer? _on;
    private string _thread = "";
    private bool _running, _busy, _filling, _asked, _open;
    private int _follow;

    public ComputerDock(Func<IReadOnlyList<string>> symbols, Func<string, double, string> price, Func<JsonObject> context, Func<Suggestion, Task> accept, Action close)
    {
        (_symbols, _price, _context, _accept) = (symbols, price, context, accept);
        Padding = new Thickness(12);
        RowSpacing = 8;
        Width = 340;
        Background = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["KSurfaceBrush"];
        for (var i = 0; i < 4; i++) RowDefinitions.Add(new RowDefinition { Height = i == 2 ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });

        var head = new Grid();
        head.ColumnDefinitions.Add(new ColumnDefinition());
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        head.Children.Add(new TextBlock { Text = "Your computer's AI", FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
        var shut = new Button { Content = new FontIcon { Glyph = "", FontSize = 12 } };
        AutomationProperties.SetName(shut, "Close your computer's AI");
        shut.Click += (_, _) => close();
        SetColumn(shut, 1);
        head.Children.Add(shut);
        Children.Add(head);

        AutomationProperties.SetName(_chat, "Chat");
        AutomationProperties.SetName(_computer, "Computer");
        AutomationProperties.SetName(_model, "Model");
        AutomationProperties.SetName(_text, "Ask about this chart");
        AutomationProperties.SetLiveSetting(_error, AutomationLiveSetting.Assertive);
        foreach (var c in new UIElement[] { _error, _chat, _computer, _model, _delete }) _pick.Children.Add(c);
        SetRow(_pick, 1);
        Children.Add(_pick);

        _scroll = new ScrollViewer { Content = _log };
        SetRow(_scroll, 2);
        Children.Add(_scroll);

        _ask.Children.Add(_text);
        _ask.Children.Add(_send);
        SetRow(_ask, 3);
        Children.Add(_ask);

        _chat.SelectionChanged += (_, _) => { if (!_filling) Open(_chat.SelectedIndex > 0 ? _threads[_chat.SelectedIndex - 1].Id : ""); };
        _computer.SelectionChanged += (_, _) =>
        {
            var ready = _computers.Where(c => c.Ready is not null).ToList();
            if (!_filling && _computer.SelectedIndex >= 0 && _computer.SelectedIndex < ready.Count) _ = UseAsync(ready[_computer.SelectedIndex]);
        };
        _delete.Click += (_, _) => _ = DeleteAsync();
        _send.Click += (_, _) => _ = SendAsync();
        _text.TextChanged += (_, _) => Show();
        _text.PreviewKeyDown += (_, e) =>
        {
            var shift = Microsoft.UI.Input.InputKeyboardSource.GetKeyStateForCurrentThread(global::Windows.System.VirtualKey.Shift).HasFlag(global::Windows.UI.Core.CoreVirtualKeyStates.Down);
            if (e.Key != global::Windows.System.VirtualKey.Enter || shift) return;
            e.Handled = true;
            if (!_running) _ = SendAsync();
        };
        Loaded += (_, _) => { _open = true; _ = FindAsync(); };
        Unloaded += (_, _) => { _open = false; _follow++; };
        Show();
    }

    private static OwnComputers Api => DesktopSession.Account.Hub.Computers;

    private static TextBlock Line(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, FontSize = 13 };

    private static TextBlock Quiet(string text)
    {
        var line = Line(text);
        line.Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["KTextMutedBrush"];
        return line;
    }

    /// <summary>Looks until one can answer, so a computer being switched on appears by itself.</summary>
    private async Task FindAsync()
    {
        var follow = ++_follow;
        while (_open && follow == _follow)
        {
            _log.Children.Clear();
            if (DesktopSession.Account.Auth.State is not HubAuthState.SignedIn)
            {
                _log.Children.Add(Line("Sign in on the Account page to use the AI on your own computer."));
            }
            else
            {
                try
                {
                    _computers = await Api.ListAsync();
                    if (!_open || follow != _follow) return;
                    Fail(null);
                    if (_computers.FirstOrDefault(c => c.Ready is not null) is { } found)
                    {
                        await UseAsync(found);
                        return;
                    }
                    _log.Children.Clear();
                    foreach (var c in _computers) _log.Children.Add(Line($"{c.Name}: {c.Words}"));
                    if (_computers.Count == 0)
                        _log.Children.Add(Line("Use the AI you already have on your own computer. It answers here with your subscription, and your sign-in stays on that computer. Add a computer on the Account page."));
                }
                catch (Exception e)
                {
                    if (!_open || follow != _follow) return;
                    Fail(e);
                }
            }
            await Task.Delay(5_000);
        }
    }

    private async Task UseAsync(OwnComputer computer)
    {
        _on = computer;
        _thread = "";
        _filling = true;
        var ready = _computers.Where(c => c.Ready is not null).ToList();
        _computer.Items.Clear();
        foreach (var c in ready) _computer.Items.Add(c.Name);
        _computer.SelectedIndex = ready.IndexOf(computer);
        _model.Items.Clear();
        _model.Items.Add("Its usual model");
        foreach (var m in computer.Ready!.Models) _model.Items.Add(m.Length > 0 ? char.ToUpperInvariant(m[0]) + m[1..] : m);
        _model.SelectedIndex = 0;
        _filling = false;
        Open("");
        await RunAsync(LoadThreadsAsync);
    }

    private async Task LoadThreadsAsync()
    {
        if (_on is not { } on) return;
        var threads = await Api.ThreadsAsync(on.Id);
        if (on != _on) return;
        _threads = threads;
        _filling = true;
        _chat.Items.Clear();
        _chat.Items.Add("New chat");
        foreach (var t in threads) _chat.Items.Add((t.Title.Length > 0 ? t.Title : "Untitled") + (t.Running ? ", answering" : ""));
        _chat.SelectedIndex = threads.FindIndex(t => t.Id == _thread) + 1;
        _filling = false;
    }

    private void Open(string thread)
    {
        _thread = thread;
        _asked = _running = false;
        _events.Clear();
        _waiting.Clear();
        _log.Children.Clear();
        _live.Text = "";
        _follow++;
        if (_on is { Ready: { } tool } on && thread.Length == 0)
            _log.Children.Add(Quiet($"{tool.Name} on {on.Name} answers. It is sent this chart's candles and can read your account. It can suggest changes; nothing happens until you accept. It is not financial advice."));
        if (thread.Length > 0) _ = FollowAsync(_follow, thread);
        Show();
    }

    private async Task FollowAsync(int follow, string thread)
    {
        if (_on is not { } on) return;
        long seq = 0, seen = 0;
        var wait = 0;
        var failing = false;
        while (_open && follow == _follow)
        {
            try
            {
                var r = await Api.EventsAsync(on.Id, thread, seq, seen, _running, wait);
                if (!_open || follow != _follow) return;
                (seq, seen, wait) = (r.Seq, r.LiveLen, 15);
                var bottom = _scroll.VerticalOffset >= _scroll.ScrollableHeight - 40;
                _log.Children.Remove(_live);
                foreach (var e in r.Events) Add(e);
                _running = r.Running;
                _live.Text = r.Live.Length > 0 ? r.Live : r.Running ? "Thinking…" : "";
                if (_live.Text.Length > 0) _log.Children.Add(_live);
                if (failing) Fail(null);
                failing = false;
                Show();
                if (bottom && (r.Events.Count > 0 || r.Live.Length > 0))
                {
                    _scroll.UpdateLayout();
                    _scroll.ChangeView(null, _scroll.ScrollableHeight, null);
                }
                await Task.Delay(r.Running ? 500 : 1_000);
            }
            catch (Exception e)
            {
                if (!_open || follow != _follow) return;
                failing = true;
                Fail(e);
                if (e is HubError { Code: >= 400 and < 500 and not 408 and not 409 and not 429 }) return;
                await Task.Delay(5_000);
            }
        }
    }

    private void Add(ComputerEvent e)
    {
        if (_events.Count > 0 && e.Seq <= _events[^1].Seq) return;
        _events.Add(e);
        switch (e.Kind)
        {
            case "user":
                _log.Children.Add(new Border
                {
                    Child = Line(e.Text),
                    Padding = new Thickness(10, 8, 10, 8),
                    CornerRadius = new CornerRadius(8),
                    Background = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["KBackgroundBrush"],
                });
                break;
            case "text": _log.Children.Add(Line(e.Text)); break;
            case "error": _log.Children.Add(Line("▲ " + e.Text)); break;
            case "stopped": _log.Children.Add(Quiet("Stopped.")); break;
            case "tool" when !e.Name.StartsWith("propose_", StringComparison.Ordinal):
                var name = e.Name.StartsWith("get_", StringComparison.Ordinal) ? e.Name[4..] : e.Name.StartsWith("list_", StringComparison.Ordinal) ? e.Name[5..] : e.Name;
                _log.Children.Add(Quiet("Looked up " + name.Replace('_', ' ')));
                break;
            case "proposal": AddProposal(e); break;
            case "decided":
                if (_waiting.Remove(e.Id, out var buttons) && buttons[0].Parent is StackPanel row && row.Parent is StackPanel card)
                {
                    card.Children.Remove(row);
                    card.Children.Add(Quiet(e.Accepted ? "Accepted" : "Declined"));
                }
                break;
        }
    }

    private void AddProposal(ComputerEvent e)
    {
        var s = Suggestions.Read(e.Name, e.Args, _symbols(), DateTimeOffset.UtcNow.ToUnixTimeSeconds());
        var card = new StackPanel { Spacing = 8 };
        card.Children.Add(Line(s is null ? "It suggested something that cannot be done on this chart." : Suggestions.Words(s, _price)));
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var yes = new Button { Content = s is null ? "" : Suggestions.Action(s) };
        var no = new Button { Content = "Decline" };
        void Decide(bool accept)
        {
            if (_on is not { } on) return;
            var thread = _thread;
            yes.IsEnabled = no.IsEnabled = false;
            _ = RunAsync(async () =>
            {
                try
                {
                    // Claimed on the computer first, so two devices cannot both carry it out.
                    await Api.DecideAsync(on.Id, thread, e.Id, accept);
                }
                catch (Exception)
                {
                    yes.IsEnabled = no.IsEnabled = true;
                    throw;
                }
                if (accept && s is not null) await _accept(s);
            });
        }
        yes.Click += (_, _) => Decide(true);
        no.Click += (_, _) => Decide(false);
        if (s is not null) row.Children.Add(yes);
        row.Children.Add(no);
        card.Children.Add(row);
        _waiting[e.Id] = new[] { no };
        _log.Children.Add(new Border
        {
            Child = card,
            Padding = new Thickness(10),
            CornerRadius = new CornerRadius(8),
            BorderThickness = new Thickness(1),
            BorderBrush = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["KOutlineBrush"],
        });
    }

    private Task SendAsync()
    {
        if (_on is not { } on || _busy) return Task.CompletedTask;
        if (_running)
        {
            var running = _thread;
            return RunAsync(() => Api.StopAsync(on.Id, running));
        }
        var said = _text.Text.Trim();
        if (said.Length == 0) return Task.CompletedTask;
        return RunAsync(async () =>
        {
            var model = _model.SelectedIndex > 0 ? on.Ready!.Models[_model.SelectedIndex - 1] : null;
            var context = _context();
            var thread = _thread.Length > 0 ? _thread : await Api.NewThreadAsync(on.Id, model);
            await Api.SendAsync(on.Id, thread, said, context);
            _text.Text = "";
            if (_thread != thread) Open(thread);
            await LoadThreadsAsync();
        });
    }

    private Task DeleteAsync()
    {
        if (_on is not { } on || _thread.Length == 0) return Task.CompletedTask;
        if (!_asked)
        {
            _asked = true;
            Show();
            return Task.CompletedTask;
        }
        var thread = _thread;
        return RunAsync(async () =>
        {
            await Api.DeleteAsync(on.Id, thread);
            Open("");
            await LoadThreadsAsync();
        });
    }

    private async Task RunAsync(Func<Task> work)
    {
        _busy = true;
        Fail(null);
        Show();
        try
        {
            await work();
        }
        catch (Exception e)
        {
            Fail(e);
        }
        finally
        {
            _busy = false;
            Show();
        }
    }

    private void Fail(Exception? e)
    {
        _error.Text = e is null ? "" : "▲ " + HubWords.Error(e, DesktopSession.Brand.Name);
        _error.Visibility = e is null ? Visibility.Collapsed : Visibility.Visible;
    }

    private void Show()
    {
        static Visibility If(bool yes) => yes ? Visibility.Visible : Visibility.Collapsed;
        var on = _on is not null;
        _ask.Visibility = If(on);
        _chat.Visibility = If(on);
        _model.Visibility = If(on && _thread.Length == 0);
        _computer.Visibility = If(on && _thread.Length == 0 && _computer.Items.Count > 1);
        _delete.Visibility = If(on && _thread.Length > 0);
        _delete.Content = _asked ? "Delete this chat" : "Delete";
        _delete.IsEnabled = !_busy;
        _send.Content = _running ? "Stop" : _busy ? "Sending…" : "Send";
        _send.IsEnabled = !_busy && (_running || _text.Text.Trim().Length > 0);
        _error.Visibility = If(_error.Text.Length > 0);
    }
}
