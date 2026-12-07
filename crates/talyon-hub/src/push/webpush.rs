//! UnifiedPush / Web Push: an encrypted POST to the endpoint the phone's
//! distributor gave it.
//!
//! - RFC 8030: the POST, with `TTL` and `Urgency`.
//! - RFC 8291: `aes128gcm` message encryption to the subscription's P-256
//!   key and auth secret, so the distributor (ntfy) never sees the content.
//! - RFC 8292: VAPID, an ES256 JWT naming this hub to the push service.
//!
//! An endpoint is only posted to when its origin is in the configured
//! allowlist: a phone registers the URL, and without the check anyone with a
//! login could point the hub at a service on this machine.

use aes_gcm::Aes128Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use hkdf::Hkdf;
use p256::ecdsa::SigningKey;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use rand::RngCore;
use sha2::Sha256;
use std::sync::Arc;

use super::{HttpPost, PushNote, PushResult, jwt};
use crate::store::Device;

const RECORD_SIZE: u32 = 4096;

/// Encrypt `plaintext` for a subscription (RFC 8291 section 3, one record).
/// `sender` and `salt` are fresh per message; they are parameters so the RFC's
/// example can be reproduced byte for byte.
pub fn encrypt(
    ua_public: &[u8],
    auth: &[u8],
    plaintext: &[u8],
    sender: &SecretKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>, String> {
    let ua = PublicKey::from_sec1_bytes(ua_public)
        .map_err(|_| "subscription key is not a P-256 point")?;
    if auth.len() != 16 {
        return Err("subscription auth secret must be 16 bytes".into());
    }
    if plaintext.len() + 1 + 16 > RECORD_SIZE as usize {
        return Err("push payload too large".into());
    }
    let as_public = sender.public_key().to_encoded_point(false);
    let ua_point = ua.to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(sender.to_nonzero_scalar(), ua.as_affine());

    // IKM = HKDF(auth, ecdh, "WebPush: info" || 0 || ua_public || as_public, 32)
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_point.as_bytes());
    key_info.extend_from_slice(as_public.as_bytes());
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes())
        .expand(&key_info, &mut ikm)
        .map_err(|_| "hkdf")?;

    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| "hkdf")?;
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|_| "hkdf")?;

    // One record, the last: the padding delimiter is 0x02.
    let mut record = plaintext.to_vec();
    record.push(0x02);
    let sealed = Aes128Gcm::new_from_slice(&cek)
        .map_err(|_| "aes key")?
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: &record,
                aad: &[],
            },
        )
        .map_err(|_| "aes-gcm")?;

    let mut body = Vec::with_capacity(86 + sealed.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.as_bytes().len() as u8);
    body.extend_from_slice(as_public.as_bytes());
    body.extend_from_slice(&sealed);
    Ok(body)
}

/// Scheme, host and port of a URL, e.g. "https://ntfy.example.com".
pub fn origin(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "https" | "http")
        || u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return None;
    }
    Some(u.origin().ascii_serialization())
}

pub struct WebPush {
    key: SigningKey,
    public_b64: String,
    contact: String,
    allowed: Vec<String>,
    http: Arc<dyn HttpPost>,
}

impl WebPush {
    pub fn new(
        key: SigningKey,
        contact: String,
        allowed_origins: &[String],
        http: Arc<dyn HttpPost>,
    ) -> Result<Self, String> {
        if !(contact.starts_with("mailto:") || contact.starts_with("https://")) {
            return Err("webpush.contact must be a mailto: or https: URI".into());
        }
        let allowed = allowed_origins
            .iter()
            .map(|o| {
                origin(o)
                    .ok_or_else(|| format!("webpush.allowed_origins: {o} is not an http(s) origin"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let public_b64 = B64.encode(key.verifying_key().to_encoded_point(false).as_bytes());
        Ok(Self {
            key,
            public_b64,
            contact,
            allowed,
            http,
        })
    }

    /// The VAPID public key an app gives its distributor (base64url, uncompressed).
    pub fn public_key(&self) -> &str {
        &self.public_b64
    }

    pub fn endpoint_allowed(&self, endpoint: &str) -> bool {
        origin(endpoint).is_some_and(|o| self.allowed.contains(&o))
    }

    fn vapid(&self, audience: &str) -> String {
        let token = jwt::es256(
            &self.key,
            &serde_json::json!({"typ": "JWT", "alg": "ES256"}),
            &serde_json::json!({"aud": audience, "exp": jwt::now_secs() + 12 * 3600, "sub": self.contact}),
        );
        format!("vapid t={token}, k={}", self.public_b64)
    }

    pub async fn send(&self, device: &Device, note: &PushNote) -> PushResult {
        let Some(aud) = origin(&device.address).filter(|o| self.allowed.contains(o)) else {
            return PushResult::Failed("endpoint origin is not allowed".into());
        };
        let (Ok(p256dh), Ok(auth)) = (
            B64.decode(device.p256dh.trim_end_matches('=')),
            B64.decode(device.auth.trim_end_matches('=')),
        ) else {
            return PushResult::Gone;
        };
        let mut salt = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        let sender = SecretKey::random(&mut rand::rngs::OsRng);
        let payload = serde_json::to_vec(note).unwrap_or_default();
        let body = match encrypt(&p256dh, &auth, &payload, &sender, &salt) {
            Ok(b) => b,
            Err(_) => return PushResult::Gone,
        };
        let headers = vec![
            ("authorization".into(), self.vapid(&aud)),
            ("content-encoding".into(), "aes128gcm".into()),
            ("content-type".into(), "application/octet-stream".into()),
            // A signal is stale within minutes; a phone off for a day does not
            // want yesterday's calls buzzing in.
            ("ttl".into(), "600".into()),
            ("urgency".into(), "high".into()),
            // RFC 8030 topic: a signal's image follow-up replaces the signal's
            // push if that is still waiting at the push service.
            ("topic".into(), note.collapse_id()),
        ];
        match self.http.post(&device.address, headers, body).await {
            Ok((200..=299, _)) => PushResult::Sent,
            Ok((404 | 410, _)) => PushResult::Gone,
            Ok((code @ (429 | 500..=599), _)) => {
                PushResult::Transient(format!("push service answered {code}"))
            }
            Ok((code, _)) => PushResult::Failed(format!("push service answered {code}")),
            Err(e) => PushResult::Transient(e),
        }
    }
}

/// A new VAPID key as PKCS#8 PEM, and its public half for apps.
pub fn generate_vapid() -> (String, String) {
    use p256::pkcs8::{EncodePrivateKey, LineEnding};
    let secret = SecretKey::random(&mut rand::rngs::OsRng);
    let pem = secret
        .to_pkcs8_pem(LineEnding::LF)
        .expect("pkcs8")
        .to_string();
    let public = B64.encode(secret.public_key().to_encoded_point(false).as_bytes());
    (pem, public)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::push::testing::RecordingPost;

    fn d(s: &str) -> Vec<u8> {
        B64.decode(s.replace([' ', '\n'], "")).unwrap()
    }

    /// RFC 8291 section 5 / appendix A, byte for byte.
    #[test]
    fn rfc8291_example() {
        let sender =
            SecretKey::from_slice(&d("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        let ua_public = d(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcx aOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let auth = d("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = d("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let body = encrypt(
            &ua_public,
            &auth,
            b"When I grow up, I want to be a watermelon",
            &sender,
            &salt,
        )
        .unwrap();
        let expected = d(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml
                          mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT
                          pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
        );
        assert_eq!(body, expected);
    }

    /// Decrypt as the phone would, with its private key.
    #[test]
    fn a_fresh_message_decrypts_with_the_subscription_key() {
        let ua = SecretKey::random(&mut rand::rngs::OsRng);
        let ua_pub = ua.public_key().to_encoded_point(false);
        let auth = [9u8; 16];
        let sender = SecretKey::random(&mut rand::rngs::OsRng);
        let body = encrypt(
            ua_pub.as_bytes(),
            &auth,
            b"{\"event_id\":1}",
            &sender,
            &[3u8; 16],
        )
        .unwrap();

        let salt = &body[..16];
        let as_pub = PublicKey::from_sec1_bytes(&body[21..86]).unwrap();
        let shared = p256::ecdh::diffie_hellman(ua.to_nonzero_scalar(), as_pub.as_affine());
        let mut info = b"WebPush: info\0".to_vec();
        info.extend_from_slice(ua_pub.as_bytes());
        info.extend_from_slice(&body[21..86]);
        let mut ikm = [0u8; 32];
        Hkdf::<Sha256>::new(Some(&auth), shared.raw_secret_bytes())
            .expand(&info, &mut ikm)
            .unwrap();
        let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
        let (mut cek, mut nonce) = ([0u8; 16], [0u8; 12]);
        prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
            .unwrap();
        prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
            .unwrap();
        let plain = Aes128Gcm::new_from_slice(&cek)
            .unwrap()
            .decrypt((&nonce).into(), &body[86..])
            .unwrap();
        assert_eq!(plain, b"{\"event_id\":1}\x02");
    }

    fn device(endpoint: &str) -> Device {
        let ua = SecretKey::random(&mut rand::rngs::OsRng);
        Device {
            id: 1,
            tenant_id: "talyon".into(),
            user_id: 2,
            kind: "webpush".into(),
            address: endpoint.into(),
            p256dh: B64.encode(ua.public_key().to_encoded_point(false).as_bytes()),
            auth: B64.encode([1u8; 16]),
            created_ms: 0,
        }
    }

    fn note() -> PushNote {
        PushNote {
            event_id: 5,
            channel_id: -1,
            kind: "call".into(),
            title: "T".into(),
            body: "B".into(),
            image_url: None,
            alert: None,
        }
    }

    #[tokio::test]
    async fn sends_with_vapid_to_allowed_origins_only() {
        let http = Arc::new(RecordingPost::default());
        let key = SigningKey::random(&mut rand::rngs::OsRng);
        let wp = WebPush::new(
            key.clone(),
            "mailto:ops@example.com".into(),
            &["https://ntfy.example.com".into()],
            http.clone(),
        )
        .unwrap();
        assert_eq!(
            wp.send(&device("https://ntfy.example.com/upAbc?up=1"), &note())
                .await,
            PushResult::Sent
        );
        assert!(matches!(
            wp.send(&device("http://127.0.0.1:8791/signals"), &note())
                .await,
            PushResult::Failed(_)
        ));
        assert!(!wp.endpoint_allowed("https://ntfy.example.com.evil.io/x"));
        assert_eq!(
            http.calls.lock().unwrap().len(),
            1,
            "the refused endpoint was never contacted"
        );
        assert_eq!(
            http.header(0, "content-encoding").as_deref(),
            Some("aes128gcm")
        );
        assert_eq!(http.header(0, "urgency").as_deref(), Some("high"));
        let auth = http.header(0, "authorization").unwrap();
        let (t, k) = auth
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(k, wp.public_key());
        let claims: serde_json::Value =
            serde_json::from_slice(&B64.decode(t.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://ntfy.example.com");
        assert_eq!(claims["sub"], "mailto:ops@example.com");
        // The body is ciphertext: the summary is not readable in it.
        let body = http.calls.lock().unwrap()[0].2.clone();
        assert!(!body.windows(9).any(|w| w == b"event_id\""));

        *http.reply.lock().unwrap() = Some((410, String::new()));
        assert_eq!(
            wp.send(&device("https://ntfy.example.com/gone"), &note())
                .await,
            PushResult::Gone
        );
        for (code, transient) in [(503u16, true), (429, true), (403, false), (400, false)] {
            *http.reply.lock().unwrap() = Some((code, String::new()));
            let r = wp
                .send(&device("https://ntfy.example.com/x"), &note())
                .await;
            assert_eq!(
                matches!(r, PushResult::Transient(_)),
                transient,
                "{code}: {r:?}"
            );
            assert!(transient || matches!(r, PushResult::Failed(_)));
        }
    }
}
