using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>One part of the brand's admin.</summary>
public sealed record StaffSection(string Key, string Title, string Needs, string Group, string Purpose);

/// <summary>The staff's tools (web api/admin.ts CRM_SECTIONS), and what is checked before they change anything.</summary>
public static class Staff
{
    public static readonly IReadOnlyList<StaffSection> Sections = new StaffSection[]
    {
        new("members", "Members", "users.view", "People", "Member contacts, account links and signal access."),
        new("users", "Users", "users.view", "People", "Sign-in access, roles, channel grants and registered devices."),
        new("roles", "Roles", "roles.manage", "People", "What each member of the team may do."),
        new("accounts", "MT5 accounts", "accounts.view", "Broker", "The MT5 accounts members have added."),
        new("channels", "Channel access", "channels.grant", "Broker", "The brand's names for its channels. Members granted a channel receive its signals."),
        new("profiles", "Broker profiles", "profiles.manage", "Broker", "Encrypted broker connection profiles supplied by the desk."),
        new("live", "Live calls", "live.manage", "Community", "Schedule calls, their join links and recordings."),
        new("events", "Hubs and events", "events.manage", "Community", "Hubs, events and who has a place."),
        new("traders", "Trader profiles", "traders.manage", "Community", "Trader biographies and learning notes."),
        new("training", "Training and safeguarding", "channels.manage", "Community", "The brand’s own courses, and members held at the first training step."),
        new("branding", "Branding", "branding.manage", "Brand", "The brand's name, logo, colour, registration and features."),
        new("telegram", "Telegram bot", "branding.manage", "Brand", "The brand's bot and its groups."),
        new("audit", "Audit log", "audit.view", "Brand", "Who changed the brand, and when."),
        new("brands", "Platform brands", "tenants.manage", "Platform", "Create brands, their web addresses and their availability."),
        new("partners", "White label and partners", "tenants.manage", "Platform", "Applications, and what brands pay and partners are owed."),
        new("platform-channels", "Platform channels", "channels.manage", "Platform", "Shared signal channels, and which brands get them."),
        new("platform-audit", "Platform audit", "audit.view_all", "Platform", "Administration across every brand."),
    };

    public static readonly string[] BrandSwitches =
    {
        "providers_can_share", "members_can_share", "live_streaming", "copy_markup", "public_scripts", "journal", "live_calls", "hubs_and_events", "trader_profiles", "orderflow", "orderflow_gold_hub",
    };

    private static readonly string[] PlatformOnly = { "tenants.manage", "channels.offer", "channels.manage", "audit.view_all" };

    public static List<StaffSection> For(IReadOnlyCollection<string> may) => Sections.Where(s => may.Contains(s.Needs)).ToList();

    /// <summary>What this member may give a role: only what they have, and platform powers only from the platform's own brand.</summary>
    public static List<string> Grantable(IEnumerable<string> may, bool platform) => may.Where(c => platform || !PlatformOnly.Contains(c)).ToList();

    private static readonly Dictionary<string, string> PowerNames = new()
    {
        ["users.view"] = "See members and users",
        ["users.manage"] = "Add and change members and users",
        ["users.promote"] = "Change people’s roles",
        ["roles.manage"] = "Make and change roles",
        ["accounts.view"] = "See MT5 accounts",
        ["channels.grant"] = "Give people channels",
        ["channels.label"] = "Rename channels",
        ["channels.trailing"] = "Allow trailing stops by channel",
        ["channels.manage"] = "Run every signal channel",
        ["channels.offer"] = "Offer channels to brands",
        ["profiles.manage"] = "Manage broker profiles",
        ["live.manage"] = "Schedule live calls",
        ["events.manage"] = "Run hubs and events",
        ["traders.manage"] = "Edit trader profiles",
        ["branding.manage"] = "Change branding and the bot",
        ["audit.view"] = "Read the audit log",
        ["audit.view_all"] = "Read every brand’s log",
        ["tenants.manage"] = "Manage every brand",
        ["sessions.revoke"] = "Sign people out",
        ["push.manage"] = "Manage devices for messages",
        ["signals.view_all"] = "See every signal",
        ["app.test_builds"] = "Get test versions of the app",
    };

    /// <summary>What a power lets someone do, in plain words. The key itself is only for the hub.</summary>
    public static string PowerWords(string key) => PowerNames.TryGetValue(key, out var words) ? words : SwitchWords(key.Replace('.', '_'));

    public static string PowerList(IEnumerable<string> keys) => string.Join(", ", keys.Select(PowerWords));

    public static string SwitchWords(string key) => char.ToUpperInvariant(key[0]) + key[1..].Replace('_', ' ');

    // ---- what staff type --------------------------------------------------------------

    private const string TimeShape = "yyyy-MM-dd HH:mm";

    public static string Time(long ms) => DateTimeOffset.FromUnixTimeMilliseconds(ms).LocalDateTime.ToString(TimeShape, CultureInfo.InvariantCulture);

    public static long TimeMs(string typed, string what)
    {
        if (!DateTime.TryParseExact(typed.Trim(), TimeShape, CultureInfo.InvariantCulture, DateTimeStyles.None, out var t))
            throw new InvalidOperationException($"{what}: write the date and time as 2027-03-31 18:30.");
        // An hour the clocks skip would silently become another one.
        if (TimeZoneInfo.Local.IsInvalidTime(t)) throw new InvalidOperationException($"{what}: the clocks skip that time. Choose another.");
        return new DateTimeOffset(t, TimeZoneInfo.Local.GetUtcOffset(t)).ToUnixTimeMilliseconds();
    }

    /// <summary>A whole number above 0, or null for an empty field.</summary>
    public static long? Whole(string typed, string what) => typed.Trim().Length == 0 ? null
        : long.TryParse(typed.Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out var n) && n is > 0 and < 9_007_199_254_740_991 ? n
        : throw new InvalidOperationException($"{what}: a whole number above 0.");

    public static JsonArray Logins(string typed) =>
        new(typed.Split(new[] { ' ', ',', '\r', '\n', '\t' }, StringSplitOptions.RemoveEmptyEntries).Select(t => (JsonNode?)JsonValue.Create(Whole(t, "MT5 account numbers")!.Value)).ToArray());

    public static string Need(string typed, string what) => typed.Trim() is { Length: > 0 } t ? t : throw new InvalidOperationException($"{what} is missing.");

    public static JsonObject LiveCall(IReadOnlyDictionary<string, string> f, bool members, bool edit)
    {
        var o = new JsonObject
        {
            ["title"] = Need(f["title"], "Call title"), ["description"] = f["description"], ["starts_ms"] = TimeMs(f["starts"], "Starts"), ["duration_min"] = Whole(f["duration"], "Minutes") ?? throw new InvalidOperationException("Minutes is missing."),
            ["educator_id"] = Whole(f["educator"], "Trader’s user number"), ["join_url"] = f["join"].Trim(), ["recording_url"] = f["recording"].Trim(), ["members_only"] = members,
        };
        if (edit) o["status"] = f["status"];
        return o;
    }

    public static JsonObject Event(IReadOnlyDictionary<string, string> f, bool members, bool edit, bool series)
    {
        var online = f["kind"] == "online";
        var (starts, ends) = (TimeMs(f["starts"], "Starts"), TimeMs(f["ends"], "Ends"));
        if (ends <= starts) throw new InvalidOperationException("The event must end after it starts.");
        if (online && !f["join"].Trim().StartsWith("https://", StringComparison.Ordinal)) throw new InvalidOperationException("An online event needs a join link starting https://.");
        double? hours = f["cutoff"].Trim().Length == 0 ? null : OrderDraft.Typed(f["cutoff"]) is { } h && h is >= 0 and <= 720 ? h : throw new InvalidOperationException("Bookings close: hours before the start, 0 to 720.");
        var o = new JsonObject
        {
            ["title"] = Need(f["title"], "Event title"), ["description"] = f["description"], ["kind"] = online ? "online" : "in_person", ["location"] = online ? "" : f["location"],
            ["hub_id"] = online ? null : Whole(f["hub"], "Hub"), ["join_url"] = online ? f["join"].Trim() : "", ["starts_ms"] = starts, ["ends_ms"] = ends,
            ["capacity"] = Whole(f["capacity"], "Places"), ["cutoff_min"] = hours is { } x ? (long)Math.Round(x * 60) : null, ["members_only"] = members,
        };
        if (edit) { o["status"] = f["status"]; if (series) o["series"] = true; }
        return o;
    }

    // ---- monitoring -------------------------------------------------------------------

    public static string Service(string key) => key switch { "desk" => "Desk engine", "watcher" => "Telegram watcher", "strategies" => "Strategy runner", _ => key };

    public static string Cause(string category) => category switch
    {
        "mt5_login_error" => "✕ MT5 login failed", "network_lost" => "✕ Network lost", "mobile_handoff" => "▲ Changed network", "broker_closed" => "▲ Broker closed the line", "timeout" => "▲ Timed out",
        "order_refused" => "▲ Order refused", "reconnected" => "✓ Reconnected", "engine_warning" => "▲ Engine warning", "error" => "✕ Error", _ => category.Replace('_', ' '),
    };

    public static string Ago(long? ms, long now)
    {
        if (ms is not > 0) return "never";
        var s = Math.Max(0, now - ms.Value) / 1000;
        return s < 60 ? $"{Math.Max(1, s)} s ago" : s < 3600 ? $"{s / 60} min ago" : s < 86400 ? $"{s / 3600} h ago" : $"{s / 86400} d ago";
    }

    /// <summary>The one line at the top: nothing is called working that was not seen working.</summary>
    public static string Health(IReadOnlyList<JsonObject>? services, JsonObject? telemetry)
    {
        if (services is null) return "The state of the services could not be read.";
        if (services.Count == 0) return "No services are being watched.";
        var down = services.Count(s => !J.B(s, "up"));
        if (down > 0) return $"✕ {down} {(down == 1 ? "service is" : "services are")} not working.";
        return telemetry is null ? "✓ All watched services are working."
            : !J.B(telemetry, "enabled") ? "✓ Services are working. Their reporting is turned off."
            : J.D(telemetry, "failed_batches") > 0 ? "▲ Services are working, but some of their reports failed to send." : "✓ All watched services are working.";
    }
}
