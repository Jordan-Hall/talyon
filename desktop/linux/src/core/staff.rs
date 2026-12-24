//! The brand's own admin: its parts, and what is checked and made ready before
//! staff change anything.

use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

use super::clock;
use super::json::{flag, int, list, num, num_opt, text};
use super::money::{grouped, typed as number};
use super::orders::uuid;

pub struct Section {
    pub key: &'static str,
    pub title: &'static str,
    needs: &'static str,
    pub group: &'static str,
    pub about: &'static str,
}

const fn section(
    key: &'static str,
    title: &'static str,
    needs: &'static str,
    group: &'static str,
    about: &'static str,
) -> Section {
    Section {
        key,
        title,
        needs,
        group,
        about,
    }
}

pub const SECTIONS: [Section; 16] = [
    section(
        "members",
        "Members",
        "users.view",
        "People",
        "Member contacts, account links and signal access.",
    ),
    section(
        "users",
        "Users",
        "users.view",
        "People",
        "Sign-in access, roles, channel grants and registered devices.",
    ),
    section(
        "roles",
        "Roles",
        "roles.manage",
        "People",
        "What each member of the team may do.",
    ),
    section(
        "accounts",
        "MT5 accounts",
        "accounts.view",
        "Broker",
        "The MT5 accounts members have added.",
    ),
    section(
        "channels",
        "Channel access",
        "channels.grant",
        "Broker",
        "The brand’s names for its channels. Members granted a channel receive its signals.",
    ),
    section(
        "profiles",
        "Broker profiles",
        "profiles.manage",
        "Broker",
        "Encrypted broker connection profiles supplied by the desk.",
    ),
    section(
        "live",
        "Live calls",
        "live.manage",
        "Community",
        "Schedule calls, their join links and recordings.",
    ),
    section(
        "events",
        "Hubs and events",
        "events.manage",
        "Community",
        "Hubs, events and who has a place.",
    ),
    section(
        "traders",
        "Trader profiles",
        "traders.manage",
        "Community",
        "Trader biographies and learning notes.",
    ),
    section(
        "training",
        "Training and safeguarding",
        "channels.manage",
        "Community",
        "The brand’s own courses, and members held at the first training step.",
    ),
    section(
        "branding",
        "Branding",
        "branding.manage",
        "Brand",
        "The brand’s name, logo, colour, registration and features.",
    ),
    section(
        "telegram",
        "Telegram bot",
        "branding.manage",
        "Brand",
        "The brand’s bot and its groups.",
    ),
    section(
        "audit",
        "Audit log",
        "audit.view",
        "Brand",
        "Who changed the brand, and when.",
    ),
    section(
        "brands",
        "Platform brands",
        "tenants.manage",
        "Platform",
        "Create brands, their web addresses and their availability.",
    ),
    section(
        "partners",
        "White label and partners",
        "tenants.manage",
        "Platform",
        "Applications, and what brands pay and partners are owed.",
    ),
    section(
        "platform-channels",
        "Platform channels",
        "channels.manage",
        "Platform",
        "Shared signal channels, and which brands get them.",
    ),
];
/// The last one, kept apart only because it shares its page with the brand's log.
pub const PLATFORM_AUDIT: Section = section(
    "platform-audit",
    "Platform audit",
    "audit.view_all",
    "Platform",
    "Administration across every brand.",
);

pub const SWITCHES: [&str; 11] = [
    "providers_can_share",
    "members_can_share",
    "live_streaming",
    "copy_markup",
    "public_scripts",
    "journal",
    "live_calls",
    "hubs_and_events",
    "trader_profiles",
    "orderflow",
    "orderflow_gold_hub",
];
const PLATFORM_ONLY: [&str; 4] = [
    "tenants.manage",
    "channels.offer",
    "channels.manage",
    "audit.view_all",
];

/// The parts this member may open. While acting for another brand the
/// platform's own are left out.
pub fn open(may: &BTreeSet<String>, acting: bool) -> Vec<&'static Section> {
    SECTIONS
        .iter()
        .chain([&PLATFORM_AUDIT])
        .filter(|s| may.contains(s.needs) && !(acting && s.group == "Platform"))
        .collect()
}

/// What this member may give a role: only what they have, and platform powers
/// only from the platform's own brand.
pub fn grantable(may: Vec<String>, platform: bool) -> Vec<String> {
    may.into_iter()
        .filter(|c| platform || !PLATFORM_ONLY.contains(&c.as_str()))
        .collect()
}

/// What a power lets someone do, in plain words. The key is only for the hub.
pub fn power(key: &str) -> String {
    match key {
        "users.view" => "See members and users",
        "users.manage" => "Add and change members and users",
        "users.promote" => "Change people’s roles",
        "roles.manage" => "Make and change roles",
        "accounts.view" => "See MT5 accounts",
        "channels.grant" => "Give people channels",
        "channels.label" => "Rename channels",
        "channels.trailing" => "Allow trailing stops by channel",
        "channels.manage" => "Run every signal channel",
        "channels.offer" => "Offer channels to brands",
        "profiles.manage" => "Manage broker profiles",
        "live.manage" => "Schedule live calls",
        "events.manage" => "Run hubs and events",
        "traders.manage" => "Edit trader profiles",
        "branding.manage" => "Change branding and the bot",
        "audit.view" => "Read the audit log",
        "audit.view_all" => "Read every brand’s log",
        "tenants.manage" => "Manage every brand",
        "sessions.revoke" => "Sign people out",
        "push.manage" => "Manage devices for messages",
        "signals.view_all" => "See every signal",
        "app.test_builds" => "Get test versions of the app",
        // One from a newer hub.
        _ => return super::json::capital(&key.replace(['.', '_'], " ")),
    }
    .into()
}

/// A role's name; without one, its key as words.
pub fn role_name(name: &str, key: &str) -> String {
    if name.trim().is_empty() {
        super::json::capital(&key.replace(['_', '-'], " "))
    } else {
        name.trim().into()
    }
}

/// Powers in one line: "See MT5 accounts, sign people out".
pub fn powers(keys: &[String]) -> String {
    let small = |w: String| {
        w.chars()
            .enumerate()
            .map(|(i, c)| if i == 0 { c.to_ascii_lowercase() } else { c })
            .collect::<String>()
    };
    keys.iter()
        .enumerate()
        .map(|(i, k)| if i == 0 { power(k) } else { small(power(k)) })
        .collect::<Vec<_>>()
        .join(", ")
}

// ---- what staff type --------------------------------------------------------------

/// This computer's clock: local date and time to unix seconds, or none for a
/// time the clocks skip.
pub type Zone<'a> = &'a dyn Fn(i64, i64, i64, i64, i64) -> Option<i64>;

/// Local seconds as staff type them.
pub fn time(local: i64) -> String {
    let (y, m, d) = clock::date(local);
    format!("{y:04}-{m:02}-{d:02} {}", clock::hm(local))
}

pub fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// "2027-03-31" and its like: digits exactly where they should be.
fn digits(typed: &str, shape: &str) -> Option<Vec<i64>> {
    let t = typed.trim();
    (t.len() == shape.len()
        && t.bytes().zip(shape.bytes()).all(|(a, b)| {
            if b == b'0' {
                a.is_ascii_digit()
            } else {
                a == b
            }
        }))
    .then(|| {
        t.split(|c: char| !c.is_ascii_digit())
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    })
}

fn a_day(v: &[i64]) -> bool {
    v[0] > 1970 && (1..=12).contains(&v[1]) && (1..=month_days(v[0], v[1])).contains(&v[2])
}

pub fn time_ms(typed: &str, what: &str, zone: Zone) -> Result<i64, String> {
    let v = digits(typed, "0000-00-00 00:00")
        .filter(|v| a_day(v) && v[3] < 24 && v[4] < 60)
        .ok_or(format!(
            "{what}: write the date and time as 2027-03-31 18:30."
        ))?;
    zone(v[0], v[1], v[2], v[3], v[4])
        .map(|s| s * 1000)
        .ok_or(format!(
            "{what}: the clocks skip that time. Choose another."
        ))
}

/// The day a payment was made, as the start of that day.
pub fn day_ms(typed: &str) -> Result<i64, String> {
    let v = digits(typed, "0000-00-00")
        .filter(|v| a_day(v))
        .ok_or("Date paid: write it as 2027-03-31.")?;
    Ok(days(v[0], v[1], v[2]) * 86_400_000)
}

fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, mp) = (y.div_euclid(400), (m + 9) % 12);
    let yoe = y.rem_euclid(400);
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + d - 1 - 719_468
}

/// A whole number above 0, or none for an empty box.
pub fn whole(typed: &str, what: &str) -> Result<Option<i64>, String> {
    let t = typed.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse()
        .ok()
        .filter(|n| *n > 0 && *n < 9_007_199_254_740_991 && t.bytes().all(|b| b.is_ascii_digit()))
        .map(Some)
        .ok_or(format!("{what}: a whole number above 0."))
}

pub fn logins(typed: &str) -> Result<Vec<i64>, String> {
    typed
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .filter_map(|t| whole(t, "MT5 account numbers").transpose())
        .collect()
}

pub fn need(typed: &str, what: &str) -> Result<String, String> {
    Some(typed.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or(format!("{what} is missing."))
}

fn https(s: &str) -> bool {
    s.strip_prefix("https://").is_some_and(|r| {
        let host = r.split(['/', '?', '#']).next().unwrap_or("");
        !host.is_empty() && !host.contains('@') && !s.contains(char::is_whitespace)
    })
}

fn colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// `f` gives what is typed in a box by its name.
pub fn live_call(
    f: &dyn Fn(&str) -> String,
    members: bool,
    edit: bool,
    zone: Zone,
) -> Result<Value, String> {
    let mut o = json!({
        "title": need(&f("title"), "Call title")?, "description": f("description"), "starts_ms": time_ms(&f("starts"), "Starts", zone)?,
        "duration_min": whole(&f("minutes"), "Minutes")?.ok_or("Minutes is missing.")?, "educator_id": whole(&f("trader"), "Trader’s user number")?,
        "join_url": f("join").trim(), "recording_url": f("recording").trim(), "members_only": members,
    });
    if edit {
        o["status"] = json!(f("status"));
    }
    Ok(o)
}

pub fn event(
    f: &dyn Fn(&str) -> String,
    members: bool,
    edit: bool,
    series: bool,
    zone: Zone,
) -> Result<Value, String> {
    let online = f("kind") == "online";
    let (starts, ends) = (
        time_ms(&f("starts"), "Starts", zone)?,
        time_ms(&f("ends"), "Ends", zone)?,
    );
    if ends <= starts {
        return Err("The event must end after it starts.".into());
    }
    if online && !https(f("join").trim()) {
        return Err("An online event needs a join link starting https://.".into());
    }
    let cut = f("cutoff");
    let cut = if cut.trim().is_empty() {
        None
    } else {
        Some(
            number(&cut)
                .filter(|h| (0.0..=720.0).contains(h))
                .ok_or("Bookings close: hours before the start, 0 to 720.")?,
        )
    };
    let mut o = json!({
        "title": need(&f("title"), "Event title")?, "description": f("description"), "kind": if online { "online" } else { "in_person" },
        "location": if online { String::new() } else { f("room").trim().into() }, "hub_id": if online { None } else { whole(&f("hub"), "Hub")? },
        "join_url": if online { f("join").trim().to_string() } else { String::new() }, "starts_ms": starts, "ends_ms": ends,
        "capacity": whole(&f("places"), "Places")?, "cutoff_min": cut.map(|h| (h * 60.0).round() as i64), "members_only": members,
    });
    if edit {
        o["status"] = json!(f("status"));
        if series {
            o["series"] = json!(true);
        }
    }
    Ok(o)
}

pub const MOST_REPEATS: i64 = 52;

/// The later starts of a series, by the clock here: the same hour each time,
/// and months without that date are left out. `local` is the first start on
/// this computer's clock, in seconds.
pub fn repeats(local: i64, every: &str, count: i64, zone: Zone) -> Vec<i64> {
    let ((y, m, d), at) = (clock::date(local), local.rem_euclid(86_400));
    let m = m as i64;
    (1..count * 3)
        .filter_map(|i| {
            let (y, m, d) = if every == "week" {
                let (y, m, d) = clock::date((days(y, m, d) + 7 * i) * 86_400);
                (y, m as i64, d)
            } else {
                let to = y * 12 + m - 1 + i;
                (to.div_euclid(12), to.rem_euclid(12) + 1, d)
            };
            let (h, min) = (at / 3600, at % 3600 / 60);
            (d <= month_days(y, m))
                .then(|| zone(y, m, d, h, min).or_else(|| zone(y, m, d, h + 1, min)))
                .flatten()
                .map(|s| s * 1000)
        })
        .take((count - 1).max(0) as usize)
        .collect()
}

/// What to add to a new event, or none for one date only.
pub fn repeat(local: i64, every: &str, typed: &str, zone: Zone) -> Result<Option<Value>, String> {
    if every.is_empty() {
        return Ok(None);
    }
    let count = whole(typed, "How many dates")?
        .filter(|n| (2..=MOST_REPEATS).contains(n))
        .ok_or(format!("How many dates: from 2 to {MOST_REPEATS}."))?;
    Ok(Some(
        json!({ "every": every, "count": count, "starts_ms": repeats(local, every, count, zone) }),
    ))
}

// ---- pictures and reports --------------------------------------------------------

pub fn picture_type(name: &str) -> Option<&'static str> {
    match name.rsplit('.').next()?.to_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub fn picture_fits(bytes: usize, most: usize) -> Result<(), String> {
    match bytes {
        0 => Err("That file is empty.".into()),
        n if n > most => Err(format!("Choose a picture under {} KB.", most / 1024)),
        _ => Ok(()),
    }
}

/// The month before this one: the usual one to report.
pub fn last_month(now: i64) -> String {
    let (y, m, _) = clock::date(now);
    if m == 1 {
        format!("{:04}-12", y - 1)
    } else {
        format!("{y:04}-{:02}", m - 1)
    }
}

pub fn month(typed: &str) -> Result<String, String> {
    digits(typed, "0000-00")
        .filter(|v| (1..=12).contains(&v[1]))
        .map(|_| typed.trim().to_string())
        .ok_or("Month: write it as 2027-03.".into())
}

// ---- learning steps and courses --------------------------------------------------

fn slug(s: &str, upper: bool) -> bool {
    s.bytes().all(|b| {
        b.is_ascii_digit()
            || b.is_ascii_lowercase()
            || (upper && b.is_ascii_uppercase())
            || b == b'-'
            || b == b'_'
    })
}

/// kind, title, link, course ID, note
pub fn step(n: usize, v: &[String], _: Option<&Value>) -> Result<Value, String> {
    let (kind, title, url, course, note) = (&v[0], v[1].trim(), v[2].trim(), v[3].trim(), &v[4]);
    let bad = |s: &str| Err(format!("Step {n}: {s}"));
    if title.is_empty() || title.chars().count() > 120 {
        return bad("a title of up to 120 letters.");
    }
    if !url.is_empty() && !https(url) {
        return bad("the link must start https://.");
    }
    if kind == "link" && url.is_empty() {
        return bad("a link needs its address.");
    }
    if course.len() > 64 || !slug(course, true) {
        return bad("a course ID is letters, numbers, - and _ only.");
    }
    if note.chars().count() > 1000 {
        return bad("keep the note under 1,000 letters.");
    }
    Ok(json!({ "kind": kind, "title": title, "url": url, "course_id": course, "note": note }))
}

/// A course's own ID from what was typed.
pub fn course_id(typed: &str) -> Result<String, String> {
    let mut id = String::new();
    for c in typed.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            id.push(c);
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_matches('-');
    if (1..=70).contains(&id.len()) {
        Ok(id.into())
    } else {
        Err("Course ID: letters, numbers and - only.".into())
    }
}

/// title, minutes, summary, video link, words. What the old lesson had and the
/// form does not show is kept.
pub fn lesson(course: &str, n: usize, v: &[String], was: Option<&Value>) -> Result<Value, String> {
    let (title, video) = (v[0].trim(), v[3].trim());
    if title.is_empty() {
        return Err(format!("Lesson {n} needs a title."));
    }
    if v[4].trim().is_empty() && video.is_empty() {
        return Err(format!("Lesson {n} needs words or a video."));
    }
    if !video.is_empty() && !https(video) {
        return Err(format!("Lesson {n}: the video link must start https://."));
    }
    let minutes = whole(&v[1], &format!("Lesson {n}, minutes"))?;
    if minutes.is_some_and(|m| m > 600) {
        return Err(format!("Lesson {n}: minutes, up to 600."));
    }
    let mut o = was
        .cloned()
        .unwrap_or_else(|| json!({ "id": format!("custom:{course}:{}", uuid().replace('-', "")) }));
    o["title"] = json!(title);
    o["minutes"] = json!(minutes.unwrap_or(5));
    o["summary"] = json!(v[2].trim());
    o["body_md"] = json!(v[4]);
    if video.is_empty() {
        o.as_object_mut().map(|o| o.remove("video_url"));
    } else {
        o["video_url"] = json!(video);
    }
    // A drill or a script lesson stays one; the others follow whether there is a video.
    if matches!(text(&o, "format").as_str(), "" | "read" | "video") {
        o["format"] = json!(if video.is_empty() { "read" } else { "video" });
    }
    Ok(o)
}

pub fn course(
    id: &str,
    title: &str,
    summary: &str,
    shown: bool,
    order: Option<i64>,
    lessons: Vec<Value>,
) -> Result<Value, String> {
    let title = title.trim();
    if title.is_empty() || title.len() > 140 {
        return Err("Course title: up to 140 letters.".into());
    }
    if lessons.is_empty() {
        return Err("Add a lesson first.".into());
    }
    let mut o = json!({ "id": id, "title": title, "summary": summary.trim(), "published": shown, "lessons": lessons });
    if let Some(n) = order {
        o["sort_order"] = json!(n);
    }
    Ok(o)
}

// ---- the brand and its bot -------------------------------------------------------

pub fn branding(
    name: &str,
    accent: &str,
    open: &str,
    switches: Option<&[String]>,
) -> Result<Value, String> {
    let accent = accent.trim();
    if !colour(accent) {
        return Err("Accent colour: # and six letters or numbers, as #d9a441.".into());
    }
    let mut o =
        json!({ "name": need(name, "Brand name")?, "accent": accent, "registration": open });
    if let Some(on) = switches {
        o["switches"] = SWITCHES
            .iter()
            .map(|k| (k.to_string(), json!(on.iter().any(|s| s == k))))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    Ok(o)
}

/// chat ID, title, invite link
pub fn group(n: usize, v: &[String], _: Option<&Value>) -> Result<Value, String> {
    let (chat, title, link) = (v[0].trim(), v[1].trim(), v[2].trim());
    let plain = chat.strip_prefix('-').unwrap_or(chat);
    if plain.is_empty()
        || plain.starts_with('0')
        || !plain.bytes().all(|b| b.is_ascii_digit())
        || chat.parse::<i64>().is_err()
    {
        return Err(format!(
            "Group {n}: the chat ID is a whole number, often starting with a minus."
        ));
    }
    if title.chars().count() > 200 {
        return Err(format!("Group {n}: a title of up to 200 letters."));
    }
    let host = link
        .strip_prefix("https://")
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or("");
    if !link.is_empty()
        && (link.len() > 2048
            || !https(link)
            || !["t.me", "telegram.me"].contains(&host)
            || link.contains('#'))
    {
        return Err(format!("Group {n}: an invite link starts https://t.me/."));
    }
    Ok(json!({ "chat_id": chat, "title": title, "invite_link": link }))
}

/// The bot's settings as sent. The token goes only when it is replaced.
pub fn bot(action: &str, token: &str, groups: Vec<Value>) -> Result<Value, String> {
    if action == "clear" {
        return Ok(json!({ "groups": [], "token_action": "clear" }));
    }
    if groups.len() > 100 {
        return Err("Up to 100 groups.".into());
    }
    if groups
        .iter()
        .map(|g| text(g, "chat_id"))
        .collect::<BTreeSet<_>>()
        .len()
        != groups.len()
    {
        return Err("Two groups have the same chat ID.".into());
    }
    let mut o = json!({ "groups": groups, "token_action": action });
    if action == "change" {
        let t = token.trim();
        if t.is_empty() || t.len() > 512 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("Enter the bot’s token, without spaces.".into());
        }
        o["bot_token"] = json!(t);
    }
    Ok(o)
}

/// Whether the answer shows a newer version, which is how a save is known to
/// have happened.
pub fn newer(was: &str, now: &str) -> bool {
    matches!((was.parse::<u128>(), now.parse::<u128>()), (Ok(a), Ok(b)) if b > a)
}

// ---- partners --------------------------------------------------------------------

/// Pounds from pence: no pence when there are none.
pub fn pounds(pence: f64) -> String {
    let p = pence.round() as i64;
    format!(
        "{}£{}",
        if p < 0 { "−" } else { "" },
        grouped(p.abs() as f64 / 100.0, if p % 100 == 0 { 0 } else { 2 })
    )
}

pub fn pence(typed: &str) -> Result<i64, String> {
    let bad = || "Amount: pounds above 0, as 250 or 250.50.".to_string();
    let (whole, part) = typed
        .trim()
        .split_once('.')
        .map_or((typed.trim(), "0"), |(a, b)| (a, b));
    let ok = |s: &str, most: usize| {
        (1..=most).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
    };
    if !ok(whole, 9) || !ok(part, 2) {
        return Err(bad());
    }
    let p: i64 = format!("{whole}{part:0<2}").parse().map_err(|_| bad())?;
    if p > 0 {
        Ok(p)
    } else {
        Err(bad())
    }
}

/// What was agreed, in one line.
pub fn terms(a: &Value) -> String {
    let (t, plan) = (&a["terms"], &a["terms"]["plan"]);
    let price = if text(a, "billing") == "annual" {
        format!(
            "{} a year",
            pounds(num(plan, "monthly") * num(t, "annual_months"))
        )
    } else {
        format!("{} a month", pounds(num(plan, "monthly")))
    };
    let setup = if num(plan, "setup") > 0.0 {
        format!(" and {} to set up", pounds(num(plan, "setup")))
    } else {
        String::new()
    };
    format!(
        "{}: {price}{setup}. {} members, then {} each a month.",
        text(plan, "name"),
        grouped(num(plan, "members"), 0),
        pounds(num(plan, "extra_member"))
    )
}

pub fn brand_id(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(40)
        .collect()
}

pub fn standing(status: &str) -> &str {
    match status {
        "waiting" => "▲ Waiting for you",
        "approved" => "✓ Approved",
        "rejected" => "✕ Turned down",
        "closed" => "Closed",
        s => s,
    }
}

// ---- brands and channels ---------------------------------------------------------

/// A web address without https:// or a path.
pub fn host(typed: &str) -> Result<String, String> {
    let h = typed.trim().to_lowercase();
    let label = |s: &str| {
        (1..=63).contains(&s.len())
            && !s.starts_with('-')
            && !s.ends_with('-')
            && !s.contains('_')
            && slug(s, false)
    };
    let last = h.rsplit('.').next().unwrap_or("");
    if (4..=253).contains(&h.len())
        && h.contains('.')
        && h.split('.').all(label)
        && last.len() > 1
        && last.starts_with(|c: char| c.is_ascii_lowercase())
    {
        Ok(h)
    } else {
        Err("Web address: only the name, as app.brand.com.".into())
    }
}

fn group_name(c: &Value) -> String {
    let n = text(c, "name");
    n.strip_prefix("General — ").map(String::from).unwrap_or(n)
}

/// The topics of a group come straight after the group itself, each with what
/// group it is a topic of.
pub fn channels(rows: Vec<&Value>) -> Vec<(&Value, String)> {
    let known: HashMap<i64, &Value> = rows.iter().map(|r| (int(r, "id"), *r)).collect();
    let home = |c: &Value| {
        if num_opt(c, "topic_id").is_some() && known.contains_key(&int(c, "parent_id")) {
            int(c, "parent_id")
        } else {
            int(c, "id")
        }
    };
    let mut all = rows;
    all.sort_by_key(|c| {
        let h = home(c);
        (
            group_name(known[&h]).to_lowercase(),
            h,
            h != int(c, "id"),
            text(c, "name").to_lowercase(),
        )
    });
    all.into_iter()
        .map(|c| {
            let topic = match (num_opt(c, "topic_id"), num_opt(c, "parent_id")) {
                (Some(_), Some(_)) => known
                    .get(&int(c, "parent_id"))
                    .map_or("Forum topic".into(), |p| {
                        format!("Topic in {}", group_name(p))
                    }),
                _ => String::new(),
            };
            (c, topic)
        })
        .collect()
}

// ---- monitoring ------------------------------------------------------------------

pub fn service(key: &str) -> &str {
    match key {
        "desk" => "Desk engine",
        "watcher" => "Telegram watcher",
        "strategies" => "Strategy runner",
        k => k,
    }
}

pub fn cause(category: &str) -> String {
    match category {
        "mt5_login_error" => "✕ MT5 login failed".into(),
        "network_lost" => "✕ Network lost".into(),
        "mobile_handoff" => "▲ Changed network".into(),
        "broker_closed" => "▲ Broker closed the line".into(),
        "timeout" => "▲ Timed out".into(),
        "order_refused" => "▲ Order refused".into(),
        "reconnected" => "✓ Reconnected".into(),
        "engine_warning" => "▲ Engine warning".into(),
        "error" => "✕ Error".into(),
        c => c.replace('_', " "),
    }
}

pub fn ago(ms: i64, now: i64) -> String {
    if ms <= 0 {
        return "never".into();
    }
    match (now - ms).max(0) / 1000 {
        s if s < 60 => format!("{} s ago", s.max(1)),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

/// The one line at the top: nothing is called working that was not seen working.
pub fn health(answer: &Value, reports: Option<&Value>) -> String {
    let services = list(answer, "services");
    if services.is_empty() {
        return "No services are being watched.".into();
    }
    let down = services.iter().filter(|s| !flag(s, "up")).count();
    match reports {
        _ if down > 0 => format!(
            "✕ {down} {} not working.",
            if down == 1 {
                "service is"
            } else {
                "services are"
            }
        ),
        Some(r) if !flag(r, "enabled") => {
            "✓ Services are working. Their reporting is turned off.".into()
        }
        Some(r) if num(r, "failed_batches") > 0.0 => {
            "▲ Services are working, but some of their reports failed to send.".into()
        }
        _ => "✓ All watched services are working.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> Option<i64> {
        Some(days(y, m, d) * 86_400 + h * 3600 + min * 60)
    }

    /// The clocks skip 01:00 to 02:00 on 28 March 2027.
    fn spring(y: i64, m: i64, d: i64, h: i64, min: i64) -> Option<i64> {
        if (y, m, d, h) == (2027, 3, 28, 1) {
            None
        } else {
            utc(y, m, d, h, min)
        }
    }

    fn v(all: &[&str]) -> Vec<String> {
        all.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_power_of_the_hub_has_plain_words() {
        let hub = include_str!("../../../../crates/talyon-hub/src/caps.rs");
        let keys: Vec<&str> = hub
            .lines()
            .filter(|l| l.contains(", Tenant, \"") || l.contains(", Platform, \""))
            .filter_map(|l| l.split('"').nth(1))
            .collect();
        assert!(keys.len() > 20);
        for k in keys {
            assert_ne!(
                power(k),
                crate::core::json::capital(&k.replace(['.', '_'], " ")),
                "{k}"
            );
        }
        assert_eq!(power("new.thing_here"), "New thing here");
        assert_eq!(
            powers(&["accounts.view".into(), "sessions.revoke".into()]),
            "See MT5 accounts, sign people out"
        );
        assert_eq!(
            (role_name("", "help_desk"), role_name("Support", "x")),
            ("Help desk".into(), "Support".into())
        );
    }

    #[test]
    fn only_what_a_role_allows_is_open() {
        let may: BTreeSet<String> = ["users.view", "tenants.manage", "audit.view_all"]
            .map(String::from)
            .into();
        let keys = |acting| open(&may, acting).iter().map(|s| s.key).collect::<Vec<_>>();
        assert_eq!(
            keys(false),
            ["members", "users", "brands", "partners", "platform-audit"]
        );
        assert_eq!(keys(true), ["members", "users"]);
        assert!(open(&BTreeSet::new(), false).is_empty());
        assert_eq!(
            grantable(v(&["users.view", "tenants.manage"]), false),
            ["users.view"]
        );
        assert_eq!(
            grantable(v(&["users.view", "tenants.manage"]), true).len(),
            2
        );
    }

    #[test]
    fn times_are_read_as_typed_and_a_skipped_hour_is_refused() {
        assert_eq!(
            time_ms(" 2027-03-31 18:30 ", "Starts", &utc),
            Ok(1_806_517_800_000)
        );
        assert_eq!(time(1_806_517_800), "2027-03-31 18:30");
        assert!(time_ms("2027-03-28 01:30", "Starts", &spring)
            .unwrap_err()
            .contains("skip"));
        for bad in [
            "",
            "31/03/2027 18:30",
            "2027-02-30 10:00",
            "2027-13-01 10:00",
            "2027-03-31 24:00",
            "2027-03-31T18:30",
        ] {
            assert!(time_ms(bad, "Starts", &utc).is_err(), "{bad}");
        }
        assert_eq!(day_ms("1970-01-02").is_err(), true);
        assert_eq!(day_ms("2000-02-29"), Ok(951_782_400_000));
        assert_eq!(
            (
                last_month(0).as_str(),
                month("2027-3").is_err(),
                month("2027-03").is_ok()
            ),
            ("1969-12", true, true)
        );
    }

    #[test]
    fn a_series_keeps_its_hour_and_leaves_out_missing_dates() {
        let first = utc(2027, 1, 31, 18, 0).unwrap();
        let said: Vec<_> = repeats(first, "month", 4, &utc)
            .iter()
            .map(|s| time(s / 1000))
            .collect();
        assert_eq!(
            said,
            ["2027-03-31 18:00", "2027-05-31 18:00", "2027-07-31 18:00"]
        );
        let week: Vec<_> = repeats(utc(2027, 3, 21, 1, 30).unwrap(), "week", 3, &spring)
            .iter()
            .map(|s| time(s / 1000))
            .collect();
        assert_eq!(week, ["2027-03-28 02:30", "2027-04-04 01:30"]);
        assert_eq!(repeat(first, "", "x", &utc), Ok(None));
        assert!(
            repeat(first, "week", "1", &utc).is_err() && repeat(first, "week", "53", &utc).is_err()
        );
    }

    #[test]
    fn numbers_and_contacts_are_checked() {
        assert_eq!(
            (whole("", "N"), whole(" 12 ", "N")),
            (Ok(None), Ok(Some(12)))
        );
        assert!(
            whole("0", "N").is_err() && whole("+3", "N").is_err() && whole("1.5", "N").is_err()
        );
        assert_eq!(logins("12, 34\n56"), Ok(vec![12, 34, 56]));
        assert!(logins("12 ab").is_err());
        assert_eq!(
            (pence("250"), pence("250.5"), pence("0.01")),
            (Ok(25_000), Ok(25_050), Ok(1))
        );
        assert!(
            pence("0").is_err()
                && pence("-3").is_err()
                && pence("1.234").is_err()
                && pence("1,000").is_err()
        );
        assert_eq!(
            (pounds(25_000.0).as_str(), pounds(-123_450.0).as_str()),
            ("£250", "−£1,234.50")
        );
        assert_eq!(host(" App.Brand.com "), Ok("app.brand.com".into()));
        assert!([
            "https://a.com",
            "brand",
            "a_b.com",
            "-a.com",
            "a.c",
            "a.com/x"
        ]
        .iter()
        .all(|h| host(h).is_err()));
        assert_eq!(brand_id("London Gold & Co"), "londongoldco");
    }

    #[test]
    fn an_event_says_what_is_wrong_before_it_is_sent() {
        let of = |kind: &'static str, join: &'static str, ends: &'static str, cut: &'static str| {
            event(
                &move |k| {
                    match k {
                        "title" => "Meet-up",
                        "kind" => kind,
                        "join" => join,
                        "starts" => "2027-03-31 18:30",
                        "ends" => ends,
                        "cutoff" => cut,
                        "hub" => "3",
                        _ => "",
                    }
                    .to_string()
                },
                true,
                false,
                false,
                &utc,
            )
        };
        let e = of("in_person", "", "2027-03-31 20:00", "1.5").unwrap();
        assert_eq!(
            (
                int(&e, "hub_id"),
                int(&e, "cutoff_min"),
                e["capacity"].is_null(),
                e.get("status")
            ),
            (3, 90, true, None)
        );
        assert!(of("online", "http://x", "2027-03-31 20:00", "")
            .unwrap_err()
            .contains("https"));
        assert!(
            of("online", "https://x.com/a", "2027-03-31 20:00", "").unwrap()["hub_id"].is_null()
        );
        assert!(of("in_person", "", "2027-03-31 18:30", "")
            .unwrap_err()
            .contains("after"));
        assert!(of("in_person", "", "2027-03-31 20:00", "721").is_err());
    }

    #[test]
    fn courses_and_steps_keep_what_the_form_does_not_show() {
        let was = json!({ "id": "custom:a:1", "format": "drill", "drill_id": "d", "video_url": "https://v" });
        let l = lesson("a", 1, &v(&["One", "", "", "", "Words"]), Some(&was)).unwrap();
        assert_eq!(
            (
                text(&l, "id"),
                text(&l, "format"),
                text(&l, "drill_id"),
                int(&l, "minutes")
            ),
            ("custom:a:1".into(), "drill".into(), "d".into(), 5)
        );
        assert!(l.get("video_url").is_none());
        assert!(text(
            &lesson("a", 1, &v(&["One", "9", "", "https://v.com", ""]), None).unwrap(),
            "id"
        )
        .starts_with("custom:a:"));
        assert!(
            lesson("a", 2, &v(&["One", "601", "", "", "x"]), None).is_err()
                && lesson("a", 2, &v(&["One", "", "", "", ""]), None).is_err()
        );
        assert_eq!(course_id("  London Gold! "), Ok("london-gold".into()));
        assert!(course_id("!!").is_err() && course("a", "T", "", true, None, vec![]).is_err());
        assert!(
            step(1, &v(&["link", "T", "", "", ""]), None).is_err()
                && step(1, &v(&["note", "T", "https://me@x.com", "", ""]), None).is_err()
        );
        assert!(step(1, &v(&["note", "T", "", "gold_1", "n"]), None).is_ok());
    }

    #[test]
    fn the_bot_is_sent_whole_and_its_token_only_when_replaced() {
        let g = |id: &str, link: &str| group(1, &v(&[id, "", link]), None);
        assert!(g("-1001", "https://t.me/+abc").is_ok() && g("-1001", "").is_ok());
        assert!(
            g("0", "").is_err()
                && g("-", "").is_err()
                && g("1", "https://t.me.evil.com/a").is_err()
                && g("1", "https://t.me/a#b").is_err()
        );
        let one = || g("5", "").unwrap();
        assert!(bot("preserve", "secret", vec![one()])
            .unwrap()
            .get("bot_token")
            .is_none());
        assert!(
            bot("change", "a b", vec![]).is_err()
                && bot("preserve", "", vec![one(), one()]).is_err()
        );
        assert_eq!(bot("clear", "", vec![one()]).unwrap()["groups"], json!([]));
        assert!(newer("9", "10") && !newer("10", "10") && !newer("", "1"));
    }

    #[test]
    fn a_topic_follows_its_group() {
        let rows = [
            json!({ "id": 3, "name": "Zinc" }),
            json!({ "id": 2, "name": "Asia", "topic_id": 7, "parent_id": 1 }),
            json!({ "id": 1, "name": "General — Gold" }),
            json!({ "id": 4, "name": "Lost", "topic_id": 1, "parent_id": 99 }),
        ];
        let said: Vec<_> = channels(rows.iter().collect())
            .into_iter()
            .map(|(c, t)| (int(c, "id"), t))
            .collect();
        assert_eq!(
            said,
            [
                (1, String::new()),
                (2, "Topic in Gold".into()),
                (4, "Forum topic".into()),
                (3, String::new())
            ]
        );
    }

    #[test]
    fn nothing_is_called_working_that_was_not_seen_working() {
        let (up, down) = (
            json!({ "services": [{ "up": true }] }),
            json!({ "services": [{ "up": true }, {}] }),
        );
        assert_eq!(health(&down, None), "✕ 1 service is not working.");
        assert_eq!(health(&json!({}), None), "No services are being watched.");
        assert!(
            health(&up, Some(&json!({ "enabled": true, "failed_batches": 2 }))).starts_with('▲')
        );
        assert_eq!(health(&up, None), "✓ All watched services are working.");
        assert_eq!(
            (ago(0, 9), ago(1000, 1000), ago(1000, 7_300_000)),
            ("never".into(), "1 s ago".into(), "2 h ago".into())
        );
        assert!(branding("Gold", "#d9a44", "open", None).is_err());
        assert_eq!(
            branding("Gold", "#d9a441", "open", Some(&v(&["journal"]))).unwrap()["switches"]
                ["journal"],
            json!(true)
        );
    }
}
