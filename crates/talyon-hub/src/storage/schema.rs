//! The store's SurrealDB schema.
//!
//! `surreal/010_store_tables.surql` is generated from the SQLite schema the
//! migrations build (`db.rs`), so the two cannot drift: one SCHEMAFULL table
//! per SQLite table, a field per column (nullable columns are `option<…>`),
//! every index, and every foreign key as events (a child must point at a row
//! that exists; deleting a parent cascades, nulls or refuses exactly as
//! SQLite's `ON DELETE` did). CHECK constraints and triggers cannot be
//! generated; they are listed as comments there and ported by hand in
//! `011_store_rules.surql` and the files after it.
//!
//! Keys, one rule: a primary-key column named `id` is the record id
//! (`users:7`, `tenants:⟨talyon⟩`); every other primary key (`user_id`,
//! `(tenant_id, kind, source_id)`, …) is a UNIQUE index over ordinary fields,
//! and its records get ids SurrealDB picks. A column named `id` that is only
//! part of a key (`price_alerts(user_id, id)`) is the field `ident`.
//!
//! `generated_schema_is_current` fails when a migration changed the SQLite
//! schema and the file was not regenerated; regenerate with
//! `GD_HUB_WRITE_SCHEMA=1 cargo test -p gd-hub generated_schema_is_current`.
//!
//! These files are applied to the store's own database (e.g. `hub_v2`), never
//! to the mirror's (`hub`): table names differ in kind there (`follows` is a
//! relation in the mirror).

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Applied in order on every connect; every statement is idempotent.
pub const STORE_SCHEMA: &[(&str, &str)] = &[
    (
        "010_store_tables",
        include_str!("../../surreal/010_store_tables.surql"),
    ),
    (
        "011_store_rules",
        include_str!("../../surreal/011_store_rules.surql"),
    ),
    (
        "012_store_community",
        include_str!("../../surreal/012_store_community.surql"),
    ),
    (
        "013_store_charts_journal_alerts",
        include_str!("../../surreal/013_store_charts_journal_alerts.surql"),
    ),
    (
        "014_store_academy_content",
        include_str!("../../surreal/014_store_academy_content.surql"),
    ),
    (
        "015_store_academy_learning",
        include_str!("../../surreal/015_store_academy_learning.surql"),
    ),
];

/// SHA-256 of every schema file, line endings aside: what `store_meta:schema` records.
pub fn digest() -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for (name, text) in STORE_SCHEMA {
        h.update(name.as_bytes());
        h.update(text.replace("\r\n", "\n").as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A table's columns as SQLite names them (record id `id` included where the
/// table has one, `ident` read back as `id`), from the generated schema, so
/// code running on SurrealDB alone can still name every column.
#[derive(Debug, Clone, Default)]
pub struct Shape {
    pub record_id: bool,
    pub columns: Vec<String>,
}

pub fn shape(table: &str) -> Shape {
    let text = STORE_SCHEMA[0].1;
    let mut out = Shape::default();
    let header = format!("-- ---- {table} (");
    if let Some(line) = text.lines().find(|l| l.starts_with(&header)) {
        out.record_id = line.contains("record id");
    }
    if out.record_id {
        out.columns.push("id".into());
    }
    let on = format!(" ON {table} TYPE ");
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("DEFINE FIELD OVERWRITE ") {
            if let Some((field, _)) = rest.split_once(&on) {
                out.columns.push(if field == ID_FIELD {
                    "id".into()
                } else {
                    field.to_string()
                });
            }
        }
    }
    out
}

/// Every table of the store schema, by name.
pub fn table_names() -> Vec<String> {
    STORE_SCHEMA[0]
        .1
        .lines()
        .filter_map(|l| l.strip_prefix("DEFINE TABLE OVERWRITE "))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|t| *t != "seq")
        .map(String::from)
        .collect()
}

/// The field a column of a composite or field-keyed table named `id` becomes.
pub const ID_FIELD: &str = "ident";

/// How a SQLite table's rows are keyed in SurrealDB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// `id INTEGER PRIMARY KEY`: the record id, `t:7`.
    IdInt,
    /// `id TEXT PRIMARY KEY`: the record id, `t:⟨value⟩`.
    IdText,
    /// Any other primary key: a UNIQUE index over these fields.
    Fields(Vec<String>),
    /// No primary key.
    None,
}

impl Key {
    /// True when `col` is the record id rather than a field.
    pub fn is_record_id(&self, col: &str) -> bool {
        col == "id" && matches!(self, Key::IdInt | Key::IdText)
    }
}

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub decl: String,
    pub not_null: bool,
    pub default: Option<String>,
    pub pk: usize,
}

#[derive(Debug, Clone)]
pub struct ForeignKey {
    pub parent: String,
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub on_delete: String,
}

#[derive(Debug, Clone)]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub partial: bool,
    pub origin: String,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub name: String,
    pub sql: String,
    pub columns: Vec<Column>,
    pub key: Key,
    pub foreign_keys: Vec<ForeignKey>,
    pub indexes: Vec<Index>,
}

impl Table {
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// The SurrealDB field holding column `col` (None: it is the record id).
    pub fn field(&self, col: &str) -> Option<String> {
        if self.key.is_record_id(col) {
            None
        } else if col == "id" {
            Some(ID_FIELD.to_string())
        } else {
            Some(col.to_string())
        }
    }

    /// SurrealQL reading column `col` of a record held in `src` (`$after`, …).
    pub fn read(&self, col: &str, src: &str) -> String {
        match self.field(col) {
            None => format!("record::id({src}.id)"),
            Some(f) => format!("{src}.{f}"),
        }
    }

    /// A SurrealQL filter on this table: column `col` equals `value`.
    pub fn eq(&self, col: &str, value: &str) -> String {
        match self.field(col) {
            None => format!("id = type::record('{}', {value})", self.name),
            Some(f) => format!("{f} = {value}"),
        }
    }

    /// The primary key's columns, in key order.
    pub fn key_columns(&self) -> Vec<String> {
        match &self.key {
            Key::IdInt | Key::IdText => vec!["id".into()],
            Key::Fields(cs) => cs.clone(),
            Key::None => Vec::new(),
        }
    }
}

/// Every table of a SQLite store, as SurrealDB will hold it.
pub fn tables(c: &rusqlite::Connection) -> rusqlite::Result<Vec<Table>> {
    let mut st = c.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
    let list: Vec<(String, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (name, sql) in list {
        let mut columns = Vec::new();
        let mut st = c.prepare(&format!("PRAGMA table_info(\"{name}\")"))?;
        let rows = st.query_map([], |r| {
            Ok(Column {
                name: r.get(1)?,
                decl: r.get::<_, String>(2)?.to_ascii_uppercase(),
                not_null: r.get::<_, i64>(3)? != 0,
                default: r.get(4)?,
                pk: r.get::<_, i64>(5)? as usize,
            })
        })?;
        for col in rows {
            columns.push(col?);
        }
        let mut pk: Vec<&Column> = columns.iter().filter(|c| c.pk > 0).collect();
        pk.sort_by_key(|c| c.pk);
        let key = match pk.as_slice() {
            [] => Key::None,
            [one] if one.name == "id" && one.decl == "INTEGER" => Key::IdInt,
            [one] if one.name == "id" => Key::IdText,
            many => Key::Fields(many.iter().map(|c| c.name.clone()).collect()),
        };
        let mut fks: BTreeMap<i64, ForeignKey> = BTreeMap::new();
        let mut st = c.prepare(&format!("PRAGMA foreign_key_list(\"{name}\")"))?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        for row in rows {
            let (id, parent, from, to, on_delete) = row?;
            let fk = fks.entry(id).or_insert_with(|| ForeignKey {
                parent,
                from: Vec::new(),
                to: Vec::new(),
                on_delete,
            });
            fk.from.push(from);
            fk.to.push(to.unwrap_or_default());
        }
        let mut indexes = Vec::new();
        let mut st = c.prepare(&format!("PRAGMA index_list(\"{name}\")"))?;
        let list: Vec<(String, bool, String, bool)> = st
            .query_map([], |r| {
                Ok((
                    r.get(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (iname, unique, origin, partial) in list {
            let mut st = c.prepare(&format!("PRAGMA index_info(\"{iname}\")"))?;
            let mut cols: Vec<(i64, String)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            cols.sort();
            indexes.push(Index {
                name: iname,
                columns: cols.into_iter().map(|c| c.1).collect(),
                unique,
                partial,
                origin,
            });
        }
        indexes.sort_by(|a, b| a.name.cmp(&b.name));
        out.push(Table {
            name,
            sql,
            columns,
            key,
            foreign_keys: fks.into_values().collect(),
            indexes,
        });
    }
    // Foreign keys that name no parent columns point at the parent's key.
    let keys: BTreeMap<String, Vec<String>> = out
        .iter()
        .map(|t| (t.name.clone(), t.key_columns()))
        .collect();
    for t in &mut out {
        for fk in &mut t.foreign_keys {
            if fk.to.iter().all(|c| c.is_empty()) {
                if let Some(k) = keys.get(&fk.parent) {
                    fk.to = k.clone();
                }
            }
        }
    }
    Ok(out)
}

/// The SurrealDB type of a SQLite column.
pub fn field_type(col: &Column) -> String {
    let d = col.decl.as_str();
    let base = if d.contains("INT") {
        "int"
    } else if d.contains("CHAR") || d.contains("CLOB") || d.contains("TEXT") {
        "string"
    } else if d.contains("BLOB") {
        "bytes"
    } else if d.contains("REAL") || d.contains("FLOA") || d.contains("DOUB") || d.contains("NUM") {
        "number"
    } else {
        "any"
    };
    // A key column is never NULL in practice, whatever SQLite would allow.
    if col.not_null || col.pk > 0 || base == "any" {
        base.to_string()
    } else {
        format!("option<{base}>")
    }
}

/// A SQLite column default as SurrealQL, when it is a plain literal.
fn default_literal(d: &str) -> Option<String> {
    let d = d.trim();
    if d.eq_ignore_ascii_case("NULL") {
        return None;
    }
    if d.starts_with('\'') && d.ends_with('\'') && d.len() >= 2 {
        let inner = d[1..d.len() - 1].replace("''", "'");
        return Some(serde_json::Value::String(inner).to_string());
    }
    if d.parse::<i64>().is_ok() {
        return Some(d.to_string());
    }
    if d.parse::<f64>().is_ok() {
        return Some(format!("{d}f"));
    }
    if d.starts_with('(') && d.ends_with(')') {
        return default_literal(&d[1..d.len() - 1]);
    }
    None
}

fn check_clauses(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = sql.as_bytes();
    let upper = sql.to_ascii_uppercase();
    let mut from = 0;
    while let Some(pos) = upper[from..].find("CHECK") {
        let start = from + pos;
        let Some(open) = sql[start..].find('(').map(|o| start + o) else {
            break;
        };
        let mut depth = 0;
        let mut end = open;
        for (i, b) in bytes.iter().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        out.push(
            sql[open + 1..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        );
        from = end.max(open + 1);
    }
    out
}

/// The generated schema text.
pub fn generate(tables: &[Table]) -> String {
    let by_name: BTreeMap<&str, &Table> = tables.iter().map(|t| (t.name.as_str(), t)).collect();
    let mut s = String::new();
    s.push_str(
        "-- GENERATED from the SQLite schema by gd-hub (src/storage/schema.rs). Do not edit:\n",
    );
    s.push_str("-- regenerate with `GD_HUB_WRITE_SCHEMA=1 cargo test -p gd-hub generated_schema_is_current`.\n");
    s.push_str(
        "-- The hub store's tables, for the store database only (not the mirror's `hub`).\n",
    );
    s.push_str(
        "-- Keys: a primary-key column named `id` is the record id; any other primary key\n",
    );
    s.push_str("-- is a UNIQUE index (`<table>_pk`); a key column named `id` beside others is `ident`.\n\n");
    s.push_str("-- Integer ids, one counter per table (storage::Q::new_id).\n");
    s.push_str("DEFINE TABLE OVERWRITE seq SCHEMAFULL;\nDEFINE FIELD OVERWRITE n ON seq TYPE int DEFAULT 0;\n\n");

    for t in tables {
        let _ = writeln!(
            s,
            "-- ---- {} ({}) ----",
            t.name,
            match &t.key {
                Key::IdInt => "key: integer record id".to_string(),
                Key::IdText => "key: text record id".to_string(),
                Key::Fields(cs) => format!("key: [{}]", cs.join(", ")),
                Key::None => "no primary key".into(),
            }
        );
        let _ = writeln!(s, "DEFINE TABLE OVERWRITE {} SCHEMAFULL;", t.name);
        for c in &t.columns {
            let Some(field) = t.field(&c.name) else {
                continue;
            };
            let ty = field_type(c);
            let default = c
                .default
                .as_deref()
                .and_then(default_literal)
                .filter(|_| !ty.starts_with("option<"));
            let _ = match (&default, c.default.as_deref()) {
                (Some(d), _) => writeln!(
                    s,
                    "DEFINE FIELD OVERWRITE {field} ON {} TYPE {ty} DEFAULT {d};",
                    t.name
                ),
                (None, Some(raw))
                    if !raw.eq_ignore_ascii_case("NULL") && !ty.starts_with("option<") =>
                {
                    writeln!(
                        s,
                        "DEFINE FIELD OVERWRITE {field} ON {} TYPE {ty}; -- SQLite default {raw}: set by every insert",
                        t.name
                    )
                }
                _ => writeln!(s, "DEFINE FIELD OVERWRITE {field} ON {} TYPE {ty};", t.name),
            };
        }
        if let Key::Fields(cs) = &t.key {
            let fields: Vec<String> = cs.iter().filter_map(|c| t.field(c)).collect();
            let _ = writeln!(
                s,
                "DEFINE INDEX OVERWRITE {}_pk ON {} FIELDS {} UNIQUE;",
                t.name,
                t.name,
                fields.join(", ")
            );
        }
        for i in &t.indexes {
            if i.origin == "pk" {
                continue;
            }
            // SurrealDB cannot index the record id; it is ordered by it already.
            let cols: Vec<String> = i.columns.iter().filter_map(|c| t.field(c)).collect();
            if cols.is_empty() {
                continue;
            }
            if i.partial {
                let _ = writeln!(
                    s,
                    "-- partial index {} ({}): ported by hand in a rules file",
                    i.name,
                    cols.join(", ")
                );
                continue;
            }
            let name = if i.name.starts_with("sqlite_autoindex") {
                format!("{}_{}", t.name, i.columns.join("_"))
            } else {
                i.name.clone()
            };
            let _ = writeln!(
                s,
                "DEFINE INDEX OVERWRITE {name} ON {} FIELDS {}{};",
                t.name,
                cols.join(", "),
                if i.unique { " UNIQUE" } else { "" }
            );
        }
        for chk in check_clauses(&t.sql) {
            let _ = writeln!(s, "-- CHECK ({chk})");
        }
        s.push('\n');
    }
    s.push_str("-- ---- foreign keys ----\n");
    for t in tables {
        for (n, fk) in t.foreign_keys.iter().enumerate() {
            let Some(parent) = by_name.get(fk.parent.as_str()) else {
                let _ = writeln!(
                    s,
                    "-- {}: foreign key to missing table {}",
                    t.name, fk.parent
                );
                continue;
            };
            let pairs: Vec<(&String, &String)> = fk.from.iter().zip(fk.to.iter()).collect();
            // The child must point at a parent that exists (a NULL points nowhere).
            let present: Vec<String> = pairs
                .iter()
                .map(|(f, _)| format!("{} != NONE", t.read(f, "$after")))
                .collect();
            let changed: Vec<String> = pairs
                .iter()
                .map(|(f, _)| format!("{} != {}", t.read(f, "$before"), t.read(f, "$after")))
                .collect();
            let found: Vec<String> = pairs
                .iter()
                .map(|(f, to)| parent.eq(to, &t.read(f, "$after")))
                .collect();
            let _ = writeln!(
                s,
                "DEFINE EVENT OVERWRITE fk_{child}_{n} ON TABLE {child} WHEN ($event = \"CREATE\" OR ($event = \"UPDATE\" AND ({changed}))) AND {present} THEN {{\n    IF count(SELECT VALUE id FROM {parent} WHERE {found} LIMIT 1) = 0 {{ THROW \"FOREIGN KEY constraint failed: {child}.{from} -> {parent}\" }};\n}};",
                child = t.name,
                parent = parent.name,
                changed = changed.join(" OR "),
                present = present.join(" AND "),
                found = found.join(" AND "),
                from = fk.from.join(","),
            );
            // What deleting the parent does to the child.
            let matches: Vec<String> = pairs
                .iter()
                .map(|(f, to)| t.eq(f, &parent.read(to, "$before")))
                .collect();
            let action = match fk.on_delete.as_str() {
                "CASCADE" => format!("DELETE {} WHERE {};", t.name, matches.join(" AND ")),
                "SET NULL" => format!(
                    "UPDATE {} SET {} WHERE {};",
                    t.name,
                    pairs
                        .iter()
                        .filter_map(|(f, _)| t.field(f))
                        .map(|f| format!("{f} = NONE"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    matches.join(" AND ")
                ),
                _ => format!(
                    "IF count(SELECT VALUE id FROM {} WHERE {} LIMIT 1) > 0 {{ THROW \"FOREIGN KEY constraint failed: {} still points at {}\" }};",
                    t.name,
                    matches.join(" AND "),
                    t.name,
                    parent.name
                ),
            };
            let _ = writeln!(
                s,
                "DEFINE EVENT OVERWRITE fk_{child}_{n}_parent ON TABLE {parent} WHEN $event = \"DELETE\" THEN {{\n    {action}\n}};",
                child = t.name,
                parent = parent.name,
            );
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_schema_is_current() {
        let c = crate::db::open_sqlite_in_memory().expect("db");
        let text = generate(&tables(c.sqlite().unwrap()).unwrap());
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("surreal/010_store_tables.surql");
        if std::env::var("GD_HUB_WRITE_SCHEMA").is_ok() {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            committed == text,
            "surreal/010_store_tables.surql is stale; regenerate it (see storage/schema.rs)"
        );
    }

    #[test]
    fn every_table_is_keyed() {
        let c = crate::db::open_sqlite_in_memory().expect("db");
        let ts = tables(c.sqlite().unwrap()).unwrap();
        assert!(ts.len() > 60);
        let find = |n: &str| ts.iter().find(|t| t.name == n).unwrap().clone();
        assert_eq!(find("users").key, Key::IdInt);
        assert_eq!(find("tenants").key, Key::IdText);
        let alerts = find("price_alerts");
        assert_eq!(alerts.key, Key::Fields(vec!["user_id".into(), "id".into()]));
        assert_eq!(alerts.field("id").as_deref(), Some(ID_FIELD));
        assert_eq!(
            find("trader_profiles").key,
            Key::Fields(vec!["user_id".into()])
        );
    }

    #[test]
    fn check_clauses_are_found() {
        let sql = "CREATE TABLE t (a TEXT CHECK (a IN ('x','y')), b INTEGER, CHECK (b > (1 + 2)))";
        assert_eq!(
            check_clauses(sql),
            vec!["a IN ('x','y')".to_string(), "b > (1 + 2)".to_string()]
        );
    }
}
