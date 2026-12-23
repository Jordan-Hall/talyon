using System;
using System.Collections.Generic;
using System.Linq;
using Kedge.Desktop.Windows.Core;
using Kedge.Desktop.Windows.Native;

namespace Kedge.Desktop.Windows.Services;

/// <summary>The shared Rust studies, worked out in this process.</summary>
public static class StudyEngine
{
    private static bool _loaded;

    /// <summary>Fills <see cref="EngineStudies.Catalogue"/> once.</summary>
    public static void Load()
    {
        if (_loaded) return;
        _loaded = true;
        try
        {
            EngineStudies.Catalogue = EngineStudies.ReadCatalogue(GdDesktopBridge.TakeString(GdDesktopBridge.gd_desktop_study_catalogue()));
        }
        catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
        {
            // The chart works without them, and the picker says so.
        }
    }

    /// <summary>What the market was doing around a trade. Without it the replay still works, and says why it is missing.</summary>
    public static ReviewStructure Review(IReadOnlyList<Bar> bars, TradeReview trade, int entry, int? exit, int digits)
    {
        try { return ReviewStructure.Read(GdDesktopBridge.TakeString(GdDesktopBridge.gd_trade_review(ReviewStructure.Request(bars, trade, entry, exit, digits))), bars.Count); }
        catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException) { return ReviewStructure.Missing("this copy of the app does not have it."); }
    }

    public static List<DrawnStudy> Draw(IReadOnlyList<Bar> bars, IEnumerable<string> keys, System.Text.Json.Nodes.JsonObject? settings = null)
    {
        // A study saved by a newer app that this build does not know is left alone.
        var known = keys.Where(k => EngineStudies.Catalogue.Any(s => s.Key == k)).ToList();
        if (known.Count == 0 || bars.Count == 0) return new List<DrawnStudy>();
        return EngineStudies.Read(GdDesktopBridge.TakeString(GdDesktopBridge.gd_desktop_compute_studies(EngineStudies.Request(bars, known, settings))));
    }
}
