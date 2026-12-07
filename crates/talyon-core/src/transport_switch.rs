//! Choosing how a desk engine reaches the broker: MT5 web terminal or native MT5.
//!
//! Every connection the desk can use is built from its environment once, at
//! boot, so the API only ever carries a mode name, never a credential. A switch
//! is refused unless it is safe to leave the current connection: the engine is
//! disarmed, no broker command is unconfirmed and every open position already
//! has its stop at the broker. The chosen mode is recorded (without secrets) in
//! the data directory, so the next start comes back on it.

use crate::engine::Engine;
use crate::model::AccountSnapshot;
use crate::settings::TransportConfig;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    Bridge,
    Webterm,
    Native,
    Sim,
}

impl TransportMode {
    pub const SELECTABLE: [TransportMode; 2] = [TransportMode::Webterm, TransportMode::Native];

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bridge" => Some(Self::Bridge),
            "webterm" | "web_term" | "web-terminal" | "web_terminal" => Some(Self::Webterm),
            "native" | "mt5-native" | "mt5_native" => Some(Self::Native),
            "sim" => Some(Self::Sim),
            _ => None,
        }
    }

    pub fn of(cfg: &TransportConfig) -> Self {
        match cfg {
            TransportConfig::Bridge { .. } => Self::Bridge,
            TransportConfig::WebTerm { .. } => Self::Webterm,
            TransportConfig::Mt5Native { .. } => Self::Native,
            TransportConfig::Sim => Self::Sim,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bridge => "bridge",
            Self::Webterm => "webterm",
            Self::Native => "native",
            Self::Sim => "sim",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bridge => "MT5 bridge",
            Self::Webterm => "MT5 web terminal",
            Self::Native => "Native MT5",
            Self::Sim => "Simulator",
        }
    }
}

/// Every connection this desk is configured for.
#[derive(Debug, Clone, Default)]
pub struct DeskTransports {
    pub webterm: Option<TransportConfig>,
    pub native: Option<TransportConfig>,
}

impl DeskTransports {
    pub fn from_env() -> Self {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let text = |k: &str| get(k).map(|v| v.trim().to_string()).unwrap_or_default();
        let login = get("MT5_LOGIN")
            .or_else(|| get("MT5_ACCOUNT"))
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let webterm = TransportConfig::WebTerm {
            login,
            password: get("MT5_PASSWORD").unwrap_or_default(),
            server: text("MT5_SERVER"),
        };
        let native = TransportConfig::Mt5Native {
            address: text("MT5_ADDRESS"),
            login,
            password: get("MT5_PASSWORD").unwrap_or_default(),
            client_build: get("MT5_BUILD")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(6182),
            login_profile_path: text("MT5_LOGIN_PROFILE"),
            server: text("MT5_SERVER"),
        };
        Self {
            webterm: Some(webterm),
            native: Some(native),
        }
    }

    pub fn config(&self, mode: TransportMode) -> Option<TransportConfig> {
        match mode {
            // Preserve the retired choice so startup reports it instead of
            // silently substituting another transport or saved credentials.
            TransportMode::Bridge => Some(TransportConfig::Bridge {
                url: String::new(),
                token: String::new(),
            }),
            TransportMode::Webterm => self.webterm.clone(),
            TransportMode::Native => self.native.clone(),
            TransportMode::Sim => Some(TransportConfig::Sim),
        }
    }

    /// Whether `mode` has what it needs to connect, and if not, what is missing.
    pub fn readiness(&self, mode: TransportMode) -> Result<(), String> {
        match self.config(mode) {
            None => Err(format!("{} is not configured on this desk", mode.label())),
            Some(cfg) => ready(&cfg),
        }
    }
}

pub fn ready(cfg: &TransportConfig) -> Result<(), String> {
    match cfg {
        TransportConfig::Sim => Err("the simulator is not a broker connection".into()),
        TransportConfig::Bridge { .. } => {
            Err("the MT5 terminal bridge is retired; choose native MT5, which places trades".into())
        }
        TransportConfig::WebTerm {
            login,
            password,
            server,
        } => {
            if *login == 0 || password.is_empty() || server.trim().is_empty() {
                Err("needs MT5_ACCOUNT, MT5_PASSWORD and MT5_SERVER".into())
            } else {
                Ok(())
            }
        }
        TransportConfig::Mt5Native {
            address,
            login,
            password,
            login_profile_path,
            server,
            ..
        } => {
            if !cfg!(feature = "mt5-native-transport") {
                return Err(
                    "this gd-cored was built without the mt5-native-transport feature".into(),
                );
            }
            if *login == 0 || password.is_empty() || server.trim().is_empty() {
                return Err("needs MT5_ACCOUNT, MT5_PASSWORD and MT5_SERVER".into());
            }
            if address.trim().is_empty() {
                return Err("needs MT5_ADDRESS (the broker's host:port)".into());
            }
            if login_profile_path.trim().is_empty() || !Path::new(login_profile_path).is_file() {
                return Err(
                    "needs MT5_LOGIN_PROFILE: import this account's connection profile first"
                        .into(),
                );
            }
            Ok(())
        }
    }
}

/// Why leaving the current connection now would be unsafe, or None if it is safe.
///
/// `snapshot` is the last account the current connection observed. Without one
/// the positions cannot be checked, so a user switch remains refused.
pub fn refusal(
    armed: bool,
    snapshot: Option<&AccountSnapshot>,
    uncertain: usize,
    current: TransportMode,
    target: TransportMode,
    target_ready: Result<(), String>,
) -> Option<String> {
    if target == TransportMode::Bridge {
        return Some(
            "the MT5 terminal bridge is retired; choose native MT5, which places trades".into(),
        );
    }
    if target == TransportMode::Sim {
        return Some("the simulator cannot be selected here".into());
    }
    if target == current {
        return Some(format!("already on {}", target.label()));
    }
    if let Err(why) = target_ready {
        return Some(format!("{} is not ready: {why}", target.label()));
    }
    if armed {
        return Some("disarm the engine first; nothing switches while it can trade".into());
    }
    if uncertain > 0 {
        return Some(format!(
            "{uncertain} broker command(s) are still unconfirmed; wait for them to settle"
        ));
    }
    match snapshot {
        Some(s) => {
            let bare: Vec<String> = s.positions.iter().filter(|p| p.sl <= 0.0).map(|p| format!("#{} {}", p.ticket, p.symbol)).collect();
            if !bare.is_empty() {
                return Some(format!("every position needs a stop at the broker before switching; none on {}", bare.join(", ")));
            }
            None
        }
        None => Some("the current connection has not seen the account, so its positions cannot be checked; reconnect or reconcile it before switching".into()),
    }
}

/// What was chosen last, kept beside the ledger. It holds no credentials.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub mode: TransportMode,
    #[serde(default)]
    pub previous: Option<TransportMode>,
    #[serde(default)]
    pub at_ms: i64,
    /// The outcome of the last switch: "connected", or why it was rolled back.
    #[serde(default)]
    pub note: String,
}

fn choice_path(data_dir: &Path) -> PathBuf {
    data_dir.join("transport.json")
}

pub fn load_choice(data_dir: &Path) -> Option<Choice> {
    let raw = std::fs::read_to_string(choice_path(data_dir)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_choice(data_dir: &Path, choice: &Choice) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = choice_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(choice).unwrap_or_default())?;
    std::fs::rename(tmp, path)
}

/// The mode a desk starts on: CORE_TRANSPORT if given, else the recorded
/// choice, else native MT5 (the web terminal cannot place trades yet). A
/// recorded retired mode is diagnosed at start.
pub fn startup_mode(env_choice: Option<&str>, data_dir: &Path) -> TransportMode {
    env_choice
        .and_then(TransportMode::parse)
        .or_else(|| load_choice(data_dir).map(|c| c.mode))
        .unwrap_or(TransportMode::Native)
}

/// Handed to the host by the desk daemon; its presence mounts `/transport`.
#[derive(Clone)]
pub struct Switcher {
    inner: Arc<Inner>,
}

struct Inner {
    transports: DeskTransports,
    current: TransportMode,
    data_dir: PathBuf,
    requests: mpsc::Sender<TransportMode>,
}

impl std::fmt::Debug for Switcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Switcher")
            .field("current", &self.inner.current)
            .finish_non_exhaustive()
    }
}

impl Switcher {
    pub fn new(
        transports: DeskTransports,
        current: TransportMode,
        data_dir: PathBuf,
    ) -> (Self, mpsc::Receiver<TransportMode>) {
        let (tx, rx) = mpsc::channel(1);
        (
            Self {
                inner: Arc::new(Inner {
                    transports,
                    current,
                    data_dir,
                    requests: tx,
                }),
            },
            rx,
        )
    }

    pub fn router(&self, engine: Arc<Engine>, token: String) -> Router {
        Router::new()
            .route("/transport", get(status).post(switch))
            .with_state(Ctx {
                switcher: self.clone(),
                engine,
                token,
            })
    }
}

#[derive(Clone)]
struct Ctx {
    switcher: Switcher,
    engine: Arc<Engine>,
    token: String,
}

fn authorized(ctx: &Ctx, headers: &HeaderMap) -> bool {
    ctx.token.is_empty()
        || headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| crate::api::tokens_equal(t, &ctx.token))
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "unauthorized"})),
    )
        .into_response()
}

async fn status(State(ctx): State<Ctx>, headers: HeaderMap) -> Response {
    if !authorized(&ctx, &headers) {
        return unauthorized();
    }
    let s = &ctx.switcher.inner;
    let modes: Vec<_> = TransportMode::SELECTABLE
        .iter()
        .map(|m| {
            let ready = s.transports.readiness(*m);
            json!({"mode": m.as_str(), "label": m.label(), "ready": ready.is_ok(), "detail": ready.err().unwrap_or_default()})
        })
        .collect();
    Json(json!({
        "current": s.current.as_str(),
        "engine_transport": ctx.engine.transport.name(),
        "modes": modes,
        "last": load_choice(&s.data_dir),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SwitchBody {
    mode: String,
}

async fn switch(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    Json(body): Json<SwitchBody>,
) -> Response {
    if !authorized(&ctx, &headers) {
        return unauthorized();
    }
    let s = &ctx.switcher.inner;
    let Some(target) = TransportMode::parse(&body.mode) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid", "detail": format!("unknown mode {}", body.mode)})),
        )
            .into_response();
    };
    let uncertain = ctx.engine.status().uncertain.len();
    let snapshot = ctx.engine.snapshot();
    if let Some(why) = refusal(
        ctx.engine.armed(),
        snapshot.as_ref(),
        uncertain,
        s.current,
        target,
        s.transports.readiness(target),
    ) {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "switch_refused", "detail": why})),
        )
            .into_response();
    }
    // A stored arm would re-arm the new engine on its first snapshot. The
    // switch is a deliberate change of how orders reach the broker, so the
    // owner arms again, on the new connection, having looked at it.
    ctx.engine.disarm("user");
    if s.requests.try_send(target).is_err() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "switch_refused", "detail": "a switch is already in progress"})),
        )
            .into_response();
    }
    tracing::warn!(target: "talyon_core::transport", from = s.current.as_str(), to = target.as_str(), "transport switch requested");
    let positions = snapshot.as_ref().map(|s| s.positions.len()).unwrap_or(0);
    let orders = snapshot.as_ref().map(|s| s.orders.len()).unwrap_or(0);
    (
        StatusCode::ACCEPTED,
        Json(json!({"switching_to": target.as_str(), "from": s.current.as_str(), "positions_before": positions, "orders_before": orders})),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Position, Side};

    fn account(stops: &[f64]) -> AccountSnapshot {
        let mut s = crate::transport::sim::SimTransport::new(1000.0).snapshot_sync();
        s.positions = stops
            .iter()
            .enumerate()
            .map(|(i, sl)| Position {
                ticket: i as i64 + 1,
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.01,
                price_open: 2000.0,
                sl: *sl,
                tp: 0.0,
                profit: 0.0,
                swap: 0.0,
                commission: 0.0,
                time_open: 0,
                comment: String::new(),
                magic: 0,
            })
            .collect();
        s
    }

    use TransportMode::*;

    #[test]
    fn a_protected_flat_or_stopped_account_may_switch() {
        assert_eq!(
            refusal(false, Some(&account(&[])), 0, Bridge, Native, Ok(())),
            None
        );
        assert_eq!(
            refusal(
                false,
                Some(&account(&[1990.0, 1980.0])),
                0,
                Bridge,
                Webterm,
                Ok(())
            ),
            None
        );
    }

    #[test]
    fn an_armed_engine_is_refused() {
        let why = refusal(true, Some(&account(&[])), 0, Bridge, Native, Ok(())).unwrap();
        assert!(why.contains("disarm"), "{why}");
    }

    #[test]
    fn a_position_without_a_broker_stop_is_refused_and_named() {
        let why = refusal(
            false,
            Some(&account(&[1990.0, 0.0])),
            0,
            Bridge,
            Native,
            Ok(()),
        )
        .unwrap();
        assert!(why.contains("#2 XAUUSD") && !why.contains("#1"), "{why}");
    }

    #[test]
    fn unconfirmed_commands_are_refused() {
        assert!(
            refusal(false, Some(&account(&[])), 2, Bridge, Webterm, Ok(()))
                .unwrap()
                .contains("unconfirmed")
        );
    }

    #[test]
    fn an_unready_target_says_what_is_missing() {
        let why = refusal(
            false,
            Some(&account(&[])),
            0,
            Bridge,
            Native,
            Err("needs MT5_ADDRESS".into()),
        )
        .unwrap();
        assert!(why.contains("needs MT5_ADDRESS"), "{why}");
    }

    #[test]
    fn with_no_account_seen_switches_remain_refused() {
        assert!(
            refusal(false, None, 0, Native, Bridge, Ok(()))
                .unwrap()
                .contains("retired")
        );
        assert!(refusal(false, None, 0, Native, Webterm, Ok(())).is_some());
    }

    #[test]
    fn switching_to_the_current_mode_or_the_simulator_is_refused() {
        assert!(refusal(false, Some(&account(&[])), 0, Native, Native, Ok(())).is_some());
        assert!(refusal(false, Some(&account(&[])), 0, Bridge, Sim, Ok(())).is_some());
    }

    #[test]
    fn modes_parse_from_every_spelling_the_desk_has_used() {
        for (text, mode) in [
            ("bridge", Bridge),
            ("webterm", Webterm),
            ("web_term", Webterm),
            ("mt5-native", Native),
            ("Native", Native),
        ] {
            assert_eq!(TransportMode::parse(text), Some(mode), "{text}");
        }
        assert_eq!(TransportMode::parse("fix"), None);
    }

    #[test]
    fn the_env_decides_first_then_the_recorded_choice_then_native() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(startup_mode(None, dir.path()), Native);
        save_choice(
            dir.path(),
            &Choice {
                mode: Webterm,
                previous: Some(Bridge),
                at_ms: 1,
                note: String::new(),
            },
        )
        .unwrap();
        assert_eq!(startup_mode(None, dir.path()), Webterm);
        assert_eq!(startup_mode(Some("native"), dir.path()), Native);
        let text = std::fs::read_to_string(dir.path().join("transport.json")).unwrap();
        assert!(!text.contains("password"), "{text}");
    }

    #[test]
    fn readiness_names_the_missing_pieces() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            DeskTransports::from_lookup(move |k| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == k)
                    .map(|(_, v)| v.to_string())
            })
        };
        let bare = env(&[]);
        assert!(bare.readiness(Bridge).is_err());
        assert!(
            bare.readiness(Webterm)
                .unwrap_err()
                .contains("MT5_PASSWORD")
        );
        assert!(bare.readiness(Native).is_err());
        let webterm = env(&[
            ("MT5_ACCOUNT", "123"),
            ("MT5_PASSWORD", "x"),
            ("MT5_SERVER", "Broker-Demo"),
        ]);
        assert!(webterm.readiness(Webterm).is_ok());
        let native = webterm.readiness(Native).unwrap_err();
        assert!(
            native.contains("MT5_ADDRESS") || native.contains("mt5-native-transport"),
            "{native}"
        );
    }
}
