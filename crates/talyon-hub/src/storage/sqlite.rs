//! The SQLite backend: rusqlite, as the hub has always run.

use rusqlite::types::{Value as SqlValue, ValueRef};

use super::{Error, Q, Result, Row, TransactionBehavior, Value};

pub(crate) fn error(e: rusqlite::Error) -> Error {
    match e {
        rusqlite::Error::QueryReturnedNoRows => Error::QueryReturnedNoRows,
        rusqlite::Error::SqliteFailure(f, m)
            if f.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Error::Constraint(m.unwrap_or_else(|| f.to_string()))
        }
        rusqlite::Error::InvalidColumnType(i, name, t) => Error::InvalidColumnType(i, name, ty(t)),
        rusqlite::Error::InvalidColumnName(n) => Error::InvalidColumnName(n),
        rusqlite::Error::InvalidColumnIndex(i) => Error::InvalidColumnIndex(i),
        rusqlite::Error::InvalidParameterName(n) => Error::InvalidParameterName(n),
        rusqlite::Error::FromSqlConversionFailure(i, t, e) => {
            Error::FromSqlConversionFailure(i, ty(t), e)
        }
        e => Error::Backend(e.to_string()),
    }
}

fn ty(t: rusqlite::types::Type) -> super::Type {
    use rusqlite::types::Type as T;
    match t {
        T::Null => super::Type::Null,
        T::Integer => super::Type::Integer,
        T::Real => super::Type::Real,
        T::Text => super::Type::Text,
        T::Blob => super::Type::Blob,
    }
}

pub(crate) fn to_sql(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Integer(i) => SqlValue::Integer(*i),
        Value::Real(f) => SqlValue::Real(*f),
        Value::Text(s) => SqlValue::Text(s.clone()),
        Value::Blob(b) => SqlValue::Blob(b.clone()),
    }
}

pub(crate) fn from_ref(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Integer(i),
        ValueRef::Real(f) => Value::Real(f),
        ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::Blob(b.to_vec()),
    }
}

pub(crate) fn execute(c: &rusqlite::Connection, q: &Q<'_>, values: &[Value]) -> Result<usize> {
    let mut st = c.prepare_cached(&q.sqlite).map_err(error)?;
    st.execute(rusqlite::params_from_iter(values.iter().map(to_sql)))
        .map_err(error)
}

pub(crate) fn rows(c: &rusqlite::Connection, q: &Q<'_>, values: &[Value]) -> Result<Vec<Row>> {
    let mut st = c.prepare_cached(&q.sqlite).map_err(error)?;
    let names: Vec<String> = st.column_names().into_iter().map(String::from).collect();
    let n = names.len();
    let mut rows = st
        .query(rusqlite::params_from_iter(values.iter().map(to_sql)))
        .map_err(error)?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(error)? {
        let mut vals = Vec::with_capacity(n);
        for i in 0..n {
            vals.push(from_ref(r.get_ref(i).map_err(error)?));
        }
        out.push(Row::with_names(vals, names.clone()));
    }
    Ok(out)
}

/// Commit or roll back. A commit SQLite refuses (a deferred foreign key) is
/// rolled back, so the connection never stays inside a dead transaction.
pub(crate) fn finish(c: &rusqlite::Connection, commit: bool) -> Result<()> {
    if !commit {
        return c.execute_batch("ROLLBACK").map_err(error);
    }
    c.execute_batch("COMMIT").map_err(|e| {
        if !c.is_autocommit() {
            let _ = c.execute_batch("ROLLBACK");
        }
        error(e)
    })
}

pub(crate) fn begin(c: &rusqlite::Connection, behavior: TransactionBehavior) -> Result<()> {
    c.execute_batch(match behavior {
        TransactionBehavior::Deferred => "BEGIN DEFERRED",
        TransactionBehavior::Immediate => "BEGIN IMMEDIATE",
        TransactionBehavior::Exclusive => "BEGIN EXCLUSIVE",
    })
    .map_err(error)
}
