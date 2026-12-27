//! The chart in the keys every app shares. Writing changes only what differs
//! from the last sync, so two devices editing at once keep each other's
//! changes, and what this app does not know is left as it is.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

use super::chart_box::ChartBox;
use super::chart_view::{AppState, Style, Synced, View, KINDS, TRADE_BAR, VOLUME};
use super::colours::is_colour;
use super::drawings::{one_line, Drawing, Kind, Set, MOST};
use super::json::{num_opt, rows, text, words};
use super::scripts::{Script, Shelf};
use super::studies;

/// Averages the other apps write as "ema:34": a kind and its length.
const AVERAGES: [(&str, &str); 6] = [
    ("ema20", "ema"),
    ("ema50", "ema"),
    ("ema200", "ema"),
    ("sma20", "sma"),
    ("bollinger", "bb"),
    ("vwap", "vwap"),
];
/// Studies written as panes, "atr:14", rather than among the rest.
const PANES: [(&str, i64); 4] = [("stoch", 14), ("adx", 14), ("cvd", 1), ("atr", 14)];
const TOOLS: [(Kind, &str); 5] = [
    (Kind::Trend, "trend_line"),
    (Kind::Horizontal, "hline"),
    (Kind::Rectangle, "rect"),
    (Kind::Fibonacci, "fib"),
    (Kind::Text, "text"),
];
/// What every app gives a drawing nobody has coloured.
const USUAL: &str = "#e0b25c";
const ON: &str = "pine_scripts";
const OFF: &str = "pine_off";

fn length(settings: &Value, key: &str) -> i64 {
    if key == "vwap" {
        1
    } else {
        studies::spec_of(settings, key)["period"]
            .as_f64()
            .map_or(14, |n| n as i64)
    }
}

fn token(settings: &Value, key: &str) -> String {
    let kind = AVERAGES.iter().find(|a| a.0 == key).map_or(key, |a| a.1);
    format!("{kind}:{}", length(settings, key))
}

fn averages(v: &View, settings: &Value) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for (key, _) in AVERAGES.iter().filter(|a| on(v, a.0)) {
        let t = token(settings, key);
        if !all.contains(&t) {
            all.push(t);
        }
    }
    all
}

fn on(v: &View, key: &str) -> bool {
    v.studies.iter().any(|k| k == key)
}

/// Neither an average nor RSI or MACD, which have keys of their own.
fn other(key: &str) -> bool {
    !AVERAGES.iter().any(|a| a.0 == key) && key != "rsi" && key != "macd"
}

fn paned(key: &str) -> bool {
    PANES.iter().any(|p| p.0 == key)
}

fn tokens(saved: &Value, key: &str) -> Option<Vec<String>> {
    saved[key].as_str().map(|s| {
        s.split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect()
    })
}

fn kind(token: &str) -> &str {
    token.split(':').next().unwrap_or_default()
}

/// Settings as they compare: only what this app can use, a whole number always
/// written the same way.
fn clean(settings: &Value) -> Value {
    let mut all = json!({});
    for (key, own) in settings.as_object().into_iter().flatten() {
        for (name, v) in own.as_object().into_iter().flatten() {
            let whole = v.as_f64().filter(|n| n.fract() == 0.0 && n.abs() < 1e9);
            studies::set(
                &mut all,
                key,
                name,
                whole.map_or_else(|| v.clone(), |n| json!(n as i64)),
            );
        }
    }
    all
}

/// The saved chart as this app shows it. What was never saved, or is something
/// this app has no way to show, stays as it is here.
pub fn read_view(saved: &Value, mine: &View) -> View {
    let mut v = mine.clone();
    v.settings = clean(if saved["chart_study_settings"].is_object() {
        &saved["chart_study_settings"]
    } else {
        &mine.settings
    });
    let panes = tokens(saved, "sub_charts");
    for p in panes.iter().flatten() {
        // The phone gives a pane's length in its token.
        if let Some(n) = p
            .split(':')
            .nth(1)
            .and_then(|n| n.parse::<i64>().ok())
            .filter(|_| matches!(kind(p), "rsi" | "atr"))
        {
            studies::set(&mut v.settings, kind(p), "period", json!(n));
        }
    }
    let mut want: Vec<String> = vec![];
    match tokens(saved, "indicators") {
        Some(t) => want.extend(
            AVERAGES
                .iter()
                .filter(|a| t.contains(&token(&v.settings, a.0)))
                .map(|a| a.0.to_string()),
        ),
        None => want.extend(
            mine.studies
                .iter()
                .filter(|k| AVERAGES.iter().any(|a| a.0 == *k))
                .cloned(),
        ),
    }
    match &panes {
        Some(p) => want.extend(
            p.iter()
                .map(|t| kind(t))
                .filter(|k| matches!(*k, "rsi" | "macd") || paned(k))
                .map(String::from),
        ),
        None => want.extend(
            mine.studies
                .iter()
                .filter(|k| !other(k) && !AVERAGES.iter().any(|a| a.0 == *k) || paned(k))
                .cloned(),
        ),
    }
    match saved["rust_studies"].is_array() {
        // The phone's time-at-price profile is not one of the studies.
        true => want.extend(
            words(saved, "rust_studies")
                .into_iter()
                .filter(|k| k != "tpo" && other(k) && !paned(k)),
        ),
        false => want.extend(
            mine.studies
                .iter()
                .filter(|k| other(k) && !paned(k))
                .cloned(),
        ),
    }
    // The order they are in here stays.
    v.studies.retain(|k| want.contains(k));
    for k in want {
        if !on(&v, &k) {
            v.studies.push(k);
        }
    }
    if let Some(on) = saved["chart_levels"].as_bool() {
        v.levels = on;
    }
    let volume = text(saved, "volume_placement").to_lowercase();
    if VOLUME.iter().any(|p| p.0 == volume) {
        v.volume = volume;
    }
    if let Some(b) = saved.get("chart_volume_box") {
        v.volume_box = ChartBox::read(b);
    }
    if let Some(all) = saved["chart_study_boxes"].as_object() {
        v.boxes = all
            .iter()
            .filter_map(|(k, b)| Some((k.clone(), ChartBox::read(b)?)))
            .collect();
    }
    let bar = text(saved, "chart_trade_bar");
    if TRADE_BAR.iter().any(|p| p.0 == bar) {
        v.trade_bar = bar;
    }
    if saved["chart_hidden"].is_array() {
        v.hidden = words(saved, "chart_hidden");
    }
    if let Some(show) = saved["chart_show"].as_object() {
        for (k, _) in KINDS {
            v.show(k, show.get(k).and_then(Value::as_bool).unwrap_or(!super::chart_view::OPT_IN.contains(&k)));
        }
    }
    let style = saved["chart_style"].as_str();
    let line = saved["line_chart"]
        .as_bool()
        .or(style.map(|s| s == "line" || s == "area"));
    match (line, style) {
        (Some(true), _) => v.style = Style::Line,
        (Some(false), Some("hollow")) => v.style = Style::Hollow,
        (Some(false), Some("heikin_ashi")) => v.style = Style::HeikinAshi,
        (Some(false), _) => v.style = Style::Candles,
        (None, _) => {}
    }
    if let Some(s) = saved["chart_scale"].as_str() {
        v.log = s == "log";
    }
    if let Some(c) = saved["chart_compare"]
        .as_str()
        .filter(|c| c.len() <= 24 && c.chars().all(|x| x.is_ascii_alphanumeric()))
    {
        v.compare = c.into();
    }
    // As it is after a restart, so the two always compare the same.
    View::read(&v.to_json())
}

/// Puts the changes from `was` to `now` in the saved chart.
pub fn write_view(saved: &mut Value, was: &View, now: &View) {
    let (set_was, set_now) = (clean(&was.settings), clean(&now.settings));
    let (were, are) = (averages(was, &set_was), averages(now, &set_now));
    if were != are {
        let mut list: Vec<String> = tokens(saved, "indicators").unwrap_or_else(|| were.clone());
        list.retain(|t| !were.contains(t) || are.contains(t));
        list.extend(
            are.into_iter()
                .filter(|t| !list.contains(t))
                .collect::<Vec<_>>(),
        );
        saved["indicators"] = json!(list.join(","));
    }
    if set_was != set_now {
        saved["chart_study_settings"] = merged(&saved["chart_study_settings"], &set_was, &set_now);
    }
    if was.boxes != now.boxes {
        let of = |v: &View| {
            Value::Object(
                v.boxes
                    .iter()
                    .map(|(k, b)| (k.clone(), b.to_json()))
                    .collect(),
            )
        };
        saved["chart_study_boxes"] = merged(&saved["chart_study_boxes"], &of(was), &of(now));
    }
    if was.volume_box != now.volume_box {
        saved["chart_volume_box"] = now.volume_box.map_or(Value::Null, ChartBox::to_json);
    }
    if was.volume != now.volume {
        saved["volume_placement"] = json!(now.volume);
    }
    if was.levels != now.levels {
        saved["chart_levels"] = json!(now.levels);
    }
    if was.trade_bar != now.trade_bar {
        saved["chart_trade_bar"] = json!(now.trade_bar);
    }
    let new: Vec<&String> = now.hidden.iter().filter(|k| !was.is_hidden(k)).collect();
    if !new.is_empty() || was.hidden.iter().any(|k| !now.is_hidden(k)) {
        let mut list = words(saved, "chart_hidden");
        list.retain(|k| !was.is_hidden(k) || now.is_hidden(k));
        list.extend(
            new.into_iter()
                .filter(|k| !list.contains(k))
                .cloned()
                .collect::<Vec<_>>(),
        );
        saved["chart_hidden"] = json!(list);
    }
    for (k, _) in KINDS.iter().filter(|k| was.shows(k.0) != now.shows(k.0)) {
        if !saved["chart_show"].is_object() {
            saved["chart_show"] = json!({});
        }
        saved["chart_show"][*k] = json!(now.shows(k));
    }
    // One pane of these first, so it is the one every single-pane app shows.
    for key in ["macd", "rsi"] {
        let of = |s: &Value| {
            if key == "macd" {
                "macd:14".to_string()
            } else {
                token(s, key)
            }
        };
        let (new, here) = (of(&set_now), on(now, key));
        if here == on(was, key) && (!here || new == of(&set_was)) {
            continue;
        }
        let mut list = tokens(saved, "sub_charts").unwrap_or_default();
        list.retain(|t| kind(t) != key);
        if here {
            list.insert(0, new);
        }
        saved["sub_charts"] = json!(list.join(","));
    }
    let less = |a: &View, b: &View| {
        a.studies
            .iter()
            .filter(|k| other(k) && !on(b, k))
            .cloned()
            .collect::<Vec<_>>()
    };
    let (gone, added) = (less(was, now), less(now, was));
    let longer = on(now, "atr") && length(&set_was, "atr") != length(&set_now, "atr");
    if longer || gone.iter().chain(&added).any(|k| paned(k)) {
        let mut list = tokens(saved, "sub_charts").unwrap_or_default();
        list.retain(|t| !(paned(kind(t)) && gone.iter().any(|k| k == kind(t))));
        for (k, n) in PANES.iter().filter(|p| added.iter().any(|k| k == p.0)) {
            if list.iter().all(|t| kind(t) != *k) {
                list.push(format!("{k}:{n}"));
            }
        }
        if longer || added.iter().any(|k| k == "atr") {
            list.iter_mut()
                .filter(|t| kind(t) == "atr")
                .for_each(|t| *t = token(&set_now, "atr"));
        }
        saved["sub_charts"] = json!(list.join(","));
    }
    if gone.iter().chain(&added).any(|k| !paned(k))
        || words(saved, "rust_studies")
            .iter()
            .any(|k| gone.contains(k))
    {
        let mut list: Vec<Value> = saved["rust_studies"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        list.retain(|v| !v.as_str().is_some_and(|k| gone.iter().any(|g| g == k)));
        for k in added.iter().filter(|k| !paned(k)) {
            if !list.contains(&json!(k)) {
                list.push(json!(k));
            }
        }
        saved["rust_studies"] = list.into();
    }
    if was.style != now.style {
        saved["chart_style"] = json!(match now.style {
            Style::Candles => "candles",
            Style::Hollow => "hollow",
            Style::HeikinAshi => "heikin_ashi",
            Style::Line => "line",
        });
        saved["line_chart"] = json!(now.style == Style::Line);
    }
    if was.log != now.log {
        saved["chart_scale"] = json!(if now.log { "log" } else { "linear" });
    }
    if was.compare != now.compare {
        saved["chart_compare"] = json!(now.compare);
    }
}

/// What another device saved, with only the entries that changed here put over it.
fn merged(saved: &Value, was: &Value, now: &Value) -> Value {
    let mut all = saved.as_object().cloned().unwrap_or_default();
    let keys: BTreeSet<&String> = [was, now]
        .into_iter()
        .filter_map(Value::as_object)
        .flat_map(Map::keys)
        .collect();
    for k in keys.into_iter().filter(|k| was.get(*k) != now.get(*k)) {
        match now.get(k) {
            Some(v) => all.insert(k.clone(), v.clone()),
            None => all.shift_remove(k),
        };
    }
    Value::Object(all)
}

// ---- drawings ----

/// Puts a drawing in the other apps' words. Their own look stays unless it was
/// changed here since `was`.
pub fn put_drawing(o: &mut Value, d: &Drawing, was: Option<&Drawing>) {
    o["id"] = json!(d.id);
    o["tool"] = json!(TOOLS.iter().find(|t| t.0 == d.kind).map_or("", |t| t.1));
    let ends = |d: &Drawing| (d.t1, d.p1, d.t2, d.p2);
    if was.map(ends) != Some(ends(d)) {
        // What another app keeps with a point stays with it.
        let mut points = o["points"].as_array().cloned().unwrap_or_default();
        let to = [(d.t1, d.p1), (d.t2, d.p2)];
        for (i, (time, price)) in to
            .iter()
            .take(if d.kind.one_point() { 1 } else { 2 })
            .enumerate()
        {
            if points.len() == i {
                points.push(json!({}));
            }
            points[i]["time"] = json!(time);
            points[i]["price"] = json!(price);
        }
        o["points"] = points.into();
    }
    if o["color"].is_null() || d.colour != was.map_or("", |w| &w.colour) {
        o["color"] = json!(if d.colour.is_empty() {
            USUAL
        } else {
            &d.colour
        });
    }
    if d.width != was.map_or(1, |w| w.width) {
        o["width"] = json!(d.width);
    }
    if d.words != was.map_or("", |w| &w.words) {
        o["text"] = json!(d.words);
    }
}

/// A drawing nobody has saved yet, whole.
pub fn new_drawing(d: &Drawing) -> Value {
    let mut o =
        json!({ "id": "", "tool": "", "points": [], "color": null, "width": 1, "text": "" });
    put_drawing(&mut o, d, None);
    o
}

/// None for what this app cannot draw.
pub fn read_drawing(v: &Value) -> Option<Drawing> {
    let kind = TOOLS.iter().find(|t| t.1 == text(v, "tool"))?.0;
    let mut at: Vec<(i64, f64)> = vec![];
    for p in v["points"].as_array()? {
        at.push((
            num_opt(p, "time").filter(|t| t.abs() <= 1e12)? as i64,
            num_opt(p, "price")?,
        ));
    }
    let start = *at.first()?;
    let end = if kind.one_point() { start } else { *at.get(1)? };
    let colour = text(v, "color");
    let d = Drawing {
        id: text(v, "id"),
        kind,
        t1: start.0,
        p1: start.1,
        t2: end.0,
        p2: end.1,
        colour: if is_colour(&colour) && !colour.eq_ignore_ascii_case(USUAL) {
            colour
        } else {
            String::new()
        },
        width: num_opt(v, "width").unwrap_or(1.0).clamp(1.0, 6.0) as i64,
        words: one_line(&text(v, "text")),
    };
    (!d.id.is_empty() && d.sound()).then_some(d)
}

/// One market's drawings on both sides put together: what is saved is brought
/// up to date, and what this app should now show is given back. With nothing
/// in `was`, as before the first sync, nothing is deleted.
pub fn merge_drawings(
    saved: &mut Value,
    market: &str,
    was: &[Drawing],
    mine: &[Drawing],
) -> Vec<Drawing> {
    let find = |all: &[Drawing], id: &str| all.iter().find(|d| d.id == id).cloned();
    let theirs: Vec<Value> = saved["drawings"][market]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let had = !theirs.is_empty();
    let (mut all, mut ids): (Vec<Value>, Vec<String>) = (vec![], vec![]);
    for mut o in theirs {
        let id = text(&o, "id");
        let (before, here) = (find(was, &id), find(mine, &id));
        // Gone from here since the last sync: it was deleted on this computer.
        if before.is_some() && here.is_none() {
            continue;
        }
        if let (Some(old), Some(new)) = (&before, &here) {
            if old != new {
                put_drawing(&mut o, new, Some(old));
            }
        }
        ids.push(id);
        all.push(o);
    }
    for d in mine.iter().filter(|d| !ids.contains(&d.id)) {
        // Unchanged since the last sync and no longer saved: deleted on another device.
        if find(was, &d.id).as_ref() != Some(d) {
            all.push(new_drawing(d));
        }
    }
    let mut shown: Vec<Drawing> = vec![];
    for d in all.iter().filter_map(read_drawing) {
        if shown.len() < MOST && shown.iter().all(|x| x.id != d.id) {
            shown.push(d);
        }
    }
    if had || !all.is_empty() {
        if !saved["drawings"].is_object() {
            saved["drawings"] = json!({});
        }
        saved["drawings"][market] = all.into();
    }
    shown
}

// ---- scripts ----

/// Both sides of one list of scripts put together. One saved with something
/// this app does not know keeps it.
fn merge_scripts(theirs: &Value, was: &[Script], mine: &[Script]) -> Vec<Value> {
    let find = |all: &[Script], id: &str| all.iter().find(|s| s.id == id).cloned();
    let (mut all, mut ids): (Vec<Value>, Vec<String>) = (vec![], vec![]);
    for o in rows(theirs) {
        let id = text(o, "id").trim().to_string();
        let (before, here) = (find(was, &id), find(mine, &id));
        if before.is_some() && here.is_none() {
            continue;
        }
        let mut o = o.clone();
        if let Some(new) =
            here.filter(|h| before.as_ref() != Some(h) && Script::read(&o).as_ref() != Some(h))
        {
            if let (Some(to), Value::Object(from)) = (o.as_object_mut(), new.to_json()) {
                to.extend(from);
            }
        }
        ids.push(id);
        all.push(o);
    }
    all.extend(
        mine.iter()
            .filter(|s| !ids.contains(&s.id) && find(was, &s.id).as_ref() != Some(s))
            .map(Script::to_json),
    );
    all
}

// ---- the whole ----

/// What a sync found, to be put on this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct News {
    user: i64,
    view: View,
    drawings: BTreeMap<String, Vec<Drawing>>,
    scripts: Shelf,
}

/// What a sync changed here.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Changed {
    pub view: bool,
    pub markets: Vec<String>,
    pub scripts: bool,
}

fn drawn(all: &BTreeMap<String, Value>, market: &str) -> Vec<Drawing> {
    all.get(market)
        .map(|v| Set::read(v).items)
        .unwrap_or_default()
}

/// Brings the saved chart and this computer's up to date with each other. It
/// may run more than once for one sync, so it changes nothing but `saved`.
pub fn merge(saved: &mut Value, state: &AppState, user: i64) -> News {
    if !saved.is_object() {
        *saved = json!({});
    }
    let (view, last) = (&state.panes[0].view, &state.synced);
    if let Some(was) = last.view.as_ref().filter(|_| last.user == user) {
        write_view(saved, was, view);
    }
    let theirs = saved["drawings"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|m| m.0.clone());
    let markets: BTreeSet<String> = theirs
        .chain(state.drawings.keys().cloned())
        .chain(last.drawings.keys().cloned())
        .collect();
    let mut drawings = BTreeMap::new();
    for m in markets {
        // Also when someone else signed in: what the last member had synced stays theirs.
        let d = merge_drawings(
            saved,
            &m,
            &drawn(&last.drawings, &m),
            &drawn(&state.drawings, &m),
        );
        drawings.insert(m, d);
    }
    let on = merge_scripts(&saved[ON], &last.scripts.on, &state.scripts.on);
    let mut off = merge_scripts(&saved[OFF], &last.scripts.off, &state.scripts.off);
    // One put on here while another app took it off is on, not in both lists.
    off.retain(|o| text(o, "id").is_empty() || on.iter().all(|s| text(s, "id") != text(o, "id")));
    let scripts = Shelf::read(&json!(on), &json!(off));
    for (key, list) in [(ON, on), (OFF, off)] {
        if !list.is_empty() || !saved[key].is_null() {
            saved[key] = list.into();
        }
    }
    News {
        user,
        view: read_view(saved, view),
        drawings,
        scripts,
    }
}

/// What the hub has, with what was changed here since `was` put on top.
fn on_top<T: Clone + PartialEq>(hub: &[T], was: &[T], now: &[T], id: fn(&T) -> &str) -> Vec<T> {
    let find = |all: &[T], x: &T| all.iter().find(|o| id(o) == id(x)).cloned();
    let mut all: Vec<T> = vec![];
    for h in hub {
        match (find(was, h), find(now, h)) {
            // Deleted here since.
            (Some(_), None) => {}
            (before, Some(n)) if before.as_ref() != Some(&n) => all.push(n),
            _ => all.push(h.clone()),
        }
    }
    let new = now
        .iter()
        .filter(|n| find(hub, n).is_none() && find(was, n).as_ref() != Some(n));
    all.extend(new.cloned());
    all
}

/// Puts what a sync found on this computer. `was` is the state it was worked
/// out from: anything changed here since then stays, and goes next time. What
/// the hub has is written down as such either way. Without that, a line added,
/// sent and then moved would look like the hub's own and jump back.
pub fn take(state: &mut AppState, was: &AppState, news: News) -> Changed {
    let mut changed = Changed::default();
    if state.synced.user != news.user {
        state.synced = Synced {
            user: news.user,
            ..Synced::default()
        };
    }
    for (market, list) in news.drawings {
        let now = drawn(&state.drawings, &market);
        let new = on_top(&list, &drawn(&was.drawings, &market), &now, |d| &d.id);
        if now != new {
            state
                .drawings
                .insert(market.clone(), Set::of(new).to_json());
            changed.markets.push(market.clone());
        }
        let v = Set::of(list.clone()).to_json();
        if list.is_empty() {
            state.synced.drawings.remove(&market)
        } else {
            state.synced.drawings.insert(market, v)
        };
    }
    let on = on_top(&news.scripts.on, &was.scripts.on, &state.scripts.on, |s| {
        &s.id
    });
    let mut off = on_top(
        &news.scripts.off,
        &was.scripts.off,
        &state.scripts.off,
        |s| &s.id,
    );
    off.retain(|o| on.iter().all(|s| s.id != o.id));
    let scripts = Shelf { on, off };
    changed.scripts = state.scripts != scripts;
    state.scripts = scripts;
    state.synced.scripts = news.scripts;
    if state.panes[0].view == was.panes[0].view {
        changed.view = state.panes[0].view != news.view;
        state.synced.view = Some(news.view.clone());
        state.panes[0].view = news.view;
    } else if news.view == was.panes[0].view {
        // The hub has what was sent, and nothing of anyone else's.
        state.synced.view = Some(news.view);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, price: f64) -> Drawing {
        Drawing {
            id: id.into(),
            ..Drawing::new(Kind::Horizontal, 10, price)
        }
    }

    fn with(studies: &[&str]) -> View {
        View {
            studies: studies.iter().map(|s| s.to_string()).collect(),
            ..View::default()
        }
    }

    fn ids(v: &Value) -> Vec<String> {
        rows(v).into_iter().map(|d| text(d, "id")).collect()
    }

    #[test]
    fn it_reads_what_the_other_apps_saved() {
        let saved = json!({"indicators": "ema:21,ema:50,bb:20", "sub_charts": "volume:14,rsi:9", "chart_style": "hollow", "line_chart": false, "chart_scale": "log", "chart_compare": "BTCUSD"});
        let v = read_view(&saved, &with(&["ema20"]));
        assert_eq!(
            v,
            View {
                style: Style::Hollow,
                log: true,
                compare: "BTCUSD".into(),
                settings: json!({"rsi": {"period": 9}}),
                ..with(&["ema50", "bollinger", "rsi"])
            }
        );
    }

    #[test]
    fn it_reads_lengths_places_and_switches_as_every_app_saves_them() {
        let mut saved = json!({
            "indicators": "ema:34,vwap:1", "sub_charts": "macd:14,atr:21", "chart_study_settings": {"ema20": {"period": 34}, "later": {"x": 1}},
            "volume_placement": "BOTTOM", "chart_volume_box": {"x": 0.1, "y": 0.2, "w": 0.5, "h": 0.3},
            "chart_study_boxes": {"macd": {"x": 0, "y": 0, "w": 1, "h": 0.2}, "bad": {"x": 2, "y": 0, "w": 1, "h": 1}},
            "chart_trade_bar": "bottom", "chart_hidden": ["rsi", "ema20", "script:7"], "chart_show": {"grid": false, "later": false}, "chart_levels": false
        });
        let v = read_view(&saved, &View::default());
        assert_eq!(v.studies, ["ema20", "vwap", "macd", "atr"]);
        assert_eq!(
            (v.levels, v.volume.as_str(), v.trade_bar.as_str()),
            (false, "bottom", "bottom")
        );
        assert_eq!(
            (
                studies::name_of(&v.settings, "ema20"),
                length(&v.settings, "atr")
            ),
            ("EMA 34".into(), 21)
        );
        assert_eq!(
            (v.volume_box, v.boxes.len(), v.hidden.len()),
            (
                Some(ChartBox {
                    x: 0.1,
                    y: 0.2,
                    w: 0.5,
                    h: 0.3
                }),
                1,
                3
            )
        );
        assert!(!v.shows("grid") && v.shows("trades"));

        // Changed here: one length, one box taken off, one kind back on. Everything another app keeps stays.
        let mut now = v.clone();
        assert!(studies::set(
            &mut now.settings,
            "ema20",
            "period",
            json!(55)
        ));
        now.place("macd", None);
        now.show("grid", true);
        now.hide("rsi", false);
        now.volume_box = None;
        write_view(&mut saved, &v, &now);
        assert_eq!(saved["indicators"], "vwap:1,ema:55");
        assert_eq!(
            (
                &saved["chart_study_settings"]["ema20"],
                &saved["chart_study_settings"]["later"]
            ),
            (&json!({"period": 55}), &json!({"x": 1}))
        );
        assert!(saved.get("chart_volume_box").is_some_and(Value::is_null));
        assert_eq!(
            saved["chart_study_boxes"],
            json!({"bad": {"x": 2, "y": 0, "w": 1, "h": 1}})
        );
        assert_eq!(saved["chart_hidden"], json!(["ema20", "script:7"]));
        assert_eq!(saved["chart_show"], json!({"grid": true, "later": false}));
        let again = read_view(&saved, &now);
        assert_eq!(again, now);
    }

    #[test]
    fn only_what_changed_here_is_written() {
        let mut saved = json!({"indicators": "ema:20,vwap:1", "sub_charts": "macd:14", "chart_scale": "percent", "views": [1]});
        write_view(
            &mut saved,
            &with(&["ema20"]),
            &View {
                style: Style::Line,
                ..with(&["bollinger", "rsi"])
            },
        );
        assert_eq!(
            saved,
            json!({"indicators": "vwap:1,bb:20", "sub_charts": "rsi:14,macd:14", "chart_scale": "percent", "views": [1], "chart_style": "line", "line_chart": true})
        );

        let mut saved = json!({"sub_charts": "rsi:14,macd:14"});
        let was = read_view(&saved, &View::default());
        let mut now = was.clone();
        studies::set(&mut now.settings, "rsi", "period", json!(9));
        write_view(&mut saved, &was, &now);
        assert_eq!(saved["sub_charts"], "rsi:9,macd:14");

        let mine = View {
            style: Style::HeikinAshi,
            compare: "EURUSD".into(),
            ..with(&["ema20"])
        };
        assert_eq!(read_view(&json!({}), &mine), mine);
    }

    #[test]
    fn what_this_app_cannot_show_is_never_written_over() {
        let saved = json!({
            "chart_trade_bar": "chart", "chart_scale": "percent", "chart_style": "bars", "line_chart": false, "chart_show": {"switches": false, "tools": false},
            "rust_studies": ["tpo", "from_the_future", 5], "chart_study_settings": {"rsi": {"period": 21.0}}, "sub_charts": "later:3"
        });
        let (mut now, first) = (saved.clone(), View::default());
        let seen = read_view(&saved, &first);
        let same = read_view(&now, &seen);
        write_view(&mut now, &seen, &same);
        assert_eq!(now, saved);
        // A study added and taken off again leaves the others' alone.
        let key = studies::catalogue()
            .iter()
            .find(|i| other(&i.key) && !paned(&i.key))
            .unwrap()
            .key
            .clone();
        let mut more = seen.clone();
        more.study(&key, true);
        write_view(&mut now, &seen, &more);
        assert_eq!(
            now["rust_studies"],
            json!(["tpo", "from_the_future", 5, key])
        );
        write_view(&mut now, &more, &seen);
        assert_eq!(now, saved);
    }

    #[test]
    fn drawings_are_added_moved_and_deleted_on_either_side() {
        let mut saved = json!({"drawings": {"BTCUSD": [], "XAUUSD": [
            {"id": "a", "tool": "hline", "points": [{"time": 10, "price": 1}], "color": "#123456", "width": 3}, {"id": "gone", "tool": "hline", "points": [{"time": 10, "price": 1}]},
            {"id": "ray", "tool": "ray", "points": []}, {"id": "web", "tool": "hline", "points": [{"time": 10.5, "price": 7}]}
        ]}});
        let shown = merge_drawings(
            &mut saved,
            "XAUUSD",
            &[line("a", 1.0), line("gone", 1.0), line("goneThere", 1.0)],
            &[line("a", 2.0), line("goneThere", 1.0), line("new", 1.0)],
        );
        assert_eq!(
            shown,
            [
                Drawing {
                    colour: "#123456".into(),
                    width: 3,
                    ..line("a", 2.0)
                },
                line("web", 7.0),
                line("new", 1.0)
            ]
        );
        let list = &saved["drawings"]["XAUUSD"];
        assert_eq!(ids(list), ["a", "ray", "web", "new"]);
        assert_eq!(
            (&list[0]["width"], &list[0]["points"][0]["price"]),
            (&json!(3), &json!(2.0))
        );

        let mut words = json!({"drawings": {"EURUSD": [{"id": "t", "tool": "text", "points": [{"time": 10, "price": 1}], "color": "#e0b25c", "text": "From the phone", "locked": true}]}});
        let said = merge_drawings(&mut words, "EURUSD", &[], &[]).remove(0);
        assert_eq!(
            (said.kind, said.words.as_str()),
            (Kind::Text, "From the phone")
        );
        merge_drawings(
            &mut words,
            "EURUSD",
            &[said.clone()],
            &[Drawing {
                words: "From this PC".into(),
                ..said
            }],
        );
        let kept = &words["drawings"]["EURUSD"][0];
        assert_eq!(
            (
                &kept["text"],
                &kept["locked"],
                kept["points"].as_array().unwrap().len()
            ),
            (&json!("From this PC"), &json!(true), 1)
        );

        let mut saved = json!({"drawings": {"XAUUSD": [{"id": "web", "tool": "hline", "points": [{"time": 10, "price": 1}]}]}});
        assert_eq!(
            merge_drawings(&mut saved, "XAUUSD", &[], &[line("pc", 1.0)]),
            [line("web", 1.0), line("pc", 1.0)]
        );
    }

    #[test]
    fn one_this_app_cannot_draw_is_never_taken_for_a_deleted_one() {
        // A price below zero, words with nothing in them and an unknown tool.
        let odd = json!([{"id": "z", "tool": "hline", "points": [{"time": 1, "price": -3}]}, {"id": "e", "tool": "text", "text": "", "points": [{"time": 1, "price": 3}]}, {"id": "k", "tool": "pitchfork"}, "?"]);
        let mut saved = json!({"drawings": {"XAUUSD": odd.clone()}});
        let mut me = AppState::default();
        for _ in 0..3 {
            sync(&mut me, &mut saved, 1);
            me = AppState::read(&me.to_json(), &AppState::default());
        }
        assert_eq!(saved["drawings"]["XAUUSD"], odd);
    }

    fn sync(me: &mut AppState, saved: &mut Value, user: i64) -> Changed {
        let was = me.clone();
        let news = merge(saved, &was, user);
        take(me, &was, news)
    }

    fn put(s: &mut AppState, all: &[Drawing]) {
        s.drawings
            .insert("XAUUSD".into(), Set::of(all.to_vec()).to_json());
    }

    fn has(s: &AppState) -> Vec<String> {
        s.drawings.get("XAUUSD").map(ids).unwrap_or_default()
    }

    #[test]
    fn two_computers_end_up_the_same_and_rest() {
        let (mut a, mut b, mut saved) = (
            AppState::default(),
            AppState::default(),
            json!({"theirs": {"x": 1.1}}),
        );
        put(&mut a, &[line("a", 1.0), line("both", 2.0)]);
        put(&mut b, &[line("b", 3.0)]);
        sync(&mut a, &mut saved, 7);
        sync(&mut b, &mut saved, 7);
        sync(&mut a, &mut saved, 7);
        assert_eq!(
            (has(&a), has(&b)),
            (
                vec!["a".to_string(), "both".into(), "b".into()],
                vec!["a".to_string(), "both".into(), "b".into()]
            )
        );
        // One moves a line and adds a study, the other deletes a line and has a longer average.
        put(&mut a, &[line("a", 9.0), line("both", 2.0), line("b", 3.0)]);
        a.panes[0].view.study("rsi", true);
        put(&mut b, &[line("a", 1.0), line("b", 3.0)]);
        b.panes[0].view.study("ema20", true);
        studies::set(&mut b.panes[0].view.settings, "ema20", "period", json!(34));
        // One was off and on in between.
        a = AppState::read(&a.to_json(), &AppState::default());
        for _ in 0..2 {
            sync(&mut a, &mut saved, 7);
            sync(&mut b, &mut saved, 7);
        }
        assert_eq!(a.drawings, b.drawings);
        assert_eq!(has(&a), ["a", "b"]);
        assert_eq!(Set::read(&b.drawings["XAUUSD"]).items[0].p1, 9.0);
        assert!(on(&b.panes[0].view, "rsi") && on(&a.panes[0].view, "ema20"));
        assert_eq!(a.panes[0].view.settings, b.panes[0].view.settings);
        // Nothing left to send or to change: it does not write for ever.
        let rest = saved.clone();
        assert_eq!(
            (sync(&mut a, &mut saved, 7), sync(&mut b, &mut saved, 7)),
            (Changed::default(), Changed::default())
        );
        assert_eq!(saved, rest);
        assert_eq!(saved["theirs"], json!({"x": 1.1}));
    }

    #[test]
    fn the_next_member_does_not_get_the_last_ones_drawings() {
        let (mut me, mut first, mut second) = (AppState::default(), json!({}), json!({}));
        put(&mut me, &[line("mine", 1.0)]);
        me.scripts
            .on
            .push(Script::read(&json!({"id": "s", "source": "plot(close)"})).unwrap());
        sync(&mut me, &mut first, 1);
        let changed = sync(&mut me, &mut second, 2);
        assert!(has(&me).is_empty() && me.scripts.on.is_empty() && changed.scripts);
        assert!(ids(&second["drawings"]["XAUUSD"]).is_empty() && ids(&second[ON]).is_empty());
        assert_eq!(
            (ids(&first["drawings"]["XAUUSD"]), me.synced.user),
            (vec!["mine".to_string()], 2)
        );
        sync(&mut me, &mut first, 1);
        assert_eq!(
            (has(&me), me.scripts.on.len()),
            (vec!["mine".to_string()], 1)
        );
    }

    #[test]
    fn what_changed_while_it_was_on_its_way_stays() {
        let (mut me, mut saved) = (
            AppState::default(),
            json!({"chart_scale": "log", "drawings": {"XAUUSD": [{"id": "web", "tool": "hline", "points": [{"time": 10, "price": 1}]}]}}),
        );
        let was = me.clone();
        let news = merge(&mut saved, &was, 7);
        put(&mut me, &[line("late", 1.0)]);
        me.panes[0].view.study("macd", true);
        take(&mut me, &was, news);
        assert_eq!(has(&me), ["web", "late"]);
        sync(&mut me, &mut saved, 7);
        assert_eq!(has(&me), ["web", "late"]);
        assert_eq!(ids(&saved["drawings"]["XAUUSD"]), ["web", "late"]);
        assert!(on(&me.panes[0].view, "macd") && me.panes[0].view.log);
    }

    #[test]
    fn one_sent_and_then_moved_or_deleted_does_not_come_back() {
        for deleted in [false, true] {
            let (mut me, mut saved) = (AppState::default(), json!({}));
            put(&mut me, &[line("a", 1.0), line("b", 2.0)]);
            me.scripts.on =
                vec![Script::read(&json!({"id": "s", "source": "plot(close)"})).unwrap()];
            let was = me.clone();
            let news = merge(&mut saved, &was, 7);
            // Changed while the answer was on its way.
            let moved = [line("a", 5.0), line("b", 2.0)];
            put(&mut me, if deleted { &moved[1..] } else { &moved });
            if deleted {
                me.scripts.on.clear();
            }
            take(&mut me, &was, news);
            for _ in 0..2 {
                sync(&mut me, &mut saved, 7);
            }
            let want = if deleted {
                vec![line("b", 2.0)]
            } else {
                moved.to_vec()
            };
            let hub: Vec<Drawing> = rows(&saved["drawings"]["XAUUSD"])
                .into_iter()
                .filter_map(read_drawing)
                .collect();
            assert_eq!((drawn(&me.drawings, "XAUUSD"), hub), (want.clone(), want));
            assert_eq!(
                (me.scripts.on.len(), ids(&saved[ON]).len()),
                if deleted { (0, 0) } else { (1, 1) }
            );
        }
    }

    #[test]
    fn when_the_answer_was_lost_the_saved_one_is_kept_and_nothing_is_lost() {
        let (mut me, mut saved) = (AppState::default(), json!({}));
        put(&mut me, &[line("a", 1.0)]);
        merge(&mut saved, &me.clone(), 7);
        // As in the Windows app: which of the two is newer cannot be told.
        put(&mut me, &[line("a", 5.0), line("b", 2.0)]);
        sync(&mut me, &mut saved, 7);
        assert_eq!(
            drawn(&me.drawings, "XAUUSD"),
            [line("a", 1.0), line("b", 2.0)]
        );
    }

    #[test]
    fn what_another_app_keeps_with_a_point_stays() {
        let mut o = json!({"id": "a", "tool": "hline", "points": [{"time": 10, "price": 1.0, "snap": "high"}], "color": "#e0b25c"});
        let was = read_drawing(&o).unwrap();
        let red = Drawing {
            colour: "#EF4444".into(),
            ..was.clone()
        };
        put_drawing(&mut o, &red, Some(&was));
        assert_eq!(
            o["points"],
            json!([{"time": 10, "price": 1.0, "snap": "high"}])
        );
        put_drawing(
            &mut o,
            &Drawing {
                p1: 3.0,
                ..red.clone()
            },
            Some(&red),
        );
        assert_eq!(
            o["points"],
            json!([{"time": 10, "price": 3.0, "snap": "high"}])
        );
    }

    #[test]
    fn scripts_go_both_ways_and_keep_what_only_others_know() {
        let mut saved = json!({ON: [{"id": "a", "source": "x", "title": "A", "author": "them"}, {"note": "no id"}], OFF: []});
        let mut me = AppState::default();
        sync(&mut me, &mut saved, 7);
        assert_eq!(me.scripts.on.len(), 1);
        me.scripts.set("a", json!({"len": 5}));
        me.scripts
            .on
            .push(Script::read(&json!({"id": "b", "source": "y"})).unwrap());
        sync(&mut me, &mut saved, 7);
        assert_eq!(
            (
                &saved[ON][0]["author"],
                &saved[ON][0]["inputs"],
                &saved[ON][1]
            ),
            (
                &json!("them"),
                &json!({"len": 5}),
                &json!({"note": "no id"})
            )
        );
        me.scripts.take_off("a");
        sync(&mut me, &mut saved, 7);
        assert_eq!(
            (ids(&saved[ON]), ids(&saved[OFF])),
            (vec![String::new(), "b".into()], vec!["a".to_string()])
        );
        me.scripts.delete("a");
        sync(&mut me, &mut saved, 7);
        assert!(ids(&saved[OFF]).is_empty() && me.scripts.off.is_empty());
    }
}
