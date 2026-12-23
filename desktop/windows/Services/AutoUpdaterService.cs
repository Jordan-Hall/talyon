using System;
using System.IO;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Native;

namespace Kedge.Desktop.Windows.Services;

public sealed record AvailableDesktopUpdate(
    string Version,
    ulong VersionCode,
    bool Mandatory,
    string ReleaseNotes,
    string InstallerType,
    string ManifestJson);

public sealed class AutoUpdaterService : IDisposable
{
    private readonly string _feedUrl;
    private readonly string _currentVersion;
    private readonly ulong _currentVersionCode;
    private readonly string _downloadDir;
    private readonly PeriodicTimer _timer = new(TimeSpan.FromHours(6));
    private CancellationTokenSource? _cts;

    public AutoUpdaterService(string feedUrl, string currentVersion, ulong currentVersionCode, string brandId)
    {
        _feedUrl = feedUrl ?? string.Empty;
        _currentVersion = string.IsNullOrWhiteSpace(currentVersion) ? "1.0.0" : currentVersion;
        _currentVersionCode = currentVersionCode;
        var localApp = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        _downloadDir = Path.Combine(localApp, string.IsNullOrWhiteSpace(brandId) ? "KedgeDesktop" : brandId, "updates");
    }

    public void StartBackgroundChecks(Action<AvailableDesktopUpdate> onUpdateAvailable)
    {
        if (string.IsNullOrWhiteSpace(_feedUrl)) return;
        _cts?.Cancel();
        _cts = new CancellationTokenSource();
        var ct = _cts.Token;
        _ = Task.Run(async () =>
        {
            await Task.Delay(TimeSpan.FromSeconds(4), ct).ConfigureAwait(false);
            while (!ct.IsCancellationRequested)
            {
                try
                {
                    var found = CheckNow();
                    if (found is not null) onUpdateAvailable(found);
                }
                catch
                {
                    // Silent background check: never disrupt live trading on transient network loss.
                }
                if (!await _timer.WaitForNextTickAsync(ct).ConfigureAwait(false)) break;
            }
        }, ct);
    }

    /// <summary>Why the last check got no answer; empty when it did.</summary>
    public string LastProblem { get; private set; } = "";

    public AvailableDesktopUpdate? CheckNow()
    {
        if (string.IsNullOrWhiteSpace(_feedUrl)) return null;
        var raw = GdDesktopBridge.TakeString(
            GdDesktopBridge.gd_desktop_check_update_json(_feedUrl, _currentVersion, _currentVersionCode));
        LastProblem = string.IsNullOrWhiteSpace(raw) ? GdDesktopBridge.LastError() is { Length: > 0 } why ? why : "no answer" : "";
        if (string.IsNullOrWhiteSpace(raw)) return null;
        using var doc = JsonDocument.Parse(raw);
        var root = doc.RootElement;
        if (!root.TryGetProperty("update_available", out var av) || !av.GetBoolean()) return null;
        if (!root.TryGetProperty("manifest", out var manifest) || manifest.ValueKind != JsonValueKind.Object) return null;

        var version = manifest.TryGetProperty("version", out var v) ? v.GetString() ?? "" : "";
        var code = manifest.TryGetProperty("version_code", out var vc) && vc.TryGetUInt64(out var parsedCode) ? parsedCode : 0UL;
        var mandatory = root.TryGetProperty("mandatory", out var m) && m.GetBoolean();
        var notes = manifest.TryGetProperty("release_notes", out var rn) ? rn.GetString() ?? "" : "";
        var kind = manifest.TryGetProperty("installer_type", out var it) ? it.GetString() ?? "inno_exe" : "inno_exe";
        return new AvailableDesktopUpdate(version, code, mandatory, notes, kind, manifest.GetRawText());
    }

    public Task<(bool Ok, string Message)> DownloadAndApplyAsync(AvailableDesktopUpdate update) =>
        Task.Run(() =>
        {
            var dlRaw = GdDesktopBridge.TakeString(
                GdDesktopBridge.gd_desktop_download_update_json(update.ManifestJson, _downloadDir));
            if (string.IsNullOrWhiteSpace(dlRaw))
                return (false, $"Update download failed: {GdDesktopBridge.LastError()}");

            using var doc = JsonDocument.Parse(dlRaw);
            var filePath = doc.RootElement.TryGetProperty("path", out var p) ? p.GetString() ?? "" : "";
            var kind = doc.RootElement.TryGetProperty("installer_type", out var it) ? it.GetString() ?? update.InstallerType : update.InstallerType;
            if (string.IsNullOrWhiteSpace(filePath))
                return (false, "Downloaded update path missing");

            var ok = GdDesktopBridge.gd_desktop_apply_update(filePath, kind) == 1;
            return ok
                ? (true, $"Installing v{update.Version} and restarting...")
                : (false, $"Failed to start installer: {GdDesktopBridge.LastError()}");
        });

    public void Dispose()
    {
        _cts?.Cancel();
        _timer.Dispose();
    }
}
