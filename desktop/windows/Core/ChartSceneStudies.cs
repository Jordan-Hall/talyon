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

        foreach (var (at, colour) in s.Backs)
            if (at >= from && at <= to) Fill(X(at) - half, 0, X(at) + half, h, (colour >> 24) > 0x40 ? Argb.WithAlpha(colour, 0.15) : colour);
        foreach (var l in s.PriceLevels)
        {
            var y = scene.YOf(l.Price);
            if (!double.IsFinite(y) || y < 0 || y > h) continue;
            for (var x = 0.0; x < w; x += 10) Fill(x, y, x + 5, y + 1, l.Colour ?? Line);
            if (l.Title.Length > 0 && y > input.FontSize) scene.Texts.Add(new SceneText(l.Title, 8, y - input.FontSize * 0.7, SceneTextKind.PriceAxis));
        }
        foreach (var l in s.Segments)
            for (var k = 0; k < l.Width; k++)
                ChartScene.AddLine(scene, scene.XOfTime(input, l.T1), scene.YOf(l.P1) + k, scene.XOfTime(input, l.T2), scene.YOf(l.P2) + k, l.Colour ?? Line, 0, h);
        var said = new List<(double X, double Y, double Wide)>();
        foreach (var mark in s.Marks)
        {
            var m = mark;
            if (m.Along is { } run && Math.Max(run.From, from) <= Math.Min(run.To, to - 1)) m = m with { At = Math.Clamp(m.At, Math.Max(run.From, from), Math.Min(run.To, to - 1)) };
            if (m.At < from || m.At > to) continue;
            var y = scene.YOf(m.Price) + m.Side * 6;
            if (m.Up is { } points)
                for (var k = 0; k < 8; k++)
                {
                    var row = points ? k : 7 - k;
                    Fill(X(m.At) - row * 0.65 - 0.5, y + (m.Side > 0 ? k : k - 8), X(m.At) + row * 0.65 + 0.5, y + (m.Side > 0 ? k : k - 8) + 1, m.Colour ?? (points ? c.Up : c.Down));
                }
            // Words only where they fit beside each other.
            if (m.Text.Length == 0 || half < 3) continue;
            var words = m.Text.Split('\n')[0];
            var ty = y + m.Side * (m.Up is null ? input.FontSize * 0.5 : 8 + input.FontSize * 0.7);
            var tx = Math.Clamp(X(m.At) - input.Measure(words) / 2, 0, Math.Max(0, w - input.Measure(words)));
            // Two names at one place: the later one moves away from its candle until it can be read.
            bool Over(double y) => said.Any(t => Math.Abs(t.Y - y) < input.FontSize * 1.1 && t.X < tx + input.Measure(words) + 4 && tx < t.X + t.Wide + 4);
            bool Inside(double y) => y > input.FontSize * 0.5 && y < h - input.FontSize * 0.5;
            // At the edge of the chart a level's name goes on the other side of its line, so no line is left without one.
            var away = m.Side;
            if (m.Up is null && !Inside(ty)) (away, ty) = (-m.Side, scene.YOf(m.Price) - m.Side * (6 + input.FontSize * 0.5));
            for (var tries = 0; tries < 4 && Over(ty); tries++) ty += away * input.FontSize * 1.2;
            if (Over(ty) || !Inside(ty)) continue;
            said.Add((tx, ty, input.Measure(words)));
            scene.Texts.Add(new SceneText(words, tx, ty, SceneTextKind.PriceAxis));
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

        uint LineColour(int n, string role) => s.Colour(n) ?? Colour(role, c);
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
                        Fill(X(i) - 1.5, y - 1.5, X(i) + 1.5, y + 1.5, s.Colour(n) ?? Side(i));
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
                        for (var k = 0; k < s.Wide(n); k++)
                            ChartScene.AddLine(scene, X(i - 1), scene.YOf(before) + k, X(i), y + k, role == "trend" ? Side(i) : LineColour(n, role), 0, h);
                        break;
                }
            }
        }
    }

    /// <summary>
    /// The tables of the scripts on this chart, over everything else on it. Two in
    /// one place stand one under the other; one too tall or wide for the chart is cut there.
    /// </summary>
    public static void Tables(ChartScene scene, ChartSceneInput input)
    {
        var (w, h, c) = (scene.PlotWidth, scene.PlotHeight, input.Colours);
        var row = input.FontSize * 1.6;
        var used = new Dictionary<string, double>();
        foreach (var t in input.Studies.SelectMany(s => s.Tables))
        {
            var columns = Enumerable.Range(0, t.Rows[0].Count).Select(k => t.Rows.Max(r => input.Measure(r[k].Text)) + 14).ToList();
            var (wide, tall) = (columns.Sum(), t.Rows.Count * row);
            var down = used.GetValueOrDefault(t.Place);
            used[t.Place] = down + tall + 6;
            var x = Math.Max(4, t.Place.EndsWith("left", StringComparison.Ordinal) ? 8 : t.Place.EndsWith("center", StringComparison.Ordinal) ? (w - wide) / 2 : w - wide - 8);
            var y = Math.Max(4, t.Place.StartsWith("bottom", StringComparison.Ordinal) ? h - tall - 8 - down : t.Place.StartsWith("middle", StringComparison.Ordinal) ? (h - tall) / 2 + down : 8 + down);
            var (right, bottom) = (Math.Min(w, x + wide), Math.Min(h, y + tall));
            if (right <= x || bottom <= y) continue;
            // Nothing written under it shows through.
            scene.Texts.RemoveAll(s => s.Kind == SceneTextKind.PriceAxis && s.X < right && s.X + input.Measure(s.Text) > x && s.Y > y - input.FontSize / 2 && s.Y < bottom + input.FontSize / 2);
            scene.Rects.Add(new SceneRect(x, y, right - x, bottom - y, c.Outline));
            scene.Rects.Add(new SceneRect(x + 1, y + 1, Math.Max(0, right - x - 2), Math.Max(0, bottom - y - 2), c.Surface));
            for (var r = 0; r < t.Rows.Count && y + (r + 1) * row <= bottom + 0.5; r++)
            {
                var left = x;
                for (var k = 0; k < columns.Count; k++)
                {
                    var (text, ground) = t.Rows[r][k];
                    if (left + columns[k] > right + 0.5) break;
                    // A tint of the script's colour: the words keep the chart's own ink and stay readable on any of them.
                    if (ground is { } g && g >> 24 > 0) scene.Rects.Add(new SceneRect(left + 1, y + r * row + 1, columns[k] - 2, row - 2, Argb.WithAlpha(g, 0.28)));
                    if (text.Length > 0) scene.Texts.Add(new SceneText(text, left + 7, y + (r + 0.5) * row, SceneTextKind.PriceAxis));
                    left += columns[k];
                }
            }
        }
    }

    /// <summary>A study in a pane of its own, below the candles.</summary>
    public static void InPane(ChartScene scene, ChartSceneInput input, DrawnStudy s, double top, double height, string after,
        double left = 0, double width = -1, string before = "")
    {
        var boxed = width >= 0;
        var (w, c) = (boxed ? width : scene.PlotWidth, input.Colours);
        var (from, to) = input.Viewport.VisibleRange(input.Bars.Count);
        void Title(string text) => scene.Texts.Add(new SceneText(before + text + after, left + 8, top + input.FontSize, SceneTextKind.PriceAxis));
        if (s.Scale(from, to) is not { } scale)
        {
            var any = s.Lines.Any(l => l.Any(double.IsFinite));
            Title($"{s.PaneName}: {(any ? "nothing on this part of the chart" : s.Volume ? "none from this market" : "needs more candles")}");
            return;
        }
        var (lo, hi) = scale;
        double Y(double v) => top + 16 + (hi - v) / (hi - lo) * (height - 22);
        foreach (var level in s.Levels.Where(l => l >= lo && l <= hi))
            scene.Rects.Add(new SceneRect(left, Y(level), w, 1, c.Grid));

        var bar = input.Viewport.BarWidth(w);
        double X(int i) => left + input.Viewport.XOf(i, w) + bar / 2;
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
                    var (x1, x2) = (Math.Max(left, X(i) - wide / 2), Math.Min(left + w, X(i) + wide / 2));
                    var y = Math.Min(Y(v), Y(0));
                    if (x2 > x1) scene.Rects.Add(new SceneRect(x1, y, x2 - x1, Math.Max(1, Math.Abs(Y(v) - Y(0))), s.Colour(n) is { } own ? own : Argb.WithAlpha(v >= 0 ? c.Up : c.Down, 0.6)));
                }
                else if (double.IsFinite(s.At(n, i - 1)))
                {
                    ChartScene.AddLine(scene, X(i - 1), Y(s.At(n, i - 1)), X(i), Y(v), s.Colour(n) ?? Colour(role, c), top, top + height, left, left + w);
                }
            }
        }

        var last = double.NaN;
        for (var i = to; i >= from && double.IsNaN(last); i--) last = s.At(0, i);
        Title(double.IsNaN(last) ? s.PaneName : $"{s.PaneName}  {EngineStudies.Value(last)}");
        // A box has no scale of its own beside it: its name gives the value.
        if (boxed) return;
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
