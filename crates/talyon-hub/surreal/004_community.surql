-- Talyon one-app platform, phases 3 and 4: the trade journal, live calls,
-- hubs and events, and trader profiles
-- (docs/superpowers/specs/2026-09-30-unified-platform-analysis.md, docs/HUB.md).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migrations
-- 11-14; src/journal.rs, live.rs, meetups.rs, traders.rs). Only additions:
-- every statement is OVERWRITE.
--
-- Apply this file before a hub with these features deploys: brand and user
-- are SCHEMAFULL, so without the new switches and user.live_alerts every
-- brand and user write the hub's mirror sends is refused.
--
-- What the mirror sends (surreal.rs): brand switches, user.live_alerts,
-- live_session (without its join link), venue, event with attends, and
-- trader_profile (without the avatar image). Never sent: any journal table,
-- a call's join link, image bytes. The journal tables are defined here so a
-- move to SurrealDB as the only store is mechanical; they are personal data
-- and stay empty until the owner has accepted SurrealDB's DPA.

-- ---- brand switches (off by default) -----------------------------------------

DEFINE FIELD OVERWRITE switches.journal ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.live_calls ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.hubs_and_events ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.trader_profiles ON brand TYPE bool DEFAULT false;

-- ---- live calls ------------------------------------------------------------------

-- "Alerts on": reminded before every live call the member may join.
DEFINE FIELD OVERWRITE live_alerts ON user TYPE bool DEFAULT false;

-- A live call. Record id: the hub's live_sessions.id.
DEFINE TABLE OVERWRITE live_session SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON live_session TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE hub_id ON live_session TYPE option<int>;
DEFINE FIELD OVERWRITE educator ON live_session TYPE option<record<user>>
    ASSERT $value = NONE OR $value.brand = $this.brand;
DEFINE FIELD OVERWRITE title ON live_session TYPE string
    ASSERT string::len($value) >= 1 AND string::len($value) <= 120;
DEFINE FIELD OVERWRITE description ON live_session TYPE string DEFAULT ''
    ASSERT string::len($value) <= 2000;
DEFINE FIELD OVERWRITE starts ON live_session TYPE datetime;
DEFINE FIELD OVERWRITE duration_min ON live_session TYPE int ASSERT $value >= 1 AND $value <= 720;
-- The join and recording links are shown only to entitled members; the hub
-- keeps them and sends only whether a recording exists.
DEFINE FIELD OVERWRITE has_recording ON live_session TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE members_only ON live_session TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE status ON live_session TYPE 'scheduled' | 'cancelled' DEFAULT 'scheduled';
DEFINE FIELD OVERWRITE created ON live_session TYPE datetime DEFAULT time::now();
DEFINE FIELD OVERWRITE updated ON live_session TYPE datetime DEFAULT time::now();
DEFINE INDEX OVERWRITE live_session_brand_starts ON live_session FIELDS brand, starts;

-- ---- hubs and events ------------------------------------------------------------------

-- A physical hub. Record id: the hub's venues.id.
DEFINE TABLE OVERWRITE venue SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON venue TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE hub_id ON venue TYPE option<int>;
DEFINE FIELD OVERWRITE name ON venue TYPE string ASSERT string::len($value) >= 1 AND string::len($value) <= 80;
DEFINE FIELD OVERWRITE city ON venue TYPE string DEFAULT '' ASSERT string::len($value) <= 80;
-- Members only see it for a members-only hub (the hub enforces that; a
-- record user's PERMISSIONS here would need the member rule too).
DEFINE FIELD OVERWRITE address ON venue TYPE string DEFAULT '' ASSERT string::len($value) <= 300;
DEFINE FIELD OVERWRITE description ON venue TYPE string DEFAULT '' ASSERT string::len($value) <= 2000;
DEFINE FIELD OVERWRITE members_only ON venue TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE created ON venue TYPE datetime DEFAULT time::now();
DEFINE FIELD OVERWRITE updated ON venue TYPE datetime DEFAULT time::now();

-- An event (tour date, meet-up). Record id: the hub's meetups.id.
DEFINE TABLE OVERWRITE event SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON event TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE hub_id ON event TYPE option<int>;
DEFINE FIELD OVERWRITE venue ON event TYPE option<record<venue>>;
DEFINE FIELD OVERWRITE title ON event TYPE string ASSERT string::len($value) >= 1 AND string::len($value) <= 120;
DEFINE FIELD OVERWRITE description ON event TYPE string DEFAULT '' ASSERT string::len($value) <= 4000;
DEFINE FIELD OVERWRITE location ON event TYPE string DEFAULT '' ASSERT string::len($value) <= 300;
DEFINE FIELD OVERWRITE starts ON event TYPE datetime;
DEFINE FIELD OVERWRITE ends ON event TYPE datetime ASSERT $value > $this.starts;
DEFINE FIELD OVERWRITE capacity ON event TYPE option<int> ASSERT $value = NONE OR $value > 0;
-- Its own flag; an event at a members-only venue is members-only too.
DEFINE FIELD OVERWRITE members_only ON event TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE status ON event TYPE 'scheduled' | 'cancelled' DEFAULT 'scheduled';
DEFINE FIELD OVERWRITE created ON event TYPE datetime DEFAULT time::now();
DEFINE FIELD OVERWRITE updated ON event TYPE datetime DEFAULT time::now();
DEFINE INDEX OVERWRITE event_brand_starts ON event FIELDS brand, starts;

-- user->attends->event: an RSVP, inside one brand.
DEFINE TABLE OVERWRITE attends TYPE RELATION FROM user TO event ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in = $auth.id
        FOR create WHERE in = $auth.id AND out.brand = $auth.brand
        FOR delete WHERE in = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE created ON attends TYPE datetime DEFAULT time::now();
DEFINE INDEX OVERWRITE attends_pair ON attends FIELDS in, out UNIQUE;

-- ---- trader profiles -------------------------------------------------------------------

-- What "Meet the traders" shows of a provider. Record id: the hub user id.
-- The avatar image stays in the hub; only whether there is one comes here.
DEFINE TABLE OVERWRITE trader_profile SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON trader_profile TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE hub_id ON trader_profile TYPE option<int>;
DEFINE FIELD OVERWRITE user ON trader_profile TYPE option<record<user>>
    ASSERT $value = NONE OR $value.brand = $this.brand;
DEFINE FIELD OVERWRITE headline ON trader_profile TYPE string DEFAULT '' ASSERT string::len($value) <= 120;
DEFINE FIELD OVERWRITE bio ON trader_profile TYPE string DEFAULT '' ASSERT string::len($value) <= 4000;
DEFINE FIELD OVERWRITE specialities ON trader_profile TYPE array<string, 8> DEFAULT [];
DEFINE FIELD OVERWRITE learning_notes ON trader_profile TYPE string DEFAULT '' ASSERT string::len($value) <= 8000;
DEFINE FIELD OVERWRITE has_avatar ON trader_profile TYPE bool DEFAULT false;
-- The learning path, in order.
DEFINE FIELD OVERWRITE path ON trader_profile TYPE array<object, 30> DEFAULT [];
DEFINE FIELD OVERWRITE path[*].kind ON trader_profile TYPE 'course' | 'lesson' | 'link' | 'note';
DEFINE FIELD OVERWRITE path[*].title ON trader_profile TYPE string;
DEFINE FIELD OVERWRITE path[*].url ON trader_profile TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE path[*].course_id ON trader_profile TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE path[*].note ON trader_profile TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE updated ON trader_profile TYPE datetime DEFAULT time::now();

-- ---- the journal: defined, never mirrored ----------------------------------------------
--
-- Private to its member: only they read it, and whoever they share it with.
-- Not written by the mirror. Personal data: nothing goes in these tables
-- until the owner has accepted SurrealDB's DPA and moved the hub here.

DEFINE TABLE OVERWRITE journal_entry SCHEMAFULL
    PERMISSIONS
        FOR select WHERE user = $auth.id OR $auth.id IN user<-journal_share_of<-user
        FOR create, update, delete WHERE user = $auth.id;
DEFINE FIELD OVERWRITE brand ON journal_entry TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE user ON journal_entry TYPE record<user> READONLY
    ASSERT $value.brand = $this.brand;
DEFINE FIELD OVERWRITE source ON journal_entry TYPE 'trade' | 'manual';
DEFINE FIELD OVERWRITE account ON journal_entry TYPE option<int>;
DEFINE FIELD OVERWRITE ticket ON journal_entry TYPE option<int>;
DEFINE FIELD OVERWRITE symbol ON journal_entry TYPE string ASSERT string::len($value) >= 1 AND string::len($value) <= 20;
DEFINE FIELD OVERWRITE side ON journal_entry TYPE 'buy' | 'sell';
DEFINE FIELD OVERWRITE lots ON journal_entry TYPE number DEFAULT 0;
DEFINE FIELD OVERWRITE open_price ON journal_entry TYPE option<number>;
DEFINE FIELD OVERWRITE close_price ON journal_entry TYPE option<number>;
DEFINE FIELD OVERWRITE stop_loss ON journal_entry TYPE option<number>;
DEFINE FIELD OVERWRITE take_profit ON journal_entry TYPE option<number>;
DEFINE FIELD OVERWRITE opened ON journal_entry TYPE datetime;
DEFINE FIELD OVERWRITE closed ON journal_entry TYPE option<datetime>;
DEFINE FIELD OVERWRITE profit ON journal_entry TYPE option<number>;
DEFINE FIELD OVERWRITE comment ON journal_entry TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE origin ON journal_entry TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE setup ON journal_entry TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE result ON journal_entry TYPE '' | 'win' | 'loss' | 'breakeven' DEFAULT '';
DEFINE FIELD OVERWRITE mindset_before ON journal_entry TYPE option<int> ASSERT $value = NONE OR ($value >= 1 AND $value <= 5);
DEFINE FIELD OVERWRITE mindset_after ON journal_entry TYPE option<int> ASSERT $value = NONE OR ($value >= 1 AND $value <= 5);
DEFINE FIELD OVERWRITE emotions ON journal_entry TYPE array<string, 10> DEFAULT [];
DEFINE FIELD OVERWRITE notes ON journal_entry TYPE string DEFAULT '' ASSERT string::len($value) <= 8000;
DEFINE FIELD OVERWRITE tags ON journal_entry TYPE array<string, 20> DEFAULT [];
DEFINE FIELD OVERWRITE created ON journal_entry TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD OVERWRITE updated ON journal_entry TYPE datetime DEFAULT time::now();
-- One entry per member, account and ticket: a sync is idempotent.
DEFINE INDEX OVERWRITE journal_entry_trade ON journal_entry FIELDS user, account, ticket UNIQUE;

DEFINE TABLE OVERWRITE journal_image SCHEMAFULL
    PERMISSIONS
        FOR select WHERE user = $auth.id OR $auth.id IN user<-journal_share_of<-user
        FOR create, delete WHERE user = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE entry ON journal_image TYPE record<journal_entry> READONLY;
DEFINE FIELD OVERWRITE user ON journal_image TYPE record<user> READONLY;
DEFINE FIELD OVERWRITE content_type ON journal_image TYPE 'image/png' | 'image/jpeg' | 'image/webp';
DEFINE FIELD OVERWRITE bytes ON journal_image TYPE bytes;
DEFINE FIELD OVERWRITE size ON journal_image TYPE int ASSERT $value <= 2097152;
DEFINE FIELD OVERWRITE created ON journal_image TYPE datetime DEFAULT time::now() READONLY;

-- The balance each MT5 account started from, as the member set it.
DEFINE TABLE OVERWRITE journal_account SCHEMAFULL
    PERMISSIONS
        FOR select WHERE user = $auth.id OR $auth.id IN user<-journal_share_of<-user
        FOR create, update, delete WHERE user = $auth.id;
DEFINE FIELD OVERWRITE user ON journal_account TYPE record<user> READONLY;
DEFINE FIELD OVERWRITE account ON journal_account TYPE int ASSERT $value > 0;
DEFINE FIELD OVERWRITE starting_balance ON journal_account TYPE number ASSERT $value >= 0;
DEFINE FIELD OVERWRITE currency ON journal_account TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE updated ON journal_account TYPE datetime DEFAULT time::now();
DEFINE INDEX OVERWRITE journal_account_pair ON journal_account FIELDS user, account UNIQUE;

-- viewer->journal_share_of->owner: the owner lets the viewer read their journal.
DEFINE TABLE OVERWRITE journal_share_of TYPE RELATION FROM user TO user ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in = $auth.id OR out = $auth.id
        FOR create, delete WHERE out = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE in ON journal_share_of TYPE record<user>
    ASSERT $value != $this.out AND $value.brand = $this.out.brand;
DEFINE FIELD OVERWRITE created ON journal_share_of TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE journal_share_pair ON journal_share_of FIELDS in, out UNIQUE;
