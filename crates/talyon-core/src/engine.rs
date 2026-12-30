//! One broker writer for the daemon, native Android host and API clients.
use crate::candles::{BarStore, LiveBarBuilder, Timeframe};
use crate::ledger::{Label, LeaseInfo, LeaseState, Ledger, MutationStart};
use crate::markup::{self, Markup, Ranker};
use crate::model::*;
use crate::rules::{self, RuleContext, RuleState};
use crate::settings::Settings;
use crate::transport::{Capabilities, Transport, TransportError};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::broadcast;

pub const LEASE_TTL_S: i64 = 30;
/// The account read's pace while nothing is open or pending at the broker.
const IDLE_POLL_MS: u64 = 1_000;
/// ...and not within this long of a command being sent.
const RECENT_SEND_MS: i64 = 15_000;
pub const HEARTBEAT_MS: u64 = 5_000;
/// Said once the broker account has not answered for
/// [`ACCOUNT_OUT_OF_REACH_AFTER`]; a single slow login is not worth a word.
pub const ACCOUNT_OUT_OF_REACH: &str = "Could not reach your broker account for a minute. It keeps trying in the background; check this device's internet connection and the account's server name.";
pub const ACCOUNT_OUT_OF_REACH_AFTER: Duration = Duration::from_secs(60);
/// How often a send whose outcome was never confirmed is checked against the
/// broker. Short enough that an orphaned trade is adopted and managed while it
/// still matters, long enough to be free when nothing is outstanding.
const RECONCILE_EVERY_MS: u64 = 60_000;
const RECONCILE_FAST_MS: u64 = 10_000;
/// A send that came back in doubt is looked for this often on its own, so a
/// broker answer that lands late settles it within seconds, not at the next
/// 10 s pass...
const CHASE_EVERY: Duration = Duration::from_secs(2);
/// ...for this long; the regular pass carries on after that.
const CHASE_FOR: Duration = Duration::from_secs(300);
const PRUNE_EVERY_MS: u64 = 24 * 3600 * 1000;

pub const SEND_TIMEOUT: Duration = Duration::from_secs(35);
/// The most M1 candles a replay walks (about 200 days of a 24-hour market);
/// a longer span is read as whole candles.
pub const MINUTE_PATH_MAX: usize = 200_000;
/// An entry in doubt this long after its send, with no order, position or
/// deal carrying its tag, never reached the broker: it settles as rejected.
///
/// Until 11 Nov it stayed in doubt for good, and supervision pauses every new
/// entry on the account while one is (`unresolved_entry`), so one lost send
/// stopped the account trading. The engine waits [`SEND_TIMEOUT`] for a send
/// and chases its result for [`CHASE_FOR`] (five minutes); ten minutes is
/// twice the longest of those. The history must have been read after this
/// mark, so a fill that was stopped out inside the ten minutes is in it.
pub const ABSENT_ENTRY_SETTLES_AFTER_MS: i64 = 10 * 60_000;
pub const LEVELS_TF: Timeframe = Timeframe::M15;
pub const STRATEGY_BARS: usize = 300;
/// Daily candles read for the day/week/month levels: back past the start of
/// the previous month.
pub const DAILY_FOR_LEVELS: usize = 70;
const LEVELS_BARS: usize = 400;
const QUOTE_STALE_MS: i64 = 60_000;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// How long after a release it is still worth telling someone about. Longer
/// than a restart takes, shorter than "this is history".
const NEWS_ANNOUNCE_WINDOW_SECS: i64 = 15 * 60;

fn news_release_identity(reading: &crate::calendar::Reading) -> String {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new();
    for value in [&reading.name, &reading.currency] {
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    hash.update(reading.timestamp.to_bits().to_le_bytes());
    format!("news-{:x}", hash.finalize())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Tick(Tick),
    Bar {
        symbol: String,
        tf: String,
        bar: Bar,
        closed: bool,
    },
    Snapshot(AccountSnapshot),
    Mutation {
        id: String,
        command: BrokerCommand,
        result: BrokerResult,
        auto: bool,
    },
    Lease {
        armed: bool,
        lease: Option<LeaseInfo>,
        reason: String,
    },
    Warning {
        message: String,
    },
    Markup {
        symbol: String,
        tf: String,
    },
    Transport {
        name: String,
        up: bool,
        message: String,
    },
    Alert {
        symbol: String,
        drawing: String,
        kind: String,
        level: f64,
        price: f64,
        upward: bool,
    },
    /// A member's price alert fired on this account's broker prices. The app
    /// claims `trigger_id` at the hub before notifying, so the hub's backstop
    /// and this phone never both sound for one move.
    PriceAlert {
        id: String,
        version: i64,
        trigger_id: String,
        symbol: String,
        level: Option<f64>,
        price: f64,
        upward: bool,
        at_ms: i64,
        title: String,
        body: String,
        sound: String,
    },
    PositionOpened {
        ticket: i64,
        symbol: String,
        side: Side,
        volume: f64,
        price: f64,
    },
    /// `source` is who opened it, read from the broker comment: a channel name
    /// for a signal, "AUTO <strategy>" for the strategy, "mobile" by hand. A
    /// close that does not say which channel it came from is half a report.
    PositionClosed {
        ticket: i64,
        symbol: String,
        side: Side,
        volume: f64,
        profit: f64,
        source: String,
    },
    /// `title` leads with what happened and the market ("Gold buy placed");
    /// the app adds the channel's short name after it when there is room.
    /// `title` and `symbol` are absent from engines older than 30 Sep.
    SignalQueued {
        id: String,
        channel: String,
        summary: String,
        risk_cash: f64,
        #[serde(default)]
        title: String,
        #[serde(default)]
        symbol: String,
        /// Open trades on the other side that approving it closes first.
        #[serde(default)]
        opposite: Vec<i64>,
    },
    SignalPlaced {
        id: String,
        channel: String,
        summary: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        symbol: String,
    },
    /// A signal's orders went to the broker and its answer is still awaited
    /// ("Gold buy sent, awaiting broker"); `SignalPlaced` follows once it
    /// confirms, or a `SignalManaged` note says what did not go on.
    SignalSent {
        id: String,
        channel: String,
        summary: String,
        title: String,
        symbol: String,
    },
    /// `what` is the body: plain sentences with the price, the size and
    /// whether anything was lost (signals::words).
    SignalManaged {
        id: String,
        channel: String,
        what: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        symbol: String,
    },
    SignalWithdrawn {
        id: String,
        channel: String,
    },
    /// An Alert-mode strategy found its setup on this phone. Nothing was
    /// placed: the owner places it with one tap (`/strategies/alerts/:id/place`)
    /// until `expires_ms`. `title` and `body` are the notification's words.
    StrategyAlert {
        id: String,
        strategy: String,
        symbol: String,
        side: Side,
        volume: f64,
        price: f64,
        sl: f64,
        tp: f64,
        expires_ms: i64,
        title: String,
        body: String,
    },
    /// A calendar event has printed its actual figure. The owner asked to be
    /// told when a release lands, not only that one is coming: the number
    /// against the forecast is what moves the price they are holding.
    NewsReleased {
        #[serde(default)]
        release_id: String,
        #[serde(default)]
        scheduled_ts: f64,
        title: String,
        currency: String,
        importance: String,
        actual: String,
        forecast: Option<String>,
        previous: Option<String>,
    },
    /// A smart alert (trendline cross, zone touch, or indicator cross) fired.
    SmartAlert {
        id: String,
        symbol: String,
        message: String,
        price: f64,
        triggered_ms: i64,
    },
    /// Smart Reversal Protection triggered on an open trade in profit.
    ReversalGuard {
        ticket: i64,
        symbol: String,
        side: Side,
        pattern: String,
        timeframe: String,
        current_r: f64,
        price: f64,
        action: String,
        title: String,
        body: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ArmAck {
    #[serde(default)]
    pub warning_read: bool,
    #[serde(default)]
    pub real_account: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MutateRequest {
    pub client_mutation_id: String,
    pub command: BrokerCommand,
    /// Optional conservative estimate. The engine always calculates entry risk.
    #[serde(default)]
    pub risk_cash: Option<f64>,
}

/// What a replay reads (see `Engine::replay_inputs`).
struct ReplayInputs {
    symbol: String,
    tf: Timeframe,
    bars: Vec<Bar>,
    spec: SymbolSpec,
    cfg: crate::settings::MarkupConfig,
    ranker: Ranker,
    offset: i64,
    warmup: usize,
    /// The M1 candles, or why there are none (empty: not asked for).
    minutes: Result<Vec<Bar>, String>,
    /// The tick store, when set and holding days for the market.
    tick_store: Option<rules::ticks::TickStore>,
    /// Why a set tick store was not used, for the result.
    tick_note: String,
    /// The currency the money results are in (`backtest_money::money_currency`).
    money_currency: String,
}

impl ReplayInputs {
    /// Runs `f` with the window markup (computed once per window when
    /// `share` says several strategies read it) and the replay options. The
    /// markup cache and the tick reader are not `Send`: they live only here,
    /// after every wait.
    fn run<R>(
        &self,
        share: bool,
        costs: Option<rules::backtest_costs::Costs>,
        money: rules::backtest_money::MoneySettings,
        f: impl FnOnce(&dyn Fn(&[Bar]) -> Markup, &rules::strategy::BacktestOptions) -> R,
    ) -> R {
        // Day/week/month levels from the same history, on broker days, so the
        // replay sees what the live pass saw at each bar (w is the whole prefix).
        let cache: std::cell::RefCell<HashMap<(usize, i64, i64), Markup>> =
            std::cell::RefCell::new(HashMap::new());
        let markup_at = |w: &[Bar]| {
            let key = (
                w.len(),
                w.first().map(|b| b.time).unwrap_or(0),
                w.last().map(|b| b.time).unwrap_or(0),
            );
            if let Some(m) = cache.borrow().get(&key) {
                return m.clone();
            }
            let m = markup::compute(
                &self.symbol,
                self.tf.name(),
                w,
                &self.spec,
                &self.cfg,
                &self.ranker,
            )
            .with_periods(&markup::periods::daily_from_bars(w, self.offset));
            if share {
                cache.borrow_mut().insert(key, m.clone());
            }
            m
        };
        let ticks = self
            .tick_store
            .clone()
            .map(|store| rules::ticks::StoredTicks::new(store, &self.symbol, self.offset));
        let opts = rules::strategy::BacktestOptions {
            decide_on: 0,
            costs: Some(costs.unwrap_or_else(|| rules::backtest_costs::default_costs(&self.spec))),
            m1: self.minutes.as_deref().ok(),
            account: money.start_balance,
            compounding: money.compounding,
            ticks: ticks.as_ref().map(|t| t as &dyn rules::ticks::TickSource),
            max_trades: usize::MAX,
            per_bar_dst: if self.offset == 7200 || self.offset == 10_800 {
                Some(rules::dst::BrokerZone::NewYorkServer)
            } else {
                None
            },
            to_account: None,
        };
        f(&markup_at, &opts)
    }

    /// Says why the replay read less than it could, when the result does
    /// not already say.
    fn note(&self, b: &mut rules::strategy::Backtest) {
        b.money.currency = self.money_currency.clone();
        if b.data_quality == "ticks" || !b.data_note.is_empty() {
            return;
        }
        let why = match &self.minutes {
            Err(why) if b.data_quality != "m1" => why.clone(),
            _ => String::new(),
        };
        b.data_note = [self.tick_note.as_str(), why.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineStatus {
    pub engine_id: String,
    pub armed: bool,
    pub lease: Option<LeaseInfo>,
    pub lease_mine: bool,
    pub transport: String,
    pub capabilities: Capabilities,
    pub transport_up: bool,
    /// Last error reported by the broker transport while disconnected, so UI
    /// and device logs see initial login failures (not only drops after connect).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broker_error: Option<String>,
    pub stale_ms: Option<i64>,
    pub uncertain: Vec<String>,
    pub version: String,
    /// Set for a while after the desk went back to its previous connection
    /// because a switch did not take over: what happened, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport_notice: Option<String>,
    /// This engine finds signals and never trades (the desk, once phones
    /// trade their own accounts); arming it is refused.
    #[serde(default)]
    pub find_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateResponse {
    #[serde(flatten)]
    pub account: AccountSnapshot,
    pub engine: EngineStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily_target: Option<DailyTargetState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<TodayState>,
    /// The merged trades still open, checked against this account's tickets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trade_groups: Vec<Vec<i64>>,
    /// Orders that stopped half-way, for the trader to finish or cancel.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unfinished: Vec<crate::order_plan::Unfinished>,
}

/// Where the day stands, for the Today screen: what the account was worth
/// when the day began (UTC), its equity since, and the loss limit in force.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TodayState {
    pub start_equity: f64,
    /// What today's percentage is measured against. The same as `start_equity` unless money was paid in or out today:
    /// then the percentage is carried over it, where the money made or lost is not.
    pub share_start: f64,
    /// How that is known when it was not seen at midnight: "worked out from today's closed trades". Empty when it was.
    #[serde(default)]
    pub start_note: String,
    /// Equity through the day, oldest first, one sample every five minutes.
    pub equity: Vec<f64>,
    /// When each `equity` sample was taken (ms since the epoch), same order
    /// and length, so a finger on the chart can say when.
    #[serde(default)]
    pub equity_ms: Vec<i64>,
    /// The tightest daily loss limit that is on (the owner's own rule in the
    /// rulebook, or the one for copied trades), as a % of the day's start; 0 when neither is.
    pub loss_limit_pct: f64,
    /// That limit stops every new trade (the owner's own rule); otherwise only copied and strategy trades.
    pub loss_limit_all: bool,
    /// Losing closes today, and the run of them since the last win.
    pub losses: u32,
    pub loss_streak: u32,
    /// Equity at the close of each earlier day this engine saw, oldest first,
    /// up to `PAST_DAYS` back: the line over time that today's change sits on.
    #[serde(default)]
    pub days: Vec<DayClose>,
}

/// One earlier day's last equity sample; `day_ms` is the UTC day's start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DayClose {
    pub day_ms: i64,
    pub equity: f64,
}

/// The year of daily closes rebuilt from broker history, and for whom and when.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct YearCloses {
    login: i64,
    made_day: i64,
    days: Vec<DayClose>,
}

/// Each UTC day's closing balance over the last `past_days`, worked back from
/// the balance now: a day closed at the balance now less every deal after it.
/// Deposits and withdrawals are not deals, so the line is trading alone
/// against today's balance. It starts the day of the first deal in range, so
/// an account opened this year starts when it joined.
pub(crate) fn rebuild_day_closes(
    balance_now: f64,
    deals: &[Deal],
    today: i64,
    past_days: i64,
) -> Vec<DayClose> {
    let mut by_day: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
    for d in deals {
        *by_day.entry(d.time.div_euclid(86_400)).or_default() += d.net();
    }
    let Some(&first) = by_day
        .keys()
        .find(|&&day| day >= today - past_days && day < today)
    else {
        return Vec::new();
    };
    // Everything from today on, then walk back one day at a time.
    let mut after: f64 = by_day.range(today..).map(|(_, v)| v).sum();
    let mut out = Vec::new();
    for day in (first..today).rev() {
        out.push(DayClose {
            day_ms: day * 86_400_000,
            equity: balance_now - after,
        });
        after += by_day.get(&day).copied().unwrap_or(0.0);
    }
    out.reverse();
    out
}

/// How many earlier days the Today line reaches back: a year, so Home's line
/// means something (22 Nov). Days before the account's first deal are left out.
const PAST_DAYS: i64 = 365;

/// Where the year of daily closes rebuilt from broker history is kept.
const YEAR_CLOSES_KEY: &str = "year_closes";

/// Where the daily live-vs-backtest drift readings are kept.
const DRIFT_KEY: &str = "strategy_drift";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DriftReadings {
    login: i64,
    made_day: i64,
    verdicts: Vec<rules::drift::DriftVerdict>,
}

/// One drift reading per strategy that has a backtest to compare with, from
/// a year of broker deals.
fn drift_readings(
    settings: &Settings,
    deals: &[Deal],
    equity: f64,
) -> Vec<rules::drift::DriftVerdict> {
    let policy = &settings.drift_monitor;
    settings
        .strategies
        .iter()
        .filter_map(|st| {
            let expected = rules::drift::expected_sharpe(st.evidence.as_ref());
            expected?;
            let nets = rules::strategy::closed_position_pnls(st, deals);
            rules::drift::assess(
                &st.id,
                expected,
                &rules::drift::to_r(&nets, equity, st.risk_pct),
                policy,
            )
        })
        .collect()
}

/// Minutes between the day's equity samples.
const DAY_EQUITY_EVERY_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DailyTargetState {
    pub day: String,
    pub start_equity: f64,
    pub gain_pct: f64,
    pub target_pct: f64,
    pub hit: bool,
    pub mode: String,
}

fn broker_day(now: i64, offset_seconds: i64) -> String {
    let (y, m, d) = civil_from_days((now + offset_seconds).div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct DailyTargetLatch {
    day: String,
    start_equity: f64,
    hit: bool,
    #[serde(default)]
    target_pct: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("not armed: arm this account on the Account page to place trades")]
    NotArmed,
    #[error("lease_held_by:{0}")]
    LeaseHeldBy(String),
    #[error("stale_state:{0}ms")]
    Stale(i64),
    #[error("stale_quote:{0}ms")]
    StaleQuote(i64),
    #[error("risk_cap_exceeded")]
    RiskCap,
    #[error("uncertain:{0}")]
    Uncertain(String),
    #[error("transport:{0}")]
    Transport(#[from] TransportError),
    #[error("ledger:{0}")]
    Ledger(#[from] rusqlite::Error),
    #[error("invalid:{0}")]
    Invalid(String),
}

impl From<crate::entry_preflight::Refusal> for EngineError {
    fn from(value: crate::entry_preflight::Refusal) -> Self {
        use crate::entry_preflight::Refusal;
        match value {
            Refusal::Invalid(reason) => Self::Invalid(reason),
            Refusal::Stale(age) => Self::Stale(age),
            Refusal::StaleQuote(age) => Self::StaleQuote(age),
            Refusal::Uncertain(id) => Self::Uncertain(id),
        }
    }
}

pub struct Engine {
    pub engine_id: String,
    pub settings: RwLock<Settings>,
    pub ledger: Arc<Ledger>,
    pub bars: Arc<BarStore>,
    pub transport: Arc<dyn Transport>,
    armed: AtomicBool,
    session_stopped: Mutex<bool>,
    find_only: AtomicBool,
    /// Stream only the symbols something uses (a phone), rather than the
    /// whole list in settings (the desk, whose strategies read its prices).
    on_demand: AtomicBool,
    /// When the last broker command went out (ms): the account is read at full pace for a
    /// while after, so a fill is seen by the trade rules at once even with nothing open before.
    sent_ms: std::sync::atomic::AtomicI64,
    /// The one entry being sent that was cleared to go without a stop: placed by
    /// hand, and past the owner's own rules. The transport asks before it sends.
    cleared_without_stop: Mutex<Option<String>>,
    /// When a chart or a client last asked for each symbol, unix ms.
    demand: Mutex<HashMap<String, i64>>,
    pub(crate) transport_up: AtomicBool,
    last_transport_error: Mutex<Option<String>>,
    pub(crate) snapshot: RwLock<Option<AccountSnapshot>>,
    pub(crate) signals: Mutex<crate::signals::store::Store>,
    /// The last time each distinct warning was announced, so a thing that is
    /// broken says so once rather than once per retry.
    warned: Mutex<HashMap<String, i64>>,
    pub(crate) signal_dispatch: tokio::sync::Mutex<()>,
    alerts: Mutex<crate::alerts::AlertState>,
    snapshot_ms: Mutex<i64>,
    /// When the day's equity was last sampled, so the ledger is read once in five minutes.
    day_equity_ms: Mutex<i64>,
    rule_state: Mutex<RuleState>,
    daily_latch: Mutex<DailyTargetLatch>,
    pub(crate) day_watch: Mutex<crate::day_start::Watch>,
    pub(crate) day_settling: tokio::sync::Mutex<()>,
    /// Orders in several parts (see `order_plan`): one writer at a time, and those being sent now.
    pub(crate) plans_lock: Mutex<()>,
    pub(crate) plans_working: Mutex<std::collections::HashSet<String>>,
    /// Linked orders whose other half has gone, and since when.
    pub(crate) links_gone: Mutex<HashMap<String, i64>>,
    /// When "close all when in profit" last fired (ms), until its basket is gone.
    close_in_profit_fired: Mutex<Option<i64>>,
    builders: Mutex<HashMap<String, LiveBarBuilder>>,
    levels: RwLock<HashMap<String, Vec<f64>>>,
    markup_cache: RwLock<HashMap<(String, String), (usize, i64, Markup)>>,
    ranker: RwLock<Ranker>,
    /// Per-channel auto-cull verdicts, refreshed from the live scorecard in the
    /// heartbeat and consulted when a signal decides. Empty means every channel
    /// is admitted, so an unpopulated map is exactly today's behaviour.
    pub(crate) channel_standings: RwLock<HashMap<i64, crate::signals::standing::Standing>>,
    /// Releases already announced, so a calendar file that keeps listing them
    /// does not produce the same notification every minute.
    announced_news: Mutex<HashMap<String, i64>>,
    /// The macro calendar: fetched by this engine, or the `RISK_EVENTS_FILE`
    /// when one is there. `/calendar` and the news rules both read it here.
    pub news: Arc<crate::calendar_feed::NewsFeed>,
    /// A notice about the connection itself and when it was set.
    transport_notice: Mutex<Option<(String, i64)>>,
    events: broadcast::Sender<Event>,
    dispatch_lock: tokio::sync::Mutex<()>,
    /// Priority protective lane (S2): closes, stop moves, and cancellations take
    /// this lock instead of `dispatch_lock` so emergency risk reduction never
    /// queues behind a stalled entry order or slow account snapshot.
    protective_lock: tokio::sync::Mutex<()>,
    /// Mutations whose send just came back in doubt, chased at once by `run`.
    overdue: tokio::sync::mpsc::UnboundedSender<String>,
    overdue_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<String>>>,
    /// The watched symbols; the tick stream re-opens on them when they change.
    symbols_tx: tokio::sync::watch::Sender<Vec<String>>,
    /// Keeps streamed ticks in the tick store when `record_ticks` is on.
    tick_recorder: rules::tick_record::TickRecorder,
    /// The last half hour of ticks per market, for tick-volatility sizing
    /// and the tick-spike guard (rules::entry_guards::TickWindow).
    tick_window: Mutex<rules::entry_guards::TickWindow>,
    /// Live exchange order flow pushed by the host, and the notices of
    /// strategies switched off without it (rules::live_flow).
    pub live_flow: rules::live_flow::LiveFlow,
    /// State for the modular charting, alert, order, prop-guard, and audit crates.
    pub(crate) modular: crate::modular::ModularState,
    /// Per-symbol post-settlement rolling LiveDriftGuard circuit breakers (auto-halves size or demotes to WAIT on live decay).
    drift_guards: Mutex<HashMap<String, crate::portfolio_risk::LiveDriftGuard>>,
}

/// The folder ticks are recorded into, when recording is on.
fn record_folder(s: &Settings) -> Option<std::path::PathBuf> {
    (s.record_ticks && !s.tick_store.trim().is_empty())
        .then(|| std::path::PathBuf::from(s.tick_store.trim()))
}

impl Engine {
    pub fn new(
        engine_id: &str,
        settings: Settings,
        ledger: Arc<Ledger>,
        bars: Arc<BarStore>,
        transport: Arc<dyn Transport>,
    ) -> Arc<Self> {
        let (events, _) = broadcast::channel(8192);
        let (symbols_tx, _) = tokio::sync::watch::channel(settings.symbols.clone());
        let signals = ledger
            .kv_get("signals")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let ranker = ledger
            .kv_get("ranker")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(Ranker::default_weights);
        let daily_latch = ledger
            .kv_get("daily_target")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut rule_state = RuleState::default();
        {
            let now = now_ms();
            let mut alerts: Vec<rules::strategy::StrategyAlert> = ledger
                .kv_get("strategy_alerts")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default();
            alerts.retain(|a| a.expires_ms > now - 24 * 3_600_000);
            let n = alerts.len();
            if n > 50 {
                alerts.drain(..n - 50);
            }
            rule_state.strategy_alerts = alerts;
            rule_state.layer_risk = ledger
                .kv_get("layer_risk")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default();
            if let Some(raw) = ledger.kv_get(rules::SPREADS_KEY).ok().flatten() {
                rule_state.load_spreads(&raw, now);
            }
            if let Some(h) = ledger
                .kv_get(rules::carry::SWAP_HISTORY_KEY)
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str(&raw).ok())
            {
                rule_state.swap_history = h;
            }
        }
        let (overdue, overdue_rx) = tokio::sync::mpsc::unbounded_channel();
        let tick_recorder = rules::tick_record::TickRecorder::default();
        tick_recorder.configure(record_folder(&settings));
        let live_flow = rules::live_flow::LiveFlow::new(now_ms());
        if let Some(raw) = ledger.kv_get(rules::live_flow::NOTICES_KEY).ok().flatten() {
            live_flow.load_notices(&raw);
        }
        let modular = crate::modular::ModularState::load(&ledger);
        let engine = Arc::new(Self {
            engine_id: engine_id.to_string(),
            settings: RwLock::new(settings),
            ledger,
            bars,
            transport,
            armed: AtomicBool::new(false),
            session_stopped: Mutex::new(false),
            find_only: AtomicBool::new(false),
            on_demand: AtomicBool::new(false),
            sent_ms: std::sync::atomic::AtomicI64::new(0),
            cleared_without_stop: Mutex::new(None),
            demand: Mutex::new(HashMap::new()),
            transport_up: AtomicBool::new(false),
            last_transport_error: Mutex::new(None),
            snapshot: RwLock::new(None),
            signals: Mutex::new(signals),
            warned: Mutex::new(HashMap::new()),
            alerts: Mutex::new(crate::alerts::AlertState::default()),
            signal_dispatch: tokio::sync::Mutex::new(()),
            snapshot_ms: Mutex::new(0),
            day_equity_ms: Mutex::new(0),
            rule_state: Mutex::new(rule_state),
            daily_latch: Mutex::new(daily_latch),
            day_watch: Default::default(),
            day_settling: Default::default(),
            plans_lock: Default::default(),
            plans_working: Default::default(),
            links_gone: Default::default(),
            close_in_profit_fired: Mutex::new(None),
            builders: Mutex::new(HashMap::new()),
            levels: RwLock::new(HashMap::new()),
            markup_cache: RwLock::new(HashMap::new()),
            ranker: RwLock::new(ranker),
            channel_standings: RwLock::new(HashMap::new()),
            announced_news: Mutex::new(HashMap::new()),
            news: Arc::new(crate::calendar_feed::NewsFeed::from_env()),
            transport_notice: Mutex::new(None),
            events,
            dispatch_lock: tokio::sync::Mutex::new(()),
            protective_lock: tokio::sync::Mutex::new(()),
            overdue,
            overdue_rx: Mutex::new(Some(overdue_rx)),
            symbols_tx,
            tick_recorder,
            tick_window: Mutex::new(rules::entry_guards::TickWindow::default()),
            live_flow,
            modular,
            drift_guards: Mutex::new(HashMap::new()),
        });
        // Rules an older app kept in its fixed set move into the rulebook before anything is checked.
        if let Err(e) = engine.rulebook_adopt_legacy() {
            tracing::warn!(target: "talyon_core::engine", "moving the old fixed rules into the rulebook failed: {e}");
        }
        engine
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
    pub(crate) fn emit(&self, e: Event) {
        let _ = self.events.send(e);
    }
    /// Write a ledger key the engine restores after a restart. A failed write
    /// never changes what the caller does: it is told to the owner as a warning.
    fn persist(&self, key: &str, value: &str) {
        if let Err(e) = self.ledger.kv_set(key, value) {
            self.emit(Event::Warning {
                message: format!(
                    "could not save {key} to the ledger: {e}; it is lost if the app restarts"
                ),
            });
        }
    }
    fn save_strategy_alerts(&self) {
        let json = serde_json::to_string(&self.rule_state.lock().unwrap().strategy_alerts)
            .unwrap_or_default();
        self.persist("strategy_alerts", &json);
    }
    fn save_layer_risk(&self) {
        let json =
            serde_json::to_string(&self.rule_state.lock().unwrap().layer_risk).unwrap_or_default();
        self.persist("layer_risk", &json);
    }
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::SeqCst)
    }
    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }
    pub fn snapshot(&self) -> Option<AccountSnapshot> {
        self.snapshot.read().unwrap().clone()
    }

    pub fn update_settings(&self, mut s: Settings) -> Result<(), EngineError> {
        s.normalize();
        s.validate().map_err(EngineError::Invalid)?;
        // Switching on a strategy with an order-flow check needs the live feed now.
        let now = now_ms();
        if let Some(why) =
            rules::live_flow::refusal(&self.settings(), &s, |sym| self.live_flow.status(sym, now))
        {
            return Err(EngineError::Invalid(why));
        }
        for st in &s.strategies {
            crate::deterministic::validate_strategy(st).map_err(EngineError::Invalid)?;
        }
        // Channel modes and the signal risk flags decide what trades itself;
        // a whole-settings PUT from a screen that loaded them hours earlier
        // can silently revert them (19 Sep: ten channels back on auto). Make
        // every such change visible in the log so it is traceable.
        {
            let before = self.settings();
            for c in &s.signal_channels {
                match before.signal_channels.iter().find(|b| b.id == c.id) {
                    Some(b) if b.mode != c.mode => tracing::warn!(target: "talyon_core::engine",
                        "settings PUT changed channel {} mode {:?} -> {:?}", c.name, b.mode, c.mode),
                    None => {
                        tracing::info!(target: "talyon_core::engine", "settings PUT added channel {} ({:?})", c.name, c.mode)
                    }
                    _ => {}
                }
            }
            if before.signals_ignore_risk_cap != s.signals_ignore_risk_cap
                || before.signals_keep_all_layers != s.signals_keep_all_layers
            {
                tracing::warn!(target: "talyon_core::engine", "settings PUT changed signals_ignore_risk_cap {} -> {}, signals_keep_all_layers {} -> {}",
                    before.signals_ignore_risk_cap, s.signals_ignore_risk_cap, before.signals_keep_all_layers, s.signals_keep_all_layers);
            }
        }
        {
            // Saved and swapped under one write lock, the same lock the auto-add of
            // MT5 symbols saves under, so neither can save an older copy over the other.
            let mut held = self.settings.write().unwrap();
            self.ledger
                .kv_set("settings", &serde_json::to_string(&s).unwrap_or_default())?;
            *held = s.clone();
        }
        if self.live_flow.settle(&s) {
            self.save_flow_notices();
        }
        self.tick_recorder.configure(record_folder(&s));
        self.markup_cache.write().unwrap().clear();
        self.update_stream();
        Ok(())
    }

    pub fn set_stream_on_demand(&self, on: bool) {
        self.on_demand.store(on, Ordering::SeqCst);
        self.update_stream();
    }

    /// A chart or client is showing these symbols: stream them for the next
    /// minute. The chart asks again while it stays open.
    pub fn want_symbols(&self, symbols: &[String]) {
        let now = now_ms();
        {
            let mut demand = self.demand.lock().unwrap();
            for s in symbols.iter().filter(|s| !s.trim().is_empty()) {
                demand.insert(s.clone(), now);
            }
        }
        self.update_stream();
    }

    /// What to stream. On demand: the first listed symbol, anything open or
    /// pending at the broker, what enabled strategies, active channels,
    /// waiting signals and alert lines trade or watch, and what a chart asked
    /// for in the last minute. Bitcoin ticking all weekend for nothing cost
    /// the phone battery and work on every tick.
    pub fn streamed_symbols(&self) -> Vec<String> {
        let settings = self.settings();
        if !self.on_demand.load(Ordering::SeqCst) {
            let mut out = settings.symbols.clone();
            for s in settings.watch_symbols {
                if !s.trim().is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                    out.push(s);
                }
            }
            return out;
        }
        let mut want: Vec<String> = settings.symbols.first().cloned().into_iter().collect();
        if let Some(s) = self.snapshot() {
            want.extend(s.positions.iter().map(|p| p.symbol.clone()));
            want.extend(s.orders.iter().map(|o| o.symbol.clone()));
        }
        for st in settings.strategies.iter().filter(|s| s.enabled) {
            want.extend(st.symbols.iter().cloned());
        }
        for ch in settings
            .signal_channels
            .iter()
            .filter(|c| c.mode != crate::signals::Mode::Off)
        {
            want.extend(ch.symbols.iter().cloned());
            if !ch.default_symbol.is_empty() {
                want.push(ch.default_symbol.clone());
            }
        }
        {
            let signals = self.signals.lock().unwrap();
            want.extend(signals.pending.iter().map(|p| p.plan.symbol.clone()));
            want.extend(signals.baskets.iter().map(|b| b.symbol.clone()));
        }
        if let Ok(alerts) = self.ledger.alert_symbols() {
            want.extend(alerts);
        }
        if let Some(snapshot) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        {
            let account = crate::supervision::transport::account_key(&snapshot);
            if let Ok(symbols) = self.ledger.alert_rule_symbols(&account, now_ms()) {
                want.extend(symbols);
            }
        }
        let now = now_ms();
        {
            let mut demand = self.demand.lock().unwrap();
            demand.retain(|_, at| now - *at < 60_000);
            want.extend(demand.keys().cloned());
        }
        let mut out: Vec<String> = Vec::new();
        for s in want {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            let resolved = self.broker_symbol(trimmed);
            if !out.contains(&resolved) {
                out.push(resolved);
            }
        }
        out
    }

    fn update_stream(&self) {
        let symbols = self.streamed_symbols();
        self.symbols_tx.send_if_modified(|now| {
            let changed = *now != symbols;
            if changed {
                *now = symbols;
            }
            changed
        });
    }

    pub fn stale_ms(&self) -> Option<i64> {
        let ts = *self.snapshot_ms.lock().unwrap();
        if ts == 0 { None } else { Some(now_ms() - ts) }
    }

    /// The broker's own market depth for the order-flow ladder, when the owner
    /// has turned it on (`Settings::broker_depth`; see `crate::broker_depth`).
    pub async fn broker_depth(&self, symbol: &str) -> Result<serde_json::Value, EngineError> {
        if !self.settings().broker_depth {
            return Err(EngineError::Invalid("broker_depth_off".into()));
        }
        Ok(self.transport.broker_depth(symbol).await?)
    }

    /// The broker transport's latest order stage timings (3.14), oldest first.
    pub fn order_timings(&self) -> Vec<crate::transport::timing::OrderTiming> {
        self.transport.order_timings()
    }

    pub fn status(&self) -> EngineStatus {
        let lease = self.ledger.lease(now_ms()).ok().flatten();
        let lease_mine = lease
            .as_ref()
            .map(|l| l.engine_id == self.engine_id)
            .unwrap_or(false);
        EngineStatus {
            engine_id: self.engine_id.clone(),
            armed: self.armed(),
            lease,
            lease_mine,
            transport: self.transport.name().to_string(),
            capabilities: self.transport.capabilities(),
            transport_up: self.transport_up.load(Ordering::SeqCst),
            broker_error: self.last_transport_error.lock().unwrap().clone(),
            stale_ms: self.stale_ms(),
            uncertain: self
                .ledger
                .uncertain()
                .map(|v| v.into_iter().map(|(id, _)| id).collect())
                .unwrap_or_default(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            transport_notice: self.transport_notice(),
            find_only: self.find_only.load(Ordering::SeqCst),
        }
    }

    /// Find signals, never trade: arming (by hand or the re-arm after a
    /// restart) is refused, and an engine already armed is disarmed.
    pub fn set_find_only(&self, on: bool) {
        self.find_only.store(on, Ordering::SeqCst);
        if on && self.armed() {
            self.disarm("find_only");
        }
    }

    /// Say, to every client connected now or within the next ten minutes,
    /// something the owner must know about the connection -- that a switch
    /// was undone, and why.
    pub fn set_transport_notice(&self, message: String) {
        *self.transport_notice.lock().unwrap() = Some((message.clone(), now_ms()));
        self.emit(Event::Warning { message });
    }

    pub fn transport_notice(&self) -> Option<String> {
        const SHOWN_FOR_MS: i64 = 10 * 60 * 1000;
        self.transport_notice
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(_, at)| now_ms() - at < SHOWN_FOR_MS)
            .map(|(m, _)| m.clone())
    }

    pub fn state(&self) -> StateResponse {
        StateResponse {
            account: self.snapshot().unwrap_or_default(),
            engine: self.status(),
            daily_target: self.daily_target_state(),
            today: self.today_state(),
            trade_groups: self.trade_groups(),
            unfinished: self.unfinished_plans(),
        }
    }

    fn day_equity_key(now: i64) -> String {
        format!("day_equity:{}", now / 86_400_000)
    }

    /// Keep one equity sample every five minutes for the day's line.
    fn note_day_equity(&self, equity: f64) {
        if !(equity > 0.0) {
            return;
        }
        let now = now_ms();
        {
            let mut last = self.day_equity_ms.lock().unwrap();
            if now - *last < DAY_EQUITY_EVERY_MS && now / 86_400_000 == *last / 86_400_000 {
                return;
            }
            *last = now;
        }
        let _ = self.day_start_equity(equity);
        let key = Self::day_equity_key(now);
        let mut points: Vec<(i64, f64)> = self
            .ledger
            .kv_get(&key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        if points
            .last()
            .is_some_and(|(at, _)| now - at < DAY_EQUITY_EVERY_MS)
        {
            return;
        }
        points.push((now, equity));
        let _ = self
            .ledger
            .kv_set(&key, &serde_json::to_string(&points).unwrap_or_default());
    }

    /// The day so far; None until an account has been read.
    pub fn today_state(&self) -> Option<TodayState> {
        let snap = self.snapshot().filter(|s| s.equity > 0.0)?;
        let now = now_ms();
        let (mut equity_ms, mut equity): (Vec<i64>, Vec<f64>) = self
            .ledger
            .kv_get(&Self::day_equity_key(now))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<(i64, f64)>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .unzip();
        equity.push(snap.equity);
        equity_ms.push(now);
        // The owner's own daily loss limit: the tightest in the rulebook.
        let own = self.rulebook_day_loss_pct();
        let copies = self.settings().signal_daily_loss_pct;
        let loss_limit_all = own > 0.0 && (copies <= 0.0 || own <= copies);
        let loss_limit_pct = if loss_limit_all { own } else { copies.max(0.0) };
        let (losses, loss_streak) = self.losses_today();
        Some(TodayState {
            start_equity: self.day_start_equity(snap.equity),
            share_start: self.day_share_start(snap.equity),
            start_note: self.day_start_note(),
            equity,
            equity_ms,
            loss_limit_pct,
            loss_limit_all,
            losses,
            loss_streak,
            days: self.past_days(now_ms()),
        })
    }

    /// Each earlier day's close, oldest first: the year rebuilt from broker
    /// history when it is there for this account, else the samples this
    /// engine kept itself (days with none are left out).
    fn past_days(&self, now: i64) -> Vec<DayClose> {
        let today = now / 86_400_000;
        if let Some(rebuilt) = self.year_closes(today) {
            return rebuilt;
        }
        (today - PAST_DAYS..today)
            .filter_map(|day| {
                let raw = self
                    .ledger
                    .kv_get(&format!("day_equity:{day}"))
                    .ok()
                    .flatten()?;
                let (_, equity) = *serde_json::from_str::<Vec<(i64, f64)>>(&raw).ok()?.last()?;
                (equity > 0.0).then_some(DayClose {
                    day_ms: day * 86_400_000,
                    equity,
                })
            })
            .collect()
    }

    /// Read back which roots were already layered on this account, once per
    /// account the engine reads.
    fn load_layered(&self, st: &mut rules::RuleState, snap: &AccountSnapshot) {
        let who = (snap.login, snap.server.clone());
        if st.layered_for.as_ref() == Some(&who) {
            return;
        }
        st.layered = self
            .ledger
            .kv_get(&format!("layered:{}:{}", who.0, who.1))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<std::collections::HashSet<i64>>(&raw).ok())
            .unwrap_or_default();
        st.layered_for = Some(who);
    }

    fn save_layered(&self, st: &rules::RuleState) {
        let Some((login, server)) = st.layered_for.as_ref() else {
            return;
        };
        if let Ok(raw) = serde_json::to_string(&st.layered) {
            let _ = self
                .ledger
                .kv_set(&format!("layered:{login}:{server}"), &raw);
        }
    }

    /// The rebuilt year for the account now read, if it was made yesterday or today.
    fn year_closes(&self, today: i64) -> Option<Vec<DayClose>> {
        let login = self.snapshot()?.login;
        let raw = self.ledger.kv_get(YEAR_CLOSES_KEY).ok().flatten()?;
        let kept: YearCloses = serde_json::from_str(&raw).ok()?;
        (kept.login == login && today - kept.made_day <= 1 && !kept.days.is_empty()).then(|| {
            kept.days
                .into_iter()
                .filter(|d| {
                    d.day_ms / 86_400_000 < today && d.day_ms / 86_400_000 >= today - PAST_DAYS
                })
                .collect()
        })
    }

    /// Rebuild the year of daily closes from broker history, once a day per
    /// account. Off every lock and loop that matters: on the native session a
    /// year of deals can take the broker 30 s.
    async fn refresh_year_closes(&self) {
        let Some(snap) = self.snapshot().filter(|s| s.effective_balance() > 0.0) else {
            return;
        };
        let now_s = now_ms() / 1000;
        let today = now_s / 86_400;
        let fresh = self
            .ledger
            .kv_get(YEAR_CLOSES_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<YearCloses>(&raw).ok())
            .is_some_and(|k| k.login == snap.login && k.made_day == today);
        let drift_fresh = self
            .ledger
            .kv_get(DRIFT_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<DriftReadings>(&raw).ok())
            .is_some_and(|k| k.login == snap.login && k.made_day == today);
        if fresh && drift_fresh {
            return;
        }
        let from = (today - PAST_DAYS) * 86_400;
        let deals = match tokio::time::timeout(
            Duration::from_secs(120),
            self.transport.deals(from, now_s + 60),
        )
        .await
        {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                tracing::info!(target: "talyon_core::engine", "year of history not read: {e}");
                return;
            }
            Err(_) => {
                tracing::info!(target: "talyon_core::engine", "year of history timed out");
                return;
            }
        };
        self.note_stop_fills(&deals);
        // A deposit still being looked into would be counted in the peak twice.
        self.settle_days(Duration::from_secs(45)).await;
        // The balance/credit may have moved while the history came; read it again.
        let balance = self
            .snapshot()
            .filter(|s| s.login == snap.login)
            .map(|s| s.effective_balance())
            .unwrap_or_else(|| snap.effective_balance());
        let readings = DriftReadings {
            login: snap.login,
            made_day: today,
            verdicts: drift_readings(&self.settings(), &deals, snap.equity),
        };
        let _ = self.ledger.kv_set(
            DRIFT_KEY,
            &serde_json::to_string(&readings).unwrap_or_default(),
        );
        let days = rebuild_day_closes(balance, &deals, today, PAST_DAYS);
        let moves = self.transport.money_moves(from).unwrap_or_default();
        self.peak_from_history([crate::day_worth::highest_close(
            balance, &deals, &moves, today,
        )]);
        let kept = YearCloses {
            login: snap.login,
            made_day: today,
            days,
        };
        let _ = self.ledger.kv_set(
            YEAR_CLOSES_KEY,
            &serde_json::to_string(&kept).unwrap_or_default(),
        );
    }

    async fn ensure_day(
        &self,
        snap: &AccountSnapshot,
        target_pct: f64,
    ) -> Option<DailyTargetLatch> {
        let offset = snap.server_utc_offset_seconds.unwrap_or(0);
        let day = broker_day(now_ms() / 1000, offset);
        {
            let latch = self.daily_latch.lock().unwrap();
            if latch.day == day
                && latch.start_equity > 0.0
                && (latch.target_pct - target_pct).abs() < 1e-9
            {
                return Some(latch.clone());
            }
        }
        let carried = {
            let latch = self.daily_latch.lock().unwrap();
            (latch.day == day && latch.start_equity > 0.0).then_some(latch.start_equity)
        };
        let start = match carried {
            Some(v) => v,
            None => {
                let now = now_ms() / 1000;
                let server_now = now + offset;
                let midnight = server_now - server_now.rem_euclid(86_400) - offset;
                let deals = tokio::time::timeout(
                    Duration::from_millis(250),
                    self.transport.deals(midnight, now + 60),
                )
                .await
                .ok()?
                .ok()?;
                // Today's gain is what trades opened today made, closed or
                // open, plus what carried trades make from here on. Worked
                // back from equity, not the balance: a trade carried over
                // midnight already in profit banked the day on the first
                // read (22 Nov), and broker credit is in equity but not the
                // balance. A carried trade's value at midnight would need
                // slow history, so its earlier profit is left out instead.
                let opened_today: std::collections::HashSet<i64> = deals
                    .iter()
                    .filter(|d| matches!(d.entry, DealEntry::In | DealEntry::InOut))
                    .map(|d| d.position_id)
                    .collect();
                let closed: f64 = deals
                    .iter()
                    .filter(|d| opened_today.contains(&d.position_id))
                    .map(|d| d.net())
                    .sum();
                let open: f64 = snap
                    .positions
                    .iter()
                    .filter(|p| opened_today.contains(&p.ticket))
                    .map(|p| p.profit + p.swap)
                    .sum();
                snap.equity - closed - open
            }
        };
        if !start.is_finite() || start <= 0.0 {
            return None;
        }
        let fresh = DailyTargetLatch {
            day,
            start_equity: start,
            hit: false,
            target_pct,
        };
        *self.daily_latch.lock().unwrap() = fresh.clone();
        self.persist(
            "daily_target",
            &serde_json::to_string(&fresh).unwrap_or_default(),
        );
        Some(fresh)
    }

    /// Money paid in or taken out is neither gain nor loss on the day: the target is a percentage, and stays as far away.
    pub(crate) fn move_daily_target(&self, steps: &[crate::day_worth::Step]) {
        let mut latch = self.daily_latch.lock().unwrap();
        if steps.is_empty() || !(latch.start_equity > 0.0) {
            return;
        }
        latch.start_equity = crate::day_worth::by_share(latch.start_equity, steps, i64::MIN);
        self.persist(
            "daily_target",
            &serde_json::to_string(&*latch).unwrap_or_default(),
        );
    }

    pub(crate) async fn evaluate_daily_target(
        &self,
        snap: &AccountSnapshot,
    ) -> Option<rules::DailyTarget> {
        let rule = self.settings().daily_target;
        let effective = snap.effective_balance();
        if !rule.enabled || rule.target_pct <= 0.0 || effective <= 0.0 {
            return None;
        }
        let _guard = self.dispatch_lock.lock().await;
        let current = self.snapshot()?;
        if current.login != snap.login || current.server != snap.server {
            return None;
        }
        let latch = self.ensure_day(snap, rule.target_pct).await?;
        let target_cash = latch.start_equity * rule.target_pct / 100.0;
        let gain = snap.equity - latch.start_equity;
        // A deposit is not a gain: wait until it is known what a jump in the balance was.
        let hit = latch.hit || gain >= target_cash && !self.money_in_doubt();
        if hit && !latch.hit {
            let banked = DailyTargetLatch {
                hit: true,
                ..latch.clone()
            };
            *self.daily_latch.lock().unwrap() = banked.clone();
            self.persist(
                "daily_target",
                &serde_json::to_string(&banked).unwrap_or_default(),
            );
            self.emit(Event::Warning {
                message: format!(
                    "daily target reached: {gain:+.2} on the day ({:.2}%), protecting open trades",
                    gain / latch.start_equity * 100.0
                ),
            });
        }
        if !hit {
            return Some(rules::DailyTarget::default());
        }
        let required = (target_cash - (effective - latch.start_equity)).max(0.0);
        Some(rules::DailyTarget {
            hit: true,
            floors: rules::daily_target::allocate(required, &snap.positions),
        })
    }

    /// "Close all when in profit": once per trigger, close every position in
    /// scope when together they reach the target. The latch clears when none
    /// of them is left open, so the next basket can trigger again.
    async fn run_close_in_profit(&self, snap: &AccountSnapshot) {
        let rule = self.settings().close_in_profit;
        if !rule.enabled || !self.armed() {
            *self.close_in_profit_fired.lock().unwrap() = None;
            return;
        }
        if rules::close_in_profit::in_scope(&rule, &snap.positions).is_empty() {
            *self.close_in_profit_fired.lock().unwrap() = None;
            return;
        }
        let fired = {
            let mut latch = self.close_in_profit_fired.lock().unwrap();
            if latch.is_some() {
                return;
            }
            let cmds = rules::close_in_profit::close_in_profit(&rule, &snap.positions, snap.equity);
            if cmds.is_empty() {
                return;
            }
            let at = now_ms();
            *latch = Some(at);
            (at, cmds)
        };
        let (at, cmds) = fired;
        let net: f64 = rules::close_in_profit::in_scope(&rule, &snap.positions)
            .iter()
            .map(|p| rules::daily_target::net_open(p))
            .sum();
        let scope = if rule.symbol.trim().is_empty() {
            "all trades".to_string()
        } else {
            rule.symbol.trim().to_string()
        };
        self.emit(Event::Warning {
            message: format!(
                "close all when in profit: {scope} up {net:+.2} {}, closing {} trade(s)",
                snap.currency,
                cmds.len()
            ),
        });
        let account = short_hash(&format!("{}@{}", snap.login, snap.server));
        for cmd in cmds {
            let ticket = cmd.target().map(|t| t.1).unwrap_or_default();
            let id = format!("cip:{account}:{at}:{ticket}");
            match self
                .mutate_inner(
                    MutateRequest {
                        client_mutation_id: id,
                        command: cmd,
                        risk_cash: None,
                    },
                    true,
                    false,
                )
                .await
            {
                Ok(r) if r.ok => {}
                Ok(r) => self.emit(Event::Warning {
                    message: format!(
                        "close all when in profit: could not close {ticket}: {}",
                        r.error
                    ),
                }),
                Err(e) => self.emit(Event::Warning {
                    message: format!("close all when in profit: could not close {ticket}: {e}"),
                }),
            }
        }
    }

    pub fn daily_target_state(&self) -> Option<DailyTargetState> {
        let rule = self.settings().daily_target;
        if !rule.enabled {
            return None;
        }
        let latch = self.daily_latch.lock().unwrap().clone();
        let equity = self.snapshot().map(|s| s.equity).unwrap_or(0.0);
        let gain_pct = if latch.start_equity > 0.0 {
            (equity - latch.start_equity) / latch.start_equity * 100.0
        } else {
            0.0
        };
        Some(DailyTargetState {
            day: latch.day,
            start_equity: latch.start_equity,
            gain_pct,
            target_pct: rule.target_pct,
            hit: latch.hit,
            mode: match rule.mode {
                crate::settings::AfterTarget::Stop => "stop",
                crate::settings::AfterTarget::Reduce => "reduce",
                crate::settings::AfterTarget::Continue => "continue",
            }
            .into(),
        })
    }

    fn after_target(&self) -> Option<crate::settings::AfterTarget> {
        let rule = self.settings().daily_target;
        if !rule.enabled {
            return None;
        }
        self.daily_latch.lock().unwrap().hit.then_some(rule.mode)
    }

    pub fn arm(&self, ack: &ArmAck) -> Result<EngineStatus, EngineError> {
        let stopped = self.session_stopped.lock().unwrap();
        if *stopped {
            return Err(EngineError::Invalid("session_stopped".into()));
        }
        if self.find_only.load(Ordering::SeqCst) {
            return Err(EngineError::Invalid("find_only".into()));
        }
        if !ack.warning_read {
            return Err(EngineError::Invalid("warning_not_acknowledged".into()));
        }
        let mode = self.snapshot().and_then(|s| s.account_mode);
        if !matches!(
            mode.as_deref(),
            Some("demo") | Some("contest") | Some("sim")
        ) && !ack.real_account
        {
            return Err(EngineError::Invalid("real_account_not_acknowledged".into()));
        }
        match self
            .ledger
            .acquire_lease(&self.engine_id, now_ms(), LEASE_TTL_S)?
        {
            LeaseState::Acquired => {}
            LeaseState::HeldBy(info) => return Err(EngineError::LeaseHeldBy(info.engine_id)),
        }
        self.armed.store(true, Ordering::SeqCst);
        self.persist(
            "arm_intent",
            &serde_json::to_string(ack).unwrap_or_default(),
        );
        // The account it was armed on: it re-arms by itself only on that one.
        if let Some(s) = self.snapshot().filter(|s| s.login != 0) {
            self.persist("arm_account", &format!("{}@{}", s.login, s.server));
        }
        let st = self.status();
        self.emit(Event::Lease {
            armed: true,
            lease: st.lease.clone(),
            reason: "armed".into(),
        });
        Ok(st)
    }

    /// Say a thing is wrong once, not once per attempt. The tick stream
    /// reconnects on a backoff and every attempt used to raise its own
    /// warning, which reaches the phone as a notification: a quiet weekend
    /// produced 48 identical alerts. The same trouble now speaks once, and
    /// again only if it is still going on half an hour later. The log gets
    /// every attempt.
    pub(crate) fn warn(&self, message: impl Into<String>) {
        const WARN_REPEAT_MS: i64 = 30 * 60_000;
        let message = message.into();
        tracing::warn!(target: "talyon_core::engine", "{message}");
        let now = now_ms();
        {
            let mut warned = self.warned.lock().unwrap();
            if let Some(last) = warned.get(&message) {
                if now - last < WARN_REPEAT_MS {
                    return;
                }
            }
            warned.insert(message.clone(), now);
        }
        self.emit(Event::Warning { message });
    }

    /// Whatever was wrong is working again: say so (only if we complained),
    /// and let it warn afresh if it breaks later.
    pub(crate) fn recovered(&self, message: &str, good_news: &str) {
        if self.warned.lock().unwrap().remove(message).is_some() {
            tracing::info!(target: "talyon_core::engine", "{good_news}");
            self.emit(Event::Warning {
                message: good_news.to_string(),
            });
        }
    }

    /// Permanently end this host session, serializing against in-flight arming.
    pub fn stop_session(&self) {
        let mut stopped = self.session_stopped.lock().unwrap();
        if *stopped {
            return;
        }
        *stopped = true;
        self.disarm("handoff");
    }

    pub fn disarm(&self, reason: &str) -> EngineStatus {
        // The intent goes first: the heartbeat re-arms from it, and must not
        // find it between the two steps.
        if !Self::disarm_is_temporary(reason) {
            self.persist("arm_intent", "");
        }
        self.armed.store(false, Ordering::SeqCst);
        let _ = self.ledger.release_lease(&self.engine_id);
        let st = self.status();
        self.emit(Event::Lease {
            armed: false,
            lease: st.lease.clone(),
            reason: reason.into(),
        });
        st
    }

    /// The engine stopped by itself and may arm again once the trouble is
    /// over. Every other reason is somebody's decision ("Close everything",
    /// a switch in an app), and stays off until they arm it again.
    fn disarm_is_temporary(reason: &str) -> bool {
        matches!(
            reason,
            "lease_lost"
                | "lease_expired"
                | "account_state_unavailable"
                | "account_changed"
                | "find_only"
                | "shutdown"
                | "desktop_shutdown"
        )
    }

    pub fn rearm_if_intended(&self) {
        if self.armed() {
            return;
        }
        let raw = match self.ledger.kv_get("arm_intent").ok().flatten() {
            Some(s) if !s.is_empty() => s,
            _ => return,
        };
        // Armed on one account, never on another: after a switch it waits for
        // that account to come back.
        let armed_on = self
            .ledger
            .kv_get("arm_account")
            .ok()
            .flatten()
            .filter(|a| !a.is_empty());
        let now_on = self
            .snapshot()
            .filter(|s| s.login != 0)
            .map(|s| format!("{}@{}", s.login, s.server));
        if let (Some(a), Some(n)) = (&armed_on, &now_on) {
            if a != n {
                return;
            }
        }
        let ack: ArmAck = match serde_json::from_str(&raw) {
            Ok(a) => a,
            Err(_) => return,
        };
        match self.arm(&ack) {
            Ok(_) => tracing::info!("re-armed from stored intent"),
            Err(e) => tracing::debug!("re-arm from stored intent not possible now: {e:?}"),
        }
    }

    fn heartbeat(&self) {
        if !self.armed() {
            return;
        }
        if !matches!(
            self.ledger
                .heartbeat(&self.engine_id, now_ms(), LEASE_TTL_S),
            Ok(true)
        ) {
            self.disarm("lease_lost");
        }
    }

    pub fn save_signals(&self) {
        let json = serde_json::to_string(&*self.signals.lock().unwrap()).unwrap_or_default();
        self.persist("signals", &json);
    }

    pub async fn refresh_snapshot(&self) -> Result<(), TransportError> {
        // A pre-send snapshot must not race a successful reservation rename.
        let _guard = self.dispatch_lock.lock().await;
        let observed = self.transport.snapshot().await.and_then(|snapshot| {
            if crate::supervision::transport::complete(&snapshot) {
                Ok(snapshot)
            } else {
                Err(TransportError::Unavailable(
                    "account snapshot is incomplete".into(),
                ))
            }
        });
        match observed {
            Ok(mut snap) => {
                if snap.timestamp_ms == 0 {
                    snap.timestamp_ms = now_ms();
                }
                if let Some(prev) = self
                    .snapshot
                    .read()
                    .unwrap()
                    .as_ref()
                    .filter(|prev| prev.login == snap.login && prev.server == snap.server)
                {
                    for (sym, q) in &prev.quotes {
                        if snap
                            .quotes
                            .get(sym)
                            .map(|n| n.time_ms < q.time_ms)
                            .unwrap_or(true)
                        {
                            snap.quotes.insert(sym.clone(), q.clone());
                        }
                    }
                }
                reprice(&mut snap, None);
                let gone_quiet: Vec<String> = snap
                    .quotes
                    .iter()
                    .filter(|(_, q)| snap.timestamp_ms.saturating_sub(q.time_ms) > QUOTE_STALE_MS)
                    .map(|(s, _)| s.clone())
                    .collect();
                if !gone_quiet.is_empty() {
                    let _ = self.transport.resubscribe(&gone_quiet).await;
                }
                let previous = self.snapshot().filter(|previous| {
                    previous.login == snap.login && previous.server == snap.server
                });
                let position_events = previous
                    .as_ref()
                    .map(|p| diff_positions(&p.positions, &snap.positions))
                    .unwrap_or_default();
                let changed = previous
                    .as_ref()
                    .map(|p| {
                        p.positions != snap.positions
                            || p.orders != snap.orders
                            || p.balance != snap.balance
                            || (p.equity - snap.equity).abs() > 1e-9
                    })
                    .unwrap_or(true);
                let pruned_risk = {
                    let mut st = self.rule_state.lock().unwrap();
                    self.load_layered(&mut st, &snap);
                    let before = st.layered.len();
                    let risk_before = st.layer_risk.len();
                    st.prune(&snap.positions);
                    if st.layered.len() != before {
                        self.save_layered(&st);
                    }
                    st.layer_risk.len() != risk_before
                };
                if pruned_risk {
                    self.save_layer_risk();
                }
                self.reset_if_account_changed(&snap)?;
                self.watch_days(&snap, now_ms());
                self.auto_add_watched_symbols(&snap);
                self.ledger
                    .strategy_positions(snap.login, &snap.server, &snap.positions)
                    .map_err(|e| {
                        TransportError::Other(format!("cannot save strategy ownership: {e}"))
                    })?;
                self.restore_mobile_breakeven(&snap);
                self.restore_trade_trailing(&snap);
                self.release_closed_reservations(&snap, previous.as_ref());
                let mut lost = false;
                if let Some(p) = previous.as_ref() {
                    for old in p
                        .positions
                        .iter()
                        .filter(|old| !snap.positions.iter().any(|n| n.ticket == old.ticket))
                    {
                        self.note_close(old.profit);
                        self.rule_note_close(&old.symbol, old.profit);
                        self.record_drift_from_close(&old.symbol, old.profit, snap.equity);
                        lost |= old.profit < 0.0;
                    }
                }
                *self.snapshot_ms.lock().unwrap() = now_ms();
                if self
                    .settings
                    .read()
                    .unwrap()
                    .strategies
                    .iter()
                    .any(|s| s.spread_guard_k > 0.0)
                {
                    let save = {
                        let mut rs = self.rule_state.lock().unwrap();
                        for (symbol, q) in &snap.quotes {
                            if q.ask >= q.bid && q.bid > 0.0 {
                                rs.observe_spread(
                                    symbol,
                                    q.time_ms.div_euclid(1000),
                                    q.ask - q.bid,
                                );
                            }
                        }
                        rs.spreads_to_save(now_ms())
                    };
                    if let Some(json) = save {
                        self.persist(rules::SPREADS_KEY, &json);
                    }
                }
                // The broker's live swap, recorded once per symbol per day.
                let swaps = {
                    let mut rs = self.rule_state.lock().unwrap();
                    let now_s = now_ms() / 1000;
                    let mut fresh = false;
                    for spec in snap.specs.values() {
                        fresh |= rs.swap_history.record(spec, now_s);
                    }
                    fresh
                        .then(|| serde_json::to_string(&rs.swap_history).ok())
                        .flatten()
                };
                if let Some(json) = swaps {
                    self.persist(rules::carry::SWAP_HISTORY_KEY, &json);
                }
                *self.snapshot.write().unwrap() = Some(snap.clone());
                drop(_guard);
                if let Some(p) = previous.as_ref() {
                    self.note_pending_fills(p, &snap);
                }
                // A losing close can set off the next link of a chained rule.
                if lost {
                    self.rule_chains_after_close(&snap);
                }
                *self.last_transport_error.lock().unwrap() = None;
                if !self.transport_up.swap(true, Ordering::SeqCst) {
                    self.emit(Event::Transport {
                        name: self.transport.name().into(),
                        up: true,
                        message: "connected".into(),
                    });
                }
                for ev in position_events {
                    self.emit(ev);
                }
                if changed {
                    self.emit(Event::Snapshot(snap.clone()));
                }
                self.update_stream();
                self.note_day_equity(snap.equity);
                let _ = self.evaluate_daily_target(&snap).await;
                self.run_close_in_profit(&snap).await;
                self.modular_on_snapshot(&snap).await;
                Ok(())
            }
            Err(e) => {
                let msg = e.to_string();
                let was_up = self.transport_up.swap(false, Ordering::SeqCst);
                let changed_err = {
                    let mut guard = self.last_transport_error.lock().unwrap();
                    let changed = guard.as_deref() != Some(msg.as_str());
                    if changed {
                        *guard = Some(msg.clone());
                    }
                    changed
                };
                if was_up || changed_err {
                    self.emit(Event::Transport {
                        name: self.transport.name().into(),
                        up: false,
                        message: msg,
                    });
                }
                Err(e)
            }
        }
    }

    /// Auto-add any symbol with an open MT5 position or pending order to the
    /// quote/watchlist-only `settings.watch_symbols` list so the Markets page
    /// and quote stream pick it up automatically without exposing it to
    /// empty-symbols strategies, channels, or protections.
    fn auto_add_watched_symbols(&self, snap: &AccountSnapshot) {
        let mut candidates: Vec<&str> = Vec::new();
        for p in &snap.positions {
            if !p.symbol.trim().is_empty() {
                candidates.push(p.symbol.as_str());
            }
        }
        for o in &snap.orders {
            if !o.symbol.trim().is_empty() {
                candidates.push(o.symbol.as_str());
            }
        }
        if candidates.is_empty() {
            return;
        }
        {
            let mut guard = self.settings.write().unwrap();
            let mut added = false;
            for sym in candidates {
                let valid = sym.len() <= 64
                    && sym
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-+#".contains(&c));
                if !valid {
                    continue;
                }
                if guard.symbols.iter().any(|s| s.eq_ignore_ascii_case(sym))
                    || guard
                        .watch_symbols
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(sym))
                {
                    continue;
                }
                if guard.watch_symbols.len() >= 200 {
                    break;
                }
                guard.watch_symbols.push(sym.to_string());
                added = true;
            }
            // Saved while the lock is held: a settings change made at the same moment
            // waits, so an older copy can never be saved over it.
            if added {
                let _ = self.ledger.kv_set(
                    "settings",
                    &serde_json::to_string(&*guard).unwrap_or_default(),
                );
            }
        };
    }

    fn reset_if_account_changed(&self, snap: &AccountSnapshot) -> Result<(), TransportError> {
        if snap.login == 0 {
            return Ok(());
        }
        let seen = self
            .ledger
            .kv_get("account_login")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i64>().ok());
        let old_server = self.ledger.kv_get("account_server").ok().flatten();
        self.ledger
            .activate_account(snap.login, &snap.server)
            .map_err(|error| {
                self.disarm("account_state_unavailable");
                TransportError::Other(format!("cannot select account ledger: {error}"))
            })?;
        if seen == Some(snap.login) && old_server.as_deref() == Some(snap.server.as_str()) {
            return Ok(());
        }
        if seen.is_some() {
            // Not the owner's disarm: 25 Sep, a test logged the shared terminal
            // into another demo account, the desk took it as "user", dropped
            // the owner's arm and stayed off all day with no word. Now it says
            // why, the phone alerts, and it re-arms when the account is back.
            tracing::warn!(target: "talyon_core::engine", "MT5 account changed from {} to {}@{}: disarmed until it is back",
                seen.map(|l| l.to_string()).unwrap_or_default(), snap.login, snap.server);
            self.disarm("account_changed");
            *self.daily_latch.lock().unwrap() = DailyTargetLatch::default();
            self.forget_days();
            self.persist("daily_target", "");
            self.rule_state.lock().unwrap().prune(&[]);
            self.save_layer_risk();
            // Never manage the previous account's ticket numbers on the new account.
            let old = serde_json::to_string(&*self.signals.lock().unwrap()).unwrap_or_default();
            let _ = self.ledger.kv_set(
                &format!(
                    "signals_account_{}_{}",
                    old_server.as_deref().unwrap_or("legacy_unbound"),
                    seen.unwrap_or(0)
                ),
                &old,
            );
            let restored = self
                .ledger
                .kv_get(&format!("signals_account_{}_{}", snap.server, snap.login))
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default();
            *self.signals.lock().unwrap() = restored;
            self.save_signals();
            self.emit(Event::Warning {
                message: format!(
                    "account switched to {}; explicit re-arm required",
                    snap.login
                ),
            });
        }
        let _ = self.ledger.kv_set("account_login", &snap.login.to_string());
        let _ = self.ledger.kv_set("account_server", &snap.server);
        Ok(())
    }

    /// A ticket's reservation goes once the ticket has left the book. Tied to
    /// having seen it close between two snapshots, a trade that closed while
    /// the app was stopped or reconnecting kept its risk reserved for good;
    /// they piled up until every manual trade was refused as over the cap
    /// (29 Sep). A reservation younger than two minutes is left alone: an
    /// order just sent may not be in the broker's list yet.
    fn release_closed_reservations(
        &self,
        snap: &AccountSnapshot,
        previous: Option<&AccountSnapshot>,
    ) {
        if !crate::supervision::transport::complete(snap) {
            return;
        }
        let Ok(held) = self.ledger.reservation_ages() else {
            return;
        };
        for (k, created) in held {
            if let Some(t) = k.strip_prefix("t:").and_then(|s| s.parse::<i64>().ok()) {
                let was_seen =
                    previous.is_some_and(|p| p.position(t).is_some() || p.order(t).is_some());
                if snap.position(t).is_none()
                    && snap.order(t).is_none()
                    && (was_seen || now_ms() - created > 120_000)
                {
                    let _ = self.ledger.release(&k);
                }
            } else if now_ms() - created > 120_000
                && matches!(
                    self.ledger.mutation_status(&k).ok().flatten().as_deref(),
                    Some("succeeded" | "rejected")
                )
            {
                // A settled request's risk is either gone or held by its
                // ticket (every open ticket reserves its own); left under
                // the request id it counts twice, or for ever.
                let _ = self.ledger.release(&k);
            }
        }
    }

    pub fn on_tick(self: &Arc<Self>, tick: Tick) -> Vec<(Timeframe, Bar, bool)> {
        let mut offset = None;
        {
            let mut snap = self.snapshot.write().unwrap();
            if let Some(s) = snap.as_mut() {
                offset = s.server_utc_offset_seconds;
                let newer = s
                    .quotes
                    .get(&tick.symbol)
                    .map(|q| tick.time_ms >= q.time_ms)
                    .unwrap_or(true);
                if newer {
                    s.quotes.insert(tick.symbol.clone(), tick.clone());
                    reprice(s, Some(&tick.symbol));
                }
            }
        }
        let updates = {
            let mut b = self.builders.lock().unwrap();
            let builder = b.entry(tick.symbol.clone()).or_insert_with(|| {
                let mut lb = LiveBarBuilder::new(&tick.symbol);
                // Seed from stored broker history before the first live tick so a
                // mid-candle reconnect widens the real forming bar instead of
                // building a detached partial candle.
                for tf in Timeframe::ALL {
                    if let Ok(latest) = self.bars.latest(&tick.symbol, tf, 1, None) {
                        if let Some(last) = latest.last() {
                            lb.seed(tf, *last);
                        }
                    }
                }
                lb
            });
            builder.on_tick(&tick)
        };
        for (tf, bar, closed) in &updates {
            if *closed && self.closed_was_partial(&tick.symbol, *tf) {
                // Started part-way through (a quiet stream, a restart): its open and range are
                // wrong, so it is never stored. The broker's own bar replaces it, fetched aside.
                self.refresh_bar_from_broker(&tick.symbol, *tf, bar.time);
            } else if *closed {
                let _ = self
                    .bars
                    .upsert(&tick.symbol, *tf, std::slice::from_ref(bar));
                self.markup_cache
                    .write()
                    .unwrap()
                    .remove(&(tick.symbol.clone(), tf.name().to_string()));
                if *tf == LEVELS_TF {
                    self.refresh_levels(&tick.symbol);
                }
                self.emit(Event::Markup {
                    symbol: tick.symbol.clone(),
                    tf: tf.name().into(),
                });
                for id in self.closure_stops_hit(&tick.symbol, tf.minutes(), bar.close) {
                    let me = Arc::clone(self);
                    let level_tf = tf.name().to_string();
                    tokio::spawn(async move {
                        tracing::info!(target: "talyon_core::signals", "{id}: {level_tf} candle closed through the stop the channel gave");
                        if let Err(e) = me
                            .manage_basket(
                                &id,
                                &[
                                    crate::signals::parse::Action::CloseAll,
                                    crate::signals::parse::Action::CancelPending,
                                ],
                            )
                            .await
                        {
                            tracing::warn!(target: "talyon_core::signals", "{id}: closing on candle close failed: {e}");
                        }
                    });
                }
            }
            self.emit(Event::Bar {
                symbol: tick.symbol.clone(),
                tf: tf.name().into(),
                bar: *bar,
                closed: *closed,
            });
        }
        if tick.ask >= tick.bid && tick.bid > 0.0 {
            self.tick_window.lock().unwrap().record(
                &tick.symbol,
                rules::ticks::Tick {
                    time_ms: tick.time_ms,
                    bid: tick.bid,
                    ask: tick.ask,
                },
            );
        }
        self.check_alerts(&tick);
        self.modular_on_tick(&tick);
        // No lock held: a queue push, or nothing when recording is off (or
        // the broker's clock is not known yet: days are on its calendar).
        if let Some(offset) = offset {
            self.tick_recorder.record(
                &tick.symbol,
                rules::ticks::Tick {
                    time_ms: tick.time_ms,
                    bid: tick.bid,
                    ask: tick.ask,
                },
                offset,
            );
        }
        self.emit(Event::Tick(tick));
        updates
    }

    fn check_alerts(&self, tick: &Tick) {
        if let Some(snapshot) = self
            .snapshot()
            .filter(crate::supervision::transport::complete)
        {
            let account = crate::supervision::transport::account_key(&snapshot);
            match self.ledger.evaluate_alert_rules(
                &account,
                &tick.symbol,
                tick.bid,
                tick.ask,
                tick.time_ms,
            ) {
                Ok(fired) => {
                    for crate::price_alerts::FiredAlert { rule, fire } in fired {
                        let (title, body) = rule.fire_text(&fire);
                        crate::alert_rules::post_webhook(
                            &rule, &title, &body, fire.price, fire.at_ms,
                        );
                        self.emit(Event::PriceAlert {
                            trigger_id: crate::alert_rules::trigger_id(&rule, fire.at_ms),
                            id: rule.id.clone(),
                            version: rule.version,
                            symbol: rule.symbol.clone(),
                            level: rule.trigger.level(),
                            price: fire.price,
                            upward: fire.upward,
                            at_ms: fire.at_ms,
                            title,
                            body,
                            sound: rule.sound.clone(),
                        });
                    }
                }
                Err(error) => self.emit(Event::Warning {
                    message: format!("Price alert persistence failed: {error}"),
                }),
            }
        }
        let drawings = match self.ledger.drawings(&tick.symbol) {
            Ok(d) => d,
            Err(_) => return,
        };
        let crossings = {
            let mut st = self.alerts.lock().unwrap();
            st.retain(&tick.symbol, &drawings);
            st.check(&tick.symbol, tick.mid(), tick.time_ms / 1000, &drawings)
        };
        for c in crossings {
            self.emit(Event::Alert {
                symbol: c.symbol,
                drawing: c.drawing_id,
                kind: c.kind,
                level: c.level,
                price: c.price,
                upward: c.upward,
            });
        }
    }

    fn refresh_levels(&self, symbol: &str) {
        let boundary = crate::candles::bucket(now_ms() / 1000, LEVELS_TF);
        let bars = self
            .bars
            .latest(symbol, LEVELS_TF, LEVELS_BARS, Some(boundary))
            .unwrap_or_default();
        if bars.len() < 30 {
            return;
        }
        let spec = self.spec_for(symbol);
        let cfg = self.settings.read().unwrap().markup.clone();
        let ranker = self.ranker.read().unwrap().clone();
        let m = markup::compute(symbol, LEVELS_TF.name(), &bars, &spec, &cfg, &ranker);
        self.levels.write().unwrap().insert(
            symbol.to_string(),
            m.levels.iter().map(|l| l.price).collect(),
        );
    }

    /// The broker's own spelling of a symbol the app asked for. Brokers name
    /// things `XAUUSDm`, `DXY.cash`, `USOUSD`, `XTIUSD` or `USTEC`, so
    /// uppercasing or sending a canonical name like `USOIL` asked the broker
    /// for a symbol it does not have.
    ///
    /// Resolution order:
    /// 1. Exact match in broker specs or configured symbols.
    /// 2. Case-insensitive match.
    /// 3. Broker suffix / canonical market-alias match in the broker's live
    ///    specs (e.g. `USOIL` -> `USOUSD` / `XTIUSD` / `USOIL.cash`, `NAS100`
    ///    -> `USTEC`, `EURUSD` -> `EURUSDm`).
    /// 4. Otherwise the request as typed.
    pub fn broker_symbol(&self, requested: &str) -> String {
        let requested = requested.trim();
        let snapshot = self.snapshot.read().unwrap();
        let settings = self.settings.read().unwrap();
        // The broker's own names (and its aliases) come first: a settings list
        // can hold a generic name (the defaults say NAS100) that this broker
        // calls USTEC, and it must not hide the broker's name.
        let pick = |names: &mut dyn Iterator<Item = &String>| {
            let mut folded = None;
            for name in names {
                if name == requested {
                    return Some(name.clone());
                }
                if folded.is_none() && name.eq_ignore_ascii_case(requested) {
                    folded = Some(name.clone());
                }
            }
            folded
        };
        if let Some(m) = pick(&mut snapshot.iter().flat_map(|s| s.specs.keys())) {
            return m;
        }
        if let Some(snap) = snapshot.as_ref() {
            if let Some(resolved) =
                crate::broker_words::resolve_broker_alias(requested, snap.specs.keys())
            {
                return resolved;
            }
        }
        if let Some(m) = pick(&mut settings.symbols.iter()) {
            return m;
        }
        requested.to_string()
    }

    pub fn spec_for(&self, symbol: &str) -> SymbolSpec {
        self.snapshot
            .read()
            .unwrap()
            .as_ref()
            .and_then(|s| s.specs.get(symbol).cloned())
            .unwrap_or_else(|| SymbolSpec::preset(symbol).unwrap_or_else(SymbolSpec::xauusd))
    }

    pub async fn get_bars(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, EngineError> {
        let have = self.bars.latest(symbol, tf, count, before)?;
        if have.len() >= count || !self.transport.capabilities().history {
            return Ok(self.with_forming(symbol, tf, have, before, count));
        }
        let need = count - have.len();
        let fetch_before = have.first().map(|b| b.time).or(before);
        let fetched = self
            .transport
            .history_latest(symbol, tf, need.max(200), fetch_before)
            .await?;
        if !fetched.is_empty() {
            self.bars.upsert(symbol, tf, &fetched)?;
            if before.is_none() {
                if let Some(last) = fetched.last() {
                    self.builders
                        .lock()
                        .unwrap()
                        .entry(symbol.to_string())
                        .or_insert_with(|| LiveBarBuilder::new(symbol))
                        .seed(tf, *last);
                }
            }
        }
        let out = self.bars.latest(symbol, tf, count, before)?;
        Ok(self.with_forming(symbol, tf, out, before, count))
    }

    /// Bars of any chart timeframe (crate::chart_frame): a stored one is served
    /// as it is; any other is built from its base timeframe's bars, aligned to
    /// the broker's server clock, with the forming bar from the forming base
    /// bar. The oldest built bar is dropped when the base window was full,
    /// because it may be missing its first base bars.
    pub async fn frame_bars(
        &self,
        symbol: &str,
        frame: &crate::chart_frame::ChartFrame,
        count: usize,
        before: Option<i64>,
        stored: bool,
    ) -> Result<Vec<Bar>, EngineError> {
        if let Some(tf) = frame.stored() {
            return if stored {
                self.stored_bars(symbol, tf, count, before)
            } else {
                self.get_bars(symbol, tf, count, before).await
            };
        }
        let base = frame.base();
        let want = (count.saturating_add(1))
            .saturating_mul(frame.base_per_bar())
            .clamp(1, 5000);
        let fine = if stored {
            self.stored_bars(symbol, base, want, before)?
        } else {
            self.get_bars(symbol, base, want, before).await?
        };
        let clock = crate::chart_frame::ServerClock::new(
            self.snapshot()
                .and_then(|s| s.server_utc_offset_seconds)
                .unwrap_or(0),
        );
        let mut out = crate::chart_frame::aggregate(&fine, frame, &clock);
        if fine.len() >= want && out.len() > 1 {
            out.remove(0);
        }
        if out.len() > count {
            let extra = out.len() - count;
            out.drain(..extra);
        }
        Ok(out)
    }

    /// The bars already held, with the forming one, without asking the broker.
    pub fn stored_bars(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, EngineError> {
        let have = self.bars.latest(symbol, tf, count, before)?;
        Ok(self.with_forming(symbol, tf, have, before, count))
    }

    fn with_forming(
        &self,
        symbol: &str,
        tf: Timeframe,
        mut bars: Vec<Bar>,
        before: Option<i64>,
        count: usize,
    ) -> Vec<Bar> {
        if before.is_some() {
            return bars;
        }
        let forming = {
            let mut guard = self.builders.lock().unwrap();
            guard.get_mut(symbol).and_then(|b| {
                // If history already includes the forming bar, seed the builder so a
                // partial mid-bar tick stream never clobbers the broker's real open/range.
                if let Some(last) = bars.last() {
                    if b.current(tf).map(|c| c.time == last.time).unwrap_or(false) {
                        b.seed(tf, *last);
                    }
                }
                b.current(tf).map(|cur| (cur, b.is_partial(tf)))
            })
        };
        if let Some((mut cur, partial)) = forming {
            match bars.last_mut() {
                Some(last) if last.time == cur.time => {
                    // Merge rather than overwrite: keep history's open, widen range, take live close.
                    last.high = last.high.max(cur.high);
                    last.low = last.low.min(cur.low);
                    last.close = cur.close;
                    last.volume = last.volume.max(cur.volume);
                }
                Some(last) if last.time < cur.time => {
                    // A partial bar that started mid-candle right after the previous closed bar
                    // missed its opening ticks — anchor its open to the prior close so it does
                    // not float detached with a phantom gap until the broker's bar replaces it.
                    if partial && last.time + tf.seconds() == cur.time {
                        cur.open = last.close;
                        cur.high = cur.high.max(last.close);
                        cur.low = cur.low.min(last.close);
                    }
                    bars.push(cur);
                }
                None => bars.push(cur),
                _ => {}
            }
        }
        if bars.len() > count {
            let extra = bars.len() - count;
            bars.drain(..extra);
        }
        bars
    }

    /// True when the bar that just closed on [tf] was started part-way through.
    pub fn closed_was_partial(&self, symbol: &str, tf: Timeframe) -> bool {
        self.builders
            .lock()
            .unwrap()
            .get(symbol)
            .map(|b| b.closed_was_partial(tf))
            .unwrap_or(true)
    }

    /// Fetch the broker's bar at [time] on [tf] in the background and store it
    /// over whatever is held. History can take the broker seconds: never awaited here.
    fn refresh_bar_from_broker(self: &Arc<Self>, symbol: &str, tf: Timeframe, time: i64) {
        if !self.transport.capabilities().history {
            return;
        }
        let me = Arc::clone(self);
        let symbol = symbol.to_string();
        tokio::spawn(async move {
            match me
                .transport
                .history(&symbol, tf, time, time + tf.seconds())
                .await
            {
                Ok(bars) if !bars.is_empty() => {
                    let _ = me.bars.upsert(&symbol, tf, &bars);
                    me.markup_cache
                        .write()
                        .unwrap()
                        .remove(&(symbol.clone(), tf.name().to_string()));
                    me.emit(Event::Markup {
                        symbol,
                        tf: tf.name().into(),
                    });
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::info!(target: "talyon_core::engine", "broker bar {symbol} {} at {time}: {e}", tf.name())
                }
            }
        });
    }

    pub async fn warm(&self, symbols: &[String]) {
        for s in symbols {
            for tf in Timeframe::ALL {
                // The newest bars come from the broker again, over anything built from a
                // patchy tick stream before (gaps between candles, missing wicks).
                if self.transport.capabilities().history {
                    if let Ok(fresh) = self.transport.history_latest(s, tf, 300, None).await {
                        if !fresh.is_empty() {
                            let _ = self.bars.upsert(s, tf, &fresh);
                        }
                    }
                }
                if let Ok(bars) = self.get_bars(s, tf, 300, None).await {
                    if let Some(last) = bars.last() {
                        self.builders
                            .lock()
                            .unwrap()
                            .entry(s.clone())
                            .or_insert_with(|| LiveBarBuilder::new(s))
                            .seed(tf, *last);
                    }
                }
            }
            self.refresh_levels(s);
        }
    }

    pub async fn markup(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
    ) -> Result<Markup, EngineError> {
        let key = (symbol.to_string(), tf.name().to_string());
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        if let Some((cached_count, cached_boundary, m)) =
            self.markup_cache.read().unwrap().get(&key)
        {
            if *cached_count == count && *cached_boundary == boundary {
                return Ok(m.clone());
            }
        }
        // `before` is exclusive and suppresses the live builder's forming candle.
        let bars = self.get_bars(symbol, tf, count, Some(boundary)).await?;
        let spec = self.spec_for(symbol);
        let cfg = self.settings.read().unwrap().markup.clone();
        let ranker = self.ranker.read().unwrap().clone();
        let daily = self.daily_for_levels(symbol).await;
        let m = markup::compute(symbol, tf.name(), &bars, &spec, &cfg, &ranker)
            .with_periods_at(&daily, now_ms() / 1000);
        self.markup_cache
            .write()
            .unwrap()
            .insert(key, (count, boundary, m.clone()));
        Ok(m)
    }

    /// What [symbol] on [tf] is showing now, in words: from its closed candles, their markup
    /// and the closed four-hour candles already stored (no broker wait for those).
    pub async fn market_read(
        &self,
        symbol: &str,
        tf: Timeframe,
    ) -> Result<crate::market_read::Reading, EngineError> {
        let m = self.markup(symbol, tf, 300).await?;
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        let bars = self.get_bars(symbol, tf, 300, Some(boundary)).await?;
        let h4 = Timeframe::parse("H4")
            .map(|h| {
                let end = crate::candles::bucket(now_ms() / 1000, h);
                self.bars
                    .latest(symbol, h, 3, Some(end))
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        Ok(crate::market_read::read(
            &bars,
            &m,
            &h4,
            self.spec_for(symbol).digits as u32,
        ))
    }

    /// A scored lean for [symbol] on [tf] from the quote, candles, calendar and account day.
    /// [extras] carries order flow, macro and journal hour when the caller has them.
    /// Nothing here is sent to the broker.
    pub async fn decide(
        &self,
        symbol: &str,
        tf: Timeframe,
        extras: crate::decision::Extras,
    ) -> Result<crate::decision::Decision, EngineError> {
        let m = self.markup(symbol, tf, 300).await?;
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        let bars = self.get_bars(symbol, tf, 300, Some(boundary)).await?;
        let studies: Vec<talyon_studies::Bar> = bars
            .iter()
            .map(|b| talyon_studies::Bar {
                time: b.time,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume,
            })
            .collect();
        let cell = talyon_scanner::scan_one(&talyon_scanner::ScanInput {
            symbol: symbol.to_string(),
            timeframe: tf.name().to_string(),
            bars: studies,
        });
        let snap = self.snapshot();
        let now = now_ms();
        let quote = snap.as_ref().and_then(|s| {
            s.quotes.get(symbol).or_else(|| {
                s.quotes
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(symbol))
                    .map(|(_, q)| q)
            })
        });
        let price = quote
            .map(|q| q.mid())
            .filter(|p| p.is_finite() && *p > 0.0)
            .or_else(|| bars.last().map(|b| b.close))
            .unwrap_or(0.0);
        let spread_frac = quote.and_then(|q| {
            let mid = q.mid();
            (mid > 0.0 && q.ask >= q.bid).then_some((q.ask - q.bid) / mid)
        });
        let h4_dir = Timeframe::parse("H4")
            .map(|h| {
                let end = crate::candles::bucket(now / 1000, h);
                match self
                    .bars
                    .latest(symbol, h, 1, Some(end))
                    .ok()
                    .and_then(|v| v.into_iter().next())
                {
                    Some(b) if b.close > b.open => 1,
                    Some(b) if b.close < b.open => -1,
                    _ => 0,
                }
            })
            .unwrap_or(0);
        let sweep = sweep_flag(&bars, &m);
        let session_break = session_flag(&bars, &m);
        let today = self.today_state();
        let day_pnl_pct = today
            .as_ref()
            .filter(|t| t.start_equity > 0.0)
            .and_then(|t| {
                t.equity
                    .last()
                    .copied()
                    .map(|eq| (eq - t.start_equity) / t.start_equity * 100.0)
            });
        let (news_name, news_seconds, news_high) =
            nearest_high_news(self.news.snapshot().calendar.as_ref(), symbol, now / 1000);
        let settings = self.settings();
        let open_side = snap.as_ref().and_then(|s| {
            s.positions
                .iter()
                .find(|p| p.symbol.eq_ignore_ascii_case(symbol))
                .map(|p| if p.side == Side::Buy { "buy" } else { "sell" })
        });
        let sight = crate::decision::Sight {
            symbol: symbol.to_string(),
            price,
            quote_age_ms: quote.map(|q| now.saturating_sub(q.time_ms)),
            spread_frac,
            structure: m.bias.direction.clone(),
            confluence: cell.as_ref().map(|c| c.score),
            rsi: cell.as_ref().and_then(|c| c.rsi),
            squeeze: cell.as_ref().is_some_and(|c| c.squeeze_on),
            h4_dir,
            sweep,
            session_break,
            news_name,
            news_seconds,
            news_high,
            day_pnl_pct,
            day_loss_limit_pct: today.as_ref().map(|t| t.loss_limit_pct).unwrap_or(0.0),
            day_loss_stops_all: today.as_ref().is_some_and(|t| t.loss_limit_all),
            loss_streak: today.as_ref().map(|t| t.loss_streak).unwrap_or(0),
            open_side: open_side.map(str::to_string),
            hedging_allowed: settings.allow_hedging && !settings.forbid_hedging,
            orderflow: extras.orderflow,
            macro_bias: extras.macro_bias,
            hour_utc: Some(((now / 1000).rem_euclid(86_400) / 3600) as u8),
            hour_expectancy_r: extras.hour_expectancy_r,
            labels: structure_labels(&bars, &m, price),
            calendar_checked: extras.calendar_checked || self.news.snapshot().calendar.is_some(),
            headlines: extras.headlines.clone(),
            headlines_checked: extras.headlines_checked,
            prints: extras.prints.clone(),
            announcements_checked: extras.announcements_checked,
        };
        // Prefer verified per-market Nexus v6/v5 model (`<models_dir>/markets/<SYM>.json`),
        // falling back to global swing/scalp TradeModel with honest evidence-gate enforcement.
        let models_dir = crate::market_models::resolve_models_dir();
        let norm_sym = crate::market_models::normalize_symbol(symbol);
        let mut nexus_pick: Option<(crate::decision::ModelView, crate::decision::ModelGateMeta)> =
            None;
        if let Some(mm) = crate::market_models::load_per_market_model(&models_dir, &norm_sym)
            .filter(|m| m.may_call(&bars))
        {
            let mut gate = mm.gate();
            let drift = self.drift_report_for(&norm_sym);
            if drift.status == crate::portfolio_risk::DriftStatus::DemotedWait {
                gate.pass = false;
                gate.reason = drift.reason;
            }
            let spread_opt = sight
                .spread_frac
                .filter(|&f| f > 0.0 && sight.price > 0.0)
                .map(|f| f * sight.price);
            let pred_opt = if mm.mean.len() == crate::market_models::MTF_V6_FEATURES {
                let (p1_bars, p2_bars) = self.cached_v6_peer_bars(&norm_sym, tf);
                let cross = crate::market_models::CrossAssetContext {
                    peer1_bars: p1_bars.as_deref(),
                    peer2_bars: p2_bars.as_deref(),
                    vix_z_lag1: 0.0,
                    tnx_ret5_lag1: 0.0,
                };
                mm.predict_bars_with_cross_context(&bars, None, Some(&cross))
                    .map(|(p, dr, _)| (p, dr))
            } else {
                crate::market_models::extract_mtf_features(&bars, None).map(
                    |(feats, scale_base)| {
                        let spread_in_scale = spread_opt
                            .filter(|_| scale_base > 0.0)
                            .map(|sp| sp / scale_base);
                        mm.predict_bars_and_features(&bars, &feats, spread_in_scale)
                    },
                )
            };
            if let Some((p, _)) = pred_opt {
                let meta = crate::decision::ModelGateMeta {
                    model_name: format!("{}:{}", mm.symbol, mm.model_name),
                    gate_prob: mm.gate_prob,
                    gate_gap: mm.gate_gap,
                    evidence_pass: gate.pass,
                    evidence_reason: gate.reason,
                };
                let mv = crate::decision::ModelView {
                    p_buy: p[0],
                    p_sell: p[1],
                    p_flat: p[2],
                    samples: mm.samples_train.max(mm.unseen_calls).max(1),
                };
                nexus_pick = Some((mv, meta));
            }
        }
        if let Some((mv, meta)) = nexus_pick.as_ref().filter(|(_, m)| m.evidence_pass) {
            return Ok(crate::decision::decide_with_meta(
                &sight,
                Some(*mv),
                Some(meta),
            ));
        }

        // Universal Nexus v9.2 Standalone Edge (Track 1A Daily / Track 1B Intraday, 5,494-param
        // exact sign-equivariant distilled student) when no dedicated per-market model passed.
        let drift_v9 = self.drift_report_for(&norm_sym);
        if drift_v9.status != crate::portfolio_risk::DriftStatus::DemotedWait && bars.len() >= 60 {
            let track = if tf == Timeframe::D1 {
                "daily"
            } else {
                "intraday"
            };
            let v9_file = models_dir.join(format!("nexus_v92_{track}.json"));
            let v9_model = std::fs::read_to_string(&v9_file)
                .ok()
                .and_then(|raw| crate::nexus_v9::NexusV9EdgeModel::from_json_str(&raw).ok())
                .or_else(|| crate::nexus_v9::NexusV9EdgeModel::load_installed(track));
            if let Some(m) = v9_model {
                let spread_opt = sight
                    .spread_frac
                    .filter(|&f| f > 0.0 && sight.price > 0.0)
                    .map(|f| f * sight.price);
                if let Ok(d9) = crate::nexus_v9_use::decide(&m, &norm_sym, &bars, None, spread_opt)
                {
                    let gate = crate::nexus_v9_use::evidence(&m);
                    let meta = crate::decision::ModelGateMeta {
                        model_name: d9.model_name.clone(),
                        gate_prob: m.entry_thr,
                        gate_gap: m.entry_gap,
                        evidence_pass: gate.pass,
                        evidence_reason: gate.reason,
                    };
                    let mv = crate::decision::ModelView {
                        p_buy: d9.probs[0],
                        p_sell: d9.probs[1],
                        p_flat: d9.probs[2],
                        samples: m.student_params.max(1),
                    };
                    return Ok(crate::decision::decide_with_meta(
                        &sight,
                        Some(mv),
                        Some(&meta),
                    ));
                }
            }
        }

        // Fallback to saved global swing/scalp TradeModel (honoring walk_forward evidence gate)
        let saved = if matches!(tf.name(), "M1" | "M5") {
            self.saved_trade_model("trade_model_scalp", "scalp")
        } else {
            None
        };
        let saved = saved.or_else(|| self.saved_trade_model("trade_model", "swing"));
        let global_pick = saved.as_ref().filter(|m| m.samples > 0).and_then(|m| {
            let p = m.predict_bars(&bars)?;
            let g = crate::evidence::judge(m.evidence.as_ref());
            let meta = crate::decision::ModelGateMeta {
                model_name: if m.profile.is_empty() {
                    "trade-softmax".into()
                } else {
                    m.profile.clone()
                },
                gate_prob: m.gate_prob.unwrap_or(0.45),
                gate_gap: m.gate_gap.unwrap_or(0.08),
                evidence_pass: g.pass,
                evidence_reason: g.reason,
            };
            Some((
                crate::decision::ModelView {
                    p_buy: p.p_buy,
                    p_sell: p.p_sell,
                    p_flat: p.p_flat,
                    samples: m.samples,
                },
                meta,
            ))
        });

        // A model that has not earned it says nothing, not even which way it leans.
        match global_pick.filter(|(_, meta)| meta.evidence_pass) {
            Some((mv, meta)) => Ok(crate::decision::decide_with_meta(
                &sight,
                Some(mv),
                Some(&meta),
            )),
            None => Ok(crate::decision::decide(&sight, None)),
        }
    }

    fn saved_trade_model(
        &self,
        key: &str,
        profile: &str,
    ) -> Option<crate::trade_model::TradeModel> {
        self.ledger
            .kv_get(key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .or_else(|| crate::trade_model::TradeModel::load_installed(profile))
            .filter(|m| m.samples > 0)
    }

    /// Fit the trading decision model on this market's closed candles and keep the weights.
    pub async fn train_trade_model(
        &self,
        symbol: &str,
        tf: Timeframe,
    ) -> Result<crate::trade_model::TradeModel, EngineError> {
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        let bars = self.get_bars(symbol, tf, 2000, Some(boundary)).await?;
        let model =
            crate::trade_model::TradeModel::fit_bars(&bars).map_err(EngineError::Invalid)?;
        self.ledger.kv_set(
            "trade_model",
            &serde_json::to_string(&model).unwrap_or_default(),
        )?;
        Ok(model)
    }

    /// Train the dedicated trading language model. `extra` is appended to the built-in trading text.
    pub fn train_trade_lm(&self, extra: &str) -> Result<crate::trade_lm::TradeLm, EngineError> {
        let lm = crate::trade_lm::TradeLm::train(extra);
        self.ledger
            .kv_set("trade_lm", &serde_json::to_string(&lm).unwrap_or_default())?;
        Ok(lm)
    }

    /// One review pass: replay the on-device model's replies, or when `auto` fill gaps itself.
    /// Each fetch is calendar, Google News headlines, or fresh high-impact prints. At most three fetches.
    /// The score stays with [`crate::decision::decide`]. Nothing is sent.
    pub async fn review(
        &self,
        symbol: &str,
        tf: Timeframe,
        mut extras: crate::decision::Extras,
        replies: &[String],
        auto: bool,
    ) -> Result<crate::decision::Review, EngineError> {
        use crate::decision::{Ask, GRAMMAR, MAX_LOOPS, Source};
        let mut fetched: Vec<Source> = Vec::new();
        let mut asks = Vec::new();
        let mut reply_i = 0usize;
        loop {
            let decision = self.decide(symbol, tf, extras.clone()).await?;
            let ask = if reply_i < replies.len() {
                let raw = replies[reply_i].trim().to_string();
                reply_i += 1;
                let ask = crate::decision::parse_ask(&raw);
                asks.push(raw);
                ask
            } else if auto && fetched.len() < MAX_LOOPS {
                let lm_choice = self
                    .lm_ask(&decision)
                    .filter(|a| !matches!(a, Ask::Fetch(s) if fetched.contains(s)));
                let ask = lm_choice
                    .unwrap_or_else(|| crate::decision::fallback_ask(&decision.unseen, &fetched));
                if ask == Ask::Accept {
                    return Ok(crate::decision::Review {
                        decision,
                        done: true,
                        prompt: String::new(),
                        grammar: GRAMMAR,
                        fallback: "accept".into(),
                        fetched: fetched.iter().map(|s| s.as_str().to_string()).collect(),
                        asks,
                    });
                }
                asks.push(ask.words());
                ask
            } else {
                let fallback = crate::decision::fallback_ask(&decision.unseen, &fetched);
                let done = fallback == Ask::Accept || fetched.len() >= MAX_LOOPS;
                let prompt = if done {
                    String::new()
                } else {
                    crate::decision::controller_prompt(&decision)
                };
                return Ok(crate::decision::Review {
                    decision,
                    done,
                    prompt,
                    grammar: GRAMMAR,
                    fallback: fallback.words(),
                    fetched: fetched.iter().map(|s| s.as_str().to_string()).collect(),
                    asks,
                });
            };
            let Ask::Fetch(src) = ask else {
                return Ok(crate::decision::Review {
                    decision,
                    done: true,
                    prompt: String::new(),
                    grammar: GRAMMAR,
                    fallback: "accept".into(),
                    fetched: fetched.iter().map(|s| s.as_str().to_string()).collect(),
                    asks,
                });
            };
            if fetched.contains(&src) || fetched.len() >= MAX_LOOPS {
                if reply_i >= replies.len() {
                    return Ok(crate::decision::Review {
                        decision,
                        done: true,
                        prompt: String::new(),
                        grammar: GRAMMAR,
                        fallback: "accept".into(),
                        fetched: fetched.iter().map(|s| s.as_str().to_string()).collect(),
                        asks,
                    });
                }
                continue;
            }
            self.gather(&mut extras, symbol, src).await;
            fetched.push(src);
        }
    }

    fn loaded_trade_lm(&self) -> Option<crate::trade_lm::TradeLm> {
        self.ledger
            .kv_get("trade_lm")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<crate::trade_lm::TradeLm>(&raw).ok())
            .filter(|lm| lm.samples > 0 && lm.loss < lm.start_loss)
            .or_else(crate::trade_lm::TradeLm::load_installed)
    }

    fn lm_ask(&self, decision: &crate::decision::Decision) -> Option<crate::decision::Ask> {
        let lm = self.loaded_trade_lm()?;
        let prompt = crate::decision::lm_state_prompt(decision);
        let line = lm.complete(&prompt, 2);
        Some(crate::decision::parse_ask(&line))
    }

    /// Talk directly to the locally-trained trading, company & futures LLM (`trade_lm.json` or KV).
    pub fn chat_trade_lm(&self, prompt: &str) -> Result<(String, usize, f64), EngineError> {
        self.chat_trade_lm_with_context("", prompt)
    }

    /// Talk to `TradeLM v4` with optional grounded company fundamentals or futures contract context.
    pub fn chat_trade_lm_with_context(
        &self,
        context: &str,
        prompt: &str,
    ) -> Result<(String, usize, f64), EngineError> {
        let lm = self.loaded_trade_lm().ok_or_else(|| {
            EngineError::Invalid(
                "No trained trade_lm found. Run /decision/lm/train or install data/models/trade_lm.json.".into(),
            )
        })?;
        let reply = if context.trim().is_empty() {
            lm.ask(prompt, 56)
        } else {
            lm.ask_with_context(context, prompt, 56)
        };
        Ok((reply, lm.vocab.len(), lm.loss))
    }

    /// Run unified live stock/futures quant forecaster + grounded `TradeLM` research brief (zero paid feeds,
    /// auto-enriched via Brand -> BYOK -> Free Public Fallback data-provider keys).
    pub async fn analyze_live_research(
        &self,
        symbol: &str,
        question: Option<&str>,
        fundamentals: Option<&crate::live_research::CompanyFundamentals>,
    ) -> Result<crate::live_research::LiveResearchBrief, EngineError> {
        let lm = self.loaded_trade_lm();
        let prov = self.settings().data_providers;
        crate::live_research::analyze_live_symbol(
            symbol,
            question,
            fundamentals,
            Some(&prov),
            lm.as_ref(),
        )
        .await
        .map_err(EngineError::Invalid)
    }

    /// Return masked status of all market-data providers (Brand > BYOK > Free Public Fallback).
    pub fn provider_keys_status(&self) -> Vec<crate::data_providers::ProviderStatusView> {
        self.settings().data_providers.status_views()
    }

    /// Record a settled trade outcome (in R units) into this symbol's rolling `LiveDriftGuard`.
    pub fn record_drift_outcome(
        &self,
        symbol: &str,
        realized_r: f64,
    ) -> crate::portfolio_risk::DriftReport {
        let key = crate::portfolio_risk::canonical_symbol(symbol);
        let mut guards = self.drift_guards.lock().unwrap_or_else(|e| e.into_inner());
        let g = guards.entry(key).or_default();
        g.record_trade_r(realized_r);
        g.evaluate()
    }

    /// Evaluate the current live drift status for a single symbol.
    pub fn drift_report_for(&self, symbol: &str) -> crate::portfolio_risk::DriftReport {
        let key = crate::portfolio_risk::canonical_symbol(symbol);
        let guards = self.drift_guards.lock().unwrap_or_else(|e| e.into_inner());
        guards
            .get(&key)
            .map(crate::portfolio_risk::LiveDriftGuard::evaluate)
            .unwrap_or_else(|| crate::portfolio_risk::LiveDriftGuard::default().evaluate())
    }

    /// Return all tracked symbols' live drift guard reports for dashboards & APIs.
    pub fn drift_status_all(&self) -> Vec<serde_json::Value> {
        let guards = self.drift_guards.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<(String, crate::portfolio_risk::DriftReport)> = guards
            .iter()
            .map(|(sym, g)| (sym.clone(), g.evaluate()))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows.into_iter()
            .map(|(sym, rep)| {
                serde_json::json!({
                    "symbol": sym,
                    "status": rep.status,
                    "window_trades": rep.rolling_trades,
                    "rolling_pf": rep.rolling_pf,
                    "rolling_net_r": rep.rolling_net_r,
                    "risk_multiplier": rep.risk_scale,
                    "paused": rep.status == crate::portfolio_risk::DriftStatus::DemotedWait,
                    "reason": rep.reason,
                })
            })
            .collect()
    }

    fn record_drift_from_close(&self, symbol: &str, profit: f64, equity: f64) {
        if !profit.is_finite() || profit.abs() < 1e-9 {
            return;
        }
        // Estimate 1R from configured risk-per-trade % (default 1.0%) on account equity.
        let risk_usd = (equity.max(10.0) * 0.01).max(0.5);
        let realized_r = (profit / risk_usd).clamp(-3.0, 6.0);
        let _ = self.record_drift_outcome(symbol, realized_r);
    }

    /// Score a symbol using the peer-reviewed Nexus v9.2 Standalone Edge model
    /// (`nexus_v92_daily.json` for `D1`, `nexus_v92_intraday.json` for intraday timeframes).
    pub async fn decide_v9(
        &self,
        symbol: &str,
        tf: Timeframe,
        track_override: Option<&str>,
    ) -> Result<crate::nexus_v9::NexusV9Decision, EngineError> {
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        let bars = self.get_bars(symbol, tf, 180, Some(boundary)).await?;
        let track = match track_override
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("daily" | "d1" | "track1a") => "daily",
            Some("intraday" | "h1" | "track1b") => "intraday",
            _ if tf == Timeframe::D1 => "daily",
            _ => "intraday",
        };
        let models_dir = crate::market_models::resolve_models_dir();
        let v9_file = models_dir.join(format!("nexus_v92_{track}.json"));
        let model = std::fs::read_to_string(&v9_file)
            .ok()
            .and_then(|raw| crate::nexus_v9::NexusV9EdgeModel::from_json_str(&raw).ok())
            .or_else(|| crate::nexus_v9::NexusV9EdgeModel::load_installed(track))
            .ok_or_else(|| {
                EngineError::Invalid(format!(
                    "Nexus v9.2 '{track}' weights (nexus_v92_{track}.json) not installed."
                ))
            })?;
        let real_spread = self
            .snapshot
            .read()
            .unwrap()
            .as_ref()
            .and_then(|s| s.quotes.get(symbol))
            .filter(|q| q.ask >= q.bid && q.bid > 0.0)
            .map(|q| q.ask - q.bid);
        let norm_sym = crate::market_models::normalize_symbol(symbol);
        crate::nexus_v9_use::decide(&model, &norm_sym, &bars, None, real_spread)
            .map_err(EngineError::Invalid)
    }

    /// Unified Nexus-MoE Meta-Router entrypoint: ONE AI model dynamically routing across
    /// native per-market Nexus v6 specialists, verified zero-shot peers, macro/futures v2,
    /// L2 HFT orderflow, 50-stock cross-sectional ranker, Abstain/Cash guard, and TradeLM v5.
    pub async fn route_decision(
        &self,
        symbol: &str,
        tf: Timeframe,
        mut ctx: crate::nexus_router::RouterContext,
        include_lm_summary: bool,
    ) -> Result<serde_json::Value, EngineError> {
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        let bars = self.get_bars(symbol, tf, 300, Some(boundary)).await?;
        let norm_sym = crate::market_models::normalize_symbol(symbol);
        let models_dir = crate::market_models::resolve_models_dir();

        let router = std::fs::read_to_string(models_dir.join("nexus_router.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<crate::nexus_router::NexusRouterWeights>(&s).ok())
            .unwrap_or_default();

        let native = crate::market_models::load_per_market_model(&models_dir, &norm_sym);
        let peer = crate::nexus_router::verified_zero_shot_peer(&norm_sym)
            .and_then(|ps| crate::market_models::load_per_market_model(&models_dir, ps));
        let macro_m =
            std::fs::read_to_string(models_dir.join("futures").join(format!("{norm_sym}.json")))
                .ok()
                .and_then(|s| {
                    serde_json::from_str::<crate::market_models::PerMarketModel>(&s).ok()
                });
        let (p1_bars, p2_bars) = self.cached_v6_peer_bars(&norm_sym, tf);

        if ctx.equity <= 0.0 {
            if let Some(snap) = self.snapshot.read().unwrap().as_ref() {
                ctx.equity = snap.equity;
            }
        }
        let drift_report = self.drift_report_for(&norm_sym);
        let pool = crate::nexus_router::SpecialistPool {
            native_model: native.as_deref(),
            peer_model: peer.as_deref(),
            macro_model: macro_m.as_ref(),
            peer1_bars: p1_bars.as_deref(),
            peer2_bars: p2_bars.as_deref(),
            drift_report: Some(drift_report),
        };
        let routed = router.route(&norm_sym, &bars, &ctx, &pool);
        let lm_note = if include_lm_summary {
            self.chat_trade_lm_with_context(
                &format!(
                    "route {} action {} primary {} regime {} abstain {:.2}",
                    routed.symbol,
                    routed.action,
                    routed.primary_expert,
                    routed.regime_label,
                    routed.abstain_weight
                ),
                "summarize routed trade decision and risk",
            )
            .ok()
            .map(|(reply, _, _)| reply)
        } else {
            None
        };
        Ok(serde_json::json!({
            "routed": routed,
            "trade_lm_summary": lm_note,
        }))
    }

    fn cached_v6_peer_bars(
        &self,
        norm_sym: &str,
        tf: Timeframe,
    ) -> (Option<Vec<Bar>>, Option<Vec<Bar>>) {
        let (p1, p2) = crate::market_models::v6_peers_for_symbol(norm_sym);
        let fetch_cached = |peer: &str| -> Option<Vec<Bar>> {
            let bsym = self.broker_symbol(peer);
            self.bars
                .latest(&bsym, tf, 300, None)
                .ok()
                .filter(|v| v.len() >= 25)
                .or_else(|| {
                    self.bars
                        .latest(peer, tf, 300, None)
                        .ok()
                        .filter(|v| v.len() >= 25)
                })
        };
        (fetch_cached(p1), fetch_cached(p2))
    }

    /// Update User BYOK or Brand-Managed data-provider keys and persist to settings.
    pub fn update_provider_keys(
        &self,
        brand_id: Option<String>,
        prefer_brand_over_byok: Option<bool>,
        brand_keys: Option<HashMap<String, String>>,
        byok_keys: Option<HashMap<String, String>>,
    ) -> Result<Vec<crate::data_providers::ProviderStatusView>, EngineError> {
        let mut next = self.settings();
        if let Some(bid) = brand_id {
            let trimmed = bid.trim().to_string();
            next.data_providers.brand_id = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(pref) = prefer_brand_over_byok {
            next.data_providers.prefer_brand_over_byok = pref;
        }
        if let Some(bk) = brand_keys {
            for (k, v) in bk {
                let key_norm = k.trim().to_ascii_lowercase();
                if v.trim().is_empty() {
                    next.data_providers.brand_keys.remove(&key_norm);
                } else {
                    next.data_providers
                        .brand_keys
                        .insert(key_norm, v.trim().to_string());
                }
            }
        }
        if let Some(uk) = byok_keys {
            for (k, v) in uk {
                let key_norm = k.trim().to_ascii_lowercase();
                if v.trim().is_empty() {
                    next.data_providers.byok_keys.remove(&key_norm);
                } else {
                    next.data_providers
                        .byok_keys
                        .insert(key_norm, v.trim().to_string());
                }
            }
        }
        let views = next.data_providers.status_views();
        self.update_settings(next)?;
        Ok(views)
    }

    /// Re-evaluate an open position on closed bars using the market's Nexus v5 + AI Dynamic Exit Policy.
    pub async fn evaluate_open_trade_ai(
        &self,
        symbol: &str,
        tf: Timeframe,
        pos: &crate::nexus_exit::OpenPositionState,
    ) -> Result<crate::nexus_exit::ExitDecision, EngineError> {
        let boundary = crate::candles::bucket(now_ms() / 1000, tf);
        let bars = self.get_bars(symbol, tf, 300, Some(boundary)).await?;
        let models_dir = crate::market_models::resolve_models_dir();
        let norm_sym = crate::market_models::normalize_symbol(symbol);
        if let Some(mm) = crate::market_models::load_per_market_model(&models_dir, &norm_sym)
            .filter(|m| m.may_call(&bars))
        {
            if let Some(dec) = mm.evaluate_open_trade(&bars, None, pos) {
                return Ok(dec);
            }
        }
        // Fallback: evaluate with default NexusExitPolicy and neutral AI probabilities (still protects L2/BE/trail)
        let neutral = crate::nexus_kernel::NexusOutput {
            probs: [1.0 / 3.0; 3],
            pred_vol: 0.0,
            loops_used: 0,
            engram_gate_mean: 0.0,
            state: crate::nexus_kernel::ControlState::FastExitK1,
        };
        Ok(crate::nexus_exit::NexusExitPolicy::default().evaluate(pos, &neutral))
    }

    async fn gather(
        &self,
        extras: &mut crate::decision::Extras,
        symbol: &str,
        src: crate::decision::Source,
    ) {
        match src {
            crate::decision::Source::Calendar => {
                let fetcher = crate::calendar_feed::HttpFetch::from_env();
                // A failed fetch leaves the calendar unread; `decide` looks for the copy held.
                let _ = self.news.refresh(&fetcher, now_ms(), 0.0).await;
            }
            crate::decision::Source::Headlines => {
                if let Ok(titles) = crate::decision::fetch_headlines(symbol).await {
                    extras.headlines = titles;
                    extras.headlines_checked = true;
                }
            }
            crate::decision::Source::Announcements => {
                let now = now_ms() / 1000;
                if let Some(c) = self.news.snapshot().calendar.as_ref() {
                    extras.prints = crate::decision::fresh_prints(&c.events, symbol, now);
                    extras.announcements_checked = !extras.prints.is_empty()
                        || crate::decision::figures_known(&c.events, symbol, now);
                }
            }
        }
    }

    /// Markup on a built chart timeframe (crate::chart_frame), on its closed bars.
    pub async fn frame_markup(
        &self,
        symbol: &str,
        frame: &crate::chart_frame::ChartFrame,
        count: usize,
    ) -> Result<Markup, EngineError> {
        if let Some(tf) = frame.stored() {
            return self.markup(symbol, tf, count).await;
        }
        let mut bars = self
            .frame_bars(symbol, frame, count + 1, None, false)
            .await?;
        bars.pop(); // the forming bar
        let spec = self.spec_for(symbol);
        let cfg = self.settings.read().unwrap().markup.clone();
        let ranker = self.ranker.read().unwrap().clone();
        let daily = self.daily_for_levels(symbol).await;
        Ok(
            markup::compute(symbol, &frame.name(), &bars, &spec, &cfg, &ranker)
                .with_periods_at(&daily, now_ms() / 1000),
        )
    }

    /// Daily candles for the day/week/month levels: back to the start of the
    /// previous month, with today's forming candle. None at all (a transport
    /// without history, a symbol with no daily data) leaves the levels out
    /// rather than failing the chart.
    async fn daily_for_levels(&self, symbol: &str) -> Vec<Bar> {
        // Stored candles when there are enough for last month, so a chart
        // call does not ask the broker each time; otherwise fetch once.
        let stored = self
            .stored_bars(symbol, Timeframe::D1, DAILY_FOR_LEVELS, None)
            .unwrap_or_default();
        if stored.len() >= 45 {
            return stored;
        }
        self.get_bars(symbol, Timeframe::D1, DAILY_FOR_LEVELS, None)
            .await
            .unwrap_or(stored)
    }

    pub fn ranker(&self) -> Ranker {
        self.ranker.read().unwrap().clone()
    }

    pub async fn train_ranker(&self) -> Result<Ranker, EngineError> {
        let mut labels = self.ledger.labels(None)?;
        if labels.len() < 50 {
            for s in &self.settings().symbols {
                if let Ok(bars) = self.get_bars(s, Timeframe::M15, 1500, None).await {
                    labels.extend(Ranker::bootstrap(s, "M15", &bars, &self.spec_for(s)));
                }
            }
        }
        let r = Ranker::train(&labels, 300, 0.3);
        self.ledger
            .kv_set("ranker", &serde_json::to_string(&r).unwrap_or_default())?;
        *self.ranker.write().unwrap() = r.clone();
        self.markup_cache.write().unwrap().clear();
        Ok(r)
    }

    pub fn add_label(&self, mut l: Label) -> Result<Label, EngineError> {
        if l.id.is_empty() {
            l.id = uuid::Uuid::new_v4().to_string();
        }
        if l.created_ms == 0 {
            l.created_ms = now_ms();
        }
        self.ledger.add_label(&l)?;
        Ok(l)
    }

    fn require_writable(&self) -> Result<(), EngineError> {
        if *self.session_stopped.lock().unwrap() {
            return Err(EngineError::NotArmed);
        }
        if !self.armed() {
            return Err(EngineError::NotArmed);
        }
        match self.ledger.lease(now_ms())? {
            Some(l) if l.engine_id == self.engine_id => Ok(()),
            Some(l) => {
                self.disarm("lease_lost");
                Err(EngineError::LeaseHeldBy(l.engine_id))
            }
            // Lapsed but still ours (the phone slept): renew it, as the heartbeat does.
            None if matches!(
                self.ledger
                    .heartbeat(&self.engine_id, now_ms(), LEASE_TTL_S),
                Ok(true)
            ) =>
            {
                Ok(())
            }
            None => {
                self.disarm("lease_expired");
                Err(EngineError::LeaseHeldBy("none".into()))
            }
        }
    }

    pub async fn mutate(&self, req: MutateRequest) -> Result<BrokerResult, EngineError> {
        self.mutate_inner(req, false, false).await
    }

    pub(crate) fn cleared_without_stop(&self, id: &str) -> bool {
        self.cleared_without_stop.lock().unwrap().as_deref() == Some(id)
    }

    /// An order the owner placed by hand, which may have no stop unless their own
    /// rules ask for one; never used by strategies/signals.
    pub async fn one_click(&self, mut req: MutateRequest) -> Result<BrokerResult, EngineError> {
        match &mut req.command {
            BrokerCommand::Market { comment, .. } | BrokerCommand::Pending { comment, .. } => {
                // The trader's own note stays; a strategy's tag is not theirs to use.
                if comment.trim().is_empty() || comment.starts_with("st:") {
                    *comment = "oneclick".into()
                }
            }
            _ => {
                return Err(EngineError::Invalid("one_click_requires_new_order".into()));
            }
        }
        self.wait_for_days(true).await;
        let _guard = self.dispatch_lock.lock().await;
        self.mutate_locked_policy(req, false, false, true).await
    }

    /// Only the provider-signal path may use the owner's signal risk override.
    /// Omitting risk_cash in a public API request is no longer a bypass.
    pub(crate) async fn mutate_signal(
        &self,
        req: MutateRequest,
    ) -> Result<BrokerResult, EngineError> {
        let ignore_cap = self.settings().signals_ignore_risk_cap;
        self.mutate_inner(req, false, ignore_cap).await
    }

    async fn mutate_inner(
        &self,
        req: MutateRequest,
        auto: bool,
        ignore_cap: bool,
    ) -> Result<BrokerResult, EngineError> {
        if req.command.is_entry() {
            self.wait_for_days(!automatic_entry(req.client_mutation_id.trim()))
                .await;
            let _guard = self.dispatch_lock.lock().await;
            self.mutate_locked(req, auto, ignore_cap).await
        } else {
            let _guard = self.protective_lock.lock().await;
            self.mutate_locked(req, auto, ignore_cap).await
        }
    }

    /// Caller must hold dispatch_lock, including the mobile expected-state path.
    async fn mutate_locked(
        &self,
        req: MutateRequest,
        auto: bool,
        ignore_cap: bool,
    ) -> Result<BrokerResult, EngineError> {
        self.mutate_locked_policy(req, auto, ignore_cap, false)
            .await
    }

    async fn mutate_locked_policy(
        &self,
        req: MutateRequest,
        auto: bool,
        ignore_cap: bool,
        one_click: bool,
    ) -> Result<BrokerResult, EngineError> {
        self.require_writable()?;
        let id = req.client_mutation_id.trim().to_string();
        if id.is_empty() {
            return Err(EngineError::Invalid("client_mutation_id required".into()));
        }
        let mut cmd = req.command.clone();
        tag_comment(&mut cmd, &id);
        // A strategy's order also says the strategy's own name, in what room the broker's comment has left.
        if let Some(strategy) = id
            .strip_prefix("st:")
            .and_then(|rest| rest.split(':').next())
        {
            if let Some(name) = self
                .settings()
                .strategies
                .iter()
                .find(|s| s.id == strategy)
                .map(|s| s.name.clone())
            {
                name_comment(&mut cmd, &name);
            }
        }
        let payload =
            serde_json::to_string(&cmd).map_err(|e| EngineError::Invalid(e.to_string()))?;
        match self.ledger.begin_mutation(&id, &payload, now_ms())? {
            MutationStart::Replay(r) => return Ok(r),
            MutationStart::Uncertain(reason) => return Err(EngineError::Uncertain(reason)),
            MutationStart::Fresh => {}
        }
        self.sent_ms.store(now_ms(), Ordering::SeqCst);
        let checked: Result<Option<f64>, EngineError> = (|| {
            use crate::entry_preflight as preflight;
            preflight::declared_risk(req.risk_cash).map_err(EngineError::from)?;
            // The rulebook's rules about a stop change.
            if let BrokerCommand::ModifyPosition { ticket, sl, .. } = &cmd {
                self.rule_check_stop_change(&id, *ticket, *sl)?;
            }
            if !cmd.is_entry() {
                return Ok(None);
            }
            let settings = self.settings();
            preflight::snapshot_age(self.stale_ms(), settings.max_stale_ms)
                .map_err(EngineError::from)?;
            let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
            preflight::quote_age(&cmd, &snap, now_ms(), settings.max_quote_age_ms)
                .map_err(EngineError::from)?;
            if (id.starts_with("bkt-") || id.starts_with("st:"))
                && settings.signal_daily_loss_pct > 0.0
            {
                let start = self.day_share_start(snap.equity);
                preflight::daily_loss(&id, &snap, settings.signal_daily_loss_pct, start)
                    .map_err(EngineError::from)?;
            }
            // "Pause around big news": global news blackout OR per-strategy `pause_on_news` flag.
            // Strategy client_mutation_ids are `st:<id>:<sym>:<tf>:<ts>` and comments are `st:<id>#<hash>`.
            let strat_news_pause = id
                .strip_prefix("st:")
                .and_then(|rest| rest.split(&[':', '#'][..]).next())
                .is_some_and(|sid| {
                    settings
                        .strategies
                        .iter()
                        .any(|s| s.id == sid && s.pause_on_news)
                });
            if (settings.news_blackout.enabled || strat_news_pause) && automatic_entry(&id) {
                if let (Some(cal), Some(symbol)) = (self.news.snapshot().calendar, cmd.symbol()) {
                    let mut policy = settings.news_blackout.clone();
                    if strat_news_pause && !policy.enabled {
                        policy.enabled = true;
                    }
                    if let Some(release) = cal.blackout_for(&policy, now_ms() / 1000, symbol) {
                        return Err(EngineError::Invalid(format!(
                            "news pause: {release}. No automatic entries around big news."
                        )));
                    }
                }
            }
            preflight::hedging(&cmd, &snap, settings.forbid_hedging, settings.allow_hedging)
                .map_err(EngineError::from)?;
            preflight::uncertainty(&cmd, &id, &self.ledger.uncertain()?)
                .map_err(EngineError::from)?;
            let (risk, unprotected) = preflight::entry_risk(&cmd, &snap, req.risk_cash, one_click)
                .map_err(EngineError::from)?;
            // Optional hard cash ceiling per trade (blocks wide-stop entries on small accounts
            // before they reach the broker, even when minimum lot overrides the % risk cap).
            if settings.max_trade_risk_cash > 0.0
                && !unprotected
                && risk > settings.max_trade_risk_cash + 1e-6
            {
                return Err(EngineError::Invalid(format!(
                    "trade risk {:.2} {} exceeds your {:.2} {} max risk per trade",
                    risk, snap.currency, settings.max_trade_risk_cash, snap.currency
                )));
            }
            if !unprotected {
                preflight::trade_risk_share(&snap, risk, settings.max_trade_risk_pct)
                    .map_err(EngineError::from)?;
            }
            // A loss rule measured from a start nobody saw would pass whatever was lost before.
            self.hold_unchecked(&cmd, !automatic_entry(&id), false)?;
            // The rulebook: every rule the owner has added, checked on the same facts.
            self.rule_check_entry(&id, &cmd, &snap, risk, unprotected)?;
            // Prop-Firm Guardian pre-trade drawdown, risk, session-hour & news gate.
            self.check_prop_guard_entry(&snap, cmd.symbol(), risk)?;
            // S7: Account-level correlated exposure cap across USD-inverse, indices, crypto, energy & JPY buckets.
            if !ignore_cap && !unprotected && settings.correlated_exposure_cap_pct > 0.0 {
                if let Some(symbol) = cmd.symbol() {
                    crate::rules::correlated_risk::check_correlated_exposure(
                        &snap,
                        symbol,
                        risk,
                        settings.correlated_exposure_cap_pct,
                    )
                    .map_err(EngineError::Invalid)?;
                }
            }
            // Opt-in quadratic correlated portfolio heat check (`PortfolioRiskAllocator`, off by default).
            if !ignore_cap
                && !unprotected
                && settings.ai_management.enforce_portfolio_heat_cap
                && snap.equity > 0.0
            {
                if let Some((symbol, side, _)) = entry_side(&cmd) {
                    let open_legs: Vec<crate::portfolio_risk::OpenRiskLeg> = snap
                        .positions
                        .iter()
                        .filter_map(|p| {
                            let cash =
                                crate::rules::correlated_risk::position_open_risk_cash(p, &snap);
                            let pct = (cash / snap.equity) * 100.0;
                            (pct > 1e-6).then(|| crate::portfolio_risk::OpenRiskLeg {
                                symbol: p.symbol.clone(),
                                is_long: p.side == Side::Buy,
                                risk_pct: pct,
                            })
                        })
                        .collect();
                    let mut alloc =
                        crate::portfolio_risk::PortfolioRiskAllocator::for_account_equity(
                            snap.equity,
                        );
                    if settings.ai_management.max_portfolio_heat_pct > 0.0 {
                        alloc.max_portfolio_heat_pct =
                            settings.ai_management.max_portfolio_heat_pct;
                    }
                    let proposed_pct = (risk / snap.equity) * 100.0;
                    // Check whether the full proposed risk fits inside the correlated heat ceiling.
                    alloc.max_single_trade_risk_pct =
                        alloc.max_single_trade_risk_pct.max(proposed_pct);
                    let verdict = alloc.allocate_risk_pct(
                        &open_legs,
                        symbol,
                        side == Side::Buy,
                        proposed_pct,
                        1.0,
                    );
                    if !verdict.allowed || verdict.approved_risk_pct + 1e-3 < proposed_pct {
                        return Err(EngineError::Invalid(format!(
                            "portfolio heat guard: {}",
                            verdict.reason
                        )));
                    }
                }
            }
            // Net currency exposure cap (long EURUSD + long GBPUSD = double short USD).
            if !ignore_cap && settings.currency_exposure_cap_pct > 0.0 {
                if let Some((symbol, side, _)) = entry_side(&cmd) {
                    crate::rules::currency_exposure::check_snapshot(
                        &snap,
                        symbol,
                        side,
                        risk,
                        settings.currency_exposure_cap_pct,
                    )
                    .map_err(EngineError::Invalid)?;
                }
            }
            // Account leverage cap on gross notional.
            if !ignore_cap && settings.account_max_leverage > 0.0 {
                if let Some((symbol, _, volume)) = entry_side(&cmd) {
                    crate::rules::entry_guards::account_leverage_ok(
                        &snap,
                        symbol,
                        volume,
                        settings.account_max_leverage,
                    )
                    .map_err(EngineError::Invalid)?;
                }
            }
            self.sync_open_risk(&snap)?;
            let base_cap = self.risk_cap_cash();
            let cap = if ignore_cap || unprotected {
                f64::MAX
            } else {
                crate::deterministic::admission_cap(
                    &settings.strategies,
                    &snap,
                    &cmd,
                    &id,
                    auto,
                    base_cap,
                    self.ledger.reserved_total()?,
                    risk,
                )
                .map_err(EngineError::Invalid)?
            };
            if !ignore_cap && !unprotected && cap > base_cap + 1e-9 {
                tracing::info!(target: "talyon_core::engine", "minimum-lot overrisk: {id} reserves {risk:.2} {} ({:.2}% equity); stop preserved; account cap unchanged",
                    snap.currency, risk / snap.equity * 100.0);
            }
            if !cap.is_finite()
                || cap <= 0.0
                || !self
                    .ledger
                    .reserve(&id, cmd.symbol().unwrap_or(""), risk, cap, now_ms())?
            {
                return Err(EngineError::RiskCap);
            }
            if ignore_cap {
                tracing::info!(target: "talyon_core::engine", "provider risk override: {id} reserves {risk:.2} {} ({:.2}% equity); account cap not enforced for this signal", snap.currency, risk / snap.equity * 100.0);
            }
            if unprotected {
                *self.cleared_without_stop.lock().unwrap() = Some(id.clone());
                self.emit(Event::Warning { message: format!("one-click {id}: no protective stop; loss is unknown; equity reserved for exposure accounting") });
            }
            Ok(Some(risk))
        })();
        let risk = match checked {
            Ok(r) => r,
            Err(e) => {
                let result = BrokerResult::err(e.to_string());
                self.ledger.finish_mutation(&id, &result, now_ms())?;
                self.emit(Event::Mutation {
                    id,
                    command: cmd,
                    result,
                    auto,
                });
                return Err(e);
            }
        };
        let intent_ms = now_ms();
        let req_meta = match &cmd {
            BrokerCommand::Market {
                symbol,
                side,
                volume,
                ..
            } => self.snapshot().map(|s| {
                let q = s.quotes.get(symbol).cloned();
                let req_px = q
                    .as_ref()
                    .map(|t| if *side == Side::Buy { t.ask } else { t.bid })
                    .unwrap_or(0.0);
                let spec = s.specs.get(symbol);
                let pip = spec.map(|sp| sp.pip_size()).unwrap_or(0.1);
                let pip_val = spec.map(|sp| sp.pip_value(1.0)).unwrap_or(10.0);
                (
                    s.server,
                    symbol.clone(),
                    *side,
                    *volume,
                    req_px,
                    pip,
                    pip_val,
                    q,
                )
            }),
            _ => None,
        };
        let result = self.dispatch(&id, &cmd).await;
        *self.cleared_without_stop.lock().unwrap() = None;
        if let Some((broker, sym, side, vol, req_px, pip, pip_val, quote)) = req_meta {
            let done_ms = now_ms();
            match &result {
                Ok(r) if r.ok => self.record_execution_sample(
                    &broker,
                    &sym,
                    side,
                    vol,
                    intent_ms,
                    done_ms,
                    req_px,
                    // Unknown when the broker does not say: never a perfect fill.
                    r.price.filter(|p| *p > 0.0),
                    pip,
                    pip_val,
                    false,
                    quote.as_ref(),
                ),
                Ok(_) | Err(EngineError::Transport(TransportError::Rejected { .. })) => {
                    self.record_execution_sample(
                        &broker,
                        &sym,
                        side,
                        vol,
                        intent_ms,
                        done_ms,
                        req_px,
                        None,
                        pip,
                        pip_val,
                        true,
                        quote.as_ref(),
                    );
                }
                Err(_) => {}
            }
        }
        if matches!(&result, Ok(r) if r.ok) && cmd.is_entry() && !automatic_entry(&id) {
            self.count_own_entry();
            if let Some(symbol) = cmd.symbol() {
                self.rule_note_entry(symbol);
            }
            if let Some((symbol, _, lots)) = entry_side(&cmd) {
                self.note_own_size(symbol, lots);
            }
        }
        match &result {
            Ok(r) if r.ok => {
                if risk.is_some() {
                    if let Some(t) = r.position.or(r.order) {
                        self.ledger.rename_reservation(&id, &format!("t:{t}"))?;
                    }
                }
            }
            Ok(_) | Err(EngineError::Transport(TransportError::Rejected { .. })) => {
                self.ledger.release(&id)?;
            }
            Err(_) => {
                // No definitive rejection: this risk remains committed until
                // broker reconciliation proves what actually happened.
            }
        }
        let result = match result {
            Ok(r) => r,
            // A refusal always carries words: a broker that sent only its code is
            // named by the code's meaning, never an empty "".
            Err(EngineError::Transport(TransportError::Rejected { retcode, msg })) => {
                BrokerResult {
                    ok: false,
                    retcode: Some(retcode),
                    error: if msg.trim().is_empty() {
                        crate::signals::words::retcode_reason(retcode)
                    } else {
                        msg
                    },
                    ..Default::default()
                }
            }
            Err(e) => {
                self.emit(Event::Mutation {
                    id,
                    command: cmd,
                    result: BrokerResult::err(e.to_string()),
                    auto,
                });
                return Err(e);
            }
        };
        self.emit(Event::Mutation {
            id,
            command: cmd,
            result: result.clone(),
            auto,
        });
        Ok(result)
    }

    /// Include broker-visible manual/other-client positions and pending orders.
    /// Unknown or unprotected exposure consumes the account equity, not zero.
    fn sync_open_risk(&self, snap: &AccountSnapshot) -> Result<(), EngineError> {
        for p in &snap.positions {
            self.ledger.reserve(
                &format!("t:{}", p.ticket),
                &p.symbol,
                crate::rule_facts::exposure(snap, &p.symbol, p.side, p.price_open, p.sl, p.volume),
                f64::MAX,
                now_ms(),
            )?;
        }
        for o in &snap.orders {
            self.ledger.reserve(
                &format!("t:{}", o.ticket),
                &o.symbol,
                crate::rule_facts::exposure(
                    snap,
                    &o.symbol,
                    o.kind.side(),
                    o.price,
                    o.sl,
                    o.volume,
                ),
                f64::MAX,
                now_ms(),
            )?;
        }
        Ok(())
    }

    /// The per-channel scorecard over the last `days` of deals: what each
    /// channel actually did. Shared by `/performance` and the auto-cull refresh
    /// so both judge from the same numbers.
    pub async fn channel_scores(
        &self,
        days: i64,
    ) -> Result<crate::research::scorecard::Report, EngineError> {
        use crate::research::scorecard::Attribution;
        let days = days.clamp(1, 365);
        let now = now_ms() / 1000;
        let snapshot = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let account = self.signal_account();
        let deals = self
            .transport
            .deals(now - days * 86400, now + 1)
            .await
            .map_err(EngineError::Transport)?;
        if account != self.signal_account() {
            return Err(EngineError::Invalid("account changed during report".into()));
        }
        let mut ownership = self
            .ledger
            .signal_ownership(&account)
            .map_err(EngineError::Ledger)?;
        for b in &self.signals.lock().unwrap().baskets {
            for ticket in &b.tickets {
                ownership.push(Attribution {
                    source: format!("channel:{}", b.channel_id),
                    label: b.channel.clone(),
                    basket: b.id.clone(),
                    symbol: b.symbol.clone(),
                    ticket: *ticket,
                });
            }
        }
        // Trades whose basket the store no longer holds are re-attributed from
        // the channel tag the broker comment was placed with.
        let channels = self.settings().signal_channels.clone();
        let tags: Vec<(i64, String, String)> = channels
            .iter()
            .map(|c| {
                (
                    c.id,
                    c.name.clone(),
                    crate::signals::engine_ops::channel_tag(&c.name).to_lowercase(),
                )
            })
            .filter(|(_, _, tag)| tag.len() >= 4)
            .collect();
        let known: std::collections::BTreeSet<i64> = ownership.iter().map(|o| o.ticket).collect();
        for d in &deals {
            if known.contains(&d.position_id) || known.contains(&d.order) {
                continue;
            }
            let comment = d
                .comment
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .to_lowercase();
            if comment.is_empty() {
                continue;
            }
            let by_id = comment.strip_prefix("bkt-").and_then(|rest| {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<i64>().ok()
            });
            let found = by_id
                .and_then(|id| {
                    channels
                        .iter()
                        .find(|c| c.id.unsigned_abs() as i64 == id)
                        .map(|c| (c.id, c.name.clone()))
                })
                .or_else(|| {
                    tags.iter()
                        .filter(|(_, _, tag)| comment.starts_with(tag.as_str()))
                        .max_by_key(|(_, _, tag)| tag.len())
                        .map(|(id, name, _)| (*id, name.clone()))
                });
            if let Some((id, name)) = found {
                ownership.push(Attribution {
                    source: format!("channel:{id}"),
                    label: name,
                    basket: format!("position:{}", d.position_id),
                    symbol: d.symbol.clone(),
                    ticket: d.position_id,
                });
            }
        }
        Ok(crate::research::scorecard::calculate(
            &deals,
            &snapshot.positions,
            &ownership,
        ))
    }

    /// Recompute each channel's auto-cull standing from the live scorecard and
    /// store it. Never fails loudly: a missing snapshot or deals call leaves the
    /// last verdicts in place rather than admitting or holding on bad data.
    pub async fn refresh_channel_standings(&self) {
        let policy = self.settings().auto_cull.clone();
        if !policy.enabled {
            // Clear so a channel is never held by a stale verdict after the
            // owner turns the policy off.
            self.channel_standings.write().unwrap().clear();
            return;
        }
        let report = match self.channel_scores(30).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(target: "talyon_core::engine", "channel standings not refreshed: {e:?}");
                return;
            }
        };
        // A channel's scores may be split across symbols; sum into one per channel.
        let mut by_channel: HashMap<i64, crate::research::scorecard::Score> = HashMap::new();
        for s in &report.scores {
            let Some(id) = s
                .source
                .strip_prefix("channel:")
                .and_then(|n| n.parse::<i64>().ok())
            else {
                continue;
            };
            let entry = by_channel.entry(id).or_default();
            entry.closed += s.closed;
            entry.wins += s.wins;
            entry.losses += s.losses;
            entry.net += s.net;
        }
        let mut verdicts = HashMap::new();
        for c in &self.settings().signal_channels {
            // Rebuild expectancy/profit_factor from the summed record.
            let mut score = by_channel.remove(&c.id).unwrap_or_default();
            score.expectancy = (score.closed > 0).then(|| score.net / score.closed as f64);
            let standing = crate::signals::standing::assess(Some(&score), &policy);
            if let Some(why) = standing.reason() {
                // With ask_first on, a failing record is only a suggestion until
                // the owner approves it; the channel keeps trading on auto.
                if !policy.ask_first || policy.approved_holds.contains(&c.id) {
                    tracing::info!(target: "talyon_core::engine", "channel {} held off auto: {why}", c.name);
                } else if !policy.dismissed_holds.contains(&c.id) {
                    tracing::info!(target: "talyon_core::engine", "channel {} still on auto; suggest holding it: {why}", c.name);
                }
            }
            verdicts.insert(c.id, standing);
        }
        *self.channel_standings.write().unwrap() = verdicts;
    }

    /// Trades placed by hand today, for the rulebook's "trades a day" (the key keeps its old name).
    fn own_entries_key() -> String {
        format!("nn_own_entries:{}", now_ms() / 86_400_000)
    }
    fn own_entries_today(&self) -> u32 {
        self.ledger
            .kv_get(&Self::own_entries_key())
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }
    fn count_own_entry(&self) {
        let _ = self.ledger.kv_set(
            &Self::own_entries_key(),
            &(self.own_entries_today() + 1).to_string(),
        );
    }
    fn own_sizes_key(&self, symbol: &str) -> String {
        let login = self
            .snapshot()
            .map(|s| format!("{}@{}", s.login, s.server))
            .unwrap_or_default();
        format!("own_sizes:{login}:{symbol}")
    }
    /// The sizes placed by hand on this market, or none when they have never been looked up.
    pub fn own_sizes(&self, symbol: &str) -> Option<crate::size_question::Own> {
        let kept = self
            .ledger
            .kv_get(&self.own_sizes_key(symbol))
            .ok()
            .flatten()?;
        serde_json::from_str(&kept).ok()
    }
    pub fn keep_own_sizes(&self, symbol: &str, own: &crate::size_question::Own) {
        if let Ok(text) = serde_json::to_string(own) {
            let _ = self.ledger.kv_set(&self.own_sizes_key(symbol), &text);
        }
    }
    /// What to ask before this size goes, or none.
    pub fn size_question(
        &self,
        symbol: &str,
        lots: f64,
        own: &crate::size_question::Own,
    ) -> Option<String> {
        let s = self.snapshot()?;
        let price = s.quotes.get(symbol).map_or(0.0, |t| t.mid());
        let account = crate::size_question::Account {
            equity: s.equity,
            free_margin: s.margin_free,
            currency: &s.currency,
        };
        crate::size_question::question(lots, own.usual(), s.specs.get(symbol)?, price, &account)
    }
    /// Added only once the older ones are known, or they would never be looked up.
    fn note_own_size(&self, symbol: &str, lots: f64) {
        if let Some(mut own) = self.own_sizes(symbol) {
            let asked = self.size_question(symbol, lots, &own).is_some();
            own.add(lots, now_ms() / 1000, asked);
            self.keep_own_sizes(symbol, &own);
        }
    }
    fn last_loss_ms(&self) -> Option<i64> {
        self.ledger
            .kv_get("nn_last_loss_ms")
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
    }

    /// Losing closes today and the run of them since the last win, both reset each day.
    pub(crate) fn losses_today(&self) -> (u32, u32) {
        let day = now_ms() / 86_400_000;
        let read = |k: &str| -> u32 {
            self.ledger
                .kv_get(k)
                .ok()
                .flatten()
                .and_then(|v| {
                    v.split_once(':').and_then(|(d, n)| {
                        (d.parse::<i64>().ok() == Some(day))
                            .then(|| n.parse().ok())
                            .flatten()
                    })
                })
                .unwrap_or(0)
        };
        (read("nn_losses"), read("nn_streak"))
    }

    /// A position closed with this profit: a loss counts and lengthens the run, a win ends the run.
    fn note_close(&self, profit: f64) {
        let day = now_ms() / 86_400_000;
        let (losses, streak) = self.losses_today();
        if profit < 0.0 {
            let _ = self.ledger.kv_set("nn_last_loss_ms", &now_ms().to_string());
            let _ = self
                .ledger
                .kv_set("nn_losses", &format!("{day}:{}", losses + 1));
            let _ = self
                .ledger
                .kv_set("nn_streak", &format!("{day}:{}", streak + 1));
        } else if profit > 0.0 {
            let _ = self.ledger.kv_set("nn_streak", &format!("{day}:0"));
        }
    }

    /// The trend on [tf] for [symbol] from candles already stored (no broker call, so it is
    /// safe on the order path): up when the 20 average is above the 50. H1 candles are
    /// gathered into the chart when it has none of its own. None without enough history.
    fn trend_up(&self, symbol: &str, tf: crate::candles::Timeframe) -> Option<bool> {
        let mut bars = self
            .bars
            .latest(symbol, tf, 200, None)
            .ok()
            .unwrap_or_default();
        if bars.len() < 60 {
            if let Some(h1) = crate::candles::Timeframe::parse("H1") {
                let fine = self
                    .bars
                    .latest(
                        symbol,
                        h1,
                        200 * (tf.seconds() / 3600).max(1) as usize,
                        None,
                    )
                    .ok()
                    .unwrap_or_default();
                bars = crate::candles::aggregate(&fine, tf);
            }
        }
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        crate::rule_facts::trend_up(&closes)
    }

    pub(crate) fn day_start_equity(&self, equity: f64) -> f64 {
        let key = format!("day_start_equity:{}", now_ms() / 86_400_000);
        if let Some(v) = self
            .ledger
            .kv_get(&key)
            .ok()
            .flatten()
            .and_then(|v| v.parse::<f64>().ok())
        {
            return v;
        }
        let _ = self.ledger.kv_set(&key, &equity.to_string());
        equity
    }

    /// What today's percentages are measured against: the day's start, carried by share over money paid in or out.
    pub(crate) fn day_share_start(&self, equity: f64) -> f64 {
        let start = self.day_start_equity(equity);
        let share = self
            .ledger
            .kv_get(&format!("day_share_start:{}", now_ms() / 86_400_000))
            .ok()
            .flatten();
        share
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(start)
    }

    /// What a trade refused at the open-risk cap is told, in money.
    pub fn risk_cap_detail(&self) -> String {
        let held = self.ledger.reserved_total().unwrap_or(0.0);
        let cap = self.risk_cap_cash();
        let (ccy, equity) = self
            .snapshot()
            .map(|s| (s.currency, s.equity))
            .unwrap_or_default();
        let pct = self.settings().account_risk_cap_pct;
        format!(
            "{held:.2} {ccy} is already at risk on open trades and orders ({:.1}% of equity); the cap is {pct}% ({cap:.2} {ccy}). Close or tighten a trade, or raise the cap in Settings, Risk and safety.",
            if equity > 0.0 {
                held / equity * 100.0
            } else {
                0.0
            }
        )
    }

    fn risk_cap_cash(&self) -> f64 {
        let pct = {
            let s = self.settings.read().unwrap();
            // Zero is "no cap", not "nothing may be risked".
            if s.account_risk_cap_pct <= 0.0 {
                return f64::MAX;
            }
            // The override only ever raises this; disabled, it is the configured cap.
            s.risk_override.risk_cap_pct_for(s.account_risk_cap_pct)
        };
        self.snapshot()
            .map(|s| s.equity * pct / 100.0)
            .unwrap_or(0.0)
    }

    /// Called only while mutate_inner holds dispatch_lock.
    async fn dispatch(&self, id: &str, cmd: &BrokerCommand) -> Result<BrokerResult, EngineError> {
        self.require_writable()?;
        let sent = tokio::time::timeout(SEND_TIMEOUT, self.transport.send(cmd, id)).await;
        match sent {
            Ok(Ok(r)) => {
                self.ledger.finish_mutation(id, &r, now_ms())?;
                Ok(r)
            }
            Ok(Err(TransportError::Rejected { retcode, msg })) => {
                let r = BrokerResult {
                    ok: false,
                    retcode: Some(retcode),
                    error: msg.clone(),
                    ..Default::default()
                };
                self.ledger.finish_mutation(id, &r, now_ms())?;
                Err(EngineError::Transport(TransportError::Rejected {
                    retcode,
                    msg,
                }))
            }
            Ok(Err(e)) => {
                self.ledger.mark_uncertain(id, &e.to_string(), now_ms())?;
                let _ = self.overdue.send(id.to_string());
                self.emit(Event::Warning {
                    message: format!("mutation {id} uncertain: {e}"),
                });
                Err(EngineError::Transport(e))
            }
            Err(_) => {
                self.ledger.mark_uncertain(id, "timeout", now_ms())?;
                let _ = self.overdue.send(id.to_string());
                self.emit(Event::Warning {
                    message: format!("mutation {id} uncertain: timeout"),
                });
                Err(EngineError::Transport(TransportError::Timeout))
            }
        }
    }

    /// Tell the owner when a calendar release actually prints.
    ///
    /// The calendar already marks what is coming; this is the other half --
    /// the figure against its forecast, which is the thing that moves a price
    /// someone is holding. Only releases that have just landed are announced,
    /// and each one only once, so a file that keeps reporting yesterday's
    /// numbers does not become a notification every minute.
    ///
    /// The Forex Factory weekly feed carries no actuals, so on the engine's
    /// own feed this announces nothing; a calendar file that has them does.
    pub fn announce_news_releases(&self) {
        let Some(cal) = self.news.snapshot().calendar else {
            return;
        };
        let now = now_ms() / 1000;
        self.announce_calendar_releases(&cal, now);
    }

    fn announce_calendar_releases(&self, cal: &crate::calendar::Calendar, now: i64) {
        let mut announced = self.announced_news.lock().unwrap();
        announced
            .retain(|_, scheduled| *scheduled >= now.saturating_sub(NEWS_ANNOUNCE_WINDOW_SECS));
        for r in cal.readings(now) {
            let Some(actual) = r.actual else { continue };
            // Just landed: after the release, and inside the window a person
            // would still call news. Older prints are history, not news.
            if r.seconds_away > 0 || r.seconds_away < -NEWS_ANNOUNCE_WINDOW_SECS {
                continue;
            }
            if !matches!(
                r.importance.to_lowercase().as_str(),
                "high" | "medium" | "low"
            ) {
                continue;
            }
            if !r.timestamp.is_finite() || r.timestamp <= 0.0 {
                continue;
            }
            let key = news_release_identity(&r);
            if announced.contains_key(&key) {
                continue;
            }
            announced.insert(key.clone(), r.timestamp as i64);
            self.emit(Event::NewsReleased {
                release_id: key,
                scheduled_ts: r.timestamp,
                title: r.name.clone(),
                currency: r.currency.clone(),
                importance: r.importance.to_lowercase(),
                actual: format!("{actual}"),
                forecast: r.forecast.map(|v| format!("{v}")),
                previous: r.previous.map(|v| format!("{v}")),
            });
        }
    }

    /// How long the journal, settled orders and candles are kept. Nothing the
    /// desk decides with looks further back, and on a phone every megabyte of
    /// history nobody reads is a megabyte the owner cannot use.
    pub const KEEP_JOURNAL_DAYS: i64 = 90;
    pub const KEEP_M1_DAYS: i64 = 90;
    pub const KEEP_M5_DAYS: i64 = 365;

    /// Trim the stores to their retention windows.
    pub fn prune_history(&self) {
        let now = now_ms();
        match self
            .ledger
            .prune(now - Self::KEEP_JOURNAL_DAYS * 86_400_000)
        {
            Ok(n) if n > 0 => {
                tracing::info!(target: "talyon_core::engine", "pruned {n} journal and order rows older than {} days", Self::KEEP_JOURNAL_DAYS)
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(target: "talyon_core::engine", "pruning the ledger: {e}"),
        }
        match self
            .bars
            .prune(now / 1000, Self::KEEP_M1_DAYS, Self::KEEP_M5_DAYS)
        {
            Ok(n) if n > 0 => {
                tracing::info!(target: "talyon_core::engine", "pruned {n} old candles")
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(target: "talyon_core::engine", "pruning candles: {e}"),
        }
    }

    pub async fn reconcile_uncertain(&self) -> Result<usize, EngineError> {
        let pending = self.ledger.uncertain()?;
        if pending.is_empty() {
            return Ok(0);
        }
        self.refresh_snapshot().await?;
        let observed = self.snapshot().unwrap_or_default();
        let account = crate::supervision::transport::account_key(&observed);
        let mut n = 0;
        for (id, payload) in &pending {
            let cmd: BrokerCommand = match serde_json::from_str(payload) {
                Ok(c) => c,
                Err(_) => continue,
            };
            match self.settle_from_book(id, &cmd, &account).await? {
                None => break,
                Some(true) => n += 1,
                Some(false) => {}
            }
        }
        // A slow cold history read must not delay receipts and book changes above.
        // CachedDeals owns its background refresh even if this bounded read expires.
        let remaining: Vec<_> = self.ledger.uncertain()?.into_iter().filter(|(_, payload)| {
            matches!(serde_json::from_str::<BrokerCommand>(payload), Ok(c) if c.is_entry())
        }).collect();
        if remaining.is_empty() {
            return Ok(n);
        }
        let since = remaining
            .iter()
            .filter_map(|(id, _)| self.ledger.mutation_created(id).ok().flatten())
            .min()
            .map(|ms| ms / 1000 - 3_600)
            .unwrap_or(now_ms() / 1000 - 7 * 86_400);
        let Ok(Ok((deals, read_ms))) = tokio::time::timeout(
            Duration::from_secs(2),
            self.transport.deals_checked(since, now_ms() / 1000 + 60),
        )
        .await
        else {
            return Ok(n);
        };
        let mut absent = 0;
        {
            let _guard = self.dispatch_lock.lock().await;
            let snap = self.snapshot().unwrap_or_default();
            if crate::supervision::transport::account_key(&snap) != account {
                return Ok(n);
            }
            // Absence is proof only from a whole book: a half-observed account
            // (a reconnect) lists no orders or positions at all.
            let whole = crate::supervision::transport::complete(&snap);
            for (id, payload) in remaining {
                if self.ledger.mutation_status(&id)?.as_deref() != Some("uncertain") {
                    continue;
                }
                let cmd: BrokerCommand = match serde_json::from_str(&payload) {
                    Ok(c) => c,
                    Err(_) => continue,
                };
                let tag = short_id(&id);
                if let Some(deal) = deals.iter().find(|d| d.comment.contains(&tag)) {
                    let result = BrokerResult {
                        ok: true,
                        deal: Some(deal.ticket),
                        order: Some(deal.order),
                        position: Some(deal.position_id),
                        ..Default::default()
                    };
                    self.finish_reconciled(&id, &cmd, result, &deals).await?;
                    n += 1;
                    continue;
                }
                let Some(sent_ms) = self.ledger.mutation_created(&id)? else {
                    continue;
                };
                let settles_at = sent_ms.saturating_add(ABSENT_ENTRY_SETTLES_AFTER_MS);
                let in_book = snap.orders.iter().any(|o| o.comment.contains(&tag))
                    || snap.positions.iter().any(|p| p.comment.contains(&tag));
                // The history must have been read after the ten-minute mark,
                // not merely returned now: a copy kept in memory can be older.
                if !whole
                    || in_book
                    || now_ms() < settles_at
                    || read_ms.is_none_or(|t| t < settles_at)
                {
                    continue;
                }
                let minutes = (now_ms() - sent_ms) / 60_000;
                let result = BrokerResult::err(format!(
                    "not at the broker: no order, position or deal carried its tag {minutes} minutes after the send"
                ));
                tracing::warn!(target: "talyon_core::engine", "{id}: settled as rejected, nothing with tag {tag} at the broker {minutes} min after the send");
                self.finish_reconciled(&id, &cmd, result, &deals).await?;
                n += 1;
                absent += 1;
            }
        }
        // Supervision copies the receipt on the next account read, which is
        // what lifts its pause on new entries: read now, not at the next poll.
        if absent > 0 {
            let _ = self.refresh_snapshot().await;
        }
        Ok(n)
    }

    /// Chase one send that came back in doubt: look for its broker result at
    /// once, then every 2 s, until it settles or five minutes pass, after
    /// which the regular reconcile carries on. Each look takes the dispatch
    /// lock only for itself, so other commands go out in between. Receipt and
    /// account book only: a deal-history request takes the broker 12-30 s and
    /// stays with the regular pass.
    pub async fn chase_uncertain(&self, id: &str) {
        self.chase_uncertain_every(id, CHASE_EVERY, CHASE_FOR).await
    }

    pub(crate) async fn chase_uncertain_every(&self, id: &str, every: Duration, window: Duration) {
        let started = tokio::time::Instant::now();
        loop {
            let payload = match self.ledger.uncertain() {
                Ok(pending) => pending
                    .into_iter()
                    .find(|(other, _)| other == id)
                    .map(|(_, payload)| payload),
                Err(e) => {
                    tracing::warn!(target: "talyon_core::engine", "chasing {id}: {e}");
                    None
                }
            };
            let Some(Ok(cmd)) = payload.map(|p| serde_json::from_str::<BrokerCommand>(&p)) else {
                return;
            };
            if self.refresh_snapshot().await.is_ok() {
                let account = crate::supervision::transport::account_key(
                    &self.snapshot().unwrap_or_default(),
                );
                match self.settle_from_book(id, &cmd, &account).await {
                    Ok(Some(true)) => {
                        tracing::info!(target: "talyon_core::engine", "{id}: settled from the broker after {} s in doubt", started.elapsed().as_secs());
                        // A signal's later legs waited on this one.
                        self.resume_unsent().await;
                        return;
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(target: "talyon_core::engine", "chasing {id}: {e}"),
                }
            }
            if started.elapsed() >= window {
                return;
            }
            tokio::time::sleep(every).await;
        }
    }

    /// Settle one send in doubt from the transport's receipt or the account
    /// book. Some(true) when settled, Some(false) when not yet provable, None
    /// when the account changed underneath.
    async fn settle_from_book(
        &self,
        id: &str,
        cmd: &BrokerCommand,
        account: &str,
    ) -> Result<Option<bool>, EngineError> {
        let receipt = self.transport.receipt(id, cmd).await.ok().flatten();
        let _guard = self.dispatch_lock.lock().await;
        let snap = self.snapshot().unwrap_or_default();
        if crate::supervision::transport::account_key(&snap) != account {
            return Ok(None);
        }
        if self.ledger.mutation_status(id)?.as_deref() != Some("uncertain") {
            return Ok(Some(false));
        }
        let tag = short_id(id);
        let result = receipt.or_else(|| match cmd {
            // A market order is on only as a position. A pending order with
            // its tag is the order resting, not filled: not proof of a trade.
            BrokerCommand::Market { .. } => snap
                .positions
                .iter()
                .find(|p| p.comment.contains(&tag))
                .map(|p| BrokerResult {
                    ok: true,
                    position: Some(p.ticket),
                    order: Some(p.ticket),
                    ..Default::default()
                }),
            BrokerCommand::Pending { .. } => snap
                .positions
                .iter()
                .find(|p| p.comment.contains(&tag))
                .map(|p| BrokerResult {
                    ok: true,
                    position: Some(p.ticket),
                    order: Some(p.ticket),
                    ..Default::default()
                })
                .or_else(|| {
                    snap.orders
                        .iter()
                        .find(|o| o.comment.contains(&tag))
                        .map(|o| BrokerResult {
                            ok: true,
                            order: Some(o.ticket),
                            ..Default::default()
                        })
                }),
            BrokerCommand::ClosePosition { ticket, .. } if snap.position(*ticket).is_none() => {
                Some(BrokerResult {
                    ok: true,
                    position: Some(*ticket),
                    ..Default::default()
                })
            }
            BrokerCommand::CancelOrder { ticket } if snap.order(*ticket).is_none() => {
                Some(BrokerResult {
                    ok: true,
                    order: Some(*ticket),
                    ..Default::default()
                })
            }
            BrokerCommand::ModifyPosition { ticket, sl, tp } => match snap.position(*ticket) {
                Some(p) if (p.sl - sl).abs() < 1e-9 && (p.tp - tp).abs() < 1e-9 => {
                    Some(BrokerResult {
                        ok: true,
                        position: Some(*ticket),
                        ..Default::default()
                    })
                }
                None => Some(BrokerResult::err("position_closed")),
                _ => None,
            },
            BrokerCommand::ModifyOrder {
                ticket,
                price,
                sl,
                tp,
            } => match snap.order(*ticket) {
                Some(o)
                    if (o.price - price).abs() < 1e-9
                        && (o.sl - sl).abs() < 1e-9
                        && (o.tp - tp).abs() < 1e-9 =>
                {
                    Some(BrokerResult {
                        ok: true,
                        order: Some(*ticket),
                        ..Default::default()
                    })
                }
                None => Some(BrokerResult::err("order_gone")),
                _ => None,
            },
            _ => None,
        });
        let Some(result) = result else {
            return Ok(Some(false));
        };
        self.finish_reconciled(id, cmd, result, &[]).await?;
        Ok(Some(true))
    }

    async fn finish_reconciled(
        &self,
        id: &str,
        cmd: &BrokerCommand,
        result: BrokerResult,
        deals: &[Deal],
    ) -> Result<(), EngineError> {
        self.ledger.resolve_uncertain(id, &result, now_ms())?;
        self.transport.settled(id, &result).await;
        if cmd.is_entry() {
            if !result.ok {
                self.ledger.release(id)?;
            } else if let Some(ticket) = result.position.or(result.order) {
                if deals
                    .iter()
                    .any(|d| d.position_id == ticket && d.entry != DealEntry::In)
                {
                    self.ledger.release(id)?;
                } else {
                    // Held by its ticket, which is released once it is seen gone.
                    self.ledger.rename_reservation(id, &format!("t:{ticket}"))?;
                }
            }
        }
        if result.ok {
            if let Some(ticket) = result.position.or(result.order) {
                self.adopt_reconciled_leg(id, ticket);
            }
        }
        // A strategy's own order in doubt now settled: said as the auto
        // result it is, so the phone that heard "sent, not confirmed yet"
        // hears how it ended. (Signal legs have their own SignalPlaced.)
        self.emit(Event::Mutation {
            id: id.into(),
            command: cmd.clone(),
            result,
            auto: id.starts_with("st:"),
        });
        Ok(())
    }

    /// Give a recovered ticket back to the basket that asked for it.
    ///
    /// Legs are sent with the mutation id "<basket>-leg<n>", which is the only
    /// thread back from a reconciled order to the trade it belongs to.
    fn adopt_reconciled_leg(&self, mutation_id: &str, ticket: i64) {
        let mut store = self.signals.lock().unwrap();
        // A basket holding legs back behind this send names it: that covers
        // a channel's added layers ("<basket>-add-<message>-<n>") too.
        let waited = store
            .baskets
            .iter()
            .position(|b| b.unsent.as_ref().is_some_and(|u| u.after == mutation_id));
        let named = mutation_id
            .rsplit_once("-leg")
            .filter(|(_, leg)| !leg.is_empty() && leg.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|(basket_id, _)| store.baskets.iter().position(|b| b.id == basket_id));
        let Some(at) = waited.or(named) else { return };
        let b = &mut store.baskets[at];
        let basket_id = b.id.clone();
        if b.tickets.contains(&ticket) {
            return;
        }
        b.tickets.push(ticket);
        // It was placed, so the trade is on, whatever we wrote down while the
        // send was in doubt.
        b.closed_ms = 0;
        tracing::info!(
            target: "talyon_core::signals",
            "{basket_id}: adopted {ticket}, which the broker took while the send was uncertain"
        );
        drop(store);
        self.save_signals();
    }

    // ---- rules -----------------------------------------------------------

    /// Evaluate the automation rules for one symbol on a tick and send what
    /// they ask for. Auto mutations get deterministic ids so a rule that fires
    /// again for the same reason is a replay, not a duplicate.
    pub async fn run_rules(&self, tick: &Tick) {
        // Smart Reversal Protection runs before the armed gate so Alert mode
        // still notifies even when auto-execution is disarmed (broker mutations
        // inside `run_reversal_guard` still check `self.armed()`).
        self.run_reversal_guard(tick).await;
        if !self.armed() {
            return;
        }
        // Only the account's positions and orders are needed here, on every tick: the whole
        // snapshot (quotes, deals, history) was copied for them.
        let held = self.snapshot.read().unwrap().as_ref().map(|s| {
            (
                s.login,
                s.server.clone(),
                s.positions.clone(),
                s.orders.clone(),
            )
        });
        let (positions, orders) = match held {
            Some((login, server, positions, orders)) => {
                match self.ledger.strategy_positions(login, &server, &positions) {
                    Ok(positions) => (positions, orders),
                    Err(e) => {
                        self.emit(Event::Warning {
                            message: format!("strategy ownership unavailable: {e}"),
                        });
                        return;
                    }
                }
            }
            None => return,
        };
        self.refresh_trailing_locks();
        self.manage_signal_baskets().await;
        self.run_mobile_breakeven(tick).await;
        self.run_trade_trailing(tick).await;
        self.run_trade_partials(tick).await;
        self.run_strategy_exits(tick).await;
        self.run_strategy_exit_plans(tick).await;
        if !positions.iter().any(|p| p.symbol == tick.symbol) {
            return;
        }
        let settings = self.settings();
        // The deterministic model and the H1 breakout own their broker SL/TP,
        // and a strategy with its own exit plan (`exits`) manages its stop
        // itself. Generic house BE, trailing and layering (and the daily
        // target's lock, which runs in the same pass) leave those positions
        // alone, or a replay would not be what live does.
        // A strategy set to the account's Trade management (or every one,
        // when the account says so) is left to these rules instead.
        let native_tags: Vec<String> = settings
            .strategies
            .iter()
            .filter(|s| s.owns_management_under(settings.strategies_use_account_management))
            .map(|s| s.tag())
            .collect();
        let owned = |comment: &str| {
            native_tags
                .iter()
                .any(|tag| comment.split('#').next() == Some(tag.as_str()))
        };
        // Every open ticket, before strategy- and provider-owned positions are
        // set aside: a pending layer whose root is in none of them is an orphan.
        let open_tickets: std::collections::HashSet<i64> =
            positions.iter().map(|p| p.ticket).collect();
        let orphans = rules::layering::orphaned_layer_orders(&orders, &open_tickets);
        // Provider-owned signal positions follow their channel's plan, never
        // house breakeven/trailing/layering (supervision rejects auto: mutations
        // on them with provider_owned_position). Skip them here so house rules
        // do not emit rejected auto stop-change popups every backoff cycle.
        let (signal_tickets, provider_tickets): (
            std::collections::HashSet<i64>,
            std::collections::HashSet<i64>,
        ) = {
            let store = self.signals.lock().unwrap();
            let open_sig = store
                .baskets
                .iter()
                .filter(|b| b.closed_ms == 0)
                .flat_map(|b| b.tickets.iter().copied())
                .collect();
            let all_sig = store
                .baskets
                .iter()
                .flat_map(|b| b.tickets.iter().copied())
                .collect();
            (open_sig, all_sig)
        };
        let positions: Vec<Position> = positions
            .into_iter()
            .filter(|p| !owned(&p.comment) && !provider_tickets.contains(&p.ticket))
            .collect();
        let orders: Vec<_> = orders
            .into_iter()
            .filter(|o| !owned(&o.comment) && !provider_tickets.contains(&o.ticket))
            .collect();
        let rules = settings.rules_for(&tick.symbol).clone();
        let spec = self.spec_for(&tick.symbol);
        let levels = self
            .levels
            .read()
            .unwrap()
            .get(&tick.symbol)
            .cloned()
            .unwrap_or_default();
        let daily = match self.snapshot() {
            Some(s) => self.evaluate_daily_target(&s).await,
            None => None,
        };
        let mut risk_changed = false;
        let cmds = {
            let mut st = self.rule_state.lock().unwrap();
            st.signal_tickets = signal_tickets;
            // Each root's original risk for "add with the trade" layering:
            // the first time it is seen with a protective stop.
            let risk_known = st.layer_risk.len();
            for p in positions
                .iter()
                .filter(|p| !rules::layering::is_layer(&p.comment))
            {
                let protective = match p.side {
                    Side::Buy => p.sl > 0.0 && p.sl < p.price_open,
                    Side::Sell => p.sl > p.price_open,
                };
                if protective {
                    st.layer_risk
                        .entry(p.ticket)
                        .or_insert((p.price_open - p.sl).abs());
                }
            }
            if st.layer_risk.len() != risk_known {
                risk_changed = true;
            }
            // Layers left pending after their trade closed (by stop, target,
            // hand or strategy exit) would open naked trades: cancel them once
            // the root has been gone for the grace period. Whether layering is
            // still switched on or not.
            let due = st.due_orphan_layers(&orphans, now_ms());
            let st = st;
            let mut cmds = rules::evaluate(&RuleContext {
                spec: &spec,
                rules: &rules,
                tick,
                positions: &positions,
                orders: &orders,
                levels: &levels,
                state: &st,
                daily: daily.as_ref(),
                daily_rule: settings.daily_target.clone(),
            });
            for ticket in due {
                if !cmds
                    .iter()
                    .any(|c| matches!(c, BrokerCommand::CancelOrder { ticket: t } if *t == ticket))
                {
                    tracing::info!(target: "talyon_core::engine", "cancelling layer order {ticket}: its trade has closed");
                    cmds.push(BrokerCommand::CancelOrder { ticket });
                }
            }
            cmds
        };
        if risk_changed {
            self.save_layer_risk();
        }
        for cmd in cmds {
            let key = cmd.key();
            let now = now_ms();
            if !self.rule_state.lock().unwrap().allowed(&key, now) {
                continue;
            }
            let Some(account) = self.snapshot() else {
                continue;
            };
            // A market add ("add with the trade") is one mutation per root and
            // layer number: its comment names both.
            let ident = match &cmd {
                BrokerCommand::Market { comment, .. } => format!("{key}:{comment}"),
                _ => key.clone(),
            };
            let base = format!(
                "auto:{}:{}",
                short_hash(&format!("{}@{}", account.login, account.server)),
                short_hash(&ident)
            );
            let id = match self.ledger.mutation_attempt(&base) {
                Ok(id) => id,
                Err(error) => {
                    tracing::warn!("cannot prepare rule attempt: {error}");
                    continue;
                }
            };
            if self.ledger.mutation_status(&id).ok().flatten().as_deref() == Some("succeeded") {
                continue;
            }
            // Not while the broker has yet to answer the last change to this ticket.
            if let Some(target) = cmd.target() {
                if self
                    .ledger
                    .uncertain()
                    .unwrap_or_default()
                    .iter()
                    .any(|(other, raw)| {
                        other != &id
                            && serde_json::from_str::<BrokerCommand>(raw)
                                .ok()
                                .and_then(|c| c.target())
                                == Some(target)
                    })
                {
                    continue;
                }
            }
            let result = self
                .mutate_inner(
                    MutateRequest {
                        client_mutation_id: id,
                        command: cmd.clone(),
                        risk_cash: None,
                    },
                    true,
                    false,
                )
                .await;
            let mut st = self.rule_state.lock().unwrap();
            match result {
                Ok(r) if r.ok => {
                    st.note_success(&key);
                    match &cmd {
                        BrokerCommand::ModifyPosition { ticket, .. } => {
                            st.be_done.insert(*ticket);
                        }
                        BrokerCommand::Pending { comment, .. } => {
                            if let Some(root) = rules::layering::layer_root(comment) {
                                st.layered.insert(root);
                                self.save_layered(&st);
                            }
                        }
                        _ => {}
                    }
                    if let BrokerCommand::ModifyPosition { ticket, sl, tp } = &cmd {
                        if let Some(s) = self.snapshot.write().unwrap().as_mut() {
                            if let Some(p) = s.positions.iter_mut().find(|p| p.ticket == *ticket) {
                                p.sl = *sl;
                                p.tp = *tp;
                            }
                        }
                    }
                }
                _ => st.note_rejection(&key, now),
            }
        }
    }

    pub async fn run_strategies(&self, symbol: &str, tf: Timeframe, bar: &Bar) {
        // Order-flow strategies without live order flow are switched off first.
        self.switch_off_without_live_flow(Some((symbol, tf)));
        // Auto places, so it needs the account armed. Alert only tells the
        // phone, so it keeps watching while trading is off.
        let armed = self.armed();
        let settings = self.settings();
        let candidates: Vec<rules::strategy::Strategy> = settings
            .strategies_for(symbol)
            .into_iter()
            .filter(|s| s.timeframe.eq_ignore_ascii_case(tf.name()))
            .filter(|s| armed || s.mode() == rules::strategy::RunMode::Alert)
            .cloned()
            .collect();
        if candidates.is_empty() {
            return;
        }
        let snap = match self.snapshot() {
            Some(s) => s,
            None => return,
        };
        // Do not reuse the chart cache: it may cover a different history window.
        // Both signal detection and markup are computed from the same closed window.
        // The H1 breakout reads its H4 trend from the same H1 history, which
        // needs ~500 bars for the 120 H4 closes its slow average uses.
        // Confirmations on higher timeframes need more of this timeframe's bars.
        let wanted = candidates
            .iter()
            .map(|s| s.bars_needed())
            .max()
            .unwrap_or(STRATEGY_BARS);
        let mut bars = match self
            .get_bars(symbol, tf, wanted, Some(bar.time.saturating_add(1)))
            .await
        {
            Ok(b) => crate::execution::closed_window(b, bar),
            Err(e) => {
                self.emit(Event::Warning {
                    message: format!("strategy history for {symbol} {}: {e}", tf.name()),
                });
                return;
            }
        };
        // A 24/7 market's breakout must not decide across a hole in this
        // phone's own history (it slept): re-read the window from the broker.
        let continuous = candidates.iter().any(|s| {
            std::iter::once(&s.entry).chain(s.also.iter()).any(
                |e| matches!(e, rules::strategy::Entry::H1Breakout { model } if model.continuous),
            )
        });
        let mut history_gap = false;
        if continuous && rules::h1_breakout::recent_gap(&bars) {
            match self
                .transport
                .history_latest(symbol, tf, wanted, Some(bar.time.saturating_add(1)))
                .await
            {
                Ok(fresh) if !fresh.is_empty() => {
                    let _ = self.bars.upsert(symbol, tf, &fresh);
                    bars = crate::execution::closed_window(fresh, bar);
                }
                _ => history_gap = true,
            }
        }
        let spec = match snap.specs.get(symbol) {
            Some(s) => s.clone(),
            None => {
                self.emit(Event::Warning {
                    message: format!("strategy skipped {symbol}: missing broker symbol spec"),
                });
                return;
            }
        };
        let ranker = self.ranker.read().unwrap().clone();
        // Day/week/month levels from the stored broker D1, never a day after
        // the signal bar (a catch-up run must not see the future). Stored
        // only: a strategy pass never waits on broker history.
        let daily = self
            .stored_bars(
                symbol,
                Timeframe::D1,
                DAILY_FOR_LEVELS,
                Some(bar.time.saturating_add(1)),
            )
            .unwrap_or_default();
        let markup = markup::compute(symbol, tf.name(), &bars, &spec, &settings.markup, &ranker)
            .with_periods(&daily);
        let offset = snap.server_utc_offset_seconds.unwrap_or(0);
        let deals = self.today_deals(offset).await;
        let _ = self.evaluate_daily_target(&snap).await;
        let daily_rule = self.settings().daily_target;
        let after_target = self.after_target();
        // Markup of other bars (earlier windows for `also`, higher timeframes
        // for confirmations), with the same settings and levels.
        let markup_at = |w: &[Bar]| {
            markup::compute(symbol, tf.name(), w, &spec, &settings.markup, &ranker).with_periods(
                markup::periods::daily_until(&daily, w.last().map(|b| b.time).unwrap_or(0)),
            )
        };
        // Pre-fetch closed bars for any correlated peer symbols referenced by Entry::Smt.
        let mut peer_bar_cache: std::collections::HashMap<String, Vec<Bar>> =
            std::collections::HashMap::new();
        for st in &candidates {
            for e in std::iter::once(&st.entry).chain(st.also.iter()) {
                if let rules::strategy::Entry::Smt { peer, .. } = e {
                    let key = peer.trim().to_uppercase();
                    if key.is_empty() || peer_bar_cache.contains_key(&key) {
                        continue;
                    }
                    // Match exact or broker-suffixed symbol in snapshot specs (e.g. USDJPY -> USDJPY.a).
                    let broker_peer = snap
                        .specs
                        .keys()
                        .find(|s| s.eq_ignore_ascii_case(&key))
                        .or_else(|| {
                            snap.specs
                                .keys()
                                .find(|s| s.to_uppercase().starts_with(&key))
                        })
                        .cloned()
                        .unwrap_or_else(|| peer.trim().to_string());
                    if let Ok(pb) = self
                        .get_bars(&broker_peer, tf, wanted, Some(bar.time.saturating_add(1)))
                        .await
                    {
                        let closed_peer = crate::execution::closed_window(pb, bar);
                        if !closed_peer.is_empty() {
                            peer_bar_cache.insert(key, closed_peer);
                        }
                    }
                }
            }
        }
        let peer_lookup = |p: &str| -> Option<&[Bar]> {
            peer_bar_cache
                .get(&p.trim().to_uppercase())
                .map(|v| v.as_slice())
        };
        for st in candidates {
            let gap_blocks = history_gap && std::iter::once(&st.entry).chain(st.also.iter())
                .any(|e| matches!(e, rules::strategy::Entry::H1Breakout { model } if model.continuous));
            if gap_blocks {
                self.rule_state
                    .lock()
                    .unwrap()
                    .strategy_blocked
                    .insert(st.id.clone(), "HistoryGap".into());
                continue;
            }
            let missing_peer = std::iter::once(&st.entry)
                .chain(st.also.iter())
                .any(|e| matches!(e, rules::strategy::Entry::Smt { peer, .. } if peer_lookup(peer).is_none()));
            if missing_peer {
                self.rule_state
                    .lock()
                    .unwrap()
                    .strategy_blocked
                    .insert(st.id.clone(), "WaitingForPeerBars".into());
                continue;
            }
            // Triggers, `also`/`combine` and confirmations, as the replays
            // decide them; the H1 breakout's H4 is on the broker's clock.
            // An order-flow check reads the live exchange delta here, never
            // the candle estimate, and waits until the live record covers it.
            let uses_flow = rules::live_flow::uses_flow(&st);
            if uses_flow && !self.live_flow_covers(&st, symbol, tf, bar) {
                self.rule_state
                    .lock()
                    .unwrap()
                    .strategy_blocked
                    .insert(st.id.clone(), rules::live_flow::WAITING_TEXT.into());
                continue;
            }
            if !rules::strategy::volatility_regime_ok(&st, &bars) {
                self.rule_state
                    .lock()
                    .unwrap()
                    .strategy_blocked
                    .insert(st.id.clone(), "VolatilityRegime".into());
                continue;
            }
            let live = |from: i64, to: i64| self.live_flow.delta(symbol, from, to, now_ms());
            let live_ref: rules::live_flow::LiveDelta = &live;
            let sig = rules::strategy::decide_live_with_peer(
                &st,
                &rules::strategy::Inputs {
                    bars: &bars,
                    markup: &markup,
                    spec: &spec,
                    server_offset: offset,
                    markup_at: &markup_at,
                },
                uses_flow.then_some(live_ref),
                Some(&peer_lookup),
            );
            let Some(sig) = sig else {
                self.rule_state
                    .lock()
                    .unwrap()
                    .strategy_blocked
                    .insert(st.id.clone(), "NoSignalOnClosedBar".into());
                continue;
            };
            let positions =
                match self
                    .ledger
                    .strategy_positions(snap.login, &snap.server, &snap.positions)
                {
                    Ok(positions) => positions,
                    Err(e) => {
                        self.emit(Event::Warning {
                            message: format!("strategy ownership unavailable: {e}"),
                        });
                        return;
                    }
                };
            let own = rules::strategy::own_positions(&st, &positions);
            let tag = st.tag();
            // By position (3.11): the closing deals hold the profit and do not carry the tag.
            let owned = match self.ledger.strategy_tickets(snap.login, &snap.server, &tag) {
                Ok(owned) => owned,
                Err(e) => {
                    self.emit(Event::Warning {
                        message: format!("strategy ownership unavailable: {e}"),
                    });
                    return;
                }
            };
            let realised_today = rules::strategy::realised(&st, &deals, &owned);
            let key = (st.id.clone(), symbol.to_string(), tf.name().to_string());
            let bars_since = self
                .rule_state
                .lock()
                .unwrap()
                .strategy_last_entry
                .get(&key)
                .map(|t| ((bar.time - t) / tf.seconds()).max(0) as u32);
            let (position_ceiling, auto_blocked) = {
                let s = self.settings.read().unwrap();
                let ceiling = s
                    .risk_override
                    .enabled
                    .then(|| s.risk_override.positions_for(st.max_positions));
                // The admission gate: refuse automatic entries from a strategy
                // that has not proven itself out of sample.
                let admission =
                    crate::research::evidence::admits(st.evidence.as_ref(), &s.admission, now_ms());
                if let Some(why) = admission.reason() {
                    tracing::warn!(target: "talyon_core::engine", "strategy {} not auto-armed: {why}", st.id);
                }
                // An alert places nothing by itself: the gate does not apply.
                (
                    ceiling,
                    !admission.is_admitted() && st.mode() == rules::strategy::RunMode::Auto,
                )
            };
            // A session copy shares its limit with its sibling copies (B2):
            // their positions on this market count as its own.
            let open_positions = if st.split_from.is_empty() {
                own.iter().filter(|p| p.symbol == symbol).count()
            } else {
                let all = self.settings.read().unwrap().strategies.clone();
                all.iter()
                    .filter(|o| o.id == st.id || o.split_from == st.split_from)
                    .map(|o| {
                        rules::strategy::own_positions(o, &positions)
                            .iter()
                            .filter(|p| p.symbol == symbol)
                            .count()
                    })
                    .sum()
            } as u32;
            let guards = rules::strategy::Guards {
                server_seconds: bar.time + offset, // Counted per market: a strategy on gold and the Nasdaq holds its limit on each.
                open_positions,
                bars_since_entry: bars_since,
                realised_today,
                equity: snap.equity,
                after_target,
                reduced_risk_pct: daily_rule.reduced_risk_pct,
                minimum_overrisk: crate::deterministic::small_account_for(&st, &snap),
                position_ceiling,
                auto_blocked,
                quote: snap.quotes.get(symbol).map(|q| (q.bid, q.ask)),
                utc_seconds: Some(bar.time),
                ..Default::default()
            };
            // The entry guards, read only when the strategy turns them on.
            let guards = rules::strategy::Guards {
                spread_now: (st.spread_guard_k > 0.0)
                    .then(|| snap.quotes.get(symbol).map(|q| q.ask - q.bid))
                    .flatten(),
                spread_median: if st.spread_guard_k > 0.0 {
                    let q_time = snap
                        .quotes
                        .get(symbol)
                        .map(|q| q.time_ms.div_euclid(1000))
                        .unwrap_or(now_ms() / 1000);
                    self.rule_state
                        .lock()
                        .unwrap()
                        .spread_profiles
                        .get(symbol)
                        .and_then(|p| p.median(q_time))
                } else {
                    None
                },
                reopen: if st.open_guard_minutes > 0 || st.gap_guard_atr > 0.0 {
                    rules::entry_guards::last_reopen(&bars, tf.seconds(), 7 * 86_400)
                } else {
                    None
                },
                realised_vol: if st.vol_target_pct > 0.0 || st.tick_vol_guard_k > 0.0 {
                    rules::entry_guards::realised_vol(&bars, 100)
                } else {
                    None
                },
                vol_forecast: if st.vol_target_pct > 0.0 {
                    rules::vol_model::forecast_vol_v2(symbol, tf.seconds(), &bars)
                } else {
                    None
                },
                tick_vol: if st.vol_target_pct > 0.0 || st.tick_vol_guard_k > 0.0 {
                    self.tick_window.lock().unwrap().vol(symbol)
                } else {
                    None
                },
                ..guards
            };
            // Drawdown-scaled risk throttle: match backtest simulator parity when configured.
            let eff_st = if st.drawdown_throttle_r > 0.0 && snap.equity > 0.0 && st.risk_pct > 0.0 {
                let pnls = rules::strategy::closed_position_pnls(&st, &deals);
                let unit_risk = snap.equity * (st.risk_pct / 100.0);
                let dd_r = rules::strategy::rolling_drawdown_r_from_pnls(&pnls, unit_risk);
                let throttled = rules::correlated_risk::drawdown_throttled_risk(
                    st.risk_pct,
                    dd_r,
                    st.drawdown_throttle_r,
                    st.drawdown_throttle_mult,
                );
                let mut cloned = st.clone();
                cloned.risk_pct = throttled;
                std::borrow::Cow::Owned(cloned)
            } else {
                std::borrow::Cow::Borrowed(&st)
            };
            let planned = rules::strategy::plan_markup(
                &eff_st, &sig, bar, &spec, markup.atr, &guards, &markup,
            );
            if planned.is_ok() && st.exits.is_some() {
                // The exit plan trails by the ATR this trade was planned with.
                self.rule_state
                    .lock()
                    .unwrap()
                    .strategy_plan_atr
                    .insert((st.tag(), symbol.to_string()), markup.atr);
            }
            match planned {
                Ok(cmd) if st.mode() == rules::strategy::RunMode::Alert => {
                    let id = format!("st:{}:{}:{}:{}", st.id, symbol, tf.name(), bar.time);
                    self.raise_strategy_alert(&st, id, cmd, &snap, bar.time + 2 * tf.seconds());
                    self.rule_state
                        .lock()
                        .unwrap()
                        .strategy_blocked
                        .remove(&st.id);
                }
                Ok(cmd) => {
                    // Drift monitor: live results below the backtest's band
                    // step the strategy down to Alert, with the reason.
                    if let Some(reason) = self.drift_pause_reason(&st) {
                        let mut next_settings = self.settings();
                        if let Some(target_st) =
                            next_settings.strategies.iter_mut().find(|x| x.id == st.id)
                        {
                            target_st.alert = true;
                        }
                        let _ = self.update_settings(next_settings);
                        let alert_id =
                            format!("st:{}:{}:{}:{}", st.id, symbol, tf.name(), bar.time);
                        self.raise_strategy_alert(
                            &st,
                            alert_id,
                            cmd,
                            &snap,
                            bar.time + 2 * tf.seconds(),
                        );
                        self.rule_state
                            .lock()
                            .unwrap()
                            .strategy_blocked
                            .insert(st.id.clone(), reason.clone());
                        self.emit(Event::Warning {
                            message: format!("{}: {}", st.name, reason),
                        });
                        continue;
                    }
                    // Auto-Pause Regime Guard: step down Auto → Alert if recent live losses
                    // breach this strategy's consecutive-loss or rolling-R drawdown limit.
                    if st.auto_pause_losses > 0 || st.auto_pause_drawdown_r > 0.0 {
                        let pnls = rules::strategy::closed_position_pnls(&st, &deals);
                        let unit_risk = if snap.equity > 0.0 && st.risk_pct > 0.0 {
                            snap.equity * (st.risk_pct / 100.0)
                        } else {
                            0.0
                        };
                        let health = rules::regime_guard::evaluate(
                            &pnls,
                            unit_risk,
                            st.auto_pause_losses,
                            st.auto_pause_drawdown_r,
                        );
                        if health.status == "paused" {
                            let reason = health
                                .reason
                                .unwrap_or_else(|| "Auto-paused by regime guard".into());
                            let mut next_settings = self.settings();
                            if let Some(target_st) =
                                next_settings.strategies.iter_mut().find(|x| x.id == st.id)
                            {
                                target_st.alert = true;
                            }
                            let _ = self.update_settings(next_settings);
                            let alert_id =
                                format!("st:{}:{}:{}:{}", st.id, symbol, tf.name(), bar.time);
                            self.raise_strategy_alert(
                                &st,
                                alert_id,
                                cmd,
                                &snap,
                                bar.time + 2 * tf.seconds(),
                            );
                            self.rule_state
                                .lock()
                                .unwrap()
                                .strategy_blocked
                                .insert(st.id.clone(), reason.clone());
                            self.emit(Event::Warning {
                                message: format!("{} {}", st.name, reason),
                            });
                            continue;
                        }
                    }
                    let id = format!("st:{}:{}:{}:{}", st.id, symbol, tf.name(), bar.time);
                    let result = self
                        .mutate_inner(
                            MutateRequest {
                                client_mutation_id: id,
                                command: cmd,
                                risk_cash: None,
                            },
                            true,
                            false,
                        )
                        .await;
                    match result {
                        Ok(r) if r.ok => {
                            let mut state = self.rule_state.lock().unwrap();
                            state.strategy_last_entry.insert(key, bar.time);
                            state.strategy_blocked.remove(&st.id);
                        }
                        Ok(r) => {
                            self.rule_state
                                .lock()
                                .unwrap()
                                .strategy_blocked
                                .insert(st.id.clone(), r.error);
                        }
                        Err(e) => {
                            self.rule_state
                                .lock()
                                .unwrap()
                                .strategy_blocked
                                .insert(st.id.clone(), e.to_string());
                        }
                    }
                }
                Err(blocked) => {
                    self.rule_state
                        .lock()
                        .unwrap()
                        .strategy_blocked
                        .insert(st.id.clone(), format!("{blocked:?}"));
                    self.emit(Event::Warning {
                        message: format!(
                            "{} skipped {symbol}: {}",
                            st.name,
                            blocked.words_in(&st, &guards, &snap.currency)
                        ),
                    });
                }
            }
        }
    }

    /// Keep an Alert-mode setup and tell the phone. `expires_server_s` is
    /// on the broker's clock; it becomes this clock's milliseconds.
    fn raise_strategy_alert(
        &self,
        st: &rules::strategy::Strategy,
        id: String,
        cmd: BrokerCommand,
        snap: &AccountSnapshot,
        expires_server_s: i64,
    ) {
        let BrokerCommand::Market {
            symbol,
            side,
            volume,
            sl,
            tp,
            ..
        } = &cmd
        else {
            return;
        };
        let price = snap
            .quotes
            .get(symbol)
            .map(|q| if *side == Side::Buy { q.ask } else { q.bid })
            .unwrap_or(0.0);
        let now = now_ms();
        let offset = snap.server_utc_offset_seconds.unwrap_or(0);
        let expires_ms = ((expires_server_s - offset) * 1000).max(now + 60_000);
        let alert = rules::strategy::StrategyAlert {
            id: id.clone(),
            strategy_id: st.id.clone(),
            name: st.name.clone(),
            symbol: symbol.clone(),
            side: *side,
            volume: *volume,
            price,
            sl: *sl,
            tp: *tp,
            at_ms: now,
            expires_ms,
            command: cmd.clone(),
            decided: None,
        };
        {
            let mut state = self.rule_state.lock().unwrap();
            if state.strategy_alerts.iter().any(|a| a.id == id) {
                return;
            }
            state
                .strategy_alerts
                .retain(|a| a.expires_ms > now - 24 * 3_600_000);
            state.strategy_alerts.push(alert);
            let n = state.strategy_alerts.len();
            if n > 50 {
                state.strategy_alerts.drain(..n - 50);
            }
        }
        self.save_strategy_alerts();
        let way = if *side == Side::Buy {
            "\u{25B2} Buy"
        } else {
            "\u{25BC} Sell"
        };
        let title = format!("{} \u{00B7} {way} {symbol}", st.name);
        let body = format!(
            "{way} {volume} lots at about {price}, stop {sl}, target {tp}. Nothing was placed: tap Place this trade to place it."
        );
        self.emit(Event::StrategyAlert {
            id,
            strategy: st.name.clone(),
            symbol: symbol.clone(),
            side: *side,
            volume: *volume,
            price,
            sl: *sl,
            tp: *tp,
            expires_ms,
            title,
            body,
        });
    }

    /// How near each watched strategy is to its setup, for the strategy
    /// watch widget: setups first, then nearest first. Stored bars only, so
    /// it never waits on the broker; it places nothing.
    pub fn strategy_watch(&self) -> Vec<rules::watch::WatchRow> {
        let settings = self.settings();
        let snap = self.snapshot();
        let armed = self.armed();
        let alerts = self.rule_state.lock().unwrap().strategy_alerts.clone();
        let now = now_ms();
        let mut rows = Vec::new();
        for st in settings
            .strategies
            .iter()
            .filter(|s| s.mode() != rules::strategy::RunMode::Off)
        {
            let Some(tf) = Timeframe::parse(&st.timeframe) else {
                continue;
            };
            // A strategy on every market is shown on the markets the engine is quoting, a few at most.
            let symbols: Vec<String> = if st.symbols.is_empty() {
                let mut quoted: Vec<String> = snap
                    .as_ref()
                    .map(|s| {
                        s.quotes
                            .keys()
                            .filter(|sym| !settings.is_watch_only(sym))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                quoted.sort();
                quoted.truncate(4);
                quoted
            } else {
                st.symbols.clone()
            };
            for symbol in &symbols {
                let bars = self
                    .stored_bars(symbol, tf, rules::watch::WATCH_BARS, None)
                    .unwrap_or_default();
                let daily = self
                    .stored_bars(symbol, Timeframe::D1, DAILY_FOR_LEVELS, None)
                    .unwrap_or_default();
                let price = snap
                    .as_ref()
                    .and_then(|s| s.quotes.get(symbol))
                    .map(|q| (q.bid + q.ask) / 2.0);
                let digits = snap
                    .as_ref()
                    .and_then(|s| s.specs.get(symbol))
                    .map(|s| s.digits)
                    .unwrap_or(2);
                rows.push(rules::watch::row(&rules::watch::WatchInput {
                    strategy: st,
                    symbol,
                    bars: &bars,
                    daily: &daily,
                    price,
                    digits,
                    armed,
                    alerts: &alerts,
                    now_ms: now,
                }));
            }
        }
        rules::watch::sort(&mut rows);
        rows
    }

    /// Alert-mode setups, newest first.
    pub fn strategy_alerts(&self) -> Vec<rules::strategy::StrategyAlert> {
        let mut v = self.rule_state.lock().unwrap().strategy_alerts.clone();
        v.reverse();
        v
    }

    pub fn dismiss_strategy_alert(&self, id: &str) -> bool {
        let found = {
            let mut state = self.rule_state.lock().unwrap();
            match state
                .strategy_alerts
                .iter_mut()
                .find(|a| a.id == id && a.decided.is_none())
            {
                Some(a) => {
                    a.decided = Some("dismissed".into());
                    true
                }
                None => false,
            }
        };
        if found {
            self.save_strategy_alerts();
        }
        found
    }

    /// Place an Alert-mode setup the owner tapped. The stop and target keep
    /// their distances from the live price (it moved since the alert), and
    /// the mutation id is the alert's: a second tap, or a retry after no
    /// answer, replays the first send and never places twice.
    pub async fn place_strategy_alert(&self, id: &str) -> Result<BrokerResult, EngineError> {
        let alert = self
            .rule_state
            .lock()
            .unwrap()
            .strategy_alerts
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid("no such strategy alert".into()))?;
        match alert.decided.as_deref() {
            Some("dismissed") => {
                return Err(EngineError::Invalid("strategy_alert_dismissed".into()));
            }
            // Already sent: the ledger replays its answer under the same id.
            Some(_) => {
                return self
                    .mutate_inner(
                        MutateRequest {
                            client_mutation_id: alert.id.clone(),
                            command: alert.command.clone(),
                            risk_cash: None,
                        },
                        true,
                        false,
                    )
                    .await;
            }
            None => {}
        }
        if now_ms() > alert.expires_ms {
            return Err(EngineError::Invalid(
                "strategy_alert_expired: the setup's candle has passed".into(),
            ));
        }
        if !self.armed() {
            return Err(EngineError::NotArmed);
        }
        let snap = self.snapshot().ok_or(EngineError::Stale(-1))?;
        let command = match (
            &alert.command,
            snap.quotes.get(&alert.symbol),
            snap.specs.get(&alert.symbol),
        ) {
            (
                BrokerCommand::Market {
                    symbol,
                    side,
                    volume,
                    sl,
                    tp,
                    comment,
                },
                Some(q),
                Some(spec),
            ) if alert.price > 0.0 && spec.tick_size > 0.0 => {
                let live = if *side == Side::Buy { q.ask } else { q.bid };
                let shift = if live > 0.0 { live - alert.price } else { 0.0 };
                let moved = |p: f64| {
                    if p > 0.0 {
                        spec.round_price(((p + shift) / spec.tick_size).round() * spec.tick_size)
                    } else {
                        p
                    }
                };
                BrokerCommand::Market {
                    symbol: symbol.clone(),
                    side: *side,
                    volume: *volume,
                    sl: moved(*sl),
                    tp: moved(*tp),
                    comment: comment.clone(),
                }
            }
            (cmd, _, _) => cmd.clone(),
        };
        let result = self
            .mutate_inner(
                MutateRequest {
                    client_mutation_id: alert.id.clone(),
                    command: command.clone(),
                    risk_cash: None,
                },
                true,
                false,
            )
            .await;
        let decided = match &result {
            Ok(r) if r.ok => Some(format!(
                "placed{}",
                r.position
                    .or(r.order)
                    .map(|t| format!(" #{t}"))
                    .unwrap_or_default()
            )),
            Ok(r) => Some(format!(
                "refused: {}",
                crate::signals::words::reason(&r.error)
            )),
            // Refused before sending: it can be placed once that is fixed.
            Err(
                EngineError::NotArmed
                | EngineError::Stale(_)
                | EngineError::StaleQuote(_)
                | EngineError::LeaseHeldBy(_)
                | EngineError::RiskCap,
            ) => None,
            Err(e) => Some(format!("not confirmed: {e}")),
        };
        if let Some(d) = decided {
            let mut state = self.rule_state.lock().unwrap();
            if let Some(a) = state.strategy_alerts.iter_mut().find(|a| a.id == id) {
                a.decided = Some(d);
                a.command = command;
            }
            if matches!(&result, Ok(r) if r.ok) {
                let tf = alert.id.rsplit(':').nth(1).unwrap_or("").to_string();
                let bar: i64 = alert
                    .id
                    .rsplit(':')
                    .next()
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0);
                state
                    .strategy_last_entry
                    .insert((alert.strategy_id.clone(), alert.symbol.clone(), tf), bar);
            }
            drop(state);
            self.save_strategy_alerts();
        }
        result
    }

    /// A live order-flow report from the host (the phone polls the hub).
    /// Notices of strategies switched off for a stopped feed say they can be
    /// switched on again once it is back; nothing switches itself on.
    pub fn accept_live_flow(&self, report: &rules::live_flow::Report) {
        let now = now_ms();
        self.live_flow.accept(report, now);
        let back = self.live_flow.refresh_back(now);
        if !back.is_empty() {
            self.save_flow_notices();
            for n in back {
                self.emit(Event::Warning { message: n.text });
            }
        }
    }

    /// The markets the host should fetch live order flow for: those of
    /// strategies with an order-flow check that are on, or off with a notice.
    pub fn live_flow_wanted(&self) -> Vec<String> {
        let notices = self.live_flow.notices();
        let mut out: Vec<String> = self
            .settings()
            .strategies
            .iter()
            .filter(|st| {
                rules::live_flow::uses_flow(st) && (st.enabled || notices.contains_key(&st.id))
            })
            .flat_map(|st| {
                st.symbols
                    .iter()
                    .filter(|s| rules::live_flow::has_live_feed(s))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn save_flow_notices(&self) {
        let _ = self.ledger.kv_set(
            rules::live_flow::NOTICES_KEY,
            &self.live_flow.notices_json(),
        );
    }

    /// Whether the live record covers this strategy's order-flow checks for
    /// the candle that just closed.
    fn live_flow_covers(
        &self,
        st: &rules::strategy::Strategy,
        symbol: &str,
        tf: Timeframe,
        bar: &Bar,
    ) -> bool {
        let now = now_ms();
        rules::live_flow::flow_checks(st).iter().all(|n| {
            let from = bar.time - (*n as i64 - 1) * tf.seconds();
            self.live_flow
                .delta(symbol, from, bar.time + tf.seconds(), now)
                .is_some()
        })
    }

    /// Switches off every running strategy with an order-flow check (on this
    /// market and timeframe, when given) whose live order flow has stopped,
    /// with a notice saying why. It stays off until the owner switches it on.
    pub fn switch_off_without_live_flow(&self, only: Option<(&str, Timeframe)>) {
        let now = now_ms();
        let mut s = self.settings();
        let mut off = Vec::new();
        for st in s
            .strategies
            .iter_mut()
            .filter(|st| st.enabled && rules::live_flow::uses_flow(st))
        {
            if let Some((sym, tf)) = only {
                if !st.trades(sym) || !st.timeframe.eq_ignore_ascii_case(tf.name()) {
                    continue;
                }
            }
            let sym = only
                .map(|(s, _)| s.to_string())
                .or_else(|| st.symbols.first().cloned())
                .unwrap_or_default();
            let rules::live_flow::Status::Down(reason) = self.live_flow.status(&sym, now) else {
                continue;
            };
            st.set_mode(rules::strategy::RunMode::Off);
            let name = if st.name.trim().is_empty() {
                st.id.clone()
            } else {
                st.name.trim().to_string()
            };
            let text = rules::live_flow::switched_off_text(&name, &reason);
            off.push((
                st.id.clone(),
                rules::live_flow::Notice {
                    name,
                    symbol: sym,
                    text,
                    kind: "off".into(),
                },
            ));
        }
        if off.is_empty() {
            return;
        }
        if let Err(e) = self.update_settings(s) {
            tracing::warn!(target: "talyon_core::engine", "could not switch off order-flow strategies: {e:?}");
            return;
        }
        for (id, n) in off {
            tracing::warn!(target: "talyon_core::engine", "strategy {id} switched off: no live order flow");
            self.emit(Event::Warning {
                message: n.text.clone(),
            });
            self.live_flow.set_notice(&id, n);
        }
        self.save_flow_notices();
    }

    /// The stored drift readings for the active account (empty when none).
    fn drift_verdicts(&self) -> Vec<rules::drift::DriftVerdict> {
        let login = self.snapshot().map(|s| s.login);
        self.ledger
            .kv_get(DRIFT_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<DriftReadings>(&raw).ok())
            .filter(|k| Some(k.login) == login)
            .map(|k| k.verdicts)
            .unwrap_or_default()
    }

    /// Why the drift monitor pauses `st`, when it is on and the strategy's
    /// live record is below its backtest's band.
    fn drift_pause_reason(&self, st: &rules::strategy::Strategy) -> Option<String> {
        if !self.settings.read().unwrap().drift_monitor.enabled {
            return None;
        }
        self.drift_verdicts()
            .into_iter()
            .find(|v| v.strategy_id == st.id && v.outside)
            .map(|v| format!("{} Switched to Alert: trades now wait for you.", v.words))
    }

    pub async fn strategy_stats(&self, days: i64) -> Vec<rules::strategy::StrategyStats> {
        let settings = self.settings();
        if settings.strategies.is_empty() {
            return Vec::new();
        }
        let snap = self.snapshot();
        let offset = snap
            .as_ref()
            .and_then(|s| s.server_utc_offset_seconds)
            .unwrap_or(0);
        let now = now_ms() / 1000;
        let server_now = now + offset;
        let midnight = server_now - server_now.rem_euclid(86_400) - offset;
        let deals = self
            .transport
            .deals(now - days.max(1) * 86_400, now + 60)
            .await
            .unwrap_or_default();
        let positions = match snap {
            Some(ref s) => match self
                .ledger
                .strategy_positions(s.login, &s.server, &s.positions)
            {
                Ok(positions) => positions,
                Err(e) => {
                    self.emit(Event::Warning {
                        message: format!("strategy ownership unavailable: {e}"),
                    });
                    return Vec::new();
                }
            },
            None => Vec::new(),
        };
        let blocked = self.rule_state.lock().unwrap().strategy_blocked.clone();
        let notices = self.live_flow.notices();
        let equity = snap.as_ref().map(|s| s.equity).unwrap_or(0.0);
        let now = now_ms();
        let drift = self.drift_verdicts();
        settings
            .strategies
            .iter()
            .map(|st| {
                let mut s = rules::strategy::stats(st, &deals, &positions, midnight);
                s.drift = drift.iter().find(|v| v.strategy_id == st.id).cloned();
                s.blocked = blocked.get(&st.id).cloned();
                s.notice = notices.get(&st.id).map(|n| n.text.clone());
                if st.auto_pause_losses > 0 || st.auto_pause_drawdown_r > 0.0 {
                    let pnls = rules::strategy::closed_position_pnls(st, &deals);
                    let unit_risk = if equity > 0.0 && st.risk_pct > 0.0 {
                        equity * (st.risk_pct / 100.0)
                    } else {
                        0.0
                    };
                    s.health = Some(rules::regime_guard::evaluate(
                        &pnls,
                        unit_risk,
                        st.auto_pause_losses,
                        st.auto_pause_drawdown_r,
                    ));
                }
                if rules::live_flow::uses_flow(st) {
                    let sym = st.symbols.first().map(String::as_str).unwrap_or("");
                    s.live_flow = Some(
                        match self.live_flow.status(sym, now) {
                            rules::live_flow::Status::Live => "live",
                            rules::live_flow::Status::Starting => "starting",
                            rules::live_flow::Status::Down(_) => "down",
                        }
                        .into(),
                    );
                }
                s
            })
            .collect()
    }

    pub async fn backtest(
        &self,
        id: &str,
        symbol: &str,
        bars_wanted: usize,
    ) -> Result<rules::strategy::Backtest, EngineError> {
        self.backtest_costed(id, symbol, bars_wanted, None, Default::default())
            .await
    }

    /// [`Self::backtest`] with the market's commission and swap replaced by `costs`.
    pub async fn backtest_costed(
        &self,
        id: &str,
        symbol: &str,
        bars_wanted: usize,
        costs: Option<rules::backtest_costs::Costs>,
        money: rules::backtest_money::MoneySettings,
    ) -> Result<rules::strategy::Backtest, EngineError> {
        let settings = self.settings();
        let st = settings
            .strategies
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid(format!("no strategy {id}")))?;
        self.backtest_strategy_costed(&st, symbol, bars_wanted, costs, money)
            .await
    }

    /// Whether the settings would accept `st` (added, or replacing the one
    /// with its id): the same check a save runs, without saving.
    pub fn check_strategy(&self, st: &rules::strategy::Strategy) -> Result<(), String> {
        let mut s = self.settings();
        let mut st = st.clone();
        if st.id.trim().is_empty() {
            st.id = "draft".into();
        }
        match s.strategies.iter_mut().find(|x| x.id == st.id) {
            Some(x) => *x = st,
            None => s.strategies.push(st),
        }
        s.validate()
    }

    /// The replay of a strategy that need not be saved: the builder tests a
    /// draft with this, so a test never touches the live settings.
    pub async fn backtest_strategy(
        &self,
        st: &rules::strategy::Strategy,
        symbol: &str,
        bars_wanted: usize,
    ) -> Result<rules::strategy::Backtest, EngineError> {
        self.backtest_strategy_costed(st, symbol, bars_wanted, None, Default::default())
            .await
    }

    /// [`Self::backtest_strategy`] with the market's commission and swap
    /// replaced by `costs` (`None`: the market's defaults).
    pub async fn backtest_strategy_costed(
        &self,
        st: &rules::strategy::Strategy,
        symbol: &str,
        bars_wanted: usize,
        costs: Option<rules::backtest_costs::Costs>,
        money: rules::backtest_money::MoneySettings,
    ) -> Result<rules::strategy::Backtest, EngineError> {
        let mut out = self
            .replay_many_with(
                std::slice::from_ref(st),
                symbol,
                bars_wanted,
                costs,
                true,
                money,
            )
            .await?;
        let mut b = out.remove(0);
        // B7: the trade list through the walk-forward split, the deflated
        // Sharpe and Monte Carlo (nothing written to the strategy's evidence).
        b.robustness = rules::backtest_robust::robustness(
            &b.sample,
            b.from,
            b.to,
            money.start_balance,
            st.risk_pct,
            1,
            0.0,
            now_ms(),
        );
        Ok(b)
    }

    /// The M1 candles from `from` to `to` for a replay's minute path: the
    /// stored ones, with the missing ends asked of the broker (one request
    /// each, capped in time, and no lock held while it runs: history can take
    /// 12-30 s). `Err` says why there are none, in words for the result.
    async fn minute_path(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<Bar>, String> {
        if to <= from {
            return Err("No candles to walk.".into());
        }
        if (to - from) / 60 > MINUTE_PATH_MAX as i64 {
            return Err(format!(
                "The tested span is longer than {} minutes, so it was read as whole candles.",
                MINUTE_PATH_MAX
            ));
        }
        let stored = |s: &Self| {
            s.bars
                .range(symbol, Timeframe::M1, from, to, MINUTE_PATH_MAX)
                .unwrap_or_default()
        };
        let mut have = stored(self);
        if self.transport.capabilities().history {
            // The ends missing from the store, each more than an hour long.
            let mut gaps = Vec::new();
            match (have.first().map(|b| b.time), have.last().map(|b| b.time)) {
                (Some(first), Some(last)) => {
                    if first - from > 3600 {
                        gaps.push((from, first - 60));
                    }
                    if to - last > 3600 {
                        gaps.push((last + 60, to));
                    }
                }
                _ => gaps.push((from, to)),
            }
            let mut fetched_any = false;
            for (a, b) in gaps {
                match tokio::time::timeout(
                    Duration::from_secs(90),
                    self.transport.history(symbol, Timeframe::M1, a, b),
                )
                .await
                {
                    Ok(Ok(bars)) if !bars.is_empty() => {
                        let _ = self.bars.upsert(symbol, Timeframe::M1, &bars);
                        fetched_any = true;
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        tracing::info!(target: "talyon_core::backtest", "M1 history for {symbol} failed: {e}")
                    }
                    Err(_) => {
                        tracing::info!(target: "talyon_core::backtest", "M1 history for {symbol} timed out")
                    }
                }
            }
            if fetched_any {
                have = stored(self);
            }
        }
        if have.is_empty() {
            return Err("No M1 candles for this span, so it was read as whole candles.".into());
        }
        Ok(have)
    }

    /// Several strategies of one timeframe replayed on the same candles, the
    /// markup of each window computed once for all of them, after the
    /// market's default commission and swap (`backtest_costs::default_costs`).
    pub async fn replay_many(
        &self,
        sts: &[rules::strategy::Strategy],
        symbol: &str,
        bars_wanted: usize,
    ) -> Result<Vec<rules::strategy::Backtest>, EngineError> {
        self.replay_many_with(sts, symbol, bars_wanted, None, false, Default::default())
            .await
    }

    /// [`Self::replay_many`] with the commission and swap given, or the
    /// market's, and with `minute_path` the exits read from real ticks (the
    /// tick store, when one is set and holds days for the market) or else
    /// from M1 candles over the same span when they can be had
    /// (`Backtest::data_quality`). Every trade is listed.
    pub async fn replay_many_with(
        &self,
        sts: &[rules::strategy::Strategy],
        symbol: &str,
        bars_wanted: usize,
        costs: Option<rules::backtest_costs::Costs>,
        minute_path: bool,
        money: rules::backtest_money::MoneySettings,
    ) -> Result<Vec<rules::strategy::Backtest>, EngineError> {
        let inp = self
            .replay_inputs(sts, symbol, bars_wanted, minute_path)
            .await?;
        Ok(inp.run(sts.len() > 1, costs, money, |markup_at, opts| {
            sts.iter()
                .map(|st| {
                    let mut b = rules::strategy::backtest_with(
                        st,
                        &inp.symbol,
                        inp.tf.name(),
                        &inp.bars,
                        &inp.spec,
                        markup_at,
                        inp.offset,
                        inp.warmup,
                        opts,
                    );
                    inp.note(&mut b);
                    b
                })
                .collect()
        }))
    }

    /// A strategy and its session copies ("Split by session") replayed
    /// together on one account, never more than the original's
    /// `max_positions` open at once, with the same costs, money and detailed
    /// path as [`Self::backtest_strategy_costed`]. `id` may be the original
    /// or any copy; copies whose original is gone run on their own limit.
    pub async fn backtest_group(
        &self,
        id: &str,
        symbol: &str,
        bars_wanted: usize,
        costs: Option<rules::backtest_costs::Costs>,
        money: rules::backtest_money::MoneySettings,
    ) -> Result<rules::strategy::GroupBacktest, EngineError> {
        let settings = self.settings();
        let group: Vec<rules::strategy::Strategy> =
            rules::session_split::group_of(id, &settings.strategies)
                .into_iter()
                .cloned()
                .collect();
        if group.is_empty() {
            return Err(EngineError::Invalid(format!("no strategy {id}")));
        }
        // The original trades all day; with copies, the group is the copies.
        let lead = group[0].clone();
        let parts: Vec<rules::strategy::Strategy> = if group.len() > 1 && lead.split_from.is_empty()
        {
            group[1..].to_vec()
        } else {
            group
        };
        let inp = self
            .replay_inputs(&parts, symbol, bars_wanted, true)
            .await?;
        let start_balance = money.start_balance;
        let mut g = inp.run(true, costs, money, |markup_at, opts| {
            rules::strategy::backtest_group(
                &parts,
                lead.max_positions,
                &lead.session,
                &inp.symbol,
                inp.tf.name(),
                &inp.bars,
                &inp.spec,
                markup_at,
                inp.offset,
                inp.warmup,
                opts,
            )
        });
        inp.note(&mut g.combined);
        for p in g.parts.iter_mut() {
            inp.note(p);
        }
        g.combined.robustness = rules::backtest_robust::robustness(
            &g.combined.sample,
            g.combined.from,
            g.combined.to,
            start_balance,
            lead.risk_pct,
            1,
            0.0,
            now_ms(),
        );
        Ok(g)
    }

    /// Makes the session copies of strategy `id` (each off, listed under it)
    /// and saves them. Returns the copies and anything the owner should know.
    pub fn split_by_session(&self, id: &str) -> Result<rules::session_split::Split, EngineError> {
        let mut s = self.settings();
        let original = s
            .strategies
            .iter()
            .find(|x| x.id == id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid(format!("no strategy {id}")))?;
        let split =
            rules::session_split::split(&original, &s.strategies).map_err(EngineError::Invalid)?;
        s.strategies.extend(split.copies.iter().cloned());
        self.update_settings(s)?;
        Ok(split)
    }

    /// What a replay reads, fetched with nothing borrowed across the waits:
    /// the candles, the market, and for the detailed path the M1 candles and
    /// the tick store.
    async fn replay_inputs(
        &self,
        sts: &[rules::strategy::Strategy],
        symbol: &str,
        bars_wanted: usize,
        minute_path: bool,
    ) -> Result<ReplayInputs, EngineError> {
        let first = sts
            .first()
            .ok_or_else(|| EngineError::Invalid("no strategy to test".into()))?;
        for st in sts {
            if matches!(&st.entry, rules::strategy::Entry::Deterministic { .. }) {
                return Err(EngineError::Invalid("deterministic strategies require bid/ask tick replay; use research/deterministic.py, not gross-R OHLC replay".into()));
            }
            if st.timeframe != first.timeframe {
                return Err(EngineError::Invalid(
                    "strategies tested together share a timeframe".into(),
                ));
            }
            st.validate_plan().map_err(EngineError::Invalid)?;
        }
        let settings = self.settings();
        let tf = Timeframe::parse(&first.timeframe)
            .ok_or_else(|| EngineError::Invalid("bad timeframe".into()))?;
        let symbol = if symbol.is_empty() {
            first
                .symbols
                .first()
                .cloned()
                .unwrap_or_else(|| settings.symbols.first().cloned().unwrap_or_default())
        } else {
            symbol.to_string()
        };
        let before = now_ms() / 1000 / tf.seconds() * tf.seconds();
        let wanted = bars_wanted.clamp(100, 5_000);
        let bars = match self.get_bars(&symbol, tf, wanted, Some(before)).await {
            Ok(bars) => bars,
            // The feed has no older candles right now. The ones already held are what
            // the first test on this market ran on, and its result says from when to
            // when. Not if they stop days ago, longer than a holiday weekend.
            Err(e) => {
                let held = self.bars.latest(&symbol, tf, wanted, Some(before))?;
                let recent = held
                    .last()
                    .is_some_and(|b| before - b.time <= 4 * 86_400 + tf.seconds());
                if held.len() < 200 || !recent {
                    return Err(e);
                }
                held
            }
        };
        let spec = self.spec_for(&symbol);
        let money_currency = {
            let snap = self.snapshot.read().unwrap();
            let snap = snap.as_ref();
            rules::backtest_money::money_currency(
                snap.map(|s| s.currency.as_str()),
                snap.is_some_and(|s| s.specs.contains_key(&symbol)),
            )
        };
        let cfg = settings.markup.clone();
        let ranker = self.ranker.read().unwrap().clone();
        let offset = self
            .snapshot()
            .and_then(|s| s.server_utc_offset_seconds)
            .unwrap_or(0);
        let warmup = (cfg.atr_period + cfg.swing_left + cfg.swing_right + 20).max(60);
        // The minute path covers the candles trades can be held over. Fetched
        // before the markup cache exists: nothing borrowed across the wait.
        let minutes = if !minute_path || tf == Timeframe::M1 || bars.len() <= warmup + 2 {
            Err(String::new())
        } else {
            self.minute_path(
                &symbol,
                bars[warmup].time,
                bars.last().map_or(0, |b| b.time + tf.seconds()),
            )
            .await
        };
        // Real ticks, on the detailed path only: the store set in the
        // settings, when it holds days for this market. No store, no change.
        let folder = settings.tick_store.trim();
        let (tick_store, tick_note) = if !minute_path || folder.is_empty() {
            (None, String::new())
        } else {
            let store = rules::ticks::TickStore::new(folder);
            if store.days(&symbol).is_empty() {
                (
                    None,
                    format!("No real ticks are kept for {symbol}, so ticks were not used."),
                )
            } else {
                (Some(store), String::new())
            }
        };
        Ok(ReplayInputs {
            symbol,
            tf,
            bars,
            spec,
            cfg,
            ranker,
            offset,
            warmup,
            minutes,
            tick_store,
            tick_note,
            money_currency,
        })
    }

    /// "Try a range of settings" (B7): every pair of `x` and `y` values
    /// replayed on the same candles as [`Self::backtest_strategy_costed`]
    /// reads them, as a grid with the chance its best cell is luck.
    pub async fn sweep(
        &self,
        st: &rules::strategy::Strategy,
        symbol: &str,
        bars_wanted: usize,
        x: rules::sweep::SweepAxis,
        y: rules::sweep::SweepAxis,
        costs: Option<rules::backtest_costs::Costs>,
        money: rules::backtest_money::MoneySettings,
    ) -> Result<rules::sweep::Sweep, EngineError> {
        rules::sweep::check_axes(&x, &y).map_err(EngineError::Invalid)?;
        let tried = rules::sweep::cells(st, &x, &y);
        let valid: Vec<rules::strategy::Strategy> = tried
            .iter()
            .filter_map(|t| t.as_ref().ok().cloned())
            .collect();
        let results = if valid.is_empty() {
            Vec::new()
        } else {
            self.replay_many_with(&valid, symbol, bars_wanted, costs, true, money)
                .await?
        };
        Ok(rules::sweep::summarise(x, y, &tried, results.into_iter()))
    }

    /// Variations of `st` (stop, target and the entry's main setting) replayed
    /// on the same candles. Each is chosen on the first half of the candles
    /// and judged on the second, so "best" means it held on candles it was
    /// not picked on.
    pub async fn optimise(
        &self,
        st: &rules::strategy::Strategy,
        symbol: &str,
        bars_wanted: usize,
    ) -> Result<rules::optimise::Optimised, EngineError> {
        st.validate_plan().map_err(EngineError::Invalid)?;
        let variants = rules::optimise::variants(st);
        let strategies: Vec<rules::strategy::Strategy> =
            variants.iter().map(|v| v.strategy.clone()).collect();
        let results = self.replay_many(&strategies, symbol, bars_wanted).await?;
        Ok(rules::optimise::rank(variants, results))
    }

    /// AI Multi-Candidate Strategy Discovery: builds diverse candidates for the
    /// user's goal, replays EVERY candidate on live broker history, checks
    /// first-half vs second-half out-of-sample durability, and returns ranked
    /// winners with equity curves. Shared by Android, Web, and Native Desktop.
    pub async fn discover_strategies(
        &self,
        req: &rules::ai_discover::DiscoverRequest,
        bars_wanted: usize,
    ) -> Result<rules::ai_discover::DiscoverResponse, EngineError> {
        let mut engine_label = "builtin".to_string();
        let primary = if !req.prompt.trim().is_empty() {
            let ai_resp =
                crate::ai_provider::generate_strategy_with_ai(&req.prompt, req.ai.as_ref()).await;
            engine_label = ai_resp.engine.clone();
            ai_resp.strategy.map(|s| (s, ai_resp.summary))
        } else {
            None
        };
        let built = rules::ai_discover::build_candidates(req, primary);
        if built.is_empty() {
            return Err(EngineError::Invalid(
                "no valid strategy candidates could be generated".into(),
            ));
        }
        let symbol = built[0]
            .3
            .symbols
            .first()
            .cloned()
            .unwrap_or_else(|| req.symbol.clone());
        let timeframe = built[0].3.timeframe.clone();
        let strategies: Vec<rules::strategy::Strategy> =
            built.iter().map(|(_, _, _, s)| s.clone()).collect();
        let results = self.replay_many(&strategies, &symbol, bars_wanted).await?;
        Ok(rules::ai_discover::rank_candidates(
            symbol,
            timeframe,
            engine_label,
            built,
            results,
        ))
    }

    async fn today_deals(&self, offset_seconds: i64) -> Vec<Deal> {
        let now = now_ms() / 1000;
        let server_now = now + offset_seconds;
        let midnight = server_now - server_now.rem_euclid(86_400) - offset_seconds;
        self.transport
            .deals(midnight, now + 60)
            .await
            .unwrap_or_default()
    }

    pub fn set_trailing(&self, ticket: i64, on: bool) {
        let mut st = self.rule_state.lock().unwrap();
        if on {
            st.trailing_off.remove(&ticket);
        } else {
            st.trailing_off.insert(ticket);
        }
    }
    pub fn trailing_off(&self) -> Vec<i64> {
        self.rule_state
            .lock()
            .unwrap()
            .trailing_off
            .iter()
            .copied()
            .collect()
    }

    pub async fn run(self: Arc<Self>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let _ = self.ledger.mark_inflight_uncertain(now_ms());
        // One slow or failed first attempt is not news: the session keeps
        // trying with its own backoff, and the snapshot loop below says so
        // in words only once the account has stayed out of reach a while.
        let first = self.refresh_snapshot().await;
        if let Err(e) = &first {
            tracing::info!(target: "talyon_core::engine", "first account read failed ({e}); still connecting");
        }
        if let Err(e) = self.reconcile_uncertain().await {
            // Without an account there is nothing to settle against yet; the
            // upkeep loop settles it once the account answers.
            if first.is_ok() {
                self.emit(Event::Warning {
                    message: format!("reconcile failed: {e}"),
                });
            } else {
                tracing::info!(target: "talyon_core::engine", "reconcile waits for the account: {e}");
            }
        }
        self.rearm_if_intended();
        // Legs a signal held back before a restart go now, if still wanted.
        self.resume_unsent().await;
        // History loads beside the loops, not before them: on the native
        // session each symbol and timeframe can take the broker 20 s, and a
        // fresh phone sat for minutes with no account, prices or arm.
        let warm_engine = self.clone();
        let warm_task = tokio::spawn(async move {
            let symbols = warm_engine.settings().symbols;
            warm_engine.warm(&symbols).await;
        });
        // Home's year line: rebuilt from broker history after the start-up
        // reads, then checked hourly (it is redone once a day).
        let day_engine = self.clone();
        let day_task = tokio::spawn(async move { day_engine.settle_loop().await });
        let year_engine = self.clone();
        let year_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(90)).await;
            loop {
                year_engine.refresh_year_closes().await;
                // A new engine has no peak to measure from until this has come.
                tokio::time::sleep(Duration::from_secs(if year_engine.peak_waits() {
                    60
                } else {
                    3_600
                }))
                .await;
            }
        });
        let snap_engine = self.clone();
        let snap_task = tokio::spawn(async move {
            let mut out_of_reach_since = std::time::Instant::now();
            // Asked several times a second, it would fill the log with one line.
            let mut last_said: Option<std::time::Instant> = None;
            loop {
                // The bridge answers one request at a time: polled every 200ms
                // its orders waited behind the polls and timed out (24 Sep).
                // Quotes arrive on their own stream; the account needs no more
                // than once a second.
                let floor = if snap_engine.transport.name() == "bridge" {
                    1_000
                } else {
                    50
                };
                let poll = snap_engine.settings.read().unwrap().poll_ms.max(floor);
                // Nothing open or pending and no command sent lately: no stop, target or exit
                // to watch, so the account is read once a second instead of five times
                // (entries come from ticks and candle closes, not from this loop).
                let quiet = now_ms() - snap_engine.sent_ms.load(Ordering::SeqCst) >= RECENT_SEND_MS;
                let idle = quiet
                    && snap_engine
                        .snapshot
                        .read()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|s| s.positions.is_empty() && s.orders.is_empty());
                let poll = if idle { poll.max(IDLE_POLL_MS) } else { poll };
                match snap_engine.refresh_snapshot().await {
                    Ok(()) => {
                        out_of_reach_since = std::time::Instant::now();
                        last_said = None;
                        snap_engine.recovered(
                            ACCOUNT_OUT_OF_REACH,
                            "Your broker account is connected again.",
                        );
                    }
                    Err(_) => {
                        if out_of_reach_since.elapsed() >= ACCOUNT_OUT_OF_REACH_AFTER
                            && last_said.is_none_or(|t| t.elapsed() >= ACCOUNT_OUT_OF_REACH_AFTER)
                        {
                            last_said = Some(std::time::Instant::now());
                            snap_engine.warn(ACCOUNT_OUT_OF_REACH);
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(poll)).await;
            }
        });
        let hb_engine = self.clone();
        let hb_task = tokio::spawn(async move {
            // First trim a minute after start, then daily.
            let mut since_prune = PRUNE_EVERY_MS - 60_000;
            // Only the lease and re-arming here: nothing that waits on the
            // broker. A deal request on the native session takes 20-30 s, and
            // awaited in this loop it let the 30 s lease lapse, so a phone
            // disarmed and re-armed every minute and refused trades in between
            // (28 Sep).
            loop {
                since_prune += HEARTBEAT_MS;
                if since_prune >= PRUNE_EVERY_MS {
                    since_prune = 0;
                    hb_engine.prune_history();
                }
                hb_engine.heartbeat();
                // Order-flow strategies go off as soon as the live feed stops,
                // not only at their next candle close.
                hb_engine.switch_off_without_live_flow(None);
                // If a lost lease or a transport blip disarmed us but the owner
                // never turned it off, keep trying to get back to armed.
                if !hb_engine.armed() {
                    hb_engine.rearm_if_intended();
                }
                tokio::time::sleep(Duration::from_millis(HEARTBEAT_MS)).await;
            }
        });
        // A send that came back in doubt is chased on its own at once and then
        // every 2 s. On 30 Sep a limit order's result came after the 30 s wait
        // and waited up to another 10 s for the regular pass below.
        let chase_engine = self.clone();
        let overdue = self.overdue_rx.lock().unwrap().take();
        let chase_task = tokio::spawn(async move {
            let Some(mut overdue) = overdue else { return };
            let mut chasing = tokio::task::JoinSet::new();
            while let Some(id) = overdue.recv().await {
                while chasing.try_join_next().is_some() {}
                let engine = chase_engine.clone();
                chasing.spawn(async move { engine.chase_uncertain(&id).await });
            }
        });
        let upkeep_engine = self.clone();
        let upkeep_task = tokio::spawn(async move {
            let mut tick = 0u64;
            loop {
                // Every 10 s while a send is in doubt, so the broker's answer
                // settles it within seconds of arriving; once a minute otherwise.
                tokio::time::sleep(Duration::from_millis(RECONCILE_FAST_MS)).await;
                tick += 1;
                let minute = tick % (RECONCILE_EVERY_MS / RECONCILE_FAST_MS) == 0;
                let pending = upkeep_engine
                    .ledger
                    .uncertain()
                    .map(|v| !v.is_empty())
                    .unwrap_or(false)
                    || upkeep_engine
                        .signals
                        .lock()
                        .unwrap()
                        .baskets
                        .iter()
                        .any(|b| b.unsent.is_some())
                    || upkeep_engine.rule_chain_close_waiting();
                if !pending && !minute {
                    continue;
                }
                // A send that timed out leaves an order whose fate we do not
                // know, and this used to be settled only at startup -- so a
                // timeout at eight in the morning stayed unsettled until the
                // next restart, while the trade it left at the broker ran
                // unmanaged. Whatever the broker did, we find out within the
                // minute now. It costs nothing when there is nothing pending.
                if let Err(e) = upkeep_engine.reconcile_uncertain().await {
                    tracing::warn!(target: "talyon_core::engine", "reconcile failed: {e}");
                }
                // A signal's legs held back behind a send in doubt: here, off
                // the tick path, since each can wait on a slow broker.
                upkeep_engine.resume_unsent().await;
                // Chained rules: a link about the day's result each minute, and any closes a link asked for.
                upkeep_engine.rule_chains_upkeep(minute).await;
                if !minute {
                    continue;
                }
                // Recompute which channels have earned auto on the same
                // cadence. A failure here never blocks trading -- the map
                // simply keeps its last verdicts (empty = all admitted).
                upkeep_engine.refresh_channel_standings().await;
                upkeep_engine.announce_news_releases();
                // The owner's holding rules: trades not to be held overnight or into the weekend.
                upkeep_engine.rule_close_holding().await;
            }
        });
        let tick_engine = self.clone();
        let tick_task = tokio::spawn(async move {
            let mut backoff = 1u64;
            let mut symbols_rx = tick_engine.symbols_tx.subscribe();
            loop {
                let symbols = symbols_rx.borrow_and_update().clone();
                match tick_engine.transport.ticks(&symbols).await {
                    Ok(mut stream) => {
                        backoff = 1;
                        tick_engine
                            .recovered("tick stream ended; reconnecting", "tick stream is back");
                        // A symbol added while running used to be saved but not
                        // streamed until a restart: the stream was opened on the
                        // old list. A change re-opens it on the new one.
                        let changed = loop {
                            tokio::select! {
                                tick = stream.next() => {
                                    let Some(tick) = tick else { break false };
                                    let closed = tick_engine.on_tick(tick.clone());
                                    tick_engine.run_rules(&tick).await;
                                    for (tf, bar, was_closed) in closed {
                                        // A bar seen only in part is no basis for a decision.
                                        if was_closed && !tick_engine.closed_was_partial(&tick.symbol, tf) {
                                            tick_engine.run_strategies(&tick.symbol, tf, &bar).await;
                                            tick_engine.run_ai_dynamic_exit(&tick.symbol, tf, &bar).await;
                                        }
                                    }
                                }
                                Ok(()) = symbols_rx.changed() => break true,
                            }
                        };
                        if changed {
                            let added: Vec<String> = symbols_rx
                                .borrow()
                                .iter()
                                .filter(|s| !symbols.contains(s))
                                .cloned()
                                .collect();
                            tracing::info!(target: "talyon_core::engine", "watched symbols changed; streaming {added:?} too");
                            let warm_engine = tick_engine.clone();
                            tokio::spawn(async move { warm_engine.warm(&added).await });
                            continue;
                        }
                        tick_engine.warn("tick stream ended; reconnecting");
                    }
                    Err(e) => tick_engine.warn(format!("tick stream unavailable: {e}")),
                }
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(30);
            }
        });
        let _ = shutdown.changed().await;
        warm_task.abort();
        year_task.abort();
        day_task.abort();
        snap_task.abort();
        hb_task.abort();
        upkeep_task.abort();
        tick_task.abort();
        chase_task.abort();
        if self.armed() {
            self.disarm("shutdown");
        }
    }
}

fn structure_labels(bars: &[Bar], m: &Markup, price: f64) -> Vec<crate::decision::ChartLabel> {
    use crate::decision::Seen;
    let structure = m.structure.last().map(|e| {
        let kind = match e.kind {
            crate::markup::StructureKind::Choch => "choch",
            crate::markup::StructureKind::Mss => "mss",
            crate::markup::StructureKind::Bos => "bos",
        };
        (kind, e.bullish, e.price)
    });
    let support = m
        .levels
        .iter()
        .filter(|l| l.kind == "support" && l.price <= price)
        .max_by(|a, b| a.price.total_cmp(&b.price))
        .map(|l| (l.price, l.touches));
    let resistance = m
        .levels
        .iter()
        .filter(|l| l.kind == "resistance" && l.price >= price)
        .min_by(|a, b| a.price.total_cmp(&b.price))
        .map(|l| (l.price, l.touches));
    let candles: Vec<crate::market_structure::Candle> = bars
        .iter()
        .rev()
        .take(400)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|b| crate::market_structure::Candle {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
        })
        .collect();
    let order_block = crate::market_structure::compute(
        &candles,
        &crate::market_structure::Config {
            order_blocks: true,
            ..crate::market_structure::Config::default()
        },
    )
    .ok()
    .and_then(|events| {
        events
            .iter()
            .rev()
            .find(|e| e.kind == crate::market_structure::Kind::OrderBlock)
            .map(|e| {
                (
                    e.direction == crate::market_structure::Direction::Bullish,
                    e.price.max(e.bottom),
                    e.price.min(e.bottom),
                )
            })
    });
    let fair_value_gap = m
        .gaps
        .iter()
        .min_by(|a, b| {
            let dist = |g: &crate::markup::gaps::FairValueGap| {
                if price >= g.lo && price <= g.hi {
                    0.0
                } else {
                    ((g.lo + g.hi) / 2.0 - price).abs()
                }
            };
            dist(a).total_cmp(&dist(b))
        })
        .map(|g| (g.bullish, g.inverted, g.lo, g.hi));
    let premium = m.fib.as_ref().map(|f| {
        if f.up {
            f.retraced < 0.5
        } else {
            f.retraced >= 0.5
        }
    });
    let pattern =
        crate::rules::double_pattern::seen(bars, 0.3 * m.atr.max(0.0), m.atr.max(0.0), 60, 3)
            .map(|s| if s.sell { "M" } else { "W" });
    let session = m
        .sessions
        .iter()
        .find(|s| !s.open && s.high > s.low)
        .map(|s| {
            if price > s.high {
                format!("Above the {} high", s.name)
            } else if price < s.low {
                format!("Below the {} low", s.name)
            } else {
                format!("Inside the {} range", s.name)
            }
        });
    crate::decision::structure_labels(&Seen {
        price,
        structure,
        support,
        resistance,
        order_block,
        fair_value_gap,
        premium,
        pattern,
        session,
    })
}

fn sweep_flag(bars: &[Bar], m: &Markup) -> i8 {
    let Some(last) = bars.last() else { return 0 };
    if bars.len() < 6 {
        return 0;
    }
    let recent = &bars[bars.len() - 3..];
    for low in [true, false] {
        let swept = m
            .swings
            .iter()
            .rev()
            .filter(|s| s.high != low && s.index + 3 < bars.len())
            .take(4)
            .any(|s| {
                let through = recent.iter().any(|b| {
                    if low {
                        b.low < s.price
                    } else {
                        b.high > s.price
                    }
                });
                let back = if low {
                    last.close > s.price
                } else {
                    last.close < s.price
                };
                let untouched = !bars[s.index + 1..bars.len() - 3].iter().any(|b| {
                    if low {
                        b.low < s.price
                    } else {
                        b.high > s.price
                    }
                });
                through && back && untouched
            });
        if swept {
            return if low { 1 } else { -1 };
        }
    }
    0
}

fn session_flag(bars: &[Bar], m: &Markup) -> i8 {
    let Some(last) = bars.last() else { return 0 };
    let Some(s) = m.sessions.iter().find(|s| !s.open && s.high > s.low) else {
        return 0;
    };
    if last.close > s.high {
        1
    } else if last.close < s.low {
        -1
    } else {
        0
    }
}

fn nearest_high_news(
    cal: Option<&crate::calendar::Calendar>,
    symbol: &str,
    now_secs: i64,
) -> (Option<String>, Option<i64>, bool) {
    let Some(cal) = cal else {
        return (None, None, false);
    };
    let currencies = crate::calendar::news_currencies(symbol);
    let mut best_high: Option<(i64, String)> = None;
    let mut best_any: Option<(i64, String, bool)> = None;
    for e in &cal.events {
        if let Some(list) = currencies.as_ref() {
            if !list.iter().any(|c| e.currency.eq_ignore_ascii_case(c)) {
                continue;
            }
        }
        let away = e.timestamp as i64 - now_secs;
        let high = e.importance.eq_ignore_ascii_case("high");
        if high
            && best_high
                .as_ref()
                .is_none_or(|(secs, _)| away.abs() < secs.abs())
        {
            best_high = Some((away, e.name.clone()));
        }
        if best_any
            .as_ref()
            .is_none_or(|(secs, _, _)| away.abs() < secs.abs())
        {
            best_any = Some((away, e.name.clone(), high));
        }
    }
    if let Some((secs, name)) = best_high {
        return (Some(name), Some(secs), true);
    }
    match best_any {
        Some((secs, name, high)) => (Some(name), Some(secs), high),
        None => (None, None, false),
    }
}

/// MT5 keeps this many characters of an order's comment.
const BROKER_COMMENT_MAX: usize = 31;

/// Add a strategy's name after its tag and hash: "st:s1f0c9#1a2b3c4d London gold".
/// Everything that recognises the trade reads the part before the name, so
/// the name is only for the person looking at the trade in MT5. It is cut to
/// the room left, and left off when fewer than three characters would fit.
fn name_comment(cmd: &mut BrokerCommand, name: &str) {
    let clean = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-')
        .collect::<String>();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if let BrokerCommand::Market { comment, .. } | BrokerCommand::Pending { comment, .. } = cmd {
        if !comment.starts_with("st:") || !comment.contains('#') {
            return;
        }
        let room = BROKER_COMMENT_MAX.saturating_sub(comment.len() + 1);
        let part: String = clean.chars().take(room).collect();
        let part = part.trim_end();
        if part.len() >= 3 {
            comment.push(' ');
            comment.push_str(part);
        }
    }
}

fn tag_comment(cmd: &mut BrokerCommand, id: &str) {
    let tag = short_id(id);
    match cmd {
        BrokerCommand::Market { comment, .. } | BrokerCommand::Pending { comment, .. } => {
            if comment.is_empty() {
                *comment = tag;
            } else if !comment.contains(&tag) {
                // Truncate the human label, never the reconciliation identifier.
                let room = 31usize.saturating_sub(tag.len() + 1);
                let mut label = String::new();
                for c in comment.chars() {
                    if label.len() + c.len_utf8() > room {
                        break;
                    }
                    label.push(c);
                }
                *comment = format!("{label}#{tag}");
            }
        }
        _ => {}
    }
}

pub fn short_id(id: &str) -> String {
    // Hash the whole identity: suffix-only IDs collided across channels/symbols.
    short_hash(id)
}

pub fn short_hash(s: &str) -> String {
    let h = s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    format!("{:08x}", (h >> 32) as u32 ^ h as u32)
}

fn diff_positions(prev: &[Position], now: &[Position]) -> Vec<Event> {
    let before: HashMap<i64, &Position> = prev.iter().map(|p| (p.ticket, p)).collect();
    let after: HashMap<i64, &Position> = now.iter().map(|p| (p.ticket, p)).collect();
    let mut out = Vec::new();
    for p in now {
        if !before.contains_key(&p.ticket) {
            out.push(Event::PositionOpened {
                ticket: p.ticket,
                symbol: p.symbol.clone(),
                side: p.side,
                volume: p.volume,
                price: p.price_open,
            });
        }
    }
    for p in prev {
        if !after.contains_key(&p.ticket) {
            out.push(Event::PositionClosed {
                ticket: p.ticket,
                symbol: p.symbol.clone(),
                side: p.side,
                volume: p.volume,
                profit: p.profit + p.swap + p.commission,
                source: source_label(&p.comment),
            });
        }
    }
    out
}

#[cfg(test)]
#[path = "engine_spec_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "deterministic/engine_tests.rs"]
mod deterministic_engine_tests;

#[cfg(test)]
#[path = "rules/h1_breakout_engine_tests.rs"]
mod h1_breakout_engine_tests;

#[cfg(test)]
#[path = "rules/live_flow_engine_tests.rs"]
mod live_flow_engine_tests;
#[cfg(test)]
#[path = "rules/strategy_mode_tests.rs"]
mod strategy_mode_tests;

#[path = "mobile_trades.rs"]
mod mobile_trades;
#[path = "rulebook_engine.rs"]
pub mod rulebook_engine;
#[path = "trade_groups.rs"]
mod trade_groups;
#[path = "trade_management.rs"]
pub mod trade_management;
#[path = "walkforward_engine.rs"]
pub mod walkforward_engine;
pub use mobile_trades::{
    MobileAccount, MobileAction, MobileTradeRequest, OverrideRequest, OverrideStatus, TradeVersion,
};

/// Who opened a trade, read from its broker comment, in a form worth showing.
/// The desk stamps a signal as "<channel> <message>#<hash>", the strategy as
/// "AUTO <name>", a hand-placed order as "mobile#<hash>". This keeps the part a
/// person recognises and drops the bookkeeping.
pub fn source_label(comment: &str) -> String {
    let head = comment.split('#').next().unwrap_or("").trim();
    if head.is_empty() {
        return "manual".into();
    }
    // "ZQ Band Trader 94" -> "ZQ Band Trader": a trailing all-digit token is the
    // message id, not part of the name.
    match head.rsplit_once(' ') {
        Some((name, last)) if !name.is_empty() && last.chars().all(|c| c.is_ascii_digit()) => {
            name.trim().to_string()
        }
        _ => head.to_string(),
    }
}

#[cfg(test)]
mod source_label_tests {
    use super::source_label;

    #[test]
    fn it_keeps_the_name_and_drops_the_bookkeeping() {
        assert_eq!(source_label("ZQ Band Trader 94#094bdc15"), "ZQ Band Trader");
        assert_eq!(
            source_label("AZ East Sessions 3641#3641"),
            "AZ East Sessions"
        );
        assert_eq!(source_label("AUTO h1_breakout_v1"), "AUTO h1_breakout_v1");
        assert_eq!(source_label("mobile#64f65faa"), "mobile");
        assert_eq!(source_label(""), "manual");
    }
}

/// Each open position's profit from the price the snapshot holds, as the MT5
/// terminal works it out on every quote. The connection's own figure is from
/// when it read the account, and a newer tick kept beside it showed a fresh
/// price with a stale profit (29 Sep: a buy shown at the opening spread loss
/// with the bid already above its entry). Equity moves by the difference.
fn reprice(snap: &mut AccountSnapshot, only: Option<&str>) {
    let mut delta = 0.0;
    for p in snap
        .positions
        .iter_mut()
        .filter(|p| only.is_none_or(|s| s == p.symbol))
    {
        let (Some(q), Some(spec)) = (snap.quotes.get(&p.symbol), snap.specs.get(&p.symbol)) else {
            continue;
        };
        if spec.tick_size <= 0.0 || spec.tick_value <= 0.0 || q.bid <= 0.0 || q.ask <= 0.0 {
            continue;
        }
        let close = if p.side == Side::Buy { q.bid } else { q.ask };
        let live =
            (close - p.price_open) * p.side.sign() / spec.tick_size * spec.tick_value * p.volume;
        if live.is_finite() {
            delta += live - p.profit;
            p.profit = live;
        }
    }
    snap.equity += delta;
}

/// A signal (`bkt-`) or strategy (`st:`) entry, as opposed to a trade placed by hand.
fn automatic_entry(id: &str) -> bool {
    id.starts_with("bkt-") || id.starts_with("st:")
}

/// An entry's market, side and lots (a pending order's side from its kind).
fn entry_side(cmd: &BrokerCommand) -> Option<(&str, Side, f64)> {
    match cmd {
        BrokerCommand::Market {
            symbol,
            side,
            volume,
            ..
        } => Some((symbol, *side, *volume)),
        BrokerCommand::Pending {
            symbol,
            kind,
            volume,
            ..
        } => Some((symbol, kind.side(), *volume)),
        _ => None,
    }
}
