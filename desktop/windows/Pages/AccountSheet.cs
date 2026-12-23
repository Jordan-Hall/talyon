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

/// <summary>What the account button opens on every page: every account with the one in use marked, arming, and adding one (web AccountsSheet.tsx).</summary>
internal sealed partial class AccountSheet : UserControl
{
    private static AccountService Account => DesktopSession.Account;
    private readonly Action _close;
    private bool _queued;

    public AccountSheet(Action close)
    {
        _close = close;
        Loaded += (_, _) => { Account.Changed += Queue; Show(); _ = RefreshAsync(); };
        Unloaded += (_, _) => Account.Changed -= Queue;
    }

    private static async System.Threading.Tasks.Task RefreshAsync()
    {
        try { await Account.RefreshPapersAsync(); await Account.RefreshArmedAsync(); }
        catch (Exception) { /* The list keeps what it had. */ }
    }

    private void Queue()
    {
        if (_queued) return;
        _queued = true;
        if (!DispatcherQueue.TryEnqueue(() => { _queued = false; if (IsLoaded) Show(); })) _queued = false;
    }

    private string _shape = "";

    private void Show()
    {
        var active = Account.Active;
        var now = Account.Now;
        var rows = Account.Connector.Book.Accounts.Where(a => !a.Paper).Select(a => (a.Id, a.Name, Detail: $"{a.MtLogin}, {a.MtServer}", a.Kind)).ToList();
        rows.AddRange(Account.Papers.Select(p => (TradingAccount.ForPaper(p).Id, p.Name, Detail: "Pretend money, " + Money.Format(p.Id == active?.PaperId && now is not null ? now.State.Equity : p.Equity, p.Currency), "Paper")));
        var shape = string.Join("|", rows) + active?.Id + Account.Status?.Title + now?.State.Armed + Account.TradingOn + string.Join(",", Account.Armed.Select(a => a.Login + a.Words)) + Account.Auth.SignedIn;
        if (shape == _shape) return;
        _shape = shape;
        void Go(string what) { _close(); DesktopSession.Go("/settings/accounts", what); }

        var list = Make.Stack(0);
        foreach (var (id, name, detail, kind) in rows)
        {
            var here = id == active?.Id;
            var b = new Button
            {
                Content = Make.Row(Make.Stack(1, Make.Text($"{(here ? "✓ " : "")}{name}", "KRowTitle"), Make.Text(here ? $"{detail}. {Account.Status?.Title}" : detail, "KReason")), Make.Text(kind, "KReason"), line: false),
                Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), BorderThickness = new Thickness(0),
                HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Padding = new Thickness(6, 4, 6, 4),
            };
            AutomationProperties.SetName(b, here ? $"{name}, {kind}, in use. {Account.Status?.Title}" : $"Switch to {name}, {kind}");
            b.Click += (_, _) => { if (here && Account.Status?.Link == Link.Connected) _close(); else Go("use:" + id); };
            list.Children.Add(b);
        }
        var elsewhere = Account.Armed.Where(a => active is null || a.Login != active.MtLogin || now?.State.Armed != true).ToList();
        Content = Make.Stack(12, Make.Heading("Accounts"),
            rows.Count == 0 ? Make.Text("No account yet. Add one to start.") : list,
            active is null ? null : AccountPane.ArmRow(active),
            elsewhere.Count == 0 ? null : Make.Stack(0, elsewhere.Select(a => (UIElement?)Make.Row(a.Login.ToString(), a.Words, Make.Work("Disarm", () => Account.DisarmAsync(a), DesktopSession.Tell, $"Disarm {a.Login}", enabled: !a.Disarming))).Prepend(Make.Text("Trading now", "KSectionTitle")).ToArray()),
            Make.Wrapped(Make.Button("+ MT5 account", () => Go("add-mt5"), "Add an MT5 account", primary: rows.Count == 0), Make.Button("+ Paper account", () => Go("add-paper"), "Add a paper account")),
            Make.Link("All account settings", () => { _close(); DesktopSession.Go("/settings/accounts"); }),
            Account.Auth.SignedIn ? null : Make.Row(Make.Text("You are signed out.", "KReason"), Make.Button("Sign in", () => Go("sign-in")), line: false));
    }
}
