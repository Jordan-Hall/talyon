namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// Whether orders can go to an account, and how that is said. A broker's account
/// is armed by its owner each time it is opened. A paper account is pretend
/// money, so, as on the web and the phone, nobody is asked to arm one: its
/// engine is armed as it opens and the words Armed and Disarmed are not used.
/// </summary>
public static class Arming
{
    /// <summary>Whether an account that has just opened is switched on without being asked for. Never true for a broker's account.</summary>
    /// <param name="tried">It was switched on once already for this engine: after that, a stop is one the member or a limit made.</param>
    public static bool ByItself(TradingAccount account, EngineSnapshot? state, bool tried) =>
        account is { Paper: true, ViewOnly: false } && !tried && state is { TransportUp: true, Armed: false } && state.Login == account.MtLogin;

    /// <summary>One word or two for a line that names the account, or empty when there is nothing to say.</summary>
    public static string Word(bool paper, bool viewOnly, bool armed) => viewOnly ? "View only" : paper ? armed ? "" : "Trading paused" : armed ? "Armed" : "Disarmed";

    /// <summary>Why nothing can be sent, and what the button that puts it right says.</summary>
    public static (string Why, string Fix) Off(bool paper) => paper
        ? ("Trading is paused on this paper account.", "Turn trading on")
        : ("This account is disarmed. Arm it first.", "Arm it");

    /// <summary>"while it is open", or "while it is armed": when something that trades by itself does so.</summary>
    public static string While(bool paper) => paper ? "while this paper account is open" : "while the account is armed";
}
