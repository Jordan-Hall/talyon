//! Drawings members share through the hub (/v1/charts), and how this app's
//! own drawings become one.

use serde_json::{json, Value};

use super::clock;
use super::colours::is_colour;
use super::drawings::{one_line, Drawing, Kind};
use super::json::{flag, int, num_opt, text};
use super::money::plain;

pub const USUAL: &str = "#d9a441";
pub const AUDIENCES: [(&str, &str); 3] = [
    ("private", "Only me"),
    ("brand", "Brand members"),
    ("followers", "My followers"),
];

pub fn audience(key: &str) -> String {
    AUDIENCES
        .iter()
        .find(|a| a.0 == key)
        .map_or(key, |a| a.1)
        .into()
}

fn shape(key: &str) -> String {
    match key {
        "hline" => "Line at a price",
        "hray" => "Line at a price, from a time on",
        "trend_line" => "Trend line",
        "ray" => "Trend line that carries on",
        "rect" => "Zone",
        "text" => "Words",
        _ => return super::json::capital(&key.replace('_', " ")),
    }
    .into()
}

fn points(shared: &Value) -> Vec<(i64, f64)> {
    shared["points"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p.get(0)?.as_f64()? as i64, p.get(1)?.as_f64()?)))
        .collect()
}

/// A shared drawing as this chart draws it, with what its owner wrote on it.
pub fn read(shared: &Value) -> Option<Drawing> {
    let (at, shape) = (points(shared), text(shared, "shape"));
    let kind = match shape.as_str() {
        "hline" | "hray" => Kind::Horizontal,
        "trend_line" | "ray" => Kind::Trend,
        "rect" => Kind::Rectangle,
        "text" => Kind::Text,
        _ => return None,
    };
    let a = *at.first()?;
    let mut b = if kind.one_point() { a } else { *at.get(1)? };
    if shape == "ray" && b.0 != a.0 {
        // It has no end: carried on in the direction it was drawn, as far as
        // its price stays above zero.
        const FAR: i64 = 20;
        let end = (
            a.0.saturating_add((b.0 - a.0).saturating_mul(FAR)),
            a.1 + (b.1 - a.1) * FAR as f64,
        );
        if end.1 > 0.0 {
            b = end;
        }
    }
    let colour = text(shared, "colour");
    let d = Drawing {
        id: text(shared, "id"),
        kind,
        t1: a.0,
        p1: a.1,
        t2: b.0,
        p2: b.1,
        colour: if is_colour(&colour) {
            colour
        } else {
            String::new()
        },
        width: num_opt(shared, "width")
            .unwrap_or(1.0)
            .round()
            .clamp(1.0, 6.0) as i64,
        words: one_line(&text(shared, "text")),
    };
    (d.sound() && at.iter().all(|p| p.1 > 0.0)).then_some(d)
}

/// Whether a drawing belongs on this timeframe: one with none of its own is on them all.
pub fn on(shared: &Value, timeframe: &str) -> bool {
    let t = text(shared, "timeframe");
    t.is_empty() || t.eq_ignore_ascii_case(timeframe)
}

/// What to send to share a drawing. None for a kind that cannot be shared.
pub fn body(d: &Drawing, label: &str, timeframe: &str) -> Option<Value> {
    let (a, b) = (json!([d.t1, d.p1]), json!([d.t2, d.p2]));
    let (shape, points) = match d.kind {
        Kind::Horizontal => ("hline", json!([a])),
        Kind::Trend => ("trend_line", json!([a, b])),
        Kind::Rectangle => ("rect", json!([a, b])),
        Kind::Text if !d.words.is_empty() => ("text", json!([a])),
        Kind::Text | Kind::Fibonacci => return None,
    };
    Some(json!({
        "shape": shape, "points": points, "text": if label.is_empty() { &d.words } else { label }, "colour": if is_colour(&d.colour) { &d.colour } else { USUAL },
        "width": d.width.clamp(1, 10), "alert": false, "timeframe": timeframe,
    }))
}

pub fn can_alert(shared: &Value) -> bool {
    !matches!(text(shared, "shape").as_str(), "rect" | "text")
}

/// The same shared drawing with other words, colour, width, timeframe or alert.
pub fn edited(
    shared: &Value,
    label: &str,
    colour: &str,
    width: f64,
    timeframe: &str,
    alert: bool,
) -> Value {
    json!({
        "shape": shared["shape"], "points": shared["points"], "text": label.trim(), "colour": colour.trim().to_lowercase(), "width": width,
        "alert": alert && can_alert(shared), "timeframe": timeframe,
    })
}

/// Why this cannot be sent.
pub fn problem(body: &Value) -> Option<String> {
    let words = body["text"].as_str().unwrap_or_default();
    if words.chars().count() > 200 || words.chars().any(char::is_control) {
        return Some("Use a plain label of at most 200 characters.".into());
    }
    if !is_colour(&text(body, "colour")) {
        return Some("Write the colour as # and six figures, such as #d9a441.".into());
    }
    if !num_opt(body, "width").is_some_and(|w| (0.5..=10.0).contains(&w)) {
        return Some("Line width must be between 0.5 and 10.".into());
    }
    let at = points(body);
    let good = !at.is_empty()
        && at
            .iter()
            .all(|p| (946_684_800..=4_102_444_800).contains(&p.0) && p.1 > 0.0 && p.1 < 1e9);
    (!good).then(|| "Use a price above zero and a time after the year 2000.".into())
}

/// What a drawing says, and what it is.
pub fn name(shared: &Value) -> String {
    let (words, shape) = (text(shared, "text"), shape(&text(shared, "shape")));
    if words.is_empty() {
        shape
    } else {
        format!("{words} ({})", shape.to_lowercase())
    }
}

/// Where a shared drawing is, in a line of words. `local` is this computer's clock.
pub fn words(shared: &Value, local: impl Fn(i64) -> i64) -> String {
    let level = text(shared, "shape") == "hline";
    let price = |p: f64| plain((p * 1e5).round() / 1e5);
    points(shared)
        .into_iter()
        .map(|(t, p)| {
            if level {
                format!("at {}", price(p))
            } else {
                format!("{} at {}", clock::full(local(t)), price(p))
            }
        })
        .collect::<Vec<_>>()
        .join(" to ")
}

pub fn owner(chart: &Value) -> i64 {
    int(&chart["owner"], "id")
}

/// The charts that match a choice and what was typed.
pub fn found<'a>(all: &'a [Value], me: i64, scope: &str, typed: &str) -> Vec<&'a Value> {
    let typed = typed.trim().to_lowercase();
    all.iter()
        .filter(|c| match scope {
            "mine" => owner(c) == me,
            "copied" => flag(c, "copying") && owner(c) != me,
            _ => true,
        })
        .filter(|c| {
            format!(
                "{} {} {}",
                text(c, "symbol"),
                text(c, "timeframe"),
                text(&c["owner"], "name")
            )
            .to_lowercase()
            .contains(&typed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(shape: &str, points: Value) -> Value {
        json!({"id": "x", "shape": shape, "points": points, "colour": "#d9a441", "width": 1})
    }

    #[test]
    fn a_ray_carries_on_but_never_below_zero() {
        let end = |p: f64| {
            read(&shared(
                "ray",
                json!([[1_700_000_000, 10], [1_700_000_060, p]]),
            ))
            .unwrap()
            .t2
        };
        assert_eq!(
            (end(10.1), end(9.0)),
            (1_700_000_000 + 20 * 60, 1_700_000_060)
        );
    }

    #[test]
    fn words_are_drawn_and_broken_shapes_are_not() {
        let mut words = shared("text", json!([[1_700_000_000, 10]]));
        assert!(read(&words).is_none());
        words["text"] = json!("Weekly\nhigh");
        let d = read(&words).unwrap();
        assert_eq!(
            (d.kind, d.words.as_str(), d.t1, d.p1),
            (Kind::Text, "Weekly high", 1_700_000_000, 10.0)
        );
        let sent = body(&d, "", "").unwrap();
        assert_eq!(
            (
                text(&sent, "shape"),
                sent["points"].as_array().unwrap().len(),
                problem(&sent)
            ),
            ("text".into(), 1, None)
        );
        let mut line = shared("hline", json!([[1_700_000_000, 10]]));
        line["text"] = json!("Day low");
        assert_eq!(
            (name(&line), name(&sent)),
            (
                "Day low (line at a price)".into(),
                "Weekly high (words)".into()
            )
        );
        assert_eq!(super::words(&line, |t| t), "at 10");
        for bad in [
            shared("trend_line", json!([[1_700_000_000, 10]])),
            shared("hline", json!([[1, -1]])),
            shared("cloud", json!([[1, 1]])),
            Value::Null,
        ] {
            assert!(read(&bad).is_none());
        }
    }

    #[test]
    fn what_is_shared_reads_back_the_same() {
        let mine = Drawing {
            colour: "#38bdf8".into(),
            width: 2,
            t2: 1_700_003_600,
            p2: 1.2,
            ..Drawing::new(Kind::Trend, 1_700_000_000, 1.1)
        };
        let sent = body(&mine, "Trend", "M15").unwrap();
        assert_eq!(problem(&sent), None);
        // The label given when it is shared is what the line then says.
        assert_eq!(
            Drawing {
                id: mine.id.clone(),
                ..read(&sent).unwrap()
            },
            Drawing {
                words: "Trend".into(),
                ..mine.clone()
            }
        );
        assert!(body(
            &Drawing {
                kind: Kind::Fibonacci,
                ..mine
            },
            "",
            ""
        )
        .is_none());
    }

    #[test]
    fn a_zone_never_alerts_and_a_wrong_edit_is_said() {
        let at = json!([[1_700_000_000, 10], [1_700_003_600, 12]]);
        assert!(!flag(
            &edited(&shared("rect", at.clone()), "", "#112233", 1.0, "", true),
            "alert"
        ));
        let line = shared("hline", json!([[1_700_000_000, 10]]));
        assert!(flag(&edited(&line, "", "#112233", 1.0, "", true), "alert"));
        assert!(problem(&edited(&line, "", "red", 1.0, "", true))
            .unwrap()
            .contains("colour"));
        assert!(problem(&edited(&line, "", "#112233", 0.0, "", true))
            .unwrap()
            .contains("width"));
    }

    #[test]
    fn a_drawing_with_no_timeframe_is_on_them_all_and_charts_are_found() {
        let mut d = shared("hline", json!([[1, 1]]));
        assert!(on(&d, "H1"));
        d["timeframe"] = json!("M15");
        assert!(!on(&d, "H1") && on(&d, "m15"));
        let all = [
            json!({"symbol": "XAUUSD", "timeframe": "H1", "owner": {"id": 1, "name": "Me"}, "copying": true}),
            json!({"symbol": "US30", "timeframe": "M5", "owner": {"id": 2, "name": "Ada"}, "copying": true}),
        ];
        assert_eq!(
            (
                found(&all, 1, "all", " ada ").len(),
                found(&all, 1, "mine", "").len(),
                found(&all, 1, "copied", "").len(),
                found(&all, 1, "mine", "us30").len()
            ),
            (1, 1, 1, 0)
        );
    }
}
