-- A brand-owned Academy: the reseller tree, courses a brand shares with the
-- brands below it, the shared courses a brand offers its own members, the
-- risk gate switch and the brand's own learning path order.

-- ---- the reseller tree ----------------------------------------------------------
-- Every brand but the platform has a parent; until now that was always the
-- platform. Set once, when the brand is made, and never moved.
ALTER TABLE tenants ADD COLUMN parent_id TEXT REFERENCES tenants(id);
UPDATE tenants SET parent_id = (SELECT id FROM tenants WHERE platform = 1) WHERE platform = 0;
-- Every (brand, ancestor) pair, kept by the triggers below, so a trigger can
-- ask "is X above Y" without a recursive query (SQLite triggers cannot use WITH).
CREATE TABLE tenant_ancestors (
    tenant_id   TEXT NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    ancestor_id TEXT NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    PRIMARY KEY (tenant_id, ancestor_id),
    CHECK (tenant_id <> ancestor_id)
);
INSERT INTO tenant_ancestors SELECT id, parent_id FROM tenants WHERE parent_id IS NOT NULL;
CREATE TRIGGER tenants_parent_valid BEFORE INSERT ON tenants
WHEN (NEW.platform = 1 AND NEW.parent_id IS NOT NULL) OR NEW.parent_id = NEW.id
BEGIN SELECT RAISE(ABORT, 'the platform has no parent and a brand is not its own parent'); END;
-- A brand made without a parent sits under the platform.
CREATE TRIGGER tenants_tree_insert AFTER INSERT ON tenants WHEN NEW.platform = 0
BEGIN
    UPDATE tenants SET parent_id = (SELECT id FROM tenants WHERE platform = 1) WHERE id = NEW.id AND parent_id IS NULL;
    INSERT INTO tenant_ancestors SELECT NEW.id, parent_id FROM tenants WHERE id = NEW.id AND parent_id IS NOT NULL;
    INSERT OR IGNORE INTO tenant_ancestors SELECT NEW.id, a.ancestor_id FROM tenant_ancestors a
     WHERE a.tenant_id = (SELECT parent_id FROM tenants WHERE id = NEW.id);
END;
CREATE TRIGGER tenants_parent_fixed BEFORE UPDATE OF parent_id ON tenants
WHEN OLD.parent_id IS NOT NULL AND NEW.parent_id IS NOT OLD.parent_id
BEGIN SELECT RAISE(ABORT, 'a brand keeps the parent it was made under'); END;

-- ---- Academy settings -------------------------------------------------------------
-- The risk gate: on, every course but the risk foundation waits for the
-- member to clear it. Off for every brand by default; on for The Trading
-- Field Guide (tenant `tfg`), whose courses promise it.
ALTER TABLE tenants ADD COLUMN academy_risk_gate INTEGER NOT NULL DEFAULT 0 CHECK (academy_risk_gate IN (0, 1));
UPDATE tenants SET academy_risk_gate = 1 WHERE id = 'tfg';
CREATE TRIGGER tenants_tfg_risk_gate AFTER INSERT ON tenants WHEN NEW.id = 'tfg'
BEGIN UPDATE tenants SET academy_risk_gate = 1 WHERE id = NEW.id; END;

-- ---- shared courses ---------------------------------------------------------------
-- A course its brand lets the brands below it offer. The course stays the
-- owner's: they keep editing it, and offering brands read it where it is.
-- The risk foundation is each brand's own and is never shared.
CREATE TABLE academy_course_shares (
    owner_tenant TEXT NOT NULL,
    kind         TEXT NOT NULL DEFAULT 'course' CHECK (kind = 'course'),
    course_id    TEXT NOT NULL CHECK (course_id <> 'course:risk_foundation'),
    actor_id     INTEGER NOT NULL REFERENCES users(id),
    shared_ms    INTEGER NOT NULL CHECK (shared_ms >= 0),
    PRIMARY KEY (owner_tenant, course_id),
    FOREIGN KEY (owner_tenant, kind, course_id) REFERENCES academy_records(tenant_id, kind, source_id) ON DELETE CASCADE
);
CREATE TRIGGER academy_course_share_actor BEFORE INSERT ON academy_course_shares
WHEN NOT EXISTS (SELECT 1 FROM users u JOIN tenants t ON t.id = u.tenant_id
 WHERE u.id = NEW.actor_id AND (u.tenant_id = NEW.owner_tenant OR t.platform = 1))
BEGIN SELECT RAISE(ABORT, 'a course is shared by its own brand'); END;
CREATE TRIGGER academy_course_share_fixed BEFORE UPDATE ON academy_course_shares
BEGIN SELECT RAISE(ABORT, 'a share is withdrawn and made again, never moved'); END;

-- A shared course a brand offers its members. Withdrawing deletes the row;
-- members keep their progress, which comes back if the course is offered again.
-- Unsharing removes every offer of the course.
CREATE TABLE academy_course_offers (
    tenant_id    TEXT NOT NULL REFERENCES tenants(id),
    owner_tenant TEXT NOT NULL,
    course_id    TEXT NOT NULL,
    actor_id     INTEGER NOT NULL REFERENCES users(id),
    offered_ms   INTEGER NOT NULL CHECK (offered_ms >= 0),
    PRIMARY KEY (tenant_id, owner_tenant, course_id),
    FOREIGN KEY (owner_tenant, course_id) REFERENCES academy_course_shares(owner_tenant, course_id) ON DELETE CASCADE,
    CHECK (tenant_id <> owner_tenant)
);
CREATE INDEX academy_course_offers_owner ON academy_course_offers(owner_tenant, course_id);
-- Only a brand below the owner (a reseller at any depth) may offer its course.
CREATE TRIGGER academy_course_offer_below_owner BEFORE INSERT ON academy_course_offers
WHEN NOT EXISTS (SELECT 1 FROM tenant_ancestors WHERE tenant_id = NEW.tenant_id AND ancestor_id = NEW.owner_tenant)
BEGIN SELECT RAISE(ABORT, 'a brand offers only courses shared by a brand above it'); END;
CREATE TRIGGER academy_course_offer_actor BEFORE INSERT ON academy_course_offers
WHEN NOT EXISTS (SELECT 1 FROM users u JOIN tenants t ON t.id = u.tenant_id
 WHERE u.id = NEW.actor_id AND (u.tenant_id = NEW.tenant_id OR t.platform = 1))
BEGIN SELECT RAISE(ABORT, 'a course is offered by the offering brand'); END;
CREATE TRIGGER academy_course_offer_fixed BEFORE UPDATE ON academy_course_offers
BEGIN SELECT RAISE(ABORT, 'an offer is withdrawn and made again, never moved'); END;

-- ---- the brand's learning path order ----------------------------------------------
-- Positions for the brand's own courses (owner_tenant = tenant_id) and the
-- shared courses it offers. A course not listed follows the listed ones.
-- Prerequisites still come first. No foreign key: a read skips what is gone.
CREATE TABLE academy_path_order (
    tenant_id    TEXT NOT NULL REFERENCES tenants(id),
    position     INTEGER NOT NULL CHECK (position >= 0),
    owner_tenant TEXT NOT NULL,
    course_id    TEXT NOT NULL CHECK (length(course_id) BETWEEN 1 AND 512),
    PRIMARY KEY (tenant_id, owner_tenant, course_id),
    UNIQUE (tenant_id, position)
);

-- ---- progress in an offered course ------------------------------------------------
-- Progress is the member's, in the member's brand, for a lesson of their
-- brand or of a course their brand offers.
DROP TRIGGER academy_progress_lesson_insert;
CREATE TRIGGER academy_progress_lesson_insert BEFORE INSERT ON academy_progress
WHEN NOT EXISTS (SELECT 1 FROM academy_records WHERE tenant_id = NEW.tenant_id AND kind = 'lesson' AND source_id = NEW.lesson_id)
 AND NOT EXISTS (SELECT 1 FROM academy_course_offers o
   JOIN academy_children cm ON cm.tenant_id = o.owner_tenant AND cm.parent_kind = 'course' AND cm.parent_id = o.course_id
   JOIN academy_children ml ON ml.tenant_id = o.owner_tenant AND ml.parent_kind = 'module' AND ml.parent_id = cm.child_id
  WHERE o.tenant_id = NEW.tenant_id AND ml.child_kind = 'lesson' AND ml.child_id = NEW.lesson_id)
BEGIN SELECT RAISE(ABORT, 'Academy progress lesson missing'); END;
