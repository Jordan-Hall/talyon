using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Controls;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Pages;

/// <summary>The courses and what the member has done of them. Signed out, the courses alone.</summary>
internal static class Course
{
    public static async Task<JsonNode?> LoadAsync() => await DesktopSession.Account.Hub.AskAsync(HttpMethod.Get, DesktopSession.Account.Auth.SignedIn ? "/v1/training/me" : "/v1/public/training/catalogue");
    public static bool Cleared(JsonNode? me) => J.S(J.O(me, "state"), "risk_status") == "cleared";
    public static List<string> Done(JsonNode? me) => J.Words(J.O(me, "state"), "completed_lessons");
}

internal sealed partial class TrainingPage : Page
{
    private static string _tab = "Courses";
    private readonly StackPanel _place = new() { Spacing = 14 };

    /// <summary>The drill to open the page on, from a track or the coach.</summary>
    public static void OpenDrill(string id)
    {
        _tab = id.StartsWith("pine:", StringComparison.Ordinal) ? "Script practice" : "Chart drills";
        DrillLab.First = id;
        DesktopSession.Go("/training");
    }

    public TrainingPage() : base("Courses, chart drills and calculators. For learning only, not financial advice. Trading can lose you money.")
    {
        Body.Children.Add(_place);
        Show();
    }

    private void Show()
    {
        _place.Children.Clear();
        _place.Children.Add(Make.Wrapped(new[] { "Courses", "Chart drills", "Script practice", "Calculators" }.Select(t => (UIElement?)Make.Chip(t, t == _tab, () => { _tab = t; Show(); })).ToArray()));
        _place.Children.Add(_tab switch
        {
            "Chart drills" => new Loader("your training", async () => new DrillLab(Course.Cleared(SignedIn ? await QuietAsync() : null))),
            "Script practice" => ScriptPractice(),
            "Calculators" => new CalculatorCards(),
            _ => Courses(),
        });
    }

    private static async Task<JsonNode?> QuietAsync()
    {
        try { return await Course.LoadAsync(); }
        catch (Exception e) when (e is HubError or HttpRequestException or TaskCanceledException) { return null; }
    }

    private Loader Courses()
    {
        Loader? all = null;
        all = new Loader("the courses", async () =>
        {
            var me = await Course.LoadAsync();
            var state = J.O(me, "state");
            var stack = new StackPanel { Spacing = 14 };
            if (!SignedIn) stack.Children.Add(Make.Card(Make.Text("Sign in to keep your progress, take the quizzes and earn the certificate. You can read the lessons without it."), Make.Wrapped(Make.Button("Sign in", () => DesktopSession.Go("/settings/accounts", "sign-in"), primary: true))));
            else
            {
                stack.Children.Add(Make.Card(Make.Figures(("Ready to trade", $"{J.D(state, "readiness_score"):0}%", null), ("Days in a row", $"{J.D(state, "streak_days"):0}", null), ("Lessons done", $"{Course.Done(me).Count}", null),
                    ("First check", J.S(state, "risk_status") switch { "cleared" => "✓ Done", "hold" => "▲ On hold", _ => "Not done yet" }, null)),
                    Make.Wrapped(Make.Button("Practise on a paper account", () => DesktopSession.Go("/settings/accounts", "add-paper")))));
                if (!Course.Cleared(me)) stack.Children.Add(Gate(me, () => all!.ReloadAsync()));
            }
            foreach (var c in J.List(state, "certificates"))
                stack.Children.Add(Make.Notice(Make.Stack(2, Make.Text(J.S(c, "title") is { Length: > 0 } t ? t : "Trading readiness certificate", "KRowTitle"), Make.Text($"Awarded to {(J.S(c, "holder") is { Length: > 0 } h ? h : "you")}. Number {J.S(c, "id")}.", "KReason"))));
            if (SignedIn) stack.Children.Add(Loader.Hub("your coach", "/v1/training/coach", Coach));
            foreach (var t in J.List(me, "tracks")) stack.Children.Add(Track(t, me));
            return stack;
        });
        return all;
    }

    private static UIElement? Coach(JsonNode? n)
    {
        var tips = J.List(n, "recommendations");
        if (tips.Count == 0) return null;
        return Make.Card(tips.Select((r, i) => (UIElement?)Make.Row(Make.Stack(2, Make.Text((J.S(r, "severity") == "high" ? "▲ " : "") + J.S(r, "title"), "KRowTitle"), Make.Text(J.S(r, "detail"), "KReason")),
                Make.Wrapped(J.S(r, "track_id") is { Length: > 0 } t ? Make.Button("Open the course", () => DesktopSession.Go("/training/" + t), $"Open the course for {J.S(r, "title")}") : null,
                    J.S(r, "drill_id") is { Length: > 0 } d ? Make.Button("Open the drill", () => OpenDrill(d), $"Open the drill for {J.S(r, "title")}") : null), i < tips.Count - 1))
            .Prepend(Make.Text($"From {J.D(n, "trades_analysed"):0} of your closed trades.", "KReason")).Prepend(Make.Heading("What would help you most")).ToArray());
    }

    private static Border Track(JsonObject t, JsonNode? me)
    {
        var done = Course.Done(me);
        var lessons = J.List(t, "lessons");
        var quiz = J.O(J.O(J.O(me, "state"), "quiz_scores"), J.S(t, "quiz_id"));
        var read = lessons.Count(l => done.Contains(J.S(l, "id")));
        return Make.Card(Make.Row(Make.Stack(2, Make.Text($"{J.D(t, "number"):0}. {J.S(t, "title")}", "KRowTitle"), Make.Text(J.S(t, "subtitle"), "KReason"),
                Make.Text($"{read} of {lessons.Count} lessons, {J.D(t, "estimated_minutes"):0} min. {(J.B(quiz, "passed") ? $"✓ Quiz passed, {J.D(quiz, "best_pct"):0}%." : J.B(t, "free") ? "Free." : "")}", "KReason")),
            Make.Button(read > 0 && read < lessons.Count ? "Carry on" : "Open", () => DesktopSession.Go("/training/" + J.S(t, "id")), $"Open {J.S(t, "title")}"), line: false));
    }

    /// <summary>The check before the courses can be marked done. What it asks and what it decides are the hub's.</summary>
    private Border Gate(JsonNode? me, Func<Task> done)
    {
        var state = J.O(me, "state");
        var hold = J.S(state, "risk_status") == "hold";
        var answers = new JsonObject();
        var card = Make.Card(Make.Heading("Should you be trading right now?"));
        var stack = (StackPanel)card.Child;
        if (hold)
        {
            stack.Children.Add(Make.Text("Your answers say that trading could do you real harm at the moment, so the courses are paused. This is to look after you, and it can change."));
            foreach (var r in J.Words(state, "risk_reasons")) stack.Children.Add(Make.Text("• " + r));
            stack.Children.Add(Make.Text("Free and confidential help in the UK:", "KRowTitle"));
            foreach (var s in J.List(me, "uk_support")) stack.Children.Add(Make.Row($"{J.S(s, "name")}, {J.S(s, "phone")}", J.S(s, "note"), Make.Button("Open", () => Open(J.S(s, "url")), $"Open the website of {J.S(s, "name")}")));
            stack.Children.Add(Make.Text("When things have settled you can answer again."));
        }
        else stack.Children.Add(Make.Text("A minute of honest answers, before the lessons, quizzes and drills can count. Tick what is true for you."));
        foreach (var (key, words) in new[]
                 {
                     ("is_18_or_older", "I am 18 or older."), ("can_afford_loss", "I would only risk money I can lose completely, with no effect on rent, bills or family."),
                     ("using_borrowed_money", "I plan to trade with borrowed money, a credit card, an overdraft or a loan."), ("in_financial_distress", "I am behind on bills, or hoping trading will clear a debt."),
                     ("trading_under_emotional_distress", "I am very upset at the moment, or feel driven to win back losses."), ("understands_no_guarantees", "I understand this is teaching, not financial advice, and that most people lose money trading these markets."),
                     ("commits_to_risk_cap", "I will learn to size my trades, risking 1% or less, and to use stops, before I use real money."),
                 })
        {
            answers[key] = false;
            var tick = new CheckBox { Content = Make.Text(words) };
            AutomationProperties.SetName(tick, words);
            tick.Click += (_, _) => answers[key] = tick.IsChecked == true;
            stack.Children.Add(tick);
        }
        stack.Children.Add(Make.Wrapped(Make.Work(hold ? "Send my answers again" : "Send my answers", async () =>
        {
            await HubAsync(HttpMethod.Post, "/v1/training/risk-gate", answers.DeepClone());
            await done();
        }, Say, primary: true, busy: "Sending…")));
        return card;
    }

    private static Border ScriptPractice()
    {
        var exercises = new[]
        {
            ("Averages on the candles", "Draw a fast and a slow average on gold, one hour candles, and look for where they cross.",
                "//@version=6\nindicator(\"Training EMA 9/21\", overlay=true)\nfast = ta.ema(close, 9)\nslow = ta.ema(close, 21)\nplot(fast, \"Fast EMA\", color=color.blue, linewidth=2)\nplot(slow, \"Slow EMA\", color=color.orange, linewidth=2)\n"),
            ("A study in its own pane", "Draw RSI under the candles, with lines at 70 and 30. overlay=false is what gives it a pane of its own.",
                "//@version=6\nindicator(\"Training RSI 14\", overlay=false)\nr = ta.rsi(close, 14)\nplot(r, \"RSI 14\", color=color.purple, linewidth=2)\nhline(70, \"Overbought\", color=color.red)\nhline(30, \"Oversold\", color=color.green)\n"),
        };
        return Make.Card(exercises.Select((e, i) => (UIElement?)Make.Row(e.Item1, e.Item2, Make.Button("Open in the script editor", () => StudioPage.Practise(e.Item3), $"Open {e.Item1} in the script editor"), i == 0))
            .Prepend(Make.Text("Each opens in the script editor with the code ready. Run it to see it on recorded gold candles, then change a number and run it again.", "KReason")).Prepend(Make.Heading("Learn to write a script")).ToArray());
    }
}

/// <summary>One course: its lessons, read or listened to, and its quiz.</summary>
internal sealed partial class TrackPage : Page
{
    private readonly string _id;
    private readonly StackPanel _place = new() { Spacing = 14 };
    private readonly Speaker _voice = new();
    private JsonNode? _me;
    private int _at;

    public TrackPage(string id)
    {
        _id = id;
        Body.Children.Add(Make.Wrapped(Make.Link("‹ All courses", () => DesktopSession.Go("/training"))));
        Body.Children.Add(new Loader("this course", async () =>
        {
            _me = await Course.LoadAsync();
            if (Track is null) return Make.Text("This course is not there any more.");
            var done = Course.Done(_me);
            _at = Math.Max(0, J.List(Track, "lessons").FindIndex(l => !done.Contains(J.S(l, "id"))));
            Show();
            return _place;
        }));
    }

    private JsonObject? Track => J.List(_me, "tracks").FirstOrDefault(t => J.S(t, "id") == _id);

    protected override void Gone() => _voice.Dispose();

    private void Show()
    {
        var track = Track!;
        var done = Course.Done(_me);
        var lessons = J.List(track, "lessons");
        var cleared = Course.Cleared(_me);
        _voice.Stop();
        _place.Children.Clear();
        _place.Children.Add(Make.Stack(4, Make.Heading($"{J.D(track, "number"):0}. {J.S(track, "title")}", 1), Make.Text(J.S(track, "subtitle"), "KReason"),
            J.S(track, "drill_id") is { Length: > 0 } drill ? Make.Wrapped(Make.Button("Open its drill", () => TrainingPage.OpenDrill(drill))) : null));
        if (SignedIn && !cleared) _place.Children.Add(Make.Notice(Make.Stack(6, Make.Text("Lessons and quizzes count once the first check on the Training page is done."), Make.Wrapped(Make.Button("Do the check", () => DesktopSession.Go("/training"))))));
        _place.Children.Add(Make.Wrapped(lessons.Select((l, i) => (UIElement?)Make.Chip($"{i + 1}. {J.S(l, "title")}{(done.Contains(J.S(l, "id")) ? ", done" : $", {J.D(l, "minutes"):0} min")}", i == _at, () => { _at = i; Show(); })).ToArray()));
        if (lessons.ElementAtOrDefault(_at) is { } lesson) _place.Children.Add(Lesson(lesson, done.Contains(J.S(lesson, "id")), cleared, _at < lessons.Count - 1));
        if (J.List(track, "quiz_questions") is { Count: > 0 } questions) _place.Children.Add(Quiz(track, questions, cleared));
    }

    private Border Lesson(JsonObject l, bool done, bool cleared, bool more)
    {
        var words = $"{J.S(l, "title")}. {J.S(l, "summary")}. {J.S(l, "body")}";
        Button? listen = null;
        listen = Make.Work("Listen", async () => await _voice.ToggleAsync(words, playing => listen!.Content = playing ? "Stop" : "Listen"), Say, "Listen to this lesson, or stop");
        var speed = Make.Pick("", new[] { ("1", "Normal speed"), ("1.25", "1.25×"), ("1.5", "1.5×") }, _voice.Rate.ToString(System.Globalization.CultureInfo.InvariantCulture), v => _voice.Rate = double.Parse(v, System.Globalization.CultureInfo.InvariantCulture), 130);
        AutomationProperties.SetName(speed, "Speed");
        var body = Make.Text(J.S(l, "body"));
        body.IsTextSelectionEnabled = true;
        var card = Make.Card(Make.Heading(J.S(l, "title")), Make.Text(J.S(l, "summary"), "KReason"), Make.Wrapped(listen, speed, J.S(l, "video_url") is { Length: > 0 } video ? Make.Button("Watch the video", () => Open(video), "Watch the video. Opens your browser") : null), body);
        var stack = (StackPanel)card.Child;
        foreach (var k in J.Words(l, "key_takeaways")) stack.Children.Add(Make.Text("• " + k));
        stack.Children.Add(Make.Wrapped(!SignedIn ? Make.Button("Sign in to mark it done", () => DesktopSession.Go("/settings/accounts", "sign-in"))
                : done ? Make.Text("✓ Done", "KRowTitle") : Make.Work("Mark as done", async () =>
                {
                    Took(await HubAsync(HttpMethod.Post, $"/v1/training/lessons/{Uri.EscapeDataString(J.S(l, "id"))}/complete", new JsonObject()));
                    if (more) _at++;
                    Show();
                }, Say, primary: true, enabled: cleared, busy: "Saving…"),
            more ? Make.Button("Next lesson", () => { _at++; Show(); }) : null));
        return card;
    }

    private void Took(JsonNode? answer)
    {
        if ((J.O(answer, "state") ?? answer as JsonObject) is { } state && state["completed_lessons"] is not null) ((JsonObject)_me!)["state"] = state.DeepClone();
    }

    private Border Quiz(JsonObject track, List<JsonObject> questions, bool cleared)
    {
        var picked = new int?[questions.Count];
        var result = new StackPanel { Spacing = 6 };
        AutomationProperties.SetLiveSetting(result, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        var card = Make.Card(Make.Heading("Quiz"), Make.Text($"{J.D(track, "quiz_pass_pct"):0}% passes. You can take it as often as you like.", "KReason"));
        var stack = (StackPanel)card.Child;
        for (var i = 0; i < questions.Count; i++)
        {
            var at = i;
            var options = new RadioButtons { Header = Make.Text($"{i + 1}. {J.S(questions[i], "prompt")}", "KRowTitle") };
            foreach (var o in J.Words(questions[i], "options")) options.Items.Add(Make.Text(o));
            options.SelectionChanged += (_, _) => picked[at] = options.SelectedIndex >= 0 ? options.SelectedIndex : null;
            stack.Children.Add(options);
        }
        stack.Children.Add(Make.Wrapped(!SignedIn ? Make.Button("Sign in to take the quiz", () => DesktopSession.Go("/settings/accounts", "sign-in")) : Make.Work("Mark my answers", async () =>
        {
            if (Array.FindIndex(picked, p => p is null) is >= 0 and var missing) { Fill(result, Make.Text($"▲ Answer question {missing + 1} first.")); return; }
            var r = await HubAsync(HttpMethod.Post, $"/v1/training/quizzes/{Uri.EscapeDataString(J.S(track, "quiz_id"))}/attempt", new JsonObject { ["answers"] = new JsonArray(picked.Select(p => (JsonNode?)p!.Value).ToArray()) });
            Took(r);
            var lines = J.List(r, "feedback").Select(f => (UIElement?)Make.Text($"{(J.B(f, "correct") ? "✓ Right." : "✕ Not right.")} {J.S(f, "explanation")}")).ToList();
            Fill(result, lines.Prepend(Make.Text($"{(J.B(r, "passed") ? "✓ Passed" : "Not passed yet")}: {J.D(r, "score_pct"):0}%. {J.D(r, "pass_pct"):0}% is needed.", "KRowTitle")).ToArray());
        }, w => Fill(result, Make.Text("▲ " + w)), primary: true, enabled: cleared, busy: "Marking…")));
        stack.Children.Add(result);
        return card;
    }

    private static void Fill(StackPanel into, params UIElement?[] lines)
    {
        into.Children.Clear();
        foreach (var l in lines) if (l is not null) into.Children.Add(l);
    }
}

/// <summary>Reads a lesson aloud with Windows' own voice.</summary>
internal sealed partial class Speaker : IDisposable
{
    private global::Windows.Media.Playback.MediaPlayer? _player;
    private Action<bool>? _told;
    public double Rate { get; set; } = 1;

    public async Task ToggleAsync(string words, Action<bool> tell)
    {
        if (_player is not null) { Stop(); return; }
        var player = _player = new global::Windows.Media.Playback.MediaPlayer();
        _told = tell;
        tell(true);
        var queue = Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread();
        using var voice = new global::Windows.Media.SpeechSynthesis.SpeechSynthesizer();
        voice.Options.SpeakingRate = Rate;
        var sound = await voice.SynthesizeTextToStreamAsync(words);
        if (!ReferenceEquals(player, _player)) return;
        player.MediaEnded += (_, _) => queue.TryEnqueue(() => { if (ReferenceEquals(player, _player)) Stop(); });
        player.Source = global::Windows.Media.Core.MediaSource.CreateFromStream(sound, sound.ContentType);
        player.Play();
    }

    public void Stop()
    {
        if (_player is null) return;
        _player.Dispose();
        _player = null;
        _told?.Invoke(false);
    }

    public void Dispose() => Stop();
}

/// <summary>Mark the chart, and play a trade candle by candle, on recorded gold candles.</summary>
internal sealed partial class DrillLab : UserControl
{
    public static string First = Drills.MarkId;
    private readonly bool _counts;
    private readonly StackPanel _place = new() { Spacing = 12 };

    public DrillLab(bool counts)
    {
        _counts = counts;
        Content = _place;
        Show(First == Drills.ReplayId);
    }

    private void Show(bool replay)
    {
        First = replay ? Drills.ReplayId : Drills.MarkId;
        _place.Children.Clear();
        _place.Children.Add(Make.Wrapped(Make.Chip("Mark the chart", !replay, () => Show(false)), Make.Chip("Play the trade", replay, () => Show(true))));
        if (!_counts) _place.Children.Add(Make.Text(DesktopSession.Account.Auth.SignedIn ? "You can practise now. Your score is kept once the first check under Courses is done." : "You can practise now. Sign in to keep your score.", "KReason"));
        _place.Children.Add(replay ? Replay() : Marked());
    }

    private static PriceChart Chart()
    {
        var chart = new PriceChart { Height = 400 };
        chart.SetView(new ChartView { Levels = false, Volume = "off" });
        return chart;
    }

    private async Task SendAsync(string id, Mark mark, double risk, Action<string> say)
    {
        if (!_counts) return;
        try
        {
            await DesktopSession.Account.Hub.AskAsync(HttpMethod.Post, $"/v1/training/drills/{Uri.EscapeDataString(id)}/submit", new JsonObject { ["passed"] = mark.Passed, ["score_pct"] = mark.Score, ["summary"] = mark.Words, ["max_risk_pct"] = risk });
            say($"{mark.Words} Saved to your training.");
        }
        catch (Exception e) { say($"{mark.Words} ▲ Not saved. {Make.Problem(e)}"); }
    }

    private Border Marked()
    {
        var chart = Chart();
        var says = Make.Says();
        double price = 0;
        var graded = false;
        var box = Make.Field("Your price", "", null, "Press the chart, or type it");
        void Lines()
        {
            var lines = new List<ChartLine>();
            if (price > 0) lines.Add(new ChartLine("mark", "entry", price, "Your mark", LineLook.Entry));
            if (graded) lines.Add(new ChartLine("answer", "tp", DrillCandles.HigherLow, "The low that broke", LineLook.Target));
            chart.SetLines(lines);
        }
        chart.SetBars(DrillCandles.GoldH1.Take(Drills.MarkShown).ToList(), 2, 3600, true);
        box.TextChanged += (_, _) => { price = OrderDraft.Typed(box.Text) ?? 0; Lines(); };
        chart.PickPrice = p => box.Text = Math.Round(p, 2).ToString("F2", System.Globalization.CultureInfo.InvariantCulture);
        return Make.Card(Make.Heading("Where did the trend break?"), Make.Text("Real gold candles, one hour each, 24 to 28 July 2026. Mark the higher low whose break showed that the uptrend was over.", "KReason"), chart,
            Make.Wrapped(box, Make.Work("Check my mark", async () =>
            {
                var mark = Drills.GradeMark(price);
                graded = price > 0;
                Lines();
                Make.Say(says, $"{(mark.Passed ? "✓" : "✕")} {mark.Score}%. {mark.Words}");
                if (price > 0) await SendAsync(Drills.MarkId, mark, 0, w => Make.Say(says, $"{(mark.Passed ? "✓" : "✕")} {mark.Score}%. {w}"));
            }, w => Make.Say(says, w), primary: true)), says);
    }

    private Border Replay()
    {
        var chart = Chart();
        var bars = DrillCandles.GoldM15;
        var shown = Drills.ReplayShown;
        var trades = new List<DrillTrade>();
        var risk = 0.5;
        var first = true;
        var says = Make.Says();
        var place = new StackPanel { Spacing = 10 };
        var stop = Make.Field("Stop, dollars away", "6", width: 140);
        var target = Make.Field("Target, dollars away", "12", width: 140);
        void Draw()
        {
            chart.SetBars(bars.Take(shown).ToList(), 2, 900, first);
            if (!first) chart.GoToLatest();
            first = false;
            var open = trades.FindIndex(t => t.Open);
            var lines = new List<ChartLine>();
            if (open >= 0)
            {
                var t = trades[open];
                lines.Add(new ChartLine("t", "entry", t.Entry, t.Buy ? "▲ Bought" : "▼ Sold", LineLook.Entry, Buy: t.Buy));
                lines.Add(new ChartLine("t", "sl", t.Stop, "Stop", LineLook.Stop, Buy: t.Buy));
                lines.Add(new ChartLine("t", "tp", t.Target, "Target", LineLook.Target, Buy: t.Buy));
            }
            chart.SetLines(lines);
            place.Children.Clear();
            var now = bars[shown - 1];
            void Trade(bool buy)
            {
                if (OrderDraft.Typed(stop.Text) is not > 0 || OrderDraft.Typed(target.Text) is not > 0) { Make.Say(says, "▲ Give the stop and the target a distance."); return; }
                var (s, t) = (OrderDraft.Typed(stop.Text)!.Value, OrderDraft.Typed(target.Text)!.Value);
                trades.Add(new DrillTrade(buy, shown - 1, now.Close, Math.Round(buy ? now.Close - s : now.Close + s, 2), Math.Round(buy ? now.Close + t : now.Close - t, 2), risk));
                Draw();
            }
            void Step(int by)
            {
                for (var i = 0; i < by && shown < bars.Length; i++, shown++)
                    for (var k = 0; k < trades.Count; k++) trades[k] = trades[k].Step(shown, bars[shown]);
                Draw();
            }
            place.Children.Add(Make.Text($"Candle {shown} of {bars.Length}. Price now {now.Close:F2}.", "KRowTitle"));
            place.Children.Add(Make.Wrapped(new[] { 0.25, 0.5, 1, 2.5 }.Select(r => (UIElement?)Make.Chip($"Risk {r:0.##}%", r == risk, () => { risk = r; Draw(); })).ToArray()));
            place.Children.Add(open < 0
                ? Make.Wrapped(Make.Button("▲ Buy", () => Trade(true), "Buy at the price now, in this practice", enabled: shown < bars.Length), Make.Button("▼ Sell", () => Trade(false), "Sell at the price now, in this practice", enabled: shown < bars.Length))
                : Make.Wrapped(Make.Button("Stop to entry", () => { trades[open] = trades[open] with { Stop = trades[open].Entry }; Draw(); }, enabled: trades[open].Buy ? now.Close > trades[open].Entry : now.Close < trades[open].Entry),
                    Make.Button("Close it now", () => { trades[open] = trades[open].Close(shown - 1, now.Close, "closed by you"); Draw(); })));
            place.Children.Add(Make.Wrapped(Make.Button("Next candle", () => Step(1), primary: true, enabled: shown < bars.Length), Make.Button("Next 5", () => Step(5), "Next 5 candles", enabled: shown < bars.Length),
                Make.Work("Finish and mark it", async () =>
                {
                    for (var k = 0; k < trades.Count; k++) if (trades[k].Open) trades[k] = trades[k].Close(shown - 1, now.Close, "closed at the end");
                    Draw();
                    var (mark, most) = Drills.GradeReplay(trades);
                    Make.Say(says, $"{(mark.Passed ? "✓" : "✕")} {mark.Words}");
                    if (trades.Count > 0) await SendAsync(Drills.ReplayId, mark, most, w => Make.Say(says, $"{(mark.Passed ? "✓" : "✕")} {w}"));
                }, w => Make.Say(says, w)),
                Make.Button("Start again", () => { shown = Drills.ReplayShown; trades.Clear(); first = true; Make.Say(says, ""); Draw(); })));
            foreach (var t in trades.AsEnumerable().Reverse())
                place.Children.Add(Make.Text($"{(t.Buy ? "▲ Buy" : "▼ Sell")} at {t.Entry:F2}, {t.Risk:0.##}% risked: {(t.Open ? "open" : $"{t.How}, {(t.Result < 0 ? "−" : "+")}{Math.Abs(t.Result):F2}R")}"));
        }
        Draw();
        return Make.Card(Make.Heading("Play the London session"), Make.Text("Real gold candles, 15 minutes each, 14 July 2026. You see one candle at a time and none of what comes next. To pass: a stop and a target on each trade, a target at least 1.5 times the stop, and 1% or less at risk. Nothing here is sent anywhere as an order.", "KReason"),
            chart, Make.Wrapped(stop, target), place, says);
    }
}

/// <summary>Position size, the risk of a deep loss, and which sessions are open. Works without signing in.</summary>
internal sealed partial class CalculatorCards : UserControl
{
    private readonly DispatcherTimer _clock = new() { Interval = TimeSpan.FromSeconds(30) };

    public CalculatorCards()
    {
        var sessions = new StackPanel { Spacing = 0 };
        void Clock()
        {
            var now = DateTimeOffset.UtcNow;
            sessions.Children.Clear();
            sessions.Children.Add(Make.Text($"It is {now:HH:mm} UTC, {now.ToLocalTime():HH:mm} on this PC.", "KReason"));
            foreach (var s in Calculators.Sessions(now)) sessions.Children.Add(Make.Row(s.Name, $"{s.Hours}. {s.Words}", Make.Text(s.Open ? "● Open" : "○ Closed", "KRowTitle")));
        }
        _clock.Tick += (_, _) => Clock();
        Loaded += (_, _) => { Clock(); _clock.Start(); };
        Unloaded += (_, _) => _clock.Stop();
        Clock();
        Content = Make.Stack(14, Size(), Ruin(), Make.Card(Make.Heading("Sessions"), sessions));
    }

    private static double Of(TextBox box) => OrderDraft.Typed(box.Text) ?? double.NaN;

    private static Border Size()
    {
        var market = Calculators.Markets[0];
        var place = new StackPanel { Spacing = 8 };
        TextBox balance = null!, risk = null!, entry = null!, stop = null!;
        void Work()
        {
            if (stop is null) return;
            var s = Calculators.PositionSize(Of(balance), Of(risk), Of(entry), Of(stop), market.Contract);
            place.Children.Clear();
            place.Children.Add(Make.Figures(("Size", $"{s.Lots:0.00} lots", null), ("Lost if the stop is reached", $"{s.Money:#,0.00} ({s.Percent:0.00}%)", null), ("Distance to the stop", $"{s.Distance:0.#####}", null)));
            if (s.Warning is { } w) place.Children.Add(Make.Text("▲ " + w));
        }
        balance = Make.Field("Balance", "10000", _ => Work(), width: 130);
        risk = Make.Field("Risk, %", "1", _ => Work(), width: 100);
        entry = Make.Field("Entry", OrderDraft.Plain(market.Entry), _ => Work(), width: 130);
        stop = Make.Field("Stop", OrderDraft.Plain(market.Stop), _ => Work(), width: 130);
        var pick = Make.Pick("Market", Calculators.Markets.Select(m => (m.Symbol, m.Name)), market.Symbol, v =>
        {
            market = Calculators.Markets.First(m => m.Symbol == v);
            entry.Text = OrderDraft.Plain(market.Entry);
            stop.Text = OrderDraft.Plain(market.Stop);
        });
        Work();
        return Make.Card(Make.Heading("Position size"), Make.Text("For an account in dollars and a usual contract size. Your broker’s own contract may differ: the order ticket uses the real one.", "KReason"), Make.Wrapped(pick, balance, risk, entry, stop), place);
    }

    private static Border Ruin()
    {
        var place = new StackPanel { Spacing = 8 };
        TextBox wins = null!, reward = null!, risk = null!, trades = null!, limit = null!;
        void Work()
        {
            if (limit is null) return;
            place.Children.Clear();
            if (new[] { wins, reward, risk, trades, limit }.Any(b => !double.IsFinite(Of(b)))) { place.Children.Add(Make.Text("Give every box a number.")); return; }
            var edge = Calculators.Expectancy(Of(wins), Of(reward));
            var r = Calculators.RiskOfRuin(Of(wins), Of(reward), Of(risk), Of(trades), Of(limit));
            place.Children.Add(Make.Figures(($"Chance of losing {Of(limit):0.#}%", $"{r.Percent:0.#}%", null), ("Average result of a trade", $"{(edge.PerTrade < 0 ? "−" : "+")}{Math.Abs(edge.PerTrade):0.00}R", null),
                ("Win rate to break even", $"{edge.BreakEvenWins:0.#}%", null), ("Deepest fall, 19 times in 20", $"{r.Drawdown95:0.#}% or less", null), ("Losses in a row, 19 times in 20", $"{r.Streak95} or fewer", null)));
            place.Children.Add(Make.Text(edge.Words));
            place.Children.Add(new Curve(r.Sample, 110));
            place.Children.Add(Make.Text("One of the 1,000 made-up runs behind these figures, from a balance of 100. It is not a forecast.", "KReason"));
        }
        wins = Make.Field("Win rate, %", "45", _ => Work(), width: 110);
        reward = Make.Field("Win size, times the risk", "2", _ => Work(), width: 150);
        risk = Make.Field("Risk a trade, %", "0.75", _ => Work(), width: 120);
        trades = Make.Field("Trades", "100", _ => Work(), width: 90);
        limit = Make.Field("Loss you cannot pass, %", "10", _ => Work(), width: 170);
        Work();
        return Make.Card(Make.Heading("Risk of a deep loss"), Make.Text("The same results in a thousand different orders, to show how deep a normal run of losses can go.", "KReason"), Make.Wrapped(wins, reward, risk, trades, limit), place);
    }
}
