-- Talyon one-app platform: a brand's policy for each channel it is offered
-- (docs/HUB.md: Trailing stops per channel).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migration 30:
-- tenant_channels.trailing_allowed; src/api/admin.rs set_trailing). Only
-- additions: every statement is OVERWRITE.
--
-- Apply this file before a hub with this feature deploys: the table is
-- SCHEMAFULL, so without it every channel policy write the hub's mirror
-- sends is refused.
--
-- What the mirror sends (surreal.rs channel_policy_sql): one record per
-- (brand, channel) the brand is offered, deleted when the channel is
-- withdrawn. The channel is its Telegram id, not a record link: channel
-- records are not mirrored.

-- ---- channel policy ------------------------------------------------------------

-- Record id: `<brand slug>_<channel id>`.
DEFINE TABLE OVERWRITE channel_policy SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON channel_policy TYPE record<brand> READONLY;
-- The Telegram channel id (the hub's channels.id).
DEFINE FIELD OVERWRITE channel_id ON channel_policy TYPE int READONLY;
-- Off: members' phones do not trail stops on trades from this channel.
DEFINE FIELD OVERWRITE trailing_allowed ON channel_policy TYPE bool DEFAULT true;
DEFINE FIELD OVERWRITE updated ON channel_policy TYPE datetime DEFAULT time::now();
DEFINE INDEX OVERWRITE channel_policy_pair ON channel_policy FIELDS brand, channel_id UNIQUE;
