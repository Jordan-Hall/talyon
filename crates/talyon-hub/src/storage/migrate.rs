//! Copy the hub's SQLite store into SurrealDB, and compare the two.
//!
//! [`copy`] is idempotent: run it again and SurrealDB ends up holding exactly
//! what SQLite holds (rows upserted parents first, rows SQLite no longer has
//! deleted children first, id counters raised to the highest id). Rules that
//! write elsewhere (revision counters, the brand tree) are paused while it
//! runs (`$gd_copying`), so copied rows arrive as they are; rules that only
//! refuse (foreign keys, brand checks) stay on and check every row.
//!
//! [`verify`] compares per table: row counts, a SHA-256 over every row in
//! key order (both sides read back to SQLite's column values), the keys that
//! differ, and a deep column-by-column read of random rows fetched one by
//! one. Nothing it prints is a value: tables, counts, digests and keys only
//! for tables whose keys are ids (never emails or tokens).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use surrealdb::types::{Array, Number, Object, Value as SValue, Variables};

use super::schema::{self, Key, Table};
use super::surreal::{SurrealConn, from_surreal, to_surreal};
use super::{Result, Value, sqlite};

/// Rows sent to SurrealDB per statement.
const BATCH: usize = 200;

#[derive(Debug, Default, Clone)]
pub struct TableCopy {
    pub table: String,
    pub rows: usize,
    pub removed: usize,
}

#[derive(Debug, Default, Clone)]
pub struct TableCheck {
    pub table: String,
    pub sqlite_rows: usize,
    pub surreal_rows: usize,
    pub sqlite_digest: String,
    pub surreal_digest: String,
    /// Keys present on one side only, or different (at most 10, ids only).
    pub differences: Vec<String>,
    pub differing: usize,
    pub sampled: usize,
    pub sample_failures: Vec<String>,
}

impl TableCheck {
    pub fn ok(&self) -> bool {
        self.sqlite_rows == self.surreal_rows
            && self.sqlite_digest == self.surreal_digest
            && self.sample_failures.is_empty()
    }
}

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub copied: Vec<TableCopy>,
    pub checked: Vec<TableCheck>,
    pub counters: Vec<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.checked.iter().all(TableCheck::ok) && self.counters.is_empty()
    }

    pub fn drifted(&self) -> Vec<&TableCheck> {
        self.checked.iter().filter(|c| !c.ok()).collect()
    }

    /// The printable report: tables, counts and digests, never values.
    pub fn render(&self) -> String {
        let mut s = String::new();
        if !self.copied.is_empty() {
            let rows: usize = self.copied.iter().map(|c| c.rows).sum();
            let removed: usize = self.copied.iter().map(|c| c.removed).sum();
            let _ = writeln!(
                s,
                "copied {} tables, {rows} rows ({removed} stale rows removed)",
                self.copied.len()
            );
        }
        let _ = writeln!(
            s,
            "{:<32} {:>8} {:>8}  {:<16} {:<16} {:>6}  result",
            "table", "sqlite", "surreal", "sha256 sqlite", "sha256 surreal", "deep"
        );
        for c in &self.checked {
            let _ = writeln!(
                s,
                "{:<32} {:>8} {:>8}  {:<16} {:<16} {:>6}  {}",
                c.table,
                c.sqlite_rows,
                c.surreal_rows,
                &c.sqlite_digest[..16.min(c.sqlite_digest.len())],
                &c.surreal_digest[..16.min(c.surreal_digest.len())],
                c.sampled,
                if c.ok() {
                    "ok".to_string()
                } else {
                    format!(
                        "DIFFERS ({} rows)",
                        c.differing.max(c.sample_failures.len())
                    )
                }
            );
            for d in &c.differences {
                let _ = writeln!(s, "    {d}");
            }
            for f in &c.sample_failures {
                let _ = writeln!(s, "    deep: {f}");
            }
        }
        for c in &self.counters {
            let _ = writeln!(s, "counter: {c}");
        }
        let total_rows: usize = self.checked.iter().map(|c| c.sqlite_rows).sum();
        let _ = writeln!(
            s,
            "{}: {} tables, {total_rows} rows; {} differ",
            if self.ok() {
                "VERIFIED"
            } else {
                "NOT VERIFIED"
            },
            self.checked.len(),
            self.drifted().len()
        );
        s
    }
}

/// Tables in an order where every parent comes before its children.
pub fn parents_first(tables: &[Table]) -> Vec<Table> {
    let mut done: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    let mut left: Vec<&Table> = tables.iter().collect();
    while !left.is_empty() {
        let before = left.len();
        left.retain(|t| {
            let ready = t.foreign_keys.iter().all(|fk| {
                fk.parent == t.name
                    || done.contains(&fk.parent)
                    || !tables.iter().any(|x| x.name == fk.parent)
            });
            if ready {
                done.insert(t.name.clone());
                out.push((*t).clone());
            }
            !ready
        });
        if left.len() == before {
            // A cycle between tables: keep going in name order (none today).
            out.extend(left.drain(..).cloned());
        }
    }
    out
}

/// One SQLite row: its key (for matching) and its column values.
struct SqlRow {
    key: Vec<Value>,
    values: Vec<Value>,
}

fn select_all(c: &rusqlite::Connection, t: &Table) -> Result<Vec<SqlRow>> {
    let cols: Vec<String> = t
        .columns
        .iter()
        .map(|c| format!("\"{}\"", c.name))
        .collect();
    let key_cols = t.key_columns();
    let order = if key_cols.is_empty() {
        "rowid".to_string()
    } else {
        key_cols
            .iter()
            .map(|k| format!("\"{k}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let sql = format!(
        "SELECT {} FROM \"{}\" ORDER BY {order}",
        cols.join(", "),
        t.name
    );
    let rows = sqlite::rows(c, &super::Q::from(sql.as_str()), &[])?;
    let idx: Vec<usize> = key_cols
        .iter()
        .map(|k| {
            t.columns
                .iter()
                .position(|c| &c.name == k)
                .expect("key column")
        })
        .collect();
    Ok(rows
        .into_iter()
        .map(|r| {
            let values = r.values().to_vec();
            SqlRow {
                key: idx.iter().map(|&i| values[i].clone()).collect(),
                values,
            }
        })
        .collect())
}

/// A SQLite value as SurrealDB will hold it in this column.
fn field_value(t: &Table, col: usize, v: &Value) -> SValue {
    let ty = schema::field_type(&t.columns[col]);
    match (ty.trim_start_matches("option<").trim_end_matches('>'), v) {
        // A REAL column holding a whole number: SQLite reads it back as REAL.
        ("number", Value::Integer(i)) => SValue::Number(Number::Float(*i as f64)),
        _ => to_surreal(v),
    }
}

/// The record content of a row: every field but the record id.
fn content(t: &Table, row: &SqlRow) -> Object {
    let mut o = Object::new();
    for (i, c) in t.columns.iter().enumerate() {
        let Some(field) = t.field(&c.name) else {
            continue;
        };
        if row.values[i] == Value::Null {
            continue;
        }
        o.insert(field, field_value(t, i, &row.values[i]));
    }
    o
}

/// Copy every table. `dry_run` checks the source only (the copy is then
/// proven by copying into an in-memory engine: see `main.rs`).
pub fn copy(src: &rusqlite::Connection, dst: &SurrealConn) -> Result<Vec<TableCopy>> {
    let tables = parents_first(&schema::tables(src).map_err(sqlite::error)?);
    dst.raw(
        "DEFINE PARAM OVERWRITE $gd_copying VALUE true;",
        Variables::new(),
    )?;
    let result = copy_tables(src, dst, &tables);
    // Whatever happened, the rules that write come back on.
    let back = dst.raw(
        "DEFINE PARAM OVERWRITE $gd_copying VALUE false;",
        Variables::new(),
    );
    let out = result?;
    back?;
    Ok(out)
}

fn copy_tables(
    src: &rusqlite::Connection,
    dst: &SurrealConn,
    tables: &[Table],
) -> Result<Vec<TableCopy>> {
    let mut out = Vec::new();
    let mut keys: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for t in tables {
        let rows = select_all(src, t)?;
        let mut seen = BTreeSet::new();
        for chunk in rows.chunks(BATCH) {
            let mut batch = Vec::with_capacity(chunk.len());
            for r in chunk {
                seen.insert(key_text(&r.key));
                let mut item = Object::new();
                item.insert("v".to_string(), SValue::Object(content(t, r)));
                item.insert(
                    "k".to_string(),
                    SValue::Array(Array::from(
                        r.key.iter().map(to_surreal).collect::<Vec<_>>(),
                    )),
                );
                batch.push(SValue::Object(item));
            }
            let mut vars = Variables::new();
            vars.insert("rows", SValue::Array(Array::from(batch)));
            let stmt = match &t.key {
                Key::IdInt | Key::IdText => format!(
                    "FOR $r IN $rows {{ UPSERT type::record('{0}', $r.k[0]) CONTENT $r.v; }};",
                    t.name
                ),
                Key::Fields(cols) => {
                    let found: Vec<String> = cols
                        .iter()
                        .enumerate()
                        .map(|(i, c)| format!("{} = $r.k[{i}]", t.field(c).expect("key field")))
                        .collect();
                    format!(
                        "FOR $r IN $rows {{ LET $f = (SELECT VALUE id FROM {0} WHERE {1} LIMIT 1)[0]; IF $f != NONE {{ UPDATE $f CONTENT $r.v; }} ELSE {{ CREATE {0} CONTENT $r.v; }}; }};",
                        t.name,
                        found.join(" AND ")
                    )
                }
                Key::None => String::new(),
            };
            if !stmt.is_empty() {
                dst.raw(
                    &format!("BEGIN TRANSACTION; {stmt} COMMIT TRANSACTION;"),
                    vars,
                )?;
            }
        }
        if t.key == Key::None {
            // No key to match on: the table is replaced whole, in one transaction.
            let all: Vec<SValue> = rows.iter().map(|r| SValue::Object(content(t, r))).collect();
            let mut vars = Variables::new();
            vars.insert("rows", SValue::Array(Array::from(all)));
            dst.raw(&format!("BEGIN TRANSACTION; DELETE {0}; FOR $r IN $rows {{ CREATE {0} CONTENT $r; }}; COMMIT TRANSACTION;", t.name), vars)?;
        }
        if t.key == Key::IdInt {
            let max = rows
                .iter()
                .filter_map(|r| match r.key.first() {
                    Some(Value::Integer(i)) => Some(*i),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            let mut vars = Variables::new();
            vars.insert("max", SValue::Number(Number::Int(max)));
            dst.raw(
                &format!(
                    "UPSERT type::record('seq', '{}') SET n = math::max([n ?? 0, $max]);",
                    t.name
                ),
                vars,
            )?;
        }
        keys.insert(t.name.clone(), seen);
        out.push(TableCopy {
            table: t.name.clone(),
            rows: rows.len(),
            removed: 0,
        });
    }
    // What SQLite no longer has goes, children first.
    for t in tables.iter().rev() {
        if t.key == Key::None {
            continue;
        }
        let have = keys.get(&t.name).cloned().unwrap_or_default();
        let theirs = surreal_keys(dst, t)?;
        let extra: Vec<(String, SValue)> = theirs
            .into_iter()
            .filter(|(k, _)| !have.contains(k))
            .collect();
        for chunk in extra.chunks(BATCH) {
            let mut vars = Variables::new();
            vars.insert(
                "ids",
                SValue::Array(Array::from(
                    chunk.iter().map(|(_, id)| id.clone()).collect::<Vec<_>>(),
                )),
            );
            dst.raw(
                "BEGIN TRANSACTION; FOR $id IN $ids { DELETE $id; }; COMMIT TRANSACTION;",
                vars,
            )?;
        }
        if let Some(c) = out.iter_mut().find(|c| c.table == t.name) {
            c.removed = extra.len();
        }
    }
    Ok(out)
}

fn key_text(key: &[Value]) -> String {
    let mut s = String::new();
    for v in key {
        canon(&mut s, v);
        s.push('\u{1f}');
    }
    s
}

/// Every record's key (as text, for matching) and record id.
fn surreal_keys(dst: &SurrealConn, t: &Table) -> Result<Vec<(String, SValue)>> {
    let cols = t.key_columns();
    let reads: Vec<String> = cols
        .iter()
        .map(|c| match t.field(c) {
            None => "record::id(id)".to_string(),
            Some(f) => f,
        })
        .collect();
    let mut res = dst.raw(
        &format!("SELECT VALUE [id, [{}]] FROM {};", reads.join(", "), t.name),
        Variables::new(),
    )?;
    let mut out = Vec::new();
    if let Some(SValue::Array(items)) = res.pop() {
        for item in items.into_iter() {
            let SValue::Array(pair) = item else { continue };
            let mut pair = pair.into_inner();
            let key = pair.pop();
            let id = pair.pop().unwrap_or(SValue::None);
            let Some(SValue::Array(key)) = key else {
                continue;
            };
            let key: Vec<Value> = key
                .into_inner()
                .into_iter()
                .map(from_surreal)
                .collect::<Result<_>>()?;
            out.push((key_text(&key), id));
        }
    }
    Ok(out)
}

fn canon(s: &mut String, v: &Value) {
    match v {
        Value::Null => s.push('N'),
        Value::Integer(i) => {
            let _ = write!(s, "i{i}");
        }
        Value::Real(f) => {
            let _ = write!(s, "r{f:?}");
        }
        Value::Text(t) => {
            let _ = write!(s, "t{}:{t}", t.len());
        }
        Value::Blob(b) => {
            s.push('b');
            for x in b {
                let _ = write!(s, "{x:02x}");
            }
        }
    }
}

/// Read SurrealDB's records of `t` back as SQLite rows (key text -> row text).
fn surreal_rows(dst: &SurrealConn, t: &Table) -> Result<BTreeMap<String, Vec<String>>> {
    let mut res = dst.raw(&format!("SELECT * FROM {};", t.name), Variables::new())?;
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(SValue::Array(items)) = res.pop() else {
        return Ok(out);
    };
    for item in items.into_iter() {
        let SValue::Object(o) = item else { continue };
        let values = row_from_object(t, o)?;
        let key = key_of(t, &values);
        out.entry(key).or_default().push(row_text(&values));
    }
    Ok(out)
}

/// The way back from `mode = "surreal"`: every SurrealDB record of the store
/// written into `dst`, a freshly migrated SQLite file (never the live one).
/// SQLite's triggers are set aside while the rows go in (they would bump
/// revisions and rebuild the brand tree that the copied rows already carry)
/// and put back after; foreign keys are checked at the end. Run [`verify`]
/// on the result before swapping it in.
pub fn copy_back(src: &SurrealConn, dst: &mut rusqlite::Connection) -> Result<Vec<TableCopy>> {
    let tables = parents_first(&schema::tables(dst).map_err(sqlite::error)?);
    let tx = dst.transaction().map_err(sqlite::error)?;
    tx.execute_batch("PRAGMA defer_foreign_keys = ON")
        .map_err(sqlite::error)?;
    let triggers: Vec<(String, String)> = {
        let mut st = tx
            .prepare(
                "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' AND sql IS NOT NULL",
            )
            .map_err(sqlite::error)?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sqlite::error)?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(sqlite::error)?
    };
    for (name, _) in &triggers {
        tx.execute_batch(&format!("DROP TRIGGER \"{name}\""))
            .map_err(sqlite::error)?;
    }
    for t in tables.iter().rev() {
        tx.execute_batch(&format!("DELETE FROM \"{}\"", t.name))
            .map_err(sqlite::error)?;
    }
    let mut out = Vec::new();
    for t in &tables {
        let mut res = src.raw(&format!("SELECT * FROM {};", t.name), Variables::new())?;
        let cols: Vec<String> = t
            .columns
            .iter()
            .map(|c| format!("\"{}\"", c.name))
            .collect();
        let marks: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
        let sql = format!(
            "INSERT INTO \"{}\" ({}) VALUES ({})",
            t.name,
            cols.join(", "),
            marks.join(", ")
        );
        let mut st = tx.prepare(&sql).map_err(sqlite::error)?;
        let mut n = 0;
        if let Some(SValue::Array(items)) = res.pop() {
            for item in items.into_iter() {
                let SValue::Object(o) = item else { continue };
                let values = row_from_object(t, o)?;
                st.execute(rusqlite::params_from_iter(
                    values.iter().map(sqlite::to_sql),
                ))
                .map_err(sqlite::error)?;
                n += 1;
            }
        }
        out.push(TableCopy {
            table: t.name.clone(),
            rows: n,
            removed: 0,
        });
    }
    for (_, sql) in &triggers {
        tx.execute_batch(sql).map_err(sqlite::error)?;
    }
    let broken: i64 = tx
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .map_err(sqlite::error)?;
    if broken > 0 {
        return Err(super::Error::Constraint(format!(
            "{broken} rows point at rows that are not there"
        )));
    }
    tx.commit().map_err(sqlite::error)?;
    Ok(out)
}

/// A record as SQLite's column values.
fn row_from_object(t: &Table, o: Object) -> Result<Vec<Value>> {
    let mut o = o.into_inner();
    let mut values = Vec::with_capacity(t.columns.len());
    for c in &t.columns {
        let v = match t.field(&c.name) {
            None => o.get("id").cloned().unwrap_or(SValue::None),
            Some(f) => o.remove(&f).unwrap_or(SValue::None),
        };
        let mut v = from_surreal(v)?;
        // A REAL column always reads back as REAL in SQLite.
        if schema::field_type(c).contains("number") {
            if let Value::Integer(i) = v {
                v = Value::Real(i as f64);
            }
        }
        values.push(v);
    }
    Ok(values)
}

fn key_of(t: &Table, values: &[Value]) -> String {
    let cols = t.key_columns();
    if cols.is_empty() {
        return row_text(values);
    }
    let key: Vec<Value> = cols
        .iter()
        .map(|k| values[t.columns.iter().position(|c| &c.name == k).expect("key")].clone())
        .collect();
    key_text(&key)
}

fn row_text(values: &[Value]) -> String {
    let mut s = String::new();
    for v in values {
        canon(&mut s, v);
        s.push('\u{1e}');
    }
    s
}

fn digest(rows: &BTreeMap<String, Vec<String>>) -> String {
    let mut h = Sha256::new();
    for (k, list) in rows {
        let mut list = list.clone();
        list.sort();
        for r in list {
            h.update(k.as_bytes());
            h.update([0u8]);
            h.update(r.as_bytes());
            h.update([0u8]);
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A key fit to print: ids only, never text that could be an email or a token.
fn printable_key(t: &Table, key: &str) -> String {
    let cols = t.key_columns();
    if matches!(t.key, Key::IdInt) {
        return format!(
            "{}:{}",
            t.name,
            key.trim_start_matches('i').trim_end_matches('\u{1f}')
        );
    }
    format!("{} row keyed on ({})", t.name, cols.join(", "))
}

/// Compare SQLite and SurrealDB, table by table. `samples` random rows per
/// table are also fetched one by one and compared column by column.
pub fn verify(src: &rusqlite::Connection, dst: &SurrealConn, samples: usize) -> Result<Report> {
    let tables = schema::tables(src).map_err(sqlite::error)?;
    let mut report = Report::default();
    for t in &tables {
        report.checked.push(check_table(src, dst, t, samples)?);
    }
    report.counters = check_counters(src, dst, &tables)?;
    Ok(report)
}

/// One table's comparison (the drift check takes the database lock per table).
pub fn check_table(
    src: &rusqlite::Connection,
    dst: &SurrealConn,
    t: &Table,
    samples: usize,
) -> Result<TableCheck> {
    let mut ours: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let rows = select_all(src, t)?;
    for r in &rows {
        ours.entry(key_of(t, &r.values))
            .or_default()
            .push(row_text(&r.values));
    }
    let theirs = surreal_rows(dst, t)?;
    let mut check = TableCheck {
        table: t.name.clone(),
        sqlite_rows: rows.len(),
        surreal_rows: theirs.values().map(Vec::len).sum(),
        sqlite_digest: digest(&ours),
        surreal_digest: digest(&theirs),
        ..Default::default()
    };
    if check.sqlite_digest != check.surreal_digest {
        let keys: BTreeSet<&String> = ours.keys().chain(theirs.keys()).collect();
        for k in keys {
            let (a, b) = (ours.get(k), theirs.get(k));
            let same = match (a, b) {
                (Some(a), Some(b)) => {
                    let (mut a, mut b) = (a.clone(), b.clone());
                    a.sort();
                    b.sort();
                    a == b
                }
                _ => false,
            };
            if !same {
                check.differing += 1;
                if check.differences.len() < 10 {
                    let what = match (a, b) {
                        (Some(_), None) => "missing in SurrealDB",
                        (None, Some(_)) => "only in SurrealDB",
                        _ => "differs",
                    };
                    check
                        .differences
                        .push(format!("{}: {what}", printable_key(t, k)));
                }
            }
        }
    }
    // Deep reads: random rows fetched by key, compared column by column.
    if t.key != Key::None && !rows.is_empty() {
        let picks = pick(rows.len(), samples);
        for i in picks {
            check.sampled += 1;
            let r = &rows[i];
            match fetch_one(dst, t, &r.key)? {
                None => check.sample_failures.push(format!(
                    "{}: not found by key",
                    printable_key(t, &key_text(&r.key))
                )),
                Some(theirs) => {
                    for (ci, c) in t.columns.iter().enumerate() {
                        if !same_value(&r.values[ci], &theirs[ci]) {
                            check.sample_failures.push(format!(
                                "{}: column {} differs",
                                printable_key(t, &key_text(&r.key)),
                                c.name
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(check)
}

/// Counters: the next id SurrealDB gives must be past every id SQLite has.
pub fn check_counters(
    src: &rusqlite::Connection,
    dst: &SurrealConn,
    tables: &[Table],
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for t in tables.iter().filter(|t| t.key == Key::IdInt) {
        let max: i64 = src
            .query_row(
                &format!("SELECT COALESCE(MAX(id), 0) FROM \"{}\"", t.name),
                [],
                |r| r.get(0),
            )
            .map_err(sqlite::error)?;
        let mut res = dst.raw(
            &format!(
                "SELECT VALUE n FROM ONLY type::record('seq', '{}');",
                t.name
            ),
            Variables::new(),
        )?;
        let n = match res.pop() {
            Some(SValue::Number(n)) => n.to_int().unwrap_or(0),
            _ => 0,
        };
        if n < max {
            out.push(format!("seq:{} is {n}, below the highest id {max}", t.name));
        }
    }
    Ok(out)
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Real(x), Value::Real(y)) => x == y || (x.is_nan() && y.is_nan()),
        _ => a == b,
    }
}

/// Up to `n` row indexes spread over `len` rows (first, last and random).
fn pick(len: usize, n: usize) -> Vec<usize> {
    use rand::seq::index::sample;
    if n == 0 || len == 0 {
        return Vec::new();
    }
    if len <= n {
        return (0..len).collect();
    }
    let mut v: BTreeSet<usize> = sample(&mut rand::thread_rng(), len, n.saturating_sub(2).max(1))
        .into_iter()
        .collect();
    v.insert(0);
    v.insert(len - 1);
    v.into_iter().collect()
}

/// One record by its SQLite key, as SQLite column values.
fn fetch_one(dst: &SurrealConn, t: &Table, key: &[Value]) -> Result<Option<Vec<Value>>> {
    let mut vars = Variables::new();
    for (i, v) in key.iter().enumerate() {
        vars.insert(format!("k{i}"), to_surreal(v));
    }
    let filter: Vec<String> = t
        .key_columns()
        .iter()
        .enumerate()
        .map(|(i, c)| t.eq(c, &format!("$k{i}")))
        .collect();
    let mut res = dst.raw(
        &format!(
            "SELECT * FROM {} WHERE {} LIMIT 2;",
            t.name,
            filter.join(" AND ")
        ),
        vars,
    )?;
    let Some(SValue::Array(items)) = res.pop() else {
        return Ok(None);
    };
    let mut items = items.into_inner();
    if items.len() != 1 {
        return Ok(None);
    }
    match items.pop() {
        Some(SValue::Object(o)) => Ok(Some(row_from_object(t, o)?)),
        _ => Ok(None),
    }
}

/// The report as JSON (for the drift job's log line and the admin view).
pub fn summary(report: &Report) -> Json {
    serde_json::json!({
        "ok": report.ok(),
        "tables": report.checked.len(),
        "rows": report.checked.iter().map(|c| c.sqlite_rows).sum::<usize>(),
        "drifted": report.drifted().iter().map(|c| serde_json::json!({
            "table": c.table, "sqlite": c.sqlite_rows, "surreal": c.surreal_rows, "differing": c.differing,
        })).collect::<Vec<_>>(),
        "counters": report.counters,
    })
}
