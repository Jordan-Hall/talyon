//! Operator-configured broker origins. None are granted by a member request.
use serde::{Deserialize, Serialize};

/// An operator-approved signed Web Bundle origin, never selected by a request.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct InstalledAppOrigin(String);
impl InstalledAppOrigin {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for InstalledAppOrigin {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = value.strip_prefix("isolated-app://").is_some_and(|id| {
            id.len() == 56
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || matches!(b, b'2'..=b'7'))
        });
        if !valid {
            return Err("Installed app origin must be exactly isolated-app:// followed by its 56-character lowercase signed Web Bundle id".into());
        }
        Ok(Self(value))
    }
}
impl From<InstalledAppOrigin> for String {
    fn from(value: InstalledAppOrigin) -> Self {
        value.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct BrokerWebSocketOrigin(String);

impl TryFrom<String> for BrokerWebSocketOrigin {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() > 512 {
            return Err("Broker WebSocket origin is too long".into());
        }
        let url = reqwest::Url::parse(&value).map_err(|_| "Invalid broker WebSocket origin")?;
        let exact_host = url.host_str().is_some_and(|host| {
            host.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | ':' | '[' | ']'))
        });
        if url.scheme() != "wss"
            || !exact_host
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
            || url.port() == Some(0)
            || url.origin().ascii_serialization() != value
        {
            return Err("Broker WebSocket origin must be a canonical wss://host origin without credentials, path, query or fragment".into());
        }
        Ok(Self(value))
    }
}
impl From<BrokerWebSocketOrigin> for String {
    fn from(value: BrokerWebSocketOrigin) -> Self {
        value.0
    }
}

pub fn content_security_policy(base: &str, origins: &[BrokerWebSocketOrigin]) -> String {
    let sources = origins
        .iter()
        .map(|origin| origin.0.as_str())
        .collect::<Vec<_>>();
    if sources.is_empty() {
        return base.to_owned();
    }
    let Some(start) = base.find("connect-src ") else {
        return base.to_owned();
    };
    let rest = &base[start..];
    let Some(semi) = rest.find(';') else {
        return base.to_owned();
    };
    let insert_at = start + semi;
    format!(
        "{} {}{}",
        &base[..insert_at],
        sources.join(" "),
        &base[insert_at..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_origins_are_exact_signed_bundle_identifiers() {
        let origin = format!("isolated-app://{}", "a".repeat(56));
        let parsed: InstalledAppOrigin = origin.clone().try_into().unwrap();
        assert_eq!(parsed.as_str(), origin);
        for bad in [
            format!("{origin}/"),
            format!("{origin}:443"),
            format!("{origin}?q=1"),
            format!("{origin}#x"),
            origin.to_uppercase(),
            "null".into(),
            "*".into(),
            "https://example.org".into(),
            format!("isolated-app://{}", "a".repeat(55)),
            format!("isolated-app://{}", "1".repeat(56)),
        ] {
            assert!(InstalledAppOrigin::try_from(bad).is_err())
        }
    }
    #[test]
    fn only_exact_secure_origins_can_be_configured() {
        for origin in [
            "wss://broker.example",
            "wss://broker.example:444",
            "wss://127.0.0.1:9443",
            "wss://[::1]:9443",
        ] {
            let parsed: BrokerWebSocketOrigin =
                serde_json::from_value(serde_json::json!(origin)).unwrap();
            assert_eq!(serde_json::to_value(parsed).unwrap(), origin);
        }
        for origin in [
            "ws://broker.example",
            "https://broker.example",
            "wss://*.example",
            "wss://user:secret@broker.example",
            "wss://broker.example/path",
            "wss://broker.example?token=secret",
            "wss://broker.example#fragment",
            "wss://broker.example/",
            "wss://BROKER.example",
            "wss://broker.example:443",
            "wss://broker.example:0",
            "wss://broker.example;img-src *",
            "wss://broker.example\r\nContent-Security-Policy:default-src *",
        ] {
            assert!(
                BrokerWebSocketOrigin::try_from(origin.to_string()).is_err(),
                "{origin}"
            );
        }
    }
    #[test]
    fn default_policy_is_identical_and_only_connect_sources_expand() {
        let base = crate::api::site::CONTENT_SECURITY_POLICY;
        assert_eq!(content_security_policy(base, &[]), base);
        let origin = BrokerWebSocketOrigin::try_from("wss://broker.example".to_string()).unwrap();
        let expanded = content_security_policy(base, &[origin]);
        assert!(expanded.contains(" wss://broker.example; frame-src 'none'"));
        assert_eq!(expanded.replacen(" wss://broker.example;", ";", 1), base);
    }
}
