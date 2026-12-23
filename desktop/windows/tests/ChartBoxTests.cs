using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class ChartBoxTests
{
    [Fact]
    public void A_box_never_leaves_the_plot_and_never_gets_too_small()
    {
        var box = ChartBox.First(0);
        Assert.Equal(new ChartBox(0.32, 0, 0.68, 0.24), box.Drag("move", 5000, -5000, 1000, 500));
        Assert.Equal(ChartBox.MinW, box.Drag("e", -5000, 0, 1000, 500).W * 1000, 1);
        Assert.Equal(ChartBox.MinH, box.Drag("s", 0, -5000, 1000, 500).H * 500, 1);
        var corner = box.Drag("nw", -100, -20, 1000, 500);
        Assert.Equal((0.2, 0.0), (corner.X, corner.Y));
        Assert.Equal(box, box.Drag("move", 10, 10, 0, 0));
        Assert.NotEqual(ChartBox.First(0), ChartBox.First(1));
    }

    [Fact]
    public void Edges_and_corners_are_told_apart()
    {
        var box = new ChartBox(0.1, 0.1, 0.5, 0.5);
        Assert.Equal("nw", box.GripAt(100, 50, 1000, 500));
        Assert.Equal("e", box.GripAt(603, 200, 1000, 500));
        Assert.Equal("move", box.GripAt(300, 200, 1000, 500));
        Assert.Null(box.GripAt(800, 200, 1000, 500));
    }

    [Theory]
    [InlineData("""{"x":0,"y":0.82,"w":1,"h":0.18}""", true)]
    [InlineData("""{"x":0.5,"y":0,"w":0.6,"h":0.1}""", false)]
    [InlineData("""{"x":0,"y":0,"w":0,"h":0.1}""", false)]
    [InlineData("""{"x":"0","y":0,"w":1,"h":0.1}""", false)]
    [InlineData("null", false)]
    public void Reads_only_boxes_that_fit(string json, bool good) => Assert.Equal(good, ChartBox.Read(JsonNode.Parse(json)) is not null);

    [Fact]
    public void Only_what_is_not_usual_is_kept_and_nonsense_is_refused()
    {
        var all = StudySettings.Set(new JsonObject(), "ema20", "period", 34)!;
        Assert.Equal("""{"ema20":{"period":34}}""", all.ToJsonString());
        Assert.Empty(StudySettings.Set(all, "ema20", "period", 20)!);
        Assert.Null(StudySettings.Set(all, "ema20", "period", 0));
        Assert.Null(StudySettings.Set(all, "ema20", "period", 2.5));
        Assert.Null(StudySettings.Set(all, "ema20", "nothing", 2));
        Assert.NotNull(StudySettings.Set(all, "bollinger", "deviations", 2.5));
        Assert.Equal("MACD 12, 26, 9", StudySettings.NameOf(all, "macd"));
        Assert.Equal(new[] { "Fast length", "Slow length", "Signal length" }, StudySettings.Fields(all, "macd").Select(f => f.Label));
    }
}

public class ChartHandsTests
{
    private static List<Bar> Bars() => Enumerable.Range(0, 300).Select(i => new Bar(1_795_000_500 + i * 900L, 100, 110, 90, 105, 10 + i % 7)).ToList();

    private static ChartSceneInput Input(ChartViewport view, ChartView? look = null, params ChartLine[] lines) => new()
    {
        Bars = Bars(), Viewport = view, Width = 880, Height = 520, Digits = 2, TimeframeSeconds = 900, LastPrice = 105,
        Colours = ChartColours.For(true, ChartPalette.Standard), FontSize = 12, Measure = t => t.Length * 7, NowUnix = 1_795_000_500 + 299 * 900L + 60,
        View = look ?? new ChartView(), Lines = lines, PickedBox = "volume",
    };

    [Fact]
    public void A_price_scale_set_by_hand_stays_through_new_prices_until_it_is_fitted_again()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        var shown = view.PriceRange(Bars(), 105)!.Value;
        view.ScalePrices(200, 400, shown, log: false);
        var hand = view.PriceRange(Bars(), 105)!.Value;
        Assert.True(hand.Max - hand.Min > shown.Max - shown.Min);
        Assert.Equal((shown.Max + shown.Min) / 2, (hand.Max + hand.Min) / 2, 6);
        view.OnBarsChanged(301);
        Assert.Equal(hand, view.PriceRange(Bars(), 9999));
        view.PanPrices(40, 400, log: false);
        Assert.True(view.PriceRange(Bars(), 105)!.Value.Min > hand.Min);
        view.FitPrices();
        Assert.Equal(shown, view.PriceRange(Bars(), 105));
        view.ScalePrices(200, 400, shown, log: false);
        view.Reset(300, 800);
        Assert.Null(view.HandPrices);
    }

    [Fact]
    public void Dragging_the_time_scale_makes_candles_wider_or_thinner()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        var before = view.BarsVisible;
        view.ScaleTime(200, 800, 300);
        Assert.True(view.BarsVisible < before);
        Assert.True(view.FollowLatest);
    }

    [Fact]
    public void Says_what_the_pointer_is_on()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        var line = new ChartLine("7", "sl", 100, "Stop", LineLook.Stop, Drag: true);
        var scene = ChartScene.Build(Input(view, new ChartView { Volume = "bottom" }, line, new ChartLine("7", "entry", 104, "Buy", LineLook.Entry)));
        Assert.Equal(2, scene.Lines.Count);
        var y = scene.YOf(100);
        Assert.Equal(new ChartHit("line", "7", "sl"), scene.Hit(400, y + 2));
        Assert.Equal("plot", scene.Hit(400, scene.YOf(104)).Kind); // an entry already filled does not move
        Assert.Equal("price", scene.Hit(scene.PlotWidth + 5, 100).Kind);
        Assert.Equal("time", scene.Hit(100, scene.AxisTop + 4).Kind);
        var top = ChartBox.Volume.Y * scene.PlotHeight;
        Assert.Equal(new ChartHit("box", "volume", Grip: "move"), scene.Hit(20, top + 10));
        Assert.Equal("plot", scene.Hit(500, top).Kind);
        Assert.Equal(new ChartHit("box", "volume", Grip: "n"), scene.Hit(500, top, "volume"));
    }

    [Fact]
    public void A_study_moved_onto_the_candles_gives_its_pane_back()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        var below = ChartScene.Build(Input(view, new ChartView { Rsi = true }));
        Assert.True(below.PaneHeight > 0);
        var placed = ChartScene.Build(Input(view, new ChartView { Rsi = true }.Place("rsi", ChartBox.First(0))));
        Assert.Equal(0, placed.PaneHeight);
        Assert.Contains(placed.Boxes, b => b.Key == "rsi");
        Assert.Contains(placed.Texts, t => t.Text.Contains("RSI 14"));
        var hidden = ChartScene.Build(Input(view, new ChartView { Rsi = true }.Hide("rsi", true).Drawn()));
        Assert.Equal(0, hidden.PaneHeight);
    }

    [Fact]
    public void Lines_can_be_switched_off_but_an_order_being_drawn_cannot()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        var look = new ChartView().Show("trades", false).Show("alerts", false).Show("grid", false);
        var scene = ChartScene.Build(Input(view, look, new ChartLine("7", "entry", 104, "Buy", LineLook.Entry), new ChartLine("a", "entry", 103, "Alert", LineLook.Alert),
            new ChartLine("draft", "entry", 102, "Buy limit", LineLook.Entry, true, true, Firm: true)));
        Assert.Equal(new[] { "draft" }, scene.Lines.Select(l => l.Line.Id));
    }

    [Fact]
    public void Volume_is_drawn_where_it_is_put()
    {
        var view = new ChartViewport();
        view.Reset(300, 800);
        int Count(string at) => ChartScene.Build(Input(view, new ChartView { Volume = at })).Rects.Count;
        Assert.True(Count("bottom") > Count("off"));
        Assert.True(Count("right") > Count("off"));
    }

    [Fact]
    public void The_chart_a_member_set_up_is_remembered_between_runs()
    {
        var look = new ChartView { Macd = true, Vwap = true, Levels = false, Volume = "bottom", VolumeBox = new ChartBox(0, 0.1, 0.5, 0.2), TradeBar = "chart" }
            .Place("macd", ChartBox.First(1)).Hide("vwap", true).Show("grid", false).WithSettings(StudySettings.Set(new JsonObject(), "macd", "fast", 8));
        var state = new DesktopState { Main = new ChartWindowState("XAUUSD", "M15", null, false) { View = look }, Tabs = new[] { "chart", "rules" }, Page = "/rules" };
        state.OneClick.Add("acct-1");
        state.Lots["XAUUSD"] = 0.05;
        var read = DesktopState.FromJson(state.ToJson());
        Assert.Equal(look, read.Main.View);
        Assert.Equal(new[] { "chart", "rules" }, read.Tabs);
        Assert.Equal("/rules", read.Page);
        Assert.Contains("acct-1", read.OneClick);
        Assert.Equal(0.05, read.Lots["XAUUSD"]);
        Assert.Empty(DesktopState.FromJson("{}").OneClick);
        Assert.Equal(new ChartView(), DesktopState.FromJson("""{"main":{"symbol":"XAUUSD","timeframe":"M15","view":{}}}""").Main.View);
    }

    [Fact]
    public void Moving_a_drawing_can_be_undone()
    {
        var set = new DrawingSet();
        var d = new Drawing(DrawingKind.Trend, 10, 1, 20, 2);
        set.Add(d);
        var moved = d.Moved(5, 0.5) with { Colour = "#ff0000", Width = 3 };
        set.Replace(d, moved);
        Assert.Equal((15L, 1.5, 25L, 2.5), (set.Items[0].Time1, set.Items[0].Price1, set.Items[0].Time2, set.Items[0].Price2));
        Assert.Equal(d.Id, set.Items[0].Id);
        set.Undo();
        Assert.Equal(d, set.Items[0]);
    }
}
