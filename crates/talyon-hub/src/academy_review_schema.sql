CREATE TABLE academy_risk_reviews (
 tenant_id TEXT NOT NULL,
 user_id INTEGER NOT NULL,
 attempt_id TEXT NOT NULL,
 actor_id INTEGER NOT NULL REFERENCES users(id),
 cleared_ms INTEGER NOT NULL CHECK(cleared_ms>=0),
 note TEXT CHECK(note IS NULL OR length(note)<=4096),
 PRIMARY KEY(tenant_id,user_id,attempt_id),
 FOREIGN KEY(tenant_id,user_id) REFERENCES academy_learners(tenant_id,user_id) ON DELETE CASCADE
);
CREATE TRIGGER academy_risk_review_immutable BEFORE UPDATE ON academy_risk_reviews
BEGIN SELECT RAISE(ABORT,'Academy risk review is immutable'); END;
CREATE TRIGGER academy_risk_review_actor_brand BEFORE INSERT ON academy_risk_reviews
WHEN (SELECT tenant_id FROM users WHERE id=NEW.actor_id) IS NOT NEW.tenant_id
BEGIN SELECT RAISE(ABORT,'Academy risk review requires brand actor'); END;
