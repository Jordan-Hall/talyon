//! Who may see which channel. One rule, written once, in SQL so the stream,
//! the backlog and the push fan-out all ask the same question:
//!
//! - the user and their tenant are active, and the platform has the channel on;
//! - a holder of `channels.manage` (a platform capability) sees every channel;
//! - anyone else only sees channels the platform offers to *their* tenant, and
//!   - a holder of `signals.view_all` sees all of those;
//!   - anyone else must be a member in good standing (not removed by staff)
//!     and hold a grant for the channel.
//!
//! A channel's `access` no longer widens this: every offer is grant-only. An
//! offer stored with the old `'ib'` access (a feature since removed) is read
//! as `'grant'`, the most restrictive mode.
//!
//! Capabilities are read from the user's role as it is now. It is evaluated
//! per message, not cached per connection, so revoking a grant, an offer, a
//! capability or a membership stops the very next signal to a phone that is
//! already connected.
//!
//! On SurrealDB the same rule is `fn::may_see` (surreal/011_store_rules.surql).

use crate::storage::{Connection, params, q};

const RULE: &str = "
    u.status = 'active' AND ch.enabled = 1
    AND EXISTS (SELECT 1 FROM tenants t WHERE t.id = u.tenant_id AND t.status = 'active')
    AND (
        EXISTS (SELECT 1 FROM role_caps rc WHERE rc.role_id = u.role_id AND rc.cap = 'channels.manage')
        OR EXISTS (
            SELECT 1 FROM tenant_channels tc WHERE tc.tenant_id = u.tenant_id AND tc.channel_id = ch.id AND (
                EXISTS (SELECT 1 FROM role_caps rc WHERE rc.role_id = u.role_id AND rc.cap = 'signals.view_all')
                OR (
                    u.member_status = 'active'
                    AND EXISTS (SELECT 1 FROM grants g WHERE g.user_id = u.id AND g.channel_id = ch.id AND g.allow = 1)
                )
            )
        )
    )";

/// Every channel `user` may see now.
pub fn channels_for(c: &Connection, user: i64) -> crate::storage::Result<Vec<i64>> {
    let sql =
        format!("SELECT ch.id FROM users u, channels ch WHERE u.id = ?1 AND {RULE} ORDER BY ch.id");
    let mut st = c.prepare(q(
        sql,
        "LET $u = (SELECT * FROM ONLY type::record('users', $p1));
         SELECT VALUE id FROM channels WHERE $u != NONE AND fn::may_see($u, $this) ORDER BY id",
    ))?;
    let rows = st.query_map(params![user], |r| r.get(0))?;
    rows.collect()
}

/// Every user, in any tenant, who may see `channel` now: (user, tenant).
pub fn users_for(c: &Connection, channel: i64) -> crate::storage::Result<Vec<(i64, String)>> {
    let sql = format!(
        "SELECT u.id, u.tenant_id FROM users u, channels ch WHERE ch.id = ?1 AND {RULE} ORDER BY u.id"
    );
    let mut st = c.prepare(q(
        sql,
        "LET $ch = (SELECT * FROM ONLY type::record('channels', $p1));
         SELECT VALUE [id, tenant_id] FROM users WHERE $ch != NONE AND fn::may_see($this, $ch) ORDER BY id",
    ))?;
    let rows = st.query_map(params![channel], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps::Cap;
    use crate::store::{self, Channel};

    const T: &str = "brand";

    fn ids(v: Vec<(i64, String)>) -> Vec<i64> {
        v.into_iter().map(|(u, _)| u).collect()
    }

    fn setup() -> (Connection, i64, i64) {
        let c = crate::db::open_in_memory().unwrap();
        store::create_tenant(&c, T, "Brand", "#D9A441").unwrap();
        let admin = store::create_user(&c, T, "o@x.io", "", "h", "admin").unwrap();
        let client = store::create_user(&c, T, "c@x.io", "", "h", "customer").unwrap();
        for id in [1, 2, 3, 4] {
            store::put_channel(
                &c,
                &Channel {
                    id,
                    name: format!("ch{id}"),
                    default_symbol: "XAUUSD".into(),
                    dialect: serde_json::json!({}),
                    enabled: true,
                },
            )
            .unwrap();
        }
        // Channel 3 is stored with the old "ib" access: it is grant-only now.
        for (id, access) in [(1, "grant"), (2, "grant"), (3, "ib")] {
            store::offer(&c, T, id, access, "").unwrap();
        }
        (c, admin, client)
    }

    #[test]
    fn a_customer_sees_only_granted_offered_channels() {
        let (c, admin, client) = setup();
        assert!(
            channels_for(&c, client).unwrap().is_empty(),
            "no grant: nothing"
        );
        store::set_grant(&c, client, 1, true).unwrap();
        store::set_grant(&c, client, 4, true).unwrap();
        assert_eq!(
            channels_for(&c, client).unwrap(),
            vec![1],
            "the grant; 4 is not offered"
        );
        store::set_grant(&c, client, 1, false).unwrap();
        assert!(
            channels_for(&c, client).unwrap().is_empty(),
            "a deny takes it away"
        );
        assert_eq!(
            channels_for(&c, admin).unwrap(),
            vec![1, 2, 3],
            "signals.view_all: what the brand is offered"
        );
    }

    #[test]
    fn an_old_ib_channel_is_grant_only() {
        let (c, _, client) = setup();
        store::add_account(
            &c,
            T,
            client,
            1001,
            "VantageMarkets-Live",
            "Vantage",
            "real",
        )
        .unwrap();
        assert!(
            channels_for(&c, client).unwrap().is_empty(),
            "an MT5 account alone opens nothing"
        );
        store::set_grant(&c, client, 3, true).unwrap();
        assert_eq!(channels_for(&c, client).unwrap(), vec![3]);
    }

    #[test]
    fn a_removed_member_sees_nothing_even_with_a_grant() {
        let (c, _, client) = setup();
        store::set_grant(&c, client, 1, true).unwrap();
        assert_eq!(channels_for(&c, client).unwrap(), vec![1]);
        crate::members::remove(&c, T, client).unwrap();
        assert!(channels_for(&c, client).unwrap().is_empty());
        assert!(users_for(&c, 1).unwrap().iter().all(|(u, _)| *u != client));
        crate::members::restore(&c, T, client).unwrap();
        assert_eq!(channels_for(&c, client).unwrap(), vec![1]);
    }

    #[test]
    fn view_all_follows_the_role_as_it_is_now() {
        let (c, admin, _) = setup();
        let role = store::role_by_key(&c, T, "admin").unwrap().unwrap();
        let without: Vec<Cap> = role
            .capabilities
            .iter()
            .copied()
            .filter(|c| *c != Cap::SignalsViewAll)
            .collect();
        store::set_role_caps(&c, role.id, &without).unwrap();
        assert!(channels_for(&c, admin).unwrap().is_empty());
    }

    #[test]
    fn tenants_are_isolated_and_the_platform_owner_sees_all() {
        let (c, admin, client) = setup();
        store::set_grant(&c, client, 1, true).unwrap();
        store::create_tenant(&c, "tmt", "Partner Brand", "#3366FF").unwrap();
        let other = store::create_user(&c, "tmt", "c@x.io", "", "h", "customer").unwrap();
        let other_admin = store::create_user(&c, "tmt", "a@x.io", "", "h", "admin").unwrap();
        store::set_grant(&c, other, 1, true).unwrap();
        assert!(
            channels_for(&c, other).unwrap().is_empty(),
            "a grant for a channel not offered to the tenant is nothing"
        );
        store::offer(&c, "tmt", 1, "grant", "TMT Gold").unwrap();
        assert_eq!(channels_for(&c, other).unwrap(), vec![1]);
        let plat =
            store::create_user(&c, crate::db::PLATFORM_TENANT, "p@x.io", "", "h", "owner").unwrap();
        let jt_admin =
            store::create_user(&c, crate::db::PLATFORM_TENANT, "a@x.io", "", "h", "admin").unwrap();
        assert_eq!(
            ids(users_for(&c, 1).unwrap()),
            vec![admin, client, other, other_admin, plat]
        );
        assert_eq!(
            channels_for(&c, plat).unwrap(),
            vec![1, 2, 3, 4],
            "the platform owner sees every channel"
        );
        assert!(
            channels_for(&c, jt_admin).unwrap().is_empty(),
            "Talyon' admin sees what Talyon is offered, like any brand"
        );
        store::update_tenant(&c, "tmt", None, None, Some("suspended"), None).unwrap();
        assert_eq!(
            ids(users_for(&c, 1).unwrap()),
            vec![admin, client, plat],
            "a suspended tenant gets nothing"
        );
        store::update_tenant(&c, "tmt", None, None, Some("active"), None).unwrap();
        assert!(store::withdraw(&c, "tmt", 1).unwrap());
        assert!(store::grants_of(&c, other).unwrap().is_empty());
        assert_eq!(
            store::grants_of(&c, client).unwrap().len(),
            1,
            "the other tenant's grants stay"
        );
    }

    #[test]
    fn disabled_users_or_channels_see_nothing() {
        let (c, admin, client) = setup();
        store::set_grant(&c, client, 1, true).unwrap();
        store::set_user_fields(&c, T, client, None, Some("disabled"), None).unwrap();
        assert!(channels_for(&c, client).unwrap().is_empty());
        store::put_channel(
            &c,
            &Channel {
                id: 2,
                name: "ch2".into(),
                default_symbol: "XAUUSD".into(),
                dialect: serde_json::json!({}),
                enabled: false,
            },
        )
        .unwrap();
        assert!(users_for(&c, 2).unwrap().is_empty());
        assert_eq!(ids(users_for(&c, 1).unwrap()), vec![admin]);
    }
}
