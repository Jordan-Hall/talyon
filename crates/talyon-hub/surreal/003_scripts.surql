-- Talyon trader platform, stage 7: chart scripts
-- (docs/superpowers/specs/2026-09-30-trader-platform-design.md, docs/SCRIPTS.md).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migration 8,
-- src/scripts.rs). Only additions: every statement is OVERWRITE.

-- Later: public scripts published beyond the brand. Only the flag for now;
-- a public script is seen by the whole brand, as a brand one is.
DEFINE FIELD OVERWRITE switches.public_scripts ON brand TYPE bool DEFAULT false;

-- A member's chart script. It only draws: the engine runs it, sandboxed,
-- with no trading functions at all. The hub stores and shares the source.
-- (The hub also hides every shared script while its owner may not share and
-- from members staff removed; see scripts.rs can_see.)
DEFINE TABLE OVERWRITE script SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand AND (
            owner = $auth.id
            OR visibility IN ['brand', 'public']
            OR (visibility = 'followers' AND $auth.id IN owner<-follows<-user)
        )
        FOR create, update, delete WHERE owner = $auth.id;
DEFINE FIELD OVERWRITE brand ON script TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE owner ON script TYPE record<user> READONLY
    ASSERT $value.brand = $this.brand;
DEFINE FIELD OVERWRITE name ON script TYPE string
    ASSERT string::len($value) >= 1 AND string::len($value) <= 60;
DEFINE FIELD OVERWRITE description ON script TYPE string DEFAULT ''
    ASSERT string::len($value) <= 500;
DEFINE FIELD OVERWRITE visibility ON script TYPE 'private' | 'followers' | 'brand' | 'public' DEFAULT 'private';
-- The latest source's version; up by one on every source change.
DEFINE FIELD OVERWRITE version ON script TYPE int DEFAULT 1 ASSERT $value >= 1;
-- Copied from this script at this version. Deleting the original unsets
-- it on the copies (the hub does this; SQLite's ON DELETE SET NULL).
DEFINE FIELD OVERWRITE forked_from ON script TYPE option<record<script>>
    ASSERT $value = NONE OR $value.brand = $this.brand;
DEFINE FIELD OVERWRITE forked_version ON script TYPE option<int>;
DEFINE FIELD OVERWRITE created ON script TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD OVERWRITE updated ON script TYPE datetime VALUE time::now();
DEFINE INDEX OVERWRITE script_owner_name ON script FIELDS owner, name UNIQUE;

-- Every version of a script's source, at most 64 KB (the latest 50 kept).
DEFINE TABLE OVERWRITE script_version SCHEMAFULL
    PERMISSIONS
        FOR select WHERE script.brand = $auth.brand AND (
            script.owner = $auth.id
            OR script.visibility IN ['brand', 'public']
            OR (script.visibility = 'followers' AND $auth.id IN script.owner<-follows<-user)
        )
        FOR create, delete WHERE script.owner = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE script ON script_version TYPE record<script> READONLY;
DEFINE FIELD OVERWRITE version ON script_version TYPE int READONLY ASSERT $value >= 1;
DEFINE FIELD OVERWRITE source ON script_version TYPE string READONLY
    ASSERT string::len($value) <= 65536;
DEFINE FIELD OVERWRITE created ON script_version TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE script_version_unique ON script_version FIELDS script, version UNIQUE;

-- user->installs->script: a script on a member's charts, with their input values.
DEFINE TABLE OVERWRITE installs TYPE RELATION FROM user TO script ENFORCED SCHEMAFULL
    PERMISSIONS
        FOR select, update, delete WHERE in = $auth.id
        FOR create WHERE in = $auth.id AND out.brand = $auth.brand;
DEFINE FIELD OVERWRITE inputs ON installs TYPE object FLEXIBLE DEFAULT {};
DEFINE FIELD OVERWRITE created ON installs TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE installs_pair ON installs FIELDS in, out UNIQUE;
