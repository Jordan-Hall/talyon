//! Partners who introduce white-label brands and earn commission on what
//! those brands really pay. Joining is free. Nothing is earned for bringing
//! in another partner: every ledger entry belongs to a recorded payment from
//! an approved brand. One sale has one fixed pool; when the seller was
//! introduced by another partner, that partner's share comes out of the same
//! pool, and the chain stops there.

use serde::Serialize;

use crate::partners::{CODE_MS, KEEP_REJECTED_MS, KEEP_UNCONFIRMED_MS, TRIES};
use crate::storage::{Connection, OptionalExtension, Result, Row, params, q};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Affiliate {
    pub id: i64,
    /// What a brand enters when it applies.
    pub code: String,
    pub name: String,
    pub email: String,
    pub website: String,
    /// The partner who introduced them, if any.
    pub upline: Option<i64>,
    /// "unconfirmed" | "waiting" | "approved" | "rejected" | "closed".
    pub status: String,
    pub created_ms: i64,
    pub decided_ms: Option<i64>,
}

const COLS: &str = "id, code, name, email, website, upline, status, created_ms, decided_ms";

fn row(r: &Row) -> Result<Affiliate> {
    Ok(Affiliate {
        id: r.get(0)?,
        code: r.get(1)?,
        name: r.get(2)?,
        email: r.get(3)?,
        website: r.get(4)?,
        upline: r.get(5)?,
        status: r.get(6)?,
        created_ms: r.get(7)?,
        decided_ms: r.get(8)?,
    })
}

pub fn add(c: &Connection, a: &Affiliate, token_hash: &str, code_hash: &str) -> Result<i64> {
    c.execute(
        q(
            "INSERT INTO affiliates (code, name, email, website, upline, status, token_hash, code_hash, code_ms, tries, created_ms) VALUES (?1,?2,?3,?4,?5,'unconfirmed',?6,?7,?8,0,?8)",
            "CREATE type::record('affiliates', $id) SET code = $p1, name = $p2, email = $p3, website = $p4, upline = $p5, status = 'unconfirmed',
             token_hash = $p6, code_hash = $p7, code_ms = $p8, tries = 0, created_ms = $p8",
        )
        .new_id("affiliates"),
        params![a.code, a.name, a.email, a.website, a.upline, token_hash, code_hash, a.created_ms],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn one(c: &Connection, id: i64) -> Result<Option<Affiliate>> {
    c.query_row(
        q(
            format!("SELECT {COLS} FROM affiliates WHERE id = ?1"),
            format!(
                "SELECT VALUE [{COLS}] FROM affiliates WHERE id = type::record('affiliates', $p1)"
            ),
        ),
        params![id],
        row,
    )
    .optional()
}

fn current(c: &Connection, field: &str, value: &str) -> Result<Option<Affiliate>> {
    c.query_row(
        q(
            format!("SELECT {COLS} FROM affiliates WHERE {field} = ?1 AND status IN ('waiting', 'approved')"),
            format!("SELECT VALUE [{COLS}] FROM affiliates WHERE {field} = $p1 AND status IN ['waiting', 'approved']"),
        ),
        params![value],
        row,
    )
    .optional()
}

/// The partner with this code who is waiting or approved.
pub fn by_code(c: &Connection, code: &str) -> Result<Option<Affiliate>> {
    current(c, "code", code)
}

pub fn by_email(c: &Connection, email: &str) -> Result<Option<Affiliate>> {
    current(c, "email", email)
}

pub fn list(c: &Connection) -> Result<Vec<Affiliate>> {
    let mut st = c.prepare(q(
        format!("SELECT {COLS} FROM affiliates WHERE status <> 'unconfirmed' ORDER BY id DESC"),
        format!(
            "SELECT VALUE [{COLS}] FROM affiliates WHERE status != 'unconfirmed' ORDER BY id DESC"
        ),
    ))?;
    let rows = st.query_map([], row)?;
    rows.collect()
}

/// A fresh emailed code, for someone asking to see their statement.
pub fn set_code(
    c: &Connection,
    id: i64,
    token_hash: &str,
    code_hash: &str,
    now_ms: i64,
) -> Result<usize> {
    c.execute(
        q(
            "UPDATE affiliates SET token_hash = ?2, code_hash = ?3, code_ms = ?4, tries = 0 WHERE id = ?1",
            "UPDATE type::record('affiliates', $p1) SET token_hash = $p2, code_hash = $p3, code_ms = $p4, tries = 0",
        ),
        params![id, token_hash, code_hash, now_ms],
    )
}

/// Uses the emailed code up; whose it was, when it was right and in time.
pub fn use_code(
    c: &Connection,
    token_hash: &str,
    code_hash: &str,
    now_ms: i64,
) -> Result<Option<Affiliate>> {
    let found: Option<(i64, String, i64, i64)> = c
        .query_row(
            q(
                "SELECT id, code_hash, tries, code_ms FROM affiliates WHERE token_hash = ?1 AND status IN ('unconfirmed', 'waiting', 'approved')",
                "SELECT VALUE [id, code_hash, tries, code_ms] FROM affiliates WHERE token_hash = $p1 AND status IN ['unconfirmed', 'waiting', 'approved']",
            ),
            params![token_hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, want, tries, at)) = found else {
        return Ok(None);
    };
    if token_hash.is_empty() || tries >= TRIES || now_ms - at > CODE_MS {
        return Ok(None);
    }
    if want != code_hash {
        c.execute(
            q(
                "UPDATE affiliates SET tries = tries + 1 WHERE id = ?1",
                "UPDATE type::record('affiliates', $p1) SET tries = tries + 1",
            ),
            params![id],
        )?;
        return Ok(None);
    }
    set_code(c, id, "", "", now_ms)?;
    one(c, id)
}

/// Moves one from `from` to `to`; 0 when it was not at `from`.
pub fn decide(c: &Connection, id: i64, from: &str, to: &str, now_ms: i64) -> Result<usize> {
    c.execute(
        q(
            "UPDATE affiliates SET status = ?3, decided_ms = ?4 WHERE id = ?1 AND status = ?2",
            "UPDATE type::record('affiliates', $p1) SET status = $p3, decided_ms = $p4 WHERE status = $p2",
        ),
        params![id, from, to, now_ms],
    )
}

/// Closes one and drops their details; the money ledger stays.
pub fn close(c: &Connection, id: i64, now_ms: i64) -> Result<usize> {
    let n = decide(c, id, "approved", "closed", now_ms)?;
    if n > 0 {
        c.execute(
            q(
                "UPDATE affiliates SET name = '', email = '', website = '', token_hash = '', code_hash = '' WHERE id = ?1",
                "UPDATE type::record('affiliates', $p1) SET name = '', email = '', website = '', token_hash = '', code_hash = ''",
            ),
            params![id],
        )?;
    }
    Ok(n)
}

/// Money an approved brand really paid, in pence, without tax.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Payment {
    pub id: i64,
    pub application: i64,
    /// The invoice or bank reference; once per brand, so a second press adds nothing.
    pub reference: String,
    pub amount: i64,
    pub paid_ms: i64,
    pub refunded_ms: Option<i64>,
}

const PAY_COLS: &str = "id, application, reference, amount, paid_ms, refunded_ms";

pub fn payments(c: &Connection) -> Result<Vec<Payment>> {
    let mut st = c.prepare(q(
        format!("SELECT {PAY_COLS} FROM brand_payments ORDER BY id DESC"),
        format!("SELECT VALUE [{PAY_COLS}] FROM brand_payments ORDER BY id DESC"),
    ))?;
    let rows = st.query_map([], |r: &Row| {
        Ok(Payment {
            id: r.get(0)?,
            application: r.get(1)?,
            reference: r.get(2)?,
            amount: r.get(3)?,
            paid_ms: r.get(4)?,
            refunded_ms: r.get(5)?,
        })
    })?;
    rows.collect()
}

/// One line of the ledger. A refund adds the same amount below zero.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub id: i64,
    pub payment: i64,
    pub affiliate: i64,
    pub amount: i64,
    pub at_ms: i64,
    /// When the partner was paid it.
    pub paid_ms: Option<i64>,
}

const ENTRY_COLS: &str = "id, payment, affiliate, amount, at_ms, paid_ms";

pub fn entries(c: &Connection) -> Result<Vec<Entry>> {
    let mut st = c.prepare(q(
        format!("SELECT {ENTRY_COLS} FROM commissions ORDER BY id DESC"),
        format!("SELECT VALUE [{ENTRY_COLS}] FROM commissions ORDER BY id DESC"),
    ))?;
    let rows = st.query_map([], |r: &Row| {
        Ok(Entry {
            id: r.get(0)?,
            payment: r.get(1)?,
            affiliate: r.get(2)?,
            amount: r.get(3)?,
            at_ms: r.get(4)?,
            paid_ms: r.get(5)?,
        })
    })?;
    rows.collect()
}

fn add_entry(c: &Connection, payment: i64, affiliate: i64, amount: i64, at_ms: i64) -> Result<()> {
    c.execute(
        q(
            "INSERT INTO commissions (payment, affiliate, amount, at_ms) VALUES (?1,?2,?3,?4)",
            "CREATE type::record('commissions', $id) SET payment = $p1, affiliate = $p2, amount = $p3, at_ms = $p4",
        )
        .new_id("commissions"),
        params![payment, affiliate, amount, at_ms],
    )?;
    Ok(())
}

/// The shares of one payment: what the seller gets, and what the partner who
/// introduced the seller gets. Together never more than `percent` of it.
pub fn split(amount: i64, percent: i64, override_percent: i64, has_upline: bool) -> (i64, i64) {
    let part = |p: i64| (i128::from(amount) * i128::from(p) / 100) as i64;
    let up = if has_upline {
        part(override_percent.clamp(0, percent))
    } else {
        0
    };
    (part(percent) - up, up)
}

/// Records a payment and what it earns under the terms frozen when the brand
/// applied. None when that reference is already recorded for the brand.
pub fn record(
    c: &Connection,
    application: i64,
    terms: &serde_json::Value,
    reference: &str,
    amount: i64,
    paid_ms: i64,
    now_ms: i64,
) -> Result<Option<i64>> {
    let before: Vec<Payment> = payments(c)?
        .into_iter()
        .filter(|p| p.application == application)
        .collect();
    if before.iter().any(|p| p.reference == reference) {
        return Ok(None);
    }
    c.execute(
        q(
            "INSERT INTO brand_payments (application, reference, amount, paid_ms, created_ms) VALUES (?1,?2,?3,?4,?5)",
            "CREATE type::record('brand_payments', $id) SET application = $p1, reference = $p2, amount = $p3, paid_ms = $p4, created_ms = $p5",
        )
        .new_id("brand_payments"),
        params![application, reference, amount, paid_ms, now_ms],
    )?;
    let id = c.last_insert_rowid();
    let t = &terms["affiliate"];
    let num = |k: &str| t[k].as_i64().unwrap_or(0);
    let first = before
        .iter()
        .filter(|p| p.refunded_ms.is_none())
        .map(|p| p.paid_ms)
        .min()
        .unwrap_or(paid_ms)
        .min(paid_ms);
    let live = |who: Option<i64>| -> Result<Option<i64>> {
        let Some(who) = who else { return Ok(None) };
        Ok(one(c, who)?
            .filter(|a| a.status == "approved")
            .map(|a| a.id))
    };
    let Some(seller) = live(t["id"].as_i64())? else {
        return Ok(Some(id));
    };
    if paid_ms - first < num("months") * 365 * 86_400_000 / 12 {
        let upline = live(t["upline"].as_i64())?;
        let (own, over) = split(
            amount,
            num("percent"),
            num("override_percent"),
            upline.is_some(),
        );
        for (who, pence) in [(Some(seller), own), (upline, over)] {
            if let Some(who) = who.filter(|_| pence > 0) {
                add_entry(c, id, who, pence, now_ms)?;
            }
        }
    }
    Ok(Some(id))
}

/// Takes back everything a payment earned; false when it was already refunded.
pub fn refund(c: &Connection, payment: i64, now_ms: i64) -> Result<bool> {
    let n = c.execute(
        q(
            "UPDATE brand_payments SET refunded_ms = ?2 WHERE id = ?1 AND refunded_ms IS NULL",
            "UPDATE type::record('brand_payments', $p1) SET refunded_ms = $p2 WHERE refunded_ms = NONE",
        ),
        params![payment, now_ms],
    )?;
    if n == 0 {
        return Ok(false);
    }
    for e in entries(c)?.into_iter().filter(|e| e.payment == payment) {
        add_entry(c, payment, e.affiliate, -e.amount, now_ms)?;
    }
    Ok(true)
}

/// What one partner is owed now. Below zero after a refund of paid commission.
pub fn owed(entries: &[Entry], affiliate: i64) -> i64 {
    entries
        .iter()
        .filter(|e| e.affiliate == affiliate && e.paid_ms.is_none())
        .map(|e| e.amount)
        .sum()
}

/// Marks everything owed as paid, only when it is exactly what was seen.
pub fn settle(c: &Connection, affiliate: i64, seen: i64, now_ms: i64) -> Result<bool> {
    let all = entries(c)?;
    if seen <= 0 || owed(&all, affiliate) != seen {
        return Ok(false);
    }
    for e in all
        .iter()
        .filter(|e| e.affiliate == affiliate && e.paid_ms.is_none())
    {
        c.execute(
            q(
                "UPDATE commissions SET paid_ms = ?2 WHERE id = ?1",
                "UPDATE type::record('commissions', $p1) SET paid_ms = $p2",
            ),
            params![e.id, now_ms],
        )?;
    }
    Ok(true)
}

/// Drops what nobody confirmed and what was turned down, once it is old.
pub fn forget_old(c: &Connection, now_ms: i64) -> Result<usize> {
    let n = c.execute(
        q(
            "DELETE FROM affiliates WHERE status = 'unconfirmed' AND created_ms < ?1",
            "DELETE affiliates WHERE status = 'unconfirmed' AND created_ms < $p1 RETURN BEFORE",
        ),
        params![now_ms - KEEP_UNCONFIRMED_MS],
    )?;
    Ok(n + c.execute(
        q(
            "DELETE FROM affiliates WHERE status = 'rejected' AND decided_ms < ?1",
            "DELETE affiliates WHERE status = 'rejected' AND decided_ms < $p1 RETURN BEFORE",
        ),
        params![now_ms - KEEP_REJECTED_MS],
    )?)
}
