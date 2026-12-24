using System;
using System.Linq;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Kedge.Desktop.Windows.Core;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// The user's saved views: their own on every app when signed in, this PC's
/// until then. Runs on the window thread.
/// </summary>
internal static class SavedViewsService
{
    public static bool SignedIn => DesktopSession.Account.Auth.State is HubAuthState.SignedIn;

    /// <summary>Views made on this PC while signed out.</summary>
    public static int LocalCount => SavedViews.List(DesktopSession.State.LocalViews).Count;

    public static async Task<JsonObject> LoadAsync() =>
        SignedIn ? (await DesktopSession.Account.Hub.ChartWorkspaceAsync()).Saved : DesktopSession.State.LocalViews;

    /// <summary>Makes one change and keeps it, starting again from the newest when another app saved first.</summary>
    public static async Task<T> EditAsync<T>(Func<JsonObject, T> change)
    {
        if (DesktopSession.Account.Auth.State is not HubAuthState.SignedIn member)
        {
            var local = DesktopSession.State.LocalViews;
            // Views kept on this PC hold its scripts, as the shared ones do.
            local[ScriptShelf.On] = DesktopSession.State.Scripts.DeepClone();
            local[ScriptShelf.Off] = DesktopSession.State.ScriptsOff.DeepClone();
            var done = change(local);
            if (!JsonNode.DeepEquals(local[ScriptShelf.On], DesktopSession.State.Scripts))
                DesktopSession.Scripts.Take((JsonArray)local[ScriptShelf.On]!.DeepClone(), (JsonArray?)local[ScriptShelf.Off]?.DeepClone() ?? new JsonArray());
            local.Remove(ScriptShelf.On);
            local.Remove(ScriptShelf.Off);
            DesktopSession.SaveSoon();
            return done;
        }
        for (var attempt = 0; ; attempt++)
        {
            var (version, saved) = await DesktopSession.Account.Hub.ChartWorkspaceAsync();
            // Signed out, or someone else signed in, while it was on the way: never write into theirs.
            if (DesktopSession.Account.Auth.State is not HubAuthState.SignedIn now || now.UserId != member.UserId)
                throw new HubError(0, "signed out");
            var before = saved.DeepClone();
            var done = change(saved);
            if (JsonNode.DeepEquals(before, saved)) return done;
            try
            {
                await DesktopSession.Account.Hub.SaveChartWorkspaceAsync(version, saved);
                return done;
            }
            catch (HubError e) when (e.Code == 409 && attempt < 2)
            {
                // Read theirs and try again.
            }
        }
    }

    /// <summary>Adds the views made on this PC while signed out to the member's own.</summary>
    public static async Task AdoptAsync()
    {
        if (!SignedIn) return;
        var local = (JsonObject)DesktopSession.State.LocalViews.DeepClone();
        var added = await EditAsync(saved => SavedViews.Adopt(saved, local));
        foreach (var view in SavedViews.List(local).Take(added)) SavedViews.Delete(DesktopSession.State.LocalViews, view.Id);
        DesktopSession.SaveSoon();
    }
}
