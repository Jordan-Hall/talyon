use super::*;
use crate::storage::schema;
use crate::{db, store};

const NOW: i64 = 1_790_000_000_000;
const EMAIL: &str = "ada.lovelace@example.com";

/// Columns that name a user, wherever they are.
const USER_COLUMNS: &[&str] = &[
    "user_id",
    "owner_id",
    "follower_id",
    "provider_id",
    "viewer_id",
    "educator_id",
    "actor_id",
    "approved_by",
    "created_by",
    "updated_by",
    "actor",
];

/// Every (table, column) of the store: from the generated schema, which a
/// test keeps equal to SQLite's, so the same list serves every backend.
fn all_columns() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for t in schema::table_names() {
        for col in schema::shape(&t).columns {
            out.push((t.clone(), col));
        }
    }
    out.sort();
    out
}

fn user_columns(_c: &Connection) -> Vec<(String, String)> {
    all_columns()
        .into_iter()
        .filter(|(_, c)| USER_COLUMNS.contains(&c.as_str()))
        .collect()
}

fn text_columns(_c: &Connection) -> Vec<(String, String)> {
    all_columns()
}

/// `col` of table `t` as SurrealDB holds it.
fn field(t: &str, col: &str) -> String {
    if col != "id" {
        return col.to_string();
    }
    if schema::shape(t).record_id {
        "record::id(id)".into()
    } else {
        schema::ID_FIELD.into()
    }
}

fn count_naming(c: &Connection, t: &str, col: &str, user: i64) -> i64 {
    c.query_row(
        q(
            format!("SELECT COUNT(*) FROM {t} WHERE {col} = ?1"),
            format!(
                "RETURN count(SELECT VALUE id FROM {t} WHERE {} = $p1)",
                field(t, col)
            ),
        ),
        [user],
        |r| r.get(0),
    )
    .unwrap()
}

fn count_text(c: &Connection, t: &str, col: &str, needle: &str) -> i64 {
    let f = field(t, col);
    c.query_row(
        q(
            format!("SELECT COUNT(*) FROM \"{t}\" WHERE instr(CAST(\"{col}\" AS TEXT), ?1) > 0"),
            format!("RETURN count(SELECT VALUE id FROM {t} WHERE type::is_string({f}) AND string::contains({f}, $p1))"),
        ),
        [needle],
        |r| r.get(0),
    )
    .unwrap()
}

/// SurrealQL for the next integer id of `table` (what `Q::new_id` hands out).
fn nid(table: &str) -> String {
    format!("(UPSERT ONLY type::record('seq', '{table}') SET n = (n ?? 0) + 1 RETURN VALUE n)")
}

struct World {
    c: Connection,
    member: i64,
    other_brand_twin: i64,
    friend: i64,
}

/// Two brands; a member of `tmt` with data in most tables, a friend in the
/// same brand, and a namesake (same email) in another brand.
fn world() -> World {
    let c = db::open_in_memory().unwrap();
    store::create_tenant(&c, "tmt", "TMT", "#112233").unwrap();
    store::create_tenant(&c, "abc", "ABC", "#112233").unwrap();
    let member = store::create_user(&c, "tmt", EMAIL, "Ada Lovelace", "hash", "customer").unwrap();
    let friend = store::create_user(
        &c,
        "tmt",
        "friend@example.com",
        "Friend",
        "hash",
        "customer",
    )
    .unwrap();
    let twin = store::create_user(&c, "abc", EMAIL, "Ada Lovelace", "hash", "customer").unwrap();
    store::create_user(&c, "tmt", "owner@example.com", "Owner", "hash", "owner").unwrap();
    for u in [member, twin] {
        let token = base64::engine::general_purpose::STANDARD.encode([u as u8]);
        c.execute_batch(q(format!(
            "UPDATE users SET telegram = '@ada', whatsapp = '+44700', telegram_id = 99, totp_secret = x'00' WHERE id = {u};
             INSERT INTO mt5_accounts (tenant_id, user_id, login, server, created_ms) VALUES ((SELECT tenant_id FROM users WHERE id = {u}), {u}, 5550{u}, 'Vantage-Live', 0);
             INSERT INTO refresh_tokens (user_id, family, token_hash, expires_ms, created_ms) VALUES ({u}, 'fam{u}', x'0{u}', {exp}, 0);
             INSERT INTO devices (tenant_id, user_id, kind, address, created_ms, family) VALUES ((SELECT tenant_id FROM users WHERE id = {u}), {u}, 'apns', 'tok{u}', 0, 'fam{u}');
             INSERT INTO speed_samples (user_id, device, kind, ms, at_ms) VALUES ({u}, 'Ada''s phone', 'order', 120, {NOW});
             INSERT INTO journal_entries (tenant_id, user_id, source, symbol, side, opened_ms, notes, created_ms, updated_ms)
                 VALUES ((SELECT tenant_id FROM users WHERE id = {u}), {u}, 'manual', 'XAUUSD', 'buy', 0, 'felt good', 0, 0);
             INSERT INTO price_alerts VALUES ({u}, 'a1', (SELECT tenant_id FROM users WHERE id = {u}), 'XAUUSD', 'XAUUSD', '{{}}', 1, 0, 0);
             INSERT INTO orderflow_certifications VALUES ((SELECT tenant_id FROM users WHERE id = {u}), {u}, 'non_professional', 1, '{{}}', 0);
             INSERT INTO orderflow_usage VALUES ((SELECT tenant_id FROM users WHERE id = {u}), {u}, '2026-09', 'gold', 0, 0);
             INSERT INTO live_alerts VALUES ({u}, 0);
             INSERT INTO calendar_feeds VALUES ({u}, (SELECT tenant_id FROM users WHERE id = {u}), 'sha{u}', 0, NULL);
             INSERT INTO ib_clients VALUES ((SELECT tenant_id FROM users WHERE id = {u}), 5550{u}, 'Vantage-Live', '{EMAIL}', 'Ada Lovelace', 'csv', 0);
             INSERT INTO ib_rebates VALUES ((SELECT tenant_id FROM users WHERE id = {u}), '2026-09-01', '2026-09-30', 5550{u}, {u}, 'std', 'USD', 1.5, 0.3, 1000, 'gold', {NOW});
             INSERT INTO telegram_members VALUES ((SELECT tenant_id FROM users WHERE id = {u}), -100, 99, {u}, 0, 5);
             INSERT INTO charts (tenant_id, owner_id, symbol, created_ms, updated_ms) VALUES ((SELECT tenant_id FROM users WHERE id = {u}), {u}, 'XAUUSD', 0, 0);
             INSERT INTO markup (chart_id, id, kind, text, created_ms, updated_ms) VALUES (last_insert_rowid(), 'd1', 'label', 'my note', 0, 0);
             INSERT INTO trader_profiles (user_id, tenant_id, bio, updated_ms) VALUES ({u}, (SELECT tenant_id FROM users WHERE id = {u}), 'About Ada', 0);",
            exp = NOW + 86_400_000
        ), format!(
            "LET $t = (SELECT VALUE tenant_id FROM ONLY users:{u});
             UPDATE users:{u} SET telegram = '@ada', whatsapp = '+44700', telegram_id = 99, totp_secret = encoding::base64::decode('AA==');
             CREATE type::record('mt5_accounts', {mt5}) SET tenant_id = $t, user_id = {u}, login = 5550{u}, server = 'Vantage-Live', created_ms = 0;
             CREATE type::record('refresh_tokens', {rt}) SET user_id = {u}, family = 'fam{u}', token_hash = encoding::base64::decode('{token}'), expires_ms = {exp}, created_ms = 0;
             CREATE type::record('devices', {dev}) SET tenant_id = $t, user_id = {u}, kind = 'apns', address = 'tok{u}', created_ms = 0, family = 'fam{u}';
             CREATE type::record('speed_samples', {ss}) SET user_id = {u}, device = \"Ada's phone\", kind = 'order', ms = 120, at_ms = {NOW};
             CREATE type::record('journal_entries', {je}) SET tenant_id = $t, user_id = {u}, source = 'manual', symbol = 'XAUUSD', side = 'buy', opened_ms = 0, notes = 'felt good', created_ms = 0, updated_ms = 0;
             CREATE price_alerts SET user_id = {u}, ident = 'a1', tenant_id = $t, symbol = 'XAUUSD', market = 'XAUUSD', rule = '{{}}', version = 1, created_ms = 0, updated_ms = 0;
             CREATE orderflow_certifications SET tenant_id = $t, user_id = {u}, status = 'non_professional', version = 1, answers = '{{}}', certified_ms = 0;
             CREATE orderflow_usage SET tenant_id = $t, user_id = {u}, month = '2026-09', product = 'gold', first_ms = 0, last_ms = 0;
             CREATE live_alerts SET user_id = {u}, created_ms = 0;
             CREATE calendar_feeds SET user_id = {u}, tenant_id = $t, token_sha = 'sha{u}', created_ms = 0;
             CREATE ib_clients SET tenant_id = $t, login = 5550{u}, server = 'Vantage-Live', email = '{EMAIL}', name = 'Ada Lovelace', source = 'csv', imported_ms = 0;
             CREATE ib_rebates SET tenant_id = $t, from_date = '2026-09-01', to_date = '2026-09-30', account = 5550{u}, user_id = {u}, account_type = 'std',
               currency = 'USD', rebate = 1.5, lots = 0.3, notional = 1000, products = 'gold', taken_ms = {NOW};
             CREATE telegram_members SET tenant_id = $t, chat_id = -100, telegram_id = 99, user_id = {u}, joined_ms = 0, removed_ms = 5;
             LET $chart = {ch};
             CREATE type::record('charts', $chart) SET tenant_id = $t, owner_id = {u}, symbol = 'XAUUSD', created_ms = 0, updated_ms = 0;
             CREATE markup SET chart_id = $chart, ident = 'd1', kind = 'label', text = 'my note', created_ms = 0, updated_ms = 0;
             CREATE trader_profiles SET user_id = {u}, tenant_id = $t, bio = 'About Ada', updated_ms = 0;",
            exp = NOW + 86_400_000, mt5 = nid("mt5_accounts"), rt = nid("refresh_tokens"), dev = nid("devices"), ss = nid("speed_samples"),
            je = nid("journal_entries"), ch = nid("charts")
        )))
        .unwrap();
        store::audit(
            &c,
            &store::user_by_id(&c, u).unwrap().unwrap().tenant_id,
            None,
            "user.create",
            &format!("user:{u}"),
            json!({"email": EMAIL, "role": "customer"}),
        )
        .unwrap();
    }
    c.execute_batch(q(format!(
        "INSERT INTO academy_learners (tenant_id, user_id, origin, manifest, imported_ms) VALUES ('tmt', {member}, 'new', '{{}}', 0);
         INSERT INTO academy_attempts VALUES ('tmt', {member}, 'a1', 'Risk', 'q1', 'c1', 1, '{{\"correct\":\"ANSWER-KEY\"}}', 0, 1, '{{\"score\":40,\"passed\":false}}');
         INSERT INTO academy_live_facts VALUES ('tmt', {member}, 'risk', 'a1', '{{\"correct_at_time\":\"ANSWER-KEY\"}}');
         INSERT INTO academy_learner_facts VALUES ('tmt', {member}, 'risk', 's1', '{{\"correct_at_time\":\"ANSWER-KEY\"}}');
         INSERT INTO follows VALUES ({member}, {friend}, 0);
         INSERT INTO follows VALUES ({friend}, {member}, 0);
         INSERT INTO journal_shares VALUES ({member}, {friend}, 0);"
    ), format!(
        "CREATE academy_learners SET tenant_id = 'tmt', user_id = {member}, origin = 'new', manifest = '{{}}', imported_ms = 0;
         CREATE academy_attempts SET tenant_id = 'tmt', user_id = {member}, ident = 'a1', kind = 'Risk', quiz_id = 'q1', course_id = 'c1', attempt_no = 1,
           snapshot = '{{\"correct\":\"ANSWER-KEY\"}}', created_ms = 0, expires_ms = 1, result = '{{\"score\":40,\"passed\":false}}';
         CREATE academy_live_facts SET tenant_id = 'tmt', user_id = {member}, kind = 'risk', ident = 'a1', payload = '{{\"correct_at_time\":\"ANSWER-KEY\"}}';
         CREATE academy_learner_facts SET tenant_id = 'tmt', user_id = {member}, kind = 'risk', source_id = 's1', payload = '{{\"correct_at_time\":\"ANSWER-KEY\"}}';
         CREATE follows SET follower_id = {member}, provider_id = {friend}, created_ms = 0;
         CREATE follows SET follower_id = {friend}, provider_id = {member}, created_ms = 0;
         CREATE journal_shares SET owner_id = {member}, viewer_id = {friend}, created_ms = 0;"
    )))
    .unwrap();
    World {
        c,
        member,
        other_brand_twin: twin,
        friend,
    }
}

#[test]
fn every_table_that_names_a_user_is_exported_or_excused() {
    let c = db::open_in_memory().unwrap();
    let covered: Vec<&str> = PARTS
        .iter()
        .map(|p| p.table)
        .chain(NOT_EXPORTED.iter().map(|(t, _)| *t))
        .collect();
    let mut missing: Vec<String> = user_columns(&c)
        .into_iter()
        .map(|(t, _)| t)
        .filter(|t| !covered.contains(&t.as_str()))
        .collect();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "add these to privacy::PARTS or NOT_EXPORTED: {missing:?}"
    );
}

#[test]
fn the_export_holds_everything_about_the_member_and_no_secret() {
    let w = world();
    let v = export(&w.c, "tmt", w.member, NOW).unwrap().unwrap();
    let d = &v["data"];
    for part in [
        "account",
        "mt5_accounts",
        "sessions",
        "push_devices",
        "speed_samples",
        "journal_entries",
        "price_alerts",
        "orderflow_certification",
        "orderflow_usage",
        "live_call_alerts",
        "calendar_feed",
        "ib_client_list",
        "ib_rebates",
        "telegram_groups",
        "follows",
        "charts",
        "chart_markup",
        "trader_profile",
        "journal_shares",
        "audit_about_you",
    ] {
        assert!(!d[part].as_array().unwrap().is_empty(), "{part} is empty");
    }
    assert_eq!(d["account"][0]["email"], EMAIL);
    assert_eq!(
        d["academy_attempts"][0]["result"],
        r#"{"score":40,"passed":false}"#
    );
    assert_eq!(
        d["mt5_accounts"][0]["login"],
        json!(format!("5550{}", w.member).parse::<i64>().unwrap())
    );
    let text = v.to_string();
    for secret in [
        "password_hash",
        "totp_secret",
        "token_hash",
        "code_hash",
        "p256dh",
        "token_sha",
        "\"address\"",
        "\"family\"",
        "ANSWER-KEY",
    ] {
        assert!(!text.contains(secret), "{secret} is in the export");
    }
    // Only their own: the twin's login in the other brand is not there.
    assert!(!text.contains(&format!("5550{}", w.other_brand_twin)));
    // Another brand cannot export them.
    assert!(export(&w.c, "abc", w.member, NOW).unwrap().is_none());
}

#[test]
fn erasure_leaves_nothing_that_names_them_and_leaves_the_other_brand_alone() {
    let w = world();
    let before_twin = export(&w.c, "abc", w.other_brand_twin, NOW)
        .unwrap()
        .unwrap();
    // The wrong brand cannot erase them.
    assert_eq!(
        erase(&w.c, "abc", w.member, By::Staff, None, NOW),
        Err(EraseError::NotFound)
    );
    let done = erase(&w.c, "tmt", w.member, By::TheMember, Some(w.member), NOW).unwrap();
    assert!(done.rows >= 15, "{done:?}");

    // What may still carry their (now anonymous) id, and why.
    let kept: &[(&str, &str)] = &[
        ("users", "id"),
        ("orderflow_usage", "user_id"),  // licence reporting, by month
        ("audit", "actor"),              // the erasure itself, ids only
        ("telegram_members", "user_id"), // until the bot takes them out
    ];
    for (t, col) in user_columns(&w.c) {
        if kept.contains(&(t.as_str(), col.as_str())) {
            continue;
        }
        let n = count_naming(&w.c, &t, &col, w.member);
        assert_eq!(n, 0, "{t}.{col} still names the erased user");
    }
    let n: i64 = w.c.query_row(q("SELECT COUNT(*) FROM ib_clients WHERE tenant_id = 'tmt' AND email <> ''", "RETURN count(SELECT VALUE id FROM ib_clients WHERE tenant_id = 'tmt' AND email != '')"), [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "the broker list keeps the login, not the person");
    let n: i64 = w.c.query_row(q("SELECT COUNT(*) FROM ib_rebates WHERE tenant_id = 'tmt' AND rebate = 1.5", "RETURN count(SELECT VALUE id FROM ib_rebates WHERE tenant_id = 'tmt' AND rebate = 1.5)"), [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "the rebate (a financial record) is kept");
    let detail: String =
        w.c.query_row(
            q(
                "SELECT detail FROM audit WHERE tenant_id = 'tmt' AND action = 'user.create'",
                "SELECT VALUE detail FROM audit WHERE tenant_id = 'tmt' AND action = 'user.create'",
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!detail.contains(EMAIL), "{detail}");
    let erase_row: String =
        w.c.query_row(
            q(
                "SELECT detail FROM audit WHERE action = 'account.erase'",
                "SELECT VALUE detail FROM audit WHERE action = 'account.erase'",
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!erase_row.contains('@'), "{erase_row}");

    // Signed out everywhere and unfindable.
    assert!(store::user_by_id(&w.c, w.member).unwrap().is_none());
    assert!(store::user_in(&w.c, "tmt", w.member).unwrap().is_none());
    assert!(
        store::list_users(&w.c, "tmt", "")
            .unwrap()
            .iter()
            .all(|u| u.id != w.member)
    );
    assert!(export(&w.c, "tmt", w.member, NOW).unwrap().is_none());
    assert_eq!(
        erase(&w.c, "tmt", w.member, By::TheMember, None, NOW),
        Err(EraseError::NotFound)
    );
    // The friend keeps their own data; their follow of the erased member is gone.
    assert!(store::user_in(&w.c, "tmt", w.friend).unwrap().is_some());

    // The namesake in the other brand is exactly as before.
    let after_twin = export(&w.c, "abc", w.other_brand_twin, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(before_twin["data"], after_twin["data"]);

    // The same email can join again, as a new person.
    let again = store::create_user(&w.c, "tmt", EMAIL, "Ada", "hash", "customer").unwrap();
    assert_ne!(again, w.member);
}

#[test]
fn after_erasure_their_name_email_and_contacts_are_in_no_column_anywhere() {
    let w = world();
    // Without the namesake in the other brand, nothing may still say who they were.
    erase(&w.c, "abc", w.other_brand_twin, By::Staff, None, NOW).unwrap();
    erase(&w.c, "tmt", w.member, By::TheMember, Some(w.member), NOW).unwrap();
    for (t, col) in text_columns(&w.c) {
        for needle in [
            "ada.lovelace",
            "Ada Lovelace",
            "@ada",
            "+44700",
            "About Ada",
            "felt good",
            "my note",
            "Ada's phone",
        ] {
            let n = count_text(&w.c, &t, &col, needle);
            assert_eq!(n, 0, "{needle:?} is still in {t}.{col}");
        }
    }
}

#[test]
fn the_last_owner_cannot_be_erased() {
    let c = db::open_in_memory().unwrap();
    store::create_tenant(&c, "tmt", "TMT", "#112233").unwrap();
    let owner =
        store::create_user(&c, "tmt", "owner@example.com", "Owner", "hash", "owner").unwrap();
    assert_eq!(
        erase(&c, "tmt", owner, By::TheMember, Some(owner), NOW),
        Err(EraseError::LastOwner)
    );
    let second =
        store::create_user(&c, "tmt", "owner2@example.com", "Owner 2", "hash", "owner").unwrap();
    erase(&c, "tmt", owner, By::TheMember, Some(owner), NOW).unwrap();
    assert_eq!(
        erase(&c, "tmt", second, By::Staff, None, NOW),
        Err(EraseError::LastOwner)
    );
}

#[test]
fn a_booked_place_goes_to_the_waiting_list() {
    let c = db::open_in_memory().unwrap();
    store::create_tenant(&c, "tmt", "TMT", "#112233").unwrap();
    let a = store::create_user(&c, "tmt", "a@example.com", "A", "hash", "customer").unwrap();
    let b = store::create_user(&c, "tmt", "b@example.com", "B", "hash", "customer").unwrap();
    c.execute_batch(q(format!(
        "INSERT INTO meetups (id, tenant_id, title, starts_ms, ends_ms, capacity, created_ms, updated_ms) VALUES (7, 'tmt', 'Meet', {s}, {e}, 1, 0, 0);
         INSERT INTO meetup_rsvps (meetup_id, user_id, created_ms, state, seq) VALUES (7, {a}, 0, 'booked', 1);
         INSERT INTO meetup_rsvps (meetup_id, user_id, created_ms, state, seq) VALUES (7, {b}, 0, 'waiting', 2);",
        s = NOW + 86_400_000, e = NOW + 90_000_000
    ), format!(
        "CREATE meetups:7 SET tenant_id = 'tmt', title = 'Meet', starts_ms = {s}, ends_ms = {e}, capacity = 1, created_ms = 0, updated_ms = 0;
         UPSERT seq:meetups SET n = math::max([n ?? 0, 7]);
         CREATE meetup_rsvps SET meetup_id = 7, user_id = {a}, created_ms = 0, state = 'booked', seq = 1;
         CREATE meetup_rsvps SET meetup_id = 7, user_id = {b}, created_ms = 0, state = 'waiting', seq = 2;",
        s = NOW + 86_400_000, e = NOW + 90_000_000
    )))
    .unwrap();
    let done = erase(&c, "tmt", a, By::TheMember, Some(a), NOW).unwrap();
    assert_eq!(done.meetups, vec![7]);
    let state: String = c
        .query_row(
            q(
                "SELECT state FROM meetup_rsvps WHERE user_id = ?1",
                "SELECT VALUE state FROM meetup_rsvps WHERE user_id = $p1",
            ),
            [b],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "booked");
}

#[test]
fn the_mirror_deletes_an_erased_user_on_every_pass() {
    let w = world();
    let before = crate::surreal::sql_for(&w.c, &crate::surreal::Key::User(w.member), "")
        .unwrap()
        .unwrap();
    assert!(before.contains("UPSERT user") && before.contains(EMAIL));
    erase(&w.c, "tmt", w.member, By::Staff, None, NOW).unwrap();
    let after = crate::surreal::sql_for(&w.c, &crate::surreal::Key::User(w.member), "")
        .unwrap()
        .unwrap();
    assert!(!after.contains("UPSERT"), "{after}");
    assert!(
        !after.contains("erased.invalid") && !after.contains(EMAIL),
        "{after}"
    );
    assert!(
        after.contains(&format!("hub_id = {}", w.member))
            && after.contains("DELETE user WHERE id IN $u"),
        "{after}"
    );
    for edge in [
        "uses",
        "follows",
        "attends",
        "journal_entry",
        "price_alert",
        "trader_profile",
        "mt5_account WHERE id IN $gone",
    ] {
        assert!(after.contains(edge), "{edge} is not deleted");
    }
    // Still sent on a full resync, so an outage cannot keep a copy.
    assert!(
        crate::surreal::all_keys(&w.c)
            .unwrap()
            .contains(&crate::surreal::Key::User(w.member))
    );
}

#[test]
fn retention_removes_only_what_has_outlived_its_purpose() {
    let w = world();
    let c = &w.c;
    let old = NOW - 400 * DAY;
    c.execute_batch(q(format!(
        "INSERT INTO refresh_tokens (user_id, family, token_hash, expires_ms, created_ms) VALUES ({m}, 'gone', x'aa', {old}, {old});
         INSERT INTO devices (tenant_id, user_id, kind, address, created_ms, family) VALUES ('tmt', {m}, 'apns', 'stale', 0, 'gone');
         INSERT INTO auth_codes (user_id, purpose, code_hash, expires_ms, created_ms) VALUES ({m}, 'reset', x'01', {old}, {old});
         INSERT INTO auth_codes (user_id, purpose, code_hash, expires_ms, created_ms) VALUES ({m}, 'reset', x'02', {fresh}, {NOW});
         INSERT INTO price_alert_triggers VALUES ({m}, 't-old', 'a1', 1, {old}, {old}, 1.0, 'hub', 1);
         INSERT INTO price_alert_triggers VALUES ({m}, 't-new', 'a1', 1, {NOW}, {NOW}, 1.0, 'hub', 1);
         INSERT INTO live_sessions (id, tenant_id, title, starts_ms, duration_min, created_ms, updated_ms) VALUES (3, 'tmt', 'Call', {old}, 60, 0, 0);
         INSERT INTO live_reminders VALUES (3, {old}, 15, {old});
         INSERT INTO live_reminders VALUES (3, {fresh}, 15, {NOW});
         UPDATE telegram_members SET removed_ms = {old};
         INSERT INTO orderflow_usage VALUES ('tmt', {m}, '2023-01', 'gold', 0, 0);
         INSERT INTO ib_captures (tenant_id, taken_ms, accounts, rows) VALUES ('tmt', {old}, '[]', '[]');
         INSERT INTO ib_captures (tenant_id, taken_ms, accounts, rows) VALUES ('tmt', {old2}, '[]', '[]');
         INSERT INTO ib_captures (tenant_id, taken_ms, accounts, rows) VALUES ('tmt', {old3}, '[]', '[]');
         INSERT INTO audit (tenant_id, at_ms, action) VALUES ('tmt', {ancient}, 'x');",
        m = w.member, fresh = NOW + DAY, old2 = old + 1, old3 = old + 2, ancient = NOW - 800 * DAY
    ), format!(
        "CREATE type::record('refresh_tokens', {rt}) SET user_id = {m}, family = 'gone', token_hash = encoding::base64::decode('qg=='), expires_ms = {old}, created_ms = {old};
         CREATE type::record('devices', {dev}) SET tenant_id = 'tmt', user_id = {m}, kind = 'apns', address = 'stale', created_ms = 0, family = 'gone';
         CREATE type::record('auth_codes', {ac1}) SET user_id = {m}, purpose = 'reset', code_hash = encoding::base64::decode('AQ=='), expires_ms = {old}, created_ms = {old};
         CREATE type::record('auth_codes', {ac2}) SET user_id = {m}, purpose = 'reset', code_hash = encoding::base64::decode('Ag=='), expires_ms = {fresh}, created_ms = {NOW};
         CREATE price_alert_triggers SET user_id = {m}, trigger_id = 't-old', alert_id = 'a1', version = 1, at_ms = {old}, claimed_ms = {old}, price = 1.0, source = 'hub', notified = 1;
         CREATE price_alert_triggers SET user_id = {m}, trigger_id = 't-new', alert_id = 'a1', version = 1, at_ms = {NOW}, claimed_ms = {NOW}, price = 1.0, source = 'hub', notified = 1;
         CREATE live_sessions:3 SET tenant_id = 'tmt', title = 'Call', starts_ms = {old}, duration_min = 60, created_ms = 0, updated_ms = 0;
         UPSERT seq:live_sessions SET n = math::max([n ?? 0, 3]);
         CREATE live_reminders SET session_id = 3, starts_ms = {old}, lead_min = 15, sent_ms = {old};
         CREATE live_reminders SET session_id = 3, starts_ms = {fresh}, lead_min = 15, sent_ms = {NOW};
         UPDATE telegram_members SET removed_ms = {old};
         CREATE orderflow_usage SET tenant_id = 'tmt', user_id = {m}, month = '2023-01', product = 'gold', first_ms = 0, last_ms = 0;
         CREATE type::record('ib_captures', {ic1}) SET tenant_id = 'tmt', taken_ms = {old}, accounts = '[]', rows = '[]';
         CREATE type::record('ib_captures', {ic2}) SET tenant_id = 'tmt', taken_ms = {old2}, accounts = '[]', rows = '[]';
         CREATE type::record('ib_captures', {ic3}) SET tenant_id = 'tmt', taken_ms = {old3}, accounts = '[]', rows = '[]';
         CREATE type::record('audit', {au}) SET tenant_id = 'tmt', at_ms = {ancient}, action = 'x';",
        m = w.member, fresh = NOW + DAY, old2 = old + 1, old3 = old + 2, ancient = NOW - 800 * DAY,
        rt = nid("refresh_tokens"), dev = nid("devices"), ac1 = nid("auth_codes"), ac2 = nid("auth_codes"),
        ic1 = nid("ib_captures"), ic2 = nid("ib_captures"), ic3 = nid("ib_captures"), au = nid("audit")
    )))
    .unwrap();
    let r = run_retention(c, NOW).unwrap();
    assert_eq!(r.sessions, 1);
    assert_eq!(r.devices, 1, "the device of a dead session; live ones stay");
    assert_eq!(r.codes, 1);
    assert_eq!(r.alert_firings, 1);
    assert_eq!(r.reminders, 1);
    assert_eq!(r.telegram, 2);
    assert_eq!(r.ib_captures, 1, "the newest two captures are always kept");
    assert_eq!(r.orderflow_usage, 1, "2026-09 is kept, 2023-01 is not");
    assert_eq!(r.audit, 1);
    assert_eq!(r.ib_rebates, 0);
    // A second pass finds nothing: the timer is idempotent.
    assert_eq!(run_retention(c, NOW).unwrap().total(), 0);
    // Live devices of live sessions survive.
    let n: i64 = c
        .query_row(
            q(
                "SELECT COUNT(*) FROM devices",
                "RETURN count(SELECT VALUE id FROM devices)",
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn months_count_back_across_years() {
    // 2026-10-04
    assert_eq!(month_before(1_791_072_000_000, 0), "2026-10");
    assert_eq!(month_before(1_791_072_000_000, 10), "2025-12");
    assert_eq!(month_before(1_791_072_000_000, 24), "2024-10");
}
