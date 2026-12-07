-- The hub store's rules that SQLite kept in CHECK constraints, partial
-- indexes and triggers, ported by hand (010_store_tables.surql lists each
-- table's CHECKs as comments). Store database only (not the mirror's `hub`).
--
-- The hub signs in as a namespace user, which table PERMISSIONS do not bind,
-- so brand isolation is in two places: every query filters on its brand
-- (storage::Q twins mirror the SQLite WHERE clauses), and the rules below
-- refuse a row whose brand disagrees with the rows it points at.
--
-- Events run inside the writing transaction, after the change: a THROW undoes
-- the write, as SQLite's BEFORE … RAISE(ABORT) did.

-- ---- the copy switch ------------------------------------------------------------
-- `gd-hub migrate-to-surreal` turns this on while it copies, so rules that
-- write elsewhere (revision counters, the brand tree) leave copied rows as
-- SQLite had them; every such rule's WHEN starts with `!$gd_copying`. A hub
-- connecting turns it off, so a copy that died never leaves the rules off.
DEFINE PARAM OVERWRITE $gd_copying VALUE false;

-- ---- seed ----------------------------------------------------------------------
-- The platform tenant SQLite's first migration made. Left alone once present.
IF !record::exists(tenants:talyon) {
    CREATE tenants:talyon SET name = 'Talyon', platform = 1, created_ms = 0;
};

-- ---- tenants ---------------------------------------------------------------------
-- one_platform: exactly one tenant is the platform (a partial unique index in SQLite).
DEFINE EVENT OVERWRITE one_platform ON TABLE tenants WHEN $event IN ["CREATE", "UPDATE"] AND $after.platform = 1 THEN {
    IF count(SELECT VALUE id FROM tenants WHERE platform = 1 AND id != $after.id) > 0 { THROW "UNIQUE constraint failed: tenants.platform" };
};

-- The brand tree (academy_sharing_schema.sql). A brand is made under the
-- platform unless a parent is named, keeps that parent, and every
-- (brand, ancestor) pair is kept in tenant_ancestors.
DEFINE EVENT OVERWRITE tenants_parent_valid ON TABLE tenants WHEN $event = "CREATE"
    AND (($after.platform = 1 AND $after.parent_id != NONE) OR $after.parent_id = record::id($after.id)) THEN {
    THROW "the platform has no parent and a brand is not its own parent";
};
DEFINE EVENT OVERWRITE tenants_tree_insert ON TABLE tenants WHEN !$gd_copying AND $event = "CREATE" AND $after.platform = 0 THEN {
    LET $me = record::id($after.id);
    IF $after.parent_id = NONE {
        UPDATE $after.id SET parent_id = (SELECT VALUE record::id(id) FROM tenants WHERE platform = 1)[0];
    };
    LET $up = (SELECT VALUE parent_id FROM ONLY $after.id);
    IF $up != NONE {
        IF count(SELECT VALUE id FROM tenant_ancestors WHERE tenant_id = $me AND ancestor_id = $up) = 0 { CREATE tenant_ancestors SET tenant_id = $me, ancestor_id = $up };
        FOR $a IN (SELECT VALUE ancestor_id FROM tenant_ancestors WHERE tenant_id = $up) {
            IF count(SELECT VALUE id FROM tenant_ancestors WHERE tenant_id = $me AND ancestor_id = $a) = 0 { CREATE tenant_ancestors SET tenant_id = $me, ancestor_id = $a };
        };
    };
};
DEFINE EVENT OVERWRITE tenants_parent_fixed ON TABLE tenants WHEN $event = "UPDATE"
    AND $before.parent_id != NONE AND $before.parent_id != $after.parent_id THEN {
    THROW "a brand keeps the parent it was made under";
};
-- The Talyon's courses promise the risk gate: on from the start.
DEFINE EVENT OVERWRITE tenants_tfg_risk_gate ON TABLE tenants WHEN !$gd_copying AND $event = "CREATE" AND record::id($after.id) = 'tfg' THEN {
    UPDATE $after.id SET academy_risk_gate = 1;
};

-- ---- users -------------------------------------------------------------------------
-- A user's role is always one of their own tenant's roles.
DEFINE EVENT OVERWRITE users_role_in_tenant ON TABLE users WHEN $event IN ["CREATE", "UPDATE"]
    AND (SELECT VALUE tenant_id FROM ONLY type::record('roles', $after.role_id)) != $after.tenant_id THEN {
    THROW "role belongs to another tenant";
};

-- ---- native profiles -----------------------------------------------------------------
-- The review clock SQLite's migration 17 made: one row, id 1.
IF !record::exists(native_profile_clock:1) {
    CREATE native_profile_clock:1 SET updated_ms = 0;
};

-- ---- who may see which channel (entitle.rs) ------------------------------------------
-- The same rule as entitle.rs's RULE, for a user record and a channel record.
-- A customer needs a grant and good standing; a channel's access (the old
-- 'ib' included) no longer widens it, and MT5 accounts play no part.
DEFINE FUNCTION OVERWRITE fn::may_see($u: object, $ch: object) -> bool {
    LET $uid = record::id($u.id);
    LET $cid = record::id($ch.id);
    RETURN $u.status = 'active' AND $ch.enabled = 1
        AND (SELECT VALUE status FROM ONLY type::record('tenants', $u.tenant_id)) = 'active'
        AND (
            count(SELECT VALUE id FROM role_caps WHERE role_id = $u.role_id AND cap = 'channels.manage' LIMIT 1) > 0
            OR count(SELECT VALUE id FROM tenant_channels WHERE tenant_id = $u.tenant_id AND channel_id = $cid AND (
                count(SELECT VALUE id FROM role_caps WHERE role_id = $u.role_id AND cap = 'signals.view_all' LIMIT 1) > 0
                OR (
                    $u.member_status = 'active'
                    AND count(SELECT VALUE id FROM grants WHERE user_id = $uid AND channel_id = $cid AND allow = 1 LIMIT 1) > 0
                )
            ) LIMIT 1) > 0
        );
};
