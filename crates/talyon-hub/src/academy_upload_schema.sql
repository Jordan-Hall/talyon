-- Server-assigned upload keys become authoring assets only after signed HEAD
-- confirms the stored object. No presigned URLs or credentials are persisted.
CREATE TABLE academy_media_uploads (
 tenant_id TEXT NOT NULL REFERENCES tenants(id),
 id TEXT NOT NULL CHECK(length(id)=36),
 actor_id INTEGER NOT NULL REFERENCES users(id),
 purpose TEXT NOT NULL CHECK(purpose IN ('LessonImage','BlogImage','Mt5Screenshot','VideoSelfHosted')),
 storage_key TEXT NOT NULL,
 content_type TEXT NOT NULL,
 max_bytes INTEGER NOT NULL CHECK(max_bytes>0),
 storage_binding TEXT NOT NULL CHECK(length(storage_binding)=64),
 created_ms INTEGER NOT NULL CHECK(created_ms BETWEEN 0 AND 9007199254740991),
 expires_ms INTEGER NOT NULL CHECK(expires_ms>created_ms AND expires_ms<=9007199254740991),
 bytes INTEGER CHECK(bytes>0 AND bytes<=max_bytes),
 verified_ms INTEGER CHECK(verified_ms BETWEEN 0 AND 9007199254740991),
 PRIMARY KEY(tenant_id,id),
 UNIQUE(storage_key),
 CHECK((bytes IS NULL)=(verified_ms IS NULL))
);
CREATE TRIGGER academy_media_upload_actor BEFORE INSERT ON academy_media_uploads
WHEN NOT EXISTS(SELECT 1 FROM users u JOIN tenants t ON t.id=u.tenant_id
 WHERE u.id=NEW.actor_id AND (u.tenant_id=NEW.tenant_id OR t.platform=1))
BEGIN SELECT RAISE(ABORT,'Academy upload actor belongs to another tenant'); END;
CREATE TRIGGER academy_media_upload_identity BEFORE UPDATE ON academy_media_uploads
WHEN NEW.tenant_id IS NOT OLD.tenant_id OR NEW.id IS NOT OLD.id
 OR NEW.actor_id IS NOT OLD.actor_id OR NEW.purpose IS NOT OLD.purpose
 OR NEW.storage_key IS NOT OLD.storage_key OR NEW.content_type IS NOT OLD.content_type
 OR NEW.max_bytes IS NOT OLD.max_bytes OR NEW.storage_binding IS NOT OLD.storage_binding
 OR NEW.created_ms IS NOT OLD.created_ms OR NEW.expires_ms IS NOT OLD.expires_ms
 OR OLD.bytes IS NOT NULL OR NEW.bytes IS NULL OR NEW.verified_ms IS NULL
BEGIN SELECT RAISE(ABORT,'Academy upload identity and confirmation are immutable'); END;
CREATE TABLE academy_media_upload_commands (
 tenant_id TEXT NOT NULL,
 command_id TEXT NOT NULL CHECK(length(command_id)=36),
 actor_id INTEGER NOT NULL REFERENCES users(id),
 upload_id TEXT NOT NULL,
 action TEXT NOT NULL CHECK(action IN ('issue','confirm')),
 request_hash TEXT NOT NULL CHECK(length(request_hash)=64),
 result TEXT NOT NULL CHECK(json_valid(result) AND json_type(result)='object'),
 at_ms INTEGER NOT NULL CHECK(at_ms BETWEEN 0 AND 9007199254740991),
 PRIMARY KEY(tenant_id,command_id),
 FOREIGN KEY(tenant_id,upload_id) REFERENCES academy_media_uploads(tenant_id,id)
);
CREATE TRIGGER academy_media_upload_command_actor BEFORE INSERT ON academy_media_upload_commands
WHEN NOT EXISTS(SELECT 1 FROM users u JOIN tenants t ON t.id=u.tenant_id
 WHERE u.id=NEW.actor_id AND (u.tenant_id=NEW.tenant_id OR t.platform=1))
BEGIN SELECT RAISE(ABORT,'Academy upload command actor belongs to another tenant'); END;
CREATE TRIGGER academy_media_upload_command_immutable BEFORE UPDATE ON academy_media_upload_commands
BEGIN SELECT RAISE(ABORT,'Academy upload command receipts are immutable'); END;
CREATE TRIGGER academy_media_upload_command_delete BEFORE DELETE ON academy_media_upload_commands
BEGIN SELECT RAISE(ABORT,'Academy upload command receipts are immutable'); END;
