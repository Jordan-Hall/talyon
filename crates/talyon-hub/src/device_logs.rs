//! What a member's phone saw: engine warnings and errors, order results and
//! refusals, daily target changes, the link to the broker going up and down,
//! and an hourly account snapshot. Staff read them to answer "why did my
//! phone not trade?" without asking the member for screenshots.
//!
//! The phone queues rows and sends them in batches (POST /v1/me/device-logs).
//! Each row carries the phone's own id, so a batch sent twice is stored once.
//! A row is never a reason to refuse a batch: an over-long message is cut, an
//! over-large detail is replaced by a note of its size, an unknown level is
//! read as `info`. Only a batch that is too big as a whole is refused. Keys
//! that name a password, token or secret are blanked wherever they appear.
//! Rows are kept 30 days.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage::{Connection, Row, ToSql, q};

/// Rows in one batch.
pub const MAX_BATCH: usize = 200;
/// Characters of a message.
pub const MAX_MESSAGE: usize = 2000;
/// Bytes of a row's detail, as JSON.
pub const MAX_DETAIL_BYTES: usize = 8 * 1024;
/// How long rows are kept.
pub const KEEP_MS: i64 = 30 * 24 * 3_600_000;
/// Batches a member may send a minute.
pub const UPLOADS_PER_MINUTE: u32 = 20;
/// Rows staff get back at most at once.
pub const MAX_LIST: usize = 1000;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DeviceIn {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub app_version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LogIn {
    /// The phone's id for the row (a UUID).
    pub id: String,
    pub at_ms: i64,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub detail: Value,
    /// The MT5 login the phone was on (never its password).
    #[serde(default)]
    pub account: i64,
    #[serde(default)]
    pub currency: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Batch {
    #[serde(default)]
    pub device: DeviceIn,
    pub logs: Vec<LogIn>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stored {
    /// New rows stored.
    pub stored: usize,
    /// Rows already held (sent before), not stored again.
    pub duplicates: usize,
    /// Rows without a usable id.
    pub refused: usize,
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

fn level(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "error" => "error",
        "warning" | "warn" => "warning",
        _ => "info",
    }
}

/// A short slug: lower case letters, digits, `_`, `.` and `-`.
fn kind(s: &str) -> String {
    let k: String = s
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if k.is_empty() { "other".into() } else { k }
}

fn good_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "token",
        "secret",
        "authorization",
        "cookie",
    ]
    .iter()
    .any(|w| k.contains(w))
}

/// Blanks every value whose key names a password, token or secret.
fn scrub(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if secret_key(k) {
                    *x = Value::String("(removed)".into());
                } else {
                    scrub(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(scrub),
        _ => {}
    }
}

fn detail(v: &Value) -> String {
    if v.is_null() {
        return "{}".into();
    }
    let mut v = v.clone();
    scrub(&mut v);
    let s = v.to_string();
    if s.len() > MAX_DETAIL_BYTES {
        json!({"truncated": true, "bytes": s.len()}).to_string()
    } else {
        s
    }
}

/// Stores a batch from `user`'s phone, then drops rows past their keep.
pub fn record(
    c: &Connection,
    tenant: &str,
    user: i64,
    batch: &Batch,
    now_ms: i64,
) -> crate::storage::Result<Stored> {
    let mut out = Stored::default();
    let device_id = clip(&batch.device.id, 80);
    let model = clip(&batch.device.model, 80);
    let app = clip(&batch.device.app_version, 40);
    let mut seen = HashSet::new();
    let mut rows: Vec<&LogIn> = Vec::new();
    for l in &batch.logs {
        if !good_id(&l.id) {
            out.refused += 1;
        } else if !seen.insert(l.id.as_str()) {
            out.duplicates += 1;
        } else {
            rows.push(l);
        }
    }
    if !rows.is_empty() {
        // The rows already held, in one query.
        let marks: Vec<String> = (0..rows.len()).map(|i| format!("?{}", i + 2)).collect();
        let pmarks: Vec<String> = (0..rows.len()).map(|i| format!("$p{}", i + 2)).collect();
        let mut values: Vec<crate::storage::Value> = vec![user.to_value()];
        values.extend(rows.iter().map(|l| l.id.to_value()));
        let held: HashSet<String> = {
            let mut st = c.prepare(q(
                format!("SELECT event_id FROM device_logs WHERE user_id = ?1 AND event_id IN ({})", marks.join(",")),
                format!("SELECT VALUE event_id FROM device_logs WHERE user_id = $p1 AND event_id IN [{}]", pmarks.join(",")),
            ))?;
            let found = st.query_map(values, |r| r.get::<_, String>(0))?;
            found.collect::<crate::storage::Result<_>>()?
        };
        let before = rows.len();
        rows.retain(|l| !held.contains(&l.id));
        out.duplicates += before - rows.len();
    }
    if !rows.is_empty() {
        let k = rows.len();
        let mut sql = String::from(
            "INSERT INTO device_logs (tenant_id, user_id, event_id, device_id, device_model, app_version, account, currency, at_ms, level, kind, message, detail, received_ms) VALUES ",
        );
        let mut surql = String::new();
        let mut values: Vec<crate::storage::Value> = Vec::with_capacity(k * 14);
        for (i, l) in rows.iter().enumerate() {
            let b = i * 14;
            let m: Vec<String> = (1..=14).map(|j| format!("?{}", b + j)).collect();
            sql.push_str(&format!(
                "{}({})",
                if i == 0 { "" } else { "," },
                m.join(",")
            ));
            surql.push_str(&format!(
                "CREATE type::record('device_logs', $id - {}) SET tenant_id = $p{}, user_id = $p{}, event_id = $p{}, device_id = $p{}, device_model = $p{}, app_version = $p{}, account = $p{}, currency = $p{}, at_ms = $p{}, level = $p{}, kind = $p{}, message = $p{}, detail = $p{}, received_ms = $p{};\n",
                k - 1 - i, b + 1, b + 2, b + 3, b + 4, b + 5, b + 6, b + 7, b + 8, b + 9, b + 10, b + 11, b + 12, b + 13, b + 14
            ));
            // A clock far off is read as the time the row arrived.
            let at = if l.at_ms <= 0 || l.at_ms > now_ms + 86_400_000 {
                now_ms
            } else {
                l.at_ms
            };
            values.extend([
                tenant.to_value(),
                user.to_value(),
                l.id.to_value(),
                device_id.to_value(),
                model.to_value(),
                app.to_value(),
                l.account.max(0).to_value(),
                clip(&l.currency, 8).to_value(),
                at.to_value(),
                level(&l.level).to_value(),
                kind(&l.kind).to_value(),
                clip(&l.message, MAX_MESSAGE).to_value(),
                detail(&l.detail).to_value(),
                now_ms.to_value(),
            ]);
        }
        c.execute(q(sql, surql).new_ids("device_logs", k as u32), values)?;
        out.stored = k;
    }
    expire(c, now_ms)?;
    Ok(out)
}

/// Drops rows that arrived more than 30 days before `now_ms`.
pub fn expire(c: &Connection, now_ms: i64) -> crate::storage::Result<usize> {
    c.execute(
        q(
            "DELETE FROM device_logs WHERE received_ms < ?1",
            "DELETE device_logs WHERE received_ms < $p1 RETURN BEFORE",
        ),
        [now_ms - KEEP_MS],
    )
}

/// Which of a member's rows staff want, newest first.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Filter {
    pub account: Option<i64>,
    pub kind: Option<String>,
    /// Only rows at or after this time.
    pub since: Option<i64>,
    /// Only rows before this time (the next page).
    pub before: Option<i64>,
    pub limit: Option<usize>,
}

fn row(r: &Row) -> crate::storage::Result<Value> {
    let detail: String = r.get("detail")?;
    Ok(json!({
        "id": r.get::<_, i64>("id")?,
        "event_id": r.get::<_, String>("event_id")?,
        "at_ms": r.get::<_, i64>("at_ms")?,
        "level": r.get::<_, String>("level")?,
        "kind": r.get::<_, String>("kind")?,
        "message": r.get::<_, String>("message")?,
        "detail": serde_json::from_str::<Value>(&detail).unwrap_or(Value::String(detail)),
        "account": r.get::<_, i64>("account")?,
        "currency": r.get::<_, String>("currency")?,
        "device_id": r.get::<_, String>("device_id")?,
        "device_model": r.get::<_, String>("device_model")?,
        "app_version": r.get::<_, String>("app_version")?,
        "received_ms": r.get::<_, i64>("received_ms")?,
    }))
}

/// One member's rows, newest first.
pub fn list(c: &Connection, user: i64, f: &Filter) -> crate::storage::Result<Vec<Value>> {
    let mut sql = String::from("SELECT * FROM device_logs WHERE user_id = ?1");
    let mut surql = String::from("SELECT * FROM device_logs WHERE user_id = $p1");
    let mut values: Vec<crate::storage::Value> = vec![user.to_value()];
    let mut add = |col: &str, op: &str, v: crate::storage::Value| {
        values.push(v);
        let n = values.len();
        sql.push_str(&format!(" AND {col} {op} ?{n}"));
        surql.push_str(&format!(" AND {col} {op} $p{n}"));
    };
    if let Some(a) = f.account.filter(|a| *a > 0) {
        add("account", "=", a.to_value());
    }
    if let Some(k) = f.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        add("kind", "=", kind(k).to_value());
    }
    if let Some(s) = f.since {
        add("at_ms", ">=", s.to_value());
    }
    if let Some(b) = f.before {
        add("at_ms", "<", b.to_value());
    }
    let limit = f.limit.unwrap_or(200).clamp(1, MAX_LIST) as i64;
    values.push(limit.to_value());
    let n = values.len();
    sql.push_str(&format!(" ORDER BY at_ms DESC, id DESC LIMIT ?{n}"));
    surql.push_str(&format!(" ORDER BY at_ms DESC, id DESC LIMIT $p{n}"));
    let mut st = c.prepare(q(sql, surql))?;
    let rows = st.query_map(values, row)?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_790_000_000_000;

    fn log(id: &str, at: i64, kind: &str) -> LogIn {
        LogIn {
            id: id.into(),
            at_ms: at,
            level: "warning".into(),
            kind: kind.into(),
            message: "m".into(),
            detail: Value::Null,
            account: 10000001,
            currency: "USD".into(),
        }
    }

    fn batch(logs: Vec<LogIn>) -> Batch {
        Batch {
            device: DeviceIn {
                id: "d1".into(),
                model: "Pixel 8".into(),
                app_version: "1.2.3".into(),
            },
            logs,
        }
    }

    #[test]
    fn a_batch_sent_twice_is_stored_once() {
        let c = crate::db::open_in_memory().unwrap();
        let b = batch(vec![
            log("a", NOW - 10, "order"),
            log("b", NOW - 5, "order"),
            log("b", NOW - 5, "order"),
        ]);
        assert_eq!(
            record(&c, "tmt", 1, &b, NOW).unwrap(),
            Stored {
                stored: 2,
                duplicates: 1,
                refused: 0
            }
        );
        assert_eq!(
            record(&c, "tmt", 1, &b, NOW).unwrap(),
            Stored {
                stored: 0,
                duplicates: 3,
                refused: 0
            }
        );
        // Another member may use the same ids.
        assert_eq!(record(&c, "tmt", 2, &b, NOW).unwrap().stored, 2);
        assert_eq!(list(&c, 1, &Filter::default()).unwrap().len(), 2);
    }

    #[test]
    fn rows_are_clipped_not_refused() {
        let c = crate::db::open_in_memory().unwrap();
        let mut big = log("big", NOW, "Engine Warning!");
        big.message = "x".repeat(5000);
        big.level = "LOUD".into();
        big.detail = json!({"blob": "y".repeat(20_000)});
        let mut secret = log("sec", NOW - 1, "transport");
        secret.detail =
            json!({"server": "Demo", "nested": {"Password": "hunter2", "access_token": "t"}});
        let bad = log("not an id!", NOW, "x");
        let got = record(&c, "tmt", 1, &batch(vec![big, secret, bad]), NOW).unwrap();
        assert_eq!(
            got,
            Stored {
                stored: 2,
                duplicates: 0,
                refused: 1
            }
        );
        let rows = list(&c, 1, &Filter::default()).unwrap();
        let big = &rows[0];
        assert_eq!(
            big["message"].as_str().unwrap().chars().count(),
            MAX_MESSAGE
        );
        assert_eq!(big["level"], "info");
        assert_eq!(big["kind"], "engine_warning_");
        assert_eq!(big["detail"]["truncated"], true);
        assert_eq!(big["device_model"], "Pixel 8");
        let sec = &rows[1];
        assert_eq!(sec["detail"]["server"], "Demo");
        assert_eq!(sec["detail"]["nested"]["Password"], "(removed)");
        assert_eq!(sec["detail"]["nested"]["access_token"], "(removed)");
        assert!(!sec["detail"].to_string().contains("hunter2"));
    }

    #[test]
    fn staff_filter_by_account_kind_and_time_newest_first() {
        let c = crate::db::open_in_memory().unwrap();
        let mut other = log("c", NOW - 1, "order");
        other.account = 10000002;
        record(
            &c,
            "tmt",
            1,
            &batch(vec![
                log("a", NOW - 30, "order"),
                log("b", NOW - 20, "snapshot"),
                other,
            ]),
            NOW,
        )
        .unwrap();
        let ids = |f: Filter| {
            list(&c, 1, &f)
                .unwrap()
                .iter()
                .map(|r| r["event_id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(Filter::default()), ["c", "b", "a"]);
        assert_eq!(
            ids(Filter {
                account: Some(10000001),
                ..Default::default()
            }),
            ["b", "a"]
        );
        assert_eq!(
            ids(Filter {
                kind: Some("order".into()),
                ..Default::default()
            }),
            ["c", "a"]
        );
        assert_eq!(
            ids(Filter {
                since: Some(NOW - 20),
                ..Default::default()
            }),
            ["c", "b"]
        );
        assert_eq!(
            ids(Filter {
                before: Some(NOW - 20),
                ..Default::default()
            }),
            ["a"]
        );
        assert_eq!(
            ids(Filter {
                limit: Some(1),
                ..Default::default()
            }),
            ["c"]
        );
    }

    #[test]
    fn rows_go_after_thirty_days() {
        let c = crate::db::open_in_memory().unwrap();
        record(
            &c,
            "tmt",
            1,
            &batch(vec![log("old", NOW - 1, "order")]),
            NOW - KEEP_MS - 1,
        )
        .unwrap();
        record(&c, "tmt", 1, &batch(vec![log("new", NOW, "order")]), NOW).unwrap();
        let rows = list(&c, 1, &Filter::default()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["event_id"], "new");
    }
}
