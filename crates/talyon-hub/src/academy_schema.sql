CREATE TABLE academy_identities (
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    source_user TEXT NOT NULL CHECK (length(source_user) > 0),
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    imported_ms INTEGER NOT NULL CHECK (imported_ms >= 0),
    PRIMARY KEY (tenant_id, source_user),
    UNIQUE (tenant_id, user_id)
);
CREATE TRIGGER academy_identity_brand_insert BEFORE INSERT ON academy_identities
WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT NEW.tenant_id
BEGIN SELECT RAISE(ABORT, 'academy identity crosses brands'); END;
CREATE TRIGGER academy_identity_brand_update BEFORE UPDATE ON academy_identities
WHEN (SELECT tenant_id FROM users WHERE id = NEW.user_id) IS NOT NEW.tenant_id
BEGIN SELECT RAISE(ABORT, 'academy identity crosses brands'); END;
CREATE TRIGGER academy_identity_user_brand BEFORE UPDATE OF tenant_id ON users
WHEN EXISTS (SELECT 1 FROM academy_identities WHERE user_id = OLD.id AND tenant_id IS NOT NEW.tenant_id)
BEGIN SELECT RAISE(ABORT, 'academy identity prevents a cross-brand user move'); END;

-- Source payloads preserve fields during import. Authenticated endpoints must
-- project member-safe DTOs; these records are never a public JSON response.
CREATE TABLE academy_records (
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    kind TEXT NOT NULL CHECK (kind IN ('course','module','lesson','lesson_block','quiz','quiz_question','chart_exercise','video','blog_post')),
    source_id TEXT NOT NULL CHECK (length(source_id) > 0),
    payload TEXT NOT NULL CHECK (json_valid(payload) AND json_type(payload) = 'object'),
    imported_ms INTEGER NOT NULL CHECK (imported_ms >= 0),
    PRIMARY KEY (tenant_id, kind, source_id)
);
CREATE TABLE academy_children (
    tenant_id TEXT NOT NULL,
    parent_kind TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    child_kind TEXT NOT NULL,
    child_id TEXT NOT NULL,
    PRIMARY KEY (tenant_id, parent_kind, parent_id, position),
    UNIQUE (tenant_id, parent_kind, parent_id, child_kind, child_id),
    FOREIGN KEY (tenant_id, parent_kind, parent_id) REFERENCES academy_records(tenant_id, kind, source_id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, child_kind, child_id) REFERENCES academy_records(tenant_id, kind, source_id),
    CHECK ((parent_kind = 'course' AND child_kind = 'module') OR
           (parent_kind = 'module' AND child_kind = 'lesson') OR
           (parent_kind = 'lesson' AND child_kind = 'lesson_block') OR
           (parent_kind = 'quiz' AND child_kind = 'quiz_question'))
);
CREATE TABLE academy_links (
    tenant_id TEXT NOT NULL,
    parent_kind TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    relation TEXT NOT NULL CHECK (relation IN ('prerequisite','quiz','chart_exercise')),
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    PRIMARY KEY (tenant_id, parent_kind, parent_id, relation),
    FOREIGN KEY (tenant_id, parent_kind, parent_id) REFERENCES academy_records(tenant_id, kind, source_id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, target_kind, target_id) REFERENCES academy_records(tenant_id, kind, source_id),
    CHECK ((relation = 'prerequisite' AND parent_kind = 'course' AND target_kind = 'course' AND parent_id <> target_id) OR
           (relation = 'quiz' AND parent_kind = 'lesson' AND target_kind = 'quiz') OR
           (relation = 'chart_exercise' AND parent_kind = 'lesson' AND target_kind = 'chart_exercise'))
);
