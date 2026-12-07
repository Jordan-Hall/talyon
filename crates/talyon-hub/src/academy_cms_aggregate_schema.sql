-- A lesson/quiz editor reviews its ordered child content, not just parent JSON.
CREATE TRIGGER academy_cms_child_payload_revision AFTER UPDATE OF payload ON academy_records
WHEN NEW.payload IS NOT OLD.payload AND NEW.kind IN ('lesson_block','quiz_question')
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = NEW.tenant_id AND (kind, source_id) IN
      (SELECT parent_kind, parent_id FROM academy_children
       WHERE tenant_id = NEW.tenant_id AND child_kind = NEW.kind AND child_id = NEW.source_id);
END;
CREATE TRIGGER academy_cms_children_insert_revision AFTER INSERT ON academy_children
WHEN NEW.parent_kind IN ('lesson','quiz')
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = NEW.tenant_id AND kind = NEW.parent_kind AND source_id = NEW.parent_id;
END;
CREATE TRIGGER academy_cms_children_delete_revision AFTER DELETE ON academy_children
WHEN OLD.parent_kind IN ('lesson','quiz')
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = OLD.tenant_id AND kind = OLD.parent_kind AND source_id = OLD.parent_id;
END;
CREATE TRIGGER academy_cms_children_update_revision AFTER UPDATE ON academy_children
WHEN NEW.tenant_id IS NOT OLD.tenant_id OR NEW.parent_kind IS NOT OLD.parent_kind
  OR NEW.parent_id IS NOT OLD.parent_id OR NEW.position IS NOT OLD.position
  OR NEW.child_kind IS NOT OLD.child_kind OR NEW.child_id IS NOT OLD.child_id
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE (kind IN ('lesson','quiz')) AND
      ((tenant_id = OLD.tenant_id AND kind = OLD.parent_kind AND source_id = OLD.parent_id)
       OR (tenant_id = NEW.tenant_id AND kind = NEW.parent_kind AND source_id = NEW.parent_id));
END;
CREATE TRIGGER academy_cms_links_insert_revision AFTER INSERT ON academy_links
WHEN NEW.parent_kind = 'lesson'
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = NEW.tenant_id AND kind = 'lesson' AND source_id = NEW.parent_id;
END;
CREATE TRIGGER academy_cms_links_delete_revision AFTER DELETE ON academy_links
WHEN OLD.parent_kind = 'lesson'
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = OLD.tenant_id AND kind = 'lesson' AND source_id = OLD.parent_id;
END;
CREATE TRIGGER academy_cms_links_update_revision AFTER UPDATE ON academy_links
WHEN NEW.tenant_id IS NOT OLD.tenant_id OR NEW.parent_kind IS NOT OLD.parent_kind
  OR NEW.parent_id IS NOT OLD.parent_id OR NEW.relation IS NOT OLD.relation
  OR NEW.target_kind IS NOT OLD.target_kind OR NEW.target_id IS NOT OLD.target_id
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE kind = 'lesson' AND
      ((tenant_id = OLD.tenant_id AND OLD.parent_kind = 'lesson' AND source_id = OLD.parent_id)
       OR (tenant_id = NEW.tenant_id AND NEW.parent_kind = 'lesson' AND source_id = NEW.parent_id));
END;
