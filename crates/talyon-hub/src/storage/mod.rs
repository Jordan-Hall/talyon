//! The hub's storage interface: the one way any module reads or writes the
//! hub's database, whichever engine holds it.
//!
//! [`Connection`] runs a statement on the configured backend:
//!
//! - `sqlite`: the hub's SQLite file, exactly as before (see `db.rs`);
//! - `surreal`: SurrealDB (SurrealDB Cloud in service, the embedded `mem://`
//!   engine in tests), through the `talyon_hub` namespace user;
//! - `dual`: both. Every write goes to SQLite and then to SurrealDB; reads come
//!   from whichever `[database] reads` names. See [`dual`].
//!
//! A statement is a [`Q`]: its SQLite text and its SurrealQL twin. Parameters
//! bind positionally: `?1`, `?2`, … in SQLite are `$p1`, `$p2`, … in
//! SurrealQL. A statement without a twin runs on SQLite only and fails on
//! SurrealDB with [`Error::NotPorted`], so a gap is loud, never silent.
//!
//! Rows come back as [`Row`]s of [`Value`]s. A SurrealQL twin returns either
//! arrays (`SELECT VALUE [a, b] …`: read by position, like `r.get(0)`) or
//! objects (`SELECT a, b …`: read by name, like `r.get("a")`); a bare scalar
//! (`SELECT VALUE a …`, `RETURN …`) is a one-column row. The rows are the
//! *last* statement's result, so a twin may `LET` first. A top-level array is
//! always a list of rows, so `SELECT VALUE [a, b] FROM ONLY …` (one bare
//! array) reads as two rows: drop `ONLY` there (`FROM type::record(…)`).
//!
//! Records (see `schema.rs`): a primary-key column named `id` is the record
//! id (`users:7`, `tenants:⟨talyon⟩`). Selecting `id` returns the key, so
//! `SELECT VALUE [id, …]` reads back the same integer SQLite has; filter on
//! it with `id = type::record('users', $p1)` or read one record with
//! `FROM ONLY type::record('users', $p1)`, never `id = $p1`. Every other
//! primary key is a UNIQUE index over ordinary fields (records get ids
//! SurrealDB picks), and a column named `id` that is only part of a key is
//! the field `ident`.
//!
//! Integer ids SQLite assigns (`INTEGER PRIMARY KEY`) are given out in
//! SurrealDB by a counter per table, `seq:⟨table⟩`: mark the statement with
//! [`Q::new_id`] and its twin reads the new id as `$id`;
//! [`Connection::last_insert_rowid`] then returns it, as SQLite's does.
//!
//! Booleans are integers 0/1 in both engines, as SQLite has always stored
//! them; NULL is SurrealDB's NONE (an `option<…>` field left empty).
//!
//! The API deliberately mirrors the subset of `rusqlite` the hub used, so the
//! hub's queries kept their shape when they moved behind this interface.
//!
//! # Writing a twin
//!
//! The SQLite text never changes; the twin must give the same rows, counts
//! and refusals. What differs:
//!
//! - **Joins**: read the other record through its key,
//!   `type::record('roles', role_id).key AS role`; to order by a joined
//!   column, select it in a subquery and order the outer `SELECT`.
//! - **Counts and existence**: `RETURN count(SELECT VALUE id FROM t WHERE …)`;
//!   `EXISTS (…)` is `count(SELECT VALUE id FROM … LIMIT 1) > 0`, and a
//!   correlated one reads the outer row as `$parent.field`.
//! - **MAX/MIN**: `(SELECT VALUE x FROM t ORDER BY x DESC LIMIT 1)[0] ?? 0`
//!   (`math::max` of nothing is -inf).
//! - **NULL**: `x IS NULL` is `x = NONE`; `?2 IS NULL OR …` is `$p2 = NONE OR …`.
//! - **Speed**: `id = type::record('t', $p1)` and `FROM type::record(…)` read
//!   one record; `record::id(id) = …` in a WHERE reads the whole table.
//! - **Upserts**: never `UPSERT t … WHERE …` or `INSERT IGNORE`: when they
//!   create a row, SurrealDB 3 swallows a THROW from the table's events
//!   (foreign keys, brand rules) and reports success. (SurrealDB 4.0.1
//!   surfaces it in both forms, pinned in the tests; the rule stays as a
//!   precaution.) Write
//!   `LET $r = (SELECT VALUE id FROM t WHERE k = $p1 …)[0];
//!   IF $r = NONE { CREATE t SET … } ELSE { UPDATE $r SET … }` (only the
//!   columns the SQLite update changes), and for `INSERT OR IGNORE` the same
//!   with `ELSE { [] }`. A conditional insert (`INSERT … SELECT … WHERE`) is
//!   `IF … { CREATE … } ELSE { [] }`.
//! - **Changed-row counts**: `execute` returns the length of the last
//!   statement's result, so `DELETE … RETURN BEFORE` when the count matters.
//! - **LIKE** ignores ASCII case: `string::contains(string::lowercase(x), …)`.
//! - **JSON text** (`json_extract`) is `encoding::json::decode(payload).field`.
//! - **Triggers** are `DEFINE EVENT`s in `surreal/01x_store_*.surql`: a
//!   refusing trigger THROWs; one that writes elsewhere starts its `WHEN`
//!   with `!$gd_copying` (see `migrate.rs`). Foreign keys are generated.
//! - **Tests** that inject failures with `CREATE TRIGGER … RAISE` twin it as
//!   `DEFINE EVENT … THROW`, and `DROP TRIGGER` as `REMOVE EVENT`.
//!
//! `tools/storage_coverage.py` lists every statement still without a twin.

use std::borrow::Cow;
use std::cell::Cell;
use std::fmt;

pub mod dual;
pub mod migrate;
pub mod schema;
pub mod sqlite;
pub mod surreal;

// ---- values -------------------------------------------------------------------

/// One column value, in the types SQLite has.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// The type of a [`Value`], for conversion errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Null,
    Integer,
    Real,
    Text,
    Blob,
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Type::Null => "Null",
            Type::Integer => "Integer",
            Type::Real => "Real",
            Type::Text => "Text",
            Type::Blob => "Blob",
        })
    }
}

impl Value {
    pub fn data_type(&self) -> Type {
        match self {
            Value::Null => Type::Null,
            Value::Integer(_) => Type::Integer,
            Value::Real(_) => Type::Real,
            Value::Text(_) => Type::Text,
            Value::Blob(_) => Type::Blob,
        }
    }
}

pub mod types {
    pub use super::{Type, Value};
}

/// A value a statement can bind.
pub trait ToSql {
    fn to_value(&self) -> Value;
}

impl<T: ToSql + ?Sized> ToSql for &T {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}
impl<T: ToSql> ToSql for Option<T> {
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, |v| v.to_value())
    }
}
impl<T: ToSql + ?Sized> ToSql for Box<T> {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}
impl<T: ToSql + ToOwned + ?Sized> ToSql for Cow<'_, T> {
    fn to_value(&self) -> Value {
        self.as_ref().to_value()
    }
}
impl ToSql for Value {
    fn to_value(&self) -> Value {
        self.clone()
    }
}
impl ToSql for str {
    fn to_value(&self) -> Value {
        Value::Text(self.to_string())
    }
}
impl ToSql for String {
    fn to_value(&self) -> Value {
        Value::Text(self.clone())
    }
}
impl ToSql for [u8] {
    fn to_value(&self) -> Value {
        Value::Blob(self.to_vec())
    }
}
impl ToSql for Vec<u8> {
    fn to_value(&self) -> Value {
        Value::Blob(self.clone())
    }
}
impl<const N: usize> ToSql for [u8; N] {
    fn to_value(&self) -> Value {
        Value::Blob(self.to_vec())
    }
}
impl ToSql for bool {
    fn to_value(&self) -> Value {
        Value::Integer(*self as i64)
    }
}
impl ToSql for f64 {
    fn to_value(&self) -> Value {
        Value::Real(*self)
    }
}
impl ToSql for f32 {
    fn to_value(&self) -> Value {
        Value::Real(*self as f64)
    }
}
macro_rules! int_to_sql {
    ($($t:ty)*) => {$(
        impl ToSql for $t {
            fn to_value(&self) -> Value {
                Value::Integer(*self as i64)
            }
        }
    )*};
}
int_to_sql!(i8 i16 i32 i64 isize u8 u16 u32);
// u64 and usize beyond i64::MAX cannot be stored; SQLite refused them too.
impl ToSql for u64 {
    fn to_value(&self) -> Value {
        Value::Integer(i64::try_from(*self).expect("u64 value fits in a database integer"))
    }
}
impl ToSql for usize {
    fn to_value(&self) -> Value {
        Value::Integer(i64::try_from(*self).expect("usize value fits in a database integer"))
    }
}

/// A value a column can be read as. Strict as rusqlite was: text is not an
/// integer, but an integer may be read as a float.
pub trait FromSql: Sized {
    fn from_value(v: &Value) -> std::result::Result<Self, Type>;
}

impl FromSql for Value {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        Ok(v.clone())
    }
}
impl<T: FromSql> FromSql for Option<T> {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        match v {
            Value::Null => Ok(None),
            v => T::from_value(v).map(Some),
        }
    }
}
impl FromSql for String {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        match v {
            Value::Text(s) => Ok(s.clone()),
            v => Err(v.data_type()),
        }
    }
}
impl FromSql for Vec<u8> {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        match v {
            Value::Blob(b) => Ok(b.clone()),
            // SQLite hands text back as bytes when asked for a blob.
            Value::Text(s) => Ok(s.as_bytes().to_vec()),
            v => Err(v.data_type()),
        }
    }
}
impl FromSql for bool {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        match v {
            Value::Integer(i) => Ok(*i != 0),
            v => Err(v.data_type()),
        }
    }
}
impl FromSql for f64 {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        match v {
            Value::Real(f) => Ok(*f),
            Value::Integer(i) => Ok(*i as f64),
            v => Err(v.data_type()),
        }
    }
}
impl FromSql for f32 {
    fn from_value(v: &Value) -> std::result::Result<Self, Type> {
        f64::from_value(v).map(|f| f as f32)
    }
}
macro_rules! int_from_sql {
    ($($t:ty)*) => {$(
        impl FromSql for $t {
            fn from_value(v: &Value) -> std::result::Result<Self, Type> {
                match v {
                    Value::Integer(i) => <$t>::try_from(*i).map_err(|_| Type::Integer),
                    v => Err(v.data_type()),
                }
            }
        }
    )*};
}
int_from_sql!(i8 i16 i32 i64 isize u8 u16 u32 u64 usize);

// ---- errors -------------------------------------------------------------------

#[derive(Debug)]
pub enum Error {
    /// `query_row` found nothing.
    QueryReturnedNoRows,
    /// A uniqueness, check, foreign-key or rule refusal (SQLite
    /// `SQLITE_CONSTRAINT`, a SurrealDB unique index, ASSERT or THROW).
    Constraint(String),
    /// A column held a type the caller cannot read it as.
    InvalidColumnType(usize, String, Type),
    /// No such column in the row.
    InvalidColumnName(String),
    InvalidColumnIndex(usize),
    /// A value read from the database did not parse (kept from rusqlite).
    FromSqlConversionFailure(
        usize,
        Type,
        Box<dyn std::error::Error + Send + Sync + 'static>,
    ),
    InvalidParameterName(String),
    /// This statement has no SurrealQL twin yet.
    NotPorted(String),
    /// Anything else the engine reported.
    Backend(String),
}

impl Error {
    pub fn is_constraint(&self) -> bool {
        matches!(self, Error::Constraint(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::QueryReturnedNoRows => f.write_str("Query returned no rows"),
            Error::Constraint(m) => write!(f, "constraint failed: {m}"),
            Error::InvalidColumnType(i, name, t) => {
                write!(f, "Invalid column type {t} at index: {i}, name: {name}")
            }
            Error::InvalidColumnName(n) => write!(f, "Invalid column name: {n}"),
            Error::InvalidColumnIndex(i) => write!(f, "Invalid column index: {i}"),
            Error::FromSqlConversionFailure(i, t, e) => {
                write!(f, "Conversion error from type {t} at index: {i}, {e}")
            }
            Error::InvalidParameterName(n) => write!(f, "Invalid parameter name: {n}"),
            Error::NotPorted(sql) => write!(f, "statement has no SurrealQL twin: {sql}"),
            Error::Backend(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub trait OptionalExtension<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> OptionalExtension<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(v) => Ok(Some(v)),
            Err(Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

// ---- statements ------------------------------------------------------------------

/// A statement: its SQLite text and its SurrealQL twin.
#[derive(Debug, Clone)]
pub struct Q<'a> {
    pub sqlite: Cow<'a, str>,
    pub surreal: Option<Cow<'a, str>>,
    /// The table whose next integer id the twin reads as `$id`.
    pub new_id: Option<&'static str>,
    /// How many consecutive ids the statement takes (a multi-row insert);
    /// `$id` is the last of them, as SQLite's `last_insert_rowid` is.
    pub new_ids: u32,
}

/// A statement with its SurrealQL twin.
pub fn q<'a>(sqlite: impl Into<Cow<'a, str>>, surreal: impl Into<Cow<'a, str>>) -> Q<'a> {
    Q {
        sqlite: sqlite.into(),
        surreal: Some(surreal.into()),
        new_id: None,
        new_ids: 1,
    }
}

impl<'a> Q<'a> {
    /// The twin inserts a row of `table` under a new integer id, `$id`.
    pub fn new_id(mut self, table: &'static str) -> Self {
        self.new_id = Some(table);
        self
    }

    /// The twin inserts `count` rows of `table` under the consecutive ids
    /// `$id - count + 1` ..= `$id` (SQLite's multi-row insert takes the same).
    pub fn new_ids(mut self, table: &'static str, count: u32) -> Self {
        self.new_id = Some(table);
        self.new_ids = count.max(1);
        self
    }

    pub fn into_owned(self) -> Q<'static> {
        Q {
            sqlite: Cow::Owned(self.sqlite.into_owned()),
            surreal: self.surreal.map(|s| Cow::Owned(s.into_owned())),
            new_id: self.new_id,
            new_ids: self.new_ids,
        }
    }

    pub(crate) fn label(&self) -> String {
        let s: String = self.sqlite.split_whitespace().collect::<Vec<_>>().join(" ");
        s.chars().take(120).collect()
    }
}

impl<'a> From<&'a str> for Q<'a> {
    fn from(s: &'a str) -> Self {
        Q {
            sqlite: Cow::Borrowed(s),
            surreal: None,
            new_id: None,
            new_ids: 1,
        }
    }
}
impl<'a> From<&'a String> for Q<'a> {
    fn from(s: &'a String) -> Self {
        Q {
            sqlite: Cow::Borrowed(s.as_str()),
            surreal: None,
            new_id: None,
            new_ids: 1,
        }
    }
}
impl From<String> for Q<'static> {
    fn from(s: String) -> Self {
        Q {
            sqlite: Cow::Owned(s),
            surreal: None,
            new_id: None,
            new_ids: 1,
        }
    }
}
impl<'s, 'a: 's> From<&'s Q<'a>> for Q<'s> {
    fn from(q: &'s Q<'a>) -> Self {
        Q {
            sqlite: Cow::Borrowed(q.sqlite.as_ref()),
            surreal: q.surreal.as_ref().map(|s| Cow::Borrowed(s.as_ref())),
            new_id: q.new_id,
            new_ids: q.new_ids,
        }
    }
}

/// Positional parameters.
pub trait Params {
    fn values(self) -> Vec<Value>;
}

impl Params for () {
    fn values(self) -> Vec<Value> {
        Vec::new()
    }
}
impl Params for [&(dyn ToSql + Send + Sync); 0] {
    fn values(self) -> Vec<Value> {
        Vec::new()
    }
}
impl Params for &[&dyn ToSql] {
    fn values(self) -> Vec<Value> {
        self.iter().map(|v| v.to_value()).collect()
    }
}
impl Params for Vec<Value> {
    fn values(self) -> Vec<Value> {
        self
    }
}
impl Params for &Vec<Value> {
    fn values(self) -> Vec<Value> {
        self.clone()
    }
}
macro_rules! array_params {
    ($($n:literal)*) => {$(
        impl<T: ToSql> Params for [T; $n] {
            fn values(self) -> Vec<Value> {
                self.iter().map(|v| v.to_value()).collect()
            }
        }
        impl<T: ToSql + ?Sized> Params for &[&T; $n] {
            fn values(self) -> Vec<Value> {
                self.iter().map(|v| v.to_value()).collect()
            }
        }
    )*};
}
array_params!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32);
macro_rules! tuple_params {
    ($(($($f:tt $t:ident),+))*) => {$(
        impl<$($t: ToSql),+> Params for ($($t,)+) {
            fn values(self) -> Vec<Value> {
                vec![$(self.$f.to_value()),+]
            }
        }
    )*};
}
tuple_params!(
    (0 A)
    (0 A, 1 B)
    (0 A, 1 B, 2 C)
    (0 A, 1 B, 2 C, 3 D)
    (0 A, 1 B, 2 C, 3 D, 4 E)
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F)
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G)
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H)
);

/// Like rusqlite's `params!`.
#[macro_export]
macro_rules! params {
    () => { &[] as &[&dyn $crate::storage::ToSql] };
    ($($p:expr),+ $(,)?) => { &[$(&$p as &dyn $crate::storage::ToSql),+] as &[&dyn $crate::storage::ToSql] };
}
pub use crate::params;

/// Parameters from an iterator (an `IN (…)` list of unknown length).
pub fn params_from_iter<I>(iter: I) -> Vec<Value>
where
    I: IntoIterator,
    I::Item: ToSql,
{
    iter.into_iter().map(|v| v.to_value()).collect()
}

// ---- rows -----------------------------------------------------------------------

/// One result row.
#[derive(Debug, Clone, Default)]
pub struct Row {
    values: Vec<Value>,
    /// Column names, when the row has them (SQLite always; a SurrealQL twin
    /// when it returned objects). Empty for positional SurrealQL rows.
    names: Vec<String>,
    /// SurrealQL object rows have names but no column order.
    named_only: bool,
}

impl Row {
    pub(crate) fn positional(values: Vec<Value>) -> Self {
        Row {
            values,
            names: Vec::new(),
            named_only: false,
        }
    }

    pub(crate) fn with_names(values: Vec<Value>, names: Vec<String>) -> Self {
        Row {
            values,
            names,
            named_only: false,
        }
    }

    pub(crate) fn named(pairs: Vec<(String, Value)>) -> Self {
        let (names, values) = pairs.into_iter().unzip();
        Row {
            values,
            names,
            named_only: true,
        }
    }

    pub fn get<I: RowIndex, T: FromSql>(&self, idx: I) -> Result<T> {
        let i = match idx.index(self) {
            // SurrealDB leaves an empty (NONE) field out of an object: it reads as NULL.
            Err(Error::InvalidColumnName(name)) if self.named_only => {
                return T::from_value(&Value::Null)
                    .map_err(|t| Error::InvalidColumnType(0, name, t));
            }
            other => other?,
        };
        T::from_value(&self.values[i]).map_err(|t| {
            Error::InvalidColumnType(i, self.names.get(i).cloned().unwrap_or_default(), t)
        })
    }

    pub fn get_unwrap<I: RowIndex, T: FromSql>(&self, idx: I) -> T {
        self.get(idx).expect("column readable")
    }

    /// A SurrealDB object row (read by name; empty fields left out).
    pub fn is_object(&self) -> bool {
        self.named_only
    }

    pub fn column_count(&self) -> usize {
        self.values.len()
    }

    pub fn values(&self) -> &[Value] {
        &self.values
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }
}

pub trait RowIndex {
    fn index(&self, row: &Row) -> Result<usize>;
}

impl RowIndex for usize {
    fn index(&self, row: &Row) -> Result<usize> {
        if row.named_only {
            return Err(Error::Backend(format!(
                "column {self} read by position, but the SurrealQL twin returned objects; return arrays (SELECT VALUE [..])"
            )));
        }
        if *self < row.values.len() {
            Ok(*self)
        } else {
            Err(Error::InvalidColumnIndex(*self))
        }
    }
}

impl RowIndex for &str {
    fn index(&self, row: &Row) -> Result<usize> {
        if row.names.is_empty() && !row.values.is_empty() {
            return Err(Error::Backend(format!(
                "column {self} read by name, but the SurrealQL twin returned arrays; return objects (SELECT a AS {self}, ..)"
            )));
        }
        row.names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(self))
            .ok_or_else(|| Error::InvalidColumnName(self.to_string()))
    }
}

// ---- the connection -------------------------------------------------------------

/// Which engine a connection runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Sqlite,
    Dual,
    Surreal,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "sqlite" => Some(Mode::Sqlite),
            "dual" => Some(Mode::Dual),
            "surreal" => Some(Mode::Surreal),
            _ => None,
        }
    }
}

pub(crate) enum Backend {
    Sqlite(rusqlite::Connection),
    Surreal(surreal::SurrealConn),
    Dual(Box<dual::Dual>),
}

/// The hub's connection to its database.
pub struct Connection {
    pub(crate) backend: Backend,
    last_id: Cell<i64>,
    /// Open transactions (SurrealDB; SQLite keeps its own).
    depth: Cell<u32>,
}

/// SQLite's transaction kinds. SurrealDB transactions are all one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionBehavior {
    Deferred,
    Immediate,
    Exclusive,
}

impl Connection {
    pub(crate) fn from_backend(backend: Backend) -> Self {
        Connection {
            backend,
            last_id: Cell::new(0),
            depth: Cell::new(0),
        }
    }

    pub fn mode(&self) -> Mode {
        match &self.backend {
            Backend::Sqlite(_) => Mode::Sqlite,
            Backend::Surreal(_) => Mode::Surreal,
            Backend::Dual(_) => Mode::Dual,
        }
    }

    /// The SQLite connection, in `sqlite` and `dual` modes: for the SQLite
    /// migrations and the copy to SurrealDB, nothing else.
    pub fn sqlite(&self) -> Option<&rusqlite::Connection> {
        match &self.backend {
            Backend::Sqlite(c) => Some(c),
            Backend::Dual(d) => Some(&d.sqlite),
            Backend::Surreal(_) => None,
        }
    }

    pub fn sqlite_mut(&mut self) -> Option<&mut rusqlite::Connection> {
        match &mut self.backend {
            Backend::Sqlite(c) => Some(c),
            Backend::Dual(d) => Some(&mut d.sqlite),
            Backend::Surreal(_) => None,
        }
    }

    /// The SurrealDB connection, in `surreal` and `dual` modes.
    pub fn surreal(&self) -> Option<&surreal::SurrealConn> {
        match &self.backend {
            Backend::Surreal(s) => Some(s),
            Backend::Dual(d) => Some(&d.surreal),
            Backend::Sqlite(_) => None,
        }
    }

    /// Run a statement that changes rows; the number of rows it changed.
    pub fn execute<'a, P: Params>(&self, q: impl Into<Q<'a>>, params: P) -> Result<usize> {
        let q = q.into();
        let values = params.values();
        match &self.backend {
            Backend::Sqlite(c) => sqlite::execute(c, &q, &values),
            Backend::Surreal(s) => {
                let (n, id) = s.execute(&q, &values, None, self.in_tx())?;
                if let Some(id) = id {
                    self.last_id.set(id);
                }
                Ok(n)
            }
            Backend::Dual(d) => d.execute(&q, &values, self.in_tx()),
        }
    }

    /// Run several statements with no parameters.
    pub fn execute_batch<'a>(&self, q: impl Into<Q<'a>>) -> Result<()> {
        let q = q.into();
        match &self.backend {
            Backend::Sqlite(c) => c.execute_batch(&q.sqlite).map_err(sqlite::error),
            Backend::Surreal(s) => s.execute(&q, &[], None, self.in_tx()).map(|_| ()),
            Backend::Dual(d) => d.execute_batch(&q, self.in_tx()),
        }
    }

    /// All rows of a query.
    pub fn rows<'a, P: Params>(&self, q: impl Into<Q<'a>>, params: P) -> Result<Vec<Row>> {
        let q = q.into();
        let values = params.values();
        match &self.backend {
            Backend::Sqlite(c) => sqlite::rows(c, &q, &values),
            Backend::Surreal(s) => s.rows(&q, &values, self.in_tx()),
            Backend::Dual(d) => d.rows(&q, &values, self.in_tx()),
        }
    }

    /// The first row, mapped; [`Error::QueryReturnedNoRows`] when there is none.
    pub fn query_row<'a, T, P, F>(&self, q: impl Into<Q<'a>>, params: P, f: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row) -> Result<T>,
    {
        let rows = self.rows(q, params)?;
        match rows.first() {
            Some(r) => f(r),
            None => Err(Error::QueryReturnedNoRows),
        }
    }

    pub fn prepare<'a>(&self, q: impl Into<Q<'a>>) -> Result<Statement<'_>> {
        Ok(Statement {
            conn: self,
            q: q.into().into_owned(),
        })
    }

    pub fn prepare_cached<'a>(&self, q: impl Into<Q<'a>>) -> Result<Statement<'_>> {
        self.prepare(q)
    }

    /// The id the last insert gave its row.
    pub fn last_insert_rowid(&self) -> i64 {
        match &self.backend {
            Backend::Sqlite(c) => c.last_insert_rowid(),
            Backend::Dual(d) => d.sqlite.last_insert_rowid(),
            Backend::Surreal(_) => self.last_id.get(),
        }
    }

    /// True outside a transaction.
    pub fn is_autocommit(&self) -> bool {
        match &self.backend {
            Backend::Sqlite(c) => c.is_autocommit(),
            Backend::Dual(d) => d.sqlite.is_autocommit() && self.depth.get() == 0,
            Backend::Surreal(_) => self.depth.get() == 0,
        }
    }

    fn in_tx(&self) -> bool {
        self.depth.get() > 0
    }

    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(self, TransactionBehavior::Deferred)
    }

    pub fn transaction_with_behavior(
        &mut self,
        behavior: TransactionBehavior,
    ) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(self, behavior)
    }

    pub fn unchecked_transaction(&self) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(self, TransactionBehavior::Deferred)
    }

    fn begin(&self, behavior: TransactionBehavior) -> Result<()> {
        if self.in_tx() {
            return Err(Error::Backend(
                "cannot start a transaction within a transaction".into(),
            ));
        }
        match &self.backend {
            Backend::Sqlite(c) => sqlite::begin(c, behavior)?,
            Backend::Surreal(s) => s.begin()?,
            Backend::Dual(d) => d.begin(behavior)?,
        }
        self.depth.set(1);
        Ok(())
    }

    fn finish(&self, commit: bool) -> Result<()> {
        self.depth.set(0);
        match &self.backend {
            Backend::Sqlite(c) => sqlite::finish(c, commit),
            Backend::Surreal(s) => s.finish(commit),
            Backend::Dual(d) => d.finish(commit),
        }
    }
}

/// A prepared statement (prepared again on every run: the hub's statements are cheap).
pub struct Statement<'c> {
    conn: &'c Connection,
    q: Q<'static>,
}

impl Statement<'_> {
    pub fn execute<P: Params>(&mut self, params: P) -> Result<usize> {
        self.conn.execute(&self.q, params)
    }

    pub fn query_row<T, P: Params, F: FnOnce(&Row) -> Result<T>>(
        &mut self,
        params: P,
        f: F,
    ) -> Result<T> {
        self.conn.query_row(&self.q, params, f)
    }

    pub fn query_map<T, P: Params, F: FnMut(&Row) -> Result<T>>(
        &mut self,
        params: P,
        mut f: F,
    ) -> Result<MappedRows<T>> {
        let rows = self.conn.rows(&self.q, params)?;
        let mapped: Vec<Result<T>> = rows.iter().map(&mut f).collect();
        Ok(MappedRows(mapped.into_iter()))
    }

    pub fn exists<P: Params>(&mut self, params: P) -> Result<bool> {
        Ok(!self.conn.rows(&self.q, params)?.is_empty())
    }

    pub fn rows<P: Params>(&mut self, params: P) -> Result<Vec<Row>> {
        self.conn.rows(&self.q, params)
    }
}

/// Mapped rows, each a `Result` as rusqlite's were.
pub struct MappedRows<T>(std::vec::IntoIter<Result<T>>);

impl<T> Iterator for MappedRows<T> {
    type Item = Result<T>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
}

/// An open transaction. Dropped without [`commit`](Self::commit), it rolls back.
pub struct Transaction<'c> {
    conn: &'c Connection,
    done: bool,
}

impl<'c> Transaction<'c> {
    pub fn new_unchecked(conn: &'c Connection, behavior: TransactionBehavior) -> Result<Self> {
        conn.begin(behavior)?;
        Ok(Transaction { conn, done: false })
    }

    pub fn commit(mut self) -> Result<()> {
        self.done = true;
        self.conn.finish(true)
    }

    pub fn rollback(mut self) -> Result<()> {
        self.done = true;
        self.conn.finish(false)
    }
}

impl std::ops::Deref for Transaction<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.done {
            if let Err(e) = self.conn.finish(false) {
                tracing::warn!("rolling back: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests;
