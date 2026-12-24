//! The hub's SQLite store and its migrations.
//!
//! Migrations are an ordered list; `PRAGMA user_version` records how many have
//! run. A migration is never edited once shipped: a change is a new entry.
//!
//! Tenancy: Talyon runs the platform and serves several client businesses,
//! each a tenant with its own brand, staff, customers and native profiles.
//! Every user, MT5 account, grant, device,
//! profile and audit row carries its tenant. Channels are the platform's:
//! read once, and offered to tenants through `tenant_channels`.
//!
//! The platform is itself a tenant: the one flagged `platform` (Talyon). Its
//! users sign in like any brand's; its roles may also hold the platform
//! capabilities (see `caps`), which is what makes its owners platform owners.
//!
//! What a user may do is their role's capabilities, read from `role_caps` on
//! every request.

use std::path::Path;

use rusqlite::Connection;

use crate::storage;

/// The master tenant the platform is, created by the first migration.
pub const PLATFORM_TENANT: &str = "talyon";

/// What a brand's members see for a channel the brand has not named. The
/// source's own channel name belongs to the platform: another brand's members
/// never see it, in the stream, in history, in the channel list or on a push.
pub const UNNAMED_CHANNEL: &str = "Signals";

/// The channel's name as `tenant` shows it: its own label, else the source
/// name for the platform's own brand and the neutral name for every other.
pub fn channel_name_for(tenant: &str, label: &str, source: &str) -> String {
    if !label.is_empty() {
        label.to_string()
    } else if tenant == PLATFORM_TENANT {
        source.to_string()
    } else {
        UNNAMED_CHANNEL.to_string()
    }
}

const MIGRATIONS: &[&str] = &[
    // 1: tenants, roles, identity, accounts, entitlements, signals, push, profiles, audit.
    r#"
    CREATE TABLE tenants (
        id            TEXT PRIMARY KEY CHECK (id GLOB '[a-z0-9]*' AND length(id) BETWEEN 2 AND 40),
        name          TEXT NOT NULL,
        accent        TEXT NOT NULL DEFAULT '#D9A441',
        status        TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','suspended')),
        registration  TEXT NOT NULL DEFAULT 'open' CHECK (registration IN ('open','closed')),
        -- Exactly one tenant is the platform.
        platform      INTEGER NOT NULL DEFAULT 0 CHECK (platform IN (0, 1)),
        logo_type     TEXT,
        logo          BLOB,
        created_ms    INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX one_platform ON tenants(platform) WHERE platform = 1;
    INSERT INTO tenants (id, name, platform, created_ms) VALUES ('talyon', 'Talyon', 1, 0);
    -- A role is a named set of capabilities in one tenant. Built-in roles
    -- (owner, admin, staff, customer) exist in every tenant.
    CREATE TABLE roles (
        id          INTEGER PRIMARY KEY,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
        key         TEXT NOT NULL CHECK (key GLOB '[a-z0-9_]*' AND length(key) BETWEEN 2 AND 40),
        name        TEXT NOT NULL,
        builtin     INTEGER NOT NULL DEFAULT 0,
        created_ms  INTEGER NOT NULL,
        UNIQUE (tenant_id, key)
    );
    CREATE TABLE role_caps (
        role_id     INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
        cap         TEXT NOT NULL,
        PRIMARY KEY (role_id, cap)
    );
    CREATE TABLE users (
        id            INTEGER PRIMARY KEY,
        tenant_id     TEXT NOT NULL REFERENCES tenants(id),
        email         TEXT NOT NULL COLLATE NOCASE,
        name          TEXT NOT NULL DEFAULT '',
        password_hash TEXT NOT NULL,
        role_id       INTEGER NOT NULL REFERENCES roles(id),
        status        TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','disabled')),
        telegram      TEXT NOT NULL DEFAULT '',
        created_ms    INTEGER NOT NULL,
        UNIQUE (tenant_id, email)
    );
    -- A user's role is always one of their own tenant's roles.
    CREATE TRIGGER users_role_in_tenant_insert BEFORE INSERT ON users
    WHEN (SELECT tenant_id FROM roles WHERE id = NEW.role_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'role belongs to another tenant'); END;
    CREATE TRIGGER users_role_in_tenant_update BEFORE UPDATE OF role_id, tenant_id ON users
    WHEN (SELECT tenant_id FROM roles WHERE id = NEW.role_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'role belongs to another tenant'); END;
    CREATE TABLE refresh_tokens (
        id          INTEGER PRIMARY KEY,
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        family      TEXT NOT NULL,
        token_hash  BLOB NOT NULL UNIQUE,
        expires_ms  INTEGER NOT NULL,
        used        INTEGER NOT NULL DEFAULT 0,
        revoked     INTEGER NOT NULL DEFAULT 0,
        device      TEXT NOT NULL DEFAULT '',
        created_ms  INTEGER NOT NULL
    );
    CREATE INDEX refresh_family ON refresh_tokens(family);
    -- An MT5 account a user says is theirs. No password column, ever.
    -- (tenant, server, login) is unique: without a password nothing proves
    -- ownership, so the first claim in a tenant holds and staff settle disputes.
    CREATE TABLE mt5_accounts (
        id           INTEGER PRIMARY KEY,
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        login        INTEGER NOT NULL CHECK (login > 0),
        server       TEXT NOT NULL,
        broker       TEXT NOT NULL DEFAULT '',
        mode         TEXT NOT NULL DEFAULT 'real' CHECK (mode IN ('demo','contest','real')),
        ib_state     TEXT NOT NULL DEFAULT 'unverified'
                     CHECK (ib_state IN ('unverified','listed','verified','rejected')),
        ib_source    TEXT NOT NULL DEFAULT '',
        ib_note      TEXT NOT NULL DEFAULT '',
        ib_changed_ms INTEGER,
        created_ms   INTEGER NOT NULL,
        UNIQUE (tenant_id, server, login)
    );
    -- Each tenant's own IB client list, as imported. A login on it is theirs.
    CREATE TABLE ib_clients (
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        login       INTEGER NOT NULL,
        server      TEXT NOT NULL DEFAULT '',
        email       TEXT NOT NULL DEFAULT '' COLLATE NOCASE,
        name        TEXT NOT NULL DEFAULT '',
        source      TEXT NOT NULL,
        imported_ms INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, login, server)
    );
    -- The platform's channels: each Telegram channel is read once.
    CREATE TABLE channels (
        id             INTEGER PRIMARY KEY,
        name           TEXT NOT NULL DEFAULT '',
        default_symbol TEXT NOT NULL DEFAULT 'XAUUSD',
        dialect        TEXT NOT NULL DEFAULT '{}',
        -- Off until the platform switches it on: an unknown channel is never redistributed.
        enabled        INTEGER NOT NULL DEFAULT 0,
        created_ms     INTEGER NOT NULL
    );
    -- Which tenants a channel is offered to (the platform decides), and how
    -- each tenant hands it to its customers.
    CREATE TABLE tenant_channels (
        tenant_id   TEXT NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
        channel_id  INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
        -- 'grant': only customers granted it. 'ib': every IB-verified customer.
        access      TEXT NOT NULL DEFAULT 'grant' CHECK (access IN ('grant','ib')),
        -- The name this tenant's customers see; blank keeps the channel's.
        label       TEXT NOT NULL DEFAULT '',
        created_ms  INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, channel_id)
    );
    -- allow = 1 grants; allow = 0 denies even an 'ib' channel.
    CREATE TABLE grants (
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
        allow      INTEGER NOT NULL,
        created_ms INTEGER NOT NULL,
        PRIMARY KEY (user_id, channel_id)
    );
    CREATE TABLE events (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        channel_id  INTEGER NOT NULL,
        message_id  INTEGER NOT NULL,
        edited      INTEGER NOT NULL,
        text_hash   BLOB NOT NULL,
        kind        TEXT NOT NULL,
        body        TEXT NOT NULL,
        received_ms INTEGER NOT NULL
    );
    CREATE INDEX events_message ON events(channel_id, message_id);
    CREATE TABLE devices (
        id          INTEGER PRIMARY KEY,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        kind        TEXT NOT NULL CHECK (kind IN ('webpush','apns')),
        -- webpush: the endpoint URL; apns: the device token.
        address     TEXT NOT NULL,
        p256dh      TEXT NOT NULL DEFAULT '',
        auth        TEXT NOT NULL DEFAULT '',
        created_ms  INTEGER NOT NULL,
        UNIQUE (kind, address)
    );
    -- Per tenant and broker server; the account identity is stamped in on fetch.
    CREATE TABLE native_profiles (
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        server      TEXT NOT NULL,
        broker      TEXT NOT NULL DEFAULT '',
        nonce       BLOB NOT NULL,
        ciphertext  BLOB NOT NULL,
        updated_ms  INTEGER NOT NULL,
        updated_by  INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, server)
    );
    CREATE TABLE audit (
        id        INTEGER PRIMARY KEY AUTOINCREMENT,
        tenant_id TEXT NOT NULL,
        at_ms     INTEGER NOT NULL,
        actor     INTEGER,
        action    TEXT NOT NULL,
        target    TEXT NOT NULL DEFAULT '',
        detail    TEXT NOT NULL DEFAULT '{}'
    );
    CREATE INDEX audit_tenant ON audit(tenant_id, id);
    "#,
    // Password reset, two-factor sign-in and recovery codes.
    r#"
    ALTER TABLE users ADD COLUMN totp_nonce BLOB;
    -- Encrypted (mfa::seal_secret). Present while enrolling and once enabled.
    ALTER TABLE users ADD COLUMN totp_secret BLOB;
    ALTER TABLE users ADD COLUMN totp_enabled INTEGER NOT NULL DEFAULT 0;
    -- The last step whose code was accepted: a code works once.
    ALTER TABLE users ADD COLUMN totp_last_step INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE users ADD COLUMN email_codes INTEGER NOT NULL DEFAULT 0;
    -- One-time codes sent by email. Only the latest unused one of a purpose counts.
    CREATE TABLE auth_codes (
        id          INTEGER PRIMARY KEY,
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        purpose     TEXT NOT NULL CHECK (purpose IN ('reset','signin','enrol_email')),
        code_hash   BLOB NOT NULL,
        expires_ms  INTEGER NOT NULL,
        attempts    INTEGER NOT NULL DEFAULT 0,
        used        INTEGER NOT NULL DEFAULT 0,
        created_ms  INTEGER NOT NULL
    );
    CREATE INDEX auth_codes_user ON auth_codes(user_id, purpose);
    CREATE TABLE recovery_codes (
        id        INTEGER PRIMARY KEY,
        user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        code_hash BLOB NOT NULL,
        used_ms   INTEGER
    );
    -- A password accepted, a second factor still owed.
    CREATE TABLE mfa_challenges (
        token_hash BLOB PRIMARY KEY,
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        device     TEXT NOT NULL DEFAULT '',
        expires_ms INTEGER NOT NULL,
        attempts   INTEGER NOT NULL DEFAULT 0,
        done       INTEGER NOT NULL DEFAULT 0
    );
    "#,
    // 3: how each call turned out, followed on live prices (see outcomes.rs).
    r#"
    CREATE TABLE call_outcomes (
        event_id    INTEGER PRIMARY KEY,
        channel_id  INTEGER NOT NULL,
        symbol      TEXT NOT NULL,
        side        TEXT NOT NULL CHECK (side IN ('buy','sell')),
        entry       REAL NOT NULL,
        stop        REAL NOT NULL,
        target      REAL NOT NULL,
        state       TEXT NOT NULL,
        opened_ms   INTEGER NOT NULL,
        filled_ms   INTEGER,
        closed_ms   INTEGER,
        r           REAL,
        start_price REAL NOT NULL
    );
    CREATE INDEX call_outcomes_channel ON call_outcomes(channel_id, opened_ms);
    CREATE INDEX call_outcomes_state ON call_outcomes(state);
    "#,
    // 4: timings from phones and the hub (see speed.rs).
    r#"
    CREATE TABLE speed_samples (
        id       INTEGER PRIMARY KEY,
        user_id  INTEGER NOT NULL,
        device   TEXT NOT NULL,
        kind     TEXT NOT NULL,
        symbol   TEXT NOT NULL DEFAULT '',
        ms       INTEGER NOT NULL,
        at_ms    INTEGER NOT NULL
    );
    CREATE INDEX speed_samples_at ON speed_samples(at_ms);
    "#,
    // 5: the Vantage IB portal's reports, as captured. UNUSED since 15 Nov 2026
    // (the IB sync was removed; ib_clients, ib_captures, ib_rebates, ib_rebate_days
    // and users.vantage_user_id stay, unread; privacy erasure and retention still cover them).
    // IB verification went too: mt5_accounts.ib_state/ib_source/ib_note/ib_changed_ms
    // (migration 1) and tenant_channels.access = 'ib' stay in old rows, unread;
    // every offer reads as 'grant' (store::offers).
    r#"
    CREATE TABLE ib_captures (
        id        INTEGER PRIMARY KEY,
        tenant_id TEXT NOT NULL REFERENCES tenants(id),
        taken_ms  INTEGER NOT NULL,
        accounts  TEXT NOT NULL,
        rows      TEXT NOT NULL
    );
    CREATE INDEX ib_captures_tenant ON ib_captures(tenant_id, taken_ms);
    CREATE TABLE ib_rebates (
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        from_date    TEXT NOT NULL,
        to_date      TEXT NOT NULL,
        account      INTEGER NOT NULL,
        user_id      INTEGER NOT NULL,
        account_type TEXT NOT NULL,
        currency     TEXT NOT NULL,
        rebate       REAL NOT NULL,
        lots         REAL NOT NULL,
        notional     REAL NOT NULL,
        products     TEXT NOT NULL,
        taken_ms     INTEGER NOT NULL
    );
    CREATE INDEX ib_rebates_range ON ib_rebates(tenant_id, from_date, to_date);
    CREATE TABLE ib_rebate_days (
        tenant_id TEXT NOT NULL REFERENCES tenants(id),
        date      TEXT NOT NULL,
        rebate    REAL NOT NULL,
        lots      REAL NOT NULL,
        notional  REAL NOT NULL,
        currency  TEXT NOT NULL,
        taken_ms  INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, date)
    );
    "#,
    // 6: members' contacts and Vantage identity, and each brand's Telegram bot.
    r#"
    ALTER TABLE users ADD COLUMN whatsapp TEXT NOT NULL DEFAULT '';
    ALTER TABLE users ADD COLUMN telegram_id INTEGER;
    ALTER TABLE users ADD COLUMN vantage_user_id INTEGER;
    -- removed: staff took them off; their accounts are rejected until restored.
    ALTER TABLE users ADD COLUMN member_status TEXT NOT NULL DEFAULT 'active';
    CREATE INDEX users_vantage ON users(tenant_id, vantage_user_id);
    CREATE INDEX users_telegram ON users(tenant_id, telegram_id);
    CREATE TABLE telegram_bots (
        tenant_id  TEXT PRIMARY KEY REFERENCES tenants(id),
        nonce      BLOB NOT NULL,
        token      BLOB NOT NULL,
        username   TEXT NOT NULL,
        groups     TEXT NOT NULL DEFAULT '[]',
        next_update INTEGER NOT NULL DEFAULT 0,
        updated_ms INTEGER NOT NULL
    );
    CREATE TABLE telegram_links (
        code_hash  BLOB PRIMARY KEY,
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        expires_ms INTEGER NOT NULL
    );
    -- Who the bot let into which group, so it can take them out again.
    CREATE TABLE telegram_members (
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        chat_id     INTEGER NOT NULL,
        telegram_id INTEGER NOT NULL,
        user_id     INTEGER NOT NULL,
        joined_ms   INTEGER NOT NULL,
        removed_ms  INTEGER,
        PRIMARY KEY (tenant_id, chat_id, telegram_id)
    );
    "#,
    // 7: shared chart markup (see charts.rs). The same shape as the
    // SurrealDB chart, markup, follows and copies tables.
    r#"
    -- The brand owner's switches (SurrealDB brand.switches). Off until set.
    ALTER TABLE tenants ADD COLUMN providers_can_share INTEGER NOT NULL DEFAULT 0 CHECK (providers_can_share IN (0, 1));
    ALTER TABLE tenants ADD COLUMN members_can_share INTEGER NOT NULL DEFAULT 0 CHECK (members_can_share IN (0, 1));
    ALTER TABLE tenants ADD COLUMN live_streaming INTEGER NOT NULL DEFAULT 0 CHECK (live_streaming IN (0, 1));
    ALTER TABLE tenants ADD COLUMN copy_markup INTEGER NOT NULL DEFAULT 0 CHECK (copy_markup IN (0, 1));
    -- A provider (SurrealDB user.role = 'provider'): staff make a member one.
    ALTER TABLE users ADD COLUMN provider INTEGER NOT NULL DEFAULT 0 CHECK (provider IN (0, 1));
    CREATE TABLE follows (
        follower_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        provider_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_ms  INTEGER NOT NULL,
        PRIMARY KEY (follower_id, provider_id),
        CHECK (follower_id <> provider_id)
    );
    CREATE INDEX follows_provider ON follows(provider_id);
    CREATE TRIGGER follows_one_brand BEFORE INSERT ON follows
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.follower_id) IS NOT (SELECT tenant_id FROM users WHERE id = NEW.provider_id)
    BEGIN SELECT RAISE(ABORT, 'a follow never crosses brands'); END;
    CREATE TABLE charts (
        id          INTEGER PRIMARY KEY,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        owner_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        symbol      TEXT NOT NULL CHECK (length(symbol) BETWEEN 1 AND 20),
        timeframe   TEXT NOT NULL DEFAULT 'H1',
        visibility  TEXT NOT NULL DEFAULT 'followers' CHECK (visibility IN ('brand','followers','private')),
        live        INTEGER NOT NULL DEFAULT 0 CHECK (live IN (0, 1)),
        -- Up by one on every change to the chart or its markup.
        version     INTEGER NOT NULL DEFAULT 1,
        created_ms  INTEGER NOT NULL,
        updated_ms  INTEGER NOT NULL
    );
    CREATE INDEX charts_owner ON charts(owner_id, symbol);
    CREATE INDEX charts_tenant ON charts(tenant_id);
    CREATE TRIGGER charts_owner_in_tenant BEFORE INSERT ON charts
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.owner_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a chart belongs to its owner''s brand'); END;
    -- One drawing. Only markup: never a position, order or P&L.
    CREATE TABLE markup (
        chart_id    INTEGER NOT NULL REFERENCES charts(id) ON DELETE CASCADE,
        -- The drawing's id as the phone made it; unique within its chart.
        id          TEXT NOT NULL,
        kind        TEXT NOT NULL CHECK (kind IN ('level','zone','trend','label','alert')),
        geometry    TEXT NOT NULL DEFAULT '{}',
        text        TEXT NOT NULL DEFAULT '',
        colour      TEXT,
        estimated   INTEGER NOT NULL DEFAULT 0 CHECK (estimated IN (0, 1)),
        created_ms  INTEGER NOT NULL,
        updated_ms  INTEGER NOT NULL,
        PRIMARY KEY (chart_id, id)
    );
    -- A member mirroring someone's chart onto their own.
    CREATE TABLE chart_copies (
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        chart_id    INTEGER NOT NULL REFERENCES charts(id) ON DELETE CASCADE,
        created_ms  INTEGER NOT NULL,
        PRIMARY KEY (user_id, chart_id)
    );
    CREATE INDEX chart_copies_chart ON chart_copies(chart_id);
    "#,
    // 8: TradingView snapshots on signals (snapshot.rs): the brand switch,
    // each snapshot fetched once, and which events carry which snapshot.
    r#"
    ALTER TABLE tenants ADD COLUMN tradingview_snapshots INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE snapshots (
        id           TEXT PRIMARY KEY,
        state        TEXT NOT NULL CHECK (state IN ('ready','failed')),
        content_type TEXT NOT NULL DEFAULT '',
        bytes        BLOB,
        size         INTEGER NOT NULL DEFAULT 0 CHECK (size <= 5242880),
        error        TEXT NOT NULL DEFAULT '',
        fetched_ms   INTEGER NOT NULL
    );
    CREATE TABLE event_snapshots (
        event_id    INTEGER PRIMARY KEY,
        snapshot_id TEXT NOT NULL,
        -- Its image went out (with the event, or as a signal_image update).
        notified    INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX event_snapshots_snapshot ON event_snapshots(snapshot_id, notified);
    "#,
    // 9: chart scripts (see scripts.rs). The same shape as the SurrealDB
    // script, script_version and installs tables (surreal/003_scripts.surql).
    r#"
    -- Later: public scripts published beyond the brand. Only the flag for now.
    ALTER TABLE tenants ADD COLUMN public_scripts INTEGER NOT NULL DEFAULT 0 CHECK (public_scripts IN (0, 1));
    CREATE TABLE scripts (
        id             INTEGER PRIMARY KEY,
        tenant_id      TEXT NOT NULL REFERENCES tenants(id),
        owner_id       INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
        description    TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 500),
        visibility     TEXT NOT NULL DEFAULT 'private' CHECK (visibility IN ('private','followers','brand','public')),
        -- The latest source's version; up by one on every source change.
        version        INTEGER NOT NULL DEFAULT 1,
        -- Copied from this script, at this version. Kept (as null) when the original goes.
        forked_from    INTEGER REFERENCES scripts(id) ON DELETE SET NULL,
        forked_version INTEGER,
        created_ms     INTEGER NOT NULL,
        updated_ms     INTEGER NOT NULL,
        UNIQUE (owner_id, name)
    );
    CREATE INDEX scripts_tenant ON scripts(tenant_id, visibility);
    CREATE INDEX scripts_forked_from ON scripts(forked_from);
    CREATE TRIGGER scripts_owner_in_tenant BEFORE INSERT ON scripts
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.owner_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a script belongs to its owner''s brand'); END;
    CREATE TRIGGER scripts_fork_in_tenant BEFORE INSERT ON scripts
    WHEN NEW.forked_from IS NOT NULL AND (SELECT tenant_id FROM scripts WHERE id = NEW.forked_from) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a copy never crosses brands'); END;
    -- Every version of a script's source (the latest 50 are kept).
    CREATE TABLE script_versions (
        script_id  INTEGER NOT NULL REFERENCES scripts(id) ON DELETE CASCADE,
        version    INTEGER NOT NULL,
        source     TEXT NOT NULL CHECK (length(CAST(source AS BLOB)) <= 65536),
        created_ms INTEGER NOT NULL,
        PRIMARY KEY (script_id, version)
    );
    -- A script on a member's charts, with their input values.
    CREATE TABLE script_installs (
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        script_id  INTEGER NOT NULL REFERENCES scripts(id) ON DELETE CASCADE,
        inputs     TEXT NOT NULL DEFAULT '{}',
        created_ms INTEGER NOT NULL,
        updated_ms INTEGER NOT NULL,
        PRIMARY KEY (user_id, script_id)
    );
    CREATE INDEX script_installs_script ON script_installs(script_id);
    CREATE TRIGGER script_installs_one_brand BEFORE INSERT ON script_installs
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT (SELECT tenant_id FROM scripts WHERE id = NEW.script_id)
    BEGIN SELECT RAISE(ABORT, 'an install never crosses brands'); END;
    "#,
    // 10: a push device belongs to the session (refresh family) that
    // registered it, and is woken only while that session is signed in.
    // Signing out, "sign out other devices" and a reused token delete it.
    // Rows from before had no session; which one registered them is unknown,
    // so they are dropped rather than woken for someone who may have signed
    // out. A signed-in app registers again (Android when its stream starts,
    // iOS on launch) and is bound to its session then.
    r#"
    ALTER TABLE devices ADD COLUMN family TEXT;
    CREATE INDEX devices_family ON devices(family);
    DELETE FROM devices WHERE family IS NULL;
    "#,
    // 11: the trade journal (journal.rs). Private to its member: no staff
    // route reads it, the audit log never holds its content, and it is not
    // copied to SurrealDB.
    r#"
    ALTER TABLE tenants ADD COLUMN journal INTEGER NOT NULL DEFAULT 0 CHECK (journal IN (0, 1));
    -- A trade from the member's phone (source 'trade', one per account and
    -- ticket) or one they logged by hand (source 'manual').
    CREATE TABLE journal_entries (
        id             INTEGER PRIMARY KEY,
        tenant_id      TEXT NOT NULL REFERENCES tenants(id),
        user_id        INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        source         TEXT NOT NULL CHECK (source IN ('trade','manual')),
        -- The MT5 account number, and the ticket on it.
        account        INTEGER CHECK (account IS NULL OR account > 0),
        ticket         INTEGER CHECK (ticket IS NULL OR ticket > 0),
        symbol         TEXT NOT NULL CHECK (length(symbol) BETWEEN 1 AND 20),
        side           TEXT NOT NULL CHECK (side IN ('buy','sell')),
        lots           REAL NOT NULL DEFAULT 0,
        open_price     REAL,
        close_price    REAL,
        stop_loss      REAL,
        take_profit    REAL,
        opened_ms      INTEGER NOT NULL,
        closed_ms      INTEGER,
        -- Net, in the account's currency (commission and swap included).
        profit         REAL,
        comment        TEXT NOT NULL DEFAULT '',
        -- Where the trade came from: a channel, auto-trading, by hand.
        origin         TEXT NOT NULL DEFAULT '',
        -- What the member writes; a sync never changes these.
        setup          TEXT NOT NULL DEFAULT '',
        result         TEXT NOT NULL DEFAULT '' CHECK (result IN ('','win','loss','breakeven')),
        mindset_before INTEGER CHECK (mindset_before IS NULL OR mindset_before BETWEEN 1 AND 5),
        mindset_after  INTEGER CHECK (mindset_after IS NULL OR mindset_after BETWEEN 1 AND 5),
        emotions       TEXT NOT NULL DEFAULT '[]',
        notes          TEXT NOT NULL DEFAULT '',
        tags           TEXT NOT NULL DEFAULT '[]',
        created_ms     INTEGER NOT NULL,
        updated_ms     INTEGER NOT NULL,
        CHECK (source = 'manual' OR (account IS NOT NULL AND ticket IS NOT NULL))
    );
    CREATE UNIQUE INDEX journal_trade ON journal_entries(user_id, account, ticket) WHERE ticket IS NOT NULL;
    CREATE INDEX journal_user ON journal_entries(user_id, opened_ms);
    CREATE TRIGGER journal_in_tenant BEFORE INSERT ON journal_entries
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a journal belongs to its member''s brand'); END;
    -- Screenshots on an entry: the owner's alone.
    CREATE TABLE journal_images (
        id           INTEGER PRIMARY KEY,
        entry_id     INTEGER NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
        user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        content_type TEXT NOT NULL,
        bytes        BLOB NOT NULL,
        size         INTEGER NOT NULL CHECK (size <= 2097152),
        created_ms   INTEGER NOT NULL
    );
    CREATE INDEX journal_images_entry ON journal_images(entry_id);
    -- The balance each MT5 account started from, as the member sets it.
    CREATE TABLE journal_accounts (
        user_id          INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        account          INTEGER NOT NULL CHECK (account > 0),
        starting_balance REAL NOT NULL,
        currency         TEXT NOT NULL DEFAULT '',
        updated_ms       INTEGER NOT NULL,
        PRIMARY KEY (user_id, account)
    );
    -- A member letting one other member of their brand read their journal.
    CREATE TABLE journal_shares (
        owner_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        viewer_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_ms INTEGER NOT NULL,
        PRIMARY KEY (owner_id, viewer_id),
        CHECK (owner_id <> viewer_id)
    );
    CREATE INDEX journal_shares_viewer ON journal_shares(viewer_id);
    CREATE TRIGGER journal_shares_one_brand BEFORE INSERT ON journal_shares
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.owner_id) IS NOT (SELECT tenant_id FROM users WHERE id = NEW.viewer_id)
    BEGIN SELECT RAISE(ABORT, 'a share never crosses brands'); END;
    "#,
    // 12: weekly live calls (live.rs): the schedule, who wants reminders,
    // and which reminders went out.
    r#"
    ALTER TABLE tenants ADD COLUMN live_calls INTEGER NOT NULL DEFAULT 0 CHECK (live_calls IN (0, 1));
    CREATE TABLE live_sessions (
        id            INTEGER PRIMARY KEY,
        tenant_id     TEXT NOT NULL REFERENCES tenants(id),
        educator_id   INTEGER REFERENCES users(id) ON DELETE SET NULL,
        title         TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
        description   TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 2000),
        starts_ms     INTEGER NOT NULL,
        duration_min  INTEGER NOT NULL CHECK (duration_min BETWEEN 1 AND 720),
        -- Shown only to members entitled to the call; never copied to SurrealDB.
        join_url      TEXT NOT NULL DEFAULT '',
        recording_url TEXT NOT NULL DEFAULT '',
        members_only  INTEGER NOT NULL DEFAULT 0 CHECK (members_only IN (0, 1)),
        status        TEXT NOT NULL DEFAULT 'scheduled' CHECK (status IN ('scheduled','cancelled')),
        created_by    INTEGER,
        created_ms    INTEGER NOT NULL,
        updated_ms    INTEGER NOT NULL
    );
    CREATE INDEX live_sessions_tenant ON live_sessions(tenant_id, starts_ms);
    CREATE TRIGGER live_sessions_educator_insert BEFORE INSERT ON live_sessions
    WHEN NEW.educator_id IS NOT NULL AND (SELECT tenant_id FROM users WHERE id = NEW.educator_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'an educator belongs to the call''s brand'); END;
    CREATE TRIGGER live_sessions_educator_update BEFORE UPDATE OF educator_id ON live_sessions
    WHEN NEW.educator_id IS NOT NULL AND (SELECT tenant_id FROM users WHERE id = NEW.educator_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'an educator belongs to the call''s brand'); END;
    -- "Alerts on": the member is reminded before every call they may join.
    CREATE TABLE live_alerts (
        user_id    INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        created_ms INTEGER NOT NULL
    );
    -- A reminder sent, once per call, start time and lead: a moved call reminds again.
    CREATE TABLE live_reminders (
        session_id INTEGER NOT NULL REFERENCES live_sessions(id) ON DELETE CASCADE,
        starts_ms  INTEGER NOT NULL,
        lead_min   INTEGER NOT NULL,
        sent_ms    INTEGER NOT NULL,
        PRIMARY KEY (session_id, starts_ms, lead_min)
    );
    "#,
    // 13: physical hubs (venues) and events at them, with RSVP (meetups.rs).
    // Not `events`: that table holds signals.
    r#"
    ALTER TABLE tenants ADD COLUMN hubs_and_events INTEGER NOT NULL DEFAULT 0 CHECK (hubs_and_events IN (0, 1));
    CREATE TABLE venues (
        id           INTEGER PRIMARY KEY,
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        name         TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
        city         TEXT NOT NULL DEFAULT '' CHECK (length(city) <= 80),
        address      TEXT NOT NULL DEFAULT '' CHECK (length(address) <= 300),
        description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 2000),
        members_only INTEGER NOT NULL DEFAULT 0 CHECK (members_only IN (0, 1)),
        created_ms   INTEGER NOT NULL,
        updated_ms   INTEGER NOT NULL
    );
    CREATE INDEX venues_tenant ON venues(tenant_id);
    CREATE TABLE meetups (
        id           INTEGER PRIMARY KEY,
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        venue_id     INTEGER REFERENCES venues(id) ON DELETE SET NULL,
        title        TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
        description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 4000),
        location     TEXT NOT NULL DEFAULT '' CHECK (length(location) <= 300),
        starts_ms    INTEGER NOT NULL,
        ends_ms      INTEGER NOT NULL,
        capacity     INTEGER CHECK (capacity IS NULL OR capacity > 0),
        members_only INTEGER NOT NULL DEFAULT 0 CHECK (members_only IN (0, 1)),
        status       TEXT NOT NULL DEFAULT 'scheduled' CHECK (status IN ('scheduled','cancelled')),
        created_by   INTEGER,
        created_ms   INTEGER NOT NULL,
        updated_ms   INTEGER NOT NULL,
        CHECK (ends_ms > starts_ms)
    );
    CREATE INDEX meetups_tenant ON meetups(tenant_id, starts_ms);
    CREATE TRIGGER meetups_venue_insert BEFORE INSERT ON meetups
    WHEN NEW.venue_id IS NOT NULL AND (SELECT tenant_id FROM venues WHERE id = NEW.venue_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a hub belongs to the event''s brand'); END;
    CREATE TRIGGER meetups_venue_update BEFORE UPDATE OF venue_id ON meetups
    WHEN NEW.venue_id IS NOT NULL AND (SELECT tenant_id FROM venues WHERE id = NEW.venue_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a hub belongs to the event''s brand'); END;
    CREATE TABLE meetup_rsvps (
        meetup_id  INTEGER NOT NULL REFERENCES meetups(id) ON DELETE CASCADE,
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_ms INTEGER NOT NULL,
        PRIMARY KEY (meetup_id, user_id)
    );
    CREATE INDEX meetup_rsvps_user ON meetup_rsvps(user_id);
    CREATE TRIGGER meetup_rsvps_one_brand BEFORE INSERT ON meetup_rsvps
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT (SELECT tenant_id FROM meetups WHERE id = NEW.meetup_id)
    BEGIN SELECT RAISE(ABORT, 'an RSVP never crosses brands'); END;
    "#,
    // 14: trader profiles (traders.rs): what "Meet the traders" shows of a
    // provider, and their learning path.
    r#"
    ALTER TABLE tenants ADD COLUMN trader_profiles INTEGER NOT NULL DEFAULT 0 CHECK (trader_profiles IN (0, 1));
    CREATE TABLE trader_profiles (
        user_id        INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        tenant_id      TEXT NOT NULL REFERENCES tenants(id),
        headline       TEXT NOT NULL DEFAULT '' CHECK (length(headline) <= 120),
        bio            TEXT NOT NULL DEFAULT '' CHECK (length(bio) <= 4000),
        specialities   TEXT NOT NULL DEFAULT '[]',
        learning_notes TEXT NOT NULL DEFAULT '' CHECK (length(learning_notes) <= 8000),
        avatar_type    TEXT,
        avatar         BLOB,
        updated_ms     INTEGER NOT NULL
    );
    CREATE TRIGGER trader_profiles_in_tenant BEFORE INSERT ON trader_profiles
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a profile belongs to its trader''s brand'); END;
    -- The trader's learning path, in order.
    CREATE TABLE trader_path (
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        position   INTEGER NOT NULL CHECK (position >= 0),
        kind       TEXT NOT NULL CHECK (kind IN ('course','lesson','link','note')),
        title      TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
        url        TEXT NOT NULL DEFAULT '',
        course_id  TEXT NOT NULL DEFAULT '',
        note       TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 1000),
        PRIMARY KEY (user_id, position)
    );
    "#,
    // 15: Academy import identities and ordered content, before endpoint migration.
    include_str!("academy_schema.sql"),
    // 16: preserve block-level assessments and video references.
    include_str!("academy_links_schema.sql"),
    // 17: retain profile review versions across deletion and recreation.
    r#"
    CREATE TABLE native_profile_clock (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        updated_ms INTEGER NOT NULL CHECK (updated_ms >= 0)
    );
    INSERT INTO native_profile_clock (id, updated_ms)
        SELECT 1, MAX(0, COALESCE(MAX(updated_ms), 0)) FROM native_profiles;
    "#,
    // 18: retain Telegram reviews after the bot is cleared and recreated.
    r#"
    CREATE TABLE telegram_bot_versions (
        tenant_id TEXT PRIMARY KEY REFERENCES tenants(id),
        version INTEGER NOT NULL CHECK (version > 0)
    );
    INSERT INTO telegram_bot_versions (tenant_id, version)
        SELECT tenant_id, MAX(1, updated_ms) FROM telegram_bots;
    "#,
    // 19: complete, tenant-bound Academy learner evidence.
    include_str!("academy_learner_schema.sql"),
    // 20: live member progress, separate from immutable migration evidence.
    include_str!("academy_progress_schema.sql"),
    // 21: explicitly approved, immutable safeguarding instrument versions.
    include_str!("academy_instrument_schema.sql"),
    // 22: server-bound presentations and immutable live grading evidence.
    include_str!("academy_attempt_schema.sql"),
    include_str!("academy_review_schema.sql"),
    include_str!("academy_chart_schema.sql"),
    include_str!("academy_cms_schema.sql"),
    include_str!("academy_cms_aggregate_schema.sql"),
    include_str!("academy_cms_block_links_schema.sql"),
    include_str!("academy_upload_schema.sql"),
    // 29: the Academy behind a brand switch, members' saved lessons, and the
    // deals behind a journal trade (for trade replay).
    r#"
    -- On for a brand that already runs the Academy (it has a course, or a
    -- member has started learning), so nobody loses their path on upgrade.
    -- Off for every other brand, like every other switch.
    ALTER TABLE tenants ADD COLUMN academy INTEGER NOT NULL DEFAULT 0 CHECK (academy IN (0, 1));
    UPDATE tenants SET academy = 1
     WHERE EXISTS (SELECT 1 FROM academy_records r WHERE r.tenant_id = tenants.id AND r.kind = 'course')
        OR EXISTS (SELECT 1 FROM academy_learners l WHERE l.tenant_id = tenants.id);
    -- A lesson a member set aside. No foreign key on the lesson: content is
    -- re-imported and re-authored, and a list read skips what is gone.
    CREATE TABLE academy_saved_lessons (
        tenant_id TEXT NOT NULL REFERENCES tenants(id),
        user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        lesson_id TEXT NOT NULL CHECK (length(lesson_id) BETWEEN 1 AND 512),
        saved_ms  INTEGER NOT NULL CHECK (saved_ms >= 0),
        PRIMARY KEY (tenant_id, user_id, lesson_id)
    );
    CREATE INDEX academy_saved_user ON academy_saved_lessons(user_id, saved_ms);
    CREATE TRIGGER academy_saved_in_tenant BEFORE INSERT ON academy_saved_lessons
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a saved lesson belongs to its member''s brand'); END;
    -- Each deal of a synced trade (JSON: [{time_ms, volume, price, type, comment}])
    -- and the comment on the order that opened it.
    ALTER TABLE journal_entries ADD COLUMN deals TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(deals) AND json_type(deals) = 'array');
    ALTER TABLE journal_entries ADD COLUMN open_comment TEXT NOT NULL DEFAULT '';
    "#,
    // 30: the brand's trailing-stop policy per channel (`channels.trailing`).
    // Allowed unless the brand turns it off; phones refuse to trail
    // positions from a channel where it is off.
    r#"
    ALTER TABLE tenant_channels ADD COLUMN trailing_allowed INTEGER NOT NULL DEFAULT 1 CHECK (trailing_allowed IN (0, 1));
    "#,
    // 31: order flow behind two brand switches (orderflow.rs), off for every brand.
    r#"
    ALTER TABLE tenants ADD COLUMN orderflow INTEGER NOT NULL DEFAULT 0 CHECK (orderflow IN (0, 1));
    ALTER TABLE tenants ADD COLUMN orderflow_gold_hub INTEGER NOT NULL DEFAULT 0 CHECK (orderflow_gold_hub IN (0, 1));
    -- Each member's answers to the non-professional questions (orderflow/licence.rs).
    CREATE TABLE orderflow_certifications (
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        status       TEXT NOT NULL CHECK (status IN ('non_professional', 'professional')),
        version      INTEGER NOT NULL,
        answers      TEXT NOT NULL CHECK (json_valid(answers)),
        certified_ms INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, user_id)
    );
    -- Who received brand-licensed data in which month, for the brand's report.
    CREATE TABLE orderflow_usage (
        tenant_id TEXT NOT NULL REFERENCES tenants(id),
        user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        month     TEXT NOT NULL CHECK (length(month) = 7),
        product   TEXT NOT NULL,
        first_ms  INTEGER NOT NULL,
        last_ms   INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, user_id, month, product)
    );
    "#,
    // 32: event booking (meetups.rs): in person or online, a booking cut-off,
    // weekly or monthly series, a waiting list in arrival order, check-in,
    // reminders to the booked, and each member's private calendar feed (ics.rs).
    r#"
    ALTER TABLE meetups ADD COLUMN kind TEXT NOT NULL DEFAULT 'in_person' CHECK (kind IN ('in_person', 'online'));
    -- Shown only to booked members and staff; never mirrored.
    ALTER TABLE meetups ADD COLUMN join_url TEXT NOT NULL DEFAULT '' CHECK (length(join_url) <= 500);
    -- Bookings close this many minutes before the start; NULL: until it ends.
    ALTER TABLE meetups ADD COLUMN cutoff_min INTEGER CHECK (cutoff_min IS NULL OR cutoff_min BETWEEN 0 AND 525600);
    -- The first occurrence's id, on every occurrence of a series.
    ALTER TABLE meetups ADD COLUMN series_id INTEGER;
    ALTER TABLE meetups ADD COLUMN repeat_every TEXT CHECK (repeat_every IS NULL OR repeat_every IN ('week', 'month'));
    CREATE INDEX meetups_series ON meetups(series_id) WHERE series_id IS NOT NULL;
    -- booked holds a place; waiting is in the queue, in `seq` order.
    ALTER TABLE meetup_rsvps ADD COLUMN state TEXT NOT NULL DEFAULT 'booked' CHECK (state IN ('booked', 'waiting'));
    ALTER TABLE meetup_rsvps ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE meetup_rsvps ADD COLUMN attended_ms INTEGER;
    CREATE INDEX meetup_rsvps_queue ON meetup_rsvps(meetup_id, state, seq);
    -- Never more booked than the capacity, whatever writes the row.
    CREATE TRIGGER meetup_rsvps_capacity_insert BEFORE INSERT ON meetup_rsvps
    WHEN NEW.state = 'booked' AND (SELECT capacity FROM meetups WHERE id = NEW.meetup_id) IS NOT NULL
      AND (SELECT COUNT(*) FROM meetup_rsvps WHERE meetup_id = NEW.meetup_id AND state = 'booked') >= (SELECT capacity FROM meetups WHERE id = NEW.meetup_id)
    BEGIN SELECT RAISE(ABORT, 'this event is full'); END;
    CREATE TRIGGER meetup_rsvps_capacity_update BEFORE UPDATE OF state ON meetup_rsvps
    WHEN NEW.state = 'booked' AND OLD.state <> 'booked' AND (SELECT capacity FROM meetups WHERE id = NEW.meetup_id) IS NOT NULL
      AND (SELECT COUNT(*) FROM meetup_rsvps WHERE meetup_id = NEW.meetup_id AND state = 'booked') >= (SELECT capacity FROM meetups WHERE id = NEW.meetup_id)
    BEGIN SELECT RAISE(ABORT, 'this event is full'); END;
    -- A reminder sent, once per event, start time and lead: a moved event reminds again.
    CREATE TABLE meetup_reminders (
        meetup_id  INTEGER NOT NULL REFERENCES meetups(id) ON DELETE CASCADE,
        starts_ms  INTEGER NOT NULL,
        lead_min   INTEGER NOT NULL,
        sent_ms    INTEGER NOT NULL,
        PRIMARY KEY (meetup_id, starts_ms, lead_min)
    );
    -- One private calendar link per member: only its SHA-256 is kept.
    CREATE TABLE calendar_feeds (
        user_id    INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        tenant_id  TEXT NOT NULL REFERENCES tenants(id),
        token_sha  TEXT NOT NULL UNIQUE,
        created_ms INTEGER NOT NULL,
        used_ms    INTEGER
    );
    "#,
    // 33: a brand-owned Academy: the reseller tree, shared and offered
    // courses, the risk gate switch and the brand's learning path order.
    include_str!("academy_sharing_schema.sql"),
    // 34: each member's price alerts (price_alerts.rs; surreal/009_price_alerts.surql),
    // and who told the member of each firing, so one move notifies once.
    r#"
    CREATE TABLE price_alerts (
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        id         TEXT NOT NULL CHECK (length(id) BETWEEN 1 AND 128),
        tenant_id  TEXT NOT NULL REFERENCES tenants(id),
        -- The broker's spelling where it was made, and the market it is on.
        symbol     TEXT NOT NULL,
        market     TEXT NOT NULL,
        -- The shared rule (talyon_core::alert_rules::AlertRule) as JSON.
        rule       TEXT NOT NULL CHECK (json_valid(rule)),
        version    INTEGER NOT NULL CHECK (version >= 1),
        created_ms INTEGER NOT NULL,
        updated_ms INTEGER NOT NULL,
        PRIMARY KEY (user_id, id)
    );
    CREATE INDEX price_alerts_market ON price_alerts(market);
    CREATE TRIGGER price_alerts_brand BEFORE INSERT ON price_alerts
    WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT NEW.tenant_id
    BEGIN SELECT RAISE(ABORT, 'a price alert belongs to its member''s brand'); END;
    CREATE TABLE price_alert_triggers (
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        -- The claimant's id for this firing: a retried claim is the same claim.
        trigger_id TEXT NOT NULL,
        alert_id   TEXT NOT NULL,
        version    INTEGER NOT NULL,
        -- When the claimant saw it (its own clock) and when the hub decided.
        at_ms      INTEGER NOT NULL,
        claimed_ms INTEGER NOT NULL,
        price      REAL,
        source     TEXT NOT NULL CHECK (source IN ('device', 'hub')),
        notified   INTEGER NOT NULL CHECK (notified IN (0, 1)),
        PRIMARY KEY (user_id, trigger_id)
    );
    CREATE INDEX price_alert_triggers_alert ON price_alert_triggers(user_id, alert_id, version, claimed_ms);
    "#,
    // 35: UK GDPR erasure (privacy.rs). An erased user's row stays, anonymised,
    // so receipts that name staff by id hold and the id is never reused.
    r#"
    ALTER TABLE users ADD COLUMN erased_ms INTEGER;
    "#,
    // 36: a one-time password handed over by staff must be replaced at the
    // first sign-in (`must_change_password`); the hub refuses everything but
    // choosing a new one until it is.
    r#"
    ALTER TABLE users ADD COLUMN must_change_password INTEGER NOT NULL DEFAULT 0 CHECK (must_change_password IN (0, 1));
    "#,
    // 37: a forum group's topics are channels of their own (gd-core
    // `signals::topics`): `topic` is the topic's title as Telegram gives it.
    // `removed_ms`: removed by the platform, kept with its history but listed
    // nowhere, and not brought back by posting again.
    r#"
    ALTER TABLE channels ADD COLUMN topic TEXT NOT NULL DEFAULT '';
    ALTER TABLE channels ADD COLUMN removed_ms INTEGER NOT NULL DEFAULT 0;
    "#,
    // 38: what a member's phone saw (device_logs.rs): engine warnings, order
    // results and refusals, daily target changes, the link to the broker
    // going up and down, and an hourly account snapshot. Never a password or
    // a token. `event_id` is the phone's own id for the row, so a batch sent
    // twice is stored once. Kept 30 days.
    r#"
    CREATE TABLE device_logs (
        id           INTEGER PRIMARY KEY,
        tenant_id    TEXT NOT NULL,
        user_id      INTEGER NOT NULL,
        event_id     TEXT NOT NULL,
        device_id    TEXT NOT NULL DEFAULT '',
        device_model TEXT NOT NULL DEFAULT '',
        app_version  TEXT NOT NULL DEFAULT '',
        account      INTEGER NOT NULL DEFAULT 0,
        currency     TEXT NOT NULL DEFAULT '',
        at_ms        INTEGER NOT NULL,
        level        TEXT NOT NULL,
        kind         TEXT NOT NULL,
        message      TEXT NOT NULL DEFAULT '',
        detail       TEXT NOT NULL DEFAULT '{}',
        received_ms  INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX device_logs_event ON device_logs(user_id, event_id);
    CREATE INDEX device_logs_user_at ON device_logs(user_id, at_ms);
    CREATE INDEX device_logs_received ON device_logs(received_ms);
    "#,
    // 39: Pine Script marketplace metadata, ratings/boosts, and paid/trial entitlements.
    r#"
    ALTER TABLE scripts ADD COLUMN language TEXT NOT NULL DEFAULT 'rhai';
    ALTER TABLE scripts ADD COLUMN kind TEXT NOT NULL DEFAULT 'indicator';
    ALTER TABLE scripts ADD COLUMN access_tier TEXT NOT NULL DEFAULT 'open';
    ALTER TABLE scripts ADD COLUMN price_cents INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE scripts ADD COLUMN trial_days INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE scripts ADD COLUMN category TEXT NOT NULL DEFAULT 'General';
    ALTER TABLE scripts ADD COLUMN tags TEXT NOT NULL DEFAULT '';
    ALTER TABLE scripts ADD COLUMN verified_backtest TEXT NOT NULL DEFAULT '';
    CREATE TABLE script_boosts (
        script_id  INTEGER NOT NULL REFERENCES scripts(id) ON DELETE CASCADE,
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        rating     INTEGER NOT NULL DEFAULT 5 CHECK (rating BETWEEN 1 AND 5),
        review     TEXT NOT NULL DEFAULT '',
        created_ms INTEGER NOT NULL,
        updated_ms INTEGER NOT NULL,
        PRIMARY KEY (script_id, user_id)
    );
    CREATE INDEX script_boosts_script ON script_boosts(script_id);
    CREATE TABLE script_entitlements (
        script_id  INTEGER NOT NULL REFERENCES scripts(id) ON DELETE CASCADE,
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        kind       TEXT NOT NULL DEFAULT 'paid' CHECK (kind IN ('paid', 'trial', 'invite')),
        expires_ms INTEGER NOT NULL DEFAULT 0,
        created_ms INTEGER NOT NULL,
        PRIMARY KEY (script_id, user_id)
    );
    "#,
    // 40: which device trades an MT5 account (account_lease.rs). One row per
    // brand, login and server: the device that armed, renewed while it stays
    // armed and free again when it is not. The login number and the server
    // only, never a password.
    r#"
    CREATE TABLE account_leases (
        tenant_id   TEXT NOT NULL,
        login       INTEGER NOT NULL,
        server      TEXT NOT NULL,
        user_id     INTEGER NOT NULL,
        device_id   TEXT NOT NULL,
        device_name TEXT NOT NULL DEFAULT '',
        taken_ms    INTEGER NOT NULL,
        expires_ms  INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, login, server)
    );
    CREATE INDEX account_leases_user ON account_leases(user_id);
    "#,
    // 41: each Telegram channel's pinned posts (pins.rs), as the watcher last
    // sent them. `parent_id` is the Telegram channel, `channel_key` the hub
    // channel the post belongs to: a forum topic's own id, or the parent for
    // a post pinned for the whole group.
    r#"
    CREATE TABLE channel_pins (
        parent_id   INTEGER NOT NULL,
        message_id  INTEGER NOT NULL,
        channel_key INTEGER NOT NULL,
        text        TEXT NOT NULL,
        at_ms       INTEGER NOT NULL,
        seen_ms     INTEGER NOT NULL,
        PRIMARY KEY (parent_id, message_id)
    );
    "#,
    // 42: per-account 2-way synced trading configuration (account_config.rs).
    // Strictly keyed to one mt5_accounts row; never stores broker passwords or
    // AI API keys (stripped before saving).
    r#"
    CREATE TABLE account_configs (
        account_id    INTEGER PRIMARY KEY REFERENCES mt5_accounts(id) ON DELETE CASCADE,
        tenant_id     TEXT NOT NULL REFERENCES tenants(id),
        user_id       INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        version       INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
        updated_ms    INTEGER NOT NULL,
        updated_by    TEXT NOT NULL DEFAULT 'client' CHECK (updated_by IN ('client', 'admin', 'cli', 'web')),
        updated_actor INTEGER,
        note          TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 400),
        settings_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(settings_json)),
        rulebook_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(rulebook_json))
    );
    CREATE INDEX account_configs_user ON account_configs(user_id);
    CREATE INDEX account_configs_tenant ON account_configs(tenant_id);
    "#,
    // 43: per-user 2-way synced chart workspaces (drawings, indicator templates,
    // saved layouts and watchlists).
    r#"
    CREATE TABLE chart_workspaces (
        user_id        INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        tenant_id      TEXT NOT NULL REFERENCES tenants(id),
        version        INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
        updated_ms     INTEGER NOT NULL,
        workspace_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(workspace_json))
    );
    CREATE INDEX chart_workspaces_tenant ON chart_workspaces(tenant_id);
    "#,
    // 44: user opt-in/out for anonymised platform performance statistics +
    // brand-scoped shareable chart view snapshots (`/chart?view=<slug>`).
    r#"
    ALTER TABLE users ADD COLUMN share_anonymized_stats INTEGER NOT NULL DEFAULT 1 CHECK (share_anonymized_stats IN (0, 1));
    CREATE TABLE shared_chart_views (
        slug          TEXT PRIMARY KEY,
        tenant_id     TEXT NOT NULL REFERENCES tenants(id),
        owner_user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        owner_name    TEXT NOT NULL DEFAULT '',
        title         TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
        view_json     TEXT NOT NULL CHECK (json_valid(view_json)),
        created_ms    INTEGER NOT NULL
    );
    CREATE INDEX shared_chart_views_tenant ON shared_chart_views(tenant_id, created_ms);
    "#,
    // 45: unified cross-platform Training states (Step 0 Risk Gate, progress, quizzes,
    // interactive drills, certificates) and per-brand Staff Training CMS courses.
    r#"
    CREATE TABLE training_states (
        user_id         INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        tenant_id       TEXT NOT NULL REFERENCES tenants(id),
        risk_status     TEXT NOT NULL DEFAULT 'not_started' CHECK (risk_status IN ('not_started','hold','cleared')),
        risk_reasons    TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(risk_reasons)),
        risk_updated_ms INTEGER NOT NULL DEFAULT 0,
        completed_json  TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(completed_json)),
        quizzes_json    TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(quizzes_json)),
        drills_json     TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(drills_json)),
        certs_json      TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(certs_json)),
        streak_days     INTEGER NOT NULL DEFAULT 0,
        last_active_day TEXT NOT NULL DEFAULT '',
        updated_ms      INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX training_states_tenant ON training_states(tenant_id, risk_status);

    CREATE TABLE training_cms_courses (
        id           TEXT NOT NULL,
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        title        TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 140),
        summary      TEXT NOT NULL DEFAULT '',
        sort_order   INTEGER NOT NULL DEFAULT 20,
        published    INTEGER NOT NULL DEFAULT 1 CHECK (published IN (0, 1)),
        payload_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(payload_json)),
        updated_by   INTEGER,
        updated_ms   INTEGER NOT NULL,
        PRIMARY KEY (tenant_id, id)
    );
    "#,
    // 46: hub-backed multi-account paper practice accounts (decoupled from MT5 demo expiry).
    r#"
    CREATE TABLE paper_accounts (
        id                 INTEGER PRIMARY KEY AUTOINCREMENT,
        tenant_id          TEXT NOT NULL REFERENCES tenants(id),
        user_id            INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        name               TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
        currency           TEXT NOT NULL DEFAULT 'USD' CHECK (currency IN ('USD','GBP','EUR')),
        starting_balance   REAL NOT NULL CHECK (starting_balance > 0),
        balance            REAL NOT NULL,
        peak_equity        REAL NOT NULL,
        day_start_equity   REAL NOT NULL,
        day_key            TEXT NOT NULL DEFAULT '',
        leverage           INTEGER NOT NULL DEFAULT 100,
        daily_dd_limit_pct REAL NOT NULL DEFAULT 0.0,
        max_dd_limit_pct   REAL NOT NULL DEFAULT 0.0,
        profit_target_pct  REAL NOT NULL DEFAULT 0.0,
        status             TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','breached','passed')),
        created_ms         INTEGER NOT NULL,
        updated_ms         INTEGER NOT NULL
    );
    CREATE INDEX paper_accounts_user ON paper_accounts(tenant_id, user_id);

    CREATE TABLE paper_positions (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id  INTEGER NOT NULL REFERENCES paper_accounts(id) ON DELETE CASCADE,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        symbol      TEXT NOT NULL,
        side        TEXT NOT NULL CHECK (side IN ('buy','sell')),
        volume      REAL NOT NULL CHECK (volume > 0),
        entry_price REAL NOT NULL CHECK (entry_price > 0),
        sl          REAL NOT NULL DEFAULT 0.0,
        tp          REAL NOT NULL DEFAULT 0.0,
        opened_ms   INTEGER NOT NULL,
        comment     TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX paper_positions_account ON paper_positions(account_id);

    CREATE TABLE paper_trades (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id  INTEGER NOT NULL REFERENCES paper_accounts(id) ON DELETE CASCADE,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        symbol      TEXT NOT NULL,
        side        TEXT NOT NULL,
        volume      REAL NOT NULL,
        entry_price REAL NOT NULL,
        exit_price  REAL NOT NULL,
        sl          REAL NOT NULL DEFAULT 0.0,
        tp          REAL NOT NULL DEFAULT 0.0,
        pnl         REAL NOT NULL,
        r_multiple  REAL NOT NULL DEFAULT 0.0,
        reason      TEXT NOT NULL DEFAULT '',
        opened_ms   INTEGER NOT NULL,
        closed_ms   INTEGER NOT NULL
    );
    CREATE INDEX paper_trades_account ON paper_trades(account_id, closed_ms);
    "#,
    // 47: people asking for their own white-label brand (partners.rs). A
    // brand is made only when the platform's owner approves one.
    r#"
    CREATE TABLE partner_applications (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        brand         TEXT NOT NULL,
        contact       TEXT NOT NULL,
        email         TEXT NOT NULL,
        website       TEXT NOT NULL DEFAULT '',
        message       TEXT NOT NULL DEFAULT '',
        introduced_by TEXT NOT NULL DEFAULT '',
        plan          TEXT NOT NULL,
        billing       TEXT NOT NULL,
        terms         TEXT NOT NULL,
        status        TEXT NOT NULL,
        token_hash    TEXT NOT NULL,
        code_hash     TEXT NOT NULL,
        tries         INTEGER NOT NULL DEFAULT 0,
        tenant_id     TEXT,
        owner_user    INTEGER,
        address       TEXT,
        created_ms    INTEGER NOT NULL,
        decided_ms    INTEGER
    );
    CREATE INDEX partner_applications_token ON partner_applications(token_hash);
    CREATE INDEX partner_applications_address ON partner_applications(address);
    "#,
    // 48: partners who sell white-label brands, what brands paid, and the
    // commission those payments earned (affiliates.rs).
    r#"
    CREATE TABLE affiliates (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        code        TEXT NOT NULL UNIQUE,
        name        TEXT NOT NULL,
        email       TEXT NOT NULL,
        website     TEXT NOT NULL DEFAULT '',
        upline      INTEGER,
        status      TEXT NOT NULL,
        token_hash  TEXT NOT NULL,
        code_hash   TEXT NOT NULL,
        code_ms     INTEGER NOT NULL,
        tries       INTEGER NOT NULL DEFAULT 0,
        created_ms  INTEGER NOT NULL,
        decided_ms  INTEGER
    );
    CREATE INDEX affiliates_token ON affiliates(token_hash);
    CREATE INDEX affiliates_email ON affiliates(email);
    CREATE TABLE brand_payments (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        application INTEGER NOT NULL,
        reference   TEXT NOT NULL,
        amount      INTEGER NOT NULL,
        paid_ms     INTEGER NOT NULL,
        refunded_ms INTEGER,
        created_ms  INTEGER NOT NULL,
        UNIQUE (application, reference)
    );
    CREATE TABLE commissions (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        payment     INTEGER NOT NULL,
        affiliate   INTEGER NOT NULL,
        amount      INTEGER NOT NULL,
        at_ms       INTEGER NOT NULL,
        paid_ms     INTEGER
    );
    CREATE INDEX commissions_affiliate ON commissions(affiliate);
    "#,
    // 49: a member's access tokens for MCP tools (access_tokens.rs); the hash only.
    r#"
    CREATE TABLE access_tokens (
        id           INTEGER PRIMARY KEY AUTOINCREMENT,
        user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        token_hash   BLOB NOT NULL UNIQUE,
        name         TEXT NOT NULL,
        scopes       TEXT NOT NULL,
        created_ms   INTEGER NOT NULL,
        expires_ms   INTEGER NOT NULL,
        last_used_ms INTEGER
    );
    CREATE INDEX access_tokens_user ON access_tokens(user_id);
    "#,
    // 50: first-class custom CNAME domains for SaaS brands (domains.rs).
    r#"
    CREATE TABLE tenant_domains (
        host        TEXT PRIMARY KEY,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
        verified_ms INTEGER,
        created_ms  INTEGER NOT NULL,
        created_by  INTEGER
    );
    CREATE INDEX tenant_domains_tenant ON tenant_domains(tenant_id);
    "#,
    // 51: paper orders waiting for their price, and a paper account's own rules and settings.
    r#"
    CREATE TABLE paper_orders (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id  INTEGER NOT NULL REFERENCES paper_accounts(id) ON DELETE CASCADE,
        tenant_id   TEXT NOT NULL REFERENCES tenants(id),
        user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        symbol      TEXT NOT NULL,
        kind        TEXT NOT NULL CHECK (kind IN ('buy_limit','buy_stop','sell_limit','sell_stop')),
        volume      REAL NOT NULL CHECK (volume > 0),
        price       REAL NOT NULL CHECK (price > 0),
        sl          REAL NOT NULL DEFAULT 0.0,
        tp          REAL NOT NULL DEFAULT 0.0,
        created_ms  INTEGER NOT NULL,
        comment     TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX paper_orders_account ON paper_orders(account_id);
    -- What became of each order an app sent, so one sent again after a lost answer is not placed twice.
    CREATE TABLE paper_requests (
        account_id  INTEGER NOT NULL REFERENCES paper_accounts(id) ON DELETE CASCADE,
        request_id  TEXT NOT NULL,
        sent        TEXT NOT NULL,
        answer      TEXT NOT NULL,
        created_ms  INTEGER NOT NULL,
        PRIMARY KEY (account_id, request_id)
    );
    ALTER TABLE paper_accounts ADD COLUMN config_version INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE paper_accounts ADD COLUMN settings_json TEXT NOT NULL DEFAULT '{}';
    ALTER TABLE paper_accounts ADD COLUMN rulebook_json TEXT NOT NULL DEFAULT '[]';
    "#,
    // 52: what the AI desk called and how each call turned out (ai_record.rs). Nobody's: the
    // calls are the AI's own, so a row names no member.
    r#"
    CREATE TABLE ai_calls (
        symbol       TEXT NOT NULL,
        mode         TEXT NOT NULL CHECK (mode IN ('auto','scalp','swing')),
        side         TEXT NOT NULL CHECK (side IN ('buy','sell')),
        made_by      TEXT NOT NULL,
        rule         TEXT NOT NULL DEFAULT '',
        confidence   REAL NOT NULL,
        entry        REAL NOT NULL CHECK (entry > 0),
        stop         REAL NOT NULL CHECK (stop > 0),
        target       REAL NOT NULL CHECK (target > 0),
        feed         TEXT NOT NULL,
        scheduled    INTEGER NOT NULL,
        state        TEXT NOT NULL CHECK (state IN ('open','target','stop','time','unknown')),
        opened_ms    INTEGER NOT NULL,
        expires_ms   INTEGER NOT NULL,
        closed_ms    INTEGER,
        exit_price   REAL,
        r            REAL,
        PRIMARY KEY (opened_ms, symbol, mode, side, made_by)
    );
    CREATE INDEX ai_calls_state ON ai_calls(state);
    "#,
    // 53: the Google, Facebook or X account a member signs in with (social.rs).
    r#"
    CREATE TABLE social_identities (
        user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        tenant_id    TEXT NOT NULL REFERENCES tenants(id),
        provider     TEXT NOT NULL CHECK (provider IN ('google','facebook','x')),
        subject      TEXT NOT NULL,
        label        TEXT NOT NULL DEFAULT '',
        created_ms   INTEGER NOT NULL,
        last_used_ms INTEGER,
        PRIMARY KEY (user_id, provider)
    );
    CREATE UNIQUE INDEX social_identities_subject ON social_identities(provider, subject);
    "#,
];

/// The hub's SQLite file, migrated: `sqlite` mode, and SQLite's half of `dual`.
pub fn open_sqlite(path: &Path) -> rusqlite::Result<Connection> {
    prepare(Connection::open(path)?)
}

/// The hub's database in `sqlite` mode.
pub fn open(path: &Path) -> storage::Result<storage::Connection> {
    finish(storage::Connection::from_backend(storage::Backend::Sqlite(
        open_sqlite(path).map_err(storage::sqlite::error)?,
    )))
}

/// A fresh SQLite database in memory.
pub fn open_sqlite_in_memory() -> storage::Result<storage::Connection> {
    let c = prepare(Connection::open_in_memory().map_err(storage::sqlite::error)?)
        .map_err(storage::sqlite::error)?;
    finish(storage::Connection::from_backend(storage::Backend::Sqlite(
        c,
    )))
}

/// A fresh SurrealDB database in memory (the embedded engine).
pub fn open_surreal_in_memory() -> storage::Result<storage::Connection> {
    let s = storage::surreal::SurrealConn::open(&storage::surreal::Target::memory())?;
    finish(storage::Connection::from_backend(
        storage::Backend::Surreal(s),
    ))
}

/// A fresh database in memory, for tests, on the backend `GD_HUB_TEST_DB`
/// names: `sqlite` (the default), `surreal`, `dual`, or `dual-surreal-reads`.
/// The whole suite runs on each (see docs/HANDOVER.md).
pub fn open_in_memory() -> storage::Result<storage::Connection> {
    match std::env::var("GD_HUB_TEST_DB").unwrap_or_default().as_str() {
        "" | "sqlite" => open_sqlite_in_memory(),
        "surreal" => open_surreal_in_memory(),
        mode @ ("dual" | "dual-surreal-reads") => {
            let c = prepare(Connection::open_in_memory().map_err(storage::sqlite::error)?)
                .map_err(storage::sqlite::error)?;
            let s = storage::surreal::SurrealConn::open(&storage::surreal::Target::memory())?;
            let d =
                storage::dual::Dual::new(c, s, mode == "dual-surreal-reads", Default::default());
            finish(storage::Connection::from_backend(storage::Backend::Dual(
                Box::new(d),
            )))
        }
        other => panic!(
            "GD_HUB_TEST_DB must be sqlite, surreal, dual or dual-surreal-reads, not {other}"
        ),
    }
}

/// The database `[database]` configures.
pub fn open_configured(
    cfg: &crate::config::DatabaseConfig,
    data_dir: &Path,
) -> Result<storage::Connection, String> {
    let path = data_dir.join("hub.db");
    let conn = match cfg.mode()? {
        storage::Mode::Sqlite => open(&path).map_err(|e| format!("database: {e}"))?,
        storage::Mode::Surreal => {
            let s = storage::surreal::SurrealConn::open(&cfg.target()?)
                .map_err(|e| format!("SurrealDB: {e}"))?;
            finish(storage::Connection::from_backend(
                storage::Backend::Surreal(s),
            ))
            .map_err(|e| format!("SurrealDB: {e}"))?
        }
        storage::Mode::Dual => {
            let c = open_sqlite(&path).map_err(|e| format!("database: {e}"))?;
            let s = storage::surreal::SurrealConn::open(&cfg.target()?)
                .map_err(|e| format!("SurrealDB: {e}"))?;
            let d = storage::dual::Dual::new(c, s, cfg.reads == "surreal", Default::default());
            finish(storage::Connection::from_backend(storage::Backend::Dual(
                Box::new(d),
            )))
            .map_err(|e| format!("database: {e}"))?
        }
    };
    Ok(conn)
}

fn prepare(mut conn: Connection) -> rusqlite::Result<Connection> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", -16_000)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn finish(conn: storage::Connection) -> storage::Result<storage::Connection> {
    crate::store::ensure_builtin_roles(&conn)?;
    Ok(conn)
}

/// Wrap a raw SQLite connection (the SQLite migration tests).
pub fn wrap(conn: Connection) -> storage::Connection {
    storage::Connection::from_backend(storage::Backend::Sqlite(conn))
}

/// Bounded SQLite WAL read-only connection pool so concurrent read requests do
/// not serialize behind the single writer mutex.
pub struct ReadPool {
    path: std::path::PathBuf,
    conns: std::sync::Mutex<Vec<Connection>>,
    max_size: usize,
}

impl ReadPool {
    pub fn new(path: impl Into<std::path::PathBuf>, max_size: usize) -> Self {
        Self {
            path: path.into(),
            conns: std::sync::Mutex::new(Vec::new()),
            max_size: max_size.max(1),
        }
    }

    pub fn get(&self) -> rusqlite::Result<ReadGuard<'_>> {
        if let Some(conn) = self.conns.lock().unwrap().pop() {
            return Ok(ReadGuard {
                pool: self,
                conn: Some(conn),
            });
        }
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_URI
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&self.path, flags)?;
        conn.pragma_update(None, "query_only", "ON")?;
        conn.pragma_update(None, "cache_size", -8_000)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(ReadGuard {
            pool: self,
            conn: Some(conn),
        })
    }
}

pub struct ReadGuard<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
}

impl std::ops::Deref for ReadGuard<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("connection present")
    }
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let mut pool = self.pool.conns.lock().unwrap();
            if pool.len() < self.pool.max_size {
                pool.push(conn);
            }
        }
    }
}

pub fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let done: usize =
        conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(done) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

/// How many SQLite migrations there are.
pub fn migrations() -> usize {
    MIGRATIONS.len()
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_brand_never_sees_the_source_channel_name() {
        assert_eq!(
            super::channel_name_for("tmt", "Gold calls", "ALPHA FORUM"),
            "Gold calls"
        );
        assert_eq!(
            super::channel_name_for("tmt", "", "ALPHA FORUM"),
            super::UNNAMED_CHANNEL
        );
        assert_eq!(
            super::channel_name_for(super::PLATFORM_TENANT, "", "ALPHA FORUM"),
            "ALPHA FORUM"
        );
    }

    #[test]
    fn telegram_revision_upgrade_retains_existing_configuration_clock() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        for sql in &super::MIGRATIONS[..17] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "user_version", 17).unwrap();
        let future = super::now_ms() + 86_400_000;
        c.execute("INSERT INTO telegram_bots (tenant_id,nonce,token,username,updated_ms) VALUES ('talyon',X'01',X'02','fixture',?1)", [future]).unwrap();
        super::migrate(&mut c).unwrap();
        super::migrate(&mut c).unwrap();
        #[allow(unused_mut)]
        let mut c = super::wrap(c);
        assert_eq!(crate::telegram::bot_version(&c, "talyon").unwrap(), future);
        c.execute("DELETE FROM telegram_bots WHERE tenant_id='talyon'", [])
            .unwrap();
        let tx = c.transaction().unwrap();
        assert_eq!(
            crate::telegram::advance_bot_version(&tx, "talyon", future).unwrap(),
            Some(future + 1)
        );
        tx.commit().unwrap();
        assert_eq!(
            crate::telegram::advance_bot_version(&c, "talyon", future).unwrap(),
            None
        );
        assert_eq!(
            crate::telegram::bot_version(&c, "talyon").unwrap(),
            future + 1
        );
    }

    #[test]
    fn profile_clock_upgrade_retains_existing_versions() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        for sql in &super::MIGRATIONS[..16] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "user_version", 16).unwrap();
        c.execute("INSERT INTO native_profiles (tenant_id,server,broker,nonce,ciphertext,updated_ms,updated_by) VALUES ('talyon','Live','Broker',X'01',X'02',?1,1)", [super::now_ms() + 86_400_000]).unwrap();
        let original: i64 = c
            .query_row("SELECT updated_ms FROM native_profiles", [], |r| r.get(0))
            .unwrap();
        super::migrate(&mut c).unwrap();
        super::migrate(&mut c).unwrap();
        #[allow(unused_mut)]
        let mut c = super::wrap(c);
        let clock: i64 = c
            .query_row(
                "SELECT updated_ms FROM native_profile_clock WHERE id=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(clock, original);
        assert!(crate::store::delete_profile(&c, "talyon", "Live", original, 1).unwrap());
        assert!(
            crate::store::put_profile_reviewed(&c, "talyon", "Live", "New", &[3], &[4], 1, None)
                .unwrap()
        );
        assert!(crate::store::list_profiles(&c, "talyon").unwrap()[0].updated_ms > original);
    }

    #[test]
    fn sharing_upgrade_puts_brands_under_the_platform_and_the_risk_gate_off_except_tfg() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        let before = super::MIGRATIONS
            .iter()
            .position(|m| m.contains("tenant_ancestors"))
            .unwrap();
        for sql in &super::MIGRATIONS[..before] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "user_version", before as i64)
            .unwrap();
        for id in ["tmt", "tfg"] {
            c.execute(
                "INSERT INTO tenants (id, name, created_ms) VALUES (?1, ?1, 0)",
                [id],
            )
            .unwrap();
        }
        super::migrate(&mut c).unwrap();
        super::migrate(&mut c).unwrap();
        #[allow(unused_mut)]
        let mut c = super::wrap(c);
        let row = |id: &str| {
            c.query_row(
                "SELECT parent_id, academy_risk_gate FROM tenants WHERE id=?1",
                [id],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, bool>(1)?)),
            )
            .unwrap()
        };
        assert_eq!(row("talyon"), (None, false), "the platform has no parent");
        assert_eq!(
            row("tmt"),
            (Some("talyon".into()), false),
            "existing brands lose the gate"
        );
        assert_eq!(
            row("tfg"),
            (Some("talyon".into()), true),
            "The Talyon keeps it"
        );
        // New brands: under the platform unless named, closure kept, parent fixed.
        crate::store::create_tenant(&c, "fresh", "Fresh", "#D9A441").unwrap();
        crate::store::create_child_tenant(&c, "sub", "Sub", "#D9A441", "tmt").unwrap();
        assert_eq!(row("fresh"), (Some("talyon".into()), false));
        let ancestors: Vec<String> = c.prepare("SELECT ancestor_id FROM tenant_ancestors WHERE tenant_id='sub' ORDER BY ancestor_id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<crate::storage::Result<_>>().unwrap();
        assert_eq!(ancestors, ["talyon", "tmt"]);
        assert!(
            c.execute("UPDATE tenants SET parent_id='fresh' WHERE id='sub'", [])
                .is_err()
        );
        assert!(c.execute("INSERT INTO tenants (id, name, created_ms, parent_id) VALUES ('self', 'Self', 0, 'self')", []).is_err());
        c.execute("DELETE FROM tenants WHERE id='tfg'", []).unwrap();
        crate::store::create_tenant(&c, "tfg", "The Talyon", "#D9A441").unwrap();
        assert!(row("tfg").1, "made later, it starts with the gate on");
    }

    #[test]
    fn a_hub_at_31_upgrades_through_events_academy_sharing_and_price_alerts() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        // The production hub before these three: order flow (31) is its last.
        assert!(
            super::MIGRATIONS[30].contains("orderflow_certifications"),
            "migration 31 is order flow"
        );
        for sql in &super::MIGRATIONS[..31] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "user_version", 31).unwrap();
        c.execute(
            "INSERT INTO tenants (id, name, created_ms) VALUES ('tmt', 'TMT', 0)",
            [],
        )
        .unwrap();
        c.execute("INSERT INTO roles (tenant_id, key, name, builtin, created_ms) VALUES ('tmt','customer','Customer',1,0)", []).unwrap();
        c.execute("INSERT INTO users (tenant_id,email,password_hash,role_id,created_ms) SELECT 'tmt','m@test.invalid','h',id,0 FROM roles WHERE tenant_id='tmt'", []).unwrap();
        let user: i64 = c
            .query_row(
                "SELECT id FROM users WHERE email='m@test.invalid'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        c.execute("INSERT INTO meetups (id, tenant_id, title, starts_ms, ends_ms, capacity, created_ms, updated_ms) VALUES (7, 'tmt', 'Meetup', 10, 20, 1, 0, 0)", []).unwrap();
        c.execute(
            "INSERT INTO meetup_rsvps (meetup_id, user_id, created_ms) VALUES (7, ?1, 0)",
            [user],
        )
        .unwrap();
        // A brand's existing course: 33 binds content to its brand and must keep it.
        c.execute_batch("INSERT INTO academy_records VALUES
            ('tmt','course','course:one','{}',0),
            ('tmt','module','module:a','{}',0);
            INSERT INTO academy_children VALUES ('tmt','course','course:one',0,'module','module:a');").unwrap();

        super::migrate(&mut c).unwrap();
        super::migrate(&mut c).unwrap();
        let v: i64 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, 53);
        assert_eq!(super::MIGRATIONS.len(), 53);
        // 32: the existing meetup is in person and its RSVP holds a place.
        let kind: String = c
            .query_row("SELECT kind FROM meetups WHERE id=7", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kind, "in_person");
        let state: String = c
            .query_row(
                "SELECT state FROM meetup_rsvps WHERE meetup_id=7",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(state, "booked");
        // 33: the existing brand sits under the platform.
        let parent: Option<String> = c
            .query_row("SELECT parent_id FROM tenants WHERE id='tmt'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(parent.as_deref(), Some(super::PLATFORM_TENANT));
        let content: i64 = c.query_row("SELECT (SELECT COUNT(*) FROM academy_records WHERE tenant_id='tmt') + (SELECT COUNT(*) FROM academy_children WHERE tenant_id='tmt')", [], |r| r.get(0)).unwrap();
        assert_eq!(
            content, 3,
            "the brand's course, module and their link are kept"
        );
        // 34: the member can keep price alerts, in their own brand only.
        c.execute(
            "INSERT INTO price_alerts VALUES (?1, 'a1', 'tmt', 'XAUUSD', 'XAUUSD', '{}', 1, 0, 0)",
            [user],
        )
        .unwrap();
        assert!(c.execute("INSERT INTO price_alerts VALUES (?1, 'a2', 'talyon', 'XAUUSD', 'XAUUSD', '{}', 1, 0, 0)", [user]).is_err());
    }

    #[test]
    fn migrations_run_once_and_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        drop(super::open(&path).unwrap());
        let conn = super::open(&path).unwrap();
        let v: i64 = conn
            .sqlite()
            .unwrap()
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v as usize, super::MIGRATIONS.len());
    }

    #[test]
    fn there_is_one_platform_tenant_and_a_user_takes_only_their_own_tenants_roles() {
        let c = super::open_in_memory().unwrap();
        let bad = c.execute(
            crate::storage::q(
                "INSERT INTO tenants (id, name, platform, created_ms) VALUES ('tmt', 'TMT', 1, 0)",
                "CREATE tenants:tmt SET name = 'TMT', platform = 1, created_ms = 0",
            ),
            [],
        );
        assert!(bad.is_err(), "a second platform tenant");
        crate::store::create_tenant(&c, "tmt", "TMT", "#D9A441").unwrap();
        let jt_owner = crate::store::role_by_key(&c, "talyon", "owner")
            .unwrap()
            .unwrap();
        let bad = c.execute(
            crate::storage::q(
                "INSERT INTO users (tenant_id, email, password_hash, role_id, created_ms) VALUES ('tmt', 'a@x.io', 'h', ?1, 0)",
                "CREATE type::record('users', $id) SET tenant_id = 'tmt', email = 'a@x.io', password_hash = 'h', role_id = $p1, created_ms = 0",
            )
            .new_id("users"),
            [jt_owner.id],
        );
        assert!(bad.is_err(), "another tenant's role");
    }

    #[test]
    fn wal_read_pool_serves_concurrent_reads_and_blocks_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.db");
        let _writer = super::open(&path).unwrap();
        let pool = super::ReadPool::new(&path, 4);
        let r1 = pool.get().unwrap();
        let r2 = pool.get().unwrap();
        let c1: i64 = r1
            .query_row("SELECT COUNT(*) FROM tenants", [], |r| r.get(0))
            .unwrap();
        let c2: i64 = r2
            .query_row("SELECT COUNT(*) FROM tenants", [], |r| r.get(0))
            .unwrap();
        assert_eq!(c1, 1);
        assert_eq!(c2, 1);
        assert!(
            r1.execute("DELETE FROM tenants", []).is_err(),
            "read pool must be query_only"
        );
        drop(r1);
        drop(r2);
        let r3 = pool.get().unwrap();
        let c3: i64 = r3
            .query_row("SELECT COUNT(*) FROM tenants", [], |r| r.get(0))
            .unwrap();
        assert_eq!(c3, 1);
    }
}
