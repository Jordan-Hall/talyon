//! White-label applications: someone asks for their own brand, proves the
//! email is theirs, and waits for the platform owner. Nothing is created
//! until the owner approves. The price they were shown is kept with the
//! application, so a later price change does not change what they agreed to.
//! No payment is taken here: the hub records what was agreed.

use serde::{Deserialize, Serialize};

use crate::storage::{Connection, OptionalExtension, Result, Row, params, q};

/// How long the emailed code works, and how many tries it gets.
pub const CODE_MS: i64 = 60 * 60_000;
pub const TRIES: i64 = 5;
/// Applications nobody confirmed, and ones turned down, are removed after this.
pub const KEEP_UNCONFIRMED_MS: i64 = 7 * 86_400_000;
pub const KEEP_REJECTED_MS: i64 = 90 * 86_400_000;

/// `[partners]`: what the platform's site offers. No plans: no partners page.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartnersConfig {
    /// Shown beside the prices, e.g. "Prices exclude VAT."
    #[serde(default)]
    pub tax_note: String,
    /// Months charged for a year paid at once (10: two months free). 0: no yearly price.
    #[serde(default)]
    pub annual_months: i64,
    /// What introducing a brand earns, in percent of what it pays, and for how long. 0: not offered.
    #[serde(default)]
    pub referral_percent: i64,
    #[serde(default)]
    pub referral_months: i64,
    /// How much of `referral_percent` goes to the partner who introduced the
    /// seller. 0: the seller keeps it all. It never adds to what a sale costs.
    #[serde(default)]
    pub referral_override_percent: i64,
    #[serde(default)]
    pub plans: Vec<Plan>,
}

/// One plan. Money is in pence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub monthly: i64,
    pub setup: i64,
    pub members: i64,
    /// Each member above `members`, a month.
    pub extra_member: i64,
    pub includes: Vec<String>,
}

impl PartnersConfig {
    pub fn plan(&self, id: &str) -> Option<&Plan> {
        self.plans.iter().find(|p| p.id == id)
    }

    pub fn check(&self) -> std::result::Result<(), String> {
        if !(0..=12).contains(&self.annual_months) {
            return Err("partners.annual_months must be 0 to 12".into());
        }
        if !(0..=100).contains(&self.referral_percent) || self.referral_months < 0 {
            return Err(
                "partners.referral_percent must be 0 to 100 and referral_months 0 or more".into(),
            );
        }
        if !(0..=self.referral_percent).contains(&self.referral_override_percent) {
            return Err("partners.referral_override_percent must be 0 to referral_percent".into());
        }
        for (i, p) in self.plans.iter().enumerate() {
            if !crate::store::valid_tenant_id(&p.id) || self.plans[..i].iter().any(|o| o.id == p.id)
            {
                return Err(format!(
                    "partners.plans: {:?} must be a unique id of lowercase letters or digits",
                    p.id
                ));
            }
            if p.name.is_empty()
                || p.monthly < 0
                || p.setup < 0
                || p.members < 1
                || p.extra_member < 0
            {
                return Err(format!(
                    "partners.plans: {} needs a name, prices of 0 or more and at least 1 member",
                    p.id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Application {
    pub id: i64,
    pub brand: String,
    pub contact: String,
    pub email: String,
    pub website: String,
    pub message: String,
    pub introduced_by: String,
    pub plan: String,
    /// "monthly" | "annual".
    pub billing: String,
    /// The plan as it was shown when they applied, plus the yearly months.
    pub terms: serde_json::Value,
    /// "unconfirmed" | "waiting" | "approved" | "rejected".
    pub status: String,
    /// The brand it became, once approved.
    pub tenant_id: Option<String>,
    /// The web address that opens the brand, once it has one.
    pub address: Option<String>,
    pub created_ms: i64,
    pub decided_ms: Option<i64>,
}

const COLS: &str = "id, brand, contact, email, website, message, introduced_by, plan, billing, terms, status, tenant_id, address, created_ms, decided_ms";

fn row(r: &Row) -> Result<Application> {
    let terms: String = r.get(9)?;
    Ok(Application {
        id: r.get(0)?,
        brand: r.get(1)?,
        contact: r.get(2)?,
        email: r.get(3)?,
        website: r.get(4)?,
        message: r.get(5)?,
        introduced_by: r.get(6)?,
        plan: r.get(7)?,
        billing: r.get(8)?,
        terms: serde_json::from_str(&terms).unwrap_or_default(),
        status: r.get(10)?,
        tenant_id: r.get(11)?,
        address: r.get(12)?,
        created_ms: r.get(13)?,
        decided_ms: r.get(14)?,
    })
}

/// Records an application with the hash of its emailed code.
pub fn add(c: &Connection, a: &Application, token_hash: &str, code_hash: &str) -> Result<i64> {
    c.execute(
        q(
            "INSERT INTO partner_applications (brand, contact, email, website, message, introduced_by, plan, billing, terms, status, token_hash, code_hash, tries, created_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'unconfirmed',?10,?11,0,?12)",
            "CREATE type::record('partner_applications', $id) SET brand = $p1, contact = $p2, email = $p3, website = $p4, message = $p5, introduced_by = $p6,
             plan = $p7, billing = $p8, terms = $p9, status = 'unconfirmed', token_hash = $p10, code_hash = $p11, tries = 0, created_ms = $p12",
        )
        .new_id("partner_applications"),
        params![a.brand, a.contact, a.email, a.website, a.message, a.introduced_by, a.plan, a.billing, a.terms.to_string(), token_hash, code_hash, a.created_ms],
    )?;
    Ok(c.last_insert_rowid())
}

/// Confirms the email; the application, when the code was right and in time.
pub fn confirm(
    c: &Connection,
    token_hash: &str,
    code_hash: &str,
    now_ms: i64,
) -> Result<Option<Application>> {
    let found: Option<(i64, String, i64, i64)> = c
        .query_row(
            q(
                "SELECT id, code_hash, tries, created_ms FROM partner_applications WHERE token_hash = ?1 AND status = 'unconfirmed'",
                "SELECT VALUE [id, code_hash, tries, created_ms] FROM partner_applications WHERE token_hash = $p1 AND status = 'unconfirmed'",
            ),
            params![token_hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, want, tries, created)) = found else {
        return Ok(None);
    };
    if tries >= TRIES || now_ms - created > CODE_MS {
        return Ok(None);
    }
    if want != code_hash {
        c.execute(
            q(
                "UPDATE partner_applications SET tries = tries + 1 WHERE id = ?1",
                "UPDATE type::record('partner_applications', $p1) SET tries = tries + 1",
            ),
            params![id],
        )?;
        return Ok(None);
    }
    c.execute(
        q(
            "UPDATE partner_applications SET status = 'waiting', code_hash = '', token_hash = '' WHERE id = ?1",
            "UPDATE type::record('partner_applications', $p1) SET status = 'waiting', code_hash = '', token_hash = ''",
        ),
        params![id],
    )?;
    one(c, id)
}

pub fn one(c: &Connection, id: i64) -> Result<Option<Application>> {
    c.query_row(
        q(
            format!("SELECT {COLS} FROM partner_applications WHERE id = ?1"),
            format!("SELECT VALUE [{COLS}] FROM partner_applications WHERE id = type::record('partner_applications', $p1)"),
        ),
        params![id],
        row,
    )
    .optional()
}

/// Every confirmed application, newest first.
pub fn list(c: &Connection) -> Result<Vec<Application>> {
    let mut st = c.prepare(q(
        format!("SELECT {COLS} FROM partner_applications WHERE status <> 'unconfirmed' ORDER BY id DESC LIMIT 500"),
        format!("SELECT VALUE [{COLS}] FROM partner_applications WHERE status != 'unconfirmed' ORDER BY id DESC LIMIT 500"),
    ))?;
    let rows = st.query_map([], row)?;
    rows.collect()
}

/// Approves or turns down one that is still waiting; 0 when it is not.
pub fn decide(
    c: &Connection,
    id: i64,
    status: &str,
    tenant: Option<&str>,
    now_ms: i64,
) -> Result<usize> {
    c.execute(
        q(
            "UPDATE partner_applications SET status = ?2, tenant_id = ?3, decided_ms = ?4 WHERE id = ?1 AND status = 'waiting'",
            "UPDATE type::record('partner_applications', $p1) SET status = $p2, tenant_id = $p3, decided_ms = $p4 WHERE status = 'waiting'",
        ),
        params![id, status, tenant, now_ms],
    )
}

/// The login made for the partner, so erasing it clears their details here.
pub fn set_owner(c: &Connection, id: i64, user: i64) -> Result<usize> {
    c.execute(
        q(
            "UPDATE partner_applications SET owner_user = ?2 WHERE id = ?1",
            "UPDATE type::record('partner_applications', $p1) SET owner_user = $p2",
        ),
        params![id, user],
    )
}

pub fn set_address(c: &Connection, id: i64, address: Option<&str>) -> Result<usize> {
    c.execute(
        q(
            "UPDATE partner_applications SET address = ?2 WHERE id = ?1",
            "UPDATE type::record('partner_applications', $p1) SET address = $p2",
        ),
        params![id, address],
    )
}

/// The approved brand whose web address is `host`.
pub fn brand_at(c: &Connection, host: &str) -> Result<Option<String>> {
    c.query_row(
        q(
            "SELECT tenant_id FROM partner_applications WHERE address = ?1 AND status = 'approved'",
            "SELECT VALUE [tenant_id] FROM partner_applications WHERE address = $p1 AND status = 'approved'",
        ),
        params![host],
        |r| r.get(0),
    )
    .optional()
}

/// A host name a brand can be opened at.
pub fn valid_host(h: &str) -> bool {
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    h.len() <= 253
        && h.contains('.')
        && h.split('.').all(label)
        && h.parse::<std::net::IpAddr>().is_err()
}

/// Drops what nobody confirmed and what was turned down, once it is old.
pub fn forget_old(c: &Connection, now_ms: i64) -> Result<usize> {
    let n = c.execute(
        q(
            "DELETE FROM partner_applications WHERE status = 'unconfirmed' AND created_ms < ?1",
            "DELETE partner_applications WHERE status = 'unconfirmed' AND created_ms < $p1 RETURN BEFORE",
        ),
        params![now_ms - KEEP_UNCONFIRMED_MS],
    )?;
    Ok(n + c.execute(
        q(
            "DELETE FROM partner_applications WHERE status = 'rejected' AND decided_ms < ?1",
            "DELETE partner_applications WHERE status = 'rejected' AND decided_ms < $p1 RETURN BEFORE",
        ),
        params![now_ms - KEEP_REJECTED_MS],
    )?)
}
