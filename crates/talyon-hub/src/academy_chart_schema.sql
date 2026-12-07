-- Content-version-bound chart presentations and immutable grading receipts.
CREATE TABLE academy_chart_attempts (
 tenant_id TEXT NOT NULL,
 user_id INTEGER NOT NULL,
 id TEXT NOT NULL,
 exercise_id TEXT NOT NULL,
 course_id TEXT NOT NULL,
 attempt_no INTEGER NOT NULL CHECK(attempt_no>0),
 snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
 created_ms INTEGER NOT NULL CHECK(created_ms>=0),
 expires_ms INTEGER NOT NULL CHECK(expires_ms>created_ms),
 result TEXT CHECK(result IS NULL OR json_valid(result)),
 evidence TEXT CHECK(evidence IS NULL OR json_valid(evidence)),
 PRIMARY KEY(tenant_id,user_id,id),
 CHECK((result IS NULL)=(evidence IS NULL)),
 FOREIGN KEY(tenant_id,user_id) REFERENCES academy_learners(tenant_id,user_id) ON DELETE CASCADE
);
CREATE TRIGGER academy_chart_attempt_immutable BEFORE UPDATE ON academy_chart_attempts
WHEN OLD.result IS NOT NULL OR NEW.tenant_id IS NOT OLD.tenant_id
 OR NEW.user_id IS NOT OLD.user_id OR NEW.id IS NOT OLD.id
 OR NEW.exercise_id IS NOT OLD.exercise_id OR NEW.course_id IS NOT OLD.course_id
 OR NEW.attempt_no IS NOT OLD.attempt_no OR NEW.snapshot IS NOT OLD.snapshot
 OR NEW.created_ms IS NOT OLD.created_ms OR NEW.expires_ms IS NOT OLD.expires_ms
 OR NEW.result IS NULL OR NEW.evidence IS NULL
BEGIN SELECT RAISE(ABORT,'Academy chart presentation and grade are immutable'); END;
