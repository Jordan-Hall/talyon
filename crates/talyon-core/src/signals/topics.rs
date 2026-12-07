//! Forum topics as channels of their own.
//!
//! A Telegram forum group (SIGNAL FORUM) is one chat with a topic per trader.
//! Each topic is listed, chosen and set up as its own channel: its own mode,
//! its own reader settings, its own offer. Everything else keys a channel by
//! one i64, so a topic gets a key of its own made from the group's id and the
//! topic's id, and the key reads back to both.
//!
//! A supergroup's id is `-(10^12 + n)`. A topic's key is
//! `-(10^15 + t * 10^10 + n)`: always under -10^15, so it is never a real
//! chat id, and under 2^53, so a browser holds it exactly. General (topic 1)
//! and posts outside any topic stay on the group's own id: the group's row is
//! the General entry, and a channel with no topics is read as it always was.

/// Where topic keys start.
const BASE: i64 = 1_000_000_000_000_000;
/// The topic id's place in a key.
const TOPIC: i64 = 10_000_000_000;
/// A supergroup's ids are -(SUPERGROUP + n).
const SUPERGROUP: i64 = 1_000_000_000_000;
/// The largest topic id a key holds: keys stay under 2^53.
pub const MAX_TOPIC: i64 = 799_999;
/// Telegram's General topic.
pub const GENERAL: i64 = 1;

/// The channel key for a post in `topic_id` of `channel_id`: the group's own
/// id for General, no topic, a chat that is not a supergroup, or a topic id
/// out of range; the topic's key otherwise. A key passes through unchanged.
pub fn channel_key(channel_id: i64, topic_id: Option<i64>) -> i64 {
    if is_topic_key(channel_id) {
        return channel_id;
    }
    let Some(t) = topic_id else { return channel_id };
    if !(2..=MAX_TOPIC).contains(&t) {
        return channel_id;
    }
    let n = -channel_id - SUPERGROUP;
    if !(0..TOPIC).contains(&n) {
        return channel_id;
    }
    -(BASE + t * TOPIC + n)
}

/// Whether `id` is a topic's key rather than a chat's id.
pub fn is_topic_key(id: i64) -> bool {
    let m = id.checked_neg().unwrap_or(0);
    m >= BASE + 2 * TOPIC && m < BASE + (MAX_TOPIC + 1) * TOPIC
}

/// The group and topic a key stands for; a chat's own id is itself, no topic.
pub fn split(id: i64) -> (i64, Option<i64>) {
    if !is_topic_key(id) {
        return (id, None);
    }
    let rest = -id - BASE;
    let (t, n) = (rest / TOPIC, rest % TOPIC);
    (-(SUPERGROUP + n), Some(t))
}

/// The chat a key belongs to: the group for a topic, the id itself otherwise.
pub fn parent_of(id: i64) -> i64 {
    split(id).0
}

/// A topic's name as lists show it: "ONYX — SIGNAL FORUM", or
/// "Topic 6 — SIGNAL FORUM" until its title is known.
pub fn topic_name(title: Option<&str>, topic_id: i64, parent: &str) -> String {
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    let head = match title {
        Some(t) => t.to_string(),
        None => format!("Topic {topic_id}"),
    };
    let parent = parent.trim();
    if parent.is_empty() {
        head
    } else {
        format!("{head} — {parent}")
    }
}

/// The group's row once its topics are channels of their own: General.
pub fn general_name(parent: &str) -> String {
    topic_name(Some("General"), GENERAL, parent)
}

/// Whether `name` is still the placeholder `topic_name` gives before a title.
pub fn is_placeholder_name(name: &str, topic_id: i64) -> bool {
    let head = format!("Topic {topic_id}");
    name == head || name.starts_with(&format!("{head} — "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORUM: i64 = -1001000000001;

    #[test]
    fn a_topic_key_reads_back_to_its_group_and_topic() {
        for t in [2, 5, 6, 8, 1301, 5301, 5302, MAX_TOPIC] {
            let k = channel_key(FORUM, Some(t));
            assert_ne!(k, FORUM);
            assert!(is_topic_key(k), "{k}");
            assert_eq!(split(k), (FORUM, Some(t)));
            assert_eq!(parent_of(k), FORUM);
            assert!(
                k.unsigned_abs() < (1u64 << 53),
                "a browser holds {k} exactly"
            );
        }
        assert_eq!(channel_key(FORUM, Some(19)), -1_000_191_000_000_001);
    }

    #[test]
    fn general_no_topic_and_plain_chats_keep_their_own_id() {
        assert_eq!(channel_key(FORUM, None), FORUM);
        assert_eq!(channel_key(FORUM, Some(GENERAL)), FORUM);
        assert_eq!(channel_key(FORUM, Some(0)), FORUM);
        assert_eq!(channel_key(FORUM, Some(MAX_TOPIC + 1)), FORUM);
        // A basic group or a user id is not a supergroup: no topic key.
        assert_eq!(channel_key(-4_000_123, Some(19)), -4_000_123);
        assert_eq!(channel_key(777, Some(19)), 777);
        for id in [
            FORUM,
            -1001234567890,
            -4_000_123,
            777,
            0,
            i64::MIN,
            -2_000_000_000_100,
        ] {
            assert!(!is_topic_key(id));
            assert_eq!(split(id), (id, None));
        }
    }

    #[test]
    fn a_key_passes_through_unchanged() {
        let k = channel_key(FORUM, Some(19));
        assert_eq!(channel_key(k, Some(19)), k);
        assert_eq!(channel_key(k, None), k);
        assert_eq!(channel_key(k, Some(9)), k);
    }

    #[test]
    fn topics_are_named_after_their_title_and_group() {
        assert_eq!(
            topic_name(Some("ONYX"), 6, "SIGNAL FORUM"),
            "ONYX — SIGNAL FORUM"
        );
        assert_eq!(
            topic_name(Some("  "), 6, "SIGNAL FORUM"),
            "Topic 6 — SIGNAL FORUM"
        );
        assert_eq!(topic_name(None, 6, ""), "Topic 6");
        assert_eq!(general_name("SIGNAL FORUM"), "General — SIGNAL FORUM");
        assert!(is_placeholder_name("Topic 6 — SIGNAL FORUM", 6));
        assert!(!is_placeholder_name("ONYX — SIGNAL FORUM", 6));
        assert!(!is_placeholder_name("Topic 60 — SIGNAL FORUM", 6));
    }
}
