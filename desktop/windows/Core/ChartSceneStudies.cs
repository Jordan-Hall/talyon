using System.Globalization;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// The engine's studies on the chart, drawn as on the phone and the website
/// (web/src/chart/studyDrawing.ts): what each line is comes from its role.
/// </summary>
internal static class ChartSceneStudies
{
    private const uint Line = 0xFF94A3B8u;
    private const uint Signal = 0xFFF59E0Bu;
    private const uint Other = 0xFFA78BFAu;

    private static uint Colour(string role, ChartColours c) => role switch
    {
        "upper" or "cloud_a" => Argb.WithAlpha(c.Up, 0.72),
        "lower" or "cloud_b" => Argb.WithAlpha(c.Down, 0.72),
        "middle" => Argb.WithAlpha(c.LastPrice, 0.8),
        "signal" => Signal,
        _ => Line,
    };

    /// <summary>Studies that belong on the candles.</summary>
    public static void OnPrice(ChartScene scene, ChartSceneInput input, DrawnStudy s)
    {
        var (w, h, c) = (scene.PlotWidth, scene.PlotHeight, input.Colours);
        var (from, to) = input.Viewport.VisibleRange(input.Bars.Count);
        var half = input.Viewport.BarWidth(w) / 2;
        double X(int i) => input.Viewport.XOf(i, w) + half;
        void Fill(double x1, double top, double x2, double bottom, uint colour)
        {
            (x1, top, x2, bottom) = (Math.Max(0, x1), Math.Max(0, top), Math.Min(w, x2), Math.Min(h, bottom));
            if (x2 > x1 && bottom > top) scene.Rects.Add(new SceneRect(x1, top, x2 - x1, bottom - top, colour));
        }

        foreach (var b in s.Boxes)
        {
            var x1 = Math.Max(0, scene.XOfTime(input, b.Start) - half);
            var x2 = Math.Min(w, scene.XOfTime(input, b.End) + half);
            if (x2 <= x1 + 1) continue;
            var (top, bottom) = (scene.YOf(b.High), scene.YOf(b.Low));
            var tint = b.Name.Contains("london", StringComparison.OrdinalIgnoreCase) ? Line
                : b.Name.Contains("ny", StringComparison.OrdinalIgnoreCase) || b.Name.Contains("new york", StringComparison.OrdinalIgnoreCase) ? Signal : Other;
            Fill(x1, top, x2, Math.Max(top + 2, bottom), Argb.WithAlpha(tint, 0.08));
            Fill(x1, top, x2, top + 1, Argb.WithAlpha(tint, 0.45));
            Fill(x1, bottom, x2, bottom + 1, Argb.WithAlpha(tint, 0.45));
            var y = top + input.FontSize;
            var wide = input.Measure(b.Name);
            if (y >= input.FontSize && y <= h - input.FontSize && x1 + 4 + wide < x2)
                scene.Texts.Add(new SceneText(b.Name, x1 + 4, y, SceneTextKind.PriceAxis));
        }

        var roles = s.Roles.ToList();
        var (a, z) = (roles.IndexOf("cloud_a"), roles.IndexOf("cloud_b"));
        if (a >= 0 && z >= 0)
        {
            for (var i = from; i < to; i++)
            {
                var (a0, z0, a1, z1) = (s.At(a, i), s.At(z, i), s.At(a, i + 1), s.At(z, i + 1));
                if (!double.IsFinite(a0 + z0 + a1 + z1)) continue;
                var colour = Argb.WithAlpha(a0 >= z0 ? c.Up : c.Down, 0.12);
                var (x0, x1) = (X(i), X(i + 1));
                var (ya0, yz0, ya1, yz1) = (scene.YOf(a0), scene.YOf(z0), scene.YOf(a1), scene.YOf(z1));
                for (var x = Math.Max(0, Math.Floor(x0)); x < Math.Min(w, Math.Floor(x1)); x++)
                {
                    var t = Math.Clamp((x + 0.5 - x0) / (x1 - x0), 0, 1);
                    var (p, q) = (ya0 + (ya1 - ya0) * t, yz0 + (yz1 - yz0) * t);
                    Fill(x, Math.Min(p, q), x + 1, Math.Max(p, q), colour);
                }
            }
        }

        uint Side(int i) => s.Flag(i) == false ? c.Down : c.Up;
        for (var n = 0; n < s.Lines.Count; n++)
        {
            var role = s.Role(n);
            for (var i = from; i <= to; i++)
            {
                var v = s.At(n, i);
                if (!double.IsFinite(v)) continue;
                var y = scene.YOf(v);
                switch (role)
                {
                    case "dots":
                        Fill(X(i) - 1.5, y - 1.5, X(i) + 1.5, y + 1.5, Side(i));
                        break;
                    case "mark_up" or "mark_down":
                        // Outside the candle and pointing at it.
                        var d = role == "mark_up" ? 1 : -1;
                        for (var k = 0; k < 8; k++)
                            Fill(X(i) - k * 0.65 - 0.5, y + d * (6 + k) - 0.5, X(i) + k * 0.65 + 0.5, y + d * (6 + k) + 0.5, d > 0 ? c.Up : c.Down);
                        break;
                    default:
                        var before = s.At(n, i - 1);
                        if (!double.IsFinite(before) || role == "trend" && s.Flag(i) != s.Flag(i - 1)) break;
                        ChartScene.AddLine(scene, X(i - 1), scene.YOf(before), X(i), y, role == "trend" ? Side(i) : Colour(role, c), 0, h);
                        break;
                }
            }
        }
    }

    /// <summary>A study in a pane of its own, below the candles.</summary>
    public static void InPane(ChartScene scene, ChartSceneInput input, DrawnStudy s, double top, double height, string after)
    {
        var (w, c) = (scene.PlotWidth, input.Colours);
        var (from, to) = input.Viewport.VisibleRange(input.Bars.Count);
        void Title(string text) => scene.Texts.Add(new SceneText(text + after, 8, top + input.FontSize, SceneTextKind.PriceAxis));
        if (s.Scale(from, to) is not { } scale)
        {
            var any = s.Lines.Any(l => l.Any(double.IsFinite));
            Title($"{s.PaneName}: {(any ? "nothing on this part of the chart" : s.Volume ? "none from this market" : "needs more candles")}");
            return;
        }
        var (lo, hi) = scale;
        double Y(double v) => top + 16 + (hi - v) / (hi - lo) * (height - 22);
        foreach (var level in s.Levels.Where(l => l >= lo && l <= hi))
            scene.Rects.Add(new SceneRect(0, Y(level), w, 1, c.Grid));

        var bar = input.Viewport.BarWidth(w);
        double X(int i) => input.Viewport.XOf(i, w) + bar / 2;
        for (var n = 0; n < s.Lines.Count; n++)
        {
            var role = s.Role(n);
            for (var i = from; i <= to; i++)
            {
                var v = s.At(n, i);
                if (!double.IsFinite(v)) continue;
                if (role == "histogram")
                {
                    var wide = Math.Max(1.5, bar * 0.56);
                    var (x1, x2) = (Math.Max(0, X(i) - wide / 2), Math.Min(w, X(i) + wide / 2));
                    var y = Math.Min(Y(v), Y(0));
                    if (x2 > x1) scene.Rects.Add(new SceneRect(x1, y, x2 - x1, Math.Max(1, Math.Abs(Y(v) - Y(0))), Argb.WithAlpha(v >= 0 ? c.Up : c.Down, 0.6)));
                }
                else if (double.IsFinite(s.At(n, i - 1)))
                {
                    ChartScene.AddLine(scene, X(i - 1), Y(s.At(n, i - 1)), X(i), Y(v), Colour(role, c), top, top + height);
                }
            }
        }

        var last = double.NaN;
        for (var i = to; i >= from && double.IsNaN(last); i--) last = s.At(0, i);
        Title(double.IsNaN(last) ? s.PaneName : $"{s.PaneName}  {EngineStudies.Value(last)}");
        var drawn = new List<double>();
        foreach (var v in s.Levels.Count > 0 ? s.Levels : new[] { hi, lo })
        {
            // Two levels too close to read apart: the first keeps its label.
            if (v < lo || v > hi || drawn.Any(d => Math.Abs(Y(d) - Y(v)) < input.FontSize)) continue;
            drawn.Add(v);
            scene.Texts.Add(new SceneText(EngineStudies.Value(v), w + 8, Y(v), SceneTextKind.PriceAxis));
        }
    }
}
