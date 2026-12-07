CREATE TABLE academy_progress (
 tenant_id TEXT NOT NULL,
 user_id INTEGER NOT NULL,
 lesson_id TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('InProgress','Completed')),
 started_ms INTEGER NOT NULL CHECK(started_ms>=0),
 completed_ms INTEGER CHECK(completed_ms>=started_ms),
 last_position INTEGER CHECK(last_position>=0 AND last_position<=4294967295),
 updated_ms INTEGER NOT NULL CHECK(updated_ms>=started_ms),
 PRIMARY KEY(tenant_id,user_id,lesson_id),
 FOREIGN KEY(tenant_id,user_id) REFERENCES academy_learners(tenant_id,user_id) ON DELETE CASCADE,
 CHECK((state='Completed')=(completed_ms IS NOT NULL))
);
CREATE TRIGGER academy_progress_lesson_insert BEFORE INSERT ON academy_progress
WHEN NOT EXISTS(SELECT 1 FROM academy_records WHERE tenant_id=NEW.tenant_id AND kind='lesson' AND source_id=NEW.lesson_id)
BEGIN SELECT RAISE(ABORT,'Academy progress lesson missing'); END;
