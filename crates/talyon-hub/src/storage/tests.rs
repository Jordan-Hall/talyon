//! The storage interface's own behaviour, on the embedded SurrealDB engine
//! and on SQLite side by side.

use super::surreal::{SurrealConn, Target};
use super::*;

fn surreal() -> Connection {
    let s = SurrealConn::open(&Target::memory()).expect("mem engine");
    s.raw(
        "DEFINE TABLE probe SCHEMAFULL; DEFINE FIELD a ON probe TYPE int; DEFINE FIELD s ON probe TYPE string; DEFINE FIELD f ON probe TYPE number;",
        Default::default(),
    )
    .unwrap();
    Connection::from_backend(Backend::Surreal(s))
}

fn sqlite() -> Connection {
    crate::db::open_sqlite_in_memory().expect("sqlite")
}

#[test]
fn an_unported_statement_fails_loudly_on_surreal() {
    let c = surreal();
    let e = c.execute("UPDATE tenants SET name = 'x'", []).unwrap_err();
    assert!(matches!(e, Error::NotPorted(_)), "{e}");
}

#[test]
fn new_ids_count_up_per_table_and_read_back() {
    let c = surreal();
    let ins = || {
        q(
            "",
            "CREATE type::record('probe', $id) SET a = 1, s = $p1, f = 5",
        )
        .new_id("probe")
    };
    c.execute(ins(), ["a"]).unwrap();
    let first = c.last_insert_rowid();
    c.execute(ins(), ["b"]).unwrap();
    assert_eq!(c.last_insert_rowid(), first + 1);
    let steps: Vec<(i64, String)> = c
        .prepare(q("", "SELECT VALUE [id, s] FROM probe ORDER BY id"))
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_>>()
        .unwrap();
    assert_eq!(
        steps,
        vec![(first, "a".to_string()), (first + 1, "b".to_string())]
    );
}

#[test]
fn rows_read_by_position_or_by_name() {
    let c = surreal();
    let (id, name): (String, String) = c
        .query_row(
            q("", "SELECT VALUE [id, name] FROM tenants:talyon"),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((id.as_str(), name.as_str()), ("talyon", "Talyon"));
    let name: String = c
        .query_row(
            q(
                "",
                "SELECT name FROM tenants WHERE id = type::record('tenants', $p1)",
            ),
            ["talyon"],
            |r| r.get("name"),
        )
        .unwrap();
    assert_eq!(name, "Talyon");
    assert!(
        c.query_row(
            q(
                "",
                "SELECT name FROM tenants WHERE id = type::record('tenants', 'nope')"
            ),
            [],
            |r| r.get::<_, String>(0)
        )
        .optional()
        .unwrap()
        .is_none()
    );
    let n: i64 = c
        .query_row(
            q("", "RETURN count(SELECT VALUE id FROM tenants)"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn execute_counts_changed_rows() {
    let c = surreal();
    let n = c
        .execute(
            q(
                "",
                "UPDATE tenants SET name = $p1 WHERE id = type::record('tenants', 'talyon')",
            ),
            ["J"],
        )
        .unwrap();
    assert_eq!(n, 1);
    let n = c
        .execute(
            q(
                "",
                "UPDATE tenants SET name = $p1 WHERE id = type::record('tenants', 'none')",
            ),
            ["J"],
        )
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn a_unique_index_and_a_throw_are_constraints() {
    let c = surreal();
    let e = c
        .execute(
            q(
                "",
                "CREATE tenants:other SET name = 'O', platform = 1, created_ms = 0",
            ),
            [],
        )
        .unwrap_err();
    assert!(e.is_constraint(), "a second platform tenant: {e}");
    let e = c.execute(q("", "THROW 'no'"), []).unwrap_err();
    assert!(e.is_constraint(), "{e}");
}

#[test]
fn a_dropped_transaction_rolls_back_and_a_committed_one_stays() {
    let mut c = surreal();
    {
        let tx = c.transaction().unwrap();
        tx.execute(q("", "UPDATE tenants:talyon SET name = 'gone'"), [])
            .unwrap();
        let seen: String = tx
            .query_row(
                q("", "SELECT VALUE name FROM ONLY tenants:talyon"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(seen, "gone", "a transaction reads its own writes");
    }
    assert!(c.is_autocommit());
    let name: String = c
        .query_row(
            q("", "SELECT VALUE name FROM ONLY tenants:talyon"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Talyon");
    let tx = c.transaction().unwrap();
    tx.execute(q("", "UPDATE tenants:talyon SET name = 'kept'"), [])
        .unwrap();
    tx.commit().unwrap();
    let name: String = c
        .query_row(
            q("", "SELECT VALUE name FROM ONLY tenants:talyon"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "kept");
}

#[test]
fn a_failing_multi_statement_twin_changes_nothing() {
    let c = surreal();
    let e = c
        .execute(
            q("", "UPDATE tenants:talyon SET name = 'half'; THROW 'stop'"),
            [],
        )
        .unwrap_err();
    assert!(e.is_constraint());
    let name: String = c
        .query_row(
            q("", "SELECT VALUE name FROM ONLY tenants:talyon"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Talyon");
}

#[test]
fn foreign_keys_hold_as_in_sqlite() {
    for c in [sqlite(), surreal()] {
        let mode = c.mode();
        // A user must belong to a tenant that exists.
        let bad = c.execute(
            q("INSERT INTO users (tenant_id, email, password_hash, role_id, created_ms) VALUES ('nope', 'a@b.co', 'h', 1, 0)",
              "CREATE type::record('users', 9999) SET tenant_id = 'nope', email = 'a@b.co', password_hash = 'h', role_id = 1, created_ms = 0"),
            [],
        );
        assert!(bad.unwrap_err().is_constraint(), "{mode:?}");
    }
}

#[test]
fn values_round_trip() {
    let c = surreal();
    c.execute(
        q(
            "",
            "CREATE type::record('probe', 1) SET a = $p1, s = $p2, f = $p3",
        ),
        params![i64::MAX, "hub", 2.5f64],
    )
    .unwrap();
    let (at, src, ms): (i64, String, f64) = c
        .query_row(q("", "SELECT VALUE [a, s, f] FROM probe:1"), [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((at, src.as_str(), ms), (i64::MAX, "hub", 2.5));
}

#[test]
fn the_copy_switch_pauses_rules_that_write_and_a_connect_turns_it_off() {
    let target = Target::memory();
    let s = SurrealConn::open(&target).unwrap();
    // While copying, a new brand is left as it arrived: no parent, no ancestors.
    s.raw("DEFINE PARAM OVERWRITE $gd_copying VALUE true; CREATE tenants:copied SET name = 'C', created_ms = 0;", Default::default()).unwrap();
    let mut r = s.raw("SELECT VALUE parent_id FROM ONLY tenants:copied; RETURN count(SELECT VALUE id FROM tenant_ancestors WHERE tenant_id = 'copied');", Default::default()).unwrap();
    assert_eq!(
        r.pop(),
        Some(surrealdb::types::Value::Number(
            surrealdb::types::Number::Int(0)
        ))
    );
    assert_eq!(r.pop(), Some(surrealdb::types::Value::None));
    // Applying the schema (every connect does) turns the rules back on.
    s.apply_schema().unwrap();
    s.raw(
        "CREATE tenants:made SET name = 'M', created_ms = 0;",
        Default::default(),
    )
    .unwrap();
    let mut r = s.raw("SELECT VALUE parent_id FROM ONLY tenants:made; RETURN count(SELECT VALUE id FROM tenant_ancestors WHERE tenant_id = 'made');", Default::default()).unwrap();
    assert_eq!(
        r.pop(),
        Some(surrealdb::types::Value::Number(
            surrealdb::types::Number::Int(1)
        ))
    );
    assert_eq!(
        r.pop(),
        Some(surrealdb::types::Value::String("talyon".into()))
    );
}

/// The statement forms twins use must surface a refusing event; the ones the
/// guide forbids are pinned too, so an engine upgrade that changes either shows.
#[test]
fn a_refusing_event_surfaces_through_every_form_the_twins_use() {
    let c = surreal();
    let s = c.surreal().unwrap();
    s.raw(
        "DEFINE EVENT refuse ON TABLE probe WHEN $after.a = 13 THEN { THROW 'unlucky' };",
        Default::default(),
    )
    .unwrap();
    s.raw(
        "CREATE probe:1 SET a = 1, s = 'x', f = 0;",
        Default::default(),
    )
    .unwrap();
    let refused = |text: &str| c.execute(q("", text), []).map_err(|e| e.is_constraint());
    assert_eq!(
        refused("CREATE probe:2 SET a = 13, s = 'x', f = 0"),
        Err(true),
        "CREATE"
    );
    assert_eq!(
        refused("UPDATE probe SET a = 13 WHERE s = 'x'"),
        Err(true),
        "UPDATE … WHERE"
    );
    assert_eq!(
        refused("UPSERT type::record('probe', 3) SET a = 13, s = 'y', f = 0"),
        Err(true),
        "UPSERT a record id"
    );
    assert_eq!(
        refused(
            "LET $r = (SELECT VALUE id FROM probe WHERE s = 'z')[0]; IF $r = NONE { CREATE probe SET a = 13, s = 'z', f = 0 } ELSE { UPDATE $r SET a = 13 }"
        ),
        Err(true),
        "LET/IF create"
    );
    // The forbidden forms: what this engine does when they create the row.
    let upsert_where = refused("UPSERT probe SET a = 13, s = 'w', f = 0 WHERE s = 'w'");
    let insert_ignore = refused("INSERT IGNORE INTO probe { a: 13, s: 'v', f: 0 }");
    let n: i64 = c
        .query_row(
            q("", "RETURN count(SELECT VALUE id FROM probe WHERE a = 13)"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0, "nothing refused was written");
    eprintln!("UPSERT … WHERE: {upsert_where:?}; INSERT IGNORE: {insert_ignore:?}");
    // SurrealDB 3 swallowed the THROW in both forms; 4.0.1 surfaces it as a constraint in both (15 Nov).
    // The guide still forbids them in twins, as a precaution; this pins 4's behaviour so a change shows.
    assert_eq!(
        (upsert_where, insert_ignore),
        (Err(true), Err(true)),
        "SurrealDB 4 surfaces the THROW in both forms"
    );
}

/// Statements belong in the modules, not the HTTP handlers: none is in them.
#[test]
fn handlers_gain_no_new_statements() {
    fn count(dir: &std::path::Path) -> usize {
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                n += count(&p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                n += std::fs::read_to_string(&p).unwrap().matches("q(").count();
            }
        }
        n
    }
    let n = count(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api"));
    assert!(
        n == 0,
        "{n} statements in src/api; put new ones in the module the handler calls"
    );
}

#[test]
fn the_preflight_passes_on_the_embedded_engine() {
    let s = SurrealConn::open(&Target::memory()).unwrap();
    for (name, ok, detail) in s.preflight() {
        assert!(ok, "{name}: {detail}");
    }
}

#[tokio::test]
async fn works_from_a_single_threaded_runtime() {
    let c = surreal();
    let name: String = c
        .query_row(
            q("", "SELECT VALUE name FROM ONLY tenants:talyon"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Talyon");
    drop(c);
}
