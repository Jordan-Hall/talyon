-- The hub store's rules for charts and markup, scripts, the trade journal, price alerts: SQLite's CHECKs and triggers as
-- SurrealDB events. Store database only, applied after 010 and 011 (see there).
--
-- Events run inside the writing transaction, after the change: a THROW undoes
-- the write, as SQLite's BEFORE … RAISE(ABORT) and a failed CHECK did. A
-- brand rule fires when a row is made, and again whenever an update moves
-- the keys it checks.

-- ---- charts and markup ---------------------------------------------------------------------
-- charts_owner_in_tenant: a chart belongs to its owner's brand.
DEFINE EVENT OVERWRITE charts_owner_in_tenant ON TABLE charts WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.owner_id != $after.owner_id OR $before.tenant_id != $after.tenant_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.owner_id)) != $after.tenant_id THEN {
    THROW "a chart belongs to its owner's brand";
};
DEFINE EVENT OVERWRITE charts_checks ON TABLE charts WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.symbol) < 1 OR string::len($after.symbol) > 20
    OR $after.visibility NOT IN ['brand', 'followers', 'private']
    OR $after.live NOT IN [0, 1]
) THEN {
    THROW "CHECK constraint failed: charts";
};
DEFINE EVENT OVERWRITE markup_checks ON TABLE markup WHEN $event IN ["CREATE", "UPDATE"] AND (
    $after.kind NOT IN ['level', 'zone', 'trend', 'label', 'alert']
    OR $after.estimated NOT IN [0, 1]
) THEN {
    THROW "CHECK constraint failed: markup";
};

-- ---- scripts ---------------------------------------------------------------------------------
-- scripts_owner_in_tenant: a script belongs to its owner's brand.
DEFINE EVENT OVERWRITE scripts_owner_in_tenant ON TABLE scripts WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.owner_id != $after.owner_id OR $before.tenant_id != $after.tenant_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.owner_id)) != $after.tenant_id THEN {
    THROW "a script belongs to its owner's brand";
};
-- scripts_fork_in_tenant: a copy never crosses brands. (The original going sets forked_from to NONE: never refused.)
DEFINE EVENT OVERWRITE scripts_fork_in_tenant ON TABLE scripts WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND $before.forked_from != $after.forked_from))
    AND $after.forked_from != NONE
    AND (SELECT VALUE tenant_id FROM ONLY type::record('scripts', $after.forked_from)) != $after.tenant_id THEN {
    THROW "a copy never crosses brands";
};
DEFINE EVENT OVERWRITE scripts_checks ON TABLE scripts WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.name) < 1 OR string::len($after.name) > 60
    OR string::len($after.description) > 500
    OR $after.visibility NOT IN ['private', 'followers', 'brand', 'public']
) THEN {
    THROW "CHECK constraint failed: scripts";
};
-- CHECK (length(CAST(source AS BLOB)) <= 65536): the source's UTF-8 bytes.
DEFINE EVENT OVERWRITE script_versions_checks ON TABLE script_versions WHEN $event IN ["CREATE", "UPDATE"]
    AND bytes::len(<bytes> $after.source) > 65536 THEN {
    THROW "CHECK constraint failed: length(CAST(source AS BLOB)) <= 65536";
};
-- script_installs_one_brand: an install never crosses brands.
DEFINE EVENT OVERWRITE script_installs_one_brand ON TABLE script_installs WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.user_id != $after.user_id OR $before.script_id != $after.script_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.user_id))
        != (SELECT VALUE tenant_id FROM ONLY type::record('scripts', $after.script_id)) THEN {
    THROW "an install never crosses brands";
};

-- ---- the trade journal ---------------------------------------------------------------------------
-- journal_in_tenant: a journal belongs to its member's brand.
DEFINE EVENT OVERWRITE journal_in_tenant ON TABLE journal_entries WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.user_id != $after.user_id OR $before.tenant_id != $after.tenant_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.user_id)) != $after.tenant_id THEN {
    THROW "a journal belongs to its member's brand";
};
-- journal_trade: SQLite's partial unique index (user_id, account, ticket) WHERE ticket IS NOT NULL. A synced
-- trade is stored once; manual entries (no ticket) are not bound by it. The index serves the lookup, the
-- event the uniqueness (a unique index would also bind the entries without a ticket).
DEFINE INDEX OVERWRITE journal_trade ON journal_entries FIELDS user_id, account, ticket;
DEFINE EVENT OVERWRITE journal_trade_unique ON TABLE journal_entries WHEN $event IN ["CREATE", "UPDATE"] AND $after.ticket != NONE
    AND ($event = "CREATE" OR $before.ticket != $after.ticket OR $before.account != $after.account OR $before.user_id != $after.user_id) THEN {
    IF count(SELECT VALUE id FROM journal_entries WHERE user_id = $after.user_id AND account = $after.account AND ticket = $after.ticket
            AND id != $after.id LIMIT 1) > 0 {
        THROW "UNIQUE constraint failed: journal_entries.user_id, journal_entries.account, journal_entries.ticket";
    };
};
DEFINE EVENT OVERWRITE journal_entries_checks ON TABLE journal_entries WHEN $event IN ["CREATE", "UPDATE"] AND (
    $after.source NOT IN ['trade', 'manual']
    OR ($after.account != NONE AND $after.account <= 0)
    OR ($after.ticket != NONE AND $after.ticket <= 0)
    OR string::len($after.symbol) < 1 OR string::len($after.symbol) > 20
    OR $after.side NOT IN ['buy', 'sell']
    OR $after.result NOT IN ['', 'win', 'loss', 'breakeven']
    OR ($after.mindset_before != NONE AND ($after.mindset_before < 1 OR $after.mindset_before > 5))
    OR ($after.mindset_after != NONE AND ($after.mindset_after < 1 OR $after.mindset_after > 5))
    OR ($after.source != 'manual' AND ($after.account = NONE OR $after.ticket = NONE))
) THEN {
    THROW "CHECK constraint failed: journal_entries";
};
-- CHECK (size <= 2097152)
DEFINE EVENT OVERWRITE journal_images_checks ON TABLE journal_images WHEN $event IN ["CREATE", "UPDATE"] AND $after.size > 2097152 THEN {
    THROW "CHECK constraint failed: size <= 2097152";
};
-- CHECK (account > 0)
DEFINE EVENT OVERWRITE journal_accounts_checks ON TABLE journal_accounts WHEN $event IN ["CREATE", "UPDATE"] AND $after.account <= 0 THEN {
    THROW "CHECK constraint failed: account > 0";
};
-- journal_shares_one_brand: a share never crosses brands.
DEFINE EVENT OVERWRITE journal_shares_one_brand ON TABLE journal_shares WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.owner_id != $after.owner_id OR $before.viewer_id != $after.viewer_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.owner_id))
        != (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.viewer_id)) THEN {
    THROW "a share never crosses brands";
};
-- CHECK (owner_id <> viewer_id)
DEFINE EVENT OVERWRITE journal_shares_checks ON TABLE journal_shares WHEN $event IN ["CREATE", "UPDATE"] AND $after.owner_id = $after.viewer_id THEN {
    THROW "CHECK constraint failed: owner_id <> viewer_id";
};

-- ---- price alerts ---------------------------------------------------------------------------------
-- price_alerts_brand: a price alert belongs to its member's brand.
DEFINE EVENT OVERWRITE price_alerts_brand ON TABLE price_alerts WHEN ($event = "CREATE"
    OR ($event = "UPDATE" AND ($before.user_id != $after.user_id OR $before.tenant_id != $after.tenant_id)))
    AND (SELECT VALUE tenant_id FROM ONLY type::record('users', $after.user_id)) != $after.tenant_id THEN {
    THROW "a price alert belongs to its member's brand";
};
DEFINE EVENT OVERWRITE price_alerts_checks ON TABLE price_alerts WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.ident) < 1 OR string::len($after.ident) > 128
    OR $after.version < 1
) THEN {
    THROW "CHECK constraint failed: price_alerts";
};
-- One move notifies once: a claim is keyed by (user_id, trigger_id), the unique index price_alert_triggers_pk
-- (010), so a retried or second claim of the same firing is refused as SQLite's primary key refused it.
DEFINE EVENT OVERWRITE price_alert_triggers_checks ON TABLE price_alert_triggers WHEN $event IN ["CREATE", "UPDATE"] AND (
    $after.source NOT IN ['device', 'hub']
    OR $after.notified NOT IN [0, 1]
) THEN {
    THROW "CHECK constraint failed: price_alert_triggers";
};
