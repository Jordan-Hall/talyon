//! Brand-licensed gold data: who may receive it and what the brand reports.
//!
//! A brand that holds its own exchange licence can have the hub read gold
//! futures with the brand's vendor credentials (a server secret, never in
//! the database) and stream it to that brand's members only. The exchange
//! charges per user and by status, so before a member receives any of it:
//! - the member answers the non-professional questions in the app; any "yes"
//!   (or no answer) is professional, and professionals are not served here;
//! - the brand's `orderflow_gold_hub` switch is on.
//!
//! Every month a member first receives the data is recorded, and the brand
//! exports one line per member per month for its exchange report.
use crate::storage::{Connection, OptionalExtension, Result, params, q};
use serde::{Deserialize, Serialize};

/// The questions, in the app's words. Each must be answered "no" for a
/// member to count as non-professional.
pub const QUESTIONS: [(&str, &str); 5] = [
    (
        "registered",
        "Are you registered or qualified with any securities, commodities or futures regulator, exchange or professional body?",
    ),
    (
        "for_business",
        "Will you use this data for a business, a company, or anyone other than yourself?",
    ),
    (
        "investment_adviser",
        "Are you an investment adviser or do you manage money for others?",
    ),
    (
        "employed_to_trade",
        "Do you trade for, or are you paid by, a bank, broker, fund or other financial firm?",
    ),
    (
        "redistribute",
        "Will you pass this data on to anyone else, or show it outside this app?",
    ),
];

pub const VERSION: i64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    NonProfessional,
    Professional,
}

impl Status {
    fn as_str(&self) -> &'static str {
        match self {
            Status::NonProfessional => "non_professional",
            Status::Professional => "professional",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Certification {
    pub status: Status,
    pub version: i64,
    pub certified_ms: i64,
    pub answers: serde_json::Value,
}

/// The status from answers: non-professional only if every question was
/// answered `false`. A missing or unknown answer counts as "yes".
pub fn status_of(answers: &serde_json::Value) -> Status {
    let all_no = QUESTIONS
        .iter()
        .all(|(k, _)| answers.get(k).and_then(serde_json::Value::as_bool) == Some(false));
    if all_no {
        Status::NonProfessional
    } else {
        Status::Professional
    }
}

pub fn certify(
    c: &Connection,
    tenant: &str,
    user: i64,
    answers: &serde_json::Value,
    now_ms: i64,
) -> Result<Certification> {
    let kept: serde_json::Map<String, serde_json::Value> = QUESTIONS
        .iter()
        .map(|(k, _)| {
            (
                k.to_string(),
                answers.get(k).cloned().unwrap_or(serde_json::Value::Null),
            )
        })
        .collect();
    let answers = serde_json::Value::Object(kept);
    let status = status_of(&answers);
    c.execute(
        q("INSERT INTO orderflow_certifications (tenant_id, user_id, status, version, answers, certified_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (tenant_id, user_id) DO UPDATE SET status = excluded.status, version = excluded.version, answers = excluded.answers, certified_ms = excluded.certified_ms",
          "LET $r = (SELECT VALUE id FROM orderflow_certifications WHERE tenant_id = $p1 AND user_id = $p2)[0];
           IF $r = NONE { CREATE orderflow_certifications SET tenant_id = $p1, user_id = $p2, status = $p3, version = $p4, answers = $p5, certified_ms = $p6 } ELSE { UPDATE $r SET tenant_id = $p1, user_id = $p2, status = $p3, version = $p4, answers = $p5, certified_ms = $p6 }"),
        params![tenant, user, status.as_str(), VERSION, answers.to_string(), now_ms],
    )?;
    Ok(Certification {
        status,
        version: VERSION,
        certified_ms: now_ms,
        answers,
    })
}

pub fn certification(c: &Connection, tenant: &str, user: i64) -> Result<Option<Certification>> {
    c.query_row(
        q("SELECT status, version, answers, certified_ms FROM orderflow_certifications WHERE tenant_id = ?1 AND user_id = ?2",
          "SELECT VALUE [status, version, answers, certified_ms] FROM orderflow_certifications WHERE tenant_id = $p1 AND user_id = $p2"),
        params![tenant, user],
        |r| {
            let status: String = r.get(0)?;
            Ok(Certification {
                status: if status == "non_professional" { Status::NonProfessional } else { Status::Professional },
                version: r.get(1)?,
                answers: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(serde_json::Value::Null),
                certified_ms: r.get(3)?,
            })
        },
    ).optional()
}

/// Whether the member may receive brand-licensed data: certified
/// non-professional on the current questions.
pub fn may_receive(c: &Connection, tenant: &str, user: i64) -> Result<bool> {
    Ok(certification(c, tenant, user)?
        .is_some_and(|x| x.status == Status::NonProfessional && x.version == VERSION))
}

/// "YYYY-MM" (UTC) for a time.
pub fn month_of(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Civil from days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}")
}

/// Note that a member received `product` now (first and last time this month).
pub fn record_use(
    c: &Connection,
    tenant: &str,
    user: i64,
    product: &str,
    now_ms: i64,
) -> Result<()> {
    c.execute(
        q("INSERT INTO orderflow_usage (tenant_id, user_id, month, product, first_ms, last_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
         ON CONFLICT (tenant_id, user_id, month, product) DO UPDATE SET last_ms = excluded.last_ms",
          "LET $r = (SELECT VALUE id FROM orderflow_usage WHERE tenant_id = $p1 AND user_id = $p2 AND month = $p3 AND product = $p4)[0];
           IF $r = NONE { CREATE orderflow_usage SET tenant_id = $p1, user_id = $p2, month = $p3, product = $p4, first_ms = first_ms ?? $p5, last_ms = $p5 } ELSE { UPDATE $r SET tenant_id = $p1, user_id = $p2, month = $p3, product = $p4, first_ms = first_ms ?? $p5, last_ms = $p5 }"),
        params![tenant, user, month_of(now_ms), product, now_ms],
    )?;
    Ok(())
}

/// One CSV line per member per product for `month`: what the brand reports.
pub fn usage_csv(c: &Connection, tenant: &str, month: &str) -> Result<String> {
    let mut st = c.prepare(
        q("SELECT u.user_id, us.email, u.product, COALESCE(cert.status, 'not_certified'), cert.certified_ms, u.first_ms, u.last_ms
         FROM orderflow_usage u JOIN users us ON us.id = u.user_id
         LEFT JOIN orderflow_certifications cert ON cert.tenant_id = u.tenant_id AND cert.user_id = u.user_id
         WHERE u.tenant_id = ?1 AND u.month = ?2 ORDER BY u.user_id, u.product",
          "SELECT VALUE [user_id, email, product, status ?? 'not_certified', certified_ms, first_ms, last_ms] FROM (
             SELECT user_id, product, first_ms, last_ms, type::record('users', user_id).email AS email,
               (SELECT VALUE status FROM orderflow_certifications WHERE tenant_id = $parent.tenant_id AND user_id = $parent.user_id)[0] AS status,
               (SELECT VALUE certified_ms FROM orderflow_certifications WHERE tenant_id = $parent.tenant_id AND user_id = $parent.user_id)[0] AS certified_ms
             FROM orderflow_usage WHERE tenant_id = $p1 AND month = $p2 AND record::exists(type::record('users', user_id))
           ) ORDER BY user_id, product"),
    )?;
    let mut out = String::from(
        "month,user_id,email,product,status,certified_ms,first_used_ms,last_used_ms\n",
    );
    let rows = st.query_map(params![tenant, month], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
        ))
    })?;
    for row in rows {
        let (id, email, product, status, cert, first, last) = row?;
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        out.push_str(&format!(
            "{month},{id},{},{},{status},{},{first},{last}\n",
            q(&email),
            q(&product),
            cert.map(|c| c.to_string()).unwrap_or_default()
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn any_yes_or_missing_answer_is_professional() {
        let no = json!({"registered": false, "for_business": false, "investment_adviser": false, "employed_to_trade": false, "redistribute": false});
        assert_eq!(status_of(&no), Status::NonProfessional);
        let mut one = no.clone();
        one["for_business"] = json!(true);
        assert_eq!(status_of(&one), Status::Professional);
        let mut missing = no.clone();
        missing.as_object_mut().unwrap().remove("redistribute");
        assert_eq!(status_of(&missing), Status::Professional);
        assert_eq!(status_of(&json!({})), Status::Professional);
    }

    #[test]
    fn months() {
        assert_eq!(month_of(0), "1970-01");
        assert_eq!(month_of(1_791_045_558_121), "2026-10");
        assert_eq!(month_of(951_782_400_000), "2000-02"); // 29 Feb 2000
    }

    #[test]
    fn certification_usage_and_report() {
        let c = crate::db::open_in_memory().unwrap();
        crate::store::create_tenant(&c, "tmt", "TMT", "#336699").unwrap();
        let hash = "h";
        let u = crate::store::create_user(&c, "tmt", "a@x.io", "", hash, "customer").unwrap();
        assert!(!may_receive(&c, "tmt", u).unwrap(), "no answers yet");
        let cert = certify(&c, "tmt", u, &json!({"registered": false, "for_business": false, "investment_adviser": false, "employed_to_trade": false, "redistribute": false, "extra": true}), 5).unwrap();
        assert_eq!(cert.status, Status::NonProfessional);
        assert!(
            cert.answers.get("extra").is_none(),
            "only the questions are kept"
        );
        assert!(may_receive(&c, "tmt", u).unwrap());
        let t = 1_791_045_558_121;
        record_use(&c, "tmt", u, "COMEX gold depth", t).unwrap();
        record_use(&c, "tmt", u, "COMEX gold depth", t + 1000).unwrap();
        let csv = usage_csv(&c, "tmt", "2026-10").unwrap();
        assert_eq!(csv.lines().count(), 2, "{csv}");
        assert!(
            csv.contains(&format!(
                "2026-10,{u},\"a@x.io\",\"COMEX gold depth\",non_professional,5,{t},{}",
                t + 1000
            )),
            "{csv}"
        );
        certify(&c, "tmt", u, &json!({"registered": true}), 6).unwrap();
        assert!(
            !may_receive(&c, "tmt", u).unwrap(),
            "a professional answer stops it"
        );
        assert_eq!(usage_csv(&c, "tmt", "2026-09").unwrap().lines().count(), 1);
    }
}
