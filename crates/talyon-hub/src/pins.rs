//! Each Telegram channel's pinned posts: the "how to take the trade" rules a
//! channel pins (pinned-rules plan, now in git history).
//!
//! The watcher sends a channel's whole pinned set; it replaces what the hub
//! held, so a post that was unpinned goes. The hub stores the text as posted
//! and reads it with gd-core's `signals::pinned` each time it is served, so a
//! better reader applies without the watcher sending again.
//!
//! A post inside a forum topic belongs to that topic's channel; a post pinned
//! for the whole group belongs to the group and is shown under each topic
//! after the topic's own.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use talyon_core::signals::{pinned, topics};

use crate::storage::{Connection, params, q};

/// Most pins kept for one channel.
pub const MAX_PINS: usize = 50;
/// Longest pin text kept, in bytes.
pub const MAX_TEXT: usize = 16 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct PinIn {
    pub message_id: i64,
    #[serde(default)]
    pub topic_id: Option<i64>,
    #[serde(default)]
    pub topic: Option<String>,
    pub text: String,
    #[serde(default)]
    pub at_ms: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PinsIn {
    pub channel_id: i64,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub pins: Vec<PinIn>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pin {
    pub message_id: i64,
    pub at_ms: i64,
    pub text: String,
    #[serde(skip)]
    pub channel_key: i64,
}

/// Replaces the channel's pinned set with `input.pins`. Returns how many
/// were stored: empty texts, repeats and anything past [`MAX_PINS`] are
/// dropped, texts past [`MAX_TEXT`] too.
pub fn replace(c: &Connection, input: &PinsIn, now_ms: i64) -> crate::storage::Result<usize> {
    let parent = topics::parent_of(input.channel_id);
    let mut seen = std::collections::HashSet::new();
    let keep: Vec<&PinIn> = input
        .pins
        .iter()
        .filter(|p| p.message_id > 0 && !p.text.trim().is_empty() && p.text.len() <= MAX_TEXT)
        .filter(|p| seen.insert(p.message_id))
        .take(MAX_PINS)
        .collect();
    c.execute(
        q(
            "DELETE FROM channel_pins WHERE parent_id = ?1",
            "DELETE channel_pins WHERE parent_id = $p1",
        ),
        params![parent],
    )?;
    for p in &keep {
        let key = topics::channel_key(parent, p.topic_id);
        c.execute(
            q(
                "INSERT INTO channel_pins (parent_id, message_id, channel_key, text, at_ms, seen_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                "CREATE channel_pins SET parent_id = $p1, message_id = $p2, channel_key = $p3, text = $p4, at_ms = $p5, seen_ms = $p6",
            ),
            params![parent, p.message_id, key, p.text.as_str(), p.at_ms, now_ms],
        )?;
    }
    Ok(keep.len())
}

/// Every stored pin, by Telegram channel, newest first within each.
pub fn all(c: &Connection) -> crate::storage::Result<HashMap<i64, Vec<Pin>>> {
    let mut st = c.prepare(q(
        "SELECT parent_id, message_id, channel_key, text, at_ms FROM channel_pins ORDER BY at_ms DESC, message_id DESC",
        "SELECT VALUE [parent_id, message_id, channel_key, text, at_ms] FROM channel_pins ORDER BY at_ms DESC, message_id DESC",
    ))?;
    let rows = st.query_map(params![], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            Pin {
                message_id: r.get(1)?,
                channel_key: r.get(2)?,
                text: r.get(3)?,
                at_ms: r.get(4)?,
            },
        ))
    })?;
    let mut out: HashMap<i64, Vec<Pin>> = HashMap::new();
    for row in rows {
        let (parent, pin) = row?;
        out.entry(parent).or_default().push(pin);
    }
    Ok(out)
}

/// What `/v1/me/channels` shows for hub channel `id`: its own pins, then the
/// group's when `id` is a forum topic, read by gd-core. `null` with none.
pub fn served(all: &HashMap<i64, Vec<Pin>>, id: i64) -> Value {
    let parent = topics::parent_of(id);
    let Some(held) = all.get(&parent) else {
        return Value::Null;
    };
    let own = held
        .iter()
        .filter(|p| p.channel_key == id)
        .map(|p| (p, false));
    let group = held
        .iter()
        .filter(|p| id != parent && p.channel_key == parent)
        .map(|p| (p, true));
    let posts: Vec<(&Pin, bool)> = own.chain(group).collect();
    if posts.is_empty() {
        return Value::Null;
    }
    let texts: Vec<&str> = posts.iter().map(|(p, _)| p.text.as_str()).collect();
    let read = pinned::read(&texts);
    json!({
        "posts": posts.iter().map(|(p, g)| json!({"message_id": p.message_id, "at_ms": p.at_ms, "text": p.text, "from_group": g})).collect::<Vec<_>>(),
        "summary": read.summary,
        "lines": read.lines,
        "unread": read.unread,
        "symbols": read.symbols,
        "default_symbol": read.default_symbol,
        "rules": read.rules,
        "stop_pips": read.stop_pips,
        "target_pips": read.target_pips,
        "lot_size": read.lot_size,
        "risk_pct": read.risk_pct,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: i64 = -1001000000001;
    const NOW: i64 = 1_795_400_000_000;

    fn pin(id: i64, topic: Option<i64>, text: &str) -> PinIn {
        PinIn {
            message_id: id,
            topic_id: topic,
            topic: None,
            text: text.into(),
            at_ms: NOW - id,
        }
    }

    #[test]
    fn a_topic_shows_its_own_pins_then_the_groups() {
        let c = crate::db::open_in_memory().unwrap();
        let input = PinsIn {
            channel_id: GROUP,
            channel: "ALPHA FORUM".into(),
            pins: vec![
                pin(
                    8654,
                    Some(7401),
                    "CEDAR ROOM\nStop loss 100 pips, take profit 100 pips. No layering.",
                ),
                pin(12, None, "Welcome. Trades gold."),
                pin(13, Some(1), "General pin"),
            ],
        };
        assert_eq!(replace(&c, &input, NOW).unwrap(), 3);
        let all = all(&c).unwrap();
        let topic = topics::channel_key(GROUP, Some(7401));
        let v = served(&all, topic);
        let posts = v["posts"].as_array().unwrap();
        assert_eq!(posts.len(), 3);
        assert_eq!(
            (
                posts[0]["message_id"].as_i64(),
                posts[0]["from_group"].as_bool()
            ),
            (Some(8654), Some(false))
        );
        assert!(posts[1..].iter().all(|p| p["from_group"] == true));
        assert_eq!(v["stop_pips"], 100.0);
        // The group's own channel shows the group pins, General's included, as its own.
        let g = served(&all, GROUP);
        assert_eq!(g["posts"].as_array().unwrap().len(), 2);
        assert!(
            g["posts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["from_group"] == false)
        );
        // A channel with nothing pinned shows nothing.
        assert!(served(&all, -1001).is_null());
    }

    #[test]
    fn a_new_set_replaces_the_old_and_bad_pins_are_dropped() {
        let c = crate::db::open_in_memory().unwrap();
        let first = PinsIn {
            channel_id: GROUP,
            channel: String::new(),
            pins: vec![pin(1, None, "old"), pin(2, None, "kept")],
        };
        replace(&c, &first, NOW).unwrap();
        let long = "x".repeat(MAX_TEXT + 1);
        let second = PinsIn {
            channel_id: GROUP,
            channel: String::new(),
            pins: vec![
                pin(2, None, "kept"),
                pin(2, None, "again"),
                pin(3, None, "  "),
                pin(4, None, &long),
                pin(0, None, "no id"),
            ],
        };
        assert_eq!(replace(&c, &second, NOW).unwrap(), 1);
        let all = all(&c).unwrap();
        let held: Vec<i64> = all[&GROUP].iter().map(|p| p.message_id).collect();
        assert_eq!(held, vec![2]);
        // Sent under a topic's own id, the set still belongs to the group.
        let topic = topics::channel_key(GROUP, Some(7401));
        replace(
            &c,
            &PinsIn {
                channel_id: topic,
                channel: String::new(),
                pins: vec![],
            },
            NOW,
        )
        .unwrap();
        assert!(all_is_empty(&c));
        let many: Vec<PinIn> = (1..=MAX_PINS as i64 + 5)
            .map(|i| pin(i, None, "rule"))
            .collect();
        assert_eq!(
            replace(
                &c,
                &PinsIn {
                    channel_id: GROUP,
                    channel: String::new(),
                    pins: many
                },
                NOW
            )
            .unwrap(),
            MAX_PINS
        );
    }

    fn all_is_empty(c: &Connection) -> bool {
        all(c).unwrap().is_empty()
    }
}
