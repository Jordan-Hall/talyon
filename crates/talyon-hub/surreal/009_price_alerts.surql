-- Talyon one-app platform: each member's price alerts and who told the
-- member of each firing (docs/HUB.md: Price alerts).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migration 34:
-- price_alerts, price_alert_triggers; src/price_alerts.rs). Only additions:
-- every statement is OVERWRITE.
--
-- What the mirror sends: nothing yet. Like the journal (004_community.surql)
-- these are a member's own data; the tables are defined so a move to
-- SurrealDB as the only store is mechanical, and they stay empty until the
-- owner has accepted SurrealDB's DPA.
--
-- Tenant scoping: an alert belongs to one member and to that member's
-- brand; a member reads and changes only their own. A trigger belongs to
-- its alert's member.

-- ---- price alerts ---------------------------------------------------------------

-- Record id: `<user id>_<alert id>`.
DEFINE TABLE OVERWRITE price_alert SCHEMAFULL
    PERMISSIONS
        FOR select, create, update, delete WHERE user = $auth.id AND brand = $auth.brand;
DEFINE FIELD OVERWRITE brand ON price_alert TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE user ON price_alert TYPE record<user> READONLY
    ASSERT $value.brand = $this.brand;
-- The app's id for the alert (a UUID), unique per member.
DEFINE FIELD OVERWRITE alert_id ON price_alert TYPE string READONLY
    ASSERT string::len($value) >= 1 AND string::len($value) <= 128;
-- The broker's spelling where it was made (XAUUSDm) and its market (XAUUSD).
DEFINE FIELD OVERWRITE symbol ON price_alert TYPE string;
DEFINE FIELD OVERWRITE market ON price_alert TYPE string;
-- The shared rule (gd_core::alert_rules::AlertRule):
--   trigger: {type: above|below, level} | {type: cross, level, direction: up|down|either}
--          | {type: pct_move, pct, window_ms, direction} | {type: orderflow, event: large_trade|sweep|iceberg, min_qty?}
--   side: bid|ask|mid, repeat: once|every, cooldown_ms, expires_ms, note, sound, paused
DEFINE FIELD OVERWRITE rule ON price_alert TYPE object FLEXIBLE;
DEFINE FIELD OVERWRITE version ON price_alert TYPE int ASSERT $value >= 1;
DEFINE FIELD OVERWRITE created ON price_alert TYPE datetime READONLY DEFAULT time::now();
DEFINE FIELD OVERWRITE updated ON price_alert TYPE datetime DEFAULT time::now();
DEFINE INDEX OVERWRITE price_alert_member ON price_alert FIELDS user, alert_id UNIQUE;
DEFINE INDEX OVERWRITE price_alert_market ON price_alert FIELDS market;

-- ---- triggers (one move notifies once) ------------------------------------------

-- Record id: `<user id>_<trigger id>`.
DEFINE TABLE OVERWRITE price_alert_trigger SCHEMAFULL
    PERMISSIONS
        FOR select WHERE user = $auth.id
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE user ON price_alert_trigger TYPE record<user> READONLY;
DEFINE FIELD OVERWRITE alert ON price_alert_trigger TYPE record<price_alert> READONLY
    ASSERT $value.user = $this.user;
-- The claimant's id for the firing: a retried claim is the same claim.
DEFINE FIELD OVERWRITE trigger_id ON price_alert_trigger TYPE string READONLY;
DEFINE FIELD OVERWRITE version ON price_alert_trigger TYPE int READONLY;
-- When the claimant saw it (its own clock) and when the hub decided.
DEFINE FIELD OVERWRITE at_ms ON price_alert_trigger TYPE int READONLY;
DEFINE FIELD OVERWRITE claimed ON price_alert_trigger TYPE datetime READONLY;
DEFINE FIELD OVERWRITE price ON price_alert_trigger TYPE option<float>;
DEFINE FIELD OVERWRITE source ON price_alert_trigger TYPE string READONLY ASSERT $value IN ['device', 'hub'];
DEFINE FIELD OVERWRITE notified ON price_alert_trigger TYPE bool READONLY;
DEFINE INDEX OVERWRITE price_alert_trigger_id ON price_alert_trigger FIELDS user, trigger_id UNIQUE;
DEFINE INDEX OVERWRITE price_alert_trigger_alert ON price_alert_trigger FIELDS alert, version, claimed;
