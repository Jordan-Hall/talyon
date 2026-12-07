using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;

namespace Kedge.Desktop.Windows;

public partial class App : Application
{
    public App()
    {
        InitializeComponent();
    }

    /// <summary>Opens the main window and every chart window that was open last time.</summary>
    protected override void OnLaunched(LaunchActivatedEventArgs args) => DesktopSession.Start();
}
