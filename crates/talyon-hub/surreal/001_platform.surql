-- Talyon trader platform, stage 1: brands, people, MT5 accounts, follows,
-- channels, signals and chart markup (docs/superpowers/specs/2026-09-30-trader-platform-design.md).
--
-- Namespace talyon, database hub. Every statement is OVERWRITE, so the file
-- can be applied again after an edit; a change that reshapes data goes in a
-- new numbered file.
--
-- Permissions are written for record users (a member signed in to the
-- database directly): each sees only their own brand. The hub connects as a
-- system user, which the PERMISSIONS clauses do not restrict. No DEFINE
-- ACCESS exists yet, so no record user can sign in today.
--
-- Record ids for people and accounts are opaque: an email or an MT5 login
-- never appears in an id, so it is never copied into an edge or a trade row.
-- The natural keys are fields with UNIQUE indexes.
--
-- Passwords: no MT5 password field exists on any table, ever. Hub sign-in
-- hashes and second-factor secrets stay in the hub's SQLite store for now.

-- ---- brands ---------------------------------------------------------------

DEFINE TABLE OVERWRITE brand SCHEMAFULL
    PERMISSIONS
        FOR select WHERE id = $auth.brand
        FOR create, update, delete NONE;

DEFINE FIELD OVERWRITE name ON brand TYPE string ASSERT string::len($value) > 0;
-- The hub's tenant id. brand:<slug> is the record id.
DEFINE FIELD OVERWRITE slug ON brand TYPE string READONLY
    ASSERT $value = /^[a-z0-9][a-z0-9-]{1,59}$/;
DEFINE FIELD OVERWRITE domain ON brand TYPE option<string>
    ASSERT $value = NONE OR $value = /^[a-z0-9.-]+\.[a-z]{2,}$/;
DEFINE FIELD OVERWRITE logo_url ON brand TYPE option<string>;
DEFINE FIELD OVERWRITE colours ON brand TYPE object DEFAULT { primary: '#D9A441' };
DEFINE FIELD OVERWRITE colours.primary ON brand TYPE string DEFAULT '#D9A441'
    ASSERT $value = /^#[0-9A-Fa-f]{6}$/;
DEFINE FIELD OVERWRITE colours.secondary ON brand TYPE option<string>
    ASSERT $value = NONE OR $value = /^#[0-9A-Fa-f]{6}$/;
DEFINE FIELD OVERWRITE status ON brand TYPE 'active' | 'suspended' DEFAULT 'active';
DEFINE FIELD OVERWRITE registration ON brand TYPE 'open' | 'closed' DEFAULT 'open';
-- Exactly one brand is the platform (Talyon), the root of the tree.
DEFINE FIELD OVERWRITE platform ON brand TYPE bool DEFAULT false;
-- Brand switches, set by the brand owner. can_resell only counts where the
-- parent brand also has it.
DEFINE FIELD OVERWRITE switches ON brand TYPE object DEFAULT {};
DEFINE FIELD OVERWRITE switches.providers_can_share ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.members_can_share ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.live_streaming ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.copy_markup ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.tradingview_snapshots ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE switches.can_resell ON brand TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE created ON brand TYPE datetime DEFAULT time::now() READONLY;

DEFINE INDEX OVERWRITE brand_slug ON brand FIELDS slug UNIQUE;
DEFINE INDEX OVERWRITE brand_domain ON brand FIELDS domain UNIQUE;

-- brand->parent_of->brand: the reseller tree, any depth. fee_share is the
-- parent's share of the child's fees; recorded, nothing is charged yet.
DEFINE TABLE OVERWRITE parent_of TYPE RELATION FROM brand TO brand ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in = $auth.brand OR out = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE fee_share ON parent_of TYPE decimal DEFAULT 0dec
    ASSERT $value >= 0 AND $value <= 1;
DEFINE FIELD OVERWRITE created ON parent_of TYPE datetime DEFAULT time::now() READONLY;
-- A brand has one parent.
DEFINE INDEX OVERWRITE parent_of_child ON parent_of FIELDS out UNIQUE;
DEFINE INDEX OVERWRITE parent_of_pair ON parent_of FIELDS in, out UNIQUE;

-- ---- people ---------------------------------------------------------------

DEFINE TABLE OVERWRITE user SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;

DEFINE FIELD OVERWRITE brand ON user TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE name ON user TYPE string DEFAULT '';
-- Unique per brand, compared lowercased (the hub's COLLATE NOCASE).
DEFINE FIELD OVERWRITE email ON user TYPE string
    VALUE string::lowercase(string::trim($value))
    ASSERT string::is_email($value);
DEFINE FIELD OVERWRITE role ON user TYPE 'member' | 'provider' | 'staff' | 'owner' DEFAULT 'member';
-- The hub role this came from (owner, admin, staff, customer or a custom key);
-- the hub's capabilities still hang off it.
DEFINE FIELD OVERWRITE hub_role ON user TYPE option<string>;
-- The hub's SQLite users.id while both stores exist.
DEFINE FIELD OVERWRITE hub_id ON user TYPE option<int>;
DEFINE FIELD OVERWRITE status ON user TYPE 'active' | 'disabled' DEFAULT 'active';
DEFINE FIELD OVERWRITE created ON user TYPE datetime DEFAULT time::now() READONLY;

DEFINE INDEX OVERWRITE user_brand_email ON user FIELDS brand, email UNIQUE;
DEFINE INDEX OVERWRITE user_hub_id ON user FIELDS hub_id UNIQUE;

-- user->follows->user, inside one brand.
DEFINE TABLE OVERWRITE follows TYPE RELATION FROM user TO user ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in.brand = $auth.brand
        FOR create, delete WHERE in = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE out ON follows TYPE record<user>
    ASSERT $value != $this.in AND $value.brand = $this.in.brand;
DEFINE FIELD OVERWRITE created ON follows TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE follows_pair ON follows FIELDS in, out UNIQUE;

-- ---- MT5 accounts ---------------------------------------------------------

-- An MT5 account number a user has signed in to. One record per broker
-- account (server, login), whichever brand's users use it.
-- No password field, ever: SCHEMAFULL refuses any field not defined here.
DEFINE TABLE OVERWRITE mt5_account SCHEMAFULL
    PERMISSIONS
        FOR select WHERE $auth.id IN <-uses<-user
            OR ($auth.role IN ['staff', 'owner'] AND $auth.brand IN <-uses<-user.brand)
        FOR create, update, delete NONE;

DEFINE FIELD OVERWRITE login ON mt5_account TYPE int ASSERT $value > 0;
DEFINE FIELD OVERWRITE server ON mt5_account TYPE string ASSERT string::len($value) > 0;
DEFINE FIELD OVERWRITE broker ON mt5_account TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE mode ON mt5_account TYPE 'demo' | 'contest' | 'real' DEFAULT 'real';
DEFINE FIELD OVERWRITE first_seen ON mt5_account TYPE datetime DEFAULT time::now();
DEFINE FIELD OVERWRITE last_seen ON mt5_account TYPE datetime DEFAULT time::now()
    ASSERT $value >= $this.first_seen;

DEFINE INDEX OVERWRITE mt5_account_key ON mt5_account FIELDS server, login UNIQUE;
DEFINE INDEX OVERWRITE mt5_account_login ON mt5_account FIELDS login;

-- user->uses->mt5_account, with when this user was seen on it.
DEFINE TABLE OVERWRITE uses TYPE RELATION FROM user TO mt5_account ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in = $auth.id
            OR (in.brand = $auth.brand AND $auth.role IN ['staff', 'owner'])
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE first_seen ON uses TYPE datetime DEFAULT time::now();
DEFINE FIELD OVERWRITE last_seen ON uses TYPE datetime DEFAULT time::now()
    ASSERT $value >= $this.first_seen;
DEFINE INDEX OVERWRITE uses_pair ON uses FIELDS in, out UNIQUE;

-- ---- channels and signals -------------------------------------------------

-- A signal source: a Telegram channel the platform reads, or a provider's own feed.
DEFINE TABLE OVERWRITE channel SCHEMAFULL
    PERMISSIONS
        FOR select WHERE $auth.brand IN <-offers<-brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE name ON channel TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE kind ON channel TYPE 'telegram' | 'provider' DEFAULT 'telegram';
-- The Telegram channel id, for kind telegram (the hub's channels.id).
DEFINE FIELD OVERWRITE telegram_id ON channel TYPE option<int>;
DEFINE FIELD OVERWRITE default_symbol ON channel TYPE string DEFAULT 'XAUUSD';
DEFINE FIELD OVERWRITE enabled ON channel TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE created ON channel TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE channel_telegram ON channel FIELDS telegram_id UNIQUE;

-- brand->offers->channel: which brands a channel is offered to, and how.
DEFINE TABLE OVERWRITE offers TYPE RELATION FROM brand TO channel ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in = $auth.brand
        FOR create, update, delete NONE;
-- 'ib' is old (IB-wide channels were removed): kept so old rows still load; read as 'grant'.
DEFINE FIELD OVERWRITE access ON offers TYPE 'grant' | 'ib' DEFAULT 'grant';
DEFINE FIELD OVERWRITE label ON offers TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE created ON offers TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE offers_pair ON offers FIELDS in, out UNIQUE;

-- user->provides->channel: the provider behind a channel.
DEFINE TABLE OVERWRITE provides TYPE RELATION FROM user TO channel ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select WHERE in.brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE created ON provides TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE provides_pair ON provides FIELDS in, out UNIQUE;

DEFINE TABLE OVERWRITE signal SCHEMAFULL
    PERMISSIONS
        FOR select WHERE $auth.brand IN channel<-offers<-brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE channel ON signal TYPE record<channel> READONLY;
DEFINE FIELD OVERWRITE provider ON signal TYPE option<record<user>>;
-- The source message (Telegram message id) the signal was read from.
DEFINE FIELD OVERWRITE message_id ON signal TYPE option<int>;
DEFINE FIELD OVERWRITE symbol ON signal TYPE string ASSERT string::len($value) > 0;
DEFINE FIELD OVERWRITE side ON signal TYPE 'buy' | 'sell';
DEFINE FIELD OVERWRITE entry ON signal TYPE option<number>;
DEFINE FIELD OVERWRITE entry_high ON signal TYPE option<number>;
DEFINE FIELD OVERWRITE stop ON signal TYPE option<number>;
DEFINE FIELD OVERWRITE targets ON signal TYPE array<number> DEFAULT [];
DEFINE FIELD OVERWRITE state ON signal TYPE 'open' | 'filled' | 'closed' | 'cancelled' DEFAULT 'open';
-- A TradingView snapshot link posted with the signal (stage 5).
DEFINE FIELD OVERWRITE snapshot_url ON signal TYPE option<string>
    ASSERT $value = NONE OR string::starts_with($value, 'https://');
DEFINE FIELD OVERWRITE posted ON signal TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE signal_channel_posted ON signal FIELDS channel, posted;
DEFINE INDEX OVERWRITE signal_message ON signal FIELDS channel, message_id;

-- ---- chart markup (placeholder for stage 2) ------------------------------

-- A provider's or member's chart. Visibility is chosen per chart:
-- the whole brand, followers only (the default), or private.
DEFINE TABLE OVERWRITE chart SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand AND (
            owner = $auth.id
            OR visibility = 'brand'
            OR (visibility = 'followers' AND $auth.id IN owner<-follows<-user)
        )
        FOR create, update, delete WHERE owner = $auth.id;
DEFINE FIELD OVERWRITE brand ON chart TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE owner ON chart TYPE record<user> READONLY
    ASSERT $value.brand = $this.brand;
DEFINE FIELD OVERWRITE symbol ON chart TYPE string ASSERT string::len($value) > 0;
DEFINE FIELD OVERWRITE timeframe ON chart TYPE string DEFAULT 'H1';
DEFINE FIELD OVERWRITE visibility ON chart TYPE 'brand' | 'followers' | 'private' DEFAULT 'followers';
DEFINE FIELD OVERWRITE live ON chart TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE created ON chart TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD OVERWRITE updated ON chart TYPE datetime VALUE time::now();
DEFINE INDEX OVERWRITE chart_owner ON chart FIELDS owner, symbol;

-- One drawing on a chart. Only markup is ever shared: never positions,
-- orders or P&L.
DEFINE TABLE OVERWRITE markup SCHEMAFULL
    PERMISSIONS
        FOR select WHERE chart.brand = $auth.brand AND (
            chart.owner = $auth.id
            OR chart.visibility = 'brand'
            OR (chart.visibility = 'followers' AND $auth.id IN chart.owner<-follows<-user)
        )
        FOR create, update, delete WHERE chart.owner = $auth.id;
DEFINE FIELD OVERWRITE chart ON markup TYPE record<chart> READONLY;
DEFINE FIELD OVERWRITE kind ON markup TYPE 'level' | 'zone' | 'trend' | 'label' | 'alert';
-- Prices and times of the drawing, by kind; shape settles in stage 2.
DEFINE FIELD OVERWRITE geometry ON markup TYPE object FLEXIBLE DEFAULT {};
DEFINE FIELD OVERWRITE text ON markup TYPE string DEFAULT '';
DEFINE FIELD OVERWRITE colour ON markup TYPE option<string>
    ASSERT $value = NONE OR $value = /^#[0-9A-Fa-f]{6}$/;
-- Read out of a TradingView snapshot image: labelled, never traded on.
DEFINE FIELD OVERWRITE estimated ON markup TYPE bool DEFAULT false;
DEFINE FIELD OVERWRITE created ON markup TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD OVERWRITE updated ON markup TYPE datetime VALUE time::now();
DEFINE INDEX OVERWRITE markup_chart ON markup FIELDS chart;
