//! Explicitly started native Telegram ingestion; no automatic startup or login retry.
mod native;
use crate::engine::Engine;
use crate::signals::inbox::Inbound;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

#[derive(Clone, Serialize)]
pub struct Chat {
    pub id: i64,
    pub title: String,
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub running: bool,
    pub request_pending: bool,
    pub authorization: String,
    pub connection: String,
    /// When Telegram is waiting for another device to confirm, this is the
    /// `tg://login?token=…` link to render as a QR code. Scanning it in the
    /// Telegram app signs in without a phone number or a texted code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_link: Option<String>,
    pub error: Option<String>,
    pub retry_after_ms: i64,
    pub received: u64,
    pub historical: u64,
    pub unsupported: u64,
    pub chats: Vec<Chat>,
    pub user_id: Option<i64>,
    pub user_name: Option<String>,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Every field is optional: the desk can hold the API credentials and mint
    /// its own storage key, so connecting is one tap rather than three secrets
    /// typed on a phone. Anything supplied here still wins.
    Start {
        #[serde(default)]
        api_id: Option<i32>,
        #[serde(default)]
        api_hash: Option<String>,
        #[serde(default)]
        database_key: Option<String>,
    },
    /// Start the scan-to-sign-in flow instead of phone + code.
    Qr,
    Chats,
    Phone {
        value: String,
    },
    Code {
        value: String,
    },
    Password {
        value: String,
    },
    Email {
        value: String,
    },
    EmailCode {
        value: String,
    },
    Stop,
}
pub struct Controller {
    status: Arc<Mutex<Status>>,
    sender: Mutex<Option<mpsc::SyncSender<Action>>>,
    data_dir: Option<PathBuf>,
    engine: Arc<Engine>,
}
static RECEIVER: OnceLock<Mutex<()>> = OnceLock::new();
impl Controller {
    pub fn new(engine: Arc<Engine>, data_dir: Option<PathBuf>) -> Arc<Self> {
        let retry_after_ms = engine
            .ledger
            .kv_get("telegram_retry_after_ms")
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Arc::new(Self {
            engine,
            data_dir,
            status: Arc::new(Mutex::new(Status {
                authorization: "stopped".into(),
                retry_after_ms,
                ..Default::default()
            })),
            sender: Mutex::new(None),
        })
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
    pub fn action(&self, action: Action) -> Result<(), String> {
        if let Action::Start {
            api_id: req_id,
            api_hash: ref req_hash,
            database_key: ref req_key,
        } = action
        {
            let directory = self
                .data_dir
                .as_ref()
                .ok_or("native Telegram storage is not configured")?
                .join("telegram-native");
            // What the caller sent wins; otherwise the desk's own configuration,
            // so a phone does not have to carry the installer's credentials.
            let api_id = req_id
                .filter(|v| *v > 0)
                .or_else(|| {
                    std::env::var("TELEGRAM_API_ID")
                        .ok()
                        .and_then(|v| v.parse().ok())
                })
                .unwrap_or(0);
            let api_hash = req_hash
                .clone()
                .filter(|v| !v.is_empty())
                .or_else(|| std::env::var("TELEGRAM_API_HASH").ok())
                .unwrap_or_default();
            // The storage key protects local Telegram data on this machine. It
            // is not a password anyone needs to remember, so the desk mints one
            // and keeps it — a human choosing it was pure friction.
            let database_key = match req_key.clone().filter(|v| v.len() >= 16) {
                Some(k) => k,
                None => match std::env::var("TELEGRAM_DB_KEY")
                    .ok()
                    .filter(|v| v.len() >= 16)
                {
                    Some(k) => k,
                    None => resolve_storage_key(&directory)?,
                },
            };
            let api_hash = api_hash.as_str();
            let database_key = database_key.as_str();
            if api_id <= 0
                || api_hash.len() != 32
                || !api_hash.bytes().all(|b| b.is_ascii_hexdigit())
                || database_key.len() < 16
            {
                return Err("This engine has no Telegram API credentials configured. Set TELEGRAM_API_ID and TELEGRAM_API_HASH on the desk, or supply them with the request.".into());
            }
            let mut status = self.status.lock().unwrap();
            if status.running {
                return Err(
                    "native Telegram is already running; do not start a second session".into(),
                );
            }
            if status.retry_after_ms > crate::engine::now_ms() {
                return Err("Telegram has requested a wait; login remains paused".into());
            }
            // The worker gets what we resolved, never the caller's blanks.
            let action = Action::Start {
                api_id: Some(api_id),
                api_hash: Some(api_hash.to_string()),
                database_key: Some(database_key.to_string()),
            };
            let library = std::env::var_os("CORE_TDLIB_PATH")
                .map(PathBuf::from)
                .or_else(|| cfg!(target_os = "android").then(|| PathBuf::from("libtdjson.so")))
                .ok_or("install TDLib and configure CORE_TDLIB_PATH first")?;
            // No credentials are persisted by the app or included in Debug/log output.
            let (tx, rx) = mpsc::sync_channel(8);
            *self.sender.lock().unwrap() = Some(tx);
            status.running = true;
            status.error = None;
            status.authorization = "starting".into();
            status.chats.clear();
            status.user_id = None;
            status.user_name = None;
            status.qr_link = None;
            drop(status);
            let status = self.status.clone();
            let engine = self.engine.clone();
            let runtime = tokio::runtime::Handle::current();
            std::thread::Builder::new()
                .name("native-telegram".into())
                .spawn(move || {
                    let result = worker(library, directory, action, rx, &status, engine, runtime);
                    let mut s = status.lock().unwrap();
                    s.running = false;
                    s.request_pending = false;
                    s.authorization = "stopped".into();
                    if let Err(error) = result {
                        s.error = Some(error);
                    }
                })
                .map_err(|_| {
                    self.status.lock().unwrap().running = false;
                    "could not start native Telegram worker".to_string()
                })?;
            Ok(())
        } else {
            let mut status = self.status.lock().unwrap();
            if !matches!(action, Action::Stop) {
                if !status.running {
                    return Err("native Telegram is stopped".into());
                }
                if status.request_pending {
                    return Err("Telegram request already pending".into());
                }
                if status.retry_after_ms > crate::engine::now_ms() {
                    return Err("Telegram has requested a wait; login remains paused".into());
                }
                auth_request(&action, &status.authorization)?;
            }
            let is_auth = !matches!(action, Action::Stop);
            self.sender
                .lock()
                .unwrap()
                .as_ref()
                .ok_or("native Telegram is stopped")?
                .try_send(action)
                .map_err(|_| "Telegram request already pending or worker stopped".to_string())?;
            if is_auth {
                status.request_pending = true;
                status.error = None;
            }
            Ok(())
        }
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        if let Some(tx) = self.sender.lock().unwrap().as_ref() {
            let _ = tx.try_send(Action::Stop);
        }
    }
}

fn text(content: &Value) -> Option<&str> {
    let kind = content["@type"].as_str()?;
    if kind == "messageText" {
        content["text"]["text"].as_str()
    } else if matches!(
        kind,
        "messagePhoto" | "messageVideo" | "messageDocument" | "messageAnimation"
    ) {
        content["caption"]["text"].as_str()
    } else {
        None
    }
}
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}
/// TDLib message IDs are local 20-bit-shifted IDs, unlike Telegram's server IDs
/// used by Telethon. Canonicalise them before duplicate/basket attribution.
fn server_message_id(v: &Value) -> Option<i64> {
    let id = number(v)?;
    (id > 0 && id & ((1 << 20) - 1) == 0).then_some(id >> 20)
}
/// The forum topic a message is in. TDLib counts topics by the server's own id
/// here, so it needs no shift; channel comments and direct messages have
/// topics of other kinds, which are not forum topics.
fn forum_topic(v: &Value) -> Option<i64> {
    (v["@type"] == "messageTopicForum")
        .then(|| number(&v["forum_topic_id"]))
        .flatten()
        .filter(|t| *t > 0)
}
/// A topic's group, id and title, from `forumTopicInfo`.
fn topic_title(info: &Value) -> Option<((i64, i64), String)> {
    let name = info["name"].as_str().map(str::trim)?;
    let key = (number(&info["chat_id"])?, number(&info["forum_topic_id"])?);
    (!name.is_empty()).then(|| (key, name.to_string()))
}
/// How long after it was posted a message about a trade already on still counts.
const LATE_MS: i64 = 24 * 60 * 60 * 1000;
/// What to do with a message by when it was posted.
#[derive(Debug, PartialEq)]
enum Arrival {
    /// Posted while this reader was up.
    Live,
    /// Posted while it was down: it may close a trade, never open one.
    Late,
    History,
}
fn arrival(at_ms: i64, started: i64, now: i64) -> Arrival {
    if at_ms >= started {
        Arrival::Live
    } else if now - at_ms <= LATE_MS {
        Arrival::Late
    } else {
        Arrival::History
    }
}
pub fn message(v: &Value) -> Option<Inbound> {
    if v["is_outgoing"].as_bool() == Some(true) {
        return None;
    }
    let channel_id = number(&v["chat_id"])?;
    let message_id = server_message_id(&v["id"])?;
    let reply = &v["reply_to"];
    // An external-chat reply cannot identify a basket in this channel.
    let reply_to = if reply["@type"] == "messageReplyToMessage"
        && number(&reply["chat_id"]).is_none_or(|id| id == 0 || id == channel_id)
    {
        Some(server_message_id(&reply["message_id"]).unwrap_or(-1))
    } else if reply.is_object() {
        Some(-1)
    } else {
        None
    };
    Some(Inbound {
        source: Some(crate::signals::inbox::Source::PrivateTelegram),
        channel_id,
        channel: String::new(),
        message_id,
        reply_to,
        edited: false,
        at_ms: number(&v["date"])?.checked_mul(1000)?,
        text: text(&v["content"])?.to_string(),
        voice: false,
        topic_id: forum_topic(&v["topic_id"]),
        topic: None,
        late: false,
    })
}
fn auth_request(action: &Action, state: &str) -> Result<Value, String> {
    match (action, state) {
        (Action::Chats, "authorizationStateReady") => {
            Ok(json!({"@type":"loadChats","chat_list":{"@type":"chatListMain"},"limit":100}))
        }
        (Action::Qr, "authorizationStateWaitPhoneNumber") => {
            Ok(json!({"@type":"requestQrCodeAuthentication","other_user_ids":[]}))
        }
        (
            Action::Phone { value },
            "authorizationStateWaitPhoneNumber" | "authorizationStateWaitOtherDeviceConfirmation",
        ) => Ok(json!({"@type":"setAuthenticationPhoneNumber","phone_number":value})),
        (Action::Code { value }, "authorizationStateWaitCode") => {
            Ok(json!({"@type":"checkAuthenticationCode","code":value}))
        }
        (Action::Password { value }, "authorizationStateWaitPassword") => {
            Ok(json!({"@type":"checkAuthenticationPassword","password":value}))
        }
        (Action::Email { value }, "authorizationStateWaitEmailAddress") => {
            Ok(json!({"@type":"setAuthenticationEmailAddress","email_address":value}))
        }
        (Action::EmailCode { value }, "authorizationStateWaitEmailCode") => Ok(
            json!({"@type":"checkAuthenticationEmailCode","code":{"@type":"emailAddressAuthenticationCode","code":value}}),
        ),
        _ => Err("authentication action does not match Telegram's current state".into()),
    }
}
fn base64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as usize;
        let b = *chunk.get(1).unwrap_or(&0) as usize;
        let c = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(A[a >> 2] as char);
        out.push(A[((a & 3) << 4) | (b >> 4)] as char);
        out.push(if chunk.len() > 1 {
            A[((b & 15) << 2) | (c >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            A[c & 63] as char
        } else {
            '='
        });
    }
    out
}
fn worker(
    path: PathBuf,
    directory: PathBuf,
    start: Action,
    rx: mpsc::Receiver<Action>,
    status: &Arc<Mutex<Status>>,
    engine: Arc<Engine>,
    runtime: tokio::runtime::Handle,
) -> Result<(), String> {
    let _single = RECEIVER
        .get_or_init(|| Mutex::new(()))
        .try_lock()
        .map_err(|_| "another TDLib receive loop already owns this process")?;
    let api = native::Library::load(&path)?;
    std::fs::create_dir_all(&directory).map_err(|_| "cannot create native Telegram storage")?;
    let Action::Start {
        api_id,
        api_hash,
        database_key,
    } = start
    else {
        return Err("missing start parameters".into());
    };
    // `action()` resolves these before spawning, so they are always present.
    let api_id = api_id.ok_or("missing Telegram API id")?;
    let api_hash = api_hash.ok_or("missing Telegram API hash")?;
    let database_key = database_key.ok_or("missing Telegram storage key")?;
    api.quiet();
    let client = api.create();
    // Even an I/O/parser error must close TDLib before releasing its receive owner.
    struct CloseGuard<'a> {
        api: &'a native::Library,
        id: i32,
        closed: bool,
    }
    impl Drop for CloseGuard<'_> {
        fn drop(&mut self) {
            if self.closed {
                return;
            }
            let _ = self.api.send(self.id, &json!({"@type":"close"}));
            loop {
                if let Ok(Some(v)) = self.api.receive() {
                    if number(&v["@client_id"]) == Some(self.id as i64)
                        && v["authorization_state"]["@type"] == "authorizationStateClosed"
                    {
                        break;
                    }
                }
            }
        }
    }
    let mut close_guard = CloseGuard {
        api: &api,
        id: client,
        closed: false,
    };
    let mut parameters = Some(
        json!({"@type":"setTdlibParameters","use_test_dc":false,"database_directory":directory,
        "database_encryption_key":base64(database_key.as_bytes()),"use_file_database":false,"use_chat_info_database":true,
        "use_message_database":true,"use_secret_chats":false,"api_id":api_id,"api_hash":api_hash,
        "system_language_code":"en","device_model":"Talyon Native","system_version":std::env::consts::OS,"application_version":"0.1"}),
    );
    api.send(client, &json!({"@type":"getAuthorizationState"}))?;
    let started = crate::engine::now_ms();
    let mut titles = BTreeMap::new();
    // Forum topics' titles, and the ones asked for: each is asked once.
    let mut topics: BTreeMap<(i64, i64), String> = BTreeMap::new();
    let mut asked = std::collections::BTreeSet::new();
    let mut chat_pages = 0;
    let mut closing = false;
    let mut auth_pending = false;
    loop {
        match rx.try_recv() {
            Ok(Action::Stop) | Err(mpsc::TryRecvError::Disconnected) if !closing => {
                api.send(client, &json!({"@type":"close"}))?;
                closing = true;
            }
            Ok(action) if !closing => {
                let s = status.lock().unwrap().clone();
                if auth_pending || s.retry_after_ms > crate::engine::now_ms() {
                    let mut status = status.lock().unwrap();
                    status.request_pending = auth_pending;
                    status.error = Some("Request pending or Telegram wait still active".into());
                } else {
                    match auth_request(&action, &s.authorization) {
                        Ok(mut request) => {
                            request["@extra"] = json!("owner_auth");
                            api.send(client, &request)?;
                            auth_pending = true;
                            status.lock().unwrap().error = None;
                        }
                        Err(e) => {
                            let mut status = status.lock().unwrap();
                            status.request_pending = false;
                            status.error = Some(e);
                        }
                    }
                }
            }
            _ => {}
        }
        let Some(v) = api.receive()? else {
            continue;
        };
        if number(&v["@client_id"]).is_some_and(|id| id != client as i64) {
            continue;
        }
        if v["@extra"] == "owner_auth" {
            auth_pending = false;
            status.lock().unwrap().request_pending = false;
        }
        match v["@type"].as_str().unwrap_or("") {
            "updateAuthorizationState" => {
                let state = v["authorization_state"]["@type"]
                    .as_str()
                    .unwrap_or("unknown");
                {
                    let mut status = status.lock().unwrap();
                    status.authorization = state.into();
                    status.request_pending = false;
                    // The scan link only exists while Telegram waits for the
                    // other device; anywhere else it is stale and must go.
                    status.qr_link = if state == "authorizationStateWaitOtherDeviceConfirmation" {
                        v["authorization_state"]["link"]
                            .as_str()
                            .map(str::to_string)
                    } else {
                        None
                    };
                }
                auth_pending = false;
                if state == "authorizationStateReady" && !closing {
                    api.send(client, &json!({"@type":"getMe","@extra":"owner_identity"}))?;
                    api.send(client, &json!({"@type":"loadChats","chat_list":{"@type":"chatListMain"},"limit":100,"@extra":"owner_chats"}))?;
                }
                if state == "authorizationStateClosed" {
                    close_guard.closed = true;
                    return Ok(());
                }
                if state == "authorizationStateWaitTdlibParameters" && !closing {
                    if let Some(mut p) = parameters.take() {
                        p["@extra"] = json!("owner_auth");
                        api.send(client, &p)?;
                        auth_pending = true;
                    }
                }
            }
            "updateConnectionState" => {
                status.lock().unwrap().connection =
                    v["state"]["@type"].as_str().unwrap_or("unknown").into()
            }
            "user" if v["@extra"] == "owner_identity" => {
                let mut s = status.lock().unwrap();
                s.user_id = number(&v["id"]);
                s.user_name = Some(
                    format!(
                        "{} {}",
                        v["first_name"].as_str().unwrap_or(""),
                        v["last_name"].as_str().unwrap_or("")
                    )
                    .trim()
                    .to_string(),
                );
            }
            // One page of chats came; the next, until Telegram says 404. A
            // channel past the first hundred could not be found or added.
            "ok" if v["@extra"] == "owner_chats" && !closing => {
                chat_pages += 1;
                if chat_pages < 20 {
                    api.send(client, &json!({"@type":"loadChats","chat_list":{"@type":"chatListMain"},"limit":100,"@extra":"owner_chats"}))?;
                }
            }
            "updateForumTopicInfo" | "forumTopic" => {
                if let Some((key, name)) = topic_title(&v["info"]) {
                    topics.insert(key, name);
                }
            }
            // A topic's title is a nicety: without it the topic is "Topic 6".
            "error" if v["@extra"] == "topic_title" => {}
            "error"
                if v["code"] == 404
                    && (v["@extra"] == "owner_chats" || v["@extra"] == "owner_auth") => {}
            "error" => {
                let mut s = status.lock().unwrap();
                let code = v["code"].as_i64().unwrap_or(0);
                let raw = v["message"].as_str().unwrap_or("");
                let wait = raw
                    .strip_prefix("FLOOD_WAIT_")
                    .and_then(|n| n.parse::<i64>().ok())
                    .unwrap_or(if code == 429 { 60 } else { 0 })
                    .clamp(0, 86400 * 30);
                s.retry_after_ms = s.retry_after_ms.max(crate::engine::now_ms() + wait * 1000);
                engine
                    .ledger
                    .kv_set("telegram_retry_after_ms", &s.retry_after_ms.to_string())
                    .map_err(|_| "cannot persist Telegram cooldown")?;
                s.error = Some(format!(
                    "Telegram request failed ({code}); paused for owner action"
                ));
                if code == 401 || code == 406 {
                    api.send(client, &json!({"@type":"close"}))?;
                    closing = true;
                }
                // No automatic authentication retries, including invalid session keys.
            }
            "updateNewChat" => {
                if let Some(id) = number(&v["chat"]["id"]) {
                    let title = v["chat"]["title"].as_str().unwrap_or("").to_string();
                    titles.insert(id, title.clone());
                    if matches!(
                        v["chat"]["type"]["@type"].as_str(),
                        Some("chatTypeSupergroup" | "chatTypeBasicGroup")
                    ) {
                        let mut s = status.lock().unwrap();
                        if let Some(chat) = s.chats.iter_mut().find(|c| c.id == id) {
                            chat.title = title;
                        } else if s.chats.len() < 2000 {
                            s.chats.push(Chat { id, title });
                        }
                        s.chats.sort_by(|a, b| a.title.cmp(&b.title));
                    }
                }
            }
            "updateChatTitle" => {
                if let Some(id) = number(&v["chat_id"]) {
                    let title = v["title"].as_str().unwrap_or("").to_string();
                    titles.insert(id, title.clone());
                    if let Some(chat) = status.lock().unwrap().chats.iter_mut().find(|c| c.id == id)
                    {
                        chat.title = title;
                    }
                }
            }
            "updateNewMessage" if !closing => {
                if let Some(mut msg) = message(&v["message"]) {
                    if !engine
                        .settings()
                        .signal_channels
                        .iter()
                        .any(|c| c.id == msg.channel_id)
                    {
                        continue;
                    }
                    msg.channel = titles.get(&msg.channel_id).cloned().unwrap_or_default();
                    if let Some(t) = msg.topic_id {
                        let key = (msg.channel_id, t);
                        msg.topic = topics.get(&key).cloned();
                        if msg.topic.is_none() && asked.insert(key) {
                            api.send(client, &json!({"@type":"getForumTopic","chat_id":key.0,"forum_topic_id":t,"@extra":"topic_title"}))?;
                        }
                    }
                    let arrived = arrival(msg.at_ms, started, crate::engine::now_ms());
                    msg.late = arrived == Arrival::Late;
                    if arrived == Arrival::History || v["message"]["sending_state"].is_object() {
                        archive(&engine, &msg, "historical; never dispatched")?;
                        status.lock().unwrap().historical += 1;
                    } else {
                        runtime.block_on(engine.on_signal(msg));
                        status.lock().unwrap().received += 1;
                    }
                } else {
                    status.lock().unwrap().unsupported += 1;
                }
            }
            "updateMessageContent" if !closing => {
                let Some(chat) = number(&v["chat_id"]) else {
                    continue;
                };
                let Some(id) = server_message_id(&v["message_id"]) else {
                    continue;
                };
                if !engine
                    .settings()
                    .signal_channels
                    .iter()
                    .any(|c| c.id == chat)
                {
                    continue;
                }
                let Some(content) = text(&v["new_content"]) else {
                    status.lock().unwrap().unsupported += 1;
                    continue;
                };
                // Resolve edits from durable source records; never guess a parent or
                // fetch channel history automatically to manufacture missing context.
                if let Some(mut msg) = engine
                    .ledger
                    .signal_message(&engine.signal_account(), chat, id)
                    .map_err(|_| "cannot read source journal")?
                {
                    if msg.at_ms < started {
                        status.lock().unwrap().historical += 1;
                        continue;
                    }
                    msg.text = content.into();
                    msg.edited = true;
                    runtime.block_on(engine.on_signal(msg));
                    status.lock().unwrap().received += 1;
                } else {
                    status.lock().unwrap().unsupported += 1;
                }
            }
            _ => {}
        }
    }
}
fn archive(engine: &Engine, msg: &Inbound, reason: &str) -> Result<(), String> {
    let receipt = engine
        .ledger
        .receive_signal(&engine.signal_account(), msg, crate::engine::now_ms())
        .map_err(|_| "cannot persist Telegram message")?;
    if let crate::signals::journal::Receipt::Fresh(id) = receipt {
        engine
            .ledger
            .finish_signal(
                id,
                &crate::signals::engine_ops::Handled::Ignored {
                    reason: reason.into(),
                },
            )
            .map_err(|_| "cannot persist Telegram outcome")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn queued_controller() -> (Arc<Controller>, mpsc::Receiver<Action>) {
        let engine = Engine::new(
            "telegram-offline-test",
            crate::settings::Settings::default(),
            Arc::new(crate::ledger::Ledger::open_memory().unwrap()),
            Arc::new(crate::candles::BarStore::open_memory().unwrap()),
            Arc::new(crate::transport::sim::SimTransport::default()),
        );
        let controller = Controller::new(engine, None);
        let (tx, rx) = mpsc::sync_channel(8);
        *controller.sender.lock().unwrap() = Some(tx);
        {
            let mut status = controller.status.lock().unwrap();
            status.running = true;
            status.authorization = "authorizationStateWaitCode".into();
        }
        (controller, rx)
    }

    #[test]
    fn duplicate_login_submissions_are_blocked_before_the_worker_reads_them() {
        let (controller, rx) = queued_controller();
        let code = || Action::Code {
            value: "12345".into(),
        };
        controller.action(code()).unwrap();
        assert!(controller.status().request_pending);
        assert!(controller.action(code()).is_err());
        assert!(matches!(rx.try_recv().unwrap(), Action::Code { .. }));
        assert!(rx.try_recv().is_err());
        controller.action(Action::Stop).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Action::Stop));
    }

    #[test]
    fn paused_and_wrong_step_requests_never_reach_the_worker() {
        let (controller, rx) = queued_controller();
        assert!(
            controller
                .action(Action::Phone {
                    value: "+447700900123".into()
                })
                .is_err()
        );
        assert!(!controller.status().request_pending);
        controller.status.lock().unwrap().retry_after_ms = crate::engine::now_ms() + 60_000;
        assert!(
            controller
                .action(Action::Code {
                    value: "12345".into()
                })
                .is_err()
        );
        assert!(rx.try_recv().is_err());
        controller.action(Action::Stop).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Action::Stop));
    }

    #[test]
    fn native_telegram_canonical_ids_and_captions_match_existing_ingestion() {
        let input = json!({"id":42_i64<<20,"chat_id":-100123,"date":1000,"content":{"@type":"messagePhoto","caption":{"text":"buy gold 2000"}},
            "reply_to":{"@type":"messageReplyToMessage","chat_id":-100123,"message_id":41_i64<<20}});
        let m = message(&input).unwrap();
        assert_eq!(m.message_id, 42);
        assert_eq!(m.reply_to, Some(41));
        assert_eq!(m.text, "buy gold 2000");
    }
    #[test]
    fn native_telegram_cross_chat_replies_never_fall_back_to_latest_basket() {
        let mut input = json!({"id":42_i64<<20,"chat_id":-100123,"date":1000,"content":{"@type":"messageText","text":{"text":"close all"}},
            "reply_to":{"@type":"messageReplyToMessage","chat_id":-100999,"message_id":41_i64<<20}});
        assert_eq!(message(&input).unwrap().reply_to, Some(-1));
        input["reply_to"]["chat_id"] = json!(-100123);
        input["reply_to"]["message_id"] = json!((41_i64 << 20) + 1);
        assert_eq!(message(&input).unwrap().reply_to, Some(-1));
    }
    #[test]
    fn native_telegram_reads_the_forum_topic_and_its_title() {
        let mut m = json!({"id": 5i64 << 20, "chat_id": -1001000000001i64, "date": 1_790_000_000,
            "topic_id": {"@type": "messageTopicForum", "forum_topic_id": 19},
            "content": {"@type": "messageText", "text": {"text": "Close trade"}}});
        assert_eq!(message(&m).unwrap().topic_id, Some(19));
        m["topic_id"] = json!({"@type": "messageTopicThread", "message_thread_id": 19i64 << 20});
        assert_eq!(message(&m).unwrap().topic_id, None);
        m["topic_id"] = Value::Null;
        assert_eq!(message(&m).unwrap().topic_id, None);
        assert_eq!(
            topic_title(
                &json!({"chat_id": -1001000000001i64, "forum_topic_id": 19, "name": " ONYX "})
            ),
            Some(((-1001000000001, 19), "ONYX".into()))
        );
        assert_eq!(
            topic_title(&json!({"chat_id": 1, "forum_topic_id": 2, "name": ""})),
            None
        );
    }

    #[test]
    fn a_message_from_before_the_reader_started_is_late_for_a_day() {
        let (started, day) = (2_000_000_000, 24 * 60 * 60 * 1000);
        let now = started + 5_000;
        assert_eq!(arrival(started, started, now), Arrival::Live);
        assert_eq!(arrival(started - 1, started, now), Arrival::Late);
        assert_eq!(arrival(now - day, started, now), Arrival::Late);
        assert_eq!(arrival(now - day - 1, started, now), Arrival::History);
    }

    #[test]
    fn native_telegram_does_not_accept_a_code_in_the_wrong_auth_state() {
        assert!(
            auth_request(
                &Action::Code {
                    value: "12345".into()
                },
                "authorizationStateReady"
            )
            .is_err()
        );
        assert!(
            auth_request(
                &Action::Code {
                    value: "12345".into()
                },
                "authorizationStateWaitCode"
            )
            .is_ok()
        );
    }
    #[test]
    fn native_telegram_rejects_local_unsent_ids_and_voice_without_text() {
        let input = json!({"id":(42_i64<<20)+1,"chat_id":-100123,"date":1000,"content":{"@type":"messageText","text":{"text":"buy gold"}}});
        assert!(message(&input).is_none());
        assert!(text(&json!({"@type":"messageVoiceNote"})).is_none());
    }
    #[test]
    fn native_telegram_allows_switching_from_qr_to_phone_number() {
        let req = auth_request(
            &Action::Phone {
                value: "+447700900123".into(),
            },
            "authorizationStateWaitOtherDeviceConfirmation",
        )
        .expect("TDLib supports setAuthenticationPhoneNumber from WaitOtherDeviceConfirmation");
        assert_eq!(req["@type"], "setAuthenticationPhoneNumber");
        assert_eq!(req["phone_number"], "+447700900123");
    }
    #[test]
    fn native_telegram_key_encoding_is_standard_base64() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
    }
}

/// The key protecting local Telegram storage on this machine.
///
/// It exists to encrypt TDLib's database, not to be remembered by anyone, so
/// the desk mints one on first use and keeps it beside that database. Making a
/// person invent and retype a sixteen-character secret on a phone bought no
/// security — the file sits next to the data it protects either way.
fn resolve_storage_key(directory: &std::path::Path) -> Result<String, String> {
    let path = directory.join("storage.key");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim().to_string();
        if existing.len() >= 16 {
            return Ok(existing);
        }
    }
    std::fs::create_dir_all(directory).map_err(|e| format!("telegram storage directory: {e}"))?;
    // 32 hex characters from the OS generator.
    let mut bytes = [0u8; 16];
    getrandom_bytes(&mut bytes)?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(&path, &key).map_err(|e| format!("telegram storage key: {e}"))?;
    Ok(key)
}

fn getrandom_bytes(out: &mut [u8]) -> Result<(), String> {
    use rand::RngCore;
    rand::thread_rng().fill_bytes(out);
    Ok(())
}
