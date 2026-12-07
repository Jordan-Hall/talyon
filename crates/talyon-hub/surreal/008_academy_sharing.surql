-- Talyon one-app platform: a brand-owned Academy. Brands share courses with
-- the brands below them, a brand offers shared courses to its members, and
-- each brand has a risk gate switch and its own learning path order
-- (docs/HUB.md: Brand-owned courses, sharing and offering; Academy settings).
--
-- The same model as the hub's SQLite store (gd-hub/src/db.rs migration 33,
-- src/academy_sharing_schema.sql; src/api/academy_library.rs). Only
-- additions: every statement is OVERWRITE.
--
-- Apply this file before a hub with these features deploys: brand is
-- SCHEMAFULL, so without switches.academy_risk_gate every brand write the
-- hub's mirror sends is refused.
--
-- What the mirror sends (surreal.rs): brand switches, now with
-- academy_risk_gate, and each brand's parent_of edge from its own parent
-- (the platform until a brand is made under a reseller).
-- Never sent: shares, offers and path order. Academy content is not
-- mirrored, so they would point at nothing. They are defined here so a move
-- to SurrealDB as the only store is mechanical.

-- ---- risk gate switch (off unless the brand turns it on; on for tfg) -----------

DEFINE FIELD OVERWRITE switches.academy_risk_gate ON brand TYPE bool DEFAULT false;

-- ---- shared courses: defined, never mirrored -------------------------------------

-- A course its brand lets the brands below it offer. Record id: [brand, course_id].
-- Read here by the owner and the brands directly below it; the hub checks
-- the whole chain (any depth) before it lets a brand offer the course.
DEFINE TABLE OVERWRITE academy_course_share SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
            OR brand IN (SELECT VALUE in FROM parent_of WHERE out = $auth.brand)
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON academy_course_share TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE course_id ON academy_course_share TYPE string READONLY
    ASSERT string::len($value) >= 1 AND string::len($value) <= 512 AND $value != 'course:risk_foundation';
DEFINE FIELD OVERWRITE shared_by ON academy_course_share TYPE record<user> READONLY;
DEFINE FIELD OVERWRITE shared ON academy_course_share TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE academy_course_share_pair ON academy_course_share FIELDS brand, course_id UNIQUE;

-- ---- offers: defined, never mirrored ----------------------------------------------

-- A shared course a brand offers its members. Withdrawing deletes it; the
-- members' progress is theirs and stays. The owner is a brand above the
-- offering brand: the hub checks the whole chain (tenant_ancestors).
DEFINE TABLE OVERWRITE academy_course_offer SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand OR owner = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON academy_course_offer TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE owner ON academy_course_offer TYPE record<brand> READONLY
    ASSERT $value != $this.brand;
DEFINE FIELD OVERWRITE course_id ON academy_course_offer TYPE string READONLY
    ASSERT string::len($value) >= 1 AND string::len($value) <= 512;
DEFINE FIELD OVERWRITE offered_by ON academy_course_offer TYPE record<user> READONLY;
DEFINE FIELD OVERWRITE offered ON academy_course_offer TYPE datetime DEFAULT time::now() READONLY;
DEFINE INDEX OVERWRITE academy_course_offer_key ON academy_course_offer FIELDS brand, owner, course_id UNIQUE;

-- ---- the brand's learning path order: defined, never mirrored --------------------

DEFINE TABLE OVERWRITE academy_path_order SCHEMAFULL
    PERMISSIONS
        FOR select WHERE brand = $auth.brand
        FOR create, update, delete NONE;
DEFINE FIELD OVERWRITE brand ON academy_path_order TYPE record<brand> READONLY;
DEFINE FIELD OVERWRITE position ON academy_path_order TYPE int ASSERT $value >= 0;
DEFINE FIELD OVERWRITE owner ON academy_path_order TYPE record<brand>;
DEFINE FIELD OVERWRITE course_id ON academy_path_order TYPE string
    ASSERT string::len($value) >= 1 AND string::len($value) <= 512;
DEFINE INDEX OVERWRITE academy_path_order_course ON academy_path_order FIELDS brand, owner, course_id UNIQUE;
DEFINE INDEX OVERWRITE academy_path_order_position ON academy_path_order FIELDS brand, position UNIQUE;
