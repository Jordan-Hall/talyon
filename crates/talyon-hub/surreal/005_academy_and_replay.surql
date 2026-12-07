-- Talyon one-app platform: the Academy behind a brand switch, members'
-- saved lessons, and the deals behind a journal trade for trade replay
-- (docs/HUB.md: Academy switch, Saved lessons, Journal).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migration 29;
-- src/api/academy_saved.rs, src/journal.rs). Only additions: every
-- statement is OVERWRITE.
--
-- Apply this file before a hub with these features deploys: brand is
-- SCHEMAFULL, so without switches.academy every brand write the hub's
-- mirror sends is refused.
--
-- What the mirror sends (surreal.rs): brand switches, now with academy.
-- Never sent: saved lessons and journal deals. They are defined here so a
-- move to SurrealDB as the only store is mechanical; they are personal data
-- and stay empty until the owner has accepted SurrealDB's DPA.

-- ---- brand switch (on for brands that already ran the Academy) --------------
--
-- The hub turns it on in its own migration for a brand with a course or a
-- learner, and the mirror carries that here. A brand set up in SurrealDB
-- alone starts with it off.

DEFINE FIELD OVERWRITE switches.academy ON brand TYPE bool DEFAULT false;

-- ---- saved lessons: defined, never mirrored -------------------------------------

-- A lesson a member set aside. Record id: [user, lesson_id]. No link to the
-- lesson itself: content is re-imported and re-authored, and a read skips
-- lessons that are no longer published.
DEFINE TABLE OVERWRITE academy_saved_lesson SCHEMAFULL
    PERMISSIONS
        FOR select, create, delete WHERE user = $auth.id
        FOR update NONE;
DEFINE FIELD OVERWRITE brand ON academy_saved_lesson TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE user ON academy_saved_lesson TYPE record<user> READONLY
    ASSERT $value.brand = $this.brand;
DEFINE FIELD OVERWRITE lesson_id ON academy_saved_lesson TYPE string READONLY
    ASSERT string::len($value) >= 1 AND string::len($value) <= 512;
DEFINE FIELD OVERWRITE saved ON academy_saved_lesson TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE academy_saved_lesson_pair ON academy_saved_lesson FIELDS user, lesson_id UNIQUE;

-- ---- journal: a trade's deals (defined, never mirrored) ----------------------------

-- The comment on the order that opened the trade.
DEFINE FIELD OVERWRITE open_comment ON journal_entry TYPE string DEFAULT ''
    ASSERT string::len($value) <= 200;
-- Each deal, oldest first: opening (in), part closes (partial), close (out).
DEFINE FIELD OVERWRITE deals ON journal_entry TYPE array<object, 200> DEFAULT [];
DEFINE FIELD OVERWRITE deals[*].time ON journal_entry TYPE datetime;
DEFINE FIELD OVERWRITE deals[*].volume ON journal_entry TYPE number ASSERT $value >= 0 AND $value <= 10000;
DEFINE FIELD OVERWRITE deals[*].price ON journal_entry TYPE number ASSERT $value > 0;
DEFINE FIELD OVERWRITE deals[*].type ON journal_entry TYPE 'in' | 'out' | 'partial';
DEFINE FIELD OVERWRITE deals[*].comment ON journal_entry TYPE string DEFAULT ''
    ASSERT string::len($value) <= 200;
