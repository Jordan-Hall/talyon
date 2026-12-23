using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;

namespace Kedge.Desktop.Windows;

public partial class App : Application
{
    public App()
    {
        InitializeComponent();
        UnhandledException += (_, e) => WriteFault(e.Exception);
    }

    /// <summary>
    /// What stopped the app, for support: the kind of error and where in the
    /// code, never its message, which could hold something typed.
    /// </summary>
    private static void WriteFault(System.Exception? e)
    {
        try
        {
            var lines = new System.Text.StringBuilder(System.DateTime.UtcNow.ToString("O", System.Globalization.CultureInfo.InvariantCulture));
            for (var x = e; x is not null; x = x.InnerException) lines.Append(' ').Append(x.GetType().FullName).Append(" 0x").Append(x.HResult.ToString("X8")).AppendLine().AppendLine(x.StackTrace);
            System.IO.File.WriteAllText(System.IO.Path.Combine(DesktopSession.DataFolder, "last-fault.log"), lines.ToString());
        }
        catch (System.Exception) { /* There is nowhere left to say it. */ }
    }

    /// <summary>Opens the main window and every chart window that was open last time.</summary>
    protected override void OnLaunched(LaunchActivatedEventArgs args) => DesktopSession.Start();
}
