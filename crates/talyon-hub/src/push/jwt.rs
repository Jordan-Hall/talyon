//! ES256 JSON Web Tokens, as VAPID and APNs both want them.
//!
//! The signature is the raw 64-byte r||s JOSE requires, not DER.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;

pub fn es256(key: &SigningKey, header: &serde_json::Value, claims: &serde_json::Value) -> String {
    let input = format!(
        "{}.{}",
        B64.encode(header.to_string()),
        B64.encode(claims.to_string())
    );
    let sig: Signature = key.sign(input.as_bytes());
    format!("{input}.{}", B64.encode(sig.to_bytes()))
}

/// A PKCS#8 PEM P-256 private key: Apple's .p8, or the VAPID key.
pub fn load_key(pem: &str) -> Result<SigningKey, String> {
    SigningKey::from_pkcs8_pem(pem).map_err(|_| "not a PKCS#8 P-256 private key".to_string())
}

pub fn now_secs() -> i64 {
    crate::db::now_ms() / 1000
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::VerifyingKey;
    use p256::ecdsa::signature::Verifier;

    #[test]
    fn signature_is_raw_and_verifies() {
        let key = SigningKey::random(&mut rand::rngs::OsRng);
        let t = es256(
            &key,
            &serde_json::json!({"alg": "ES256"}),
            &serde_json::json!({"a": 1}),
        );
        let (input, sig) = t.rsplit_once('.').unwrap();
        let sig = B64.decode(sig).unwrap();
        assert_eq!(sig.len(), 64);
        let sig = Signature::from_slice(&sig).unwrap();
        VerifyingKey::from(&key)
            .verify(input.as_bytes(), &sig)
            .unwrap();
    }
}
