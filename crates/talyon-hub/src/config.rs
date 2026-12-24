//! What the hub reads at start-up. Everything secret lives in files under
//! `secrets_dir`, never in this file, so the config can be shown to anyone.

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where the hub listens. Loopback by default: Cloudflare Tunnel connects
    /// from this machine, so nothing else needs to reach the port.
    #[serde(default = "d_bind")]
    pub bind: SocketAddr,
    /// A non-loopback bind is refused unless this is set on purpose.
    #[serde(default)]
    pub allow_public_bind: bool,
    /// Zero-custody default (`false`): the hub never accepts user MT5 passwords
    /// or opens server-side user broker sessions. All live broker trading runs
    /// directly on the client (Android, Desktop, or browser WASM).
    #[serde(default)]
    pub allow_server_trading: bool,
    /// Standalone market-data provider for free/public demo quotes & bars
    /// (decoupled from the owner's personal `gd-desk`).
    #[serde(default)]
    pub market_data: MarketDataConfig,
    /// The SQLite database and anything else the hub keeps.
    #[serde(default = "d_data")]
    pub data_dir: PathBuf,
    /// Keys and tokens: token signing key, profile key, ingest token, VAPID
    /// key, APNs key. Git-ignored; see docs/HUB.md.
    #[serde(default = "d_secrets")]
    pub secrets_dir: PathBuf,
    /// The header the proxy in front of the hub puts the client address in,
    /// believed only from loopback or a `trusted_proxies` peer:
    /// `cf-connecting-ip` behind Cloudflare, `x-forwarded-for` behind
    /// `tailscale serve` or Caddy (the last entry, the one the proxy added).
    /// Empty trusts no header.
    #[serde(default = "d_client_ip_header")]
    pub client_ip_header: String,
    /// Networks the proxy reaches the hub from, besides loopback: the Docker
    /// network when the hub runs behind Traefik, e.g. ["10.0.0.0/8"].
    #[serde(default)]
    pub trusted_proxies: Vec<String>,
    #[serde(default = "d_access_minutes")]
    pub access_token_minutes: i64,
    #[serde(default = "d_refresh_days")]
    pub refresh_token_days: i64,
    #[serde(default)]
    pub webpush: Option<WebPushConfig>,
    /// One entry per tenant iOS app (`[[apns]]`): each brand ships its own
    /// app, with its own bundle id and possibly its own Apple team.
    #[serde(default)]
    pub apns: Vec<ApnsConfig>,
    /// Where the reader gets a reference price ("89" means 4389 near 4390).
    #[serde(default)]
    pub reference: ReferenceConfig,
    /// Email for reset and sign-in codes. Without it, those features say
    /// email is not set up.
    #[serde(default)]
    pub mail: Option<MailConfig>,
    /// Which services must check in (`[ops] expect = ["watcher", "strategies"]`);
    /// the desk is watched whenever `reference.desk_url` is set.
    #[serde(default)]
    pub ops: OpsConfig,
    /// The brand websites the hub serves (`[web]`). Off until `dir` is set.
    #[serde(default)]
    pub web: WebConfig,
    /// White-label plans on the platform's site (`[partners]`). Off without plans.
    #[serde(default)]
    pub partners: crate::partners::PartnersConfig,
    /// `[academy_media]` was the Academy's media store; the Academy was
    /// removed on 2026-11-11. A config that still has the section is read
    /// and the section ignored, with a warning, so the hub still starts.
    #[serde(default, rename = "academy_media")]
    pub retired_academy_media: Option<toml::Value>,
    /// Order flow from public exchange feeds (`[orderflow]`). Off unless
    /// `btc = true`, so tests and local runs never open exchange sockets.
    #[serde(default)]
    pub orderflow: OrderflowConfig,
    /// Company figures from US filings (`[companies]`). Off without a contact.
    #[serde(default)]
    pub companies: crate::companies::CompaniesConfig,
    /// Which database the hub keeps its data in (`[database]`). SQLite unless
    /// the owner switches; see docs/HANDOVER.md for the move to SurrealDB.
    #[serde(default)]
    pub database: DatabaseConfig,
}

/// `[database]`: `mode = "sqlite" | "dual" | "surreal"`.
///
/// - `sqlite`: `data_dir/hub.db`, as always.
/// - `dual`: SQLite and SurrealDB both written; reads from `reads`.
/// - `surreal`: SurrealDB only.
///
/// The SurrealDB account is the hub's namespace user, read from the
/// environment (`SURREAL_HUB_USER`, `SURREAL_HUB_PASS`) or from
/// `credentials_file` in the secrets directory (the same two `KEY=value`
/// lines). Never root, never in this file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseConfig {
    #[serde(default = "d_db_mode")]
    pub mode: String,
    /// In `dual` mode, which side answers reads: "sqlite" first, then "surreal".
    #[serde(default = "d_db_reads")]
    pub reads: String,
    /// `wss://<instance>/rpc` (or `surrealkv://path` for a local copy).
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub namespace: String,
    /// The store's own database, e.g. `hub_v2`, never the mirror's `hub`.
    #[serde(default)]
    pub database: String,
    #[serde(default = "d_db_credentials")]
    pub credentials_file: String,
    /// In `dual` mode, how often SQLite and SurrealDB are compared (minutes; 0 = never).
    #[serde(default = "d_db_drift")]
    pub drift_check_minutes: u64,
    /// Set by `load`: where `credentials_file` is.
    #[serde(skip)]
    pub secrets_dir: PathBuf,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        DatabaseConfig {
            mode: d_db_mode(),
            reads: d_db_reads(),
            url: String::new(),
            namespace: String::new(),
            database: String::new(),
            credentials_file: d_db_credentials(),
            drift_check_minutes: d_db_drift(),
            secrets_dir: PathBuf::new(),
        }
    }
}

fn d_db_mode() -> String {
    "sqlite".into()
}
fn d_db_reads() -> String {
    "sqlite".into()
}
fn d_db_credentials() -> String {
    "surrealdb-hub.env".into()
}
fn d_db_drift() -> u64 {
    60
}

impl DatabaseConfig {
    pub fn mode(&self) -> Result<crate::storage::Mode, String> {
        crate::storage::Mode::parse(&self.mode).ok_or_else(|| {
            format!(
                "[database] mode must be sqlite, dual or surreal, not {}",
                self.mode
            )
        })
    }

    pub fn check(&self) -> Result<(), String> {
        let mode = self.mode()?;
        if !matches!(self.reads.as_str(), "sqlite" | "surreal") {
            return Err(format!(
                "[database] reads must be sqlite or surreal, not {}",
                self.reads
            ));
        }
        if self.reads == "surreal" && mode != crate::storage::Mode::Dual {
            return Err("[database] reads applies to dual mode only".into());
        }
        if mode != crate::storage::Mode::Sqlite {
            if self.url.is_empty() || self.namespace.is_empty() || self.database.is_empty() {
                return Err(
                    "[database] url, namespace and database are needed for dual and surreal modes"
                        .into(),
                );
            }
            if self.database == "hub" {
                return Err("[database] database must be the store's own (e.g. hub_v2), not the mirror's `hub`".into());
            }
            if self.url.contains('@') {
                return Err("[database] url must not carry credentials".into());
            }
        }
        Ok(())
    }

    /// Where to connect, with the hub user's credentials when remote.
    pub fn target(&self) -> Result<crate::storage::surreal::Target, String> {
        self.check()?;
        let remote = !(self.url.starts_with("mem://") || self.url.starts_with("surrealkv://"));
        let user = if remote {
            Some(self.credentials()?)
        } else {
            None
        };
        Ok(crate::storage::surreal::Target {
            url: self.url.clone(),
            ns: self.namespace.clone(),
            db: self.database.clone(),
            user,
        })
    }

    fn credentials(&self) -> Result<(String, String), String> {
        let env = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let (mut user, mut pass) = (env("SURREAL_HUB_USER"), env("SURREAL_HUB_PASS"));
        if user.is_none() || pass.is_none() {
            let path = self.secrets_dir.join(&self.credentials_file);
            let text = std::fs::read_to_string(&path)
                .map_err(|_| format!("[database] needs SURREAL_HUB_USER and SURREAL_HUB_PASS, in the environment or in {}", path.display()))?;
            for line in text.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim().trim_matches('"').to_string();
                    match k.trim() {
                        "SURREAL_HUB_USER" if user.is_none() => user = Some(v),
                        "SURREAL_HUB_PASS" if pass.is_none() => pass = Some(v),
                        _ => {}
                    }
                }
            }
        }
        let (Some(user), Some(pass)) = (user, pass) else {
            return Err("[database] needs both SURREAL_HUB_USER and SURREAL_HUB_PASS".into());
        };
        if user.eq_ignore_ascii_case("root") {
            return Err("[database] must use the hub's own SurrealDB user, not root".into());
        }
        Ok((user, pass))
    }
}

/// `[orderflow]`: which feeds the hub reads and how much it keeps.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderflowConfig {
    /// Read the three public BTC feeds and serve BTCUSD order flow.
    #[serde(default)]
    pub btc: bool,
    /// Memory for recent frames (history and replay), in MiB.
    #[serde(default = "d_of_mb")]
    pub keep_mb: usize,
    /// How far back history goes, in minutes (whichever limit comes first).
    #[serde(default = "d_of_minutes")]
    pub keep_minutes: i64,
    /// Brands that hold their own exchange licence for gold futures data
    /// (`[[orderflow.gold]]`). Each is served to that brand's members only.
    #[serde(default)]
    pub gold: Vec<GoldFeedConfig>,
    /// Hub user ids that alone may receive the Bitcoin order flow, e.g.
    /// `btc_users = [1]`. Empty (the default): each brand's `orderflow`
    /// switch decides, as before. Not empty: only these users get it (live
    /// frames, history, the live minutes a phone's strategies read, and
    /// order-flow alerts), whatever their brand's switch; everyone else is
    /// refused as if it were off. Gold feeds are not affected.
    #[serde(default)]
    pub btc_users: Vec<i64>,
}

impl Default for OrderflowConfig {
    fn default() -> Self {
        OrderflowConfig {
            btc: false,
            keep_mb: d_of_mb(),
            keep_minutes: d_of_minutes(),
            gold: Vec::new(),
            btc_users: Vec::new(),
        }
    }
}

/// One brand's licensed gold feed. The vendor credential is a file in the
/// secrets directory, never in the database or this file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoldFeedConfig {
    pub tenant: String,
    /// "dxfeed" (dxLink WebSocket).
    pub provider: String,
    /// "GC" or "MGC"; the front month is chosen automatically.
    pub symbol: String,
    /// File in the secrets directory holding the vendor token.
    pub key_file: String,
    /// The vendor's WebSocket address (from the brand's vendor agreement).
    pub url: String,
}

fn d_of_mb() -> usize {
    192
}
fn d_of_minutes() -> i64 {
    240
}

/// The brand websites: one built site (web/dist), served on every brand's
/// own domain, which picks the brand.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebConfig {
    /// The built site (`npm run build` in web/). Unset: no site is served.
    #[serde(default)]
    pub dir: Option<PathBuf>,
    /// Host name to brand id: `"talyon.example" = "talyon"`. A host not
    /// listed gets no site. Lower case, without a port.
    #[serde(default)]
    pub domains: std::collections::HashMap<String, String>,
    /// Brand id to what its public website offers. A brand not listed uses
    /// its own name and app, and has no desktop downloads.
    #[serde(default)]
    pub sites: std::collections::HashMap<String, SiteConfig>,
    /// Explicit secure broker origins for browser-owned WebTerminal sessions.
    #[serde(default)]
    pub broker_websocket_origins: Vec<crate::browser_policy::BrokerWebSocketOrigin>,
    /// Exact signed installed-app origins allowed to read the authenticated Hub API.
    /// Empty by default. CORS grants neither identity nor account permissions.
    #[serde(default)]
    pub installed_app_origins: Vec<crate::browser_policy::InstalledAppOrigin>,
    /// Sign in with Google, Facebook or X (social.rs). Off unless set.
    #[serde(default)]
    pub social: Option<crate::social::SocialConfig>,
}

/// `[web.sites.<brand>]`: the public website of one brand.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteConfig {
    /// The name visitors see, when it is not the brand's own.
    #[serde(default)]
    pub name: Option<String>,
    /// Whose Android app the site downloads, when it is not the brand's own.
    #[serde(default)]
    pub app: Option<String>,
    /// Whether the site may say its app comes without signal channels.
    #[serde(default)]
    pub signal_free: bool,
    /// Whether it has a training site at training.<its domain>.
    #[serde(default)]
    pub training: bool,
    /// Desktop packages under `data_dir/pkg`: the package name
    /// ("trading-field-guide") and the start of the file names
    /// ("Talyon"). Unset: no desktop downloads are offered.
    #[serde(default)]
    pub package: Option<String>,
    #[serde(default)]
    pub package_files: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpsConfig {
    #[serde(default)]
    pub expect: Vec<String>,
}

/// `[market_data]`: public/demo quote & candle provider, completely decoupled from
/// the owner's personal `gd-desk` broker session (`allow_desk_public_fallback = false`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketDataConfig {
    /// "public" (Coinbase WS + public spot/bars), "tradermade", or "twelvedata".
    #[serde(default = "d_market_data_provider")]
    pub provider: String,
    /// Optional secret file under `secrets_dir` containing the commercial vendor API key.
    #[serde(default)]
    pub api_key_file: Option<String>,
    /// Never expose the owner's personal `gd-desk` quotes/bars on `/v1/public/market/*`
    /// unless explicitly opted in.
    #[serde(default)]
    pub allow_desk_public_fallback: bool,
}

fn d_market_data_provider() -> String {
    "public".into()
}

impl Default for MarketDataConfig {
    fn default() -> Self {
        Self {
            provider: d_market_data_provider(),
            api_key_file: None,
            allow_desk_public_fallback: false,
        }
    }
}

/// Who sends the hub's email: our own mail server over SMTP (deploy/mail),
/// Amazon SES (the default) or Resend, from an address on a domain set up
/// there.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailConfig {
    /// e.g. "Talyon <no-reply@example.com>".
    pub from: String,
    /// "smtp", "ses" or "resend".
    #[serde(default = "d_mail_provider")]
    pub provider: String,
    /// SMTP: the server. "gd-mail" is the mail service on the coolify network.
    #[serde(default = "d_smtp_host")]
    pub smtp_host: String,
    #[serde(default = "d_smtp_port")]
    pub smtp_port: u16,
    /// SMTP: "none" (private network only), "starttls" or "tls".
    #[serde(default = "d_smtp_security")]
    pub smtp_security: String,
    /// SMTP: the login. Empty: no login.
    #[serde(default)]
    pub smtp_user: String,
    /// SMTP: the password, in a file relative to secrets_dir.
    #[serde(default = "d_smtp_password")]
    pub smtp_password_file: String,
    /// SMTP: the envelope sender, where bounces go. Empty: the From address.
    #[serde(default)]
    pub smtp_return_path: String,
    /// SMTP: the name the hub gives in EHLO.
    #[serde(default = "d_smtp_helo")]
    pub smtp_helo: String,
    /// SES: the region the domain is verified in.
    #[serde(default = "d_ses_region")]
    pub ses_region: String,
    /// SES: a file in secrets_dir with the access key id on the first line
    /// and the secret on the second.
    #[serde(default = "d_ses_key")]
    pub ses_key_file: String,
    /// Resend: the API key, in a file relative to secrets_dir.
    #[serde(default = "d_resend_key")]
    pub resend_key_file: String,
}

/// UnifiedPush / Web Push. The phone's distributor (ntfy, self-hosted here)
/// hands the app an endpoint URL; the hub may only POST to origins listed in
/// `allowed_origins`, so a registered URL cannot point the hub at itself or
/// at the desk.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebPushConfig {
    /// e.g. ["https://ntfy.example.com"]. Scheme + host (+ port).
    pub allowed_origins: Vec<String>,
    /// VAPID `sub`: a mailto: or https: contact for the push service.
    pub contact: String,
    /// PKCS#8 PEM P-256 key, relative to secrets_dir. `gd-hub vapid-keygen`.
    #[serde(default = "d_vapid")]
    pub vapid_key_file: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApnsConfig {
    /// The tenant (brand id) whose iOS app this is.
    pub tenant: String,
    /// The .p8 key from Apple, relative to secrets_dir.
    pub key_file: String,
    pub key_id: String,
    pub team_id: String,
    /// The iOS app's bundle id.
    pub topic: String,
    /// Development builds deliver through the sandbox gateway.
    #[serde(default)]
    pub sandbox: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceConfig {
    /// A desk to read quotes from (GET /state, read-only). Off by default.
    #[serde(default)]
    pub desk_url: Option<String>,
    /// File in secrets_dir holding that desk's bearer token.
    #[serde(default)]
    pub desk_token_file: Option<String>,
    /// Fixed prices per symbol, used until a live one is known.
    #[serde(default)]
    pub fixed: std::collections::HashMap<String, f64>,
}

fn d_bind() -> SocketAddr {
    "127.0.0.1:8795".parse().unwrap()
}
fn d_data() -> PathBuf {
    PathBuf::from("data/hub")
}
fn d_secrets() -> PathBuf {
    PathBuf::from("secrets/hub")
}
fn d_client_ip_header() -> String {
    "cf-connecting-ip".into()
}
fn d_access_minutes() -> i64 {
    15
}
fn d_refresh_days() -> i64 {
    30
}
fn d_mail_provider() -> String {
    "ses".into()
}
fn d_smtp_host() -> String {
    "gd-mail".into()
}
fn d_smtp_port() -> u16 {
    587
}
fn d_smtp_security() -> String {
    "none".into()
}
fn d_smtp_password() -> String {
    "mail-smtp.pass".into()
}
fn d_smtp_helo() -> String {
    "talyon-hub".into()
}
fn d_ses_region() -> String {
    "eu-west-2".into()
}
fn d_ses_key() -> String {
    "aws-ses.key".into()
}
fn d_resend_key() -> String {
    "resend.key".into()
}
fn d_vapid() -> String {
    "vapid-private.pem".into()
}

impl Default for Config {
    fn default() -> Self {
        toml::from_str("").expect("defaults")
    }
}

impl Config {
    pub fn load(path: Option<&std::path::Path>) -> Result<Self, String> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut cfg: Config =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        cfg.database.secrets_dir = cfg.secrets_dir.clone();
        if cfg.retired_academy_media.is_some() {
            tracing::warn!(
                "{}: [academy_media] is no longer used (the Academy was removed); delete the section",
                path.display()
            );
        }
        cfg.check()?;
        Ok(cfg)
    }

    pub fn check(&self) -> Result<(), String> {
        self.database.check()?;
        if !self.bind.ip().is_loopback() && !self.allow_public_bind {
            return Err(format!(
                "refusing to listen on {}: the hub is reached through Cloudflare Tunnel on loopback; set allow_public_bind = true to override",
                self.bind
            ));
        }
        for cidr in &self.trusted_proxies {
            crate::auth::Cidr::parse(cidr)
                .ok_or_else(|| format!("trusted_proxies: {cidr} is not an address/prefix"))?;
        }
        if !(1..=60).contains(&self.access_token_minutes) {
            return Err("access_token_minutes must be 1..=60".into());
        }
        if !(1..=365).contains(&self.refresh_token_days) {
            return Err("refresh_token_days must be 1..=365".into());
        }
        for (host, brand) in &self.web.domains {
            if host.is_empty() || host.contains(':') || host.chars().any(|c| c.is_ascii_uppercase())
            {
                return Err(format!(
                    "web.domains: {host:?} must be a lower-case host name without a port"
                ));
            }
            if !crate::store::valid_tenant_id(brand) {
                return Err(format!("web.domains: {brand:?} is not a brand id"));
            }
        }
        let plain =
            |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        for (brand, site) in &self.web.sites {
            if !crate::store::valid_tenant_id(brand)
                || !site
                    .app
                    .as_deref()
                    .is_none_or(crate::store::valid_tenant_id)
            {
                return Err(format!("web.sites.{brand}: not a brand id"));
            }
            // These become part of commands a visitor copies into a terminal.
            if site.package.is_some() != site.package_files.is_some()
                || !site.package.as_deref().is_none_or(plain)
                || !site.package_files.as_deref().is_none_or(plain)
            {
                return Err(format!(
                    "web.sites.{brand}: package and package_files go together, letters, digits and dashes only"
                ));
            }
        }
        self.partners.check()?;
        if let Some(social) = &self.web.social {
            social.check(&self.web.domains)?;
        }
        if self.web.broker_websocket_origins.len() > 32 {
            return Err("web.broker_websocket_origins supports at most 32 origins".into());
        }
        let origins = &self.web.broker_websocket_origins;
        if origins
            .iter()
            .enumerate()
            .any(|(index, origin)| origins[..index].contains(origin))
        {
            return Err("web.broker_websocket_origins must not contain duplicates".into());
        }
        let installed = &self.web.installed_app_origins;
        if installed.len() > 32 {
            return Err("web.installed_app_origins supports at most 32 origins".into());
        }
        if installed
            .iter()
            .enumerate()
            .any(|(index, origin)| installed[..index].contains(origin))
        {
            return Err("web.installed_app_origins must not contain duplicates".into());
        }
        Ok(())
    }

    pub fn secret(&self, name: &str) -> PathBuf {
        self.secrets_dir.join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_origin_configuration_is_explicit_bounded_and_unique() {
        let mut cfg = Config::default();
        assert!(cfg.web.installed_app_origins.is_empty());
        let origin = format!("isolated-app://{}", "a".repeat(56));
        cfg.web.installed_app_origins = vec![
            origin.clone().try_into().unwrap(),
            origin.clone().try_into().unwrap(),
        ];
        assert!(cfg.check().unwrap_err().contains("duplicates"));
        cfg.web.installed_app_origins = (0..33)
            .map(|n| {
                format!(
                    "isolated-app://{}{}",
                    char::from(b'a' + (n % 26) as u8),
                    char::from(b'a' + (n / 26) as u8).to_string().repeat(55)
                )
                .try_into()
                .unwrap()
            })
            .collect();
        assert!(cfg.check().unwrap_err().contains("at most 32"));
        assert!(toml::from_str::<Config>("[web]\ninstalled_app_origins=['*']").is_err());
    }

    #[test]
    fn broker_origin_configuration_is_bounded_and_unique() {
        let cfg: Config = toml::from_str("[web]\nbroker_websocket_origins = [\"wss://broker.example\", \"wss://broker.example\"]").unwrap();
        assert!(cfg.check().unwrap_err().contains("duplicates"));
        let mut cfg = Config::default();
        cfg.web.broker_websocket_origins = (0..33)
            .map(|index| format!("wss://broker-{index}.example").try_into().unwrap())
            .collect();
        assert!(cfg.check().unwrap_err().contains("at most 32"));
        for origin in [
            "ws://broker.example",
            "wss://*.example",
            "wss://broker.example/path",
        ] {
            assert!(
                toml::from_str::<Config>(&format!(
                    "[web]\nbroker_websocket_origins = [\"{origin}\"]"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn the_shipped_example_config_is_valid() {
        let cfg: Config =
            toml::from_str(include_str!("../../../deploy/hub/talyon-hub.toml.example")).unwrap();
        cfg.check().unwrap();
        assert!(cfg.bind.ip().is_loopback());
        assert!(cfg.webpush.is_some() && cfg.apns.is_empty());
    }

    #[test]
    fn a_public_bind_is_refused_unless_asked_for() {
        let cfg: Config = toml::from_str("bind = \"0.0.0.0:8795\"").unwrap();
        assert!(cfg.check().is_err());
        let cfg: Config =
            toml::from_str("bind = \"0.0.0.0:8795\"\nallow_public_bind = true").unwrap();
        assert!(cfg.check().is_ok());
    }

    #[test]
    fn brand_domains_must_be_bare_lower_case_hosts() {
        let ok: Config = toml::from_str(
            "[web]
dir = \"web/dist\"
[web.domains]
\"talyon.example\" = \"talyon\"",
        )
        .unwrap();
        ok.check().unwrap();
        assert_eq!(
            ok.web.domains.get("talyon.example").map(String::as_str),
            Some("talyon")
        );
        for bad in [
            "\"Talyon.example\" = \"talyon\"",
            "\"talyon.example:443\" = \"talyon\"",
            "\"talyon.example\" = \"../x\"",
        ] {
            let cfg: Config = toml::from_str(&format!(
                "[web.domains]
{bad}"
            ))
            .unwrap();
            assert!(cfg.check().is_err(), "{bad}");
        }
        assert!(
            Config::default().web.dir.is_none(),
            "no site unless asked for"
        );
    }
}
