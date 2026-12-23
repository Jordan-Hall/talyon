//! Order flow: exchange data through the shared engine (gd-orderflow), out
//! to members on the live stream, with a rolling window for history and replay.
//!
//! Why a hub module and not a service of its own: the brand switches, member
//! standing and the live stream already live here, so a frame reaches exactly
//! the members it should with no second sign-in and no second socket. The
//! ingest is still kept apart: the feeds run in their own tasks
//! ([`feeds`]), the engine is owned by one task, the window is capped in
//! bytes and minutes, and none of it starts unless `[orderflow] btc = true`.
//!
//! Delivery is lossy by design. Frames go out through a broadcast channel
//! per instrument; a member who falls behind loses order-flow frames (and is
//! told with a `gap` frame), never signals: the signal queue is separate and
//! is always served first.
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Value, json};
use talyon_orderflow::book::Gap;
use talyon_orderflow::detect::Mark;
use talyon_orderflow::dom::DomRow;
use talyon_orderflow::engine::{Config as EngineConfig, Output, TradeColumn, downsample_heat};
use talyon_orderflow::footprint::Bar;
use talyon_orderflow::frame::{Encoder, Kinds};
use talyon_orderflow::packed::PackedHeat;
use talyon_orderflow::tape::Print;
use talyon_orderflow::{Engine, MAX_VENUES, Normalized, VenueId, VenueMask};
use tokio::sync::broadcast;

pub mod feeds;
pub mod licence;

/// What the brand's usage report calls brand-licensed gold data.
pub const GOLD_PRODUCT: &str = "COMEX gold futures depth and trades";

/// Whether a symbol is gold (served only from a brand's own licensed feed).
pub fn is_gold(sym: &str) -> bool {
    sym.starts_with("XAU") || sym.starts_with("GC") || sym.starts_with("MGC")
}

/// Frames a subscriber may fall behind by before it skips ahead.
const LAG: usize = 2048;
/// The most backlog a subscriber can ask for.
pub const MAX_BACK_S: i64 = 3600;
/// The most frames one history answer carries.
pub const MAX_HISTORY_FRAMES: usize = 20_000;
/// With no exchange message for this long, the flow is not live: strategies
/// that read it are switched off and order-flow alerts pause. Bitcoin trades
/// every second on three venues, so a minute of silence is a stopped feed.
pub const LIVE_MS: i64 = 60_000;

/// An engine output as it is kept: four hours of them are the hub's largest
/// use of memory, so the heat columns (one a second, several KB each) are
/// packed and the common kinds do not pay for the size of the largest.
enum Kept {
    Heat(PackedHeat),
    Trades(TradeColumn),
    Prints(Vec<Print>),
    Mark(Mark),
    Other(Box<Output>),
}

/// One engine output, as the window keeps it.
pub struct Item {
    pub at_ms: i64,
    kept: Kept,
    kind: u8,
    bytes: usize,
}

impl Item {
    fn new(at_ms: i64, out: Output) -> Item {
        let kind = Kinds::of(&out);
        let kept = match out {
            Output::Heat(h) => Kept::Heat(PackedHeat::pack(&h)),
            Output::Trades(t) => Kept::Trades(t),
            Output::Prints(p) => Kept::Prints(p),
            Output::Mark(m) => Kept::Mark(m),
            o => Kept::Other(Box::new(o)),
        };
        let heap = match &kept {
            Kept::Heat(h) => h.bytes(),
            Kept::Trades(t) => t.rows.len() * 72,
            Kept::Prints(p) => p.len() * size_of::<Print>(),
            Kept::Mark(_) => 0,
            Kept::Other(o) => {
                size_of::<Output>()
                    + match &**o {
                        Output::Bar(b, _) => b.levels.len() * 72,
                        Output::Dom(d) => d.rows.len() * size_of::<DomRow>(),
                        _ => 64,
                    }
            }
        };
        Item {
            at_ms,
            kept,
            kind,
            bytes: size_of::<Item>() + heap,
        }
    }

    pub fn kind(&self) -> u8 {
        self.kind
    }

    /// The output itself (a packed or unboxed one is rebuilt).
    pub fn output(&self) -> Cow<'_, Output> {
        match &self.kept {
            Kept::Heat(h) => Cow::Owned(Output::Heat(h.unpack())),
            Kept::Trades(t) => Cow::Owned(Output::Trades(t.clone())),
            Kept::Prints(p) => Cow::Owned(Output::Prints(p.clone())),
            Kept::Mark(m) => Cow::Owned(Output::Mark(*m)),
            Kept::Other(o) => Cow::Borrowed(o),
        }
    }

    /// The mark, when it is one.
    pub fn mark(&self) -> Option<&Mark> {
        match &self.kept {
            Kept::Mark(m) => Some(m),
            _ => None,
        }
    }

    /// The finished bar, when it is one.
    pub fn finished_bar(&self) -> Option<&Bar> {
        match &self.kept {
            Kept::Other(o) => match &**o {
                Output::Bar(b, true) => Some(b),
                _ => None,
            },
            _ => None,
        }
    }

    /// The frame for `mask`.
    pub fn encode(&self, enc: &Encoder, mask: VenueMask) -> Option<Arc<str>> {
        enc.encode(&self.output(), mask, self.at_ms).map(Arc::from)
    }
}

/// An item on its way to the live subscribers, encoded at most once for each
/// choice of venues. The window keeps the bare [`Item`]: frames kept there
/// would outweigh it, uncounted, for as long as anyone watched.
pub struct Sent {
    item: Arc<Item>,
    encoded: Mutex<Vec<(u8, Option<Arc<str>>)>>,
}

impl std::ops::Deref for Sent {
    type Target = Item;
    fn deref(&self) -> &Item {
        &self.item
    }
}

impl Sent {
    fn new(item: Arc<Item>) -> Sent {
        Sent {
            item,
            encoded: Mutex::default(),
        }
    }

    /// The frame for `mask`, shared between the live subscribers who want it.
    pub fn frame(&self, enc: &Encoder, mask: VenueMask) -> Option<Arc<str>> {
        let mut made = self.encoded.lock().unwrap();
        if let Some((_, f)) = made.iter().find(|(m, _)| *m == mask.0) {
            return f.clone();
        }
        let f = self.encode(enc, mask);
        made.push((mask.0, f.clone()));
        f
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub bytes: usize,
    pub keep_ms: i64,
}

#[derive(Default)]
struct Window {
    /// Heat and trade columns, finished bars, marks and tape, in time order.
    items: VecDeque<Arc<Item>>,
    bytes: usize,
    /// The bar in progress, the latest ladder and status: the newest only.
    partial_bar: Option<Arc<Item>>,
    dom: Option<Arc<Item>>,
    status: Option<Arc<Item>>,
}

/// One instrument's order flow.
pub struct Flow {
    pub cfg: EngineConfig,
    pub enc: Encoder,
    meta: Arc<str>,
    engine: Mutex<Engine>,
    window: Mutex<Window>,
    tx: broadcast::Sender<Arc<Sent>>,
    limits: Limits,
    /// When the last exchange message arrived, unix ms (0: never).
    last_msg_ms: AtomicI64,
}

impl Flow {
    pub fn new(cfg: EngineConfig, limits: Limits) -> Arc<Flow> {
        let enc = Encoder::new(&cfg);
        let meta = Arc::from(enc.meta(&cfg));
        let (tx, _) = broadcast::channel(LAG);
        Arc::new(Flow {
            engine: Mutex::new(Engine::new(cfg.clone())),
            cfg,
            enc,
            meta,
            window: Mutex::default(),
            tx,
            limits,
            last_msg_ms: AtomicI64::new(0),
        })
    }

    pub fn symbol(&self) -> &str {
        &self.cfg.symbol
    }
    pub fn meta(&self) -> Arc<str> {
        self.meta.clone()
    }

    /// One normalised message, received at `now_ms`. Returns the venues
    /// whose books need a fresh snapshot.
    pub fn push(&self, venue: VenueId, n: Normalized, now_ms: i64) -> Vec<(VenueId, Gap)> {
        let mut out = Vec::new();
        self.last_msg_ms.fetch_max(now_ms, Ordering::Relaxed);
        self.engine.lock().unwrap().push(venue, n, now_ms, &mut out);
        self.publish(out, now_ms)
    }

    /// The timer: close whatever is due.
    pub fn advance(&self, now_ms: i64) -> Vec<(VenueId, Gap)> {
        let mut out = Vec::new();
        self.engine.lock().unwrap().advance(now_ms, &mut out);
        self.publish(out, now_ms)
    }

    pub fn status(&self) -> Vec<talyon_orderflow::engine::VenueStatus> {
        self.engine.lock().unwrap().status()
    }

    fn publish(&self, outs: Vec<Output>, now_ms: i64) -> Vec<(VenueId, Gap)> {
        let mut resync = Vec::new();
        let mut w = self.window.lock().unwrap();
        for o in outs {
            if let Output::Resync(v, g) = o {
                resync.push((v, g));
                continue;
            }
            let closes = matches!(o, Output::Bar(_, true));
            let kind = Kinds::of(&o);
            let item = Arc::new(Item::new(now_ms, o));
            match kind {
                Kinds::BAR if !closes => w.partial_bar = Some(item.clone()),
                Kinds::DOM => w.dom = Some(item.clone()),
                Kinds::STATUS => w.status = Some(item.clone()),
                _ => {
                    if closes {
                        w.partial_bar = None;
                    }
                    w.bytes += item.bytes;
                    w.items.push_back(item.clone());
                }
            }
            // No subscriber is not an error.
            let _ = self.tx.send(Arc::new(Sent::new(item)));
        }
        let cut = now_ms - self.limits.keep_ms;
        while let Some(f) = w.items.front() {
            if w.bytes <= self.limits.bytes && f.at_ms >= cut {
                break;
            }
            w.bytes -= f.bytes;
            w.items.pop_front();
        }
        resync
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Sent>> {
        self.tx.subscribe()
    }

    /// What a new subscriber is sent before live frames: stored items from
    /// the last `back_s` seconds, then the bar in progress, ladder and status.
    pub fn backlog(&self, now_ms: i64, back_s: i64) -> Vec<Arc<Item>> {
        let since = now_ms - back_s.clamp(0, MAX_BACK_S) * 1000;
        let w = self.window.lock().unwrap();
        let mut v: Vec<Arc<Item>> = w
            .items
            .iter()
            .filter(|i| i.at_ms >= since)
            .cloned()
            .collect();
        v.extend(
            w.partial_bar
                .iter()
                .chain(w.dom.iter())
                .chain(w.status.iter())
                .cloned(),
        );
        v
    }

    /// Stored frames between `from` and `to` (ms), for scrolling back and
    /// replay. `res_ms` above the heat column length joins heat columns
    /// (largest size per cell) and trade columns (sums) into longer ones.
    pub fn history(
        &self,
        from: i64,
        to: i64,
        kinds: Kinds,
        mask: VenueMask,
        res_ms: i64,
    ) -> (Vec<Arc<str>>, bool) {
        let items: Vec<Arc<Item>> = {
            let w = self.window.lock().unwrap();
            w.items
                .iter()
                .filter(|i| i.at_ms >= from && i.at_ms <= to && kinds.0 & i.kind() != 0)
                .cloned()
                .collect()
        };
        let res = res_ms.max(self.cfg.heat_ms);
        let mut frames = Vec::new();
        if res == self.cfg.heat_ms {
            frames.extend(items.iter().filter_map(|i| i.encode(&self.enc, mask)));
        } else {
            // Group heat and trade columns by their coarse bucket; pass the rest through.
            let mut heat: BTreeMap<i64, Vec<talyon_orderflow::engine::HeatColumn>> =
                BTreeMap::new();
            let mut trades: BTreeMap<i64, BTreeMap<i64, ([i64; MAX_VENUES], [i64; MAX_VENUES])>> =
                BTreeMap::new();
            let mut rest = Vec::new();
            for i in &items {
                if i.kind() & (Kinds::HEAT | Kinds::TRADES) == 0 {
                    rest.push(i.clone());
                    continue;
                }
                match i.output().into_owned() {
                    Output::Heat(h) => heat
                        .entry(h.t_ms.div_euclid(res) * res)
                        .or_default()
                        .push(h),
                    Output::Trades(t) => {
                        let e = trades.entry(t.t_ms.div_euclid(res) * res).or_default();
                        for (p, b, s) in &t.rows {
                            let r = e.entry(*p).or_insert(([0; MAX_VENUES], [0; MAX_VENUES]));
                            for v in 0..MAX_VENUES {
                                r.0[v] += b[v];
                                r.1[v] += s[v];
                            }
                        }
                    }
                    _ => {}
                }
            }
            for (t, cols) in heat {
                if let Some(h) = downsample_heat(&cols, t, res)
                    && let Some(f) = self.enc.encode(&Output::Heat(h), mask, t)
                {
                    frames.push(Arc::from(f));
                }
            }
            let tick = self.cfg.heat_tick;
            for (t, rows) in trades {
                let col = TradeColumn {
                    t_ms: t,
                    dur_ms: res,
                    tick,
                    rows: rows.into_iter().map(|(p, (b, s))| (p, b, s)).collect(),
                };
                if let Some(f) = self.enc.encode(&Output::Trades(col), mask, t) {
                    frames.push(Arc::from(f));
                }
            }
            frames.extend(rest.iter().filter_map(|i| i.encode(&self.enc, mask)));
        }
        let truncated = frames.len() > MAX_HISTORY_FRAMES;
        if truncated {
            frames.drain(..frames.len() - MAX_HISTORY_FRAMES);
        }
        (frames, truncated)
    }

    pub fn window_bytes(&self) -> usize {
        self.window.lock().unwrap().bytes
    }

    /// When the last exchange message arrived, unix ms (0: never).
    pub fn last_msg_ms(&self) -> i64 {
        self.last_msg_ms.load(Ordering::Relaxed)
    }

    /// Whether exchange messages are arriving now.
    pub fn is_live(&self, now_ms: i64) -> bool {
        let last = self.last_msg_ms();
        last > 0 && now_ms - last <= LIVE_MS
    }

    /// Finished bars that started at or after `since_ms`, as
    /// `(start_ms, bought, sold)` summed over venues and prices: what a
    /// phone's strategies read as the live delta.
    pub fn finished_bars(&self, since_ms: i64) -> Vec<(i64, f64, f64)> {
        let w = self.window.lock().unwrap();
        w.items
            .iter()
            .filter_map(|i| i.finished_bar())
            .filter(|b| b.start_ms >= since_ms)
            .map(|b| {
                let (buy, sell) = b.levels.values().fold((0i64, 0i64), |(bu, se), (bv, sv)| {
                    (bu + bv.iter().sum::<i64>(), se + sv.iter().sum::<i64>())
                });
                (b.start_ms, buy as f64, sell as f64)
            })
            .collect()
    }
}

/// Every instrument the hub serves.
#[derive(Default)]
pub struct OrderFlow {
    flows: RwLock<BTreeMap<String, Arc<Flow>>>,
}

impl OrderFlow {
    pub fn add(&self, flow: Arc<Flow>) {
        self.flows
            .write()
            .unwrap()
            .insert(flow.symbol().to_string(), flow);
    }
    /// A flow open to every brand (keyed by symbol).
    pub fn get(&self, sym: &str) -> Option<Arc<Flow>> {
        self.flows.read().unwrap().get(sym).cloned()
    }
    /// A brand's own flow (its licensed gold), registered as `<symbol>@<brand>`.
    pub fn add_for(&self, tenant: &str, flow: Arc<Flow>) {
        self.flows
            .write()
            .unwrap()
            .insert(format!("{}@{tenant}", flow.symbol()), flow);
    }
    /// The flow a member of `tenant` gets for `sym`: the brand's own first,
    /// then a shared one. Gold is never shared across brands.
    pub fn for_tenant(&self, tenant: &str, sym: &str) -> Option<Arc<Flow>> {
        let f = self.flows.read().unwrap();
        f.get(&format!("{sym}@{tenant}")).cloned().or_else(|| {
            if is_gold(sym) {
                None
            } else {
                f.get(sym).cloned()
            }
        })
    }
    /// Every flow a member of `tenant` could see.
    pub fn visible_to(&self, tenant: &str) -> Vec<Arc<Flow>> {
        let f = self.flows.read().unwrap();
        let suffix = format!("@{tenant}");
        f.iter()
            .filter(|(k, _)| k.ends_with(&suffix) || (!k.contains('@') && !is_gold(k)))
            .map(|(_, v)| v.clone())
            .collect()
    }
    pub fn all(&self) -> Vec<Arc<Flow>> {
        self.flows.read().unwrap().values().cloned().collect()
    }
}

/// What a member asked for on the stream.
pub struct Subscription {
    pub flow: Arc<Flow>,
    pub rx: broadcast::Receiver<Arc<Sent>>,
    pub mask: VenueMask,
    pub kinds: Kinds,
}

impl Subscription {
    pub fn frame(&self, item: &Sent) -> Option<Arc<str>> {
        if self.kinds.0 & item.kind() == 0 {
            return None;
        }
        item.frame(&self.flow.enc, self.mask)
    }
}

/// A subscribe request (WebSocket message or SSE query), parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub sym: String,
    pub mask: VenueMask,
    pub kinds: Kinds,
    pub back_s: i64,
}

fn mask_of(venues: Option<&[u8]>) -> VenueMask {
    match venues {
        None => VenueMask::ALL,
        Some(v) => VenueMask(
            v.iter()
                .filter(|&&x| (x as usize) < MAX_VENUES)
                .fold(0u8, |m, &x| m | 1 << x),
        ),
    }
}

impl Request {
    pub fn from_json(v: &Value) -> Option<Request> {
        let sym = v.get("sym")?.as_str()?.to_string();
        let venues: Option<Vec<u8>> = v.get("venues").and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(|x| x.as_u64())
                .filter(|x| *x < 8)
                .map(|x| x as u8)
                .collect()
        });
        let kinds = match v.get("kinds").and_then(Value::as_array) {
            Some(a) => Kinds::parse(a.iter().filter_map(Value::as_str)),
            None => Kinds::ALL,
        };
        let back_s = v
            .get("back_s")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, MAX_BACK_S);
        Some(Request {
            sym,
            mask: mask_of(venues.as_deref()),
            kinds,
            back_s,
        })
    }

    pub fn from_query(
        sym: &str,
        venues: Option<&str>,
        kinds: Option<&str>,
        back_s: Option<i64>,
    ) -> Request {
        let venues: Option<Vec<u8>> = venues.map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<u8>().ok())
                .collect()
        });
        let kinds = kinds
            .map(|k| Kinds::parse(k.split(',').map(str::trim)))
            .unwrap_or(Kinds::ALL);
        Request {
            sym: sym.to_string(),
            mask: mask_of(venues.as_deref()),
            kinds,
            back_s: back_s.unwrap_or(0).clamp(0, MAX_BACK_S),
        }
    }
}

/// Why a subscription was refused, as the frame the member gets.
pub fn refused(sym: &str, reason: &str) -> String {
    json!({"type": "orderflow_refused", "sym": sym, "reason": reason}).to_string()
}

pub fn backlog_end(sym: &str) -> String {
    json!({"type": "orderflow", "v": talyon_orderflow::frame::VERSION, "sym": sym, "k": "backlog_end"}).to_string()
}

/// Frames as one event's text: a line each, raw deflate, base64. About a
/// fifth of the JSON; a browser undoes it with `DecompressionStream`.
pub fn deflated(frames: &[Arc<str>]) -> String {
    use base64::Engine as _;
    use std::io::Write;
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    for f in frames {
        // Writing to a Vec cannot fail.
        let _ = z.write_all(f.as_bytes());
        let _ = z.write_all(b"\n");
    }
    base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap_or_default())
}

pub fn gap(sym: &str, dropped: u64) -> String {
    json!({"type": "orderflow", "v": talyon_orderflow::frame::VERSION, "sym": sym, "k": "gap", "dropped": dropped}).to_string()
}

/// Whether user `user_id` of brand `tenant` may receive the Bitcoin order
/// flow: only the listed users when `btc_users` (`[orderflow] btc_users`)
/// is not empty, whatever the brand switch; otherwise the brand switch.
pub fn btc_allowed(
    c: &crate::storage::Connection,
    btc_users: &[i64],
    user_id: i64,
    tenant: &str,
) -> crate::storage::Result<bool> {
    if !btc_users.is_empty() {
        return Ok(btc_users.contains(&user_id));
    }
    crate::community::enabled(c, tenant, crate::community::Feature::Orderflow)
}

/// Whether `user` may receive order flow for `flow` now: the member is in
/// good standing and, for gold, the brand's licence covers them; for
/// Bitcoin, `btc_allowed`.
pub fn allowed(
    c: &crate::storage::Connection,
    btc_users: &[i64],
    user: &crate::store::User,
    sym: &str,
) -> crate::storage::Result<bool> {
    if !crate::charts::in_good_standing(user) {
        return Ok(false);
    }
    if is_gold(sym) {
        // The brand's licence covers only members certified non-professional.
        return Ok(crate::community::enabled(
            c,
            &user.tenant_id,
            crate::community::Feature::OrderflowGoldHub,
        )? && licence::may_receive(c, &user.tenant_id, user.id)?);
    }
    btc_allowed(c, btc_users, user.id, &user.tenant_id)
}

/// Open a subscription: the refusal frame, or the subscription and the
/// frames to send before live ones (meta, backlog, backlog_end).
pub fn open(
    hub: &crate::hub::Hub,
    user: &crate::store::User,
    req: &Request,
    now_ms: i64,
) -> Result<(Subscription, Vec<Arc<str>>), String> {
    let ok = {
        let c = hub.db.lock().unwrap();
        allowed(&c, &hub.btc_users(), user, &req.sym).unwrap_or(false)
    };
    if !ok {
        let reason = if is_gold(&req.sym) && {
            let c = hub.db.lock().unwrap();
            crate::community::enabled(
                &c,
                &user.tenant_id,
                crate::community::Feature::OrderflowGoldHub,
            )
            .unwrap_or(false)
        } {
            "certify"
        } else {
            "off"
        };
        return Err(refused(&req.sym, reason));
    }
    let Some(flow) = hub.orderflow.for_tenant(&user.tenant_id, &req.sym) else {
        return Err(refused(
            &req.sym,
            if hub.orderflow.all().is_empty() {
                "not_running"
            } else {
                "unknown_symbol"
            },
        ));
    };
    // Subscribe before reading the backlog: an item published in between is
    // in both, and a client keys columns by time, so a repeat is harmless.
    if is_gold(&req.sym) {
        let c = hub.db.lock().unwrap();
        if let Err(e) = licence::record_use(&c, &user.tenant_id, user.id, GOLD_PRODUCT, now_ms) {
            // Without a usage record the data cannot be reported, so it is not sent.
            tracing::warn!(%e, "order flow: usage not recorded");
            return Err(refused(&req.sym, "not_running"));
        }
    }
    let rx = flow.subscribe();
    let sub = Subscription {
        flow: flow.clone(),
        rx,
        mask: req.mask,
        kinds: req.kinds,
    };
    let mut first = vec![flow.meta()];
    first.extend(
        flow.backlog(now_ms, req.back_s)
            .iter()
            .filter(|i| sub.kinds.0 & i.kind() != 0)
            .filter_map(|i| i.encode(&flow.enc, sub.mask)),
    );
    first.push(Arc::from(backlog_end(&req.sym)));
    Ok((sub, first))
}

/// The next frame for a subscription, waiting forever when there is none.
pub async fn next(sub: &mut Option<Subscription>) -> Option<Arc<str>> {
    loop {
        let Some(s) = sub.as_mut() else {
            return std::future::pending().await;
        };
        match s.rx.recv().await {
            Ok(item) => {
                if let Some(f) = s.frame(&item) {
                    return Some(f);
                }
            }
            Err(broadcast::error::RecvError::Lagged(n)) => {
                return Some(Arc::from(gap(&s.flow.cfg.symbol, n)));
            }
            Err(broadcast::error::RecvError::Closed) => {
                *sub = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talyon_orderflow::engine::btc_three_venues;
    use talyon_orderflow::{Aggressor, BookMsg, Level, Trade};

    fn flow(limits: Limits) -> Arc<Flow> {
        Flow::new(btc_three_venues("BTCUSD"), limits)
    }

    fn feed(f: &Flow, t0: i64, secs: i64) {
        f.push(
            VenueId(0),
            Normalized::Book(BookMsg::Snapshot {
                seq: 0,
                bids: vec![Level {
                    price: 8_000_000,
                    qty: 100_000_000,
                }],
                asks: vec![Level {
                    price: 8_000_100,
                    qty: 200_000_000,
                }],
            }),
            t0,
        );
        for s in 0..secs {
            let t = t0 + s * 1000 + 10;
            f.push(
                VenueId(0),
                Normalized::Trade(Trade {
                    venue: VenueId(0),
                    recv_ms: t,
                    venue_ms: t,
                    price: 8_000_100,
                    qty: 10_000_000,
                    aggressor: Aggressor::Buy,
                }),
                t,
            );
            f.advance(t + 990);
        }
    }

    #[test]
    fn window_keeps_columns_bars_and_the_latest_ladder() {
        let f = flow(Limits {
            bytes: 1 << 30,
            keep_ms: 3_600_000,
        });
        feed(&f, 1_800_000_000_000, 130);
        let back = f.backlog(1_800_000_000_000 + 131_000, 3600);
        let kinds: Vec<u8> = back.iter().map(|i| i.kind()).collect();
        assert!(kinds.iter().filter(|k| **k == Kinds::HEAT).count() >= 129);
        assert_eq!(
            back.iter().filter(|i| i.finished_bar().is_some()).count(),
            2,
            "two finished minutes"
        );
        assert_eq!(
            back.iter().filter(|i| i.kind() == Kinds::DOM).count(),
            1,
            "only the latest ladder"
        );
        // The same item encodes once per venue choice and is shared.
        let sent = Sent::new(back[0].clone());
        let a = sent.frame(&f.enc, VenueMask::ALL).unwrap();
        let b = sent.frame(&f.enc, VenueMask::ALL).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn window_is_capped_by_bytes_and_age() {
        let f = flow(Limits {
            bytes: 40_000,
            keep_ms: 3_600_000,
        });
        feed(&f, 1_800_000_000_000, 120);
        assert!(f.window_bytes() <= 40_000, "{}", f.window_bytes());
        let g = flow(Limits {
            bytes: 1 << 30,
            keep_ms: 10_000,
        });
        feed(&g, 1_800_000_000_000, 60);
        let back = g.backlog(1_800_000_000_000 + 61_000, 3600);
        assert!(back.iter().filter(|i| i.kind() == Kinds::HEAT).count() <= 11);
    }

    #[test]
    fn history_joins_columns_at_a_coarser_resolution() {
        let f = flow(Limits {
            bytes: 1 << 30,
            keep_ms: 3_600_000,
        });
        let t0 = 1_800_000_000_000;
        feed(&f, t0, 30);
        let (fine, _) = f.history(
            t0,
            t0 + 31_000,
            Kinds(Kinds::HEAT | Kinds::TRADES),
            VenueMask::ALL,
            1000,
        );
        let (coarse, truncated) = f.history(
            t0,
            t0 + 31_000,
            Kinds(Kinds::HEAT | Kinds::TRADES),
            VenueMask::ALL,
            15_000,
        );
        assert!(!truncated);
        assert!(
            coarse.len() * 5 < fine.len(),
            "{} vs {}",
            coarse.len(),
            fine.len()
        );
        let v: Value = serde_json::from_str(&coarse[0]).unwrap();
        assert_eq!(v["d"], 15_000);
        let trades: i64 = coarse
            .iter()
            .map(|f| serde_json::from_str::<Value>(f).unwrap())
            .filter(|v| v["k"] == "trades")
            .map(|v| {
                v["r"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r[1].as_i64().unwrap())
                    .sum::<i64>()
            })
            .sum();
        assert_eq!(
            trades,
            30 * 10_000_000 / 10_000,
            "every bought lot is still there"
        );
    }

    #[test]
    fn requests_parse_venues_and_kinds() {
        let r = Request::from_json(
            &json!({"sym": "BTCUSD", "venues": [0, 2], "kinds": ["heat", "dom"], "back_s": 99_999}),
        )
        .unwrap();
        assert_eq!(
            (r.mask, r.kinds, r.back_s),
            (
                VenueMask(0b101),
                Kinds(Kinds::HEAT | Kinds::DOM),
                MAX_BACK_S
            )
        );
        let q = Request::from_query("BTCUSD", Some("1"), None, None);
        assert_eq!(
            (q.mask, q.kinds, q.back_s),
            (VenueMask(0b10), Kinds::ALL, 0)
        );
        assert!(Request::from_json(&json!({"venues": [0]})).is_none());
    }
}
