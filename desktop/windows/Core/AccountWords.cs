using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>How the account in use is getting on.</summary>
public enum Link
{
    Connected,
    Connecting,
    Down,
}

/// <summary>The account card's status, in the words the card shows.</summary>
public sealed record AccountStatus(Link Link, string Title, string Detail, bool Armed = false);

/// <summary>What switching to another account says before it happens.</summary>
public sealed record SwitchWords(string Warning, string Action, bool Loud);

/// <summary>
/// The words of the account screens: the Android app's (ui/ConnectionsPanel.kt,
/// ui/ConnectMt5.kt) with the changes agreed in
/// docs/design/demos/account-connection.html, and "PC" where the phone says "phone".
/// </summary>
public static class AccountWords
{
    /// <summary>
    /// The account card's status. A broker that turned the login down says why,
    /// and the way out is always the same button: log in again.
    /// </summary>
    public static AccountStatus Status(
        bool connected, bool brokerUp, double balance, string currency,
        string? brokerMessage, string? sessionError, string? engineError, bool engineRunning,
        long expectedLogin = 0, long engineLogin = 0)
    {
        const string fix = "Log in again to re-enter the password, or check the login and server.";
        // The connection on this PC is on a different account from the one this
        // card names: never "Connected", and never another account's balance.
        if (connected && expectedLogin > 0 && engineLogin > 0 && expectedLogin != engineLogin)
            return new AccountStatus(Link.Down, "Not on this account",
                $"This PC is still connected to {engineLogin}. Log in again to move it to this account. Do not arm until this card says Connected.");
        if (connected && brokerUp)
            return new AccountStatus(Link.Connected, "Connected", $"Balance {Money.Format(balance, currency)}");
        if (!string.IsNullOrWhiteSpace(engineError))
            return new AccountStatus(Link.Down, "Not connected", $"{engineError.TrimEnd('.')}. {fix}");
        if (connected && !string.IsNullOrWhiteSpace(brokerMessage))
            return new AccountStatus(Link.Down, "Broker login failed", $"{brokerMessage.TrimEnd('.')}. {fix}");
        if (connected)
            return new AccountStatus(Link.Connecting, "Logging in to the broker…", "This can take up to a minute.");
        if (!string.IsNullOrWhiteSpace(sessionError) && !engineRunning)
            return new AccountStatus(Link.Down, "Not connected", $"{sessionError.TrimEnd('.')}. {fix}");
        if (engineRunning)
            return new AccountStatus(Link.Connecting, "Connecting…", "Starting the connection on this PC.");
        return new AccountStatus(Link.Down, "Not connected", "Log in to connect this account.");
    }

    /// <summary>
    /// Null when <paramref name="inUse"/> (logging in to the same account is not
    /// a switch). An armed account being left is named in the warning and on the
    /// button, so nobody leaves one armed, or arms another, by accident.
    /// </summary>
    public static SwitchWords? Switch(bool inUse, string? leavingName, string toName, bool armed, bool leavingPaper = false, bool toPaper = false)
    {
        if (inUse) return null;
        var leaving = string.IsNullOrWhiteSpace(leavingName) ? "the account in use" : leavingName;
        var next = toPaper ? $"{toName} uses pretend money." : $"{toName} starts disarmed until you arm it.";
        // Leaving a paper account stops nothing that a broker holds.
        return armed && !leavingPaper
            ? new SwitchWords($"{leaving} is armed and trading on its own. Switching disarms it, and {next}",
                $"Disarm {leaving} and switch", Loud: true)
            : new SwitchWords($"This leaves {leaving}.{(leavingPaper ? " Its trades stay as they are." : "")} {next}", $"Switch to {toName}", Loud: false);
    }

    /// <summary>
    /// What the log-in sheet says about the last attempt. A login that never
    /// reached the broker (no route, a timeout) is not a refused password: the
    /// saved one may be fine, so it is not asked for again.
    /// </summary>
    public static (bool PasswordRefused, string Line) LastLogin(string brokerMessage)
    {
        var reason = brokerMessage.Trim().TrimEnd('.');
        var unreachable = new[] { "cannot reach", "connect:", "timed out", "timeout", "unreachable", "network", "did not answer" }
            .Any(mark => reason.Contains(mark, StringComparison.OrdinalIgnoreCase));
        return unreachable
            ? (false, $"The last login did not reach your broker: {reason}.")
            : (true, $"The broker refused the last login: {reason}.");
    }

    /// <summary>Where a saved connection points: the MT5 login and server.</summary>
    public static string Where(TradingAccount a) => a.Paper ? "paper account" : $"{a.MtLogin} on {a.MtServer}";

    /// <summary>"50123456 on Example-Live 2, real money" (or "demo"), then "view only".</summary>
    public static string ByLine(TradingAccount a) =>
        a.Paper ? "Paper account" : $"{Where(a)}, {(a.RealMoney ? "real money" : "demo")}{(a.ViewOnly ? ", view only" : "")}";

    /// <summary>What removing a saved connection does, and what it leaves alone.</summary>
    public static string Remove(TradingAccount a) =>
        $"This deletes the saved connection to {Where(a)} from this PC, with anything saved to sign in to it. " +
        "The broker account, its positions and its orders are not touched. To use it again, add it again.";

    /// <summary>What the form says when nobody is signed in to the brand.</summary>
    // The brand account's boxes, in the same words as the website and the phone.

    public const int MinPassword = 10;

    public static string? NameProblem(string v) => string.IsNullOrWhiteSpace(v) ? "Enter your name." : null;

    public static string? EmailProblem(string v) =>
        System.Text.RegularExpressions.Regex.IsMatch(v.Trim(), @"\A[^\s@]+@[^\s@]+\.[^\s@]+\z")
            ? null
            : "Enter a full email address, like name@example.com.";

    public static string? NewPasswordProblem(string v)
    {
        var more = MinPassword - v.Length;
        return more <= 0 ? null : $"{more} more {(more == 1 ? "character" : "characters")} needed.";
    }

    public static string NewPasswordHelp(string v) =>
        v.Length == 0 ? $"At least {MinPassword} characters. Three unrelated words work well." : NewPasswordProblem(v) ?? "Long enough.";

    public static string NeedsSignIn(string brand) =>
        $"Sign in to {brand} first. Your {brand} account tells this PC how to reach your broker's server. " +
        "Your MT5 password is not part of that: it stays on this PC.";

    /// <summary>Why the connection could not be set up for a server.</summary>
    public static string Unavailable(string server, string brand, string? reason) =>
        $"{brand} cannot connect to {server} yet. " + (string.IsNullOrWhiteSpace(reason) ? "" : $"{reason} ") +
        $"Try again later, or ask {brand} to add {server}.";

    /// <summary><see cref="Unavailable(string,string,string?)"/> for a hub failure: a 404 means the brand has no connection for that server yet.</summary>
    public static string Unavailable(string server, string brand, Exception failure) =>
        Unavailable(server, brand, failure is HubError { Code: 404 }
            ? $"No MT5 server called {server} was found; pick it from the broker's list."
            : HubWords.Error(failure, brand));

    /// <summary>Real money, going by the broker's own server naming.</summary>
    public static bool LooksReal(string server) =>
        !new[] { "demo", "trial", "contest" }.Any(w => server.Contains(w, StringComparison.OrdinalIgnoreCase));
}

/// <summary>
/// Every money figure the app shows, in the account's own currency: "£4.10"
/// for the currencies with a sign (GBP, USD, EUR), "4.10 CHF" for the rest and
/// a bare "4.10" when the currency is not known. Never assumes dollars.
/// </summary>
public static class Money
{
    private const string Minus = "−";
    private static readonly CultureInfo Uk = CultureInfo.GetCultureInfo("en-GB");

    public static string? Sign(string currency) => currency.Trim().ToUpperInvariant() switch
    {
        "GBP" => "£",
        "USD" => "$",
        "EUR" => "€",
        _ => null,
    };

    /// <summary>"£1,234.50", "−£2.13", signed "+£5.00"; "4.10 CHF"; "4.10".</summary>
    public static string Format(double value, string currency, bool signed = false, int decimals = 2)
    {
        if (!double.IsFinite(value)) return "—";
        var digits = Math.Clamp(decimals, 0, 8);
        var body = Math.Abs(value).ToString("N" + digits, Uk);
        var zero = body.All(ch => ch is '0' or '.' or ',');
        var lead = zero ? "" : value < 0 ? Minus : signed ? "+" : "";
        var ccy = currency.Trim().ToUpperInvariant();
        var sign = Sign(ccy);
        return sign is not null ? lead + sign + body : ccy.Length == 0 ? lead + body : $"{lead}{body} {ccy}";
    }

    /// <summary>"▲ +£24.57" / "▼ −£2.13" / "£0.00": money with its arrow and sign, never colour alone.</summary>
    public static string Words(double value, string currency, int decimals = 2)
    {
        var text = Format(value, currency, signed: true, decimals);
        return text.StartsWith('+') ? $"▲ {text}" : text.StartsWith(Minus) ? $"▼ {text}" : text;
    }
}
