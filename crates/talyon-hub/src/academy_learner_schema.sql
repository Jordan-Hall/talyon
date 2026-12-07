CREATE TABLE academy_learners (
 tenant_id TEXT NOT NULL REFERENCES tenants(id),
 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 origin TEXT NOT NULL CHECK(origin IN ('new','legacy')),
 source_user TEXT,
 manifest TEXT NOT NULL CHECK(json_valid(manifest)),
 imported_ms INTEGER NOT NULL CHECK(imported_ms>=0),
 PRIMARY KEY(tenant_id,user_id),
 CHECK((origin='new' AND source_user IS NULL) OR (origin='legacy' AND length(source_user)>0)),
 FOREIGN KEY(tenant_id,source_user) REFERENCES academy_identities(tenant_id,source_user)
);
CREATE TRIGGER academy_learner_brand_insert BEFORE INSERT ON academy_learners
WHEN (SELECT tenant_id FROM users WHERE id=NEW.user_id) IS NOT NEW.tenant_id
 OR (NEW.origin='legacy' AND (SELECT user_id FROM academy_identities WHERE tenant_id=NEW.tenant_id AND source_user=NEW.source_user) IS NOT NEW.user_id)
 OR (NEW.origin='new' AND EXISTS(SELECT 1 FROM academy_identities WHERE tenant_id=NEW.tenant_id AND user_id=NEW.user_id))
BEGIN SELECT RAISE(ABORT,'academy learner identity mismatch'); END;
CREATE TRIGGER academy_learner_brand_move BEFORE UPDATE OF tenant_id ON users
WHEN EXISTS(SELECT 1 FROM academy_learners WHERE user_id=OLD.id AND tenant_id IS NOT NEW.tenant_id)
BEGIN SELECT RAISE(ABORT,'academy learner prevents cross-brand move'); END;
CREATE TRIGGER academy_new_learner_legacy_mapping BEFORE INSERT ON academy_identities
WHEN EXISTS(SELECT 1 FROM academy_learners WHERE tenant_id=NEW.tenant_id AND user_id=NEW.user_id AND origin='new')
BEGIN SELECT RAISE(ABORT,'legacy mapping conflicts with new Academy enrollment'); END;
CREATE TRIGGER academy_new_learner_legacy_mapping_update BEFORE UPDATE ON academy_identities
WHEN EXISTS(SELECT 1 FROM academy_learners WHERE tenant_id=NEW.tenant_id AND user_id=NEW.user_id AND origin='new')
BEGIN SELECT RAISE(ABORT,'legacy mapping conflicts with new Academy enrollment'); END;
CREATE TRIGGER academy_imported_learner_identity_update BEFORE UPDATE ON academy_identities
WHEN EXISTS(SELECT 1 FROM academy_learners WHERE tenant_id=OLD.tenant_id AND source_user=OLD.source_user AND user_id IS NOT NEW.user_id)
BEGIN SELECT RAISE(ABORT,'imported Academy learner identity is immutable'); END;
CREATE TABLE academy_learner_facts (
 tenant_id TEXT NOT NULL,
 user_id INTEGER NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('progress','risk','quiz','chart','assessment','override')),
 source_id TEXT NOT NULL CHECK(length(source_id)>0),
 payload TEXT NOT NULL CHECK(json_valid(payload) AND json_type(payload)='object'),
 PRIMARY KEY(tenant_id,user_id,kind,source_id),
 FOREIGN KEY(tenant_id,user_id) REFERENCES academy_learners(tenant_id,user_id) ON DELETE CASCADE
);
CREATE TRIGGER academy_learner_snapshot_immutable BEFORE UPDATE ON academy_learners
BEGIN SELECT RAISE(ABORT,'academy imported manifest is immutable'); END;
CREATE TRIGGER academy_learner_fact_immutable BEFORE UPDATE ON academy_learner_facts
BEGIN SELECT RAISE(ABORT,'academy imported fact is immutable'); END;
