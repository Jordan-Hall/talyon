CREATE TABLE academy_attempts (
 tenant_id TEXT NOT NULL,
 user_id INTEGER NOT NULL,
 id TEXT NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('Quiz','Risk')),
 quiz_id TEXT NOT NULL,
 course_id TEXT NOT NULL,
 attempt_no INTEGER NOT NULL CHECK(attempt_no>0),
 snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
 created_ms INTEGER NOT NULL CHECK(created_ms>=0),
 expires_ms INTEGER NOT NULL CHECK(expires_ms>created_ms),
 result TEXT CHECK(result IS NULL OR json_valid(result)),
 PRIMARY KEY(tenant_id,user_id,id),
 FOREIGN KEY(tenant_id,user_id) REFERENCES academy_learners(tenant_id,user_id) ON DELETE CASCADE
);
CREATE TRIGGER academy_attempt_snapshot_immutable BEFORE UPDATE ON academy_attempts
WHEN OLD.result IS NOT NULL OR NEW.tenant_id IS NOT OLD.tenant_id
 OR NEW.user_id IS NOT OLD.user_id OR NEW.id IS NOT OLD.id
 OR NEW.kind IS NOT OLD.kind OR NEW.quiz_id IS NOT OLD.quiz_id
 OR NEW.course_id IS NOT OLD.course_id OR NEW.attempt_no IS NOT OLD.attempt_no
 OR NEW.snapshot IS NOT OLD.snapshot OR NEW.created_ms IS NOT OLD.created_ms
 OR NEW.expires_ms IS NOT OLD.expires_ms OR NEW.result IS NULL
BEGIN SELECT RAISE(ABORT,'Academy attempt snapshot is immutable'); END;
CREATE TABLE academy_live_facts (
 tenant_id TEXT NOT NULL,
 user_id INTEGER NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('quiz','risk','assessment')),
 id TEXT NOT NULL,
 payload TEXT NOT NULL CHECK(json_valid(payload)),
 PRIMARY KEY(tenant_id,user_id,kind,id),
 FOREIGN KEY(tenant_id,user_id) REFERENCES academy_learners(tenant_id,user_id) ON DELETE CASCADE
);
CREATE TRIGGER academy_live_fact_immutable BEFORE UPDATE ON academy_live_facts
BEGIN SELECT RAISE(ABORT,'Academy graded fact is immutable'); END;
