//! Charts saved under a name, in the keys every app shares, so one saved here
//! opens on the phone and the website too. What another app wrote and this one
//! does not know is left as it is.

use serde_json::{json, Value};

use super::chart_sync::{new_drawing, read_drawing};
use super::chart_view::{AppState, Pane, Style, View, MOST_PANES};
use super::drawings::{Drawing, Set};
use super::json::{flag, flag_or, list, text, words};
use super::markets::{market_key, TIMEFRAMES};
use super::orders::uuid;
use super::scripts::{Script, Shelf, KEY};
use super::studies;

pub const MOST: usize = 40;
/// The charts beside the first. They sit outside the view, because the other
/// apps write a view back with only the fields they know.
const BESIDE: &str = "linux_charts";
/// On or off by name in a saved view, not in its list of studies.
const LINES: [&str; 7] = [
    "ema20",
    "ema50",
    "ema200",
    "sma20",
    "bollinger",
    "vwap",
    "supertrend",
];
const LOWER: [&str; 3] = ["rsi", "macd", "atr"];
const STYLES: [(Style, &str); 4] = [
    (Style::Candles, "candles"),
    (Style::Hollow, "hollow"),
    (Style::HeikinAshi, "heikin_ashi"),
    (Style::Line, "line"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub symbol: String,
    pub timeframe: String,
    pub beside: usize,
    pub in_use: bool,
}

fn frame(o: &Value) -> String {
    Some(text(o, "timeframe").to_uppercase())
        .filter(|t| TIMEFRAMES.contains(&t.as_str()))
        .unwrap_or_else(|| Pane::default().timeframe)
}

fn entries(saved: &Value) -> Vec<&Value> {
    list(saved, "views")
        .into_iter()
        .filter(|o| !text(o, "id").is_empty() && !text(o, "name").is_empty())
        .collect()
}

fn find<'a>(saved: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    saved
        .get_mut("views")?
        .as_array_mut()?
        .iter_mut()
        .find(|o| text(o, "id") == id)
}

pub fn all(saved: &Value) -> Vec<Saved> {
    let now = text(saved, "activeViewId");
    entries(saved)
        .into_iter()
        .map(|o| {
            let id = text(o, "id");
            Saved {
                name: text(o, "name"),
                symbol: text(o, "symbol"),
                timeframe: frame(o),
                beside: list(&saved[BESIDE], &id).len(),
                in_use: id == now,
                id,
            }
        })
        .collect()
}

/// Saves the charts under a name: over the view with this id, or as a new one.
/// `beside` keeps the charts next to the first as well.
pub fn save(
    saved: &mut Value,
    id: Option<&str>,
    name: &str,
    state: &AppState,
    beside: bool,
    now_ms: i64,
) -> Result<(), String> {
    let name: String = name.trim().chars().take(60).collect();
    if name.is_empty() {
        return Err("Give it a name first.".into());
    }
    if !saved.is_object() {
        *saved = json!({});
    }
    if !saved["views"].is_array() {
        saved["views"] = json!([]);
    }
    let id = match id {
        Some(id) => id.to_string(),
        None => {
            if entries(saved).len() >= MOST {
                return Err(format!(
                    "You have {MOST} views, the most there can be. Delete one first."
                ));
            }
            let id = format!("v-{}", &uuid().replace('-', "")[..12]);
            if let Some(l) = saved["views"].as_array_mut() {
                l.insert(0, json!({ "id": id }));
            }
            id
        }
    };
    let (chart, market) = (&state.panes[0], market_key(&state.panes[0].symbol));
    let v = &chart.view;
    let has = |k: &str| v.studies.iter().any(|s| s == k);
    let o = find(saved, &id).ok_or("That view is not there any more.")?;
    // Drawings of a kind only another app makes stay in the view.
    let theirs: Vec<Value> = if market_key(&text(o, "symbol")) == market {
        list(o, "drawings")
            .into_iter()
            .filter(|d| read_drawing(d).is_none())
            .cloned()
            .collect()
    } else {
        vec![]
    };
    o["name"] = json!(name);
    o["symbol"] = json!(market);
    o["timeframe"] = json!(chart.timeframe);
    o["style"] = json!(STYLES
        .iter()
        .find(|s| s.0 == v.style)
        .map_or("candles", |s| s.1));
    o["scaleMode"] = json!(if v.log { "log" } else { "linear" });
    if !o["overlays"].is_object() {
        o["overlays"] = json!({});
    }
    for k in LINES {
        o["overlays"][k] = json!(has(k));
    }
    o["overlays"]["levels"] = json!(v.levels);
    o["volumeDock"] = json!(v.volume);
    // A view has one pane of this kind; the others go with the studies.
    let pane = LOWER.into_iter().find(|k| has(k));
    o["oscPane"] = json!(pane.unwrap_or("none"));
    o["studies"] = v
        .studies
        .iter()
        .filter(|k| !LINES.contains(&k.as_str()) && Some(k.as_str()) != pane && !k.starts_with(KEY))
        .cloned()
        .collect();
    o["pineScripts"] = state.scripts.on.iter().map(Script::to_json).collect();
    o["drawings"] = state
        .drawings
        .get(&market)
        .map(|d| Set::read(d).items)
        .unwrap_or_default()
        .iter()
        .map(new_drawing)
        .chain(theirs)
        .collect();
    // Where things are and what they are set to, for this app.
    o["linux_view"] = v.to_json();
    o["updatedMs"] = json!(now_ms);
    saved["activeViewId"] = json!(id);
    let rest: Vec<Value> = state.panes.iter().skip(1).map(Pane::to_json).collect();
    if !saved[BESIDE].is_object() {
        saved[BESIDE] = json!({});
    }
    let kept: Vec<String> = entries(saved).iter().map(|o| text(o, "id")).collect();
    if let Some(sets) = saved[BESIDE].as_object_mut() {
        // Views deleted on a phone leave theirs behind.
        sets.retain(|k, _| kept.contains(k) && *k != id);
        if beside && !rest.is_empty() {
            sets.insert(id, rest.into());
        }
    }
    Ok(())
}

pub fn delete(saved: &mut Value, id: &str) {
    if let Some(l) = saved["views"].as_array_mut() {
        l.retain(|o| text(o, "id") != id);
    }
    if text(saved, "activeViewId") == id {
        saved["activeViewId"] = Value::Null;
    }
    if let Some(sets) = saved[BESIDE].as_object_mut() {
        sets.remove(id);
    }
}

/// The view's look. What it does not say stays as it is on the chart now.
fn look(o: &Value, now: &View) -> View {
    let mut v = now.clone();
    let mine = &o["linux_view"];
    if mine.is_object() {
        v = View::read(mine);
    }
    let on = &o["overlays"];
    v.style = STYLES.iter().find(|s| s.1 == text(o, "style")).map_or(
        if text(o, "style") == "area" {
            Style::Line
        } else {
            Style::Candles
        },
        |s| s.0,
    );
    v.log = text(o, "scaleMode") == "log";
    v.levels = flag_or(on, "levels", true);
    let volume = text(o, "volumeDock");
    if super::chart_view::VOLUME.iter().any(|p| p.0 == volume) {
        v.volume = volume;
    }
    let mut want: Vec<String> = LINES
        .iter()
        .filter(|k| flag(on, k))
        .map(|k| k.to_string())
        .collect();
    want.extend(
        [text(o, "oscPane")]
            .into_iter()
            .chain(words(o, "studies"))
            .filter(|k| studies::info(k).is_some()),
    );
    for k in v
        .studies
        .clone()
        .into_iter()
        .filter(|k| !k.starts_with(KEY) && !want.contains(k))
    {
        v.study(&k, false);
    }
    for k in want {
        if !v.studies.contains(&k) {
            v.study(&k, true);
        }
    }
    v
}

/// Puts a view on the charts, and marks it as the one in use.
pub fn open(saved: &mut Value, id: &str, state: &mut AppState) -> Result<(), String> {
    let o = find(saved, id)
        .ok_or("That view is not there any more.")?
        .clone();
    saved["activeViewId"] = json!(id);
    let symbol = text(&o, "symbol");
    let first = Pane {
        symbol: if symbol.is_empty() {
            state.panes[0].symbol.clone()
        } else {
            symbol.to_uppercase()
        },
        timeframe: frame(&o),
        view: look(&o, &state.panes[0].view),
    };
    let beside: Vec<Pane> = list(&saved[BESIDE], id)
        .into_iter()
        .take(MOST_PANES - 1)
        .map(Pane::read)
        .collect();
    if !beside.is_empty() {
        state.panes.truncate(1);
        state.panes.extend(beside);
    }
    if o["pineScripts"].is_array() {
        // The ones it does not have are taken off the charts, not lost.
        let on = Shelf::read(&o["pineScripts"], &Value::Null).on;
        let rest: Vec<Value> = state
            .scripts
            .on
            .iter()
            .chain(&state.scripts.off)
            .filter(|s| on.iter().all(|x| x.id != s.id))
            .map(Script::to_json)
            .collect();
        state.scripts = Shelf::read(&o["pineScripts"], &rest.into());
    }
    // Its drawings go back beside what is drawn now. One moved since stays
    // where it was moved to.
    let market = market_key(&first.symbol);
    let mut all: Vec<Drawing> = state
        .drawings
        .get(&market)
        .map(|d| Set::read(d).items)
        .unwrap_or_default();
    for d in list(&o, "drawings").into_iter().filter_map(read_drawing) {
        if all.iter().all(|x| x.id != d.id) {
            all.push(d);
        }
    }
    if !all.is_empty() {
        state.drawings.insert(market, Set::of(all).to_json());
    }
    state.panes[0] = first;
    Ok(())
}

/// Views made on this computer while signed out, added to the member's own.
/// Gives back which are there now.
pub fn adopt(saved: &mut Value, local: &Value) -> Vec<String> {
    if !saved.is_object() {
        *saved = json!({});
    }
    if !saved["views"].is_array() {
        saved["views"] = json!([]);
    }
    if !saved[BESIDE].is_object() {
        saved[BESIDE] = json!({});
    }
    let mut there = vec![];
    for o in entries(local) {
        let id = text(o, "id");
        if find(saved, &id).is_none() {
            if entries(saved).len() >= MOST {
                break;
            }
            if let Some(l) = saved["views"].as_array_mut() {
                l.push(o.clone());
            }
            if local[BESIDE][&id].is_array() {
                saved[BESIDE][&id] = local[BESIDE][&id].clone();
            }
        }
        there.push(id);
    }
    there
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drawings::Kind;

    fn charts() -> AppState {
        let mut s = AppState::default();
        s.panes[0].symbol = "XAUUSD+".into();
        for k in ["ema50", "rsi", "atr", "adx"] {
            s.panes[0].view.study(k, true);
        }
        s.panes[0].view.log = true;
        s.panes.push(Pane {
            symbol: "EURUSD".into(),
            ..Pane::default()
        });
        let line = Drawing {
            colour: "#38bdf8".into(),
            width: 2,
            p2: 4010.0,
            t2: 200,
            ..Drawing::new(Kind::Trend, 100, 4000.0)
        };
        let mut set = Set::default();
        set.items.push(line);
        s.drawings.insert("XAUUSD".into(), set.to_json());
        s
    }

    #[test]
    fn a_view_is_saved_as_the_other_apps_read_it() {
        let mut saved = json!({ "theirs": 1 });
        save(&mut saved, None, "  Gold morning ", &charts(), true, 5).unwrap();
        let o = &saved["views"][0];
        assert_eq!(
            (
                text(o, "name"),
                text(o, "symbol"),
                text(o, "oscPane"),
                text(o, "scaleMode")
            ),
            (
                "Gold morning".into(),
                "XAUUSD".into(),
                "rsi".into(),
                "log".into()
            )
        );
        assert_eq!(
            (flag(&o["overlays"], "ema50"), flag(&o["overlays"], "ema20")),
            (true, false)
        );
        assert_eq!(o["studies"], json!(["atr", "adx"]));
        assert_eq!(
            o["drawings"][0]["points"],
            json!([{ "time": 100, "price": 4000.0 }, { "time": 200, "price": 4010.0 }])
        );
        assert_eq!(saved["theirs"], 1);
        assert_eq!(all(&saved)[0].beside, 1);
        assert!(all(&saved)[0].in_use);
    }

    #[test]
    fn opening_a_view_puts_its_charts_back() {
        let (was, mut saved) = (charts(), json!({}));
        save(&mut saved, None, "Mine", &was, true, 5).unwrap();
        let id = all(&saved)[0].id.clone();
        let mut now = AppState::default();
        now.panes[0].view.study("macd", true);
        open(&mut saved, &id, &mut now).unwrap();
        assert_eq!(now.panes[0].symbol, "XAUUSD");
        assert_eq!(now.panes[0].view, was.panes[0].view);
        assert_eq!(
            (now.panes.len(), now.panes[1].symbol.as_str()),
            (2, "EURUSD")
        );
        assert_eq!(now.drawings["XAUUSD"], was.drawings["XAUUSD"]);
        // Opened again, nothing is drawn twice.
        open(&mut saved, &id, &mut now).unwrap();
        assert_eq!(now.drawings["XAUUSD"].as_array().unwrap().len(), 1);
        assert!(open(&mut saved, "gone", &mut now).is_err());
    }

    #[test]
    fn a_view_from_a_phone_opens_without_what_only_this_app_keeps() {
        let mut saved = json!({ "views": [{ "id": "p", "name": "Phone", "symbol": "EURUSD", "timeframe": "h1", "style": "hollow", "overlays": { "ema20": true }, "oscPane": "macd", "studies": ["unknown_thing"], "drawings": [{ "id": "t", "tool": "text", "text": "Buy zone", "points": [{ "time": 1, "price": 1 }] }, { "id": "r", "tool": "ray", "points": [] }, { "id": "h", "tool": "hline", "color": "#E0B25C", "points": [{ "time": 1, "price": 1.1 }] }] }] });
        let mut now = AppState::default();
        now.panes[0].view.trade_bar = "bottom".into();
        open(&mut saved, "p", &mut now).unwrap();
        let p = &now.panes[0];
        assert_eq!(
            (
                p.symbol.as_str(),
                p.timeframe.as_str(),
                p.view.style,
                p.view.trade_bar.as_str()
            ),
            ("EURUSD", "H1", Style::Hollow, "bottom")
        );
        assert_eq!(p.view.studies, ["ema20", "macd"]);
        let drawn = Set::read(&now.drawings["EURUSD"]).items;
        assert_eq!(
            drawn
                .iter()
                .map(|d| (d.kind, d.words.as_str(), d.colour.as_str()))
                .collect::<Vec<_>>(),
            [(Kind::Text, "Buy zone", ""), (Kind::Horizontal, "", "")]
        );
        // Saved over, the ray this app cannot draw is still there for the phone.
        save(&mut saved, Some("p"), "Phone", &now, false, 5).unwrap();
        assert_eq!(
            list(&saved["views"][0], "drawings")
                .iter()
                .map(|d| text(d, "tool"))
                .collect::<Vec<_>>(),
            ["text", "hline", "ray"]
        );
    }

    #[test]
    fn views_have_a_limit_and_local_ones_can_be_added() {
        let (state, mut local) = (AppState::default(), json!({}));
        for i in 0..MOST {
            save(&mut local, None, &format!("V{i}"), &state, false, 1).unwrap();
        }
        assert!(save(&mut local, None, "One more", &state, false, 1).is_err());
        let id = all(&local)[0].id.clone();
        assert!(save(&mut local, Some(&id), "Over it", &state, false, 1).is_ok());
        let mut mine = json!({ "views": [{ "id": "a", "name": "A" }] });
        assert_eq!(adopt(&mut mine, &local).len(), MOST - 1);
        delete(&mut mine, "a");
        assert_eq!(adopt(&mut mine, &local).len(), MOST);
        assert_eq!(all(&mine).len(), MOST);
        assert!(save(&mut json!({}), None, " ", &state, false, 1).is_err());
    }
}
