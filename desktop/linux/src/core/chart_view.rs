//! How one chart is drawn, and everything the app remembers between runs.

use serde_json::{json, Value};
use std::collections::BTreeMap;

use super::chart_box::ChartBox;
use super::colours::Palette;
use super::json::{at, flag, flag_or, num_opt, text, words};
use super::markets::TIMEFRAMES;
use super::scripts::{Script, Shelf, KEY};
use super::studies;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Candles,
    Hollow,
    HeikinAshi,
    Line,
}

impl Style {
    pub const ALL: [(Style, &'static str, &'static str); 4] = [
        (Style::Candles, "Candles", "Candles"),
        (Style::Hollow, "Hollow", "Hollow candles"),
        (Style::HeikinAshi, "HeikinAshi", "Heikin Ashi"),
        (Style::Line, "Line", "Line"),
    ];
}

/// What can be switched off on a chart, by the names every app saves it under.
pub const KINDS: [(&str, &str); 14] = [
    ("trades", "My trades and orders"),
    ("alerts", "My alerts"),
    ("drawings", "My drawings"),
    ("quotes", "Bid and ask lines"),
    ("grid", "Grid"),
    ("countdown", "Time left on the candle"),
    ("crosshair", "Crosshair"),
    ("range", "Where price is likely to end up"),
    ("warn_stuck", "Warn when a market has stopped moving"),
    ("warn_shuts", "Warn when a market shuts soon"),
    ("warn_tiny", "Warn when a stop is very close"),
    ("warn_range", "Warn when a stop is closer than price usually ends after 1 hour"),
    ("warn_range_4", "The same for 4 hours"),
    ("warn_range_24", "The same for 24 hours"),
];
/// Shown only when turned on: kept in `off` with a plus, so a view saved before they existed leaves them off.
pub const OPT_IN: [&str; 5] = ["range", "warn_tiny", "warn_range", "warn_range_4", "warn_range_24"];
/// Only where the range may be shown at all.
pub const NEEDS_RANGE: [&str; 4] = ["range", "warn_range", "warn_range_4", "warn_range_24"];
pub const TRADE_BAR: [(&str, &str); 3] = [
    ("top", "At the top"),
    ("bottom", "At the bottom"),
    ("hidden", "Hidden"),
];
pub const VOLUME: [(&str, &str); 4] = [
    ("bottom", "Under the candles"),
    ("right", "At each price, on the right"),
    ("left", "At each price, on the left"),
    ("off", "Off"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub style: Style,
    pub log: bool,
    /// The previous day's high and low.
    pub levels: bool,
    pub volume: String,
    pub volume_box: Option<ChartBox>,
    pub trade_bar: String,
    pub compare: String,
    pub studies: Vec<String>,
    /// Studies on the chart but not drawn.
    pub hidden: Vec<String>,
    /// Lower studies moved onto the chart. One that is not here has its own pane.
    pub boxes: BTreeMap<String, ChartBox>,
    /// What a study is set to where that is not its usual setting.
    pub settings: Value,
    /// Kinds of line that are switched off.
    pub off: Vec<String>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            style: Style::Candles,
            log: false,
            levels: true,
            volume: "bottom".into(),
            volume_box: None,
            trade_bar: "top".into(),
            compare: String::new(),
            studies: Vec::new(),
            hidden: Vec::new(),
            boxes: BTreeMap::new(),
            settings: json!({}),
            off: Vec::new(),
        }
    }
}

fn toggle(list: &mut Vec<String>, key: &str, on: bool) {
    list.retain(|k| k != key);
    if on {
        list.push(key.into());
    }
}

impl View {
    pub fn shows(&self, kind: &str) -> bool {
        let kept = |word: &str| self.off.iter().any(|k| k == word);
        if OPT_IN.contains(&kind) {
            kept(&format!("+{kind}"))
        } else {
            !kept(kind)
        }
    }

    pub fn show(&mut self, kind: &str, on: bool) {
        if OPT_IN.contains(&kind) {
            toggle(&mut self.off, &format!("+{kind}"), on);
        } else {
            toggle(&mut self.off, kind, !on);
        }
    }

    pub fn is_hidden(&self, key: &str) -> bool {
        self.hidden.iter().any(|k| k == key)
    }

    pub fn hide(&mut self, key: &str, hide: bool) {
        toggle(&mut self.hidden, key, hide);
    }

    /// Adds a study, or takes it off with everything kept about it.
    pub fn study(&mut self, key: &str, on: bool) {
        if key == "volume" {
            self.volume = if on { "bottom" } else { "off" }.into();
        } else {
            toggle(&mut self.studies, key, on);
        }
        self.hide(key, false);
        if !on {
            self.boxes.remove(key);
        }
    }

    /// What is really drawn.
    pub fn drawn(&self) -> Vec<String> {
        self.studies
            .iter()
            .filter(|k| !self.is_hidden(k))
            .cloned()
            .collect()
    }

    /// A lower study moved onto the chart, or put back in its own pane.
    pub fn place(&mut self, key: &str, to: Option<ChartBox>) {
        if key == "volume" {
            self.volume_box = to;
            return;
        }
        match to {
            Some(b) => self.boxes.insert(key.into(), b),
            None => self.boxes.remove(key),
        };
    }

    pub fn to_json(&self) -> Value {
        json!({
            "style": Style::ALL.iter().find(|s| s.0 == self.style).map_or("Candles", |s| s.1),
            "log": self.log, "levels": self.levels, "volume": self.volume,
            "volumeBox": self.volume_box.map(ChartBox::to_json),
            "tradeBar": self.trade_bar, "compare": self.compare, "studies": self.studies, "hidden": self.hidden,
            "boxes": self.boxes.iter().map(|(k, b)| (k.clone(), b.to_json())).collect::<serde_json::Map<_, _>>(),
            "settings": self.settings, "off": self.off,
        })
    }

    pub fn read(v: &Value) -> Self {
        let usual = Self::default();
        let one_of = |key: &str, all: &[(&str, &str)], or: &str| {
            Some(text(v, key))
                .filter(|t| all.iter().any(|a| a.0 == t))
                .unwrap_or_else(|| or.into())
        };
        let known = |key: &str| {
            let mut list: Vec<String> = Vec::new();
            for k in words(v, key) {
                if (studies::info(&k).is_some() || k == "volume" || k.starts_with(KEY))
                    && !list.contains(&k)
                {
                    list.push(k);
                }
            }
            list
        };
        Self {
            style: Style::ALL
                .iter()
                .find(|s| s.1 == text(v, "style"))
                .map_or(Style::Candles, |s| s.0),
            log: flag(v, "log"),
            levels: flag_or(v, "levels", true),
            volume: one_of("volume", &VOLUME, &usual.volume),
            volume_box: v.get("volumeBox").and_then(ChartBox::read),
            trade_bar: one_of("tradeBar", &TRADE_BAR, &usual.trade_bar),
            compare: Some(text(v, "compare"))
                .filter(|c| c.len() <= 24 && c.chars().all(|x| x.is_ascii_alphanumeric()))
                .unwrap_or_default(),
            studies: known("studies"),
            hidden: known("hidden"),
            boxes: at(v, "boxes")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(k, _)| studies::info(k).is_some() || k.starts_with(KEY))
                .filter_map(|(k, b)| Some((k.clone(), ChartBox::read(b)?)))
                .collect(),
            settings: v
                .get("settings")
                .filter(|s| s.is_object())
                .cloned()
                .unwrap_or_else(|| json!({})),
            off: words(v, "off")
                .into_iter()
                .filter(|k| KINDS.iter().any(|x| x.0 == k.trim_start_matches('+')))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

pub const USUAL_MARKETS: [&str; 8] = [
    "XAUUSD", "EURUSD", "GBPUSD", "USDJPY", "BTCUSD", "US30", "NAS100", "USOIL",
];

/// One chart: its market, its timeframe and how it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    pub symbol: String,
    pub timeframe: String,
    pub view: View,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            view: View::default(),
        }
    }
}

impl Pane {
    pub fn to_json(&self) -> Value {
        json!({ "symbol": self.symbol, "timeframe": self.timeframe, "view": self.view.to_json() })
    }

    pub fn read(v: &Value) -> Self {
        let usual = Self::default();
        Self {
            symbol: symbol(&text(v, "symbol")).unwrap_or(usual.symbol),
            timeframe: Some(text(v, "timeframe"))
                .filter(|t| TIMEFRAMES.contains(&t.as_str()))
                .unwrap_or(usual.timeframe),
            view: v.get("view").map(View::read).unwrap_or_default(),
        }
    }
}

/// How many charts can be side by side.
pub const MOST_PANES: usize = 4;
/// How many charts can be in windows of their own.
pub const MOST_WINDOWS: usize = 12;

/// A chart in a window of its own. Where it sits is the desktop's to decide:
/// GTK cannot ask or say.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartWindow {
    /// Counted from 1 in each run.
    pub id: u32,
    pub pane: Pane,
    pub size: (i32, i32),
    pub large: bool,
}

fn size(v: Option<&Value>, least: (i64, i64)) -> Option<(i32, i32)> {
    let v: Vec<i64> = v?.as_array()?.iter().filter_map(Value::as_i64).collect();
    match v[..] {
        [w, h] if (least.0..=10_000).contains(&w) && (least.1..=10_000).contains(&h) => {
            Some((w as i32, h as i32))
        }
        _ => None,
    }
}

impl ChartWindow {
    fn to_json(&self) -> Value {
        let mut v = self.pane.to_json();
        v["window"] = json!([self.size.0, self.size.1]);
        v["large"] = json!(self.large);
        v
    }

    fn read(id: usize, v: &Value) -> Self {
        Self {
            id: id as u32 + 1,
            pane: Pane::read(v),
            size: size(v.get("window"), (300, 240)).unwrap_or((900, 640)),
            large: flag(v, "large"),
        }
    }
}

/// The chart as of the last sync with the member's other apps, so that only
/// what changed since is sent.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Synced {
    /// Whose it is; 0 before the first sync.
    pub user: i64,
    pub view: Option<View>,
    pub drawings: BTreeMap<String, Value>,
    pub scripts: Shelf,
}

fn by_market(v: Option<&Value>) -> BTreeMap<String, Value> {
    v.and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(k, d)| (k.clone(), d.clone()))
        .collect()
}

fn scripts_json(all: &[Script]) -> Value {
    all.iter().map(Script::to_json).collect()
}

/// What the app remembers between runs. No password, token or account number.
#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub theme: Theme,
    pub palette: Palette,
    pub page: String,
    /// One to four charts. The first is the one other pages open a market on.
    pub panes: Vec<Pane>,
    pub markets: Vec<String>,
    /// Accounts whose orders skip the question first. Off until turned on.
    pub one_click: Vec<String>,
    pub lots: BTreeMap<String, f64>,
    pub drawings: BTreeMap<String, Value>,
    pub scripts: Shelf,
    /// Views saved on this computer while signed out.
    pub views: Value,
    pub window: (i32, i32),
    /// Charts in windows of their own, which open again next time.
    pub windows: Vec<ChartWindow>,
    pub synced: Synced,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            palette: Palette::Standard,
            page: "/".into(),
            panes: vec![Pane::default()],
            markets: USUAL_MARKETS.map(String::from).into(),
            one_click: Vec::new(),
            lots: BTreeMap::new(),
            drawings: BTreeMap::new(),
            scripts: Shelf::default(),
            views: json!({}),
            window: (1280, 820),
            windows: Vec::new(),
            synced: Synced::default(),
        }
    }
}

fn symbol(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_uppercase();
    ((1..=24).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+-_#".contains(c)))
    .then_some(s)
}

impl AppState {
    pub fn to_json(&self) -> String {
        let v = json!({
            "version": 1,
            "theme": match self.theme { Theme::System => "system", Theme::Dark => "dark", Theme::Light => "light" },
            "palette": match self.palette { Palette::Standard => "standard", Palette::ColourBlind => "colourBlind" },
            "page": self.page,
            "charts": self.panes.iter().map(Pane::to_json).collect::<Vec<_>>(),
            "markets": self.markets, "oneClick": self.one_click, "lots": self.lots, "drawings": self.drawings,
            "scripts": scripts_json(&self.scripts.on), "scriptsOff": scripts_json(&self.scripts.off),
            "views": self.views,
            "window": [self.window.0, self.window.1],
            "chartWindows": self.windows.iter().map(ChartWindow::to_json).collect::<Vec<_>>(),
            "synced": {
                "user": self.synced.user, "view": self.synced.view.as_ref().map(View::to_json), "drawings": self.synced.drawings,
                "scripts": scripts_json(&self.synced.scripts.on), "scriptsOff": scripts_json(&self.synced.scripts.off),
            },
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }

    /// A damaged file is a fresh start; a damaged entry is dropped.
    pub fn read(s: &str, usual: &AppState) -> Self {
        let Ok(v) = serde_json::from_str::<Value>(s) else {
            return usual.clone();
        };
        let markets: Vec<String> = words(&v, "markets")
            .iter()
            .filter_map(|s| symbol(s))
            .take(60)
            .collect();
        Self {
            theme: match text(&v, "theme").as_str() {
                "dark" => Theme::Dark,
                "light" => Theme::Light,
                _ => Theme::System,
            },
            palette: match text(&v, "palette").as_str() {
                "colourBlind" => Palette::ColourBlind,
                "standard" => Palette::Standard,
                _ => usual.palette,
            },
            page: Some(text(&v, "page"))
                .filter(|p| p.starts_with('/'))
                .unwrap_or_else(|| "/".into()),
            panes: Some(
                super::json::list(&v, "charts")
                    .into_iter()
                    .take(MOST_PANES)
                    .map(Pane::read)
                    .collect::<Vec<_>>(),
            )
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| usual.panes.clone()),
            markets: if markets.is_empty() {
                usual.markets.clone()
            } else {
                markets
            },
            one_click: words(&v, "oneClick"),
            lots: v
                .get("lots")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(k, _)| {
                    Some((k.clone(), num_opt(&v["lots"], k).filter(|n| *n > 0.0)?))
                })
                .take(200)
                .collect(),
            drawings: by_market(v.get("drawings")),
            scripts: Shelf::read(&v["scripts"], &v["scriptsOff"]),
            views: Some(v["views"].clone())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({})),
            window: size(v.get("window"), (600, 400)).unwrap_or(usual.window),
            windows: super::json::list(&v, "chartWindows")
                .into_iter()
                .take(MOST_WINDOWS)
                .enumerate()
                .map(|(i, w)| ChartWindow::read(i, w))
                .collect(),
            synced: {
                let s = &v["synced"];
                Synced {
                    user: super::json::int(s, "user"),
                    view: s.get("view").filter(|x| x.is_object()).map(View::read),
                    drawings: by_market(s.get("drawings")),
                    scripts: Shelf::read(&s["scripts"], &s["scriptsOff"]),
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_comes_back_as_it_was_saved() {
        let mut v = View {
            style: Style::HeikinAshi,
            log: true,
            trade_bar: "bottom".into(),
            ..View::default()
        };
        v.study("rsi", true);
        v.study("ema20", true);
        v.hide("ema20", true);
        v.place("rsi", Some(ChartBox::first(0)));
        v.place(
            "volume",
            Some(ChartBox {
                x: 0.1,
                y: 0.1,
                w: 0.5,
                h: 0.2,
            }),
        );
        v.show("grid", false);
        assert!(studies::set(&mut v.settings, "rsi", "period", json!(21)));
        assert_eq!(View::read(&v.to_json()), v);
        assert_eq!(v.drawn(), ["rsi"]);
        v.study("rsi", false);
        assert!(v.boxes.is_empty());
    }

    #[test]
    fn the_range_and_the_noisier_warnings_are_off_until_asked_for() {
        let mut v = View::default();
        assert!(v.shows("grid") && v.shows("warn_shuts") && v.shows("warn_stuck"));
        assert!(OPT_IN.iter().all(|k| !v.shows(k)));
        v.show("range", true);
        assert!(v.shows("range"));
        v.show("range", false);
        assert!(!v.shows("range") && v.off.is_empty());
    }

    #[test]
    fn odd_values_fall_back_one_by_one() {
        let v = View::read(
            &json!({"style": "x", "volume": "y", "studies": ["nope", "rsi", "rsi"], "off": ["grid", "zz"], "boxes": {"rsi": {"x": 5}}, "compare": "a b"}),
        );
        assert_eq!(
            (
                v.style,
                v.volume.as_str(),
                v.studies.len(),
                v.off.len(),
                v.boxes.len()
            ),
            (Style::Candles, "bottom", 1, 1, 0)
        );
        assert!(v.levels && v.compare.is_empty());
    }

    #[test]
    fn one_click_is_off_and_nothing_secret_is_kept() {
        let usual = AppState::default();
        assert!(usual.one_click.is_empty());
        let mut s = usual.clone();
        s.lots.insert("XAUUSD".into(), 0.2);
        s.one_click.push("acct-1".into());
        s.panes.push(Pane {
            symbol: "BTCUSD".into(),
            timeframe: "H1".into(),
            view: View {
                log: true,
                ..View::default()
            },
        });
        s.windows.push(ChartWindow {
            id: 1,
            pane: Pane {
                symbol: "US30".into(),
                ..Pane::default()
            },
            size: (700, 500),
            large: true,
        });
        s.synced = Synced {
            user: 7,
            view: Some(View {
                log: true,
                ..View::default()
            }),
            ..Synced::default()
        };
        s.synced.drawings.insert("XAUUSD".into(), json!([]));
        assert_eq!(AppState::read(&s.to_json(), &usual), s);
        assert_eq!(AppState::read("broken", &usual), usual);
        let odd = AppState::read(
            r#"{"charts":[{"symbol":"../x","timeframe":"M7"}],"window":[1,1],"lots":{"A":-1}}"#,
            &usual,
        );
        assert_eq!(odd, usual);
    }
}
