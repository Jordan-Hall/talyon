using System;
using System.Collections.Generic;
using System.Text.Json;
using Kedge.Desktop.Windows.Native;
using Microsoft.UI.Xaml.Media;

namespace Kedge.Desktop.Windows.Services;

internal sealed record DesktopBrand(
    string Id,
    string Name,
    string HubTenant,
    string HubUrl,
    string AppId,
    bool CustomerApp,
    string AccentDark,
    string OnAccentDark,
    string AccentLight,
    string OnAccentLight,
    bool ColourBlindDefault,
    List<string> Symbols,
    string? LogoPath,
    string? WordmarkPath,
    string Publisher = "Kedge",
    string WebsiteUrl = "",
    string UpdateFeedUrl = "",
    string AppVersion = "1.0.0",
    ulong AppVersionCode = 10000);

/// <summary>
/// Loads the active white-label brand profile from `gd_desktop_brand_json()`
/// (defaults to open-core Kedge when no client `brand.json` overlay is bundled).
/// </summary>
internal static class BrandThemeService
{
    /// <summary>
    /// This brand's own folder on this PC: two brands installed side by side
    /// never share a sign-in, an account or a setting.
    /// </summary>
    public static string DataFolder(DesktopBrand brand)
    {
        var local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var id = new string(brand.Id.Where(c => char.IsAsciiLetterOrDigit(c) || c == '-').ToArray());
        return Path.Combine(local, id.Length == 0 ? "desktop-app" : id + "-desktop");
    }

    public static DesktopBrand LoadActive()
    {
        var raw = GdDesktopBridge.TakeString(GdDesktopBridge.gd_desktop_brand_json());
        if (string.IsNullOrWhiteSpace(raw))
        {
            return new DesktopBrand(
                "kedge", "Kedge", "", "", "org.kedge.desktop", false,
                "#D9A441", "#0B0F14", "#8A6212", "#FFFFFF", false,
                new List<string> { "XAUUSD", "BTCUSD", "EURUSD", "US100", "GER40" },
                null, null);
        }
        using var doc = JsonDocument.Parse(raw);
        var root = doc.RootElement;
        var symbols = new List<string>();
        if (root.TryGetProperty("symbols", out var arr))
        {
            foreach (var item in arr.EnumerateArray())
            {
                var s = item.GetString();
                if (!string.IsNullOrWhiteSpace(s)) symbols.Add(s);
            }
        }
        if (symbols.Count == 0) symbols.AddRange(new[] { "XAUUSD", "BTCUSD", "EURUSD" });
        return new DesktopBrand(
            Id: root.TryGetProperty("id", out var id) ? id.GetString() ?? "kedge" : "kedge",
            Name: root.TryGetProperty("name", out var nm) ? nm.GetString() ?? "Kedge" : "Kedge",
            HubTenant: root.TryGetProperty("hub_tenant", out var ht) ? ht.GetString() ?? "" : "",
            HubUrl: root.TryGetProperty("hub_url", out var hu) ? hu.GetString() ?? "" : "",
            AppId: root.TryGetProperty("app_id", out var ai) ? ai.GetString() ?? "org.kedge.desktop" : "org.kedge.desktop",
            CustomerApp: root.TryGetProperty("customer_app", out var ca) && ca.GetBoolean(),
            AccentDark: root.TryGetProperty("accent_dark", out var ad) ? ad.GetString() ?? "#D9A441" : "#D9A441",
            OnAccentDark: root.TryGetProperty("on_accent_dark", out var oad) ? oad.GetString() ?? "#0B0F14" : "#0B0F14",
            AccentLight: root.TryGetProperty("accent_light", out var al) ? al.GetString() ?? "#8A6212" : "#8A6212",
            OnAccentLight: root.TryGetProperty("on_accent_light", out var oal) ? oal.GetString() ?? "#FFFFFF" : "#FFFFFF",
            ColourBlindDefault: root.TryGetProperty("colour_blind_default", out var cb) && cb.GetBoolean(),
            Symbols: symbols,
            LogoPath: root.TryGetProperty("logo_path", out var lp) && lp.ValueKind == JsonValueKind.String ? lp.GetString() : null,
            WordmarkPath: root.TryGetProperty("wordmark_path", out var wp) && wp.ValueKind == JsonValueKind.String ? wp.GetString() : null,
            Publisher: root.TryGetProperty("publisher", out var pub) ? pub.GetString() ?? "Kedge" : "Kedge",
            WebsiteUrl: root.TryGetProperty("website_url", out var wu) ? wu.GetString() ?? "" : "",
            UpdateFeedUrl: root.TryGetProperty("update_feed_url", out var uf) ? uf.GetString() ?? "" : "",
            AppVersion: root.TryGetProperty("app_version", out var av) ? av.GetString() ?? "1.0.0" : "1.0.0",
            AppVersionCode: root.TryGetProperty("app_version_code", out var avc) && avc.TryGetUInt64(out var parsedCode) ? parsedCode : 10000UL);
    }

    public static SolidColorBrush BrushFromHex(string hex)
    {
        var clean = hex.TrimStart('#');
        if (clean.Length != 6) return new SolidColorBrush(global::Windows.UI.Color.FromArgb(255, 217, 164, 65));
        var r = Convert.ToByte(clean[..2], 16);
        var g = Convert.ToByte(clean[2..4], 16);
        var b = Convert.ToByte(clean[4..6], 16);
        return new SolidColorBrush(global::Windows.UI.Color.FromArgb(255, r, g, b));
    }
}
