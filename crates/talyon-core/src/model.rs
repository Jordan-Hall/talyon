//! Broker-facing data model shared by every transport, the rules, the API and
//! the Android client. Field names are the JSON contract.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SymbolSpec {
    /// A recent price, used only to choose the pip convention for non-FX
    /// instruments. Zero means "unknown", and the FX-style rule applies.
    #[serde(default)]
    pub reference_price: f64,
    pub symbol: String,
    pub digits: u32,
    pub point: f64,
    pub tick_size: f64,
    /// Account-currency value of one tick for one lot on the losing side.
    pub tick_value: f64,
    pub volume_min: f64,
    pub volume_step: f64,
    pub volume_max: f64,
    pub contract_size: f64,
    pub stops_level_points: i64,
    pub freeze_level_points: i64,
    /// Margin the broker requires for one lot at the current price (0 = unknown).
    #[serde(default)]
    pub margin_per_lot: f64,
    /// The broker's overnight swap, only when it was read live from the
    /// broker in a unit the engine can turn into money (None = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swap: Option<SwapTerms>,
}

/// One symbol's swap as the broker quotes it, in points per lot per night.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SwapTerms {
    pub long_points: f64,
    pub short_points: f64,
    /// The weekday (0 Sunday .. 6 Saturday) that charges three nights; None
    /// when every night charges the same.
    #[serde(default)]
    pub triple_day: Option<u8>,
}

impl SymbolSpec {
    /// Account money one lot earns (+) or pays (-) for one ordinary night
    /// held on `side`; None when the broker's swap is unknown.
    pub fn swap_per_lot_night(&self, side: Side) -> Option<f64> {
        let sw = self.swap?;
        let points = if side == Side::Buy {
            sw.long_points
        } else {
            sw.short_points
        };
        if !points.is_finite() || !(self.tick_size > 0.0) || !self.tick_value.is_finite() {
            return None;
        }
        Some(points * self.point / self.tick_size * self.tick_value)
    }
}

/// The index CFDs the engine knows by name, as Vantage MT5 lists them:
/// SP500 and NAS100 (USD) and GER40 (EUR). `GER30` is the old name of the
/// German index and reads as GER40; `US500` and `SPX500` (HistData's name) read as SP500 and `US100` and
/// `USTEC` as NAS100. A broker suffix (`.r`, `m`, `-ECN`) is ignored.
pub fn index_symbol(symbol: &str) -> Option<&'static str> {
    let s: String = symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    const NAMES: &[(&str, &str)] = &[
        ("SP500", "SP500"),
        ("US500", "SP500"),
        ("SPX500", "SP500"),
        ("NAS100", "NAS100"),
        ("US100", "NAS100"),
        ("USTEC", "NAS100"),
        ("GER40", "GER40"),
        ("GER30", "GER40"),
    ];
    NAMES
        .iter()
        .find(|(name, _)| s.starts_with(name))
        .map(|(_, canonical)| *canonical)
}

/// True for SP500, NAS100 and GER40 (and their aliases).
pub fn is_index(symbol: &str) -> bool {
    index_symbol(symbol).is_some()
}

/// The pip an instrument has whatever its broker's digits: one index point,
/// a tenth of gold (XAUUSD 4,276.1 to 4,276.2 is one pip), a cent of silver,
/// a dollar of Bitcoin. None for FX and anything else, which go by digits.
pub fn pip_by_name(symbol: &str) -> Option<f64> {
    if is_index(symbol) {
        return Some(1.0);
    }
    let s: String = symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if s.starts_with("XAU") || s.starts_with("GOLD") {
        return Some(0.1);
    }
    if s.starts_with("XAG") || s.starts_with("SILVER") {
        return Some(0.01);
    }
    if s.starts_with("BTC") || s.starts_with("XBT") || s.starts_with("BITCOIN") {
        return Some(1.0);
    }
    None
}

impl SymbolSpec {
    /// One pip: the fourth decimal for 3/5-digit FX quoting, otherwise ten
    /// points (XAUUSD 0.01 → 0.1) — except whole-number symbols (BTCUSD, point
    /// 1.0) where a pip is one point.
    /// The move a trader calls "a pip" on this instrument.
    ///
    /// FX uses the 3/5-digit convention. Everything else is quoted in its own
    /// units, and one rule cannot serve both gold at 4,276 and Bitcoin at
    /// 77,000: ten points of Bitcoin is 10 cents, which reported a 593-dollar
    /// move as 5,935 pips. So for non-FX the pip is scaled to the price — a
    /// dollar on an instrument quoted in tens of thousands, a tenth on gold.
    ///
    /// Index CFDs (SP500, NAS100, GER40): a pip is one index point (1.0),
    /// whatever the digits or price, so a 20-pip stop is 20 points on all
    /// three. The price rule alone would give SP500 at about 6,000 a pip of
    /// 0.1 and NAS100 at 21,000 a pip of 1.0.
    ///
    /// Gold is always a tenth (0.1), whether the broker quotes it to two or
    /// three decimals: a broker quoting 4,276.123 has a point of 0.001, and
    /// the digit rule alone made a pip 0.01 there, ten times too small.
    /// Silver is 0.01 and Bitcoin a dollar, by name, so a missing price
    /// cannot shrink them either.
    pub fn pip_size(&self) -> f64 {
        if let Some(pip) = pip_by_name(&self.symbol) {
            return pip;
        }
        match self.digits {
            3 | 5 => self.point * 10.0,
            0 | 1 => self.point,
            _ => {
                let reference = if self.reference_price > 0.0 {
                    self.reference_price
                } else {
                    1_000.0
                };
                if reference >= 10_000.0 {
                    1.0
                } else {
                    self.point * 10.0
                }
            }
        }
    }

    pub fn round_volume(&self, v: f64) -> f64 {
        if self.volume_step <= 0.0 {
            return v;
        }
        let steps = (v / self.volume_step + 1e-9).floor();
        let rounded = steps * self.volume_step;
        let clamped = rounded.clamp(self.volume_min, self.volume_max.max(self.volume_min));
        (clamped / self.volume_step).round() * self.volume_step
    }

    pub fn round_price(&self, p: f64) -> f64 {
        let f = 10f64.powi(self.digits as i32);
        (p * f).round() / f
    }

    /// Cash value of `pips` of movement for `volume` lots.
    pub fn pip_value(&self, volume: f64) -> f64 {
        if self.tick_size <= 0.0 {
            return 0.0;
        }
        self.tick_value * (self.pip_size() / self.tick_size) * volume
    }

    pub fn min_stop_distance(&self) -> f64 {
        self.stops_level_points as f64 * self.point
    }

    pub fn xauusd() -> Self {
        Self {
            symbol: "XAUUSD".into(),
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100.0,
            stops_level_points: 0,
            freeze_level_points: 0,
            margin_per_lot: 100.0,
            swap: None,
            reference_price: 2_000.0,
        }
    }

    /// Vantage SP500 (USD): 2 digits, point 0.01, contract 1, lots 0.1 to
    /// 100 in 0.1 steps. tick_value is per 0.01 point per lot in USD; the
    /// broker's own spec replaces this preset whenever it is known.
    pub fn sp500() -> Self {
        Self::index("SP500", 6_000.0, 0.01, 300.0)
    }
    /// Vantage NAS100 (USD), the same contract as SP500.
    pub fn nas100() -> Self {
        Self::index("NAS100", 21_000.0, 0.01, 1_050.0)
    }
    /// Vantage GER40, quoted in EUR: tick_value is an approximate USD value
    /// of 0.01 EUR (the broker's spec carries the live conversion).
    pub fn ger40() -> Self {
        Self::index("GER40", 24_000.0, 0.0116, 1_200.0)
    }

    fn index(symbol: &str, reference_price: f64, tick_value: f64, margin_per_lot: f64) -> Self {
        Self {
            symbol: symbol.into(),
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value,
            volume_min: 0.1,
            volume_step: 0.1,
            volume_max: 100.0,
            contract_size: 1.0,
            stops_level_points: 0,
            freeze_level_points: 0,
            margin_per_lot,
            swap: None,
            reference_price,
        }
    }

    /// A known instrument's preset by any of its names, carrying the name
    /// given (the broker's own, suffix and all). None for anything else.
    pub fn preset(symbol: &str) -> Option<Self> {
        let s = symbol.trim().to_ascii_uppercase();
        let mut spec = match index_symbol(&s) {
            Some("SP500") => Self::sp500(),
            Some("NAS100") => Self::nas100(),
            Some(_) => Self::ger40(),
            None if s.starts_with("XAUUSD") || s.starts_with("GOLD") => Self::xauusd(),
            None if s.starts_with("BTCUSD") => Self::btcusd(),
            None => return None,
        };
        spec.symbol = symbol.to_string();
        Some(spec)
    }

    pub fn btcusd() -> Self {
        Self {
            symbol: "BTCUSD".into(),
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 0.01,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 1.0,
            stops_level_points: 0,
            freeze_level_points: 0,
            margin_per_lot: 1000.0,
            swap: None,
            reference_price: 60_000.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Bar {
    /// Bar open time, unix seconds UTC.
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Tick {
    pub symbol: String,
    pub time_ms: i64,
    pub bid: f64,
    pub ask: f64,
}

impl Tick {
    pub fn mid(&self) -> f64 {
        (self.bid + self.ask) / 2.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }
    pub fn opposite(self) -> Side {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderKind {
    BuyLimit,
    SellLimit,
    BuyStop,
    SellStop,
    /// Stop-limit: `price` is the stop that arms it, `stop_limit` the limit
    /// order placed when that stop is touched.
    BuyStopLimit,
    SellStopLimit,
}

impl OrderKind {
    pub fn side(self) -> Side {
        match self {
            OrderKind::BuyLimit | OrderKind::BuyStop | OrderKind::BuyStopLimit => Side::Buy,
            OrderKind::SellLimit | OrderKind::SellStop | OrderKind::SellStopLimit => Side::Sell,
        }
    }
    pub fn is_limit(self) -> bool {
        matches!(self, OrderKind::BuyLimit | OrderKind::SellLimit)
    }
    /// True when the order waits for the market to reach `price` from the
    /// far side (stop and stop-limit), rather than pull back to it.
    pub fn is_stop(self) -> bool {
        matches!(
            self,
            OrderKind::BuyStop
                | OrderKind::SellStop
                | OrderKind::BuyStopLimit
                | OrderKind::SellStopLimit
        )
    }
    pub fn needs_stop_limit(self) -> bool {
        matches!(self, OrderKind::BuyStopLimit | OrderKind::SellStopLimit)
    }
    /// What a stop-limit becomes once its stop is touched.
    pub fn triggered_into(self) -> OrderKind {
        match self {
            OrderKind::BuyStopLimit => OrderKind::BuyLimit,
            OrderKind::SellStopLimit => OrderKind::SellLimit,
            other => other,
        }
    }
    pub fn wire(self) -> &'static str {
        match self {
            OrderKind::BuyLimit => "buy_limit",
            OrderKind::SellLimit => "sell_limit",
            OrderKind::BuyStop => "buy_stop",
            OrderKind::SellStop => "sell_stop",
            OrderKind::BuyStopLimit => "buy_stop_limit",
            OrderKind::SellStopLimit => "sell_stop_limit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Position {
    pub ticket: i64,
    pub symbol: String,
    #[serde(default = "default_side")]
    pub side: Side,
    pub volume: f64,
    pub price_open: f64,
    pub sl: f64,
    pub tp: f64,
    pub profit: f64,
    pub swap: f64,
    pub commission: f64,
    pub time_open: i64,
    pub comment: String,
    pub magic: i64,
}

fn default_side() -> Side {
    Side::Buy
}

impl Default for Side {
    fn default() -> Self {
        Side::Buy
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub ticket: i64,
    pub symbol: String,
    pub kind: OrderKind,
    pub volume: f64,
    pub price: f64,
    pub sl: f64,
    pub tp: f64,
    pub time_setup: i64,
    pub comment: String,
    /// Limit price for a stop-limit order; 0 for every other kind.
    #[serde(default)]
    pub stop_limit: f64,
    /// Unix seconds the broker cancels it at; 0 means good till cancelled.
    #[serde(default)]
    pub expiry: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DealEntry {
    In,
    Out,
    InOut,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deal {
    pub ticket: i64,
    pub order: i64,
    pub position_id: i64,
    pub symbol: String,
    pub side: Side,
    pub entry: DealEntry,
    pub volume: f64,
    pub price: f64,
    pub profit: f64,
    pub swap: f64,
    pub commission: f64,
    pub time: i64,
    pub comment: String,
}

impl Deal {
    pub fn net(&self) -> f64 {
        self.profit + self.swap + self.commission
    }
}

/// What a line of the broker's history that is not a trade did to the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoneyKind {
    /// Money put in or taken out.
    Deposit,
    /// Credit or a bonus the broker gave or took back. Not the trader's own money.
    Credit,
    /// A charge, commission, interest, dividend or tax: part of the result.
    Cost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoneyMove {
    pub ticket: i64,
    pub time: i64,
    /// In is above zero, out is below.
    pub amount: f64,
    pub kind: MoneyKind,
}

impl MoneyMove {
    /// From MetaTrader's own deal types; none for a trade (0 and 1). A correction, or a type not seen before, counts as
    /// money put in when it adds, which gives no extra room to lose, and as a cost when it takes.
    pub fn from_mt5(kind: i32, ticket: i64, time: i64, amount: f64) -> Option<Self> {
        if !amount.is_finite() || amount == 0.0 {
            return None;
        }
        let kind = match kind {
            0 | 1 => return None,
            2 => MoneyKind::Deposit,
            3 | 6 => MoneyKind::Credit,
            4 | 7..=17 => MoneyKind::Cost,
            _ if amount > 0.0 => MoneyKind::Deposit,
            _ => MoneyKind::Cost,
        };
        Some(Self {
            ticket,
            time,
            amount,
            kind,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AccountSnapshot {
    pub login: i64,
    /// "demo" | "contest" | "real" as reported by the broker; None if unknown.
    #[serde(default)]
    pub account_mode: Option<String>,
    pub server: String,
    pub currency: String,
    pub balance: f64,
    pub equity: f64,
    pub margin: f64,
    pub margin_free: f64,
    pub margin_level: f64,
    pub positions: Vec<Position>,
    pub orders: Vec<Order>,
    pub specs: HashMap<String, SymbolSpec>,
    pub quotes: HashMap<String, Tick>,
    pub timestamp_ms: i64,
    /// Broker server clock minus UTC (seconds). All timestamps in the snapshot
    /// are already UTC; this only tells clients where the broker's day rolls.
    #[serde(default)]
    pub server_utc_offset_seconds: Option<i64>,
}

impl AccountSnapshot {
    pub fn position(&self, ticket: i64) -> Option<&Position> {
        self.positions.iter().find(|p| p.ticket == ticket)
    }
    pub fn order(&self, ticket: i64) -> Option<&Order> {
        self.orders.iter().find(|o| o.ticket == ticket)
    }
    /// Realised trading capital including usable broker credit (e.g., Vantage credit bonus):
    /// on a normal account `equity - open_pnl == balance`; on a credit-backed account where
    /// `balance == 0` and `credit == 98.33`, this returns `98.33` so daily target, copy-stop,
    /// and history calculations work with full usable credit.
    pub fn effective_balance(&self) -> f64 {
        let open_pnl: f64 = self
            .positions
            .iter()
            .map(|p| p.profit + p.swap + p.commission)
            .sum();
        let backed = if self.equity.is_finite() && open_pnl.is_finite() {
            (self.equity - open_pnl).max(0.0)
        } else {
            0.0
        };
        if self.balance.is_finite() && self.balance > 0.0 {
            self.balance.max(backed)
        } else {
            backed
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BrokerCommand {
    Market {
        symbol: String,
        side: Side,
        volume: f64,
        #[serde(default)]
        sl: f64,
        #[serde(default)]
        tp: f64,
        #[serde(default)]
        comment: String,
    },
    Pending {
        symbol: String,
        kind: OrderKind,
        volume: f64,
        /// The order's trigger: entry price, or the stop of a stop-limit.
        price: f64,
        #[serde(default)]
        sl: f64,
        #[serde(default)]
        tp: f64,
        /// Limit price once a stop-limit's stop is touched.
        #[serde(default)]
        stop_limit: f64,
        /// Unix seconds to expire at; 0 or absent is good till cancelled.
        #[serde(default)]
        expiry: i64,
        #[serde(default)]
        comment: String,
    },
    ModifyPosition {
        ticket: i64,
        sl: f64,
        tp: f64,
    },
    ModifyOrder {
        ticket: i64,
        price: f64,
        sl: f64,
        tp: f64,
    },
    ClosePosition {
        ticket: i64,
        #[serde(default)]
        volume: Option<f64>,
    },
    CancelOrder {
        ticket: i64,
    },
}

impl BrokerCommand {
    /// The order or position a change acts on, and which kind of change it
    /// is; None for an entry.
    pub fn target(&self) -> Option<(&'static str, i64)> {
        match self {
            BrokerCommand::ClosePosition { ticket, .. } => Some(("close", *ticket)),
            BrokerCommand::CancelOrder { ticket } => Some(("cancel", *ticket)),
            BrokerCommand::ModifyPosition { ticket, .. } => Some(("modify_position", *ticket)),
            BrokerCommand::ModifyOrder { ticket, .. } => Some(("modify_order", *ticket)),
            _ => None,
        }
    }

    pub fn symbol(&self) -> Option<&str> {
        match self {
            BrokerCommand::Market { symbol, .. } | BrokerCommand::Pending { symbol, .. } => {
                Some(symbol)
            }
            _ => None,
        }
    }
    pub fn is_entry(&self) -> bool {
        matches!(
            self,
            BrokerCommand::Market { .. } | BrokerCommand::Pending { .. }
        )
    }
    /// A stable key for backoff bookkeeping: the same logical command.
    pub fn key(&self) -> String {
        match self {
            BrokerCommand::Market { symbol, side, .. } => format!("market:{symbol}:{side:?}"),
            BrokerCommand::Pending {
                symbol,
                kind,
                price,
                ..
            } => format!("pending:{symbol}:{kind:?}:{price}"),
            BrokerCommand::ModifyPosition { ticket, sl, tp } => {
                format!("modpos:{ticket}:{sl}:{tp}")
            }
            BrokerCommand::ModifyOrder {
                ticket,
                price,
                sl,
                tp,
            } => format!("modord:{ticket}:{price}:{sl}:{tp}"),
            BrokerCommand::ClosePosition { ticket, volume } => format!("close:{ticket}:{volume:?}"),
            BrokerCommand::CancelOrder { ticket } => format!("cancel:{ticket}"),
        }
    }

    /// Whether this entry could duplicate another entry whose fate is not yet
    /// known: another leg of the same signal, or, for trades that belong to
    /// no signal, another on the same symbol. A signal's legs never hold back
    /// a hand-placed trade, or the other way round. Held account-wide, one BTC
    /// alert the broker was slow to confirm kept every gold signal out for a
    /// quarter of an hour (29 Sep).
    pub fn duplicates_entry(&self, id: &str, doubtful: &BrokerCommand, doubtful_id: &str) -> bool {
        self.is_entry()
            && doubtful.is_entry()
            && match (basket_of(id), basket_of(doubtful_id)) {
                (Some(a), Some(b)) => a == b,
                (None, None) => self.symbol() == doubtful.symbol(),
                _ => false,
            }
    }

    /// Whether this command must wait for another whose broker result is not
    /// yet known: both act on the same order or position, or this entry could
    /// duplicate that one. Everything else, such as cancelling another order
    /// or moving another trade's stop, goes out meanwhile.
    pub fn waits_for(&self, id: &str, doubtful: &BrokerCommand, doubtful_id: &str) -> bool {
        match (self.target(), doubtful.target()) {
            (Some((_, a)), Some((_, b))) if a == b => true,
            _ => self.duplicates_entry(id, doubtful, doubtful_id),
        }
    }
}

/// The signal basket a mutation belongs to: legs are sent as
/// "bkt-...-leg<n>", and every leg of one signal shares the part before it.
pub fn basket_of(mutation_id: &str) -> Option<&str> {
    mutation_id.starts_with("bkt-").then(|| {
        mutation_id
            .rsplit_once("-leg")
            .map_or(mutation_id, |(basket, _)| basket)
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BrokerResult {
    pub ok: bool,
    pub retcode: Option<i32>,
    pub order: Option<i64>,
    pub deal: Option<i64>,
    pub position: Option<i64>,
    pub price: Option<f64>,
    #[serde(default)]
    pub error: String,
}

impl BrokerResult {
    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: msg.into(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pip_size_by_digits() {
        let mut s = SymbolSpec::xauusd();
        assert!((s.pip_size() - 0.1).abs() < 1e-12);
        // Bitcoin near 77,000: a pip is a dollar, not ten cents, or a 593
        // dollar move reads as 5,935 pips.
        let btc = SymbolSpec::btcusd();
        assert!((btc.pip_size() - 1.0).abs() < 1e-12);
        assert!(((77_567.58 - 76_974.03) / btc.pip_size() - 593.55).abs() < 1e-6);
        // an unnamed two-digit instrument without a price: the FX-style rule
        let unknown = SymbolSpec {
            symbol: "ABC".into(),
            reference_price: 0.0,
            ..SymbolSpec::btcusd()
        };
        assert!((unknown.pip_size() - 0.1).abs() < 1e-12);
        s.symbol = "EURUSD".into();
        s.digits = 5;
        s.point = 0.00001;
        assert!((s.pip_size() - 0.0001).abs() < 1e-12);
        s.digits = 3;
        s.point = 0.001;
        assert!((s.pip_size() - 0.01).abs() < 1e-12);
        s.digits = 0;
        s.point = 1.0;
        assert!((s.pip_size() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn gold_is_a_tenth_however_the_broker_quotes_it() {
        for (name, digits, point, reference) in [
            ("XAUUSD", 2, 0.01, 4276.0),
            ("XAUUSD", 3, 0.001, 4276.0),
            ("XAUUSD.r", 3, 0.001, 0.0),
            ("xauusd+", 2, 0.01, 0.0),
            ("GOLD", 1, 0.1, 0.0),
            ("GOLDm#", 3, 0.001, 4276.0),
            ("XAUEUR", 3, 0.001, 3700.0),
        ] {
            let s = SymbolSpec {
                symbol: name.into(),
                digits,
                point,
                reference_price: reference,
                ..SymbolSpec::xauusd()
            };
            assert!(
                (s.pip_size() - 0.1).abs() < 1e-12,
                "{name} {digits}: {}",
                s.pip_size()
            );
        }
        // 4,276.10 to 4,278.10 is 20 pips on gold
        let s = SymbolSpec {
            digits: 3,
            point: 0.001,
            ..SymbolSpec::xauusd()
        };
        assert!(((4278.10 - 4276.10) / s.pip_size() - 20.0).abs() < 1e-9);
        let silver = SymbolSpec {
            symbol: "XAGUSD".into(),
            digits: 3,
            point: 0.001,
            ..SymbolSpec::xauusd()
        };
        assert!((silver.pip_size() - 0.01).abs() < 1e-12);
        let btc = SymbolSpec {
            reference_price: 0.0,
            digits: 2,
            ..SymbolSpec::btcusd()
        };
        assert!(
            (btc.pip_size() - 1.0).abs() < 1e-12,
            "Bitcoin is a dollar even before its first price"
        );
        let eurusd = SymbolSpec {
            symbol: "EURUSD".into(),
            digits: 5,
            point: 0.00001,
            ..SymbolSpec::xauusd()
        };
        assert!((eurusd.pip_size() - 0.0001).abs() < 1e-12);
        let usdjpy = SymbolSpec {
            symbol: "USDJPY".into(),
            digits: 3,
            point: 0.001,
            ..SymbolSpec::xauusd()
        };
        assert!((usdjpy.pip_size() - 0.01).abs() < 1e-12);
    }

    #[test]
    fn index_cfds_have_a_one_point_pip_and_their_aliases() {
        for (name, canonical) in [
            ("SP500", "SP500"),
            ("US500", "SP500"),
            ("SPX500", "SP500"),
            ("NAS100", "NAS100"),
            ("US100.r", "NAS100"),
            ("GER40", "GER40"),
            ("GER30", "GER40"),
            ("ger40m", "GER40"),
        ] {
            assert_eq!(index_symbol(name), Some(canonical), "{name}");
            let spec = SymbolSpec::preset(name).unwrap();
            assert_eq!(spec.symbol, name, "the broker's own name is kept");
            // whatever the price: SP500 near 6,000 is not 0.1
            assert!(
                (SymbolSpec {
                    reference_price: 0.0,
                    ..spec.clone()
                }
                .pip_size()
                    - 1.0)
                    .abs()
                    < 1e-12
            );
            assert!(
                (SymbolSpec {
                    reference_price: 6_000.0,
                    ..spec
                }
                .pip_size()
                    - 1.0)
                    .abs()
                    < 1e-12
            );
        }
        assert_eq!(index_symbol("XAUUSD"), None);
        assert_eq!(index_symbol("US30"), None, "not one of the three");
        assert!((SymbolSpec::preset("XAUUSD.r").unwrap().pip_size() - 0.1).abs() < 1e-12);
        assert!(SymbolSpec::preset("EURUSD").is_none());
        let sp = SymbolSpec::sp500();
        assert_eq!(
            (
                sp.digits,
                sp.point,
                sp.contract_size,
                sp.volume_min,
                sp.volume_step
            ),
            (2, 0.01, 1.0, 0.1, 0.1)
        );
        // a 20-point move on one lot of SP500 is 20 USD
        assert!((sp.pip_value(1.0) * 20.0 - 20.0).abs() < 1e-9);
    }

    #[test]
    fn round_volume_steps_and_clamps() {
        let s = SymbolSpec::xauusd();
        assert!((s.round_volume(0.126) - 0.12).abs() < 1e-9);
        assert!((s.round_volume(0.001) - 0.01).abs() < 1e-9);
        assert!((s.round_volume(500.0) - 100.0).abs() < 1e-9);
        assert!((s.round_volume(0.1) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn effective_balance_uses_broker_credit_when_balance_is_zero_or_partial() {
        // Normal account with floating loss: effective_balance stays at realised balance.
        let normal = AccountSnapshot {
            balance: 1000.0,
            equity: 950.0,
            positions: vec![Position {
                profit: -50.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!((normal.effective_balance() - 1000.0).abs() < 1e-9);

        // Vantage credit-backed account (balance = 0, credit = 98.33, floating -5.0).
        let credit_only = AccountSnapshot {
            balance: 0.0,
            equity: 93.33,
            positions: vec![Position {
                profit: -5.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!((credit_only.effective_balance() - 98.33).abs() < 1e-9);

        // Mixed balance + credit (balance = 20, credit = 80, flat).
        let mixed = AccountSnapshot {
            balance: 20.0,
            equity: 100.0,
            ..Default::default()
        };
        assert!((mixed.effective_balance() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn round_price_uses_digits() {
        let s = SymbolSpec::xauusd();
        assert_eq!(s.round_price(3642.10499), 3642.10);
        assert_eq!(s.round_price(3642.105), 3642.11);
    }

    #[test]
    fn pip_value_scales_with_volume() {
        let s = SymbolSpec::xauusd();
        // 1 lot, tick 0.01 worth 1.0 → 0.1 pip = 10.0
        assert!((s.pip_value(1.0) - 10.0).abs() < 1e-9);
        assert!((s.pip_value(0.1) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn command_json_round_trip() {
        let c = BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.1,
            sl: 0.0,
            tp: 0.0,
            comment: "t".into(),
        };
        let j = serde_json::to_string(&c).unwrap();
        assert!(j.contains("\"type\":\"market\""));
        let back: BrokerCommand = serde_json::from_str(&j).unwrap();
        assert_eq!(back, c);
        let close: BrokerCommand =
            serde_json::from_str(r#"{"type":"close_position","ticket":5}"#).unwrap();
        assert_eq!(
            close,
            BrokerCommand::ClosePosition {
                ticket: 5,
                volume: None
            }
        );
    }
}
