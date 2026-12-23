using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace Kedge.Desktop.Windows.Core;

/// <summary>What is checked and made ready before the longer staff forms are sent: series, learning steps, courses, the Telegram bot, partners and brands.</summary>
public static class StaffForms
{
    public const int MostRepeats = 52, MostGroups = 100, MostSteps = 30;

    private static InvalidOperationException Bad(string words) => new(words);

    // ---- pictures and reports -----------------------------------------------------------

    /// <summary>A picture's type from its name, or null when the hub does not take it.</summary>
    public static string? PictureType(string file) => Path.GetExtension(file).ToLowerInvariant() switch { ".png" => "image/png", ".jpg" or ".jpeg" => "image/jpeg", ".webp" => "image/webp", _ => null };

    public static void PictureFits(long bytes, int most)
    {
        if (bytes == 0) throw Bad("That file is empty.");
        if (bytes > most) throw Bad($"Choose a picture under {most / 1024} KB.");
    }

    /// <summary>The month before this one: the usual one to report.</summary>
    public static string LastMonth(DateTimeOffset now) => new DateTime(now.UtcDateTime.Year, now.UtcDateTime.Month, 1).AddMonths(-1).ToString("yyyy-MM", CultureInfo.InvariantCulture);

    public static string Month(string typed) => Regex.IsMatch(typed.Trim(), @"^[0-9]{4}-(0[1-9]|1[0-2])$") ? typed.Trim() : throw Bad("Month: write it as 2027-03.");

    // ---- events that repeat ---------------------------------------------------------------

    /// <summary>The later starts of a series, by the clock here: the same hour each time, and months without that date are left out.</summary>
    public static List<long> Repeats(long first, string every, int count, TimeZoneInfo zone)
    {
        var at = TimeZoneInfo.ConvertTime(DateTimeOffset.FromUnixTimeMilliseconds(first), zone).DateTime;
        var all = new List<long>();
        for (var i = 1; all.Count < count - 1 && i < count * 3; i++)
        {
            var next = every == "week" ? at.AddDays(7 * i) : at.AddMonths(i);
            if (every != "week" && next.Day != at.Day) continue;
            if (zone.IsInvalidTime(next)) next = next.AddHours(1);
            all.Add(new DateTimeOffset(next, zone.GetUtcOffset(next)).ToUnixTimeMilliseconds());
        }
        return all;
    }

    /// <summary>What to add to a new event, or null for one date only.</summary>
    public static JsonObject? Repeat(long first, string every, string typed, TimeZoneInfo zone)
    {
        if (every.Length == 0) return null;
        if (Staff.Whole(typed, "How many dates") is not (>= 2 and <= MostRepeats) || !int.TryParse(typed.Trim(), out var count)) throw Bad($"How many dates: from 2 to {MostRepeats}.");
        return new JsonObject { ["every"] = every, ["count"] = count, ["starts_ms"] = new JsonArray(Repeats(first, every, count, zone).Select(t => (JsonNode?)JsonValue.Create(t)).ToArray()) };
    }

    // ---- learning steps and courses ---------------------------------------------------------

    public static JsonObject Step(int number, string kind, string title, string url, string course, string note)
    {
        var words = $"Step {number}";
        if (title.Trim().Length is 0 or > 120) throw Bad($"{words}: a title of up to 120 letters.");
        if (url.Trim().Length > 0 && !Https(url.Trim())) throw Bad($"{words}: the link must start https://.");
        if (kind == "link" && url.Trim().Length == 0) throw Bad($"{words}: a link needs its address.");
        if (!Regex.IsMatch(course.Trim(), "^[A-Za-z0-9_-]{0,64}$")) throw Bad($"{words}: a course ID is letters, numbers, - and _ only.");
        if (note.Length > 1000) throw Bad($"{words}: keep the note under 1,000 letters.");
        return new JsonObject { ["kind"] = kind, ["title"] = title.Trim(), ["url"] = url.Trim(), ["course_id"] = course.Trim(), ["note"] = note };
    }

    private static bool Https(string s) => Uri.TryCreate(s, UriKind.Absolute, out var u) && u.Scheme == Uri.UriSchemeHttps && u.UserInfo.Length == 0;

    /// <summary>A course's own ID from what was typed.</summary>
    public static string CourseId(string typed)
    {
        var id = Regex.Replace(typed.Trim().ToLowerInvariant(), "[^a-z0-9_-]+", "-").Trim('-');
        return id.Length is > 0 and <= 70 ? id : throw Bad("Course ID: letters, numbers and - only.");
    }

    /// <summary>One lesson. What the old one had and this form does not show is kept.</summary>
    public static JsonObject Lesson(string course, int number, string title, string minutes, string summary, string body, string video, JsonObject? was)
    {
        var words = $"Lesson {number}";
        if (title.Trim().Length == 0) throw Bad($"{words} needs a title.");
        if (body.Trim().Length == 0 && video.Trim().Length == 0) throw Bad($"{words} needs words or a video.");
        if (video.Trim().Length > 0 && !Https(video.Trim())) throw Bad($"{words}: the video link must start https://.");
        var long_ = Staff.Whole(minutes, $"{words}, minutes");
        if (long_ is > 600) throw Bad($"{words}: minutes, up to 600.");
        var o = was?.DeepClone() as JsonObject ?? new JsonObject { ["id"] = $"custom:{course}:{Guid.NewGuid():N}" };
        o["title"] = title.Trim();
        o["minutes"] = long_ ?? 5;
        o["summary"] = summary.Trim();
        o["body_md"] = body;
        if (video.Trim().Length > 0) o["video_url"] = video.Trim(); else o.Remove("video_url");
        // A drill or a script lesson stays one; the others follow whether there is a video.
        if (J.S(o, "format") is "" or "read" or "video") o["format"] = video.Trim().Length > 0 ? "video" : "read";
        return o;
    }

    public static JsonObject Course(string id, string title, string summary, bool published, long? order, IReadOnlyList<JsonObject> lessons)
    {
        if (title.Trim().Length == 0 || Encoding.UTF8.GetByteCount(title.Trim()) > 140) throw Bad("Course title: up to 140 letters.");
        if (lessons.Count == 0) throw Bad("Add a lesson first.");
        var o = new JsonObject { ["id"] = id, ["title"] = title.Trim(), ["summary"] = summary.Trim(), ["published"] = published, ["lessons"] = new JsonArray(lessons.Select(l => (JsonNode?)l).ToArray()) };
        if (order is { } n) o["sort_order"] = n;
        return o;
    }

    // ---- the Telegram bot --------------------------------------------------------------------

    public static JsonObject Group(int number, string chat, string title, string invite)
    {
        var words = $"Group {number}";
        if (!Regex.IsMatch(chat.Trim(), "^-?[1-9][0-9]*$") || !long.TryParse(chat.Trim(), NumberStyles.AllowLeadingSign, CultureInfo.InvariantCulture, out _)) throw Bad($"{words}: the chat ID is a whole number, often starting with a minus.");
        if (title.Trim().EnumerateRunes().Count() > 200) throw Bad($"{words}: a title of up to 200 letters.");
        var link = invite.Trim();
        if (link.Length > 0 && (Encoding.UTF8.GetByteCount(link) > 2048 || !Https(link) || !Uri.TryCreate(link, UriKind.Absolute, out var u) || u.Host is not ("t.me" or "telegram.me") || u.Fragment.Length > 0))
            throw Bad($"{words}: an invite link starts https://t.me/.");
        return new JsonObject { ["chat_id"] = chat.Trim(), ["title"] = title.Trim(), ["invite_link"] = link };
    }

    /// <summary>The bot's settings as sent. <paramref name="token"/> is used only when it is replaced.</summary>
    public static JsonObject Bot(string action, string token, IReadOnlyList<JsonObject> groups)
    {
        if (action == "clear") return new JsonObject { ["groups"] = new JsonArray(), ["token_action"] = "clear" };
        if (groups.Count > MostGroups) throw Bad($"Up to {MostGroups} groups.");
        if (groups.Select(g => J.S(g, "chat_id")).Distinct().Count() != groups.Count) throw Bad("Two groups have the same chat ID.");
        var o = new JsonObject { ["groups"] = new JsonArray(groups.Select(g => (JsonNode?)g).ToArray()), ["token_action"] = action };
        if (action == "change")
        {
            var t = token.Trim();
            if (t.Length == 0 || Encoding.UTF8.GetByteCount(t) > 512 || t.Any(c => char.IsWhiteSpace(c) || char.IsControl(c))) throw Bad("Enter the bot’s token, without spaces.");
            o["bot_token"] = t;
        }
        return o;
    }

    /// <summary>Whether the answer shows a newer version of the settings, which is how a save is known to have happened.</summary>
    public static bool Newer(string was, string now) => BigInteger.TryParse(was, NumberStyles.None, CultureInfo.InvariantCulture, out var a) && BigInteger.TryParse(now, NumberStyles.None, CultureInfo.InvariantCulture, out var b) && b > a;

    // ---- partners ----------------------------------------------------------------------------

    /// <summary>Pounds from pence: no pence when there are none.</summary>
    public static string Pounds(double pence)
    {
        var p = (long)Math.Round(pence);
        return (p < 0 ? "−£" : "£") + (Math.Abs(p) / 100m).ToString(p % 100 == 0 ? "#,0" : "#,0.00", CultureInfo.InvariantCulture);
    }

    public static long Pence(string typed) => Regex.IsMatch(typed.Trim(), @"^[0-9]{1,9}(\.[0-9]{1,2})?$") && (long)(decimal.Parse(typed.Trim(), CultureInfo.InvariantCulture) * 100) is > 0 and var p ? p : throw Bad("Amount: pounds above 0, as 250 or 250.50.");

    /// <summary>What was agreed, in one line.</summary>
    public static string Terms(JsonNode? terms, string billing)
    {
        var plan = J.O(terms, "plan");
        var price = billing == "annual" ? $"{Pounds(J.D(plan, "monthly") * J.D(terms, "annual_months"))} a year" : $"{Pounds(J.D(plan, "monthly"))} a month";
        return $"{J.S(plan, "name")}: {price}{(J.D(plan, "setup") > 0 ? $" and {Pounds(J.D(plan, "setup"))} to set up" : "")}. {J.D(plan, "members").ToString("#,0", CultureInfo.InvariantCulture)} members, then {Pounds(J.D(plan, "extra_member"))} each a month.";
    }

    /// <summary>A brand ID made from its name.</summary>
    public static string BrandId(string name) => string.Concat(Regex.Replace(name.ToLowerInvariant(), "[^a-z0-9]", "").Take(40));

    public static string Standing(string status) => status switch { "waiting" => "▲ Waiting for you", "approved" => "✓ Approved", "rejected" => "✕ Turned down", "closed" => "Closed", _ => status };

    /// <summary>The day a payment was made, as the start of that day.</summary>
    public static long Day(string typed) => DateTime.TryParseExact(typed.Trim(), "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal | DateTimeStyles.AdjustToUniversal, out var d)
        ? new DateTimeOffset(d).ToUnixTimeMilliseconds() : throw Bad("Date paid: write it as 2027-03-31.");

    // ---- brands and channels --------------------------------------------------------------------

    /// <summary>A web address without https:// or a path.</summary>
    public static string Host(string typed)
    {
        var h = typed.Trim().ToLowerInvariant();
        return Regex.IsMatch(h, @"^(?=.{4,253}$)([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z][a-z0-9-]{0,61}[a-z0-9]$") ? h : throw Bad("Web address: only the name, as app.brand.com.");
    }

    /// <summary>The settings the desk exported, as read from its file.</summary>
    public static JsonNode Settings(string text)
    {
        try { return JsonNode.Parse(text) ?? throw Bad("That file has no settings in it."); }
        catch (JsonException) { throw Bad("That file is not the desk’s settings."); }
    }

    private static string GroupName(JsonObject c) => J.S(c, "name") is var n && n.StartsWith("General — ", StringComparison.Ordinal) ? n["General — ".Length..] : n;

    /// <summary>The topics of a group come straight after the group itself.</summary>
    public static List<JsonObject> Channels(IReadOnlyList<JsonObject> rows)
    {
        var known = rows.ToDictionary(r => J.L(r, "id"));
        long Home(JsonObject c) => J.N(c, "topic_id") is not null && J.L(c, "parent_id") is var p && known.ContainsKey(p) ? p : J.L(c, "id");
        return rows.OrderBy(c => GroupName(known[Home(c)]), StringComparer.OrdinalIgnoreCase).ThenBy(Home).ThenBy(c => Home(c) == J.L(c, "id") ? 0 : 1).ThenBy(c => J.S(c, "name"), StringComparer.OrdinalIgnoreCase).ToList();
    }

    public static string Topic(JsonObject c, IReadOnlyList<JsonObject> rows) => J.N(c, "topic_id") is null || J.N(c, "parent_id") is null ? ""
        : rows.FirstOrDefault(r => J.L(r, "id") == J.L(c, "parent_id")) is { } parent ? $"Topic in {GroupName(parent)}" : "Forum topic";

    private static readonly string[] Own = { "brands", "partners", "platform-channels", "platform-audit" };

    /// <summary>The parts open while acting for another brand: the platform’s own are left out.</summary>
    public static List<StaffSection> While(IEnumerable<StaffSection> open, bool acting) => open.Where(s => !acting || !Own.Contains(s.Key)).ToList();
}
