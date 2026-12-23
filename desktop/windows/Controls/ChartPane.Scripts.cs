using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Kedge.Desktop.Windows.Controls;

/// <summary>Pine scripts on this chart: worked out away from the window's thread, and listed with the studies.</summary>
public sealed partial class ChartPane
{
    private readonly Dictionary<string, ScriptRun> _runs = new();
    private bool _scriptsBusy;
    private bool _scriptsDirty;
    private bool _scriptsQueued;
    private int _scriptsStamp;
    private (long Time, double Close) _scriptsEnd;
    private DateTime _scriptsAt;

    private void StartScripts()
    {
        DesktopSession.Scripts.Changed += OnScriptsChanged;
        DesktopSession.Copied.Changed += OnCopied;
        Chart.BarsChanged += AskScripts;
        AskScripts();
    }

    private void StopScripts()
    {
        DesktopSession.Scripts.Changed -= OnScriptsChanged;
        DesktopSession.Copied.Changed -= OnCopied;
        Chart.BarsChanged -= AskScripts;
    }

    private void OnCopied() => DispatcherQueue.TryEnqueue(() => { if (_started) Chart.SetCopied(DesktopSession.Copied.For(Symbol, Timeframe)); });

    private void OnScriptsChanged()
    {
        if (_scriptsQueued) return;
        _scriptsQueued = true;
        if (!DispatcherQueue.TryEnqueue(() => { _scriptsQueued = false; if (!_started) return; _scriptsStamp++; ShowLayout(); AskScripts(); })) _scriptsQueued = false;
    }

    /// <summary>The forming candle moved: own scripts follow it, a few seconds behind. The hub's are asked once a candle.</summary>
    private void ScriptsClock()
    {
        if (Chart.Bars.Count == 0 || _scriptsBusy || DateTime.UtcNow - _scriptsAt < TimeSpan.FromSeconds(3)) return;
        var end = Chart.Bars[^1];
        if ((end.Time, end.Close) == _scriptsEnd) return;
        _ = RunScriptsAsync(hubToo: end.Time != _scriptsEnd.Time);
    }

    private void AskScripts()
    {
        _scriptsDirty = true;
        if (!_scriptsBusy) _ = RunScriptsAsync(hubToo: true);
    }

    private async Task RunScriptsAsync(bool hubToo)
    {
        _scriptsBusy = true;
        try
        {
            do
            {
                hubToo |= _scriptsDirty;
                _scriptsDirty = false;
                // A burst of new candles or typed settings is one run.
                await Task.Delay(120);
                var (symbol, timeframe, bars) = (Symbol, Timeframe, Chart.Bars.ToList());
                var book = DesktopSession.Scripts;
                var own = book.Own.Where(s => s.Enabled).ToList();
                var installed = book.Installed.Where(s => !View.IsHidden("script:" + s.Id)).ToList();
                foreach (var gone in _runs.Keys.Where(k => own.All(s => s.Id != k) && installed.All(s => s.Id != k)).ToList())
                    _runs[gone] = _runs[gone] with { Drawn = Array.Empty<DrawnStudy>() };
                if (bars.Count < 2) { foreach (var k in _runs.Keys.ToList()) _runs[k] = _runs[k] with { Drawn = Array.Empty<DrawnStudy>() }; ShowScripts(); continue; }
                _scriptsEnd = (bars[^1].Time, bars[^1].Close);
                _scriptsAt = DateTime.UtcNow;
                var jobs = own.Select(async s => (s.Id, Run: await ScriptBook.RunAsync(s, symbol, timeframe, bars)))
                    .Concat(hubToo ? installed.Select(async s => (s.Id, Run: await book.RunAsync(s, symbol, timeframe, bars))) : Array.Empty<Task<(string, ScriptRun)>>());
                var done = await Task.WhenAll(jobs);
                if (!_started) return;
                // Of another market or replay step by now: the next round draws the right ones.
                if (symbol != Symbol || timeframe != Timeframe || Chart.Bars.Count == 0 || Chart.Bars[0].Time != bars[0].Time) { _scriptsDirty = true; continue; }
                foreach (var (id, run) in done)
                    // One that could not be run keeps the settings it had.
                    _runs[id] = run.Problem is not null && run.Inputs.Count == 0 && _runs.TryGetValue(id, out var had) ? run with { Inputs = had.Inputs } : run;
                ShowScripts();
            }
            while (_scriptsDirty && _started);
        }
        finally { _scriptsBusy = false; }
    }

    private string _problems = "";

    private void ShowScripts()
    {
        var order = ScriptIds();
        // The other apps keep one box for scripts that have a pane of their own: here it is the first one's.
        var first = true;
        var drawn = order.Where(_runs.ContainsKey).SelectMany(id => _runs[id].Drawn).Select(d =>
        {
            if (!d.OwnPane || !first) return d;
            first = false;
            return d.As(ScriptPane);
        }).ToList();
        Chart.SetScripts(drawn);
        var problems = string.Join('|', order.Select(id => _runs.GetValueOrDefault(id) is { } r ? $"{r.Problem}{r.Inputs.Count}{r.Overlay}" : ""));
        if (problems == _problems) return;
        _problems = problems;
        _scriptsStamp++;
        ShowLayout();
    }

    private const string ScriptPane = "pine";

    private static List<string> ScriptIds() => DesktopSession.Scripts.Own.Select(s => s.Id).Concat(DesktopSession.Scripts.Installed.Select(s => s.Id)).ToList();

    private IEnumerable<UIElement> ScriptRows(Func<string, string, Action, Button> small)
    {
        var book = DesktopSession.Scripts;
        var paned = false;
        UIElement Row(string id, string name, bool hidden, Action hide, Func<Task> remove)
        {
            var run = _runs.GetValueOrDefault(id);
            var problem = hidden ? null : run?.Problem;
            var words = Make.Text(name + (hidden ? " (hidden)" : problem is null ? "" : $". ▲ {problem}"), hidden ? "KReason" : "KBody");
            words.MinWidth = 150;
            words.MaxWidth = 230;
            var pane = !hidden && !paned && run is { Problem: null } && run.Drawn.Any(d => d.OwnPane);
            paned |= pane;
            var boxed = View.StudyBoxes.ContainsKey(ScriptPane);
            var gone = small("\uE711", $"Remove {name}", () => { });
            gone.Click += async (_, _) =>
            {
                gone.IsEnabled = false;
                try { await remove(); }
                catch (Exception e) { gone.IsEnabled = true; DesktopSession.Tell($"{name} was not removed. {Make.Problem(e)}"); }
            };
            return Make.Line(0, words,
                pane ? small(boxed ? "\uE73F" : "\uE740", boxed ? $"Back to its own pane: {name}" : $"Place on the chart: {name}", () =>
                {
                    Change(View.Place(ScriptPane, boxed ? null : ChartBox.First(View.StudyBoxes.Count)));
                    if (!boxed) Chart.PickBox(ScriptPane);
                }) : null,
                small(hidden ? "\uED1A" : "\uE7B3", $"{(hidden ? "Show" : "Hide")} {name}", hide),
                small("\uE713", $"{name} settings", () => ShowScriptSettings(id, name)), gone);
        }
        foreach (var s in book.Own) yield return Row(s.Id, s.Title, !s.Enabled, () => book.Show(s.Id, !s.Enabled), () => { book.TakeOff(s.Id); DesktopSession.Tell($"{s.Title} is off the chart. It stays in your scripts."); return Task.CompletedTask; });
        foreach (var s in book.Installed)
        {
            var key = "script:" + s.Id;
            yield return Row(s.Id, s.Title, View.IsHidden(key), () => { Change(View.Hide(key, !View.IsHidden(key))); AskScripts(); },
                async () => { await book.InstallAsync(ScriptShelf.HubId(s.Id)!.Value, false); DesktopSession.Tell($"{s.Title} is off your charts. You can install it again."); });
        }
    }

    /// <summary>What a script asks for. Each value is used once it is whole.</summary>
    private void ShowScriptSettings(string id, string name)
    {
        var book = DesktopSession.Scripts;
        var own = book.Find(id);
        var values = (JsonObject)(own?.Inputs ?? book.Installed.FirstOrDefault(s => s.Id == id)?.Inputs ?? new JsonObject()).DeepClone();
        var note = Make.Says();
        async void Set(string input, JsonNode? value)
        {
            if (value is null) { Make.Say(note, "▲ That value cannot be used. The last one is kept."); return; }
            values[input] = value;
            try
            {
                if (own is not null) book.SetInputs(id, (JsonObject)values.DeepClone());
                else await book.SetInstalledInputsAsync(id, (JsonObject)values.DeepClone());
                Make.Say(note, "");
            }
            catch (Exception e) { Make.Say(note, "▲ Not saved. " + Make.Problem(e)); }
        }
        var fields = Make.Stack(10, Make.Heading($"{name} settings"));
        var inputs = _runs.GetValueOrDefault(id)?.Inputs ?? Array.Empty<ScriptInput>();
        foreach (var i in inputs) fields.Children.Add(ScriptField.For(i with { Value = values[i.Name]?.DeepClone() ?? i.Value }, v => Set(i.Name, v)));
        if (inputs.Count == 0) fields.Children.Add(Make.Text("This script has no settings of its own.", "KReason"));
        fields.Children.Add(note);
        if (own is not null) fields.Children.Add(Make.Link("Open its code", () => { _sheet?.Hide(); DesktopSession.Go("/scripts/studio/own/" + id); }));
        ShowSheet(fields, LegendHost);
    }

    /// <summary>The scripts in the list of studies to add.</summary>
    private void ListScripts(string wanted)
    {
        var book = DesktopSession.Scripts;
        bool Fits(string name) => $"{name} script".Contains(wanted, StringComparison.OrdinalIgnoreCase);
        StudyList.Children.Add(GroupTitle("Scripts"));
        foreach (var (s, on) in book.Own.Select(s => (s, true)).Concat(book.Shelf.Select(s => (s, false))).Where(x => Fits(x.s.Title)))
        {
            var tick = new CheckBox { Content = s.Title, IsChecked = on };
            tick.Click += (_, _) =>
            {
                try { if (tick.IsChecked == true) book.Save(s with { Enabled = true }); else book.TakeOff(s.Id); }
                catch (InvalidOperationException e) { tick.IsChecked = false; DesktopSession.Tell(e.Message); }
            };
            StudyList.Children.Add(tick);
        }
        foreach (var s in book.Installed.Where(s => Fits(s.Title)))
        {
            var tick = new CheckBox { Content = s.Title + ", installed", IsChecked = !View.IsHidden("script:" + s.Id) };
            tick.Click += (_, _) => { Change(View.Hide("script:" + s.Id, tick.IsChecked != true)); AskScripts(); };
            StudyList.Children.Add(tick);
        }
        StudyList.Children.Add(Make.Link("Write a script", () => { StudiesFlyout.Hide(); DesktopSession.Go("/scripts/studio"); }));
        StudyList.Children.Add(Make.Link("Find more in the marketplace", () => { StudiesFlyout.Hide(); DesktopSession.Go("/scripts/marketplace"); }));
    }
}

/// <summary>One value a script asks for, as a box, a switch or a list. Used by the chart and the script editor.</summary>
internal static class ScriptField
{
    public static UIElement For(ScriptInput i, Action<JsonNode?> set)
    {
        if (i.Kind == "bool") return Make.Switch(i.Name, "", i.Value is JsonValue v && v.TryGetValue<bool>(out var on) && on, x => set(x), line: false);
        if (i.Options.Count > 0) return Make.Pick(i.Name, i.Options.Select(o => (o, o)), i.Words, x => set(x));
        var box = Make.Field(i.Name, i.Words);
        var last = box.Text;
        void Keep()
        {
            if (box.Text == last) return;
            var typed = i.Typed(box.Text);
            if (typed is null) box.Text = last;
            else last = box.Text;
            set(typed);
        }
        box.LostFocus += (_, _) => Keep();
        box.KeyDown += (_, e) => { if (e.Key == global::Windows.System.VirtualKey.Enter) Keep(); };
        return box;
    }
}
