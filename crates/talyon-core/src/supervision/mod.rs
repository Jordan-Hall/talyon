//! Native, account-scoped execution supervision. Cost commitments are estimates,
//! not broker-confirmed fees or a promise of positive expectancy.
use crate::model::BrokerResult;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, named_params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

pub mod api;
pub mod transport;

const QUERIES: &str = include_str!("supervision.sql");
fn query(name: &str) -> &'static str {
    static NORMALIZED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let sql = NORMALIZED.get_or_init(|| QUERIES.replace("\r\n", "\n"));
    let marker = format!("-- name: {name}\n");
    sql.split_once(marker.as_str())
        .expect("bundled supervision query missing")
        .1
        .split("\n-- name: ")
        .next()
        .expect("empty bundled supervision query")
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("supervision journal: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("supervision JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("supervision: {0}")]
    Invalid(String),
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct CostModel {
    pub commission_round_trip_per_lot: f64,
    pub slippage_ticks_per_side: f64,
    pub calibrated: bool,
}
impl CostModel {
    fn validate(&self) -> Result<()> {
        for value in [
            self.commission_round_trip_per_lot,
            self.slippage_ticks_per_side,
        ] {
            if !value.is_finite() || value < 0.0 || value >= 1e100 {
                return Err(Error::Invalid(
                    "cost inputs must be finite and nonnegative".into(),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub enabled: bool,
    pub enforce_providers: bool,
    pub max_loss: Option<f64>,
    pub max_drawdown: Option<f64>,
    pub max_cost_total: Option<f64>,
    pub max_cost_hour: Option<f64>,
    pub max_failure_pct: Option<f64>,
    pub window_ms: i64,
    pub min_samples: i64,
    pub max_spread_ticks: Option<f64>,
    /// A target-distance sanity check, NOT a model's expected return.
    pub min_net_target: Option<f64>,
    pub commission_round_trip_per_lot: f64,
    pub slippage_ticks_per_side: f64,
    /// The operator explicitly supplied a cost model for this broker/instrument.
    pub costs_calibrated: bool,
    /// Exact broker symbols; gold and BTC need not share commission/slippage.
    pub instrument_costs: BTreeMap<String, CostModel>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: false,
            enforce_providers: false,
            max_loss: None,
            max_drawdown: None,
            max_cost_total: None,
            max_cost_hour: None,
            max_failure_pct: None,
            window_ms: 300_000,
            min_samples: 10,
            max_spread_ticks: None,
            min_net_target: None,
            commission_round_trip_per_lot: 0.0,
            slippage_ticks_per_side: 0.0,
            costs_calibrated: false,
            instrument_costs: BTreeMap::new(),
        }
    }
}
impl Policy {
    pub fn cost_model(&self, symbol: &str) -> CostModel {
        self.instrument_costs
            .get(symbol)
            .cloned()
            .unwrap_or(CostModel {
                commission_round_trip_per_lot: self.commission_round_trip_per_lot,
                slippage_ticks_per_side: self.slippage_ticks_per_side,
                calibrated: self.costs_calibrated,
            })
    }
    fn checks_costs(&self) -> bool {
        self.max_cost_total.is_some()
            || self.max_cost_hour.is_some()
            || self.min_net_target.is_some()
    }
    pub fn validate(&self) -> Result<()> {
        for value in [
            self.max_loss,
            self.max_drawdown,
            self.max_cost_total,
            self.max_cost_hour,
            self.max_failure_pct,
            self.max_spread_ticks,
        ]
        .into_iter()
        .flatten()
        {
            if !value.is_finite() || value <= 0.0 || value >= 1e100 {
                return Err(Error::Invalid(
                    "limits must be finite and positive; use null to disable".into(),
                ));
            }
        }
        if self.max_drawdown.is_some_and(|v| v > 100.0)
            || self.max_failure_pct.is_some_and(|v| v > 100.0)
            || !(1_000..=86_400_000).contains(&self.window_ms)
            || !(1..=10_000).contains(&self.min_samples)
        {
            return Err(Error::Invalid(
                "invalid percentage or failure window".into(),
            ));
        }
        if self
            .min_net_target
            .is_some_and(|v| !v.is_finite() || v < 0.0 || v >= 1e100)
        {
            return Err(Error::Invalid(
                "net target floor must be finite and nonnegative".into(),
            ));
        }
        self.cost_model("").validate()?;
        for (symbol, cost) in &self.instrument_costs {
            if symbol.trim().is_empty() || symbol.len() > 128 {
                return Err(Error::Invalid("invalid cost-model symbol".into()));
            }
            cost.validate()?;
        }
        if self.enabled
            && self.checks_costs()
            && !self.costs_calibrated
            && !self.instrument_costs.values().any(|model| model.calibrated)
        {
            return Err(Error::Invalid(
                "calibrate the broker cost model before enforcing cost limits".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub policy: Policy,
    pub baseline_equity: f64,
    pub equity: f64,
    pub peak_equity: f64,
    pub source_ms: i64,
    pub clock_ms: i64,
    pub paused: bool,
    pub pause_reason: String,
    pub hard_stop: Option<String>,
    pub revision: i64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Estimate {
    pub estimated_cost_cash: f64,
    pub risk_cash: f64,
    pub spread_ticks: f64,
    pub net_target_cash: Option<f64>,
    pub costs_calibrated: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    pub estimated_committed_total: f64,
    pub estimated_committed_hour: f64,
    pub estimated_unconfirmed_cost: f64,
    pub unresolved: i64,
    pub recent_samples: i64,
    pub recent_failures: i64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    pub mutation_id: String,
    pub at_ms: i64,
    pub reason: String,
    pub origin: String,
    pub estimated_cost_cash: f64,
    pub risk_cash: f64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub account_key: String,
    pub account: Account,
    pub metrics: Metrics,
    pub recent_decisions: Vec<Decision>,
    pub unresolved_ids: Vec<String>,
}
pub enum Prepared {
    Fresh,
    Replay(BrokerResult),
    Blocked(String),
}

pub struct Journal {
    connection: Mutex<Connection>,
}
impl Journal {
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;")?;
        connection.execute_batch(query("schema"))?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }
    #[cfg(test)]
    pub fn memory() -> Result<Self> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch("PRAGMA foreign_keys=ON;")?;
        connection.execute_batch(query("schema"))?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| Error::Invalid("journal lock poisoned; entries are stopped".into()))
    }
    fn account_in(connection: &Connection, account: &str) -> Result<Account> {
        let row = connection.query_row(
            query("account"),
            named_params! { ":account": account },
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            },
        )?;
        let policy: Policy = serde_json::from_str(&row.0)?;
        policy.validate()?;
        Ok(Account {
            policy,
            baseline_equity: row.1,
            equity: row.2,
            peak_equity: row.3,
            source_ms: row.4,
            clock_ms: row.5,
            paused: row.6,
            pause_reason: row.7,
            hard_stop: row.8,
            revision: row.9,
        })
    }
    fn latch(connection: &Connection, account: &str, policy: &Policy) -> Result<()> {
        connection.execute(
            query("latch"),
            named_params! {
                ":account": account, ":enabled": policy.enabled,
                ":max_loss": policy.max_loss, ":max_drawdown": policy.max_drawdown,
            },
        )?;
        Ok(())
    }
    pub fn observe(&self, account: &str, equity: f64, source_ms: i64, now: i64) -> Result<()> {
        if account.is_empty()
            || !equity.is_finite()
            || equity < 0.0
            || equity >= 1e100
            || source_ms < 0
            || now < 0
        {
            return Err(Error::Invalid("invalid account observation".into()));
        }
        let mut connection = self.lock()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            query("observe"),
            named_params! {
                ":account": account, ":equity": equity, ":source_ms": source_ms, ":now_ms": now,
            },
        )?;
        let row = Self::account_in(&tx, account)?;
        Self::latch(&tx, account, &row.policy)?;
        tx.commit()?;
        Ok(())
    }
    pub fn account(&self, account: &str) -> Result<Account> {
        let connection = self.lock()?;
        Self::account_in(&connection, account)
    }

    pub fn prepare(
        &self,
        account: &str,
        id: &str,
        payload: &str,
        origin: &str,
        estimate: &Estimate,
        now: i64,
    ) -> Result<Prepared> {
        if now < 0
            || id.trim().is_empty()
            || id.len() > 512
            || !["house", "provider", "manual"].contains(&origin)
        {
            return Err(Error::Invalid("invalid mutation identity or origin".into()));
        }
        for value in [
            estimate.estimated_cost_cash,
            estimate.risk_cash,
            estimate.spread_ticks,
        ] {
            if !value.is_finite() || value < 0.0 || value >= 1e100 {
                return Err(Error::Invalid("invalid estimate".into()));
            }
        }
        if estimate
            .net_target_cash
            .is_some_and(|v| !v.is_finite() || v.abs() >= 1e100)
        {
            return Err(Error::Invalid("invalid net target estimate".into()));
        }
        let incoming: serde_json::Value = serde_json::from_str(payload)?;
        let mut connection = self.lock()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = Self::account_in(&tx, account)?;
        let now = now.max(row.clock_ms);
        tx.execute(
            "UPDATE supervision_accounts SET clock_ms=?1 WHERE account=?2",
            rusqlite::params![now, account],
        )?;
        Self::latch(&tx, account, &row.policy)?;
        let previous: Option<(String, String, Option<String>)> = tx
            .query_row(
                query("lookup"),
                named_params! { ":account": account, ":id": id },
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (outcome, reason) = if let Some((old, status, receipt)) = previous {
            if serde_json::from_str::<serde_json::Value>(&old)? != incoming {
                (
                    Prepared::Blocked("mutation_id_payload_conflict".into()),
                    "mutation_id_payload_conflict".to_string(),
                )
            } else if status == "accepted" || status == "rejected" {
                let receipt = receipt.ok_or_else(|| {
                    Error::Invalid("terminal receipt missing; do not resend".into())
                })?;
                let receipt: BrokerResult = serde_json::from_str(&receipt)?;
                if receipt.ok != (status == "accepted") {
                    return Err(Error::Invalid(
                        "receipt status inconsistent; do not resend".into(),
                    ));
                }
                (Prepared::Replay(receipt), "replay".to_string())
            } else {
                (
                    Prepared::Blocked("unresolved_entry".into()),
                    "unresolved_entry".to_string(),
                )
            }
        } else {
            let policy = &row.policy;
            let scope = origin != "provider" || policy.enforce_providers;
            let reason: String = tx.query_row(query("gate"), named_params! {
                ":account": account, ":now_ms": now, ":window_ms": policy.window_ms,
                ":scope": scope, ":enforce": scope && policy.enabled, ":calibrated": estimate.costs_calibrated,
                ":cost": estimate.estimated_cost_cash, ":max_cost_total": policy.max_cost_total,
                ":max_cost_hour": policy.max_cost_hour, ":max_failure_pct": policy.max_failure_pct,
                ":min_samples": policy.min_samples, ":max_spread_ticks": policy.max_spread_ticks,
                ":spread_ticks": estimate.spread_ticks, ":min_net_target": policy.min_net_target,
                ":net_target": estimate.net_target_cash,
            }, |r| r.get(0))?;
            if reason == "allowed" {
                tx.execute(query("prepare"), named_params! {
                    ":account": account, ":id": id, ":payload": payload, ":origin": origin,
                    ":cost": estimate.estimated_cost_cash, ":risk": estimate.risk_cash, ":now_ms": now,
                })?;
                (Prepared::Fresh, reason)
            } else {
                (Prepared::Blocked(reason.clone()), reason)
            }
        };
        tx.execute(query("decision"), named_params! {
            ":account": account, ":id": id, ":now_ms": now, ":reason": reason, ":origin": origin,
            ":cost": estimate.estimated_cost_cash, ":risk": estimate.risk_cash,
        })?;
        tx.commit()?;
        Ok(outcome)
    }

    pub fn finish(
        &self,
        account: &str,
        id: &str,
        status: &str,
        receipt: Option<&BrokerResult>,
        error: &str,
        now: i64,
    ) -> Result<()> {
        if now < 0
            || !["accepted", "rejected", "unknown"].contains(&status)
            || (status != "unknown" && receipt.is_none())
            || receipt
                .is_some_and(|r| (status == "accepted" && !r.ok) || (status == "rejected" && r.ok))
        {
            return Err(Error::Invalid("invalid receipt transition".into()));
        }
        let receipt = receipt.map(serde_json::to_string).transpose()?;
        let connection = self.lock()?;
        let updated = connection.execute(
            query("finish"),
            named_params! {
                ":account": account, ":id": id, ":status": status, ":now_ms": now,
                ":receipt": receipt, ":error": error,
            },
        )?;
        if updated == 0 && !connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM supervision_attempts WHERE account=?1 AND mutation_id=?2)",
            rusqlite::params![account, id], |r| r.get::<_, bool>(0))? {
            return Err(Error::Invalid("receipt has no durable prepared intent".into()));
        }
        Ok(())
    }
    pub fn set_policy(&self, account: &str, policy: &Policy) -> Result<()> {
        policy.validate()?;
        let serialized = serde_json::to_string(policy)?;
        let connection = self.lock()?;
        if connection.execute(
            query("policy"),
            named_params! { ":account": account, ":policy": serialized },
        )? != 1
        {
            return Err(Error::Invalid("account has not been observed".into()));
        }
        Self::latch(&connection, account, policy)
    }
    pub fn pause(&self, account: &str, reason: &str) -> Result<()> {
        if reason.trim().is_empty() || reason.len() > 512 {
            return Err(Error::Invalid(
                "pause reason required (maximum 512 bytes)".into(),
            ));
        }
        if self.lock()?.execute(
            query("pause"),
            named_params! { ":account": account, ":reason": reason },
        )? != 1
        {
            return Err(Error::Invalid("account has not been observed".into()));
        }
        Ok(())
    }
    pub fn resume(&self, account: &str) -> Result<()> {
        let mut connection = self.lock()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = Self::account_in(&tx, account)?;
        tx.execute(query("resume"), named_params! { ":account": account })?;
        Self::latch(&tx, account, &row.policy)?;
        tx.commit()?;
        Ok(())
    }
    pub fn unresolved(&self, account: &str) -> Result<Vec<(String, String)>> {
        let connection = self.lock()?;
        let mut statement = connection.prepare(query("unresolved"))?;
        let rows = statement.query_map(named_params! { ":account": account }, |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The same, with how long each has been unresolved. Age matters: an
    /// attempt seconds old may still be in flight, while one minutes old with
    /// nothing at the broker to show for it did not happen.
    pub fn unresolved_aged(&self, account: &str) -> Result<Vec<(String, String, i64)>> {
        let connection = self.lock()?;
        let mut statement = connection.prepare(query("unresolved"))?;
        let rows = statement.query_map(named_params! { ":account": account }, |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn status(&self, account: &str, now: i64) -> Result<Status> {
        let connection = self.lock()?;
        let row = Self::account_in(&connection, account)?;
        let now = now.max(row.clock_ms);
        let metrics = connection.query_row(
            query("metrics"),
            named_params! {
                ":account": account, ":now_ms": now, ":window_ms": row.policy.window_ms,
            },
            |r| {
                Ok(Metrics {
                    estimated_committed_total: r.get(0)?,
                    estimated_committed_hour: r.get(1)?,
                    estimated_unconfirmed_cost: r.get(2)?,
                    unresolved: r.get(3)?,
                    recent_samples: r.get(4)?,
                    recent_failures: r.get(5)?,
                })
            },
        )?;
        let mut decisions = connection.prepare(query("recent"))?;
        let recent_decisions = decisions
            .query_map(named_params! { ":account": account }, |r| {
                Ok(Decision {
                    mutation_id: r.get(0)?,
                    at_ms: r.get(1)?,
                    reason: r.get(2)?,
                    origin: r.get(3)?,
                    estimated_cost_cash: r.get(4)?,
                    risk_cash: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut unresolved = connection.prepare(query("unresolved"))?;
        let unresolved_ids = unresolved
            .query_map(named_params! { ":account": account }, |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(Status {
            account_key: account.into(),
            account: row,
            metrics,
            recent_decisions,
            unresolved_ids,
        })
    }
}

#[cfg(test)]
mod tests;
