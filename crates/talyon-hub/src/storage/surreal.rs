//! The SurrealDB backend.
//!
//! The SDK is async and the hub's store is called synchronously, under the
//! hub's one database lock (as the SQLite connection always was). Each
//! connection therefore owns a small runtime of its own: a statement is
//! spawned onto it and the caller's thread waits for the answer. That works
//! from plain threads, from multi-threaded tokio workers and from
//! single-threaded test runtimes alike, and never nests one runtime's
//! `block_on` inside another.
//!
//! The lock also keeps what it always kept: one request at a time reads,
//! decides and writes, so the read-then-write rules (refresh-token reuse,
//! seats, claims) hold exactly as they did on SQLite. Transactions are
//! SurrealDB's own (`BEGIN` … `COMMIT` on the session), so a request that
//! wrote in a transaction on SQLite is all-or-nothing here too.
//!
//! In service the connection signs in as the hub's namespace user (never
//! root). In tests the embedded `mem://` engine needs no sign-in.

use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::any::Any;
use surrealdb::method::Transaction as SdkTransaction;
use surrealdb::types::{Number, RecordIdKey, Value as SValue, Variables};

use super::{Error, Q, Result, Row, Value};

/// Where the store lives in SurrealDB.
#[derive(Clone)]
pub struct Target {
    /// `mem://` (tests), `surrealkv://path`, or `ws(s)://host[/rpc]`.
    pub url: String,
    pub ns: String,
    pub db: String,
    /// The namespace user; None for the embedded engines.
    pub user: Option<(String, String)>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("url", &self.url)
            .field("ns", &self.ns)
            .field("db", &self.db)
            .field("user", &self.user.as_ref().map(|(u, _)| u))
            .finish()
    }
}

impl Target {
    /// A fresh in-memory database, for tests.
    pub fn memory() -> Target {
        Target {
            url: "mem://".into(),
            ns: "test".into(),
            db: "hub".into(),
            user: None,
        }
    }
}

/// One session for every statement (a clone of a `Surreal` handle is a new
/// session, so it is shared, never cloned, outside transactions); a
/// transaction runs on a session of its own.
pub struct SurrealConn {
    db: Arc<Surreal<Any>>,
    rt: Option<tokio::runtime::Runtime>,
    tx: RefCell<Option<Arc<SdkTransaction<Any>>>>,
    target: Target,
}

impl Drop for SurrealConn {
    fn drop(&mut self) {
        // Never block a caller that is itself on a runtime.
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("talyon-hub-surreal")
        // SurrealDB 4 nests its query futures deeper than 3 did: on tokio's default
        // 2 MiB the in-memory engine overflowed the stack in the tests (15 Nov).
        .thread_stack_size(8 * 1024 * 1024)
        .enable_all()
        .build()
        .map_err(|e| Error::Backend(format!("surreal runtime: {e}")))
}

/// How long one round trip may take. The hub waits under its database lock,
/// so a stalled connection must fail the request, not freeze every other one.
pub const STATEMENT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long applying the store's schema may take. It runs once at connect, never
/// under the request lock, and SurrealDB 4's embedded engine takes about 20 s for
/// it in a debug build (15 Nov), so the statement limit is too tight.
pub const SCHEMA_TIMEOUT: Duration = Duration::from_secs(180);

/// Run `f` on `rt` and wait for it from this thread, at most [`STATEMENT_TIMEOUT`].
fn wait<F, T>(rt: &tokio::runtime::Runtime, f: F) -> Result<T>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    wait_for(rt, f, STATEMENT_TIMEOUT)
}

/// [`wait`] with its own limit.
fn wait_for<F, T>(rt: &tokio::runtime::Runtime, f: F, limit: Duration) -> Result<T>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (send, recv) = std::sync::mpsc::sync_channel(1);
    rt.spawn(async move {
        if let Ok(v) = tokio::time::timeout(limit, f).await {
            let _ = send.send(v);
        }
    });
    recv.recv_timeout(limit + Duration::from_secs(1))
        .map_err(|_| {
            Error::Backend(format!(
                "SurrealDB did not answer within {} s",
                limit.as_secs()
            ))
        })
}

impl SurrealConn {
    /// Connect, sign in, select the namespace and database, and apply the
    /// store's schema (idempotent).
    pub fn open(target: &Target) -> Result<SurrealConn> {
        let rt = runtime()?;
        let t = target.clone();
        let db = wait(&rt, async move {
            let db = surrealdb::engine::any::connect(t.url.as_str()).await?;
            if let Some((user, pass)) = &t.user {
                db.signin(surrealdb::opt::auth::Namespace {
                    namespace: t.ns.clone(),
                    username: user.clone(),
                    password: pass.clone(),
                })
                .await?;
            }
            db.use_ns(t.ns.as_str()).use_db(t.db.as_str()).await?;
            Ok::<_, surrealdb::Error>(db)
        })?
        .map_err(error)?;
        let conn = SurrealConn {
            db: Arc::new(db),
            rt: Some(rt),
            tx: RefCell::new(None),
            target: target.clone(),
        };
        conn.apply_schema()?;
        Ok(conn)
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt
            .as_ref()
            .expect("runtime lives as long as the connection")
    }

    /// Define every table, field, index and rule (`surreal/0*_store_*.surql`)
    /// when they changed since the last connect (a digest in `store_meta`), so
    /// a restart does not rebuild every index. The copy switch is turned off
    /// on every connect, whatever the digest says.
    pub fn apply_schema(&self) -> Result<()> {
        self.raw(
            "DEFINE PARAM OVERWRITE $gd_copying VALUE false;
             DEFINE TABLE IF NOT EXISTS store_meta SCHEMAFULL;
             DEFINE FIELD IF NOT EXISTS digest ON store_meta TYPE string;
             DEFINE FIELD IF NOT EXISTS applied ON store_meta TYPE datetime;",
            Variables::new(),
        )?;
        let digest = super::schema::digest();
        let mut have = self.raw(
            "SELECT VALUE digest FROM store_meta:schema;",
            Variables::new(),
        )?;
        if let Some(SValue::Array(a)) = have.pop() {
            if a.into_inner().first() == Some(&SValue::String(digest.clone())) {
                return Ok(());
            }
        }
        for (name, text) in super::schema::STORE_SCHEMA {
            self.raw_within(text, Variables::new(), SCHEMA_TIMEOUT)
                .map_err(|e| Error::Backend(format!("schema {name}: {e}")))?;
        }
        let mut vars = Variables::new();
        vars.insert("digest", SValue::String(digest));
        self.raw(
            "UPSERT store_meta:schema SET digest = $digest, applied = time::now();",
            vars,
        )?;
        Ok(())
    }

    /// Run SurrealQL as it is; every statement's result, or the first error.
    pub fn raw(&self, text: &str, vars: Variables) -> Result<Vec<SValue>> {
        self.raw_within(text, vars, STATEMENT_TIMEOUT)
    }

    /// [`raw`](Self::raw) with its own time limit.
    fn raw_within(&self, text: &str, vars: Variables, limit: Duration) -> Result<Vec<SValue>> {
        let text = text.to_string();
        let tx = self.tx.borrow().clone();
        let db = self.db.clone();
        wait_for(
            self.rt(),
            async move {
                let mut res = match &tx {
                    Some(t) => t.query(text).bind(vars).await?,
                    None => db.query(text).bind(vars).await?,
                };
                let mut errors: Vec<(usize, surrealdb::Error)> =
                    res.take_errors().into_iter().collect();
                errors.sort_by_key(|(i, _)| *i);
                // In a failed transaction every other statement reports "not executed": name the cause.
                let cause = errors
                    .iter()
                    .position(|(_, e)| !is_knock_on(e))
                    .unwrap_or(0);
                if !errors.is_empty() {
                    return Err(errors.swap_remove(cause).1);
                }
                let n = res.num_statements();
                let mut out = Vec::with_capacity(n);
                for i in 0..n {
                    out.push(res.take::<SValue>(i)?);
                }
                Ok(out)
            },
            limit,
        )?
        .map_err(error)
    }

    /// Run a statement's twin; the last statement's result. In a
    /// transaction it joins it; otherwise a multi-statement twin runs as one
    /// transaction of its own. `id` is the new row's id when the statement
    /// takes one (`Q::new_id`): given (dual mode, SQLite's), or allocated.
    fn run(
        &self,
        q: &Q<'_>,
        values: &[Value],
        id: Option<i64>,
        in_tx: bool,
    ) -> Result<(SValue, Option<i64>)> {
        let Some(twin) = q.surreal.as_deref() else {
            return Err(Error::NotPorted(q.label()));
        };
        let mut vars = Variables::new();
        for (i, v) in values.iter().enumerate() {
            vars.insert(format!("p{}", i + 1), to_surreal(v));
        }
        let twin = twin.trim().trim_end_matches(';').trim_end();
        let (body, allocate) = match (q.new_id, id) {
            (Some(table), Some(id)) => {
                vars.insert("id", SValue::Number(Number::Int(id)));
                (
                    format!(
                        "UPSERT type::record('seq', '{table}') SET n = math::max([n ?? 0, $id]);\n{twin};"
                    ),
                    false,
                )
            }
            (Some(table), None) => (
                format!(
                    "LET $id = (UPSERT ONLY type::record('seq', '{table}') SET n = (n ?? 0) + {} RETURN VALUE n);\n{twin};\nRETURN $id;",
                    q.new_ids
                ),
                true,
            ),
            (None, _) => (format!("{twin};"), false),
        };
        let mut results = if in_tx {
            self.raw(&body, vars)?
        } else {
            let mut r = self.raw(
                &format!("BEGIN TRANSACTION;\n{body}\nCOMMIT TRANSACTION;"),
                vars,
            )?;
            // BEGIN and COMMIT answer NONE of their own.
            r.pop();
            if !r.is_empty() {
                r.remove(0);
            }
            r
        };
        let given = if allocate {
            match results.pop() {
                Some(SValue::Number(n)) => n.to_int(),
                other => {
                    return Err(Error::Backend(format!(
                        "no new id for {}: {other:?}",
                        q.label()
                    )));
                }
            }
        } else {
            id
        };
        let last = results.pop().unwrap_or(SValue::None);
        Ok((last, given))
    }

    pub(crate) fn execute(
        &self,
        q: &Q<'_>,
        values: &[Value],
        id: Option<i64>,
        in_tx: bool,
    ) -> Result<(usize, Option<i64>)> {
        let (last, id) = self.run(q, values, id, in_tx)?;
        let n = match last {
            SValue::Array(a) => a.len(),
            SValue::Number(n) => n.to_int().unwrap_or(0).max(0) as usize,
            SValue::Object(_) => 1,
            _ => 0,
        };
        Ok((n, id))
    }

    pub(crate) fn rows(&self, q: &Q<'_>, values: &[Value], in_tx: bool) -> Result<Vec<Row>> {
        let (last, _) = self.run(q, values, None, in_tx)?;
        Ok(match last {
            SValue::None | SValue::Null => Vec::new(),
            SValue::Array(items) => items.into_iter().map(row).collect::<Result<_>>()?,
            v => vec![row(v)?],
        })
    }

    pub(crate) fn begin(&self) -> Result<()> {
        let db = (*self.db).clone();
        let t = wait(self.rt(), async move { db.begin().await })?.map_err(error)?;
        *self.tx.borrow_mut() = Some(Arc::new(t));
        Ok(())
    }

    pub(crate) fn finish(&self, commit: bool) -> Result<()> {
        let Some(t) = self.tx.borrow_mut().take() else {
            return Ok(());
        };
        // Every statement has finished by now, so this is the only handle.
        let t =
            Arc::try_unwrap(t).map_err(|_| Error::Backend("transaction still in use".into()))?;
        wait(self.rt(), async move {
            if commit {
                t.commit().await.map(|_| ())
            } else {
                t.cancel().await.map(|_| ())
            }
        })?
        .map_err(error)
    }

    /// What the store needs from the server, tried on a scratch table
    /// (`gd_preflight`, removed afterwards): the hub user may define tables,
    /// indexes, events, functions and params; a unique index and an event
    /// refuse; an interactive transaction cancels and commits; a failing
    /// multi-statement transaction leaves nothing. Then round-trip times.
    /// Each line: (check, passed, detail).
    pub fn preflight(&self) -> Vec<(String, bool, String)> {
        let mut out = Vec::new();
        let mut check = |name: &str, r: Result<String>| {
            let (ok, detail) = match r {
                Ok(d) => (true, d),
                Err(e) => (false, e.to_string()),
            };
            out.push((name.to_string(), ok, detail));
        };
        let count = |s: &SurrealConn, k: &str| -> Result<i64> {
            let mut vars = Variables::new();
            vars.insert("k", SValue::String(k.into()));
            match s
                .raw(
                    "RETURN count(SELECT VALUE id FROM gd_preflight WHERE k = $k);",
                    vars,
                )?
                .pop()
            {
                Some(SValue::Number(n)) => Ok(n.to_int().unwrap_or(-1)),
                other => Err(Error::Backend(format!("unexpected {other:?}"))),
            }
        };
        let expect_refused = |r: Result<Vec<SValue>>| match r {
            Err(e) if e.is_constraint() => Ok(format!("refused ({e})")),
            Err(e) => Err(Error::Backend(format!(
                "refused, but not as a constraint: {e}"
            ))),
            Ok(_) => Err(Error::Backend("accepted".into())),
        };
        check(
            "define table, index, event, function, param",
            self.raw(
                "DEFINE TABLE OVERWRITE gd_preflight SCHEMAFULL;
                 DEFINE FIELD OVERWRITE k ON gd_preflight TYPE string;
                 DEFINE INDEX OVERWRITE gd_preflight_k ON gd_preflight FIELDS k UNIQUE;
                 DEFINE EVENT OVERWRITE gd_preflight_refuse ON TABLE gd_preflight WHEN $after.k = 'refuse' THEN { THROW 'refused by event' };
                 DEFINE FUNCTION OVERWRITE fn::gd_preflight() { RETURN 1 };
                 DEFINE PARAM OVERWRITE $gd_preflight VALUE 1;",
                Variables::new(),
            )
            .map(|_| "ok".into()),
        );
        check(
            "create",
            self.raw("CREATE gd_preflight SET k = 'a';", Variables::new())
                .map(|_| "ok".into()),
        );
        check(
            "unique index refuses a duplicate",
            expect_refused(self.raw("CREATE gd_preflight SET k = 'a';", Variables::new())),
        );
        check(
            "event THROW refuses",
            expect_refused(self.raw("CREATE gd_preflight SET k = 'refuse';", Variables::new())),
        );
        check(
            "function and param",
            self.raw(
                "RETURN fn::gd_preflight() + $gd_preflight;",
                Variables::new(),
            )
            .and_then(|mut r| match r.pop() {
                Some(SValue::Number(n)) if n.to_int() == Some(2) => Ok("ok".into()),
                other => Err(Error::Backend(format!("unexpected {other:?}"))),
            }),
        );
        check(
            "interactive transaction cancels",
            (|| {
                self.begin()?;
                self.raw("CREATE gd_preflight SET k = 'cancelled';", Variables::new())?;
                let inside = count(self, "cancelled")?;
                self.finish(false)?;
                let after = count(self, "cancelled")?;
                if inside == 1 && after == 0 {
                    Ok("ok".into())
                } else {
                    Err(Error::Backend(format!(
                        "saw {inside} inside, {after} after"
                    )))
                }
            })(),
        );
        check(
            "interactive transaction commits",
            (|| {
                self.begin()?;
                self.raw("CREATE gd_preflight SET k = 'committed';", Variables::new())?;
                self.finish(true)?;
                if count(self, "committed")? == 1 {
                    Ok("ok".into())
                } else {
                    Err(Error::Backend("not there after commit".into()))
                }
            })(),
        );
        check(
            "a failing transaction leaves nothing",
            (|| {
                let r = self.raw("BEGIN TRANSACTION; CREATE gd_preflight SET k = 'half'; THROW 'stop'; COMMIT TRANSACTION;", Variables::new());
                if r.is_ok() {
                    return Err(Error::Backend("the THROW did not fail the query".into()));
                }
                if count(self, "half")? == 0 {
                    Ok("ok".into())
                } else {
                    Err(Error::Backend("the first statement stayed".into()))
                }
            })(),
        );
        let mut times: Vec<f64> = Vec::new();
        let timed = (|| {
            for _ in 0..20 {
                let t = std::time::Instant::now();
                self.raw("RETURN 1;", Variables::new())?;
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            Ok(format!(
                "p50 {:.1} ms, max {:.1} ms over 20",
                times[10], times[19]
            ))
        })();
        check("round trip", timed);
        check(
            "clean up",
            self.raw("REMOVE TABLE gd_preflight; REMOVE FUNCTION fn::gd_preflight; REMOVE PARAM $gd_preflight;", Variables::new()).map(|_| "ok".into()),
        );
        out
    }

    /// Bound a wait on the remote engine; the embedded ones never stall.
    pub fn health(&self, within: Duration) -> Result<()> {
        let db = self.db.clone();
        wait(self.rt(), async move {
            tokio::time::timeout(within, db.health()).await
        })?
        .map_err(|_| Error::Backend("SurrealDB did not answer in time".into()))?
        .map_err(error)
    }
}

fn row(v: SValue) -> Result<Row> {
    Ok(match v {
        SValue::Array(items) => {
            Row::positional(items.into_iter().map(from_surreal).collect::<Result<_>>()?)
        }
        SValue::Object(o) => Row::named(
            o.into_inner()
                .into_iter()
                .map(|(k, v)| Ok((k, from_surreal(v)?)))
                .collect::<Result<_>>()?,
        ),
        v => Row::positional(vec![from_surreal(v)?]),
    })
}

pub(crate) fn to_surreal(v: &Value) -> SValue {
    match v {
        Value::Null => SValue::None,
        Value::Integer(i) => SValue::Number(Number::Int(*i)),
        Value::Real(f) => SValue::Number(Number::Float(*f)),
        Value::Text(s) => SValue::String(s.clone()),
        Value::Blob(b) => SValue::Bytes(b.clone().into()),
    }
}

pub(crate) fn from_surreal(v: SValue) -> Result<Value> {
    Ok(match v {
        SValue::None | SValue::Null => Value::Null,
        SValue::Bool(b) => Value::Integer(b as i64),
        SValue::Number(Number::Int(i)) => Value::Integer(i),
        SValue::Number(n) => Value::Real(n.to_f64().unwrap_or(f64::NAN)),
        SValue::String(s) => Value::Text(s),
        SValue::Bytes(b) => Value::Blob(b.into_inner().to_vec()),
        SValue::RecordId(r) => match r.key {
            RecordIdKey::Number(i) => Value::Integer(i),
            RecordIdKey::String(s) => Value::Text(s),
            other => {
                return Err(Error::Backend(format!(
                    "a composite record id ({other:?}) cannot be read as a column; select its fields"
                )));
            }
        },
        SValue::Datetime(d) => Value::Text(d.to_string()),
        SValue::Uuid(u) => Value::Text(u.to_string()),
        v @ (SValue::Array(_) | SValue::Object(_)) => Value::Text(v.into_json_value().to_string()),
        other => {
            return Err(Error::Backend(format!(
                "unexpected SurrealDB value {other:?}"
            )));
        }
    })
}

/// SurrealDB's refusals, sorted as SQLite's were: a broken rule is a
/// constraint (409 at the API), anything else an engine error.
pub(crate) fn error(e: surrealdb::Error) -> Error {
    let msg = e.to_string();
    if e.is_thrown() || is_constraint(&msg) {
        return Error::Constraint(msg);
    }
    Error::Backend(msg)
}

/// "Not executed" and "cannot commit": the knock-on of an earlier failure.
fn is_knock_on(e: &surrealdb::Error) -> bool {
    let m = e.message();
    m.contains("not executed") || m.contains("Cannot COMMIT") || m.contains("Cannot CANCEL")
}

fn is_constraint(msg: &str) -> bool {
    const SIGNS: &[&str] = &[
        "already contains",
        "already exists",
        "must conform to",
        "Couldn't coerce",
        "Expected a",
        "but found",
        "An error occurred:",
    ];
    SIGNS.iter().any(|s| msg.contains(s))
}
