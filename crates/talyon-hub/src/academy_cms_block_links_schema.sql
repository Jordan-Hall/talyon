-- Changes to a block's normalized reference also invalidate its parent editor.
CREATE TRIGGER academy_cms_block_links_insert_revision AFTER INSERT ON academy_links
WHEN NEW.parent_kind = 'lesson_block'
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = NEW.tenant_id AND kind = 'lesson' AND source_id IN
      (SELECT parent_id FROM academy_children WHERE tenant_id = NEW.tenant_id
       AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = NEW.parent_id);
END;
CREATE TRIGGER academy_cms_block_links_delete_revision AFTER DELETE ON academy_links
WHEN OLD.parent_kind = 'lesson_block'
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE tenant_id = OLD.tenant_id AND kind = 'lesson' AND source_id IN
      (SELECT parent_id FROM academy_children WHERE tenant_id = OLD.tenant_id
       AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = OLD.parent_id);
END;
CREATE TRIGGER academy_cms_block_links_update_revision AFTER UPDATE ON academy_links
WHEN NEW.tenant_id IS NOT OLD.tenant_id OR NEW.parent_kind IS NOT OLD.parent_kind
  OR NEW.parent_id IS NOT OLD.parent_id OR NEW.relation IS NOT OLD.relation
  OR NEW.target_kind IS NOT OLD.target_kind OR NEW.target_id IS NOT OLD.target_id
BEGIN
    UPDATE academy_cms_revisions SET revision = revision + 1
    WHERE kind = 'lesson' AND
      ((OLD.parent_kind = 'lesson_block' AND tenant_id = OLD.tenant_id AND source_id IN
        (SELECT parent_id FROM academy_children WHERE tenant_id = OLD.tenant_id
         AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = OLD.parent_id))
       OR (NEW.parent_kind = 'lesson_block' AND tenant_id = NEW.tenant_id AND source_id IN
        (SELECT parent_id FROM academy_children WHERE tenant_id = NEW.tenant_id
         AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = NEW.parent_id)));
END;
