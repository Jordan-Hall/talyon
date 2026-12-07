-- The hub store's rules for Academy learning: learners, identities, facts, progress, attempts, instruments, reviews, saved lessons, shared courses: SQLite's CHECKs and triggers as
-- SurrealDB events. Store database only, applied after 010 and 011 (see there).
--
-- Sources: academy_schema.sql (identities), academy_learner_schema.sql,
-- academy_progress_schema.sql, academy_attempt_schema.sql,
-- academy_review_schema.sql, academy_chart_schema.sql,
-- academy_instrument_schema.sql, academy_sharing_schema.sql and db.rs
-- migration 29 (saved lessons).
--
-- Every rule here only refuses (THROW undoes the write, as SQLite's
-- RAISE(ABORT) and a failed CHECK did); none writes elsewhere. The rules that
-- refuse an UPDATE outright (evidence is immutable) stand aside while
-- `gd-hub migrate-to-surreal` copies ($gd_copying), because the copy rewrites
-- a row it already holds with SQLite's own values; every other rule checks
-- copied rows as it checks new ones.

-- ---- helpers -------------------------------------------------------------------------
-- json_valid(t): text that parses as JSON. A text that does not parse fails
-- the write in decode itself, which refuses it as surely.
DEFINE FUNCTION OVERWRITE fn::academy_json($t: string) -> bool {
    LET $parsed = encoding::json::decode($t);
    RETURN true;
};
-- json_valid(t) AND json_type(t) = 'object'.
DEFINE FUNCTION OVERWRITE fn::academy_json_object($t: string) -> bool {
    RETURN type::is_object(encoding::json::decode($t));
};
-- The brand of a user, NONE when there is no such user.
DEFINE FUNCTION OVERWRITE fn::academy_user_brand($user: int) -> option<string> {
    RETURN (SELECT VALUE tenant_id FROM type::record('users', $user))[0];
};

-- ---- academy_identities ----------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_identities_checks ON TABLE academy_identities WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF string::len($after.source_user) = 0 { THROW "CHECK constraint failed: length(source_user) > 0" };
    IF $after.imported_ms < 0 { THROW "CHECK constraint failed: imported_ms >= 0" };
};
-- academy_identity_brand_insert / academy_identity_brand_update.
DEFINE EVENT OVERWRITE academy_identity_brand ON TABLE academy_identities WHEN $event IN ["CREATE", "UPDATE"]
    AND fn::academy_user_brand($after.user_id) != $after.tenant_id THEN {
    THROW "academy identity crosses brands";
};
-- academy_new_learner_legacy_mapping / academy_new_learner_legacy_mapping_update.
DEFINE EVENT OVERWRITE academy_new_learner_legacy_mapping ON TABLE academy_identities WHEN $event IN ["CREATE", "UPDATE"]
    AND count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id AND origin = 'new' LIMIT 1) > 0 THEN {
    THROW "legacy mapping conflicts with new Academy enrollment";
};
-- academy_imported_learner_identity_update.
DEFINE EVENT OVERWRITE academy_imported_learner_identity_update ON TABLE academy_identities WHEN $event = "UPDATE"
    AND count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $before.tenant_id AND source_user = $before.source_user AND user_id != $after.user_id LIMIT 1) > 0 THEN {
    THROW "imported Academy learner identity is immutable";
};

-- ---- users (the Academy's two triggers on them) -------------------------------------------
-- academy_identity_user_brand: a mapped user never moves brand.
DEFINE EVENT OVERWRITE academy_identity_user_brand ON TABLE users WHEN $event = "UPDATE" AND $before.tenant_id != $after.tenant_id
    AND count(SELECT VALUE id FROM academy_identities WHERE user_id = record::id($after.id) AND tenant_id != $after.tenant_id LIMIT 1) > 0 THEN {
    THROW "academy identity prevents a cross-brand user move";
};
-- academy_learner_brand_move: nor does a learner.
DEFINE EVENT OVERWRITE academy_learner_brand_move ON TABLE users WHEN $event = "UPDATE" AND $before.tenant_id != $after.tenant_id
    AND count(SELECT VALUE id FROM academy_learners WHERE user_id = record::id($after.id) AND tenant_id != $after.tenant_id LIMIT 1) > 0 THEN {
    THROW "academy learner prevents cross-brand move";
};

-- ---- academy_learners ---------------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_learners_checks ON TABLE academy_learners WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.origin NOT IN ['new', 'legacy'] { THROW "CHECK constraint failed: origin IN ('new','legacy')" };
    IF !fn::academy_json($after.manifest) { THROW "CHECK constraint failed: json_valid(manifest)" };
    IF $after.imported_ms < 0 { THROW "CHECK constraint failed: imported_ms>=0" };
    IF !(($after.origin = 'new' AND $after.source_user = NONE) OR ($after.origin = 'legacy' AND string::len($after.source_user ?? '') > 0)) {
        THROW "CHECK constraint failed: origin and source_user";
    };
};
-- academy_learner_brand_insert.
DEFINE EVENT OVERWRITE academy_learner_brand_insert ON TABLE academy_learners WHEN $event = "CREATE" AND (
    fn::academy_user_brand($after.user_id) != $after.tenant_id
    OR ($after.origin = 'legacy' AND (SELECT VALUE user_id FROM academy_identities WHERE tenant_id = $after.tenant_id AND source_user = $after.source_user)[0] != $after.user_id)
    OR ($after.origin = 'new' AND count(SELECT VALUE id FROM academy_identities WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) > 0)
) THEN {
    THROW "academy learner identity mismatch";
};
-- academy_learner_snapshot_immutable.
DEFINE EVENT OVERWRITE academy_learner_snapshot_immutable ON TABLE academy_learners WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "academy imported manifest is immutable";
};

-- ---- academy_learner_facts ----------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_learner_facts_checks ON TABLE academy_learner_facts WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.kind NOT IN ['progress', 'risk', 'quiz', 'chart', 'assessment', 'override'] { THROW "CHECK constraint failed: academy_learner_facts.kind" };
    IF string::len($after.source_id) = 0 { THROW "CHECK constraint failed: length(source_id)>0" };
    IF !fn::academy_json_object($after.payload) { THROW "CHECK constraint failed: academy_learner_facts.payload is a JSON object" };
};
-- academy_learner_fact_immutable.
DEFINE EVENT OVERWRITE academy_learner_fact_immutable ON TABLE academy_learner_facts WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "academy imported fact is immutable";
};

-- ---- academy_progress ---------------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_progress_checks ON TABLE academy_progress WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.state NOT IN ['InProgress', 'Completed'] { THROW "CHECK constraint failed: state IN ('InProgress','Completed')" };
    IF $after.started_ms < 0 { THROW "CHECK constraint failed: started_ms>=0" };
    IF $after.completed_ms != NONE AND $after.completed_ms < $after.started_ms { THROW "CHECK constraint failed: completed_ms>=started_ms" };
    IF $after.last_position != NONE AND ($after.last_position < 0 OR $after.last_position > 4294967295) {
        THROW "CHECK constraint failed: last_position>=0 AND last_position<=4294967295";
    };
    IF $after.updated_ms < $after.started_ms { THROW "CHECK constraint failed: updated_ms>=started_ms" };
    IF ($after.state = 'Completed') != ($after.completed_ms != NONE) { THROW "CHECK constraint failed: (state='Completed')=(completed_ms IS NOT NULL)" };
};
-- academy_progress_lesson_insert: progress is for a lesson of the member's
-- brand, or of a course their brand offers.
DEFINE EVENT OVERWRITE academy_progress_lesson_insert ON TABLE academy_progress WHEN $event = "CREATE"
    AND count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.tenant_id AND kind = 'lesson' AND source_id = $after.lesson_id LIMIT 1) = 0 THEN {
    -- (No $parent here: inside an event it does not name the outer row.)
    LET $modules = SELECT VALUE [tenant_id, parent_id] FROM academy_children
        WHERE parent_kind = 'module' AND child_kind = 'lesson' AND child_id = $after.lesson_id;
    LET $courses = SELECT VALUE [tenant_id, parent_id] FROM academy_children
        WHERE parent_kind = 'course' AND [tenant_id, child_id] IN $modules;
    IF count(SELECT VALUE id FROM academy_course_offers WHERE tenant_id = $after.tenant_id AND [owner_tenant, course_id] IN $courses LIMIT 1) = 0 {
        THROW "Academy progress lesson missing";
    };
};

-- ---- academy_attempts ---------------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_attempts_checks ON TABLE academy_attempts WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.kind NOT IN ['Quiz', 'Risk'] { THROW "CHECK constraint failed: kind IN ('Quiz','Risk')" };
    IF $after.attempt_no <= 0 { THROW "CHECK constraint failed: attempt_no>0" };
    IF !fn::academy_json($after.snapshot) { THROW "CHECK constraint failed: json_valid(snapshot)" };
    IF $after.created_ms < 0 { THROW "CHECK constraint failed: created_ms>=0" };
    IF $after.expires_ms <= $after.created_ms { THROW "CHECK constraint failed: expires_ms>created_ms" };
    IF $after.result != NONE AND !fn::academy_json($after.result) { THROW "CHECK constraint failed: json_valid(result)" };
};
-- academy_attempt_snapshot_immutable: an attempt is graded once, and nothing
-- but its result (from none to one) ever changes.
DEFINE EVENT OVERWRITE academy_attempt_snapshot_immutable ON TABLE academy_attempts WHEN !$gd_copying AND $event = "UPDATE" AND (
    $before.result != NONE OR $before.tenant_id != $after.tenant_id
    OR $before.user_id != $after.user_id OR $before.ident != $after.ident
    OR $before.kind != $after.kind OR $before.quiz_id != $after.quiz_id
    OR $before.course_id != $after.course_id OR $before.attempt_no != $after.attempt_no
    OR $before.snapshot != $after.snapshot OR $before.created_ms != $after.created_ms
    OR $before.expires_ms != $after.expires_ms OR $after.result = NONE
) THEN {
    THROW "Academy attempt snapshot is immutable";
};

-- ---- academy_live_facts -------------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_live_facts_checks ON TABLE academy_live_facts WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.kind NOT IN ['quiz', 'risk', 'assessment'] { THROW "CHECK constraint failed: kind IN ('quiz','risk','assessment')" };
    IF !fn::academy_json($after.payload) { THROW "CHECK constraint failed: json_valid(payload)" };
};
-- academy_live_fact_immutable.
DEFINE EVENT OVERWRITE academy_live_fact_immutable ON TABLE academy_live_facts WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "Academy graded fact is immutable";
};

-- ---- academy_chart_attempts ---------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_chart_attempts_checks ON TABLE academy_chart_attempts WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.attempt_no <= 0 { THROW "CHECK constraint failed: attempt_no>0" };
    IF !fn::academy_json($after.snapshot) { THROW "CHECK constraint failed: json_valid(snapshot)" };
    IF $after.created_ms < 0 { THROW "CHECK constraint failed: created_ms>=0" };
    IF $after.expires_ms <= $after.created_ms { THROW "CHECK constraint failed: expires_ms>created_ms" };
    IF $after.result != NONE AND !fn::academy_json($after.result) { THROW "CHECK constraint failed: json_valid(result)" };
    IF $after.evidence != NONE AND !fn::academy_json($after.evidence) { THROW "CHECK constraint failed: json_valid(evidence)" };
    IF ($after.result = NONE) != ($after.evidence = NONE) { THROW "CHECK constraint failed: (result IS NULL)=(evidence IS NULL)" };
};
-- academy_chart_attempt_immutable: graded once, with its evidence.
DEFINE EVENT OVERWRITE academy_chart_attempt_immutable ON TABLE academy_chart_attempts WHEN !$gd_copying AND $event = "UPDATE" AND (
    $before.result != NONE OR $before.tenant_id != $after.tenant_id
    OR $before.user_id != $after.user_id OR $before.ident != $after.ident
    OR $before.exercise_id != $after.exercise_id OR $before.course_id != $after.course_id
    OR $before.attempt_no != $after.attempt_no OR $before.snapshot != $after.snapshot
    OR $before.created_ms != $after.created_ms OR $before.expires_ms != $after.expires_ms
    OR $after.result = NONE OR $after.evidence = NONE
) THEN {
    THROW "Academy chart presentation and grade are immutable";
};

-- ---- academy_instruments ------------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_instruments_checks ON TABLE academy_instruments WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.version <= 0 { THROW "CHECK constraint failed: version>0" };
    IF !fn::academy_json_object($after.payload) { THROW "CHECK constraint failed: academy_instruments.payload is a JSON object" };
    IF $after.approved_ms < 0 { THROW "CHECK constraint failed: approved_ms>=0" };
};
-- academy_instrument_immutable.
DEFINE EVENT OVERWRITE academy_instrument_immutable ON TABLE academy_instruments WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "Academy instrument versions are immutable";
};
-- academy_instrument_approval_insert.
DEFINE EVENT OVERWRITE academy_instrument_approval_insert ON TABLE academy_instruments WHEN $event = "CREATE"
    AND fn::academy_user_brand($after.approved_by) != $after.tenant_id THEN {
    THROW "Academy instrument approval crosses brands";
};

-- ---- academy_risk_reviews -----------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_risk_reviews_checks ON TABLE academy_risk_reviews WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.cleared_ms < 0 { THROW "CHECK constraint failed: cleared_ms>=0" };
    IF $after.note != NONE AND string::len($after.note) > 4096 { THROW "CHECK constraint failed: length(note)<=4096" };
};
-- academy_risk_review_immutable.
DEFINE EVENT OVERWRITE academy_risk_review_immutable ON TABLE academy_risk_reviews WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "Academy risk review is immutable";
};
-- academy_risk_review_actor_brand.
DEFINE EVENT OVERWRITE academy_risk_review_actor_brand ON TABLE academy_risk_reviews WHEN $event = "CREATE"
    AND fn::academy_user_brand($after.actor_id) != $after.tenant_id THEN {
    THROW "Academy risk review requires brand actor";
};

-- ---- academy_saved_lessons (db.rs migration 29) -------------------------------------------
DEFINE EVENT OVERWRITE academy_saved_lessons_checks ON TABLE academy_saved_lessons WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF string::len($after.lesson_id) < 1 OR string::len($after.lesson_id) > 512 { THROW "CHECK constraint failed: length(lesson_id) BETWEEN 1 AND 512" };
    IF $after.saved_ms < 0 { THROW "CHECK constraint failed: saved_ms >= 0" };
};
-- academy_saved_in_tenant.
DEFINE EVENT OVERWRITE academy_saved_in_tenant ON TABLE academy_saved_lessons WHEN $event = "CREATE"
    AND fn::academy_user_brand($after.user_id) != $after.tenant_id THEN {
    THROW "a saved lesson belongs to its member's brand";
};

-- ---- academy_course_shares ----------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_course_shares_checks ON TABLE academy_course_shares WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.kind != 'course' { THROW "CHECK constraint failed: kind = 'course'" };
    IF $after.course_id = 'course:risk_foundation' { THROW "CHECK constraint failed: course_id <> 'course:risk_foundation'" };
    IF $after.shared_ms < 0 { THROW "CHECK constraint failed: shared_ms >= 0" };
};
-- academy_course_share_actor: shared by its own brand, or the platform.
DEFINE EVENT OVERWRITE academy_course_share_actor ON TABLE academy_course_shares WHEN $event = "CREATE" THEN {
    LET $brand = fn::academy_user_brand($after.actor_id);
    IF $brand = NONE OR ($brand != $after.owner_tenant AND (SELECT VALUE platform FROM type::record('tenants', $brand))[0] != 1) {
        THROW "a course is shared by its own brand";
    };
};
-- academy_course_share_fixed.
DEFINE EVENT OVERWRITE academy_course_share_fixed ON TABLE academy_course_shares WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "a share is withdrawn and made again, never moved";
};

-- ---- academy_course_offers ----------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_course_offers_checks ON TABLE academy_course_offers WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.offered_ms < 0 { THROW "CHECK constraint failed: offered_ms >= 0" };
    IF $after.tenant_id = $after.owner_tenant { THROW "CHECK constraint failed: tenant_id <> owner_tenant" };
};
-- academy_course_offer_below_owner: only a brand below the owner (at any depth).
DEFINE EVENT OVERWRITE academy_course_offer_below_owner ON TABLE academy_course_offers WHEN $event = "CREATE"
    AND count(SELECT VALUE id FROM tenant_ancestors WHERE tenant_id = $after.tenant_id AND ancestor_id = $after.owner_tenant LIMIT 1) = 0 THEN {
    THROW "a brand offers only courses shared by a brand above it";
};
-- academy_course_offer_actor: offered by the offering brand, or the platform.
DEFINE EVENT OVERWRITE academy_course_offer_actor ON TABLE academy_course_offers WHEN $event = "CREATE" THEN {
    LET $brand = fn::academy_user_brand($after.actor_id);
    IF $brand = NONE OR ($brand != $after.tenant_id AND (SELECT VALUE platform FROM type::record('tenants', $brand))[0] != 1) {
        THROW "a course is offered by the offering brand";
    };
};
-- academy_course_offer_fixed.
DEFINE EVENT OVERWRITE academy_course_offer_fixed ON TABLE academy_course_offers WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "an offer is withdrawn and made again, never moved";
};

-- ---- academy_path_order -------------------------------------------------------------------
DEFINE EVENT OVERWRITE academy_path_order_checks ON TABLE academy_path_order WHEN $event IN ["CREATE", "UPDATE"] THEN {
    IF $after.position < 0 { THROW "CHECK constraint failed: position >= 0" };
    IF string::len($after.course_id) < 1 OR string::len($after.course_id) > 512 { THROW "CHECK constraint failed: length(course_id) BETWEEN 1 AND 512" };
};
