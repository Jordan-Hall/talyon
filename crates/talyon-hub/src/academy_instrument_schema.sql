CREATE TABLE academy_instruments (
 tenant_id TEXT NOT NULL REFERENCES tenants(id),
 version INTEGER NOT NULL CHECK(version>0),
 payload TEXT NOT NULL CHECK(json_valid(payload) AND json_type(payload)='object'),
 approved_by INTEGER NOT NULL REFERENCES users(id),
 approved_ms INTEGER NOT NULL CHECK(approved_ms>=0),
 PRIMARY KEY(tenant_id,version)
);
CREATE TRIGGER academy_instrument_immutable BEFORE UPDATE ON academy_instruments
BEGIN SELECT RAISE(ABORT,'Academy instrument versions are immutable'); END;
CREATE TRIGGER academy_instrument_approval_insert BEFORE INSERT ON academy_instruments
WHEN (SELECT tenant_id FROM users WHERE id=NEW.approved_by) IS NOT NEW.tenant_id
BEGIN SELECT RAISE(ABORT,'Academy instrument approval crosses brands'); END;
