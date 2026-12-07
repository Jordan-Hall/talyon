//! Second factors and one-time codes.
//!
//! Authenticator codes are RFC 6238 TOTP with HMAC-SHA-1, 30-second steps and
//! six digits: the kind every authenticator app reads from an otpauth:// link.
//! A code is accepted one step either side of now, and never for a step at or
//! before the last one used, so a code read over a shoulder cannot be replayed.
//!
//! Emailed codes (password reset, sign-in, confirming the email factor) and
//! recovery codes are stored as HMACs under a server key, never as themselves.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use rand::{Rng, RngCore};
use sha1::Sha1;
use sha2::Sha256;

pub const STEP_SECONDS: i64 = 30;
const DIGITS: u32 = 6;

/// A new authenticator secret: 160 bits, as RFC 4226 recommends.
pub fn new_secret() -> Vec<u8> {
    let mut s = vec![0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut s);
    s
}

/// RFC 4648 base32 without padding: how authenticator apps take a secret.
pub fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for &b in bytes {
        buffer = (buffer << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((buffer >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn uri_part(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The link an authenticator app opens or scans: "Brand (email)".
pub fn otpauth_uri(issuer: &str, account: &str, secret: &[u8]) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={DIGITS}&period={STEP_SECONDS}",
        uri_part(issuer),
        uri_part(account),
        base32(secret),
        uri_part(issuer)
    )
}

/// The code for one step (RFC 4226 HOTP with the step as the counter).
pub fn code_at(secret: &[u8], step: i64) -> u32 {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(secret).expect("any key length");
    mac.update(&(step as u64).to_be_bytes());
    let h = mac.finalize().into_bytes();
    let offset = (h[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([
        h[offset] & 0x7f,
        h[offset + 1],
        h[offset + 2],
        h[offset + 3],
    ]);
    bin % 10u32.pow(DIGITS)
}

pub fn step_at(now_ms: i64) -> i64 {
    now_ms.div_euclid(1000 * STEP_SECONDS)
}

/// The step a typed code matches, within one step of now and after
/// `last_step`; None when it matches none of them.
pub fn verify_totp(secret: &[u8], typed: &str, now_ms: i64, last_step: i64) -> Option<i64> {
    let digits: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() != DIGITS as usize || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let want: u32 = digits.parse().ok()?;
    let now = step_at(now_ms);
    (now - 1..=now + 1).find(|&s| s > last_step && code_at(secret, s) == want)
}

/// A random code of `digits` digits, every value equally likely.
pub fn numeric_code(digits: u32) -> String {
    let n = rand::rngs::OsRng.gen_range(0..10u64.pow(digits));
    format!("{n:0width$}", width = digits as usize)
}

/// Ten single-use recovery codes, "xxxx-xxxx" from an alphabet with no
/// look-alike characters.
pub fn recovery_codes() -> Vec<String> {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::rngs::OsRng;
    (0..10)
        .map(|_| {
            let mut s: String = (0..8)
                .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
                .collect();
            s.insert(4, '-');
            s
        })
        .collect()
}

/// A code as typed, in the form it was hashed: no spaces or dashes, lower case.
pub fn normalise_code(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// What is stored for a code: bound to its purpose and user, keyed by a
/// server secret, so a copy of the database does not give the codes away.
pub fn code_hash(key: &[u8; 32], purpose: &str, user_id: i64, code: &str) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("32-byte key");
    mac.update(purpose.as_bytes());
    mac.update(&[0]);
    mac.update(&user_id.to_be_bytes());
    mac.update(normalise_code(code).as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn aad(user_id: i64) -> Vec<u8> {
    let mut v = b"totp\0".to_vec();
    v.extend_from_slice(&user_id.to_be_bytes());
    v
}

/// An authenticator secret encrypted for storage, bound to its user.
pub fn seal_secret(key: &[u8; 32], user_id: i64, secret: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ct = Aes256Gcm::new_from_slice(key)
        .expect("32-byte key")
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: secret,
                aad: &aad(user_id),
            },
        )
        .expect("encrypt");
    (nonce.to_vec(), ct)
}

/// Any secret sealed for storage under a label naming what it is for.
pub fn seal_labelled(key: &[u8; 32], label: &str, secret: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ct = Aes256Gcm::new_from_slice(key)
        .expect("32-byte key")
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: secret,
                aad: label.as_bytes(),
            },
        )
        .expect("encrypt");
    (nonce.to_vec(), ct)
}

pub fn open_labelled(key: &[u8; 32], label: &str, nonce: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    if nonce.len() != 12 {
        return None;
    }
    Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: label.as_bytes(),
            },
        )
        .ok()
}

pub fn open_secret(key: &[u8; 32], user_id: i64, nonce: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    if nonce.len() != 12 {
        return None;
    }
    Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: &aad(user_id),
            },
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 appendix B, SHA-1, reduced to six digits.
    #[test]
    fn totp_matches_the_rfc_vectors() {
        let secret = b"12345678901234567890";
        for (t, want) in [
            (59i64, 287082u32),
            (1111111109, 81804),
            (1234567890, 5924),
            (2000000000, 279037),
        ] {
            assert_eq!(code_at(secret, t / 30), want, "t={t}");
        }
    }

    #[test]
    fn base32_matches_rfc_4648() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32(b"f"), "MY");
    }

    #[test]
    fn a_code_works_one_step_either_side_and_never_twice() {
        let secret = new_secret();
        let now = 1_700_000_000_000i64;
        let step = step_at(now);
        let code = format!("{:06}", code_at(&secret, step));
        assert_eq!(verify_totp(&secret, &code, now, 0), Some(step));
        assert_eq!(
            verify_totp(&secret, &code, now + 30_000, 0),
            Some(step),
            "one step late"
        );
        assert_eq!(
            verify_totp(&secret, &code, now + 90_000, 0),
            None,
            "three steps late"
        );
        assert_eq!(verify_totp(&secret, &code, now, step), None, "already used");
        assert_eq!(verify_totp(&secret, "12345", now, 0), None);
    }

    #[test]
    fn codes_hash_by_purpose_and_user() {
        let key = [7u8; 32];
        assert_eq!(
            code_hash(&key, "reset", 1, "1234 5678"),
            code_hash(&key, "reset", 1, "12345678")
        );
        assert_ne!(
            code_hash(&key, "reset", 1, "12345678"),
            code_hash(&key, "signin", 1, "12345678")
        );
        assert_ne!(
            code_hash(&key, "reset", 1, "12345678"),
            code_hash(&key, "reset", 2, "12345678")
        );
        let r = recovery_codes();
        assert_eq!(r.len(), 10);
        assert_eq!(
            code_hash(&key, "recovery", 1, &r[0].to_uppercase()),
            code_hash(&key, "recovery", 1, &r[0])
        );
    }

    #[test]
    fn secrets_open_only_for_their_user() {
        let key = [3u8; 32];
        let (n, ct) = seal_secret(&key, 5, b"secret");
        assert_eq!(
            open_secret(&key, 5, &n, &ct).as_deref(),
            Some(&b"secret"[..])
        );
        assert_eq!(open_secret(&key, 6, &n, &ct), None);
    }

    #[test]
    fn numeric_codes_keep_their_leading_zeros() {
        for _ in 0..200 {
            assert_eq!(numeric_code(8).len(), 8);
        }
        assert!(
            otpauth_uri("J Trades", "a@b.io", b"x")
                .starts_with("otpauth://totp/J%20Trades:a%40b.io?secret=")
        );
    }
}
