//! Who is connected right now, and handing an event to their streams.
//!
//! Entitlement is decided before this is called (per event, from the
//! database); this only knows which users have a live stream open, and which
//! session (refresh family) opened each, so signing one session out closes
//! its streams and leaves the user's other devices connected. A user with
//! none is reported back as offline so the caller can push to them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

/// A frame for a stream.
#[derive(Debug, Clone)]
pub enum Frame {
    /// A stored event: its id is the stream's resume point.
    Event(i64, Arc<str>),
    /// A live-only frame (chart markup): always sent, never a resume point
    /// and never replayed, so it cannot move a phone's signal resume id.
    Live(Arc<str>),
    /// An update to an event already sent: its TradingView snapshot image is
    /// ready (`{"type":"signal_image",...}`). Always sent, never a resume
    /// point: the backlog already carries the image on the stored event.
    SignalImage(Arc<str>),
    /// A notice that is not a signal (a live call about to start:
    /// `{"type":"live_call",...}`). Always sent, never a resume point; on SSE
    /// its event name is the first field.
    Notice(&'static str, Arc<str>),
}

/// How far a stream may fall behind before it is closed. The app reconnects
/// with its last id and the backlog fills the gap.
const QUEUE: usize = 256;

#[derive(Default)]
pub struct Fanout {
    pub trading: crate::trading::Sessions,
    next: AtomicU64,
    streams: Mutex<HashMap<i64, Vec<Stream>>>,
}

/// A stream that has not completed a write (or, on a WebSocket, heard from
/// its app) for this long is treated as dead: its phone is pushed to as well.
/// The heartbeat is every 10 s and phones ping every 10-20 s, so a healthy
/// stream is never this quiet. Shorter means a dropped phone gets its push sooner.
pub const STALE_MS: u64 = 30_000;

/// Milliseconds on a clock that only goes forward.
pub fn mono_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// When a stream last proved it is alive, shared with the task that writes it.
#[derive(Clone)]
pub struct Beat(Arc<AtomicU64>);

impl Beat {
    /// Call after a write completes (or the app is heard from).
    pub fn touch(&self) {
        self.0.store(mono_ms(), Ordering::Relaxed);
    }
}

struct Stream {
    id: u64,
    /// The refresh family of the session that opened it.
    family: String,
    tx: mpsc::Sender<Frame>,
    beat: Beat,
}

pub struct Delivery {
    pub delivered: Vec<i64>,
    pub offline: Vec<i64>,
}

impl Fanout {
    pub fn register(&self, user: i64, family: &str) -> (u64, mpsc::Receiver<Frame>) {
        let (id, rx, _) = self.register_beat(user, family);
        (id, rx)
    }

    /// [`register`], also handing back the stream's [`Beat`] for its writer
    /// to touch after each completed write.
    pub fn register_beat(&self, user: i64, family: &str) -> (u64, mpsc::Receiver<Frame>, Beat) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(QUEUE);
        let beat = Beat(Arc::new(AtomicU64::new(mono_ms())));
        self.streams
            .lock()
            .unwrap()
            .entry(user)
            .or_default()
            .push(Stream {
                id,
                family: family.to_string(),
                tx,
                beat: beat.clone(),
            });
        (id, rx, beat)
    }

    pub fn unregister(&self, user: i64, id: u64) {
        let mut streams = self.streams.lock().unwrap();
        if let Some(list) = streams.get_mut(&user) {
            list.retain(|s| s.id != id);
            if list.is_empty() {
                streams.remove(&user);
            }
        }
    }

    /// Close every stream a user has open (disabled, signed out everywhere).
    pub fn disconnect(&self, user: i64) {
        self.trading.disconnect_except(user, None);
        self.streams.lock().unwrap().remove(&user);
    }

    /// Close the streams one session opened (it signed out, or its refresh
    /// token was reused). The user's other sessions stay connected.
    pub fn disconnect_family(&self, user: i64, family: &str) {
        self.trading.disconnect_family(user, family);
        self.retain(user, |s| s.family != family);
    }

    /// Close every stream of a user but those of `keep` (the caller's own
    /// session, after "sign out my other devices"); `None` closes them all.
    pub fn disconnect_except(&self, user: i64, keep: Option<&str>) {
        self.trading.disconnect_except(user, keep);
        match keep {
            Some(keep) => self.retain(user, |s| s.family == keep),
            None => self.disconnect(user),
        }
    }

    fn retain(&self, user: i64, keep: impl Fn(&Stream) -> bool) {
        let mut streams = self.streams.lock().unwrap();
        if let Some(list) = streams.get_mut(&user) {
            // Dropping a sender ends that stream's receiver: it closes.
            list.retain(|s| keep(s));
            if list.is_empty() {
                streams.remove(&user);
            }
        }
    }

    /// Every user with a stream open now.
    pub fn connected_users(&self) -> std::collections::HashSet<i64> {
        self.streams.lock().unwrap().keys().copied().collect()
    }

    pub fn connected(&self, user: i64) -> usize {
        self.streams.lock().unwrap().get(&user).map_or(0, Vec::len)
    }

    pub fn deliver(&self, users: &[i64], frame: Frame) -> Delivery {
        self.deliver_at(users, frame, mono_ms())
    }

    /// [`deliver`] at a given time. A user whose every stream is stale is
    /// still written to (it may recover) but reported offline, so the caller
    /// pushes to them too.
    fn deliver_at(&self, users: &[i64], frame: Frame, now: u64) -> Delivery {
        let mut out = Delivery {
            delivered: Vec::new(),
            offline: Vec::new(),
        };
        let mut streams = self.streams.lock().unwrap();
        for user in users {
            let mut reached = false;
            if let Some(list) = streams.get_mut(user) {
                // A full or closed queue drops that stream; its app resumes.
                list.retain(|s| match s.tx.try_send(frame.clone()) {
                    Ok(()) => {
                        if now.saturating_sub(s.beat.0.load(Ordering::Relaxed)) <= STALE_MS {
                            reached = true;
                        }
                        true
                    }
                    Err(_) => false,
                });
                if list.is_empty() {
                    streams.remove(user);
                }
            }
            if reached {
                out.delivered.push(*user);
            } else {
                out.offline.push(*user);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn delivers_to_connected_and_reports_the_rest_offline() {
        let f = Fanout::default();
        let (_a, mut rx_a) = f.register(1, "fa");
        let (b, rx_b) = f.register(2, "fb");
        drop(rx_b);
        let d = f.deliver(&[1, 2, 3], Frame::Event(7, Arc::from("{}")));
        assert_eq!((d.delivered, d.offline), (vec![1], vec![2, 3]));
        assert!(matches!(rx_a.recv().await.unwrap(), Frame::Event(7, _)));
        f.unregister(2, b);
        assert_eq!(f.connected(2), 0);
    }

    #[tokio::test]
    async fn a_stream_quiet_past_the_limit_is_offline_and_a_fresh_one_is_not() {
        let f = Fanout::default();
        let (_a, _rx_a, beat_a) = f.register_beat(1, "fa");
        let (_b, _rx_b, _beat_b) = f.register_beat(2, "fb");
        let later = mono_ms() + STALE_MS + 5_000;
        let d = f.deliver_at(&[1, 2], Frame::Event(1, Arc::from("{}")), later);
        assert_eq!(
            (d.delivered, d.offline),
            (vec![], vec![1, 2]),
            "both quiet for too long"
        );
        // User 1's writer completes a write: alive again.
        beat_a.touch();
        let d = f.deliver_at(&[1, 2], Frame::Event(2, Arc::from("{}")), mono_ms() + 1_000);
        assert_eq!((d.delivered, d.offline), (vec![1, 2], vec![]));
    }

    #[tokio::test]
    async fn one_fresh_stream_is_enough_to_count_the_phone_as_connected() {
        let f = Fanout::default();
        let (_old, _rx_old, _) = f.register_beat(1, "old");
        let (_new, _rx_new, beat_new) = f.register_beat(1, "new");
        let later = mono_ms() + STALE_MS + 5_000;
        // Pretend the second stream wrote just now, at `later`.
        beat_new.0.store(later, Ordering::Relaxed);
        let d = f.deliver_at(&[1], Frame::Event(3, Arc::from("{}")), later);
        assert_eq!(d.delivered, vec![1]);
    }

    #[tokio::test]
    async fn signing_one_session_out_closes_only_its_streams() {
        let f = Fanout::default();
        let (_, mut phone) = f.register(1, "phone");
        let (_, mut tablet) = f.register(1, "tablet");
        f.disconnect_family(1, "phone");
        assert!(
            phone.recv().await.is_none(),
            "the signed-out session's stream is closed"
        );
        assert_eq!(f.connected(1), 1);
        let d = f.deliver(&[1], Frame::Event(9, Arc::from("{}")));
        assert_eq!(d.delivered, vec![1]);
        assert!(matches!(tablet.recv().await.unwrap(), Frame::Event(9, _)));
        f.disconnect_except(1, Some("elsewhere"));
        assert!(tablet.recv().await.is_none());
        assert_eq!(f.connected(1), 0);
    }
}
