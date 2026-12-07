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

    public static List<DrawnStudy> Draw(IReadOnlyList<Bar> bars, IEnumerable<string> keys)
    {
        // A study saved by a newer app that this build does not know is left alone.
        var known = keys.Where(k => EngineStudies.Catalogue.Any(s => s.Key == k)).ToList();
        if (known.Count == 0 || bars.Count == 0) return new List<DrawnStudy>();
        return EngineStudies.Read(GdDesktopBridge.TakeString(GdDesktopBridge.gd_desktop_compute_studies(EngineStudies.Request(bars, known))));
    }
}
