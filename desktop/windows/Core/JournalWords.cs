using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>The words and typed figures of the journal (web/src/community/words.ts).</summary>
public static class JournalWords
{
    public static readonly (string Key, string Words)[] Results = { ("", "Read it from the profit"), ("win", "✓ Win"), ("loss", "✕ Loss"), ("breakeven", "– Breakeven"), ("open", "○ Open") };

    public static string Result(string key) => key.Length == 0 ? "No result yet" : Results.FirstOrDefault(r => r.Key == key).Words ?? "No result yet";
    public static string Side(string side) => side.Equals("sell", StringComparison.OrdinalIgnoreCase) ? "▼ Sell" : "▲ Buy";
    public static string Source(string source) => source == "manual" ? "Logged by hand" : "From your account";
    public static string R(double? r) => r is not { } v ? "—" : $"{(v > 0.004 ? "+" : v < -0.004 ? "−" : "")}{Math.Abs(v).ToString("0.00", CultureInfo.InvariantCulture)} R";
    public static string Rate(double? r) => r is { } v ? $"{Math.Round(v * 100)}%" : "—";
    public static string Mood(double? n) => n is { } v ? $"{v:0} of 5" : "—";

    /// <summary>"London, A+ , london" as London and A+.</summary>
    public static List<string> Split(string text) => text.Split(',').Select(w => w.Trim()).Where(w => w.Length > 0).DistinctBy(w => w.ToLowerInvariant()).ToList();

    /// <summary>A figure that may be a loss. Null: nothing typed. NaN: not a number.</summary>
    public static double? Figure(string text)
    {
        var t = text.Trim().Replace(",", "").Replace("−", "-");
        return t.Length == 0 ? null : double.TryParse(t, NumberStyles.Float, CultureInfo.InvariantCulture, out var v) && double.IsFinite(v) ? v : double.NaN;
    }

    public static string? PictureProblem(string path, long size, int already) =>
        already >= 6 ? "An entry holds at most 6 screenshots. Remove one first."
        : PictureType(path) is null ? "Pictures must be PNG, JPEG or WebP images."
        : size > 2 * 1024 * 1024 ? "That picture is over 2 MB. Save it smaller and try again." : null;

    public static string? PictureType(string path) => System.IO.Path.GetExtension(path).ToLowerInvariant() switch { ".png" => "image/png", ".jpg" or ".jpeg" => "image/jpeg", ".webp" => "image/webp", _ => null };
}
