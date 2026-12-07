using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>Profit and loss colours: green and red, or the colour-blind friendly blue and orange.</summary>
public enum ChartPalette
{
    Standard,
    ColourBlind,
}

/// <summary>Colours as 0xAARRGGBB.</summary>
public static class Argb
{
    /// <summary>"#RRGGBB" as an opaque colour.</summary>
    public static uint Parse(string hex)
    {
        var clean = hex.Trim().TrimStart('#');
        if (clean.Length != 6 || !uint.TryParse(clean, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var rgb))
            throw new FormatException($"Not a #RRGGBB colour: {hex}");
        return 0xFF000000u | rgb;
    }

    public static uint WithAlpha(uint colour, double alpha)
    {
        var a = (uint)Math.Round(Math.Clamp(alpha, 0, 1) * 255);
        return (a << 24) | (colour & 0x00FFFFFFu);
    }

    public static byte A(uint c) => (byte)(c >> 24);
    public static byte R(uint c) => (byte)(c >> 16);
    public static byte G(uint c) => (byte)(c >> 8);
    public static byte B(uint c) => (byte)c;

    /// <summary><paramref name="src"/> painted over an opaque <paramref name="dst"/>.</summary>
    public static uint Over(uint src, uint dst)
    {
        var a = A(src);
        if (a == 255) return src;
        if (a == 0) return dst | 0xFF000000u;
        static uint Mix(uint s, uint d, uint a) => (s * a + d * (255 - a) + 127) / 255;
        return 0xFF000000u
               | (Mix(R(src), R(dst), a) << 16)
               | (Mix(G(src), G(dst), a) << 8)
               | Mix(B(src), B(dst), a);
    }
}

/// <summary>
/// Every colour the chart draws with, for a theme and a palette. The values are
/// design/tokens.json (checked by tests/ChartColoursTests.cs) plus the few
/// chart-only colours Android keeps in ui/Theme.kt (axis text, grid),
/// chart/ChartCanvas.kt (last price) and chart/PeriodLevels.kt (day level).
/// Direction is never colour alone: arrows, signs and words stay.
/// </summary>
public sealed record ChartColours(
    uint Background,
    uint AxisBackground,
    uint Surface,
    uint SurfaceRaised,
    uint Outline,
    uint Text,
    uint TextMuted,
    uint AxisText,
    uint Grid,
    uint Up,
    uint Down,
    uint OnDirection,
    uint LastPrice,
    uint OnLastPrice,
    uint Crosshair,
    uint OnCrosshair,
    uint LevelDay,
    uint LevelPill,
    uint LevelPillText)
{
    public static ChartColours For(bool dark, ChartPalette palette)
    {
        // design/tokens.json base.color.dark / light.
        var background = dark ? 0xFF0B0F14u : 0xFFFAFBFCu;
        var surface = dark ? 0xFF121820u : 0xFFFFFFFFu;
        var surfaceRaised = dark ? 0xFF1A222Cu : 0xFFF1F4F7u;
        var outline = dark ? 0xFF22303Du : 0xFFD5DAE1u;
        var text = dark ? 0xFFE8ECF1u : 0xFF10151Bu;
        var textMuted = dark ? 0xFF8A97A8u : 0xFF5C6673u;
        // design/tokens.json base.color.direction.
        var (up, down) = (palette, dark) switch
        {
            (ChartPalette.Standard, true) => (0xFF3FBF7Fu, 0xFFE0524Fu),
            (ChartPalette.Standard, false) => (0xFF087C59u, 0xFFB93838u),
            (ChartPalette.ColourBlind, true) => (0xFF4C92F2u, 0xFFF0902Fu),
            _ => (0xFF1D5FC1u, 0xFFA84B00u),
        };
        // Android Palette.axisText and Palette.grid.
        var axisText = dark ? 0xFFA8B2C1u : 0xFF55606Fu;
        var grid = dark ? 0x2239424Fu : 0x1F39424Fu;
        return new ChartColours(
            Background: background,
            AxisBackground: background,
            Surface: surface,
            SurfaceRaised: surfaceRaised,
            Outline: outline,
            Text: text,
            TextMuted: textMuted,
            AxisText: axisText,
            Grid: grid,
            Up: up,
            Down: down,
            // The dark theme's pair is bright and takes dark text; the light theme's is deep.
            OnDirection: dark ? 0xFF0B0F14u : 0xFFFFFFFFu,
            LastPrice: 0xFFE0B25Cu,
            OnLastPrice: 0xFF000000u,
            Crosshair: axisText,
            OnCrosshair: background,
            LevelDay: 0xFF3B82F6u,
            LevelPill: 0xD910141Cu,
            LevelPillText: 0xF5F0F4FAu);
    }
}
