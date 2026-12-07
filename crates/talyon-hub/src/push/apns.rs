//! Apple Push Notification service, token-based auth (a .p8 key).
//!
//! The provider JWT is cached and renewed every 40 minutes: Apple rejects one
//! older than an hour and throttles one minted more often than every 20.

use std::sync::{Arc, Mutex};

use p256::ecdsa::SigningKey;

use super::{HttpPost, PushNote, PushResult, jwt};
use crate::store::Device;

const RENEW_SECS: i64 = 40 * 60;

pub struct Apns {
    key: SigningKey,
    key_id: String,
    team_id: String,
    topic: String,
    base: String,
    http: Arc<dyn HttpPost>,
    token: Mutex<Option<(String, i64)>>,
}

impl Apns {
    pub fn new(
        key: SigningKey,
        key_id: String,
        team_id: String,
        topic: String,
        sandbox: bool,
        http: Arc<dyn HttpPost>,
    ) -> Self {
        let base = if sandbox {
            "https://api.sandbox.push.apple.com"
        } else {
            "https://api.push.apple.com"
        };
        Self {
            key,
            key_id,
            team_id,
            topic,
            base: base.into(),
            http,
            token: Mutex::new(None),
        }
    }

    fn bearer(&self) -> String {
        let now = jwt::now_secs();
        let mut cached = self.token.lock().unwrap();
        if let Some((t, at)) = cached.as_ref() {
            if now - at < RENEW_SECS {
                return t.clone();
            }
        }
        let t = jwt::es256(
            &self.key,
            &serde_json::json!({"alg": "ES256", "kid": self.key_id}),
            &serde_json::json!({"iss": self.team_id, "iat": now}),
        );
        *cached = Some((t.clone(), now));
        t
    }

    /// A device token is hex; anything else is refused before it reaches a URL.
    pub fn valid_token(token: &str) -> bool {
        (32..=200).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
    }

    pub async fn send(&self, device: &Device, note: &PushNote) -> PushResult {
        if !Self::valid_token(&device.address) {
            return PushResult::Gone;
        }
        let mut payload = serde_json::json!({
            "aps": {
                "alert": {"title": note.title, "body": note.body},
                "sound": "default",
                "thread-id": note.channel_id.to_string(),
                "mutable-content": 1,
            },
            "event_id": note.event_id,
            "channel_id": note.channel_id,
            "kind": note.kind,
        });
        if let Some(url) = &note.image_url {
            payload["image_url"] = url.clone().into();
        }
        // A price alert: its own thread, the member's sound, and which alert
        // so a tap opens the chart at its market.
        if let Some(alert) = &note.alert {
            payload["alert"] = serde_json::json!(alert);
            let aps = payload["aps"].as_object_mut().expect("aps");
            aps.insert("thread-id".into(), "price-alerts".into());
            match alert.sound.as_str() {
                "silent" => {
                    aps.remove("sound");
                }
                "default" => {}
                other => {
                    aps.insert("sound".into(), format!("{other}.caf").into());
                }
            }
        }
        // The image for a signal already announced: shown quietly, not a
        // second buzz for the same call.
        if note.kind == "signal_image" {
            let aps = payload["aps"].as_object_mut().expect("aps");
            aps.remove("sound");
            aps.insert("interruption-level".into(), "passive".into());
        }
        // The same id for a signal and its image follow-up: the second
        // replaces the first on the lock screen instead of alerting twice.
        let headers = vec![
            ("authorization".into(), format!("bearer {}", self.bearer())),
            ("apns-topic".into(), self.topic.clone()),
            ("apns-push-type".into(), "alert".into()),
            ("apns-priority".into(), "10".into()),
            (
                "apns-expiration".into(),
                (jwt::now_secs() + 600).to_string(),
            ),
            ("apns-collapse-id".into(), note.collapse_id()),
            ("content-type".into(), "application/json".into()),
        ];
        let url = format!("{}/3/device/{}", self.base, device.address);
        match self
            .http
            .post(&url, headers, payload.to_string().into_bytes())
            .await
        {
            Ok((200, _)) => PushResult::Sent,
            Ok((410, _)) => PushResult::Gone,
            Ok((400, body))
                if body.contains("BadDeviceToken") || body.contains("DeviceTokenNotForTopic") =>
            {
                PushResult::Gone
            }
            Ok((code @ (429 | 500..=599), body)) => PushResult::Transient(format!(
                "apns answered {code}: {}",
                body.chars().take(120).collect::<String>()
            )),
            Ok((code, body)) => PushResult::Failed(format!(
                "apns answered {code}: {}",
                body.chars().take(120).collect::<String>()
            )),
            Err(e) => PushResult::Transient(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::push::testing::RecordingPost;
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    use p256::ecdsa::signature::Verifier;

    fn device(token: &str) -> Device {
        Device {
            id: 1,
            tenant_id: "talyon".into(),
            user_id: 2,
            kind: "apns".into(),
            address: token.into(),
            p256dh: String::new(),
            auth: String::new(),
            created_ms: 0,
        }
    }

    fn note() -> PushNote {
        PushNote {
            event_id: 9,
            channel_id: -5,
            kind: "call".into(),
            title: "VIP".into(),
            body: "BUY XAUUSD @ 4390".into(),
            image_url: None,
            alert: None,
        }
    }

    #[tokio::test]
    async fn an_image_follow_up_carries_the_url_and_replaces_the_alert() {
        let http = Arc::new(RecordingPost::default());
        *http.reply.lock().unwrap() = Some((200, String::new()));
        let apns = Apns::new(
            SigningKey::random(&mut rand::rngs::OsRng),
            "K".into(),
            "T".into(),
            "t".into(),
            false,
            http.clone(),
        );
        let tok = "c".repeat(64);
        apns.send(&device(&tok), &note()).await;
        let image = PushNote {
            kind: "signal_image".into(),
            image_url: Some("/v1/signals/9/image".into()),
            ..note()
        };
        apns.send(&device(&tok), &image).await;
        let calls = http.calls.lock().unwrap();
        let first: serde_json::Value = serde_json::from_slice(&calls[0].2).unwrap();
        let second: serde_json::Value = serde_json::from_slice(&calls[1].2).unwrap();
        assert!(first.get("image_url").is_none());
        assert_eq!(first["aps"]["sound"], "default");
        assert!(
            second["aps"].get("sound").is_none(),
            "the follow-up does not sound again"
        );
        assert_eq!(second["aps"]["interruption-level"], "passive");
        assert_eq!(
            (second["kind"].as_str(), second["image_url"].as_str()),
            (Some("signal_image"), Some("/v1/signals/9/image"))
        );
        assert_eq!(http_header(&calls[0].1, "apns-collapse-id"), "signal-9");
        assert_eq!(http_header(&calls[1].1, "apns-collapse-id"), "signal-9");
    }

    #[tokio::test]
    async fn sends_a_signed_alert_and_reuses_the_token() {
        let http = Arc::new(RecordingPost::default());
        *http.reply.lock().unwrap() = Some((200, String::new()));
        let key = SigningKey::random(&mut rand::rngs::OsRng);
        let apns = Apns::new(
            key.clone(),
            "KEY1234567".into(),
            "TEAM123456".into(),
            "com.golddesk.ios".into(),
            true,
            http.clone(),
        );
        let tok = "a".repeat(64);
        assert_eq!(apns.send(&device(&tok), &note()).await, PushResult::Sent);
        assert_eq!(apns.send(&device(&tok), &note()).await, PushResult::Sent);
        let calls = http.calls.lock().unwrap();
        assert_eq!(
            calls[0].0,
            format!("https://api.sandbox.push.apple.com/3/device/{tok}")
        );
        let bearer = http_header(&calls[0].1, "authorization");
        assert_eq!(
            bearer,
            http_header(&calls[1].1, "authorization"),
            "cached, not minted per send"
        );
        let jwt = bearer.strip_prefix("bearer ").unwrap();
        let (input, sig) = jwt.rsplit_once('.').unwrap();
        let header: serde_json::Value =
            serde_json::from_slice(&B64.decode(input.split('.').next().unwrap()).unwrap()).unwrap();
        assert_eq!(header["kid"], "KEY1234567");
        let sig = p256::ecdsa::Signature::from_slice(&B64.decode(sig).unwrap()).unwrap();
        p256::ecdsa::VerifyingKey::from(&key)
            .verify(input.as_bytes(), &sig)
            .unwrap();
        assert_eq!(http_header(&calls[0].1, "apns-topic"), "com.golddesk.ios");
        let body: serde_json::Value = serde_json::from_slice(&calls[0].2).unwrap();
        assert_eq!(body["event_id"], 9);
    }

    #[tokio::test]
    async fn a_dead_token_is_reported_gone_and_a_bad_one_never_sent() {
        let http = Arc::new(RecordingPost::default());
        *http.reply.lock().unwrap() = Some((400, "{\"reason\":\"BadDeviceToken\"}".into()));
        let apns = Apns::new(
            SigningKey::random(&mut rand::rngs::OsRng),
            "K".into(),
            "T".into(),
            "t".into(),
            false,
            http.clone(),
        );
        assert_eq!(
            apns.send(&device(&"b".repeat(64)), &note()).await,
            PushResult::Gone
        );
        assert_eq!(
            apns.send(&device("../../etc"), &note()).await,
            PushResult::Gone
        );
        assert_eq!(http.calls.lock().unwrap().len(), 1);
    }

    fn http_header(h: &[(String, String)], name: &str) -> String {
        h.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
}
