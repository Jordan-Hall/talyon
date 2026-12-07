//! Waking a phone that is not connected.
//!
//! The stream is the fast path; a push only says "there is a signal, come and
//! get it": the event id, the channel and a one-line summary. The app then
//! opens the stream (or calls `/v1/signals?since=`) for the full event.
//!
//! Two senders, each optional and a no-op when not configured:
//!
//! - **UnifiedPush / Web Push** for Android (RFC 8030 delivery, RFC 8291
//!   encryption, RFC 8292 VAPID). Works with any distributor; production
//!   allows only our own ntfy, gd-push (deploy/push). No Google services.
//! - **APNs** for iOS, token-based (.p8) auth.

pub mod apns;
pub mod jwt;
pub mod webpush;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::store::Device;

/// What a push says. Small on purpose: Web Push allows ~4 KB and APNs is not
/// end-to-end encrypted.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PushNote {
    pub event_id: i64,
    pub channel_id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    /// The signal's TradingView snapshot, as a hub path the app fetches with
    /// its own sign-in (`/v1/signals/<id>/image`). Sent with the signal when
    /// the image is already held; otherwise a second push of kind
    /// `signal_image` for the same `event_id` carries it when it is ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// A price alert (kind `price_alert`): which one, so the app opens the
    /// chart at its market, and the sound the member chose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alert: Option<AlertPush>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AlertPush {
    pub id: String,
    pub symbol: String,
    pub trigger_id: String,
    pub sound: String,
}

impl PushNote {
    /// What a later push replaces this one by (APNs `apns-collapse-id`, Web
    /// Push `Topic`): a signal and its image share one; a live-call reminder
    /// has its own, so it never replaces a signal with the same number.
    pub fn collapse_id(&self) -> String {
        match self.kind.as_str() {
            "live_call" => format!("live-call-{}", self.event_id),
            // Hub events (meetups.rs): their own numbers, one slot per kind.
            k if k.starts_with("event_") => format!("{}-{}", k.replace('_', "-"), self.event_id),
            // Its own id per firing: an alert never replaces a signal.
            "price_alert" => {
                let key = self
                    .alert
                    .as_ref()
                    .map(|a| a.trigger_id.as_str())
                    .unwrap_or(&self.body);
                let hash = crate::auth::sha256(key.as_bytes());
                format!(
                    "alert-{}",
                    hash[..12]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                )
            }
            _ => format!("signal-{}", self.event_id),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PushResult {
    Sent,
    /// The address is dead (unsubscribed, app removed): forget the device.
    Gone,
    /// This kind of device has no sender configured.
    NotConfigured,
    /// Not sent, for a permanent reason (bad request, forbidden): not retried.
    Failed(String),
    /// Not sent, for a passing reason (network error, 5xx, 429): worth one retry.
    Transient(String),
}

#[async_trait]
pub trait Pusher: Send + Sync {
    async fn push(&self, device: &Device, note: &PushNote) -> PushResult;
}

/// How long a transiently failed push waits before its one retry.
pub const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

/// Push once; if that fails for a passing reason, wait `delay` and push once
/// more. Any other result (sent, gone, permanent failure) is final.
pub async fn push_retrying(
    pusher: &dyn Pusher,
    device: &Device,
    note: &PushNote,
    delay: std::time::Duration,
) -> PushResult {
    match pusher.push(device, note).await {
        PushResult::Transient(first) => {
            tokio::time::sleep(delay).await;
            match pusher.push(device, note).await {
                PushResult::Transient(e) => {
                    PushResult::Failed(format!("{e} (retried after: {first})"))
                }
                other => other,
            }
        }
        other => other,
    }
}

/// One HTTP POST. Behind a trait so the senders are tested without a network
/// (and without HTTP/2, which APNs requires and a test server would not speak).
#[async_trait]
pub trait HttpPost: Send + Sync {
    async fn post(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Result<(u16, String), String>;
}

pub struct ReqwestPost(pub reqwest::Client);

impl ReqwestPost {
    pub fn new() -> Self {
        Self(
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                // A push endpoint that redirects is not followed: the
                // allowlist checked the URL we were given, not another one.
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("http client"),
        )
    }
}

impl Default for ReqwestPost {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl HttpPost for ReqwestPost {
    async fn post(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Result<(u16, String), String> {
        let mut req = self.0.post(url).body(body);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("request failed: {}", e.without_url()))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        Ok((status, text.chars().take(512).collect()))
    }
}

/// Routes a device to its sender. Web Push is one sender for every tenant
/// (the subscription is per device); APNs is one per tenant, because each
/// brand's iOS app has its own bundle id.
pub struct Dispatcher {
    pub webpush: Option<webpush::WebPush>,
    pub apns: std::collections::HashMap<String, apns::Apns>,
}

#[async_trait]
impl Pusher for Dispatcher {
    async fn push(&self, device: &Device, note: &PushNote) -> PushResult {
        match device.kind.as_str() {
            "webpush" => match &self.webpush {
                Some(w) => w.send(device, note).await,
                None => PushResult::NotConfigured,
            },
            "apns" => match self.apns.get(&device.tenant_id) {
                Some(a) => a.send(device, note).await,
                None => PushResult::NotConfigured,
            },
            _ => PushResult::NotConfigured,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Answers from a script, one result per call, counting the calls.
    struct Scripted(Mutex<Vec<PushResult>>, Mutex<usize>);

    #[async_trait]
    impl Pusher for Scripted {
        async fn push(&self, _: &Device, _: &PushNote) -> PushResult {
            *self.1.lock().unwrap() += 1;
            self.0.lock().unwrap().remove(0)
        }
    }

    async fn run(script: Vec<PushResult>) -> (PushResult, usize) {
        let p = Scripted(Mutex::new(script), Mutex::new(0));
        let device = Device {
            id: 1,
            tenant_id: "t".into(),
            user_id: 1,
            kind: "webpush".into(),
            address: "a".into(),
            p256dh: String::new(),
            auth: String::new(),
            created_ms: 0,
        };
        let note = PushNote {
            event_id: 1,
            channel_id: 0,
            kind: "call".into(),
            title: String::new(),
            body: String::new(),
            image_url: None,
            alert: None,
        };
        let r = push_retrying(&p, &device, &note, Duration::from_millis(5)).await;
        let calls = *p.1.lock().unwrap();
        (r, calls)
    }

    #[tokio::test]
    async fn a_transient_failure_is_retried_once_and_only_once() {
        let (r, calls) = run(vec![PushResult::Transient("503".into()), PushResult::Sent]).await;
        assert_eq!((r, calls), (PushResult::Sent, 2));
        let (r, calls) = run(vec![
            PushResult::Transient("503".into()),
            PushResult::Transient("503".into()),
            PushResult::Sent,
        ])
        .await;
        assert!(matches!(r, PushResult::Failed(_)));
        assert_eq!(calls, 2, "never a third try");
    }

    #[tokio::test]
    async fn gone_and_permanent_failures_are_not_retried() {
        assert_eq!(run(vec![PushResult::Gone]).await, (PushResult::Gone, 1));
        assert_eq!(
            run(vec![PushResult::Failed("403".into())]).await,
            (PushResult::Failed("403".into()), 1)
        );
        assert_eq!(run(vec![PushResult::Sent]).await, (PushResult::Sent, 1));
    }

    #[test]
    fn a_live_call_reminder_never_replaces_a_signal_with_its_number() {
        let note = |kind: &str| PushNote {
            event_id: 9,
            channel_id: 0,
            kind: kind.into(),
            title: String::new(),
            body: String::new(),
            image_url: None,
            alert: None,
        };
        assert_eq!(note("call").collapse_id(), "signal-9");
        assert_eq!(note("signal_image").collapse_id(), "signal-9");
        assert_eq!(note("live_call").collapse_id(), "live-call-9");
        assert_eq!(note("event_reminder").collapse_id(), "event-reminder-9");
        assert_eq!(note("event_booking").collapse_id(), "event-booking-9");
    }
}

/// Test double shared by the unit and integration tests.
pub mod testing {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct RecordingPost {
        pub calls: Mutex<Vec<(String, Vec<(String, String)>, Vec<u8>)>>,
        pub reply: Mutex<Option<(u16, String)>>,
    }

    #[async_trait]
    impl HttpPost for RecordingPost {
        async fn post(
            &self,
            url: &str,
            headers: Vec<(String, String)>,
            body: Vec<u8>,
        ) -> Result<(u16, String), String> {
            self.calls
                .lock()
                .unwrap()
                .push((url.to_string(), headers, body));
            Ok(self
                .reply
                .lock()
                .unwrap()
                .clone()
                .unwrap_or((201, String::new())))
        }
    }

    impl RecordingPost {
        pub fn header(&self, call: usize, name: &str) -> Option<String> {
            self.calls.lock().unwrap()[call]
                .1
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.clone())
        }
    }

    /// Records every push instead of sending it.
    #[derive(Default)]
    pub struct RecordingPusher {
        pub pushed: Mutex<Vec<(i64, PushNote)>>,
        /// The address of each device pushed, in the same order.
        pub addresses: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Pusher for RecordingPusher {
        async fn push(&self, device: &Device, note: &PushNote) -> PushResult {
            self.pushed
                .lock()
                .unwrap()
                .push((device.user_id, note.clone()));
            self.addresses.lock().unwrap().push(device.address.clone());
            PushResult::Sent
        }
    }
}
