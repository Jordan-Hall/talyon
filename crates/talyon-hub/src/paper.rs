//! Hub-Backed Multi-Account Paper Practice Accounts (decoupled from MT5 demo expiry).
//!
//! Each member can run up to 10 personal practice or Prop-Challenge accounts
//! (`USD`/`GBP`/`EUR`, custom starting balance, optional daily/max drawdown &
//! profit-target PropGuard rules) across ALL 15 core multi-asset markets
//! (Metals, Forex Majors/Crosses, Global Indices, Energy, Crypto).
//!
//! Prices are only ever real ones: the broker's (`live_broker_feed`), a public
//! market's bid and ask (`public_market_feed`), or its last price with no
//! spread (`public_last_price`). With none, nothing is opened, closed, valued
//! or judged. Quotes of a stand-in market (a gold token, a future) say so.
//!
//! A server-side background executor evaluates every open paper position every 5s
//! and automatically executes Stop Loss, Take Profit, Daily/Max DD PropGuard breach,
//! and Profit Target pass even while the trader's browser or phone is closed.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::signal::LiveQuote;
use crate::storage::{Connection, Result, params, q};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaperAccount {
    pub id: i64,
    pub name: String,
    pub currency: String,
    pub starting_balance: f64,
    pub balance: f64,
    pub equity: f64,
    pub floating_pnl: f64,
    pub margin_used: f64,
    pub free_margin: f64,
    pub margin_level_pct: f64,
    pub peak_equity: f64,
    pub day_start_equity: f64,
    pub daily_dd_pct: f64,
    pub max_dd_pct: f64,
    pub profit_pct: f64,
    pub leverage: i64,
    pub daily_dd_limit_pct: f64,
    pub max_dd_limit_pct: f64,
    pub profit_target_pct: f64,
    pub status: String,
    /// Positions with no live price: equity and drawdown leave them out and no limit is judged.
    pub unpriced: usize,
    pub positions: Vec<PaperPosition>,
    /// Orders waiting for their price.
    pub orders: Vec<PaperOrder>,
    /// The markets that can be valued in this account's currency now.
    pub markets: Vec<PaperMarket>,
    pub recent_trades: Vec<PaperTrade>,
    /// Every trade closed at or after this moment is in `recent_trades`.
    pub trades_since_ms: i64,
    pub created_ms: i64,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaperPosition {
    pub id: i64,
    pub account_id: i64,
    pub symbol: String,
    pub side: String,
    pub volume: f64,
    pub entry_price: f64,
    /// Missing while the market, or the rate into the account's currency, has no live price.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub mark_price: Option<f64>,
    pub sl: f64,
    pub tp: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub floating_pnl: Option<f64>,
    pub margin_used: f64,
    pub opened_ms: i64,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaperMarket {
    pub symbol: String,
    pub digits: u32,
    pub contract_size: f64,
    /// Account money one lot makes or loses for each 1.0 of price.
    pub per_unit: f64,
}

/// A paper account's own rules and settings, kept as an MT5 account's are.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaperConfig {
    pub version: i64,
    pub settings: Value,
    pub rulebook: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaperOrder {
    pub id: i64,
    pub account_id: i64,
    pub symbol: String,
    /// `buy_limit`, `buy_stop`, `sell_limit` or `sell_stop`.
    pub kind: String,
    pub volume: f64,
    pub price: f64,
    pub sl: f64,
    pub tp: f64,
    pub created_ms: i64,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaperTrade {
    pub id: i64,
    pub account_id: i64,
    pub symbol: String,
    pub side: String,
    pub volume: f64,
    pub entry_price: f64,
    pub exit_price: f64,
    pub sl: f64,
    pub tp: f64,
    pub pnl: f64,
    pub r_multiple: f64,
    pub reason: String,
    pub opened_ms: i64,
    pub closed_ms: i64,
}

pub struct InstrumentSpec {
    pub symbol: &'static str,
    pub contract_size: f64,
    /// The currency its price, and so its profit, is in.
    pub quoted_in: &'static str,
}

pub const PAPER_SPECS: &[InstrumentSpec] = &[
    InstrumentSpec {
        symbol: "XAUUSD",
        contract_size: 100.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "XAGUSD",
        contract_size: 5_000.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "EURUSD",
        contract_size: 100_000.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "GBPUSD",
        contract_size: 100_000.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "USDJPY",
        contract_size: 100_000.0,
        quoted_in: "JPY",
    },
    InstrumentSpec {
        symbol: "GBPJPY",
        contract_size: 100_000.0,
        quoted_in: "JPY",
    },
    InstrumentSpec {
        symbol: "AUDUSD",
        contract_size: 100_000.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "USDCAD",
        contract_size: 100_000.0,
        quoted_in: "CAD",
    },
    InstrumentSpec {
        symbol: "US30",
        contract_size: 1.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "NAS100",
        contract_size: 1.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "SPX500",
        contract_size: 1.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "GER40",
        contract_size: 1.0,
        quoted_in: "EUR",
    },
    InstrumentSpec {
        symbol: "USOIL",
        contract_size: 1_000.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "BTCUSD",
        contract_size: 1.0,
        quoted_in: "USD",
    },
    InstrumentSpec {
        symbol: "ETHUSD",
        contract_size: 1.0,
        quoted_in: "USD",
    },
];

pub fn spec_for(symbol: &str) -> Option<&'static InstrumentSpec> {
    let clean = symbol.trim().to_ascii_uppercase();
    PAPER_SPECS.iter().find(|s| clean.starts_with(s.symbol))
}

/// A real live quote of a paper instrument and where it came from.
#[derive(Debug, Clone)]
pub struct ResolvedQuote {
    pub bid: f64,
    pub ask: f64,
    pub mid: f64,
    pub spread: f64,
    pub source: &'static str,
    pub updated_ms: i64,
}

/// The market's live quote, or none. The symbol may carry a broker suffix (XAUUSDm).
pub fn resolve_quote(symbol: &str, live: &HashMap<String, LiveQuote>) -> Option<ResolvedQuote> {
    let sp = spec_for(symbol)?;
    let q = live.get(sp.symbol).or_else(|| {
        live.iter()
            .find(|(k, _)| k.starts_with(sp.symbol))
            .map(|(_, v)| v)
    })?;
    (q.bid > 0.0 && q.ask >= q.bid).then_some(ResolvedQuote {
        bid: q.bid,
        ask: q.ask,
        mid: q.mid,
        spread: q.ask - q.bid,
        source: q.source,
        updated_ms: q.at_ms,
    })
}

/// What a quote really is when it is not the market's own bid and ask: the
/// stand-in market it comes from, and that it has no spread. Empty otherwise.
pub fn quote_note(symbol: &str, source: &str) -> String {
    let stands_in = match (source, symbol) {
        ("live_broker_feed", _) => "",
        ("public_market_feed" | "public_last_price", "XAUUSD") => "PAX Gold token (Kraken)",
        ("public_last_price", "XAGUSD") => "COMEX silver future",
        ("public_last_price", "USOIL") => "NYMEX crude oil future",
        (_, "US30") => "Dow Jones cash index",
        (_, "NAS100") => "Nasdaq 100 cash index",
        (_, "SPX500") => "S&P 500 cash index",
        (_, "GER40") => "DAX cash index",
        _ => "",
    };
    let plain = if source.ends_with("_last_price") {
        "last price, no spread"
    } else {
        ""
    };
    [stands_in, plain]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The markets with a live quote, as the API lists them. One without a price is left out.
pub fn quotes_json(live: &HashMap<String, LiveQuote>) -> Vec<Value> {
    PAPER_SPECS
        .iter()
        .filter_map(|s| {
            let rq = resolve_quote(s.symbol, live)?;
            Some(json!({
                "symbol": s.symbol,
                "contract_size": s.contract_size,
                "bid": rq.bid,
                "ask": rq.ask,
                "price": rq.mid,
                "spread": rq.spread,
                "source": rq.source,
                "note": quote_note(s.symbol, rq.source),
                "updated_ms": rq.updated_ms,
            }))
        })
        .collect()
}

/// What one unit of `from` is worth in `to`, at live rates; none without them.
pub fn rate(from: &str, to: &str, live: &HashMap<String, LiveQuote>) -> Option<f64> {
    if from == to {
        return Some(1.0);
    }
    let mid = |s: &str| resolve_quote(s, live).map(|q| q.mid);
    let usd = |c: &str| match c {
        "USD" => Some(1.0),
        "EUR" => mid("EURUSD"),
        "GBP" => mid("GBPUSD"),
        "JPY" => mid("USDJPY").map(|r| 1.0 / r),
        "CAD" => mid("USDCAD").map(|r| 1.0 / r),
        _ => None,
    };
    Some(usd(from)? / usd(to)?)
}

/// Decimal places its price is shown with.
fn digits(symbol: &str) -> u32 {
    match symbol {
        "USDJPY" | "GBPJPY" | "XAGUSD" => 3,
        s if spec_for(s).is_some_and(|x| x.contract_size >= 100_000.0) => 5,
        "US30" | "NAS100" | "SPX500" | "GER40" => 1,
        _ => 2,
    }
}

/// Account money one lot makes or loses per 1.0 of price.
fn money_per_unit(
    sp: &InstrumentSpec,
    currency: &str,
    live: &HashMap<String, LiveQuote>,
) -> Option<f64> {
    Some(sp.contract_size * rate(sp.quoted_in, currency, live)?)
}

fn cents(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Account-currency profit of `volume` lots; `per_unit` is [`money_per_unit`].
pub fn pnl_for(per_unit: f64, side: &str, volume: f64, entry: f64, exit: f64) -> f64 {
    let diff = if side.eq_ignore_ascii_case("buy") {
        exit - entry
    } else {
        entry - exit
    };
    cents(diff * per_unit * volume)
}

/// Risk-based lot size rounded down to 0.01 step.
pub fn lots_for_risk(per_unit: f64, equity: f64, risk_pct: f64, entry: f64, sl: f64) -> f64 {
    let loss_per_lot = (entry - sl).abs() * per_unit;
    if equity <= 0.0 || risk_pct <= 0.0 || loss_per_lot <= 0.0 {
        return 0.0;
    }
    let raw = equity * (risk_pct / 100.0) / loss_per_lot;
    ((raw * 100.0).floor() / 100.0).max(0.0)
}

/// Required margin in account currency for `volume` lots at `entry_price` and `1:leverage`.
pub fn margin_for(per_unit: f64, volume: f64, entry_price: f64, leverage: i64) -> f64 {
    cents(volume * per_unit * entry_price / leverage.clamp(1, 2000) as f64)
}

fn utc_day_key(now_ms: i64) -> String {
    let days = now_ms.div_euclid(86_400_000);
    format!("d{days}")
}

#[derive(Debug, Deserialize)]
pub struct CreateAccountInput {
    pub name: String,
    #[serde(default = "d_usd")]
    pub currency: String,
    #[serde(default = "d_balance")]
    pub starting_balance: f64,
    #[serde(default = "d_lev")]
    pub leverage: i64,
    #[serde(default)]
    pub daily_dd_limit_pct: f64,
    #[serde(default)]
    pub max_dd_limit_pct: f64,
    #[serde(default)]
    pub profit_target_pct: f64,
}
fn d_usd() -> String {
    "USD".into()
}
fn d_balance() -> f64 {
    10_000.0
}
fn d_lev() -> i64 {
    100
}

pub fn create_account(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    input: &CreateAccountInput,
    now_ms: i64,
) -> Result<i64> {
    let name = input.name.trim();
    let currency = match input.currency.trim().to_ascii_uppercase().as_str() {
        "GBP" => "GBP",
        "EUR" => "EUR",
        _ => "USD",
    };
    let bal = input.starting_balance.clamp(100.0, 10_000_000.0);
    let lev = input.leverage.clamp(1, 2000);
    let daily_dd = input.daily_dd_limit_pct.clamp(0.0, 50.0);
    let max_dd = input.max_dd_limit_pct.clamp(0.0, 90.0);
    let target = input.profit_target_pct.clamp(0.0, 500.0);
    let day = utc_day_key(now_ms);

    c.execute(
        q(
            "INSERT INTO paper_accounts
             (tenant_id, user_id, name, currency, starting_balance, balance, peak_equity, day_start_equity, day_key,
              leverage, daily_dd_limit_pct, max_dd_limit_pct, profit_target_pct, status, created_ms, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5, ?5, ?6, ?7, ?8, ?9, ?10, 'active', ?11, ?11)",
            "CREATE paper_accounts SET tenant_id = $p1, user_id = $p2, name = $p3, currency = $p4,
             starting_balance = $p5, balance = $p5, peak_equity = $p5, day_start_equity = $p5, day_key = $p6,
             leverage = $p7, daily_dd_limit_pct = $p8, max_dd_limit_pct = $p9, profit_target_pct = $p10,
             status = 'active', created_ms = $p11, updated_ms = $p11",
        ),
        params![tenant_id, user_id, name, currency, bal, day, lev, daily_dd, max_dd, target, now_ms],
    )?;
    if let Some(sq) = c.sqlite() {
        return Ok(sq.last_insert_rowid());
    }
    Ok(0)
}

pub fn list_accounts(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> Result<Vec<PaperAccount>> {
    let Some(sq) = c.sqlite() else {
        return Ok(Vec::new());
    };
    let mut stmt = sq
        .prepare(
            "SELECT id, name, currency, starting_balance, balance, peak_equity, day_start_equity, day_key,
                    leverage, daily_dd_limit_pct, max_dd_limit_pct, profit_target_pct, status, created_ms, updated_ms
             FROM paper_accounts
             WHERE tenant_id = ?1 AND user_id = ?2
             ORDER BY id ASC",
        )
        .map_err(crate::storage::sqlite::error)?;
    let rows = stmt
        .query_map(rusqlite::params![tenant_id, user_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, f64>(4)?,
                r.get::<_, f64>(5)?,
                r.get::<_, f64>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, f64>(9)?,
                r.get::<_, f64>(10)?,
                r.get::<_, f64>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, i64>(13)?,
                r.get::<_, i64>(14)?,
            ))
        })
        .map_err(crate::storage::sqlite::error)?;

    let mut out = Vec::new();
    let today = utc_day_key(now_ms);
    for row in rows {
        let (
            id,
            name,
            currency,
            starting_balance,
            balance,
            mut peak_equity,
            mut day_start_equity,
            day_key,
            leverage,
            daily_dd_limit_pct,
            max_dd_limit_pct,
            profit_target_pct,
            mut status,
            created_ms,
            updated_ms,
        ) = row.map_err(crate::storage::sqlite::error)?;

        let positions = load_positions(sq, id, &currency, leverage, live_quotes)?;
        let orders = load_orders(sq, id)?;
        let markets = PAPER_SPECS
            .iter()
            .filter_map(|s| {
                Some(PaperMarket {
                    symbol: s.symbol.into(),
                    digits: digits(s.symbol),
                    contract_size: s.contract_size,
                    per_unit: money_per_unit(s, &currency, live_quotes)?,
                })
            })
            .collect();
        let (recent_trades, trades_since_ms) = load_recent_trades(sq, id, now_ms)?;
        let floating_pnl: f64 = positions.iter().filter_map(|p| p.floating_pnl).sum();
        let equity = ((balance + floating_pnl) * 100.0).round() / 100.0;
        let margin_used_raw: f64 = positions.iter().map(|p| p.margin_used).sum();
        let margin_used = (margin_used_raw * 100.0).round() / 100.0;
        let free_margin = ((equity - margin_used) * 100.0).round() / 100.0;
        let margin_level_pct = if margin_used > 0.0 {
            (((equity / margin_used) * 100.0) * 100.0).round() / 100.0
        } else {
            0.0
        };
        let unpriced = positions
            .iter()
            .filter(|p| p.floating_pnl.is_none())
            .count();
        if unpriced == 0 && equity > peak_equity {
            peak_equity = equity;
        }
        if unpriced == 0 && day_key != today {
            day_start_equity = equity;
        }
        let daily_dd_pct = if day_start_equity > 0.0 {
            (((day_start_equity - equity) / day_start_equity) * 100.0).max(0.0)
        } else {
            0.0
        };
        let max_dd_pct = if peak_equity > 0.0 {
            (((peak_equity - equity) / peak_equity) * 100.0).max(0.0)
        } else {
            0.0
        };
        let profit_pct = if starting_balance > 0.0 {
            ((equity - starting_balance) / starting_balance) * 100.0
        } else {
            0.0
        };
        if status == "active" && unpriced == 0 {
            if (daily_dd_limit_pct > 0.0 && daily_dd_pct >= daily_dd_limit_pct)
                || (max_dd_limit_pct > 0.0 && max_dd_pct >= max_dd_limit_pct)
            {
                status = "breached".into();
            } else if profit_target_pct > 0.0 && profit_pct >= profit_target_pct {
                status = "passed".into();
            }
        }
        out.push(PaperAccount {
            id,
            name,
            currency,
            starting_balance,
            balance: (balance * 100.0).round() / 100.0,
            equity,
            floating_pnl: (floating_pnl * 100.0).round() / 100.0,
            margin_used,
            free_margin,
            margin_level_pct,
            peak_equity: (peak_equity * 100.0).round() / 100.0,
            day_start_equity: (day_start_equity * 100.0).round() / 100.0,
            daily_dd_pct: (daily_dd_pct * 100.0).round() / 100.0,
            max_dd_pct: (max_dd_pct * 100.0).round() / 100.0,
            profit_pct: (profit_pct * 100.0).round() / 100.0,
            leverage,
            daily_dd_limit_pct,
            max_dd_limit_pct,
            profit_target_pct,
            status,
            unpriced,
            positions,
            orders,
            markets,
            recent_trades,
            trades_since_ms,
            created_ms,
            updated_ms,
        });
    }
    Ok(out)
}

fn load_positions(
    sq: &rusqlite::Connection,
    account_id: i64,
    currency: &str,
    leverage: i64,
    live_quotes: &HashMap<String, LiveQuote>,
) -> Result<Vec<PaperPosition>> {
    let mut stmt = sq
        .prepare(
            "SELECT id, account_id, symbol, side, volume, entry_price, sl, tp, opened_ms, comment
             FROM paper_positions WHERE account_id = ?1 ORDER BY id DESC",
        )
        .map_err(crate::storage::sqlite::error)?;
    let rows = stmt
        .query_map([account_id], |r| {
            let symbol: String = r.get(2)?;
            let side: String = r.get(3)?;
            let volume: f64 = r.get(4)?;
            let entry_price: f64 = r.get(5)?;
            let per_unit =
                spec_for(&symbol).and_then(|sp| money_per_unit(sp, currency, live_quotes));
            // Buys exit at the bid, sells at the ask.
            let mark_price = resolve_quote(&symbol, live_quotes)
                .map(|rq| if side == "buy" { rq.bid } else { rq.ask });
            let floating_pnl = mark_price
                .zip(per_unit)
                .map(|(m, u)| pnl_for(u, &side, volume, entry_price, m));
            let margin_used =
                per_unit.map_or(0.0, |u| margin_for(u, volume, entry_price, leverage));
            Ok(PaperPosition {
                id: r.get(0)?,
                account_id: r.get(1)?,
                symbol,
                side,
                volume,
                entry_price,
                mark_price,
                sl: r.get(6)?,
                tp: r.get(7)?,
                floating_pnl,
                margin_used,
                opened_ms: r.get(8)?,
                comment: r.get(9)?,
            })
        })
        .map_err(crate::storage::sqlite::error)?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(crate::storage::sqlite::error)
}

fn load_orders(sq: &rusqlite::Connection, account_id: i64) -> Result<Vec<PaperOrder>> {
    let mut stmt = sq
        .prepare(
            "SELECT id, account_id, symbol, kind, volume, price, sl, tp, created_ms, comment
             FROM paper_orders WHERE account_id = ?1 ORDER BY id DESC",
        )
        .map_err(crate::storage::sqlite::error)?;
    let rows = stmt
        .query_map([account_id], |r| {
            Ok(PaperOrder {
                id: r.get(0)?,
                account_id: r.get(1)?,
                symbol: r.get(2)?,
                kind: r.get(3)?,
                volume: r.get(4)?,
                price: r.get(5)?,
                sl: r.get(6)?,
                tp: r.get(7)?,
                created_ms: r.get(8)?,
                comment: r.get(9)?,
            })
        })
        .map_err(crate::storage::sqlite::error)?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(crate::storage::sqlite::error)
}

fn load_recent_trades(
    sq: &rusqlite::Connection,
    account_id: i64,
    now_ms: i64,
) -> Result<(Vec<PaperTrade>, i64)> {
    // Rules count trades over days and a week, so those are all here, and never fewer than the last 40.
    const MOST: i64 = 1_000;
    let since = now_ms - 8 * 86_400_000;
    let week: i64 = sq
        .query_row(
            "SELECT count(*) FROM paper_trades WHERE account_id = ?1 AND closed_ms >= ?2",
            [account_id, since],
            |r| r.get(0),
        )
        .map_err(crate::storage::sqlite::error)?;
    let limit = week.clamp(40, MOST);
    let mut stmt = sq
        .prepare(
            "SELECT id, account_id, symbol, side, volume, entry_price, exit_price, sl, tp, pnl, r_multiple, reason, opened_ms, closed_ms
             FROM paper_trades WHERE account_id = ?1 ORDER BY closed_ms DESC, id DESC LIMIT ?2",
        )
        .map_err(crate::storage::sqlite::error)?;
    let rows = stmt
        .query_map(rusqlite::params![account_id, limit], |r| {
            Ok(PaperTrade {
                id: r.get(0)?,
                account_id: r.get(1)?,
                symbol: r.get(2)?,
                side: r.get(3)?,
                volume: r.get(4)?,
                entry_price: r.get(5)?,
                exit_price: r.get(6)?,
                sl: r.get(7)?,
                tp: r.get(8)?,
                pnl: r.get(9)?,
                r_multiple: r.get(10)?,
                reason: r.get(11)?,
                opened_ms: r.get(12)?,
                closed_ms: r.get(13)?,
            })
        })
        .map_err(crate::storage::sqlite::error)?;
    let trades = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(crate::storage::sqlite::error)?;
    let all_since = match trades.last() {
        _ if (trades.len() as i64) < limit => 0,
        // Others may have closed in the same millisecond as the oldest one here.
        Some(oldest) if week > MOST => oldest.closed_ms + 1,
        _ => since,
    };
    Ok((trades, all_since))
}

/// Rules that cannot be read are an error, never "no rules".
fn stored_json(column: usize, raw: &str) -> rusqlite::Result<Value> {
    serde_json::from_str(raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

/// The rules and settings of one of the member's paper accounts; none if it is not theirs.
pub fn config(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
) -> std::result::Result<Option<PaperConfig>, String> {
    use rusqlite::OptionalExtension;
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    sq.query_row(
        "SELECT config_version, settings_json, rulebook_json FROM paper_accounts
         WHERE id = ?1 AND tenant_id = ?2 AND user_id = ?3",
        rusqlite::params![account_id, tenant_id, user_id],
        |r| {
            Ok(PaperConfig {
                version: r.get(0)?,
                settings: stored_json(1, &r.get::<_, String>(1)?)?,
                rulebook: stored_json(2, &r.get::<_, String>(2)?)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Saves them over the version the sender last read. `Ok(None)` when another device saved first.
pub fn put_config(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    base_version: i64,
    settings: &Value,
    rulebook: &Value,
) -> std::result::Result<Option<PaperConfig>, String> {
    use crate::account_config as shared;
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let settings = shared::sanitize_settings(settings)?;
    shared::engine_accepts(&settings)
        .map_err(|e| format!("the app would refuse this setup: {e}"))?;
    let rulebook = shared::sanitize_rulebook(rulebook)?;
    let (s, r) = (settings.to_string(), rulebook.to_string());
    if s.len() + r.len() > shared::MAX_PAYLOAD_BYTES {
        return Err("These settings are too large to save.".into());
    }
    let saved = sq
        .execute(
            "UPDATE paper_accounts SET config_version = config_version + 1, settings_json = ?1, rulebook_json = ?2
             WHERE id = ?3 AND tenant_id = ?4 AND user_id = ?5 AND config_version = ?6",
            rusqlite::params![s, r, account_id, tenant_id, user_id, base_version],
        )
        .map_err(|e| e.to_string())?;
    Ok((saved > 0).then_some(PaperConfig {
        version: base_version + 1,
        settings,
        rulebook,
    }))
}

pub fn reset_account(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    now_ms: i64,
) -> Result<bool> {
    let day = utc_day_key(now_ms);
    let n = c.execute(
        q(
            "UPDATE paper_accounts
             SET balance = starting_balance, peak_equity = starting_balance, day_start_equity = starting_balance,
                 day_key = ?4, status = 'active', updated_ms = ?5
             WHERE id = ?1 AND tenant_id = ?2 AND user_id = ?3",
            "UPDATE paper_accounts SET balance = starting_balance, peak_equity = starting_balance,
             day_start_equity = starting_balance, day_key = $p4, status = 'active', updated_ms = $p5
             WHERE id = $p1 AND tenant_id = $p2 AND user_id = $p3",
        ),
        params![account_id, tenant_id, user_id, day, now_ms],
    )?;
    if n == 0 {
        return Ok(false);
    }
    c.execute(
        q(
            "DELETE FROM paper_positions WHERE account_id = ?1 AND user_id = ?2",
            "DELETE paper_positions WHERE account_id = $p1 AND user_id = $p2",
        ),
        params![account_id, user_id],
    )?;
    c.execute(
        q(
            "DELETE FROM paper_orders WHERE account_id = ?1 AND user_id = ?2",
            "DELETE paper_orders WHERE account_id = $p1 AND user_id = $p2",
        ),
        params![account_id, user_id],
    )?;
    Ok(true)
}

pub fn delete_account(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
) -> Result<bool> {
    let n = c.execute(
        q(
            "DELETE FROM paper_accounts WHERE id = ?1 AND tenant_id = ?2 AND user_id = ?3",
            "DELETE paper_accounts WHERE id = $p1 AND tenant_id = $p2 AND user_id = $p3",
        ),
        params![account_id, tenant_id, user_id],
    )?;
    Ok(n > 0)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateAccountInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub balance: Option<f64>,
    #[serde(default)]
    pub starting_balance: Option<f64>,
    #[serde(default)]
    pub leverage: Option<i64>,
    #[serde(default)]
    pub daily_dd_limit_pct: Option<f64>,
    #[serde(default)]
    pub max_dd_limit_pct: Option<f64>,
    #[serde(default)]
    pub profit_target_pct: Option<f64>,
}

pub fn update_account(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    input: &UpdateAccountInput,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> std::result::Result<bool, String> {
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let existing: Option<(String, String, f64, f64, f64, f64, String, i64, f64, f64, f64, String)> = sq
        .query_row(
            "SELECT name, currency, starting_balance, balance, peak_equity, day_start_equity, day_key,
                    leverage, daily_dd_limit_pct, max_dd_limit_pct, profit_target_pct, status
             FROM paper_accounts
             WHERE id = ?1 AND tenant_id = ?2 AND user_id = ?3",
            rusqlite::params![account_id, tenant_id, user_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            },
        )
        .ok();
    let Some((
        cur_name,
        cur_currency,
        cur_starting_balance,
        cur_balance,
        cur_peak,
        cur_day_start,
        cur_day_key,
        cur_leverage,
        cur_daily_dd,
        cur_max_dd,
        cur_target,
        cur_status,
    )) = existing
    else {
        return Ok(false);
    };

    let name = match &input.name {
        Some(n) => {
            let t = n.trim();
            if t.is_empty() || t.len() > 80 {
                return Err("Account name must be 1 to 80 characters.".into());
            }
            t.to_string()
        }
        None => cur_name,
    };
    let currency = match &input.currency {
        Some(cur) => match cur.trim().to_ascii_uppercase().as_str() {
            "GBP" => "GBP".to_string(),
            "EUR" => "EUR".to_string(),
            _ => "USD".to_string(),
        },
        None => cur_currency,
    };
    let leverage = match input.leverage {
        Some(l) => l.clamp(1, 2000),
        None => cur_leverage,
    };
    let daily_dd = input
        .daily_dd_limit_pct
        .map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 50.0)
            } else {
                cur_daily_dd
            }
        })
        .unwrap_or(cur_daily_dd);
    let max_dd = input
        .max_dd_limit_pct
        .map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 90.0)
            } else {
                cur_max_dd
            }
        })
        .unwrap_or(cur_max_dd);
    let target = input
        .profit_target_pct
        .map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 500.0)
            } else {
                cur_target
            }
        })
        .unwrap_or(cur_target);

    let requested_balance = input.balance.or(input.starting_balance);
    let (starting_balance, balance, peak_equity, day_start_equity, day_key, status) =
        if let Some(raw_bal) = requested_balance {
            if !raw_bal.is_finite() || raw_bal < 100.0 || raw_bal > 10_000_000.0 {
                return Err("Account balance must be between 100 and 10,000,000.".into());
            }
            let new_bal = (raw_bal * 100.0).round() / 100.0;
            let positions = load_positions(sq, account_id, &currency, leverage, live_quotes)
                .map_err(|e| e.to_string())?;
            if positions.iter().any(|p| p.floating_pnl.is_none()) {
                return Err(
                    "A position has no live price right now, so the balance can't be changed yet."
                        .into(),
                );
            }
            let floating: f64 = positions.iter().filter_map(|p| p.floating_pnl).sum();
            let new_equity = ((new_bal + floating) * 100.0).round() / 100.0;
            let baseline = new_equity.max(new_bal);
            (
                new_bal,
                new_bal,
                baseline,
                baseline,
                utc_day_key(now_ms),
                "active".to_string(),
            )
        } else {
            (
                cur_starting_balance,
                cur_balance,
                cur_peak,
                cur_day_start,
                cur_day_key,
                cur_status,
            )
        };

    sq.execute(
        "UPDATE paper_accounts
         SET name = ?1, currency = ?2, starting_balance = ?3, balance = ?4,
             peak_equity = ?5, day_start_equity = ?6, day_key = ?7,
             leverage = ?8, daily_dd_limit_pct = ?9, max_dd_limit_pct = ?10,
             profit_target_pct = ?11, status = ?12, updated_ms = ?13
         WHERE id = ?14 AND tenant_id = ?15 AND user_id = ?16",
        rusqlite::params![
            name,
            currency,
            starting_balance,
            balance,
            peak_equity,
            day_start_equity,
            day_key,
            leverage,
            daily_dd,
            max_dd,
            target,
            status,
            now_ms,
            account_id,
            tenant_id,
            user_id,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

#[derive(Debug, Deserialize)]
pub struct PlaceOrderInput {
    pub symbol: String,
    pub side: String,
    #[serde(default)]
    pub volume: f64,
    #[serde(default)]
    pub risk_pct: f64,
    /// Zero or left out is no stop, and the same for the target: neither is demanded.
    #[serde(default)]
    pub sl: f64,
    #[serde(default)]
    pub tp: f64,
    /// The price to wait for; without one the order fills at once.
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    /// Sent by older apps; a fill only ever uses the live quote.
    pub mark_price: Option<f64>,
    #[serde(default)]
    pub comment: String,
    /// The app's own name for this order. Sent again with the same one, it is not placed twice.
    #[serde(default)]
    pub client_mutation_id: Option<String>,
}

impl PlaceOrderInput {
    fn sent(&self) -> String {
        json!([
            self.symbol,
            self.side,
            self.volume,
            self.risk_pct,
            self.sl,
            self.tp,
            self.price,
            self.comment
        ])
        .to_string()
    }
}

/// How long an order's answer is kept for an app that asks again.
const REQUESTS_KEPT_MS: i64 = 30 * 86_400_000;

/// Places an order once, however many times it is sent with the same `client_mutation_id`:
/// the first answer is given again, marked `repeated`.
pub fn place(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    input: &PlaceOrderInput,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> std::result::Result<Value, String> {
    use rusqlite::OptionalExtension;
    let Some(request) = input.client_mutation_id.as_deref() else {
        return open_position(
            c,
            tenant_id,
            user_id,
            account_id,
            input,
            live_quotes,
            now_ms,
        );
    };
    if !(8..=80).contains(&request.len())
        || !request
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
    {
        return Err("client_mutation_id must be 8 to 80 letters, numbers, - _ . or :".into());
    }
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let sent = input.sent();
    let before = sq
        .query_row(
            "SELECT r.sent, r.answer FROM paper_requests r JOIN paper_accounts a ON a.id = r.account_id
             WHERE r.account_id = ?1 AND r.request_id = ?2 AND a.tenant_id = ?3 AND a.user_id = ?4",
            rusqlite::params![account_id, request, tenant_id, user_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((was, answer)) = before {
        if was != sent {
            return Err(
                "That order number was already used for a different order. Nothing was placed."
                    .into(),
            );
        }
        let mut answer: Value = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
        answer["repeated"] = json!(true);
        return Ok(answer);
    }
    // The order and its record are kept together or not at all.
    let tx = sq.unchecked_transaction().map_err(|e| e.to_string())?;
    let answer = open_position(
        c,
        tenant_id,
        user_id,
        account_id,
        input,
        live_quotes,
        now_ms,
    )?;
    tx.execute(
        "DELETE FROM paper_requests WHERE account_id = ?1 AND created_ms < ?2",
        rusqlite::params![account_id, now_ms - REQUESTS_KEPT_MS],
    )
    .and_then(|_| {
        tx.execute(
            "INSERT INTO paper_requests (account_id, request_id, sent, answer, created_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![account_id, request, sent, answer.to_string(), now_ms],
        )
    })
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(answer)
}

fn no_price(symbol: &str) -> String {
    format!("{symbol} has no live price right now. Try again when its market is open.")
}

fn no_rate(sp: &InstrumentSpec, currency: &str) -> String {
    format!(
        "No live {} to {currency} rate right now, so {} can't be valued.",
        sp.quoted_in, sp.symbol
    )
}

/// A stop loses and a target wins, seen from `from`. Zero is none.
fn check_levels(side: &str, from: f64, sl: f64, tp: f64) -> std::result::Result<(), String> {
    if !(sl.is_finite() && tp.is_finite() && sl >= 0.0 && tp >= 0.0) {
        return Err("The stop and target must be prices.".into());
    }
    let (below, above) = if side == "buy" { (sl, tp) } else { (tp, sl) };
    if (below > 0.0 && below >= from) || (above > 0.0 && above <= from) {
        return Err(if side == "buy" {
            "For a buy, the stop goes below the price and the target above it.".into()
        } else {
            "For a sell, the stop goes above the price and the target below it.".to_string()
        });
    }
    Ok(())
}

/// A size as it was sent, or why it cannot go. It is never moved into the range: a price typed as lots would
/// become the largest order there is.
fn sent_size(lots: f64) -> std::result::Result<f64, String> {
    let steps = lots * 100.0;
    if !lots.is_finite() || lots > 100.0 + 1e-9 {
        Err("The most you can enter is 100 lots.".into())
    } else if lots < 0.01 - 1e-9 {
        Err("The least you can enter is 0.01 lots.".into())
    } else if (steps - steps.round()).abs() > 1e-6 {
        Err("The size must go up in steps of 0.01 lots.".into())
    } else {
        Ok(steps.round() / 100.0)
    }
}

pub fn open_position(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    input: &PlaceOrderInput,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> std::result::Result<Value, String> {
    let accounts =
        list_accounts(c, tenant_id, user_id, live_quotes, now_ms).map_err(|e| e.to_string())?;
    let acct = accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "paper account not found".to_string())?;
    if acct.status == "breached" {
        return Err("PropGuard drawdown limit breached on this paper account — reset the account to continue practising.".into());
    }
    let side = match input.side.trim().to_ascii_lowercase().as_str() {
        "buy" => "buy",
        "sell" => "sell",
        _ => return Err("side must be 'buy' or 'sell'".into()),
    };
    let sp = spec_for(&input.symbol)
        .ok_or_else(|| format!("{} is not a paper market.", input.symbol.trim()))?;
    let rq = resolve_quote(sp.symbol, live_quotes).ok_or_else(|| no_price(sp.symbol))?;
    let per_unit = money_per_unit(sp, &acct.currency, live_quotes)
        .ok_or_else(|| no_rate(sp, &acct.currency))?;
    if acct.unpriced > 0 {
        return Err("An open position has no live price right now, so free margin isn't known. Try again when its market is open.".into());
    }
    // Realistic market execution: Buy fills at Ask, Sell fills at Bid.
    let market = if side == "buy" { rq.ask } else { rq.bid };
    let fill = input.price.unwrap_or(market);
    if !(fill.is_finite() && fill > 0.0) {
        return Err("The order needs a price.".into());
    }
    if input.price == Some(market) {
        return Err("That is the price now. Buy or sell at market instead.".into());
    }
    check_levels(side, fill, input.sl, input.tp)?;
    let volume = if input.volume > 0.0 {
        sent_size(input.volume)?
    } else if input.risk_pct > 0.0 && input.sl <= 0.0 {
        return Err("Sizing by risk needs a stop. Add one, or choose a size in lots.".into());
    } else if input.risk_pct > 0.0 {
        if !(0.05..=5.0).contains(&input.risk_pct) {
            return Err("Risk can be from 0.05% to 5% here.".into());
        }
        let v = lots_for_risk(per_unit, acct.equity, input.risk_pct, fill, input.sl);
        if v > 100.0 {
            return Err(format!(
                "That risk works out at {v:.2} lots. The most you can enter is 100 lots."
            ));
        }
        if v < 0.01 {
            return Err(
                "Stop distance is too wide for that risk % on this balance (minimum 0.01 lots)."
                    .into(),
            );
        }
        v
    } else {
        return Err("Provide either a positive lot size or risk_pct.".into());
    };

    let margin_required = margin_for(per_unit, volume, fill, acct.leverage);
    if margin_required > acct.free_margin {
        return Err(format!(
            "Insufficient free margin: {:.2} lots of {} requires {} {:.2} at 1:{} leverage, but only {} {:.2} free margin is available.",
            volume,
            sp.symbol,
            acct.currency,
            margin_required,
            acct.leverage,
            acct.currency,
            acct.free_margin
        ));
    }

    let comment = input.comment.trim().chars().take(120).collect::<String>();
    if input.price.is_some() {
        let Some(sq) = c.sqlite() else {
            return Err("sqlite unavailable".into());
        };
        let kind = match (side, fill < market) {
            ("buy", true) => "buy_limit",
            ("buy", false) => "buy_stop",
            (_, true) => "sell_stop",
            (_, false) => "sell_limit",
        };
        sq.execute(
            "INSERT INTO paper_orders (account_id, tenant_id, user_id, symbol, kind, volume, price, sl, tp, created_ms, comment)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![
                account_id, tenant_id, user_id, sp.symbol, kind, volume, fill, input.sl, input.tp, now_ms, comment
            ],
        )
        .map_err(|e| e.to_string())?;
        return Ok(json!({
            "ok": true,
            "order_id": sq.last_insert_rowid(),
            "symbol": sp.symbol,
            "side": side,
            "kind": kind,
            "volume": volume,
            "price": fill,
            "sl": input.sl,
            "tp": input.tp,
        }));
    }
    c.execute(
        q(
            "INSERT INTO paper_positions (account_id, tenant_id, user_id, symbol, side, volume, entry_price, sl, tp, opened_ms, comment)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            "CREATE paper_positions SET account_id = $p1, tenant_id = $p2, user_id = $p3, symbol = $p4,
             side = $p5, volume = $p6, entry_price = $p7, sl = $p8, tp = $p9, opened_ms = $p10, comment = $p11",
        ),
        params![
            account_id,
            tenant_id,
            user_id,
            sp.symbol,
            side,
            volume,
            fill,
            input.sl,
            input.tp,
            now_ms,
            comment
        ],
    )
    .map_err(|e| e.to_string())?;
    let pos_id = c.sqlite().map(|sq| sq.last_insert_rowid()).unwrap_or(0);
    Ok(json!({
        "ok": true,
        "position_id": pos_id,
        "symbol": sp.symbol,
        "side": side,
        "volume": volume,
        "entry_price": fill,
        "sl": input.sl,
        "tp": input.tp,
        "price_source": rq.source,
    }))
}

/// Moves a waiting order. It must still wait from its new price.
#[allow(clippy::too_many_arguments)]
pub fn modify_order(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    order_id: i64,
    price: Option<f64>,
    sl: Option<f64>,
    tp: Option<f64>,
    live_quotes: &HashMap<String, LiveQuote>,
) -> std::result::Result<Value, String> {
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let (symbol, kind, old_price, old_sl, old_tp): (String, String, f64, f64, f64) = sq
        .query_row(
            "SELECT symbol, kind, price, sl, tp FROM paper_orders WHERE id = ?1 AND account_id = ?2 AND tenant_id = ?3 AND user_id = ?4",
            rusqlite::params![order_id, account_id, tenant_id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(|_| "This order is no longer waiting.".to_string())?;
    let (price, sl, tp) = (
        price.unwrap_or(old_price),
        sl.unwrap_or(old_sl),
        tp.unwrap_or(old_tp),
    );
    if !(price.is_finite() && price > 0.0) {
        return Err("The order needs a price.".into());
    }
    let side = if kind.starts_with("buy") {
        "buy"
    } else {
        "sell"
    };
    check_levels(side, price, sl, tp)?;
    let rq = resolve_quote(&symbol, live_quotes).ok_or_else(|| no_price(&symbol))?;
    if reached(&kind, price, &rq) {
        return Err("The price is already there, so the order would fill at once. Buy or sell at market instead.".into());
    }
    sq.execute(
        "UPDATE paper_orders SET price = ?1, sl = ?2, tp = ?3 WHERE id = ?4",
        rusqlite::params![price, sl, tp, order_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true, "order_id": order_id, "price": price, "sl": sl, "tp": tp }))
}

pub fn cancel_order(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    order_id: i64,
) -> std::result::Result<Value, String> {
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let gone = sq
        .execute(
            "DELETE FROM paper_orders WHERE id = ?1 AND account_id = ?2 AND tenant_id = ?3 AND user_id = ?4",
            rusqlite::params![order_id, account_id, tenant_id, user_id],
        )
        .map_err(|e| e.to_string())?;
    if gone == 0 {
        return Err("This order is no longer waiting.".into());
    }
    Ok(json!({ "ok": true, "order_id": order_id }))
}

/// Whether the market is at a waiting order's price. Buys fill at the ask, sells at the bid.
fn reached(kind: &str, price: f64, rq: &ResolvedQuote) -> bool {
    match kind {
        "buy_limit" => rq.ask <= price,
        "buy_stop" => rq.ask >= price,
        "sell_limit" => rq.bid >= price,
        _ => rq.bid <= price,
    }
}

/// Fills every waiting order whose price has come, at the live price. One the
/// account can no longer afford is dropped, as a broker would.
fn fill_orders(
    c: &Connection,
    sq: &rusqlite::Connection,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> Result<()> {
    let mut stmt = sq
        .prepare(
            "SELECT o.id, o.account_id, o.tenant_id, o.user_id, o.symbol, o.kind, o.volume, o.price, o.sl, o.tp, o.comment
             FROM paper_orders o JOIN paper_accounts a ON a.id = o.account_id
             WHERE a.status <> 'breached' ORDER BY o.id",
        )
        .map_err(crate::storage::sqlite::error)?;
    type Waiting = (
        i64,
        i64,
        String,
        i64,
        String,
        String,
        f64,
        f64,
        f64,
        f64,
        String,
    );
    let waiting: Vec<Waiting> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
            ))
        })
        .map_err(crate::storage::sqlite::error)?
        .collect::<rusqlite::Result<_>>()
        .map_err(crate::storage::sqlite::error)?;
    for (id, account, tenant, user, symbol, kind, volume, price, sl, tp, comment) in waiting {
        let Some(rq) = resolve_quote(&symbol, live_quotes) else {
            continue;
        };
        if !reached(&kind, price, &rq) {
            continue;
        }
        let side = if kind.starts_with("buy") {
            "buy"
        } else {
            "sell"
        };
        // A price that jumped past the stop or target fills without it and gets
        // it back below, so the next look closes the trade as a broker would.
        let input = PlaceOrderInput {
            symbol,
            side: side.into(),
            volume,
            risk_pct: 0.0,
            sl: 0.0,
            tp: 0.0,
            price: None,
            mark_price: None,
            comment,
            client_mutation_id: None,
        };
        let opened = match open_position(c, &tenant, user, account, &input, live_quotes, now_ms) {
            Ok(opened) => opened,
            // Not judged without every price it needs; it waits.
            Err(e) if e.contains("live") => continue,
            Err(_) => json!({}),
        };
        if let Some(position) = opened["position_id"].as_i64() {
            sq.execute(
                "UPDATE paper_positions SET sl = ?1, tp = ?2 WHERE id = ?3",
                rusqlite::params![sl, tp, position],
            )
            .map_err(crate::storage::sqlite::error)?;
        }
        sq.execute("DELETE FROM paper_orders WHERE id = ?1", [id])
            .map_err(crate::storage::sqlite::error)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn modify_position(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    pos_id: i64,
    sl: Option<f64>,
    tp: Option<f64>,
    move_to_be: bool,
    live_quotes: &HashMap<String, LiveQuote>,
) -> std::result::Result<Value, String> {
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let (entry, cur_sl, cur_tp, symbol, side): (f64, f64, f64, String, String) = sq
        .query_row(
            "SELECT entry_price, sl, tp, symbol, side FROM paper_positions WHERE id = ?1 AND account_id = ?2 AND tenant_id = ?3 AND user_id = ?4",
            rusqlite::params![pos_id, account_id, tenant_id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(|_| "paper position not found".to_string())?;

    let new_sl = if move_to_be {
        entry
    } else {
        sl.unwrap_or(cur_sl)
    };
    let new_tp = tp.unwrap_or(cur_tp);
    // Only what is moved is checked, against where the trade would close now.
    let moved = |new: f64, old: f64| if new == old { 0.0 } else { new };
    let (sl_moved, tp_moved) = (moved(new_sl, cur_sl), moved(new_tp, cur_tp));
    if sl_moved != 0.0 || tp_moved != 0.0 {
        let rq = resolve_quote(&symbol, live_quotes).ok_or_else(|| no_price(&symbol))?;
        let exit = if side == "buy" { rq.bid } else { rq.ask };
        if move_to_be && check_levels(&side, exit, sl_moved, 0.0).is_err() {
            return Err(
                "This trade is not in profit, so its stop can't go to breakeven yet.".into(),
            );
        }
        check_levels(&side, exit, sl_moved, tp_moved)?;
    }
    sq.execute(
        "UPDATE paper_positions SET sl = ?1, tp = ?2 WHERE id = ?3 AND user_id = ?4",
        rusqlite::params![new_sl, new_tp, pos_id, user_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true, "position_id": pos_id, "sl": new_sl, "tp": new_tp }))
}

/// Closes at the live quote, or at `limit` (a take profit the live quote has reached).
pub fn close_position(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    pos_id: i64,
    close_pct: f64,
    limit: Option<f64>,
    reason: &str,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> std::result::Result<Value, String> {
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let (symbol, side, volume, entry, sl, tp, opened_ms): (
        String,
        String,
        f64,
        f64,
        f64,
        f64,
        i64,
    ) = sq
        .query_row(
            "SELECT symbol, side, volume, entry_price, sl, tp, opened_ms
             FROM paper_positions
             WHERE id = ?1 AND account_id = ?2 AND tenant_id = ?3 AND user_id = ?4",
            rusqlite::params![pos_id, account_id, tenant_id, user_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .map_err(|_| "paper position not found".to_string())?;

    let pct = close_pct.clamp(0.001, 100.0);
    let close_vol = if pct >= 99.5 {
        volume
    } else {
        // A hair over, so 0.29 lots is not cut to 0.28 by the way it is stored.
        ((volume * pct + 1e-6).floor() / 100.0)
            .max(0.01)
            .min(volume)
    };
    let remaining = ((volume - close_vol) * 100.0).round() / 100.0;
    let sp = spec_for(&symbol).ok_or_else(|| format!("{symbol} is not a paper market."))?;
    let currency: String = sq
        .query_row(
            "SELECT currency FROM paper_accounts WHERE id = ?1",
            [account_id],
            |r| r.get(0),
        )
        .map_err(|_| "paper account not found".to_string())?;
    let rq = resolve_quote(sp.symbol, live_quotes).ok_or_else(|| no_price(sp.symbol))?;
    let per_unit =
        money_per_unit(sp, &currency, live_quotes).ok_or_else(|| no_rate(sp, &currency))?;
    let exit_px = limit.unwrap_or(if side == "buy" { rq.bid } else { rq.ask });
    let pnl = pnl_for(per_unit, &side, close_vol, entry, exit_px);
    let risk_dist = (entry - sl).abs();
    let r_mult = if sl > 0.0 && risk_dist > 0.0 {
        let sign = if side == "buy" { 1.0 } else { -1.0 };
        (((exit_px - entry) * sign / risk_dist) * 100.0).round() / 100.0
    } else {
        0.0
    };

    if remaining <= 0.001 {
        sq.execute("DELETE FROM paper_positions WHERE id = ?1", [pos_id])
            .map_err(|e| e.to_string())?;
    } else {
        sq.execute(
            "UPDATE paper_positions SET volume = ?1 WHERE id = ?2",
            rusqlite::params![remaining, pos_id],
        )
        .map_err(|e| e.to_string())?;
    }
    sq.execute(
        "INSERT INTO paper_trades
         (account_id, tenant_id, user_id, symbol, side, volume, entry_price, exit_price, sl, tp, pnl, r_multiple, reason, opened_ms, closed_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        rusqlite::params![
            account_id, tenant_id, user_id, symbol, side, close_vol, entry, exit_px, sl, tp, pnl, r_mult,
            if reason.trim().is_empty() { "Manual close" } else { reason.trim() },
            opened_ms, now_ms
        ],
    )
    .map_err(|e| e.to_string())?;
    sq.execute(
        "UPDATE paper_accounts
         SET balance = balance + ?1,
             peak_equity = MAX(peak_equity, balance + ?1),
             updated_ms = ?2
         WHERE id = ?3",
        rusqlite::params![pnl, now_ms, account_id],
    )
    .map_err(|e| e.to_string())?;

    Ok(json!({
        "ok": true,
        "closed_volume": close_vol,
        "remaining_volume": remaining,
        "exit_price": exit_px,
        "pnl": pnl,
        "r_multiple": r_mult,
    }))
}

/// Server-side 24/7 Paper Execution & PropGuard loop (called every 5s from Hub).
/// Evaluates all open paper positions against live Bid/Ask quotes:
///   1. Auto-triggers Stop Loss or Take Profit when crossed.
///   2. Auto-flattens and marks account `breached` if Daily or Max DD limit is hit.
///   3. Marks account `passed` when profit target is reached.
pub fn evaluate_open_positions(
    c: &Connection,
    live_quotes: &HashMap<String, LiveQuote>,
    now_ms: i64,
) -> Result<usize> {
    if live_quotes.is_empty() {
        return Ok(0);
    }
    let Some(sq) = c.sqlite() else {
        return Ok(0);
    };
    fill_orders(c, sq, live_quotes, now_ms)?;
    // Stops and targets hold on every account, also one that has reached its goal.
    let mut stmt = sq
        .prepare(
            "SELECT id, account_id, tenant_id, user_id, symbol, side, sl, tp FROM paper_positions",
        )
        .map_err(crate::storage::sqlite::error)?;
    let open_rows: Vec<(i64, i64, String, i64, String, String, f64, f64)> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .map_err(crate::storage::sqlite::error)?
        .collect::<rusqlite::Result<_>>()
        .map_err(crate::storage::sqlite::error)?;

    let mut closed_count = 0usize;
    for (pos_id, acct_id, tenant_id, user_id, symbol, side, sl, tp) in open_rows {
        let Some(rq) = resolve_quote(&symbol, live_quotes) else {
            continue;
        };
        let exit_px = if side == "buy" { rq.bid } else { rq.ask };
        let hit_sl = if side == "buy" {
            sl > 0.0 && exit_px <= sl
        } else {
            sl > 0.0 && exit_px >= sl
        };
        let hit_tp = if side == "buy" {
            tp > 0.0 && exit_px >= tp
        } else {
            tp > 0.0 && exit_px <= tp
        };
        // A stop is filled at the price there is, a take profit at its own.
        let done = if hit_sl {
            close_position(
                c,
                &tenant_id,
                user_id,
                acct_id,
                pos_id,
                100.0,
                None,
                "Stop Loss hit (live)",
                live_quotes,
                now_ms,
            )
        } else if hit_tp {
            close_position(
                c,
                &tenant_id,
                user_id,
                acct_id,
                pos_id,
                100.0,
                Some(tp),
                "Take Profit hit (live)",
                live_quotes,
                now_ms,
            )
        } else {
            continue;
        };
        closed_count += usize::from(done.is_ok());
    }

    // PropGuard daily/max DD & profit target enforcement on all active accounts with limits
    let mut astmt = sq
        .prepare(
            "SELECT id, tenant_id, user_id, currency, starting_balance, balance, peak_equity, day_start_equity, day_key,
                    daily_dd_limit_pct, max_dd_limit_pct, profit_target_pct
             FROM paper_accounts
             WHERE status = 'active' AND (daily_dd_limit_pct > 0 OR max_dd_limit_pct > 0 OR profit_target_pct > 0)",
        )
        .map_err(crate::storage::sqlite::error)?;
    let active_accts: Vec<(
        i64,
        String,
        i64,
        String,
        f64,
        f64,
        f64,
        f64,
        String,
        f64,
        f64,
        f64,
    )> = astmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
            ))
        })
        .map_err(crate::storage::sqlite::error)?
        .collect::<rusqlite::Result<_>>()
        .map_err(crate::storage::sqlite::error)?;

    let today = utc_day_key(now_ms);
    for (aid, tid, uid, currency, start_bal, bal, peak, day_start, day_key, d_lim, m_lim, p_tgt) in
        active_accts
    {
        let positions = load_positions(sq, aid, &currency, 100, live_quotes)?;
        if positions.iter().any(|p| p.floating_pnl.is_none()) {
            continue;
        }
        let floating: f64 = positions.iter().filter_map(|p| p.floating_pnl).sum();
        let eq = bal + floating;
        let eff_day_start = if day_key == today { day_start } else { eq };
        let eff_peak = peak.max(eq);
        let daily_dd = if eff_day_start > 0.0 {
            ((eff_day_start - eq) / eff_day_start) * 100.0
        } else {
            0.0
        };
        let max_dd = if eff_peak > 0.0 {
            ((eff_peak - eq) / eff_peak) * 100.0
        } else {
            0.0
        };
        let prof_pct = if start_bal > 0.0 {
            ((eq - start_bal) / start_bal) * 100.0
        } else {
            0.0
        };

        if (d_lim > 0.0 && daily_dd >= d_lim) || (m_lim > 0.0 && max_dd >= m_lim) {
            for pos in &positions {
                let _ = close_position(
                    c,
                    &tid,
                    uid,
                    aid,
                    pos.id,
                    100.0,
                    None,
                    "PropGuard DD breach flatten",
                    live_quotes,
                    now_ms,
                );
                closed_count += 1;
            }
            sq.execute("DELETE FROM paper_orders WHERE account_id = ?1", [aid])
                .map_err(crate::storage::sqlite::error)?;
            sq.execute(
                "UPDATE paper_accounts SET status = 'breached', updated_ms = ?1 WHERE id = ?2",
                rusqlite::params![now_ms, aid],
            )
            .map_err(crate::storage::sqlite::error)?;
        } else if p_tgt > 0.0 && prof_pct >= p_tgt {
            sq.execute(
                "UPDATE paper_accounts SET status = 'passed', updated_ms = ?1 WHERE id = ?2",
                rusqlite::params![now_ms, aid],
            )
            .map_err(crate::storage::sqlite::error)?;
        } else if day_key != today {
            sq.execute(
                "UPDATE paper_accounts SET day_start_equity = ?1, day_key = ?2, peak_equity = ?3 WHERE id = ?4",
                rusqlite::params![eq, today, eff_peak, aid],
            )
            .map_err(crate::storage::sqlite::error)?;
        }
    }

    Ok(closed_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(bid: f64, ask: f64) -> LiveQuote {
        LiveQuote {
            bid,
            ask,
            mid: (bid + ask) * 0.5,
            at_ms: 1_000_000,
            source: "live_broker_feed",
        }
    }

    #[test]
    fn paper_account_full_lifecycle_propguard_be_partial_and_reset() {
        let c = crate::db::open_in_memory().unwrap();
        let uid =
            crate::store::create_user(&c, "talyon", "paper@test.invalid", "Paper", "h", "customer")
                .unwrap();
        let mut live = HashMap::new();
        live.insert("XAUUSD".into(), quote(2649.88, 2650.12));

        let acct_id = create_account(
            &c,
            "talyon",
            uid,
            &CreateAccountInput {
                name: "100k Prop Practice".into(),
                currency: "USD".into(),
                starting_balance: 100_000.0,
                leverage: 100,
                daily_dd_limit_pct: 5.0,
                max_dd_limit_pct: 10.0,
                profit_target_pct: 8.0,
            },
            1_000_000,
        )
        .unwrap();

        let opened = open_position(
            &c,
            "talyon",
            uid,
            acct_id,
            &PlaceOrderInput {
                symbol: "XAUUSD".into(),
                side: "buy".into(),
                volume: 0.0,
                risk_pct: 1.0,
                sl: 2640.0,
                tp: 2670.0,
                price: None,
                mark_price: None,
                comment: "London sweep".into(),
                client_mutation_id: None,
            },
            &live,
            1_001_000,
        )
        .unwrap();
        let pos_id = opened["position_id"].as_i64().unwrap();
        assert_eq!(opened["price_source"], "live_broker_feed");
        assert!(opened["volume"].as_f64().unwrap() >= 0.95);

        let be = modify_position(&c, "talyon", uid, acct_id, pos_id, None, None, true, &live);
        assert!(be.unwrap_err().contains("not in profit"));
        live.insert("XAUUSD".into(), quote(2655.0, 2655.2));
        let be =
            modify_position(&c, "talyon", uid, acct_id, pos_id, None, None, true, &live).unwrap();
        assert!(
            (be["sl"].as_f64().unwrap() - opened["entry_price"].as_f64().unwrap()).abs() < 1e-6
        );

        live.insert("XAUUSD".into(), quote(2665.0, 2665.2));
        let part = close_position(
            &c,
            "talyon",
            uid,
            acct_id,
            pos_id,
            50.0,
            None,
            "TP1 partial",
            &live,
            1_002_000,
        )
        .unwrap();
        assert!(part["pnl"].as_f64().unwrap() > 500.0);
        assert!(part["remaining_volume"].as_f64().unwrap() > 0.4);

        live.insert("XAUUSD".into(), quote(2670.0, 2670.2));
        let full = close_position(
            &c,
            "talyon",
            uid,
            acct_id,
            pos_id,
            100.0,
            None,
            "TP2 target",
            &live,
            1_003_000,
        )
        .unwrap();
        assert!(full["remaining_volume"].as_f64().unwrap() <= 0.001);

        let list = list_accounts(&c, "talyon", uid, &live, 1_004_000).unwrap();
        assert!(list[0].balance > 101_000.0);
        assert_eq!(list[0].recent_trades.len(), 2);

        assert!(reset_account(&c, "talyon", uid, acct_id, 1_005_000).unwrap());
        let after = list_accounts(&c, "talyon", uid, &live, 1_006_000).unwrap();
        assert!((after[0].balance - 100_000.0).abs() < 1e-6);
    }

    #[test]
    fn auto_executes_stop_loss_take_profit_and_propguard_breach_from_live_quotes() {
        let c = crate::db::open_in_memory().unwrap();
        let uid =
            crate::store::create_user(&c, "talyon", "auto@test.invalid", "Auto", "h", "customer")
                .unwrap();
        let mut live = HashMap::new();
        live.insert("EURUSD".into(), quote(1.0849, 1.0851));

        let acct_id = create_account(
            &c,
            "talyon",
            uid,
            &CreateAccountInput {
                name: "FX Multi-Asset Paper".into(),
                currency: "USD".into(),
                starting_balance: 10_000.0,
                leverage: 100,
                daily_dd_limit_pct: 5.0,
                max_dd_limit_pct: 10.0,
                profit_target_pct: 8.0,
            },
            1_000_000,
        )
        .unwrap();

        open_position(
            &c,
            "talyon",
            uid,
            acct_id,
            &PlaceOrderInput {
                symbol: "EURUSD".into(),
                side: "buy".into(),
                volume: 0.5,
                risk_pct: 0.0,
                sl: 1.0820,
                tp: 1.0900,
                price: None,
                mark_price: None,
                comment: "FX breakout".into(),
                client_mutation_id: None,
            },
            &live,
            1_001_000,
        )
        .unwrap();

        // Live Bid surges past TP (1.0905 >= 1.0900) -> server-side executor auto-closes at TP!
        live.insert("EURUSD".into(), quote(1.0905, 1.0907));
        let closed = evaluate_open_positions(&c, &live, 1_002_000).unwrap();
        assert_eq!(closed, 1);

        let list = list_accounts(&c, "talyon", uid, &live, 1_003_000).unwrap();
        assert_eq!(list[0].positions.len(), 0);
        assert_eq!(list[0].recent_trades.len(), 1);
        assert_eq!(list[0].recent_trades[0].reason, "Take Profit hit (live)");
        assert!(list[0].balance > 10_200.0);
    }

    #[test]
    fn nothing_is_priced_without_a_live_quote() {
        let c = crate::db::open_in_memory().unwrap();
        let uid =
            crate::store::create_user(&c, "talyon", "real@test.invalid", "Real", "h", "customer")
                .unwrap();
        let input: CreateAccountInput = serde_json::from_value(
            json!({"name": "GBP", "currency": "GBP", "daily_dd_limit_pct": 1.0}),
        )
        .unwrap();
        let acct = create_account(&c, "talyon", uid, &input, 1_000_000).unwrap();
        let order = |symbol: &str| PlaceOrderInput {
            symbol: symbol.into(),
            side: "buy".into(),
            volume: 0.1,
            risk_pct: 0.0,
            sl: 100.0,
            tp: 200.0,
            price: None,
            mark_price: Some(150.0),
            comment: String::new(),
            client_mutation_id: None,
        };
        let mut live = HashMap::new();
        assert!(quotes_json(&live).is_empty());
        let open = |symbol: &str, live: &HashMap<String, LiveQuote>| {
            open_position(&c, "talyon", uid, acct, &order(symbol), live, 1_000_000)
        };
        assert!(open("USDJPY", &live).unwrap_err().contains("no live price"));
        assert!(open("NOTREAL", &live).is_err());
        live.insert("USDJPY".into(), quote(150.0, 150.0));
        assert!(open("USDJPY", &live).unwrap_err().contains("JPY to GBP"));
        live.insert("GBPUSD".into(), quote(1.25, 1.25));
        let pos = open("USDJPY", &live).unwrap()["position_id"]
            .as_i64()
            .unwrap();

        // 10,000 units x 1 yen = 10,000 yen; / 151 / 1.25 in pounds.
        live.insert("USDJPY".into(), quote(151.0, 151.0));
        let a = &list_accounts(&c, "talyon", uid, &live, 1_000_000).unwrap()[0];
        assert_eq!(a.floating_pnl, 52.98);

        // The market goes quiet: no mark, no judgement, no close.
        live.remove("USDJPY");
        evaluate_open_positions(&c, &live, 1_000_000).unwrap();
        let a = &list_accounts(&c, "talyon", uid, &live, 1_000_000).unwrap()[0];
        assert_eq!(
            (a.unpriced, a.positions[0].mark_price, a.status.as_str()),
            (1, None, "active")
        );
        assert!(
            close_position(
                &c, "talyon", uid, acct, pos, 100.0, None, "", &live, 1_000_000
            )
            .is_err()
        );

        // A stop gapped through fills at the price there is.
        live.insert("USDJPY".into(), quote(90.0, 90.0));
        assert_eq!(evaluate_open_positions(&c, &live, 1_000_000).unwrap(), 1);
        assert_eq!(
            list_accounts(&c, "talyon", uid, &live, 1_000_000).unwrap()[0].recent_trades[0]
                .exit_price,
            90.0
        );
    }

    #[test]
    fn a_stop_is_never_demanded_and_orders_wait_for_their_price() {
        let c = crate::db::open_in_memory().unwrap();
        let uid =
            crate::store::create_user(&c, "talyon", "free@test.invalid", "Free", "h", "customer")
                .unwrap();
        let input: CreateAccountInput =
            serde_json::from_value(json!({"name": "Free", "profit_target_pct": 1.0})).unwrap();
        let acct = create_account(&c, "talyon", uid, &input, 1_000).unwrap();
        let mut live = HashMap::from([("EURUSD".to_string(), quote(1.1000, 1.1002))]);
        let order = |body: Value| serde_json::from_value::<PlaceOrderInput>(body).unwrap();
        let place = |body: Value, live: &HashMap<String, LiveQuote>| {
            open_position(&c, "talyon", uid, acct, &order(body), live, 1_000)
        };
        let see = |live: &HashMap<String, LiveQuote>| {
            list_accounts(&c, "talyon", uid, live, 1_000)
                .unwrap()
                .remove(0)
        };
        let market = json!({"symbol": "EURUSD", "side": "buy", "volume": 0.1});

        // A size is taken as it was sent, or refused with the reason. A price typed as lots once became 100.
        for (volume, why) in [
            (59990.29, "The most you can enter is 100 lots."),
            (0.001, "The least you can enter is 0.01 lots."),
            (0.015, "The size must go up in steps of 0.01 lots."),
        ] {
            let mut odd = market.clone();
            odd["volume"] = json!(volume);
            assert_eq!(place(odd, &live).unwrap_err(), why);
        }
        assert_eq!(sent_size(0.29), Ok(0.29));
        let risk = |risk_pct: f64, sl: f64| {
            place(
                json!({"symbol": "EURUSD", "side": "buy", "risk_pct": risk_pct, "sl": sl}),
                &live,
            )
            .unwrap_err()
        };
        assert_eq!(risk(10.0, 1.09), "Risk can be from 0.05% to 5% here.");
        assert!(risk(5.0, 1.10019).contains("The most you can enter is 100 lots."));

        // No stop, no target: opened, and closed with no made-up R.
        let id = place(market.clone(), &live).unwrap()["position_id"]
            .as_i64()
            .unwrap();
        assert_eq!(
            (see(&live).positions[0].sl, see(&live).positions[0].tp),
            (0.0, 0.0)
        );
        let done =
            close_position(&c, "talyon", uid, acct, id, 100.0, None, "", &live, 1_000).unwrap();
        assert_eq!(done["r_multiple"], 0.0);
        let by_risk = json!({"symbol": "EURUSD", "side": "buy", "risk_pct": 1.0});
        assert!(place(by_risk, &live).unwrap_err().contains("needs a stop"));

        // The kind follows from the price, and the order waits for it.
        let at = |side: &str, price: f64| json!({"symbol": "EURUSD", "side": side, "volume": 0.1, "price": price, "sl": if side == "buy" { price - 0.01 } else { 0.0 }});
        for (side, price, kind) in [
            ("buy", 1.09, "buy_limit"),
            ("buy", 1.12, "buy_stop"),
            ("sell", 1.13, "sell_limit"),
            ("sell", 1.08, "sell_stop"),
        ] {
            assert_eq!(place(at(side, price), &live).unwrap()["kind"], kind);
        }
        evaluate_open_positions(&c, &live, 2_000).unwrap();
        assert_eq!(
            (see(&live).orders.len(), see(&live).positions.len()),
            (4, 0)
        );
        let limit = see(&live).orders.last().unwrap().id;
        let shift = |price: f64, live: &HashMap<String, LiveQuote>| {
            modify_order(
                &c,
                "talyon",
                uid,
                acct,
                limit,
                Some(price),
                None,
                None,
                live,
            )
        };
        assert!(shift(1.105, &live).unwrap_err().contains("already there"));
        assert_eq!(shift(1.095, &live).unwrap()["price"], 1.095);
        assert!(modify_order(&c, "talyon", uid + 1, acct, limit, None, None, None, &live).is_err());
        assert!(cancel_order(&c, "talyon", uid + 1, acct, limit).is_err());

        live.insert("EURUSD".into(), quote(1.0947, 1.0949));
        evaluate_open_positions(&c, &live, 3_000).unwrap();
        let now = see(&live);
        assert_eq!(now.orders.len(), 3);
        assert_eq!(now.positions[0].entry_price, 1.0949);
        assert!((now.positions[0].sl - 1.08).abs() < 1e-9);

        // An account that has reached its goal still keeps its stops.
        live.insert("EURUSD".into(), quote(1.1100, 1.1102));
        evaluate_open_positions(&c, &live, 4_000).unwrap();
        assert_eq!(see(&live).status, "passed");
        live.insert("EURUSD".into(), quote(1.0799, 1.0801));
        assert_eq!(evaluate_open_positions(&c, &live, 5_000).unwrap(), 1);
        assert!(see(&live).positions.iter().all(|p| p.side == "sell"));

        let left = see(&live).orders[0].id;
        cancel_order(&c, "talyon", uid, acct, left).unwrap();
        reset_account(&c, "talyon", uid, acct, 6_000).unwrap();
        assert!(see(&live).orders.is_empty() && see(&live).positions.is_empty());
    }

    #[test]
    fn a_paper_account_keeps_its_own_rules() {
        let c = crate::db::open_in_memory().unwrap();
        let uid =
            crate::store::create_user(&c, "talyon", "rules@test.invalid", "Rules", "h", "customer")
                .unwrap();
        let input: CreateAccountInput =
            serde_json::from_value(json!({"name": "Rules", "currency": "GBP"})).unwrap();
        let acct = create_account(&c, "talyon", uid, &input, 1_000).unwrap();
        let rules = json!([{"id": "stop"}]);
        let put = |base: i64, settings: Value| {
            put_config(&c, "talyon", uid, acct, base, &settings, &rules)
        };
        assert_eq!(config(&c, "talyon", uid, acct).unwrap().unwrap().version, 0);
        assert_eq!(
            put(0, json!({"password": "x"})).unwrap().unwrap().settings,
            json!({})
        );
        assert_eq!(put(0, json!({})).unwrap(), None);
        assert!(put(1, json!({"signal_channels": 5})).is_err());
        let kept = config(&c, "talyon", uid, acct).unwrap().unwrap();
        assert_eq!((kept.version, kept.rulebook), (1, rules.clone()));
        assert_eq!(config(&c, "talyon", uid + 1, acct).unwrap(), None);

        // A yen market needs the yen and pound rates before it can be valued.
        let live = HashMap::from([("GBPUSD".to_string(), quote(1.25, 1.25))]);
        let markets = &list_accounts(&c, "talyon", uid, &live, 1_000).unwrap()[0].markets;
        assert!(markets.iter().all(|m| m.symbol != "USDJPY"));
        let pound = markets.iter().find(|m| m.symbol == "GBPUSD").unwrap();
        assert_eq!((pound.digits, pound.per_unit), (5, 80_000.0));
    }

    #[test]
    fn a_stand_in_market_is_named() {
        assert_eq!(
            quote_note("XAUUSD", "public_market_feed"),
            "PAX Gold token (Kraken)"
        );
        assert_eq!(
            quote_note("XAGUSD", "public_last_price"),
            "COMEX silver future, last price, no spread"
        );
        assert_eq!(
            quote_note("EURUSD", "public_last_price"),
            "last price, no spread"
        );
        assert_eq!(quote_note("XAUUSD", "live_broker_feed"), "");
    }

    #[test]
    fn an_order_sent_twice_is_placed_once() {
        let (c, uid, acct, live) = rig();
        let order = |body: Value| serde_json::from_value::<PlaceOrderInput>(body).unwrap();
        let send =
            |user: i64, body: Value| place(&c, "talyon", user, acct, &order(body), &live, 1_000);
        let count = || {
            let a = list_accounts(&c, "talyon", uid, &live, 1_000)
                .unwrap()
                .remove(0);
            (a.positions.len(), a.orders.len())
        };
        let buy = json!({"symbol": "EURUSD", "side": "buy", "volume": 0.1, "client_mutation_id": "order-0001"});
        let first = send(uid, buy.clone()).unwrap();
        let again = send(uid, buy.clone()).unwrap();
        assert_eq!(
            (&again["position_id"], &again["repeated"]),
            (&first["position_id"], &json!(true))
        );
        assert_eq!(count(), (1, 0));

        // The same number for something else is a mistake, not a second order.
        let mut other = buy.clone();
        other["volume"] = json!(0.2);
        assert!(
            send(uid, other.clone())
                .unwrap_err()
                .contains("different order")
        );
        assert_eq!(count(), (1, 0));
        // One that was refused was never placed, so its number is still free.
        other["client_mutation_id"] = json!("order-0002");
        other["volume"] = json!(100.0);
        assert!(send(uid, other.clone()).is_err());
        other["volume"] = json!(0.1);
        other["price"] = json!(1.09);
        send(uid, other.clone()).unwrap();
        send(uid, other).unwrap();
        assert_eq!(count(), (1, 1));
        // Nobody else can read the answer, and a careless number is refused.
        assert!(
            send(uid + 1, buy.clone())
                .unwrap_err()
                .contains("not found")
        );
        let mut short = buy;
        short["client_mutation_id"] = json!("x");
        assert!(send(uid, short).is_err());
    }

    #[test]
    fn rules_that_cannot_be_read_are_not_no_rules() {
        let (c, uid, acct, _) = rig();
        c.sqlite()
            .unwrap()
            .execute(
                "UPDATE paper_accounts SET rulebook_json = '[{' WHERE id = ?1",
                [acct],
            )
            .unwrap();
        assert!(config(&c, "talyon", uid, acct).is_err());
    }

    #[test]
    fn a_busy_week_of_trades_is_all_there() {
        let (c, uid, acct, live) = rig();
        let now = 20 * 86_400_000;
        let add = |days_ago: i64, n: i64| {
            for _ in 0..n {
                c.sqlite().unwrap().execute(
                    "INSERT INTO paper_trades (account_id, tenant_id, user_id, symbol, side, volume, entry_price, exit_price, sl, tp, pnl, r_multiple, reason, opened_ms, closed_ms)
                     VALUES (?1, 'talyon', ?2, 'EURUSD', 'buy', 0.1, 1.1, 1.1, 0, 0, 0, 0, '', 1, ?3)",
                    [acct, uid, now - days_ago * 86_400_000],
                ).unwrap();
            }
        };
        let see = || {
            let a = list_accounts(&c, "talyon", uid, &live, now)
                .unwrap()
                .remove(0);
            (a.recent_trades.len(), a.trades_since_ms)
        };
        add(10, 5);
        assert_eq!(see(), (5, 0));
        add(2, 60);
        assert_eq!(see(), (60, now - 8 * 86_400_000));
        add(1, 1_000);
        assert_eq!(see(), (1_000, now - 86_400_000 + 1));
    }

    /// A member with one paper account and a live EURUSD price.
    fn rig() -> (Connection, i64, i64, HashMap<String, LiveQuote>) {
        let c = crate::db::open_in_memory().unwrap();
        let uid =
            crate::store::create_user(&c, "talyon", "rig@test.invalid", "Rig", "h", "customer")
                .unwrap();
        let input: CreateAccountInput = serde_json::from_value(json!({"name": "Rig"})).unwrap();
        let acct = create_account(&c, "talyon", uid, &input, 1_000).unwrap();
        let live = HashMap::from([("EURUSD".to_string(), quote(1.1000, 1.1002))]);
        (c, uid, acct, live)
    }
}
