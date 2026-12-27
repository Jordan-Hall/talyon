using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>One quiet line on an order ticket when its stop may not hold. It only tells: the order works the same without it.</summary>
internal sealed class StopWarningLine
{
    public TextBlock Text { get; } = Make.Text("", "KReason");
    private string _asked = "";
    private int _turn;

    public StopWarningLine()
    {
        Text.Visibility = Visibility.Collapsed;
        AutomationProperties.SetName(Text, "About this stop");
    }

    /// <summary>Looks again when the market or the stop changed. Zero is no stop.</summary>
    public async void Look(Trading on, string symbol, double distance)
    {
        // A market order's distance moves with every price: a tenth of a per cent of it is the same question.
        var step = distance > 0 ? Math.Pow(10, Math.Floor(Math.Log10(distance)) - 1) : 1;
        var ask = $"{on.Account.Id}|{symbol}|{Math.Round(distance / step)}|{step}";
        if (ask == _asked) return;
        _asked = ask;
        var turn = ++_turn;
        // Typing a price asks once, after the last figure.
        await Task.Delay(400);
        if (turn != _turn) return;
        var words = "";
        try
        {
            var a = await DesktopSession.Account.AskAsync(on, HttpMethod.Get, StopWarning.Path(symbol, distance));
            if (a.Status is >= 200 and < 300) words = StopWarning.First(JsonNode.Parse(a.Body), DesktopSession.MainView ?? new ChartView());
        }
        catch (Exception) { /* An older engine or a paper account has none. */ }
        if (turn != _turn) return;
        Text.Text = words.Length > 0 ? $"▲ {words}" : "";
        Text.Visibility = words.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }
}
