-- Authoring revisions change with every payload change, including a later import.
-- A stale full-field editor therefore cannot overwrite an intervening author.
INSERT OR IGNORE INTO role_caps (role_id, cap)
SELECT id, 'academy.manage' FROM roles WHERE builtin = 1 AND key = 'admin';
CREATE TABLE academy_cms_revisions (
    tenant_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    source_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (typeof(revision) = 'integer' AND revision > 0),
    PRIMARY KEY (tenant_id, kind, source_id),
    FOREIGN KEY (tenant_id, kind, source_id) REFERENCES academy_records(tenant_id, kind, source_id) ON DELETE CASCADE
);
INSERT INTO academy_cms_revisions SELECT tenant_id, kind, source_id, 1 FROM academy_records;
CREATE TRIGGER academy_record_initial_revision AFTER INSERT ON academy_records
BEGIN
    INSERT INTO academy_cms_revisions VALUES (NEW.tenant_id, NEW.kind, NEW.source_id, 1);
END;
CREATE TRIGGER academy_record_revision AFTER UPDATE OF payload ON academy_records
WHEN NEW.payload IS NOT OLD.payload
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = NEW.tenant_id AND kind = NEW.kind AND source_id = NEW.source_id;
END;

-- One durable receipt per caller-generated command. Receipts are historical
-- outcomes, not a projection of whichever content happens to exist now.
CREATE TABLE academy_cms_commands (
    tenant_id TEXT NOT NULL REFERENCES tenants(id),
    command_id TEXT NOT NULL CHECK (length(command_id) = 36),
    actor_id INTEGER NOT NULL REFERENCES users(id),
    action TEXT NOT NULL CHECK (action IN ('create','update','publish','unpublish')),
    kind TEXT NOT NULL CHECK (kind IN ('course','module','lesson','quiz','chart_exercise','video','blog_post')),
    source_id TEXT NOT NULL,
    request_hash TEXT NOT NULL CHECK (length(request_hash) = 64),
    reviewed_revision INTEGER CHECK (reviewed_revision > 0),
    resulting_revision INTEGER NOT NULL CHECK (resulting_revision > 0),
    result TEXT NOT NULL CHECK (json_valid(result) AND json_type(result) = 'object'),
    at_ms INTEGER NOT NULL CHECK (typeof(at_ms) = 'integer' AND at_ms BETWEEN 0 AND 9007199254740991),
    PRIMARY KEY (tenant_id, command_id)
);
CREATE TRIGGER academy_cms_command_immutable BEFORE UPDATE ON academy_cms_commands
BEGIN SELECT RAISE(ABORT, 'Academy authoring receipts are immutable'); END;
CREATE TRIGGER academy_cms_command_no_delete BEFORE DELETE ON academy_cms_commands
BEGIN SELECT RAISE(ABORT, 'Academy authoring receipts are immutable'); END;
