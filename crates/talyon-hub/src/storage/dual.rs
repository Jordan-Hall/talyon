//! `dual` mode: SQLite and SurrealDB side by side during the move.
//!
//! - Every write runs on SQLite first. SQLite is authoritative: if it
//!   refuses, the statement fails and SurrealDB is not touched.
//! - The same write then runs on SurrealDB with the same parameters, and an
//!   insert keeps the id SQLite gave it. A SurrealDB failure never fails the
//!   request: it is logged and counted ([`Drift`]), and the periodic
//!   comparison (`migrate::verify`, run by `spawn_drift_check`) reports what
//!   differs. Re-running `gd-hub migrate-to-surreal` repairs it.
//! - Reads come from SQLite until `[database] reads = "surreal"`, then from
//!   SurrealDB, with SQLite still written as the way back. From then on a
//!   SurrealDB write failure fails the request too (SQLite already holds it:
//!   counted as drift, as above).
//! - A transaction is open on both; commit goes to SQLite first, then
//!   SurrealDB.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::surreal::SurrealConn;
use super::{Error, Q, Result, Row, TransactionBehavior, Value, sqlite};

/// SurrealDB writes that failed in dual mode, since start.
#[derive(Debug, Default)]
pub struct Drift {
    pub failed_writes: AtomicU64,
    pub unported: AtomicU64,
}

pub struct Dual {
    pub sqlite: rusqlite::Connection,
    pub surreal: SurrealConn,
    pub reads_surreal: bool,
    pub drift: Arc<Drift>,
    /// The SurrealDB side of the open transaction failed: skip it until the end.
    surreal_tx_broken: Cell<bool>,
}

impl Dual {
    pub fn new(
        sqlite: rusqlite::Connection,
        surreal: SurrealConn,
        reads_surreal: bool,
        drift: Arc<Drift>,
    ) -> Dual {
        Dual {
            sqlite,
            surreal,
            reads_surreal,
            drift,
            surreal_tx_broken: Cell::new(false),
        }
    }

    fn note(&self, q: &Q<'_>, e: &Error) {
        if matches!(e, Error::NotPorted(_)) {
            self.drift.unported.fetch_add(1, Ordering::Relaxed);
        } else {
            self.drift.failed_writes.fetch_add(1, Ordering::Relaxed);
        }
        tracing::warn!(statement = %q.label(), "dual: SurrealDB write failed: {e}");
    }

    pub(crate) fn execute(&self, q: &Q<'_>, values: &[Value], in_tx: bool) -> Result<usize> {
        let n = sqlite::execute(&self.sqlite, q, values)?;
        self.follow(q, values, in_tx, n)
    }

    /// Several statements, no parameters: SQLite runs them all, then SurrealDB.
    pub(crate) fn execute_batch(&self, q: &Q<'_>, in_tx: bool) -> Result<()> {
        self.sqlite
            .execute_batch(&q.sqlite)
            .map_err(sqlite::error)?;
        self.follow(q, &[], in_tx, 0).map(|_| ())
    }

    /// The SurrealDB half of a write SQLite has made.
    fn follow(&self, q: &Q<'_>, values: &[Value], in_tx: bool, n: usize) -> Result<usize> {
        if in_tx && self.surreal_tx_broken.get() {
            return Ok(n);
        }
        let id = q.new_id.map(|_| self.sqlite.last_insert_rowid());
        if let Err(e) = self.surreal.execute(q, values, id, in_tx) {
            self.note(q, &e);
            if self.reads_surreal {
                // Reads come from SurrealDB now: a write it lacks must not pass as done.
                return Err(e);
            }
            if in_tx {
                self.surreal_tx_broken.set(true);
            }
        }
        Ok(n)
    }

    pub(crate) fn rows(&self, q: &Q<'_>, values: &[Value], in_tx: bool) -> Result<Vec<Row>> {
        if self.reads_surreal {
            self.surreal.rows(q, values, in_tx)
        } else {
            sqlite::rows(&self.sqlite, q, values)
        }
    }

    pub(crate) fn begin(&self, behavior: TransactionBehavior) -> Result<()> {
        sqlite::begin(&self.sqlite, behavior)?;
        self.surreal_tx_broken.set(false);
        if let Err(e) = self.surreal.begin() {
            if self.reads_surreal {
                let _ = self.sqlite.execute_batch("ROLLBACK");
                return Err(e);
            }
            self.surreal_tx_broken.set(true);
            self.drift.failed_writes.fetch_add(1, Ordering::Relaxed);
            tracing::warn!("dual: SurrealDB transaction did not start: {e}");
        }
        Ok(())
    }

    pub(crate) fn finish(&self, commit: bool) -> Result<()> {
        let broken = self.surreal_tx_broken.replace(false);
        let sql = sqlite::finish(&self.sqlite, commit);
        // SQLite decided; SurrealDB follows it, or gives up its half if SQLite failed.
        let follow = commit && sql.is_ok() && !broken;
        if let Err(e) = self.surreal.finish(follow) {
            self.drift.failed_writes.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(
                "dual: SurrealDB {} failed: {e}",
                if follow { "commit" } else { "cancel" }
            );
        }
        sql
    }
}
