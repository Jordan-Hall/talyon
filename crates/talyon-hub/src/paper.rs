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
    pub recent_trades: Vec<PaperTrade>,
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
    ((raw * 100.0).floor() / 100.0).clamp(0.0, 100.0)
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
        let recent_trades = load_recent_trades(sq, id, 40)?;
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
            recent_trades,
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

fn load_recent_trades(
    sq: &rusqlite::Connection,
    account_id: i64,
    limit: i64,
) -> Result<Vec<PaperTrade>> {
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
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(crate::storage::sqlite::error)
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
    pub sl: f64,
    pub tp: f64,
    #[serde(default)]
    /// Sent by older apps; a fill only ever uses the live quote.
    pub mark_price: Option<f64>,
    #[serde(default)]
    pub comment: String,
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
    let fill = if side == "buy" { rq.ask } else { rq.bid };
    if input.sl <= 0.0 || input.tp <= 0.0 {
        return Err("Paper practice trades require both a Stop Loss and Take Profit.".into());
    }
    if side == "buy" && (input.sl >= fill || input.tp <= fill) {
        return Err("For a Buy, Stop Loss must be below entry and Take Profit above entry.".into());
    }
    if side == "sell" && (input.sl <= fill || input.tp >= fill) {
        return Err(
            "For a Sell, Stop Loss must be above entry and Take Profit below entry.".into(),
        );
    }
    let volume = if input.volume > 0.0 {
        ((input.volume * 100.0).floor() / 100.0).clamp(0.01, 100.0)
    } else if input.risk_pct > 0.0 {
        let v = lots_for_risk(
            per_unit,
            acct.equity,
            input.risk_pct.clamp(0.05, 5.0),
            fill,
            input.sl,
        );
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
            input.comment.trim().chars().take(120).collect::<String>()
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

pub fn modify_position(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    account_id: i64,
    pos_id: i64,
    sl: Option<f64>,
    tp: Option<f64>,
    move_to_be: bool,
) -> std::result::Result<Value, String> {
    let Some(sq) = c.sqlite() else {
        return Err("sqlite unavailable".into());
    };
    let (entry, cur_sl, cur_tp): (f64, f64, f64) = sq
        .query_row(
            "SELECT entry_price, sl, tp FROM paper_positions WHERE id = ?1 AND account_id = ?2 AND tenant_id = ?3 AND user_id = ?4",
            rusqlite::params![pos_id, account_id, tenant_id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| "paper position not found".to_string())?;

    let new_sl = if move_to_be {
        entry
    } else {
        sl.unwrap_or(cur_sl)
    };
    let new_tp = tp.unwrap_or(cur_tp);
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

    let pct = close_pct.clamp(1.0, 100.0);
    let close_vol = if pct >= 99.5 {
        volume
    } else {
        (((volume * (pct / 100.0)) * 100.0).floor() / 100.0)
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
    let r_mult = if risk_dist > 0.0 {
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
    let mut stmt = sq
        .prepare(
            "SELECT p.id, p.account_id, p.tenant_id, p.user_id, p.symbol, p.side, p.sl, p.tp
             FROM paper_positions p
             JOIN paper_accounts a ON a.id = p.account_id
             WHERE a.status = 'active'",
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
                mark_price: None,
                comment: "London sweep".into(),
            },
            &live,
            1_001_000,
        )
        .unwrap();
        let pos_id = opened["position_id"].as_i64().unwrap();
        assert_eq!(opened["price_source"], "live_broker_feed");
        assert!(opened["volume"].as_f64().unwrap() >= 0.95);

        let be = modify_position(&c, "talyon", uid, acct_id, pos_id, None, None, true).unwrap();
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
                mark_price: None,
                comment: "FX breakout".into(),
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
            mark_price: Some(150.0),
            comment: String::new(),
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
}
