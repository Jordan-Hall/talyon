//! Passwords, access tokens, refresh tokens and the auth rate limiter.
//!
//! Access tokens are short-lived and stateless: an HMAC over the user id, the
//! refresh family they came from and an expiry. The user row is still read on
//! every request, so a disabled user or a changed role takes effect at once.
//! Refresh tokens are random, stored only as SHA-256 hashes, rotated on every
//! use; presenting a used one revokes its whole family (someone copied it).

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MIN_PASSWORD: usize = 10;

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut rand::rngs::OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| "could not hash password".to_string())
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored)
        .map(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false)
}

/// A hash to verify against when the email is unknown, so a miss costs the
/// same time as a wrong password and does not reveal which emails exist.
pub fn decoy_hash() -> &'static str {
    static DECOY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DECOY.get_or_init(|| hash_password("decoy-password-never-matches").unwrap())
}

pub fn check_password_rules(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!(
            "password must be at least {MIN_PASSWORD} characters"
        ));
    }
    if password.len() > 256 {
        return Err("password is too long".into());
    }
    Ok(())
}

pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    B64.encode(buf)
}

/// Equal, in time that does not depend on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

/// A 32-byte key kept in a file, made on first use. The file is the secret;
/// its contents are never printed.
pub fn load_or_create_key(path: &Path) -> std::io::Result<[u8; 32]> {
    if let Ok(bytes) = std::fs::read(path) {
        if let Ok(key) = <[u8; 32]>::try_from(bytes.as_slice()) {
            return Ok(key);
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} is not a 32-byte key", path.display()),
        ));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut key = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut key);
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(&key)?;
    Ok(key)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Claims {
    pub sub: i64,
    /// The refresh family, so logout can end the stream it opened.
    pub fam: String,
    pub exp_ms: i64,
}

pub struct TokenSigner {
    key: [u8; 32],
}

type HmacSha256 = Hmac<Sha256>;

impl TokenSigner {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    pub fn sign(&self, claims: &Claims) -> String {
        let body = B64.encode(serde_json::to_vec(claims).unwrap());
        let head = format!("v1.{body}");
        let mut mac = HmacSha256::new_from_slice(&self.key).unwrap();
        mac.update(head.as_bytes());
        format!("{head}.{}", B64.encode(mac.finalize().into_bytes()))
    }

    pub fn verify(&self, token: &str, now_ms: i64) -> Option<Claims> {
        let (head, sig) = token.rsplit_once('.')?;
        let body = head.strip_prefix("v1.")?;
        let sig = B64.decode(sig).ok()?;
        let mut mac = HmacSha256::new_from_slice(&self.key).unwrap();
        mac.update(head.as_bytes());
        mac.verify_slice(&sig).ok()?;
        let claims: Claims = serde_json::from_slice(&B64.decode(body).ok()?).ok()?;
        (claims.exp_ms > now_ms).then_some(claims)
    }
}

/// A fixed-window limiter keyed by anything (client IP, email).
pub struct RateLimiter {
    limit: u32,
    window: Duration,
    hits: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            hits: Mutex::new(HashMap::new()),
        }
    }

    /// True when this attempt is allowed.
    pub fn allow(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut hits = self.hits.lock().unwrap();
        if hits.len() > 50_000 {
            hits.retain(|_, (start, _)| now.duration_since(*start) < self.window);
        }
        let entry = hits.entry(key.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= self.limit
    }
}

/// The client address to rate-limit by. Behind Cloudflare Tunnel every
/// request arrives from loopback, so the header cloudflared sets is the only
/// thing that tells two clients apart -- and it is only believed from
/// loopback, where nobody but cloudflared can be.
/// An address range, "10.0.0.0/8" or "fd00::/8".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cidr {
    addr: IpAddr,
    len: u8,
}

impl Cidr {
    pub fn parse(s: &str) -> Option<Self> {
        let (addr, len) = s.trim().split_once('/')?;
        let addr: IpAddr = addr.parse().ok()?;
        let len: u8 = len.parse().ok()?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        (len <= max).then_some(Self { addr, len })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.addr, ip) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let mask = if self.len == 0 {
                    0
                } else {
                    u32::MAX << (32 - self.len)
                };
                u32::from(a) & mask == u32::from(b) & mask
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let mask = if self.len == 0 {
                    0
                } else {
                    u128::MAX << (128 - self.len)
                };
                u128::from(a) & mask == u128::from(b) & mask
            }
            _ => false,
        }
    }
}

/// The client's address: the proxy's header when the peer is the proxy
/// (loopback, or one of `trusted`), otherwise the peer itself.
pub fn client_ip_via(peer: IpAddr, forwarded: Option<&str>, trusted: &[Cidr]) -> IpAddr {
    if trusted.iter().any(|c| c.contains(peer)) {
        // Loopback back means the header was absent or unreadable: keep the peer.
        let ip = client_ip(IpAddr::from([127, 0, 0, 1]), forwarded);
        return if ip.is_loopback() { peer } else { ip };
    }
    client_ip(peer, forwarded)
}

pub fn client_ip(peer: IpAddr, forwarded: Option<&str>) -> IpAddr {
    if peer.is_loopback() {
        if let Some(ip) = forwarded
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse().ok())
        {
            return ip;
        }
    }
    peer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_proxy_added_address_is_believed_only_from_loopback() {
        let lo = IpAddr::from([127, 0, 0, 1]);
        let far = IpAddr::from([203, 0, 113, 9]);
        assert_eq!(
            client_ip(lo, Some("198.51.100.1, 100.64.0.7")),
            IpAddr::from([100, 64, 0, 7])
        );
        assert_eq!(
            client_ip(lo, Some("100.64.0.7")),
            IpAddr::from([100, 64, 0, 7])
        );
        assert_eq!(client_ip(far, Some("100.64.0.7")), far);
        assert_eq!(client_ip(lo, Some("junk")), lo);
        assert_eq!(client_ip(lo, None), lo);
        let docker = [Cidr::parse("10.0.0.0/8").unwrap()];
        let traefik = IpAddr::from([10, 0, 1, 5]);
        assert_eq!(
            client_ip_via(traefik, Some("203.0.113.7"), &docker),
            IpAddr::from([203, 0, 113, 7])
        );
        assert_eq!(client_ip_via(traefik, None, &docker), traefik);
        assert_eq!(
            client_ip_via(far, Some("203.0.113.7"), &docker),
            far,
            "not from the proxy's network"
        );
        assert!(
            Cidr::parse("fd00::/8")
                .unwrap()
                .contains("fd12::1".parse().unwrap())
        );
        assert!(Cidr::parse("10.0.0.0/33").is_none());
    }

    #[test]
    fn passwords_hash_and_verify() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(verify_password("correct horse battery", &h));
        assert!(!verify_password("wrong horse battery", &h));
        assert!(!h.contains("correct"));
    }

    #[test]
    fn tokens_reject_tampering_and_expiry() {
        let s = TokenSigner::new([7; 32]);
        let c = Claims {
            sub: 5,
            fam: "f".into(),
            exp_ms: 1_000,
        };
        let t = s.sign(&c);
        assert_eq!(s.verify(&t, 999), Some(c.clone()));
        assert_eq!(s.verify(&t, 1_000), None, "expired");
        let forged = TokenSigner::new([8; 32]).sign(&Claims { sub: 1, ..c });
        assert_eq!(s.verify(&forged, 0), None, "wrong key");
        let mut bad = t.clone();
        bad.insert(5, 'x');
        assert_eq!(s.verify(&bad, 0), None);
    }

    #[test]
    fn limiter_counts_per_key() {
        let l = RateLimiter::new(2, Duration::from_secs(60));
        assert!(l.allow("a") && l.allow("a"));
        assert!(!l.allow("a"));
        assert!(l.allow("b"));
    }
}
