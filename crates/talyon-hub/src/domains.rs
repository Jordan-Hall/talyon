//! First-class custom CNAME domains attached to any brand.
//!
//! Talyon is a single-domain SaaS platform by default, while letting any tenant
//! bind one or more custom domains (via DNS CNAME to the platform host) without
//! editing config files or restarting the hub. Subdomains of a registered apex
//! custom domain automatically resolve to the same brand and share SSO cookies.

use serde::Serialize;

use crate::storage::{Connection, OptionalExtension, Result, Row, params, q};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TenantDomain {
    pub host: String,
    pub tenant_id: String,
    pub verified_ms: Option<i64>,
    pub created_ms: i64,
    pub created_by: Option<i64>,
}

fn from_row(r: &Row) -> Result<TenantDomain> {
    Ok(TenantDomain {
        host: r.get(0)?,
        tenant_id: r.get(1)?,
        verified_ms: r.get(2)?,
        created_ms: r.get(3)?,
        created_by: r.get(4)?,
    })
}

/// Normalise a user-provided domain host (`"  Trade.Example.COM. "` -> `"trade.example.com"`).
pub fn normalize_host(raw: &str) -> String {
    raw.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// All custom CNAME domains attached to `tenant_id`.
pub fn list_for_tenant(c: &Connection, tenant_id: &str) -> Result<Vec<TenantDomain>> {
    let mut s = c.prepare(q(
        "SELECT host, tenant_id, verified_ms, created_ms, created_by \
         FROM tenant_domains WHERE tenant_id = ?1 ORDER BY host",
        "SELECT host, tenant_id, verified_ms, created_ms, created_by \
         FROM tenant_domains WHERE tenant_id = $p1 ORDER BY host ASC",
    ))?;
    s.query_map(params![tenant_id], from_row)?
        .collect::<Result<Vec<_>>>()
}

/// Look up an exact custom domain row.
pub fn get_domain(c: &Connection, host: &str) -> Result<Option<TenantDomain>> {
    let h = normalize_host(host);
    c.query_row(
        q(
            "SELECT host, tenant_id, verified_ms, created_ms, created_by \
             FROM tenant_domains WHERE host = ?1",
            "SELECT VALUE [host, tenant_id, verified_ms, created_ms, created_by] \
             FROM tenant_domains WHERE host = $p1 LIMIT 1",
        ),
        params![h],
        from_row,
    )
    .optional()
}

/// Resolve the brand owning `host` from `tenant_domains`: exact match first,
/// then longest matching apex/parent suffix (so binding `brand.com` also covers
/// `app.brand.com`, `www.brand.com`, `training.brand.com`, etc.).
pub fn brand_for_domain(c: &Connection, host: &str) -> Result<Option<String>> {
    let h = normalize_host(host);
    if h.is_empty() {
        return Ok(None);
    }
    if let Some(d) = get_domain(c, &h)? {
        return Ok(Some(d.tenant_id));
    }
    // Check progressively shorter parent suffixes (e.g. a.b.c -> b.c).
    let mut rest = h.as_str();
    while let Some((_, suffix)) = rest.split_once('.') {
        if !suffix.contains('.') {
            break;
        }
        if let Some(d) = get_domain(c, suffix)? {
            return Ok(Some(d.tenant_id));
        }
        rest = suffix;
    }
    Ok(None)
}

/// Shortest custom domain owned by `tenant_id` that equals or suffixes `host`,
/// used to scope SSO cookies across a brand's own CNAME apex & subdomains.
pub fn cookie_domain_for_tenant(
    c: &Connection,
    host: &str,
    tenant_id: &str,
) -> Result<Option<String>> {
    let h = normalize_host(host);
    if h.is_empty() {
        return Ok(None);
    }
    let domains = list_for_tenant(c, tenant_id)?;
    Ok(domains
        .into_iter()
        .filter(|d| {
            d.host.contains('.')
                && (h == d.host
                    || (h.len() > d.host.len() + 1
                        && h.ends_with(d.host.as_str())
                        && h.as_bytes()[h.len() - d.host.len() - 1] == b'.'))
        })
        .min_by_key(|d| d.host.len())
        .map(|d| d.host))
}

/// Attach a custom CNAME domain to `tenant_id`. Fails with conflict if already registered.
pub fn add_domain(
    c: &Connection,
    host: &str,
    tenant_id: &str,
    created_by: Option<i64>,
    now_ms: i64,
) -> Result<()> {
    let h = normalize_host(host);
    c.execute(
        q(
            "INSERT INTO tenant_domains (host, tenant_id, verified_ms, created_ms, created_by) \
             VALUES (?1, ?2, NULL, ?3, ?4)",
            "CREATE tenant_domains SET host = $p1, tenant_id = $p2, verified_ms = NONE, \
             created_ms = $p3, created_by = $p4",
        ),
        params![h, tenant_id, now_ms, created_by],
    )?;
    Ok(())
}

/// Record successful DNS verification timestamp for a brand's custom domain.
pub fn mark_verified(c: &Connection, host: &str, tenant_id: &str, now_ms: i64) -> Result<usize> {
    let h = normalize_host(host);
    c.execute(
        q(
            "UPDATE tenant_domains SET verified_ms = ?3 WHERE host = ?1 AND tenant_id = ?2",
            "UPDATE tenant_domains SET verified_ms = $p3 WHERE host = $p1 AND tenant_id = $p2",
        ),
        params![h, tenant_id, now_ms],
    )
}

/// Remove a custom CNAME domain from `tenant_id`.
pub fn delete_domain(c: &Connection, host: &str, tenant_id: &str) -> Result<usize> {
    let h = normalize_host(host);
    c.execute(
        q(
            "DELETE FROM tenant_domains WHERE host = ?1 AND tenant_id = ?2",
            "DELETE tenant_domains WHERE host = $p1 AND tenant_id = $p2 RETURN BEFORE",
        ),
        params![h, tenant_id],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, store};

    #[test]
    fn resolves_exact_and_subdomain_cname_hosts_and_cookie_scope() {
        let c = db::open_in_memory().unwrap();
        store::create_tenant(&c, "acme", "Acme Desk", "#D9A441").unwrap();

        add_domain(&c, "AcmeDesk.Example.", "acme", Some(1), 1_000).unwrap();
        assert_eq!(
            brand_for_domain(&c, "acmedesk.example").unwrap().as_deref(),
            Some("acme")
        );
        assert_eq!(
            brand_for_domain(&c, "app.acmedesk.example")
                .unwrap()
                .as_deref(),
            Some("acme")
        );
        assert_eq!(
            brand_for_domain(&c, "other.example").unwrap().as_deref(),
            None
        );

        assert_eq!(
            cookie_domain_for_tenant(&c, "app.acmedesk.example", "acme")
                .unwrap()
                .as_deref(),
            Some("acmedesk.example")
        );
        assert_eq!(
            cookie_domain_for_tenant(&c, "app.acmedesk.example", "other").unwrap(),
            None
        );

        assert_eq!(
            mark_verified(&c, "acmedesk.example", "acme", 2_000).unwrap(),
            1
        );
        assert_eq!(
            get_domain(&c, "acmedesk.example")
                .unwrap()
                .unwrap()
                .verified_ms,
            Some(2_000)
        );

        assert_eq!(delete_domain(&c, "acmedesk.example", "acme").unwrap(), 1);
        assert_eq!(brand_for_domain(&c, "acmedesk.example").unwrap(), None);
    }
}
