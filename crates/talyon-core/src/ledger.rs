//! Durable engine state in one SQLite file: broker-mutation idempotency and
//! uncertainty, the account-wide cash-risk reservation, the single-writer lease,
//! settings/kv, chart drawings and ranker labels.
//!
//! Every write that decides whether a broker mutation may proceed happens inside
//! `BEGIN IMMEDIATE`, so two callers racing the same engine serialise here.

use crate::model::BrokerResult;
pub use crate::receipt_policy::MutationStart;
use crate::receipt_policy::{StoredMutation, decide_start, same_payload};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;

pub type Result<T> = std::result::Result<T, rusqlite::Error>;

pub struct Ledger {
    conn: Mutex<Connection>,
    /// Strategy ownership already read, per (account, ticket): the tag, or
    /// `None` for a ticket no strategy owns. A saved tag never changes (the
    /// insert keeps the first one), so it is kept for good; a `None` is
    /// dropped whenever a receipt may have tagged a ticket. Spares the tick
    /// path a SQLite transaction per tick (it asked ~10 times a tick).
    owners: Mutex<std::collections::HashMap<(String, i64), Option<String>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaseInfo {
    pub engine_id: String,
    pub acquired_ms: i64,
    pub heartbeat_ms: i64,
    pub expires_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LeaseState {
    Acquired,
    HeldBy(LeaseInfo),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    pub id: String,
    pub symbol: String,
    pub kind: String,
    /// (bar time in unix seconds, price). Deserialised leniently: a client that
    /// sends the time as `1789387451.0` is not worth refusing a drawing over.
    #[serde(deserialize_with = "de_points")]
    pub points: Vec<(i64, f64)>,
    #[serde(default)]
    pub props: serde_json::Value,
    #[serde(default)]
    pub updated_ms: i64,
}

pub use crate::markup::label::Label;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS mutations(
    mutation_id TEXT PRIMARY KEY,
    account_key TEXT NOT NULL DEFAULT '',
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL,
    result_json TEXT,
    error TEXT,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS reservations(
    account_key TEXT NOT NULL DEFAULT '',
    key TEXT NOT NULL,
    symbol TEXT NOT NULL,
    cash REAL NOT NULL,
    created_ms INTEGER NOT NULL,
    PRIMARY KEY(account_key,key)
);
CREATE TABLE IF NOT EXISTS lease(
    id INTEGER PRIMARY KEY CHECK(id = 1),
    engine_id TEXT NOT NULL,
    acquired_ms INTEGER NOT NULL,
    heartbeat_ms INTEGER NOT NULL,
    expires_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS kv(
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS strategy_positions(
    account_key TEXT NOT NULL,
    ticket INTEGER NOT NULL,
    tag TEXT NOT NULL,
    PRIMARY KEY(account_key,ticket)
);
CREATE TABLE IF NOT EXISTS drawings(
    id TEXT PRIMARY KEY,
    symbol TEXT NOT NULL,
    kind TEXT NOT NULL,
    points_json TEXT NOT NULL,
    props_json TEXT NOT NULL,
    updated_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS drawings_symbol ON drawings(symbol);
-- A member's price alerts on this broker account (price_alerts.rs): the
-- shared rule (alert_rules.rs) and what it remembers between quotes.
CREATE TABLE IF NOT EXISTS alert_rules(
    account_key TEXT NOT NULL,
    id TEXT NOT NULL,
    symbol TEXT NOT NULL,
    rule_json TEXT NOT NULL,
    state_json TEXT NOT NULL,
    -- local: made on this account (or kept from before the hub had alerts),
    -- not yet the member's; hub: copied from the member's list at the hub.
    origin TEXT NOT NULL DEFAULT 'local' CHECK(origin IN ('local','hub')),
    PRIMARY KEY(account_key,id)
);
CREATE INDEX IF NOT EXISTS alert_rules_market ON alert_rules(account_key,symbol);
CREATE TABLE IF NOT EXISTS labels(
    id TEXT PRIMARY KEY,
    symbol TEXT NOT NULL,
    timeframe TEXT NOT NULL,
    kind TEXT NOT NULL,
    features_json TEXT NOT NULL,
    positive INTEGER NOT NULL,
    created_ms INTEGER NOT NULL
);
"#;

impl Ledger {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA busy_timeout=5000;",
        )?;
        Self::init(conn)
    }

    pub fn open_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mutation_scoped: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('mutations') WHERE name='account_key')",
            [],
            |r| r.get(0),
        )?;
        if !mutation_scoped {
            tx.execute_batch(
                "ALTER TABLE mutations ADD COLUMN account_key TEXT NOT NULL DEFAULT '';",
            )?;
        }
        let risk_scoped: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('reservations') WHERE name='account_key')", [], |r| r.get(0))?;
        if !risk_scoped {
            tx.execute_batch(
                "ALTER TABLE reservations RENAME TO reservations_unscoped;
                CREATE TABLE reservations(account_key TEXT NOT NULL DEFAULT '', key TEXT NOT NULL,
                    symbol TEXT NOT NULL, cash REAL NOT NULL, created_ms INTEGER NOT NULL,
                    PRIMARY KEY(account_key,key));
                INSERT INTO reservations(account_key,key,symbol,cash,created_ms)
                    SELECT '',key,symbol,cash,created_ms FROM reservations_unscoped;
                DROP TABLE reservations_unscoped;",
            )?;
        }
        // v2 replays with the order-ticket fallback (native entries carry no
        // position in their receipt); the insert ignores what is already there.
        let migrated: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM kv WHERE key='strategy_ticket_ownership_v2')",
            [],
            |r| r.get(0),
        )?;
        if !migrated {
            let rows: Vec<(String, String, String)> = {
                let mut st = tx.prepare("SELECT account_key,payload_json,result_json FROM mutations WHERE status='succeeded' AND account_key<>'' AND result_json IS NOT NULL ORDER BY created_ms")?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect::<Result<_>>()?
            };
            for (scope, payload, receipt) in rows {
                if let Ok(result) = serde_json::from_str::<BrokerResult>(&receipt) {
                    record_strategy_receipt(&tx, &scope, &payload, &result)?;
                }
            }
            tx.execute(
                "INSERT INTO kv(key,value) VALUES('strategy_ticket_ownership_v2','1')",
                [],
            )?;
        }
        let has_origin: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('alert_rules') WHERE name='origin')",
            [],
            |r| r.get(0),
        )?;
        if !has_origin {
            tx.execute_batch("ALTER TABLE alert_rules ADD COLUMN origin TEXT NOT NULL DEFAULT 'local' CHECK(origin IN ('local','hub'));")?;
        }
        crate::price_alerts::migrate_legacy(&tx)?;
        tx.commit()?;
        Ok(Self {
            conn: Mutex::new(conn),
            owners: Mutex::new(std::collections::HashMap::new()),
        })
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Select the account whose unresolved commands and risk may be observed.
    /// Other accounts remain durable and resume only when their identity returns.
    pub fn activate_account(&self, login: i64, server: &str) -> Result<bool> {
        if login <= 0 || server.trim().is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "verified login and server required".into(),
            ));
        }
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = active_account(&tx)?;
        let next = account_scope(login, server);
        if current == next {
            return Ok(false);
        }
        if current.is_empty() {
            let legacy_login: Option<String> = tx
                .query_row("SELECT value FROM kv WHERE key='account_login'", [], |r| {
                    r.get(0)
                })
                .optional()?;
            let legacy_server: Option<String> = tx
                .query_row("SELECT value FROM kv WHERE key='account_server'", [], |r| {
                    r.get(0)
                })
                .optional()?;
            if let (Some(login), Some(server)) = (
                legacy_login
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|n| *n > 0),
                legacy_server.filter(|s| !s.trim().is_empty()),
            ) {
                let previous = account_scope(login, &server);
                tx.execute("UPDATE mutations SET account_key=?1 WHERE account_key='' AND status IN ('dispatching','uncertain')", params![previous])?;
                tx.execute(
                    "UPDATE reservations SET account_key=?1 WHERE account_key=''",
                    params![previous],
                )?;
            }
        }
        tx.execute("INSERT INTO kv(key,value) VALUES('ledger_account',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![next])?;
        tx.commit()?;
        Ok(true)
    }

    /// Keep one bounded, durable retry pointer. Only a definite rejection may
    /// advance it; an unknown outcome must keep its original mutation id.
    pub fn mutation_attempt(&self, base: &str) -> Result<String> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let key = format!("mutation_attempt:{base}");
        let saved: Option<String> = tx
            .query_row("SELECT value FROM kv WHERE key=?1", params![key], |r| {
                r.get(0)
            })
            .optional()?;
        let (mut generation, mut id): (u64, String) = match saved.as_deref() {
            Some(json) => serde_json::from_str(json).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
            None => (0, base.to_owned()),
        };
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT status,account_key FROM mutations WHERE mutation_id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((status, owner)) = row {
            if owner != active_account(&tx)? {
                return Err(rusqlite::Error::InvalidParameterName(
                    "mutation belongs to another account".into(),
                ));
            }
            if status == "rejected" {
                generation = generation.checked_add(1).ok_or_else(|| {
                    rusqlite::Error::InvalidParameterName(
                        "mutation attempt counter exhausted".into(),
                    )
                })?;
                id = format!("{base}:attempt:{generation}");
            }
        }
        let value = serde_json::to_string(&(generation, &id)).expect("serializing attempt id");
        if saved.as_deref() != Some(value.as_str()) {
            tx.execute("INSERT INTO kv(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, value])?;
        }
        tx.commit()?;
        Ok(id)
    }

    // ---- mutations -------------------------------------------------------

    pub fn begin_mutation(&self, id: &str, payload: &str, now: i64) -> Result<MutationStart> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let scope = active_account(&tx)?;
        let row: Option<(String, String, Option<String>, Option<String>, String)> = tx
            .query_row(
                "SELECT payload_json, status, result_json, error, account_key FROM mutations WHERE mutation_id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let stored = row
            .as_ref()
            .map(|(payload, status, result, error, account)| StoredMutation {
                account,
                payload,
                status,
                result_json: result.as_deref(),
                error: error.as_deref(),
            });
        let out = decide_start(&scope, payload, stored);
        if matches!(out, MutationStart::Fresh) {
            tx.execute(
                "INSERT INTO mutations(mutation_id,payload_json,status,created_ms,updated_ms,account_key) VALUES(?1,?2,'dispatching',?3,?3,?4)",
                params![id, payload, now, scope],
            )?;
        }
        tx.commit()?;
        Ok(out)
    }

    pub fn finish_mutation(&self, id: &str, result: &BrokerResult, now: i64) -> Result<()> {
        let status = if result.ok { "succeeded" } else { "rejected" };
        let json = serde_json::to_string(result).unwrap_or_default();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let scope = active_account(&tx)?;
        let owner: Option<String> = tx
            .query_row(
                "SELECT account_key FROM mutations WHERE mutation_id=?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if owner.is_some_and(|owner| owner != scope) {
            return Err(rusqlite::Error::InvalidParameterName(
                "mutation belongs to another account".into(),
            ));
        }
        tx.execute(
            "UPDATE mutations SET status=?2, result_json=?3, error=?4, updated_ms=?5 WHERE mutation_id=?1",
            params![id, status, json, result.error, now],
        )?;
        if result.ok && !scope.is_empty() {
            let payload: Option<String> = tx
                .query_row(
                    "SELECT payload_json FROM mutations WHERE mutation_id=?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(payload) = payload {
                record_strategy_receipt(&tx, &scope, &payload, result)?;
            }
        }
        tx.commit()?;
        if result.ok {
            // A receipt can give a ticket read as unowned its strategy tag.
            self.owners
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|_, tag| tag.is_some());
        }
        Ok(())
    }

    /// Broker comments can disappear on partial close. Keep their original
    /// strategy identity by ticket, scoped to the snapshot's exact account.
    pub fn strategy_positions(
        &self,
        login: i64,
        server: &str,
        positions: &[crate::model::Position],
    ) -> Result<Vec<crate::model::Position>> {
        if login <= 0 || server.trim().is_empty() {
            return Ok(positions.to_vec());
        }
        let scope = account_scope(login, server);
        let mut out = positions.to_vec();
        let taggable = |p: &crate::model::Position| {
            let tag = p.comment.split('#').next().unwrap_or_default();
            p.ticket > 0 && tag.starts_with("st:") && tag.len() > 3
        };
        // Fast path: every ticket already read, and none newly carrying a tag
        // that is not saved yet. Answers exactly what the database would.
        {
            let owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
            let known = out
                .iter()
                .all(|p| match owners.get(&(scope.clone(), p.ticket)) {
                    Some(Some(_)) => true,
                    Some(None) => !taggable(p),
                    None => false,
                });
            if known {
                for p in &mut out {
                    if let Some(Some(tag)) = owners.get(&(scope.clone(), p.ticket)) {
                        p.comment = tag.clone();
                    }
                }
                return Ok(out);
            }
        }
        let mut read = Vec::with_capacity(out.len());
        {
            let mut conn = self.lock();
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            for p in &mut out {
                if taggable(p) {
                    let tag = p.comment.split('#').next().unwrap_or_default();
                    tx.execute("INSERT INTO strategy_positions(account_key,ticket,tag) VALUES(?1,?2,?3) ON CONFLICT(account_key,ticket) DO NOTHING", params![scope, p.ticket, tag])?;
                }
                let saved: Option<String> = tx
                    .query_row(
                        "SELECT tag FROM strategy_positions WHERE account_key=?1 AND ticket=?2",
                        params![scope, p.ticket],
                        |r| r.get(0),
                    )
                    .optional()?;
                read.push((p.ticket, saved.clone()));
                if let Some(tag) = saved {
                    p.comment = tag;
                }
            }
            tx.commit()?;
        }
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        if owners.len() > 20_000 {
            owners.clear();
        }
        for (ticket, saved) in read {
            owners.insert((scope.clone(), ticket), saved);
        }
        Ok(out)
    }

    /// The tickets a strategy (`st:<id>`) owns on this account, as recorded at
    /// fill or first seen with its comment.
    pub fn strategy_tickets(
        &self,
        login: i64,
        server: &str,
        tag: &str,
    ) -> Result<std::collections::HashSet<i64>> {
        if login <= 0 || server.trim().is_empty() {
            return Ok(Default::default());
        }
        let conn = self.lock();
        let mut st =
            conn.prepare("SELECT ticket FROM strategy_positions WHERE account_key=?1 AND tag=?2")?;
        let rows = st.query_map(params![account_scope(login, server), tag], |r| {
            r.get::<_, i64>(0)
        })?;
        rows.collect()
    }

    /// Anything still `dispatching` when the process starts cannot be trusted
    /// either way; it needs reconciliation against broker truth.
    pub fn mark_inflight_uncertain(&self, now: i64) -> Result<usize> {
        self.lock().execute(
            "UPDATE mutations SET status='uncertain', error='process_restarted_after_dispatch_started', updated_ms=?1 WHERE status='dispatching'",
            params![now],
        )
    }

    pub fn mark_uncertain(&self, id: &str, reason: &str, now: i64) -> Result<()> {
        self.lock().execute(
            "UPDATE mutations SET status='uncertain', error=?2, updated_ms=?3 WHERE mutation_id=?1 AND status IN ('dispatching','uncertain')",
            params![id, reason, now],
        )?;
        Ok(())
    }

    pub fn uncertain(&self) -> Result<Vec<(String, String)>> {
        let conn = self.lock();
        let mut st = conn.prepare("SELECT mutation_id, payload_json FROM mutations WHERE status='uncertain' AND account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'') ORDER BY created_ms")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// Forget what is older than `before_ms` and finished: the signal journal
    /// and settled broker commands. Anything still uncertain or in flight is
    /// kept whatever its age, as are reservations, ownership and drawings.
    pub fn prune(&self, before_ms: i64) -> Result<usize> {
        let conn = self.lock();
        conn.execute_batch(crate::signals::journal::SCHEMA)?;
        let mut n = conn.execute(
            "DELETE FROM signal_journal WHERE received_ms<?1",
            params![before_ms],
        )?;
        n += conn.execute(
            "DELETE FROM mutations WHERE status IN ('succeeded','rejected') AND updated_ms<?1",
            params![before_ms],
        )?;
        if n > 0 {
            conn.execute_batch("VACUUM;")?;
        }
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(n)
    }

    /// When an uncertain mutation was first dispatched.
    pub fn mutation_created(&self, id: &str) -> Result<Option<i64>> {
        self.lock()
            .query_row(
                "SELECT created_ms FROM mutations WHERE mutation_id=?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn resolve_uncertain(&self, id: &str, result: &BrokerResult, now: i64) -> Result<()> {
        self.finish_mutation(id, result, now)
    }

    /// How this mutation ended, for the account in use: its status, the broker's answer, and what was said when it did not
    /// go through. None: it was never begun.
    pub fn mutation_outcome(
        &self,
        id: &str,
    ) -> Result<Option<(String, Option<BrokerResult>, Option<String>)>> {
        let row: Option<(String, Option<String>, Option<String>)> = self
            .lock()
            .query_row(
                "SELECT status, result_json, error FROM mutations WHERE mutation_id=?1 AND account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row.map(|(status, result, error)| {
            (
                status,
                result.and_then(|raw| serde_json::from_str(&raw).ok()),
                error,
            )
        }))
    }

    pub fn mutation_status(&self, id: &str) -> Result<Option<String>> {
        self.lock()
            .query_row("SELECT CASE WHEN account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'') THEN status ELSE 'suspended' END FROM mutations WHERE mutation_id=?1", params![id], |r| r.get(0))
            .optional()
    }

    /// What the broker (or a local check) said when this mutation did not go
    /// through, for telling the owner why; None while it has no error.
    pub fn mutation_error(&self, id: &str) -> Result<Option<String>> {
        self.lock()
            .query_row(
                "SELECT error FROM mutations WHERE mutation_id=?1",
                params![id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .map(Option::flatten)
    }

    /// Read a terminal receipt only when it belongs to this exact intent.
    /// This lookup never inserts a dispatch record or changes ledger state.
    pub fn mutation_receipt(&self, id: &str, payload: &str) -> Result<Option<BrokerResult>> {
        let conn = self.lock();
        read_mutation_receipt(&conn, &active_account(&conn)?, id, payload)
    }

    /// A snapshot can reach a transport wrapper before the engine activates
    /// its account. Reconcile that snapshot against its own account identity,
    /// never whichever account the engine last published.
    pub fn mutation_receipt_for_account(
        &self,
        login: i64,
        server: &str,
        id: &str,
        payload: &str,
    ) -> Result<Option<BrokerResult>> {
        if login <= 0 || server.trim().is_empty() {
            return Ok(None);
        }
        read_mutation_receipt(&self.lock(), &account_scope(login, server), id, payload)
    }

    // ---- reservations ----------------------------------------------------

    /// Atomically reserve `cash` against `cap`; false if it would breach the cap.
    /// Re-reserving the same key replaces the previous amount.
    pub fn reserve(&self, key: &str, symbol: &str, cash: f64, cap: f64, now: i64) -> Result<bool> {
        if !cash.is_finite() || cash < 0.0 || !cap.is_finite() || cap < 0.0 {
            return Err(rusqlite::Error::InvalidParameterName(
                "cash and cap must be finite and nonnegative".into(),
            ));
        }
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing: f64 = tx
            .query_row("SELECT cash FROM reservations WHERE key=?1 AND account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')", params![key], |r| r.get(0))
            .optional()?
            .unwrap_or(0.0);
        let total: f64 = tx.query_row("SELECT COALESCE(SUM(cash),0) FROM reservations WHERE account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')", [], |r| r.get(0))?;
        if total - existing + cash > cap + 1e-9 {
            tx.commit()?;
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO reservations(key,symbol,cash,created_ms,account_key) VALUES(?1,?2,?3,?4,COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')) ON CONFLICT(account_key,key) DO UPDATE SET cash=excluded.cash",
            params![key, symbol, cash, now],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn release(&self, key: &str) -> Result<()> {
        self.lock().execute("DELETE FROM reservations WHERE key=?1 AND account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')", params![key])?;
        Ok(())
    }

    pub fn reserved_total(&self) -> Result<f64> {
        self.lock().query_row("SELECT COALESCE(SUM(cash),0) FROM reservations WHERE account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')", [], |r| r.get(0))
    }

    /// Move a reservation from the mutation id to the resulting ticket key.
    pub fn rename_reservation(&self, from: &str, to: &str) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<(String, f64, i64)> = tx
            .query_row("SELECT symbol, cash, created_ms FROM reservations WHERE key=?1 AND account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')", params![from], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        if let Some((symbol, cash, created)) = row {
            tx.execute("DELETE FROM reservations WHERE key=?1 AND account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')", params![from])?;
            tx.execute(
                "INSERT INTO reservations(key,symbol,cash,created_ms,account_key) VALUES(?1,?2,?3,?4,COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')) ON CONFLICT(account_key,key) DO UPDATE SET cash=excluded.cash",
                params![to, symbol, cash, created],
            )?;
        }
        tx.commit()
    }

    pub fn reservation_ages(&self) -> Result<Vec<(String, i64)>> {
        let conn = self.lock();
        let mut st = conn.prepare("SELECT key, created_ms FROM reservations WHERE account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn reservation_keys(&self) -> Result<Vec<String>> {
        let conn = self.lock();
        let mut st = conn.prepare("SELECT key FROM reservations WHERE account_key=COALESCE((SELECT value FROM kv WHERE key='ledger_account'),'')")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect()
    }

    // ---- lease -----------------------------------------------------------

    pub fn acquire_lease(&self, engine_id: &str, now: i64, ttl_s: i64) -> Result<LeaseState> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = Self::read_lease(&tx)?;
        if let Some(l) = current {
            if l.engine_id != engine_id && l.expires_ms > now {
                tx.commit()?;
                return Ok(LeaseState::HeldBy(l));
            }
        }
        let expires = now + ttl_s * 1000;
        tx.execute(
            "INSERT INTO lease(id,engine_id,acquired_ms,heartbeat_ms,expires_ms) VALUES(1,?1,?2,?2,?3) ON CONFLICT(id) DO UPDATE SET engine_id=excluded.engine_id, acquired_ms=excluded.acquired_ms, heartbeat_ms=excluded.heartbeat_ms, expires_ms=excluded.expires_ms",
            params![engine_id, now, expires],
        )?;
        tx.commit()?;
        Ok(LeaseState::Acquired)
    }

    /// Extend the lease; false if this engine no longer holds it. A lease
    /// that lapsed while still naming this engine was never taken by anyone
    /// (taking it rewrites the name), so it is renewed, not lost: a phone
    /// asleep for over the TTL paused the heartbeat, and calling that "lost"
    /// disarmed it, alerted "Account disarmed" and re-armed it a moment later
    /// on every wake (22 Nov).
    pub fn heartbeat(&self, engine_id: &str, now: i64, ttl_s: i64) -> Result<bool> {
        let n = self.lock().execute(
            "UPDATE lease SET heartbeat_ms=?2, expires_ms=?3 WHERE id=1 AND engine_id=?1",
            params![engine_id, now, now + ttl_s * 1000],
        )?;
        Ok(n == 1)
    }

    pub fn release_lease(&self, engine_id: &str) -> Result<()> {
        self.lock().execute(
            "DELETE FROM lease WHERE id=1 AND engine_id=?1",
            params![engine_id],
        )?;
        Ok(())
    }

    pub fn lease(&self, now: i64) -> Result<Option<LeaseInfo>> {
        let conn = self.lock();
        Ok(Self::read_lease(&conn)?.filter(|l| l.expires_ms > now))
    }

    fn read_lease(conn: &Connection) -> Result<Option<LeaseInfo>> {
        conn.query_row(
            "SELECT engine_id, acquired_ms, heartbeat_ms, expires_ms FROM lease WHERE id=1",
            [],
            |r| {
                Ok(LeaseInfo {
                    engine_id: r.get(0)?,
                    acquired_ms: r.get(1)?,
                    heartbeat_ms: r.get(2)?,
                    expires_ms: r.get(3)?,
                })
            },
        )
        .optional()
    }

    // ---- kv --------------------------------------------------------------

    pub fn kv_get(&self, key: &str) -> Result<Option<String>> {
        self.lock()
            .query_row("SELECT value FROM kv WHERE key=?1", params![key], |r| {
                r.get(0)
            })
            .optional()
    }

    pub fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO kv(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Remove a key; nothing happens when it is not there.
    pub fn kv_delete(&self, key: &str) -> Result<()> {
        self.lock()
            .execute("DELETE FROM kv WHERE key=?1", params![key])?;
        Ok(())
    }

    // ---- drawings --------------------------------------------------------

    /// Symbols with at least one line set to alert.
    pub fn alert_symbols(&self) -> Result<Vec<String>> {
        let conn = self.lock();
        let mut st = conn.prepare("SELECT DISTINCT symbol FROM drawings WHERE replace(props_json, ' ', '') LIKE '%\"alert\":true%'")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    pub fn drawings(&self, symbol: &str) -> Result<Vec<Drawing>> {
        let conn = self.lock();
        let mut st = conn.prepare(
            "SELECT id, symbol, kind, points_json, props_json, updated_ms FROM drawings WHERE symbol=?1 ORDER BY updated_ms",
        )?;
        let rows = st.query_map(params![symbol], |r| {
            let points: String = r.get(3)?;
            let props: String = r.get(4)?;
            Ok(Drawing {
                id: r.get(0)?,
                symbol: r.get(1)?,
                kind: r.get(2)?,
                points: serde_json::from_str(&points).unwrap_or_default(),
                props: serde_json::from_str(&props).unwrap_or(serde_json::Value::Null),
                updated_ms: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn put_drawing(&self, d: &Drawing) -> Result<()> {
        self.lock().execute(
            "INSERT INTO drawings(id,symbol,kind,points_json,props_json,updated_ms) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET symbol=excluded.symbol, kind=excluded.kind, points_json=excluded.points_json, props_json=excluded.props_json, updated_ms=excluded.updated_ms",
            params![
                d.id,
                d.symbol,
                d.kind,
                serde_json::to_string(&d.points).unwrap_or_default(),
                serde_json::to_string(&d.props).unwrap_or_default(),
                d.updated_ms
            ],
        )?;
        Ok(())
    }

    pub fn delete_drawing(&self, id: &str) -> Result<bool> {
        Ok(self
            .lock()
            .execute("DELETE FROM drawings WHERE id=?1", params![id])?
            == 1)
    }

    // ---- labels ----------------------------------------------------------

    pub fn add_label(&self, l: &Label) -> Result<()> {
        self.lock().execute(
            "INSERT INTO labels(id,symbol,timeframe,kind,features_json,positive,created_ms) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET positive=excluded.positive, kind=excluded.kind, features_json=excluded.features_json",
            params![
                l.id,
                l.symbol,
                l.timeframe,
                l.kind,
                serde_json::to_string(&l.features).unwrap_or_default(),
                l.positive as i64,
                l.created_ms
            ],
        )?;
        Ok(())
    }

    pub fn labels(&self, symbol: Option<&str>) -> Result<Vec<Label>> {
        let conn = self.lock();
        let sql = "SELECT id,symbol,timeframe,kind,features_json,positive,created_ms FROM labels WHERE (?1 IS NULL OR symbol=?1) ORDER BY created_ms";
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map(params![symbol], |r| {
            let f: String = r.get(4)?;
            Ok(Label {
                id: r.get(0)?,
                symbol: r.get(1)?,
                timeframe: r.get(2)?,
                kind: r.get(3)?,
                features: serde_json::from_str(&f).unwrap_or_default(),
                positive: r.get::<_, i64>(5)? != 0,
                created_ms: r.get(6)?,
            })
        })?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_result(order: i64) -> BrokerResult {
        BrokerResult {
            ok: true,
            retcode: Some(10009),
            order: Some(order),
            ..Default::default()
        }
    }

    /// 3.11: the native transport confirms an entry with the order ticket only;
    /// ownership is still recorded at fill, before any snapshot sees a comment.
    #[test]
    fn a_strategy_entry_is_owned_by_ticket_from_the_receipt_alone() {
        let l = Ledger::open_memory().unwrap();
        l.activate_account(7, "Broker-Live").unwrap();
        let market = r#"{"type":"market","symbol":"XAUUSD","side":"buy","volume":0.01,"sl":1990.0,"tp":2020.0,"comment":"st:det1#abcdefgh"}"#;
        assert_eq!(
            l.begin_mutation("m1", market, 1).unwrap(),
            MutationStart::Fresh
        );
        l.finish_mutation("m1", &ok_result(555), 2).unwrap();
        // A partial close blanked the comment before the desk ever saw it.
        let blank = crate::model::Position {
            ticket: 555,
            comment: String::new(),
            ..Default::default()
        };
        assert_eq!(
            l.strategy_positions(7, "Broker-Live", &[blank.clone()])
                .unwrap()[0]
                .comment,
            "st:det1"
        );
        // Another account's ticket 555 is not this strategy's.
        assert!(
            l.strategy_positions(8, "Broker-Live", &[blank]).unwrap()[0]
                .comment
                .is_empty()
        );
        // A hand-placed order (no st: tag) records nothing.
        let manual = r#"{"type":"market","symbol":"XAUUSD","side":"buy","volume":0.01,"sl":0.0,"tp":0.0,"comment":"by hand"}"#;
        assert_eq!(
            l.begin_mutation("m2", manual, 3).unwrap(),
            MutationStart::Fresh
        );
        l.finish_mutation("m2", &ok_result(556), 4).unwrap();
        let other = crate::model::Position {
            ticket: 556,
            comment: String::new(),
            ..Default::default()
        };
        assert!(
            l.strategy_positions(7, "Broker-Live", &[other]).unwrap()[0]
                .comment
                .is_empty()
        );
        // A rejected entry records nothing either.
        assert_eq!(
            l.begin_mutation("m3", market, 5).unwrap(),
            MutationStart::Fresh
        );
        l.finish_mutation(
            "m3",
            &BrokerResult {
                ok: false,
                order: Some(557),
                ..Default::default()
            },
            6,
        )
        .unwrap();
        let rejected = crate::model::Position {
            ticket: 557,
            comment: String::new(),
            ..Default::default()
        };
        assert!(
            l.strategy_positions(7, "Broker-Live", &[rejected]).unwrap()[0]
                .comment
                .is_empty()
        );
    }

    #[test]
    fn an_unowned_read_is_not_cached_past_a_receipt() {
        let l = Ledger::open_memory().unwrap();
        l.activate_account(7, "Broker-Live").unwrap();
        let blank = crate::model::Position {
            ticket: 901,
            comment: String::new(),
            ..Default::default()
        };
        // Read (and cached) as unowned before the receipt lands.
        for _ in 0..2 {
            assert!(
                l.strategy_positions(7, "Broker-Live", &[blank.clone()])
                    .unwrap()[0]
                    .comment
                    .is_empty()
            );
        }
        let pending = r#"{"type":"pending","symbol":"XAUUSD","kind":"buy_limit","volume":0.01,"price":1995.0,"comment":"st:det1#abcdefgh"}"#;
        assert_eq!(
            l.begin_mutation("p9", pending, 1).unwrap(),
            MutationStart::Fresh
        );
        l.finish_mutation("p9", &ok_result(901), 2).unwrap();
        for _ in 0..2 {
            assert_eq!(
                l.strategy_positions(7, "Broker-Live", &[blank.clone()])
                    .unwrap()[0]
                    .comment,
                "st:det1"
            );
        }
        // A tag first seen on the position itself is saved and kept.
        let tagged = crate::model::Position {
            ticket: 902,
            comment: "st:abc#x".into(),
            ..Default::default()
        };
        let untagged = crate::model::Position {
            ticket: 902,
            comment: String::new(),
            ..Default::default()
        };
        assert!(
            l.strategy_positions(7, "Broker-Live", &[untagged.clone()])
                .unwrap()[0]
                .comment
                .is_empty()
        );
        assert_eq!(
            l.strategy_positions(7, "Broker-Live", &[tagged]).unwrap()[0].comment,
            "st:abc"
        );
        assert_eq!(
            l.strategy_positions(7, "Broker-Live", &[untagged]).unwrap()[0].comment,
            "st:abc"
        );
    }

    #[test]
    fn a_strategy_pending_order_owns_the_position_it_becomes() {
        let l = Ledger::open_memory().unwrap();
        l.activate_account(7, "Broker-Live").unwrap();
        let pending = r#"{"type":"pending","symbol":"XAUUSD","kind":"buy_limit","volume":0.01,"price":1995.0,"comment":"st:det1#abcdefgh"}"#;
        assert_eq!(
            l.begin_mutation("p1", pending, 1).unwrap(),
            MutationStart::Fresh
        );
        l.finish_mutation("p1", &ok_result(900), 2).unwrap();
        let filled = crate::model::Position {
            ticket: 900,
            comment: String::new(),
            ..Default::default()
        };
        assert_eq!(
            l.strategy_positions(7, "Broker-Live", &[filled]).unwrap()[0].comment,
            "st:det1"
        );
    }

    #[test]
    fn mutation_replay_returns_same_result() {
        let l = Ledger::open_memory().unwrap();
        assert_eq!(
            l.begin_mutation("m1", "{}", 1).unwrap(),
            MutationStart::Fresh
        );
        l.finish_mutation("m1", &ok_result(42), 2).unwrap();
        assert_eq!(
            l.begin_mutation("m1", "{}", 3).unwrap(),
            MutationStart::Replay(ok_result(42))
        );
    }

    #[test]
    fn corrupt_settled_receipts_never_restart_or_release_reserved_risk() {
        for (status, result) in [
            ("succeeded", None),
            ("rejected", None),
            ("succeeded", Some("{}")),
            ("succeeded", Some("not JSON")),
            ("succeeded", Some(r#"{"ok":false}"#)),
            ("rejected", Some(r#"{"ok":true}"#)),
        ] {
            let ledger = Ledger::open_memory().unwrap();
            ledger.activate_account(7, "Broker").unwrap();
            assert_eq!(
                ledger.begin_mutation("original", "{}", 1).unwrap(),
                MutationStart::Fresh
            );
            assert!(
                ledger
                    .reserve("original", "XAUUSD", 10.0, 100.0, 1)
                    .unwrap()
            );
            ledger
                .lock()
                .execute(
                    "UPDATE mutations SET status=?1,result_json=?2 WHERE mutation_id='original'",
                    params![status, result],
                )
                .unwrap();
            assert_eq!(
                ledger.begin_mutation("original", "{}", 100).unwrap(),
                MutationStart::Replay(BrokerResult::err("broker_mutation_result_missing"))
            );
            assert_eq!(ledger.reserved_total().unwrap(), 10.0);
            let row: (String, Option<String>, i64, i64) = ledger.lock().query_row(
                "SELECT status,result_json,created_ms,updated_ms FROM mutations WHERE mutation_id='original'", [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
            assert_eq!(row, (status.into(), result.map(str::to_owned), 1, 1));
        }
    }

    #[test]
    fn mutation_start_preserves_exact_int64_account_and_command_identity() {
        let ledger = Ledger::open_memory().unwrap();
        ledger.activate_account(i64::MAX, "Broker").unwrap();
        let payload = r#"{"type":"cancel_order","ticket":9223372036854775807}"#;
        assert_eq!(
            ledger.begin_mutation("exact", payload, 1).unwrap(),
            MutationStart::Fresh
        );
        ledger
            .finish_mutation("exact", &ok_result(i64::MAX), 2)
            .unwrap();
        assert_eq!(
            ledger
                .begin_mutation(
                    "exact",
                    r#"{ "ticket": 9223372036854775807, "type": "cancel_order" }"#,
                    3
                )
                .unwrap(),
            MutationStart::Replay(ok_result(i64::MAX))
        );
        assert_eq!(
            ledger
                .begin_mutation(
                    "exact",
                    &payload.replace("9223372036854775807", "9223372036854775806"),
                    4
                )
                .unwrap(),
            MutationStart::Uncertain("mutation_id_payload_conflict".into())
        );
        ledger.activate_account(i64::MAX - 1, "Broker").unwrap();
        assert_eq!(
            ledger.begin_mutation("exact", payload, 5).unwrap(),
            MutationStart::Uncertain("mutation_account_mismatch".into())
        );
        ledger.activate_account(i64::MAX, "Broker").unwrap();
        assert_eq!(
            ledger.begin_mutation("exact", payload, 6).unwrap(),
            MutationStart::Replay(ok_result(i64::MAX))
        );
        let count: i64 = ledger
            .lock()
            .query_row("SELECT count(*) FROM mutations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn failed_fresh_receipt_insert_rolls_back_before_returning_dispatch_ownership() {
        let ledger = Ledger::open_memory().unwrap();
        ledger.lock().execute_batch("CREATE TRIGGER reject_receipt BEFORE INSERT ON mutations BEGIN SELECT RAISE(ABORT,'failed receipt persistence'); END;").unwrap();
        assert!(ledger.begin_mutation("not-committed", "{}", 1).is_err());
        let count: i64 = ledger
            .lock()
            .query_row("SELECT count(*) FROM mutations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        ledger
            .lock()
            .execute_batch("DROP TRIGGER reject_receipt;")
            .unwrap();
        assert_eq!(
            ledger.begin_mutation("not-committed", "{}", 2).unwrap(),
            MutationStart::Fresh
        );
        assert_eq!(
            ledger.mutation_status("not-committed").unwrap().as_deref(),
            Some("dispatching")
        );
    }

    #[test]
    fn inflight_becomes_uncertain_on_restart() {
        let l = Ledger::open_memory().unwrap();
        l.begin_mutation("m1", "{\"a\":1}", 1).unwrap();
        assert_eq!(l.mark_inflight_uncertain(5).unwrap(), 1);
        assert!(matches!(
            l.begin_mutation("m1", "{}", 6).unwrap(),
            MutationStart::Uncertain(_)
        ));
        assert_eq!(
            l.uncertain().unwrap(),
            vec![("m1".to_string(), "{\"a\":1}".to_string())]
        );
        l.resolve_uncertain("m1", &BrokerResult::err("not_found"), 7)
            .unwrap();
        assert!(l.uncertain().unwrap().is_empty());
        assert_eq!(
            l.mutation_status("m1").unwrap().as_deref(),
            Some("rejected")
        );
    }

    #[test]
    fn a_late_timeout_cannot_replace_a_definitive_receipt() {
        let l = Ledger::open_memory().unwrap();
        for (id, receipt) in [
            ("accepted", ok_result(42)),
            ("rejected", BrokerResult::err("invalid_volume")),
        ] {
            l.begin_mutation(id, "{}", 1).unwrap();
            l.finish_mutation(id, &receipt, 2).unwrap();
            l.mark_uncertain(id, "caller_timed_out", 3).unwrap();
            assert_eq!(
                l.begin_mutation(id, "{}", 4).unwrap(),
                MutationStart::Replay(receipt)
            );
        }
        assert!(l.uncertain().unwrap().is_empty());
    }

    #[test]
    fn account_switch_suspends_partial_close_and_restores_its_risk_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("accounts.sqlite");
        let payload = r#"{"type":"close_position","ticket":42,"volume":0.01}"#;
        {
            let ledger = Ledger::open(&path).unwrap();
            ledger.activate_account(7, "Broker-A").unwrap();
            ledger.begin_mutation("partial-a", payload, 1).unwrap();
            ledger.mark_uncertain("partial-a", "timeout", 2).unwrap();
            ledger.reserve("t:42", "XAUUSD", 10.0, 100.0, 1).unwrap();
            ledger.activate_account(7, "Broker-B").unwrap();
            assert!(ledger.uncertain().unwrap().is_empty());
            assert_eq!(
                ledger.mutation_status("partial-a").unwrap().as_deref(),
                Some("suspended")
            );
            assert_eq!(ledger.reserved_total().unwrap(), 0.0);
            assert!(
                matches!(ledger.begin_mutation("partial-a", payload, 3).unwrap(), MutationStart::Uncertain(reason) if reason == "mutation_account_mismatch")
            );
            assert!(
                ledger
                    .resolve_uncertain("partial-a", &ok_result(42), 3)
                    .is_err(),
                "B's same-numbered ticket cannot settle A"
            );
            assert!(
                ledger
                    .mutation_receipt("partial-a", payload)
                    .unwrap()
                    .is_none()
            );
            ledger.reserve("t:42", "XAUUSD", 70.0, 100.0, 4).unwrap();
            ledger.release("t:42").unwrap();
            ledger.reserve("t:42", "XAUUSD", 70.0, 100.0, 5).unwrap();
        }
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(ledger.reserved_total().unwrap(), 70.0);
        ledger.activate_account(7, "Broker-A").unwrap();
        assert_eq!(
            ledger.uncertain().unwrap(),
            vec![("partial-a".into(), payload.into())]
        );
        assert_eq!(
            ledger.mutation_status("partial-a").unwrap().as_deref(),
            Some("uncertain")
        );
        assert_eq!(ledger.reserved_total().unwrap(), 10.0);
        assert_eq!(ledger.reservation_keys().unwrap(), vec!["t:42"]);
        assert!(matches!(
            ledger.begin_mutation("partial-a", payload, 6).unwrap(),
            MutationStart::Uncertain(_)
        ));
        assert!(
            ledger
                .mutation_receipt("partial-a", payload)
                .unwrap()
                .is_none()
        );
        ledger.rename_reservation("t:42", "t:43").unwrap();
        ledger.activate_account(7, "Broker-B").unwrap();
        assert_eq!(ledger.reservation_keys().unwrap(), vec!["t:42"]);
        assert_eq!(ledger.reserved_total().unwrap(), 70.0);
    }

    #[test]
    fn migration_binds_legacy_rows_to_the_saved_account_not_the_new_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("legacy.sqlite");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE mutations(mutation_id TEXT PRIMARY KEY,payload_json TEXT NOT NULL,status TEXT NOT NULL,result_json TEXT,error TEXT,created_ms INTEGER NOT NULL,updated_ms INTEGER NOT NULL);
                CREATE TABLE reservations(key TEXT PRIMARY KEY,symbol TEXT NOT NULL,cash REAL NOT NULL,created_ms INTEGER NOT NULL);
                CREATE TABLE kv(key TEXT PRIMARY KEY,value TEXT NOT NULL);
                INSERT INTO mutations VALUES('old','{}','uncertain',NULL,'timeout',1,2);
                INSERT INTO mutations VALUES('old-done','{}','succeeded',NULL,NULL,1,2);
                INSERT INTO reservations VALUES('t:42','XAUUSD',10,1);
                INSERT INTO kv VALUES('account_login','7');
                INSERT INTO kv VALUES('account_server','Broker-A');").unwrap();
        }
        let ledger = Ledger::open(&path).unwrap();
        ledger.activate_account(8, "Broker-B").unwrap();
        assert!(ledger.uncertain().unwrap().is_empty());
        assert_eq!(ledger.reserved_total().unwrap(), 0.0);
        ledger.reserve("t:42", "BTCUSD", 20.0, 100.0, 3).unwrap();
        ledger.activate_account(7, "Broker-A").unwrap();
        assert_eq!(
            ledger.uncertain().unwrap(),
            vec![("old".into(), "{}".into())]
        );
        assert_eq!(
            ledger.mutation_status("old-done").unwrap().as_deref(),
            Some("suspended"),
            "historical terminal receipts cannot be attributed from the last saved account alone"
        );
        assert_eq!(ledger.reserved_total().unwrap(), 10.0);
        assert!(!ledger.activate_account(7, "Broker-A").unwrap());
        drop(ledger);
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(
            ledger.reserved_total().unwrap(),
            10.0,
            "schema migration must be idempotent"
        );
    }

    #[test]
    fn unknown_legacy_identity_is_not_assigned_to_the_first_account_seen() {
        let ledger = Ledger::open_memory().unwrap();
        ledger.begin_mutation("unknown-owner", "{}", 1).unwrap();
        ledger
            .mark_uncertain("unknown-owner", "timeout", 2)
            .unwrap();
        ledger.reserve("t:42", "XAUUSD", 10.0, 100.0, 1).unwrap();
        assert_eq!(
            ledger.uncertain().unwrap().len(),
            1,
            "standalone unbound ledgers keep their existing behavior"
        );
        ledger.activate_account(7, "Broker-A").unwrap();
        assert!(ledger.uncertain().unwrap().is_empty());
        assert_eq!(ledger.reserved_total().unwrap(), 0.0);
        assert_eq!(
            ledger.mutation_status("unknown-owner").unwrap().as_deref(),
            Some("suspended")
        );
        let retained: f64 = ledger
            .lock()
            .query_row(
                "SELECT SUM(cash) FROM reservations WHERE account_key=''",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, 10.0);
        assert!(
            ledger
                .finish_mutation("unknown-owner", &BrokerResult::err("account_switched"), 3)
                .is_err()
        );
    }

    #[test]
    fn mutation_attempt_advances_only_after_rejection_and_survives_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("attempts.sqlite");
        let next;
        {
            let ledger = Ledger::open(&path).unwrap();
            let base = ledger.mutation_attempt("account-a:be:42").unwrap();
            assert_eq!(base, "account-a:be:42");
            let writes = ledger.lock().total_changes();
            assert_eq!(ledger.mutation_attempt(&base).unwrap(), base);
            assert_eq!(
                ledger.lock().total_changes(),
                writes,
                "stable retry lookups must not rewrite SQLite on every quote"
            );
            ledger.begin_mutation(&base, "{}", 1).unwrap();
            assert_eq!(
                ledger.mutation_attempt(&base).unwrap(),
                base,
                "dispatching is not permission to retry"
            );
            ledger.mark_uncertain(&base, "timeout", 2).unwrap();
            assert_eq!(
                ledger.mutation_attempt(&base).unwrap(),
                base,
                "unknown outcomes retain the original id"
            );
            ledger
                .finish_mutation(&base, &BrokerResult::err("broker_busy"), 3)
                .unwrap();
            next = ledger.mutation_attempt(&base).unwrap();
            assert_eq!(next, "account-a:be:42:attempt:1");
            assert_eq!(
                ledger.mutation_attempt(&base).unwrap(),
                next,
                "repeated reads do not allocate another attempt"
            );
            ledger.begin_mutation(&next, "{}", 4).unwrap();
            ledger.finish_mutation(&next, &ok_result(42), 5).unwrap();
            assert_eq!(
                ledger.mutation_attempt(&base).unwrap(),
                next,
                "success remains replayable"
            );
        }
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(ledger.mutation_attempt("account-a:be:42").unwrap(), next);
        let count: i64 = ledger
            .lock()
            .query_row(
                "SELECT COUNT(*) FROM kv WHERE key LIKE 'mutation_attempt:%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            count, 1,
            "one durable pointer per base, no accumulating counter records"
        );
    }

    #[test]
    fn reservations_respect_cap() {
        let l = Ledger::open_memory().unwrap();
        assert!(l.reserve("a", "XAUUSD", 30.0, 50.0, 1).unwrap());
        assert!(!l.reserve("b", "BTCUSD", 30.0, 50.0, 1).unwrap());
        assert!(l.reserve("b", "BTCUSD", 20.0, 50.0, 1).unwrap());
        assert!((l.reserved_total().unwrap() - 50.0).abs() < 1e-9);
        // replacing an existing key does not double count
        assert!(l.reserve("a", "XAUUSD", 30.0, 50.0, 1).unwrap());
        l.release("a").unwrap();
        assert!((l.reserved_total().unwrap() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn lease_is_exclusive_until_expiry() {
        let l = Ledger::open_memory().unwrap();
        assert_eq!(
            l.acquire_lease("phone", 1_000, 30).unwrap(),
            LeaseState::Acquired
        );
        match l.acquire_lease("vps", 2_000, 30).unwrap() {
            LeaseState::HeldBy(info) => assert_eq!(info.engine_id, "phone"),
            other => panic!("{other:?}"),
        }
        assert!(l.heartbeat("phone", 10_000, 30).unwrap());
        assert!(!l.heartbeat("vps", 10_000, 30).unwrap());
        // after TTL without heartbeat anyone may take it
        assert_eq!(
            l.acquire_lease("vps", 10_000 + 31_000, 30).unwrap(),
            LeaseState::Acquired
        );
        assert!(!l.heartbeat("phone", 42_000, 30).unwrap());
        // A lapse nobody took over is renewed, not lost.
        assert!(l.heartbeat("vps", 42_000 + 60_000, 30).unwrap());
        assert_eq!(l.lease(42_000 + 61_000).unwrap().unwrap().engine_id, "vps");
        l.release_lease("vps").unwrap();
        assert!(!l.heartbeat("vps", 42_000, 30).unwrap());
        assert!(l.lease(42_000).unwrap().is_none());
    }

    #[test]
    fn drawings_and_labels_round_trip() {
        let l = Ledger::open_memory().unwrap();
        let d = Drawing {
            id: "d1".into(),
            symbol: "XAUUSD".into(),
            kind: "trend_line".into(),
            points: vec![(1_700_000_000, 2000.5), (1_700_003_600, 2010.0)],
            props: serde_json::json!({"color": "#ff0"}),
            updated_ms: 5,
        };
        l.put_drawing(&d).unwrap();
        assert_eq!(l.drawings("XAUUSD").unwrap(), vec![d.clone()]);
        assert!(l.drawings("BTCUSD").unwrap().is_empty());
        assert!(l.delete_drawing("d1").unwrap());
        assert!(!l.delete_drawing("d1").unwrap());

        let lab = Label {
            id: "l1".into(),
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            kind: "keep".into(),
            features: vec![1.0, 0.5],
            positive: true,
            created_ms: 9,
        };
        l.add_label(&lab).unwrap();
        assert_eq!(l.labels(Some("XAUUSD")).unwrap(), vec![lab.clone()]);
        assert_eq!(l.labels(None).unwrap().len(), 1);
        l.kv_set("settings", "{}").unwrap();
        assert_eq!(l.kv_get("settings").unwrap().as_deref(), Some("{}"));
        assert!(l.kv_get("nope").unwrap().is_none());
        l.kv_delete("settings").unwrap();
        assert!(l.kv_get("settings").unwrap().is_none());
        l.kv_delete("nope").unwrap();
    }
}

fn read_mutation_receipt(
    conn: &Connection,
    account: &str,
    id: &str,
    payload: &str,
) -> Result<Option<BrokerResult>> {
    let row: Option<(String, String, Option<String>)> = conn.query_row(
        "SELECT payload_json,status,result_json FROM mutations WHERE mutation_id=?1 AND account_key=?2",
        params![id, account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional()?;
    let Some((original, status, Some(json))) = row else {
        return Ok(None);
    };
    if !same_payload(&original, payload) || !matches!(status.as_str(), "succeeded" | "rejected") {
        return Ok(None);
    }
    let result: BrokerResult = serde_json::from_str(&json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    if result.ok != (status == "succeeded") {
        return Ok(None);
    }
    Ok(Some(result))
}

/// A strategy's entry, recorded by ticket the moment the broker confirms it,
/// so a partial close that blanks the comment never loses its owner (3.11).
///
/// The ticket is the position the receipt names, else the order: MT5 gives a
/// position the ticket of the order that opened it, and the native transport
/// confirms an entry with the order ticket alone. A pending order is recorded
/// the same way, so the position it becomes is owned too.
fn record_strategy_receipt(
    conn: &Connection,
    scope: &str,
    payload: &str,
    result: &BrokerResult,
) -> Result<()> {
    use crate::model::BrokerCommand;
    if !result.ok || scope.is_empty() {
        return Ok(());
    }
    let Ok(cmd) = serde_json::from_str::<BrokerCommand>(payload) else {
        return Ok(());
    };
    let (comment, ticket) = match &cmd {
        BrokerCommand::Market { comment, .. } => {
            (comment, result.position.filter(|t| *t > 0).or(result.order))
        }
        BrokerCommand::Pending { comment, .. } => (comment, result.order),
        _ => return Ok(()),
    };
    let Some(ticket) = ticket.filter(|t| *t > 0) else {
        return Ok(());
    };
    let tag = comment.split('#').next().unwrap_or_default();
    if tag.starts_with("st:") && tag.len() > 3 {
        conn.execute("INSERT INTO strategy_positions(account_key,ticket,tag) VALUES(?1,?2,?3) ON CONFLICT(account_key,ticket) DO NOTHING", params![scope, ticket, tag])?;
    }
    Ok(())
}

fn active_account(conn: &Connection) -> Result<String> {
    Ok(conn
        .query_row("SELECT value FROM kv WHERE key='ledger_account'", [], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or_default())
}

fn account_scope(login: i64, server: &str) -> String {
    serde_json::to_string(&(server, login)).expect("serializing account identity")
}

/// Accept `[time, price]` with either half written as a JSON number.
fn de_points<'de, D>(d: D) -> std::result::Result<Vec<(i64, f64)>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw: Vec<(f64, f64)> = serde::Deserialize::deserialize(d)?;
    Ok(raw.into_iter().map(|(t, p)| (t as i64, p)).collect())
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    #[test]
    fn same_id_cannot_change_volume_or_stop() {
        let ledger = Ledger::open_memory().unwrap();
        let original = r#"{"volume":0.01,"sl":1990}"#;
        ledger.begin_mutation("intent", original, 1).unwrap();
        ledger
            .finish_mutation(
                "intent",
                &BrokerResult {
                    ok: true,
                    ..Default::default()
                },
                2,
            )
            .unwrap();
        assert!(
            matches!(ledger.begin_mutation("intent", r#"{"volume":1,"sl":1990}"#, 3).unwrap(),
            MutationStart::Uncertain(reason) if reason == "mutation_id_payload_conflict")
        );
        assert!(
            ledger
                .mutation_receipt("intent", r#"{"volume":1,"sl":1990}"#)
                .unwrap()
                .is_none()
        );
        assert!(
            ledger
                .mutation_receipt("intent", original)
                .unwrap()
                .unwrap()
                .ok
        );
    }
    #[test]
    fn json_field_order_is_not_a_different_intent() {
        assert!(same_payload(r#"{"a":1,"b":2}"#, r#"{ "b":2, "a":1 }"#));
        assert!(!same_payload("not-json", "not-json"));
    }
    #[test]
    fn explicit_account_receipts_do_not_use_the_currently_active_account() {
        let ledger = Ledger::open_memory().unwrap();
        ledger.activate_account(7, "Broker-A").unwrap();
        ledger.begin_mutation("same-id", "{}", 1).unwrap();
        let receipt = BrokerResult {
            ok: true,
            order: Some(42),
            ..Default::default()
        };
        ledger.finish_mutation("same-id", &receipt, 2).unwrap();
        assert_eq!(
            ledger.mutation_receipt("same-id", "{}").unwrap(),
            Some(receipt.clone())
        );
        assert!(
            ledger
                .mutation_receipt_for_account(7, "Broker-B", "same-id", "{}")
                .unwrap()
                .is_none(),
            "B can be observed before the engine switches its active ledger away from A"
        );
        assert_eq!(
            ledger
                .mutation_receipt_for_account(7, "Broker-A", "same-id", "{}")
                .unwrap(),
            Some(receipt.clone())
        );
        ledger.activate_account(7, "Broker-B").unwrap();
        assert!(ledger.mutation_receipt("same-id", "{}").unwrap().is_none());
        assert_eq!(
            ledger
                .mutation_receipt_for_account(7, "Broker-A", "same-id", "{}")
                .unwrap(),
            Some(receipt)
        );
    }

    #[test]
    fn receipt_lookup_does_not_create_a_dispatch() {
        let ledger = Ledger::open_memory().unwrap();
        assert!(ledger.mutation_receipt("missing", "{}").unwrap().is_none());
        assert!(ledger.mutation_status("missing").unwrap().is_none());
    }
    #[test]
    fn invalid_risk_cannot_poison_reservations() {
        let ledger = Ledger::open_memory().unwrap();
        for cash in [f64::NAN, f64::INFINITY, -1.0] {
            assert!(ledger.reserve("bad", "XAUUSD", cash, 100.0, 1).is_err());
        }
        assert!(
            ledger
                .reserve("bad-cap", "XAUUSD", 1.0, f64::NAN, 1)
                .is_err()
        );
        assert_eq!(ledger.reserved_total().unwrap(), 0.0);
    }
}
