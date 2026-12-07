using System.Text.Json;
using System.Text.RegularExpressions;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// The chart and the app shell take their colours from design/tokens.json.
public class ChartColoursTests
{
    private static string RepoFile(params string[] parts)
    {
        var dir = new DirectoryInfo(AppContext.BaseDirectory);
        while (dir is not null && !File.Exists(Path.Combine(dir.FullName, "design", "tokens.json"))) dir = dir.Parent;
        Assert.NotNull(dir);
        return Path.Combine(new[] { dir!.FullName }.Concat(parts).ToArray());
    }

    private static JsonElement Tokens()
    {
        using var doc = JsonDocument.Parse(File.ReadAllText(RepoFile("design", "tokens.json")));
        return doc.RootElement.GetProperty("base").GetProperty("color").Clone();
    }

    private static uint Hex(JsonElement e) => Argb.Parse(e.GetString()!);

    [Theory]
    [InlineData(true, ChartPalette.Standard, "standard", "dark")]
    [InlineData(false, ChartPalette.Standard, "standard", "light")]
    [InlineData(true, ChartPalette.ColourBlind, "colourBlind", "dark")]
    [InlineData(false, ChartPalette.ColourBlind, "colourBlind", "light")]
    public void Up_and_down_are_the_direction_colours_in_the_tokens(bool dark, ChartPalette palette, string paletteKey, string themeKey)
    {
        var want = Tokens().GetProperty("direction").GetProperty(paletteKey).GetProperty(themeKey);
        var got = ChartColours.For(dark, palette);
        Assert.Equal(Hex(want.GetProperty("up")), got.Up);
        Assert.Equal(Hex(want.GetProperty("down")), got.Down);
    }

    [Theory]
    [InlineData(true, "dark")]
    [InlineData(false, "light")]
    public void Grounds_and_text_are_the_tones_in_the_tokens(bool dark, string themeKey)
    {
        var want = Tokens().GetProperty(themeKey);
        var got = ChartColours.For(dark, ChartPalette.Standard);
        Assert.Equal(Hex(want.GetProperty("background")), got.Background);
        Assert.Equal(Hex(want.GetProperty("surface")), got.Surface);
        Assert.Equal(Hex(want.GetProperty("surfaceRaised")), got.SurfaceRaised);
        Assert.Equal(Hex(want.GetProperty("outline")), got.Outline);
        Assert.Equal(Hex(want.GetProperty("text")), got.Text);
        Assert.Equal(Hex(want.GetProperty("textMuted")), got.TextMuted);
    }

    [Fact]
    public void Standard_is_green_and_red_and_the_other_palette_is_blue_and_orange()
    {
        var standard = ChartColours.For(true, ChartPalette.Standard);
        var friendly = ChartColours.For(true, ChartPalette.ColourBlind);
        Assert.Equal(0xFF3FBF7Fu, standard.Up);
        Assert.Equal(0xFFE0524Fu, standard.Down);
        Assert.Equal(0xFF4C92F2u, friendly.Up);
        Assert.Equal(0xFFF0902Fu, friendly.Down);
    }

    [Fact]
    public void The_chart_only_colours_match_Android()
    {
        var dark = ChartColours.For(true, ChartPalette.Standard);
        var light = ChartColours.For(false, ChartPalette.Standard);
        Assert.Equal(0xFFA8B2C1u, dark.AxisText);
        Assert.Equal(0xFF55606Fu, light.AxisText);
        Assert.Equal(0x2239424Fu, dark.Grid);
        Assert.Equal(0x1F39424Fu, light.Grid);
        Assert.Equal(0xFFE0B25Cu, dark.LastPrice);
        Assert.Equal(0xFF3B82F6u, dark.LevelDay);
    }

    [Fact]
    public void Argb_parses_blends_and_fades()
    {
        Assert.Equal(0xFF0B0F14u, Argb.Parse("#0B0F14"));
        Assert.Equal(0x800B0F14u, Argb.WithAlpha(0xFF0B0F14u, 0.5));
        Assert.Equal(0xFF808080u, Argb.Over(0x80FFFFFFu, 0xFF000000u));
        Assert.Equal(0xFF123456u, Argb.Over(0xFF123456u, 0xFF000000u));
    }

    /// App.xaml holds the brushes the shell uses from XAML; they must be the same tokens.
    [Theory]
    [InlineData("Dark", "dark")]
    [InlineData("Light", "light")]
    public void The_shell_brushes_in_App_xaml_are_the_tokens(string xamlTheme, string tokenTheme)
    {
        var xaml = File.ReadAllText(RepoFile("desktop", "windows", "App.xaml"));
        var block = Regex.Match(xaml, $"<ResourceDictionary x:Key=\"{xamlTheme}\">(.*?)</ResourceDictionary>", RegexOptions.Singleline);
        Assert.True(block.Success, $"No {xamlTheme} theme dictionary in App.xaml");
        var tones = Tokens().GetProperty(tokenTheme);
        foreach (var (key, token) in new[]
                 {
                     ("KBackground", "background"), ("KSurface", "surface"), ("KSurfaceRaised", "surfaceRaised"),
                     ("KOutline", "outline"), ("KText", "text"), ("KTextMuted", "textMuted"),
                 })
        {
            var m = Regex.Match(block.Groups[1].Value, $"x:Key=\"{key}\"[^>]*>(#[0-9A-Fa-f]{{6}})<");
            Assert.True(m.Success, $"{key} missing from the {xamlTheme} dictionary");
            Assert.Equal(tones.GetProperty(token).GetString(), m.Groups[1].Value, ignoreCase: true);
        }
    }
}
