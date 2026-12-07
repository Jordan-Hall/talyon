-- The hub store's rules for Academy content: records, children, links, CMS revisions and commands, media uploads, imports: SQLite's CHECKs and triggers as
-- SurrealDB events. Store database only, applied after 010 and 011 (see there).
--
-- Sources: academy_schema.sql, academy_links_schema.sql, academy_cms_schema.sql,
-- academy_cms_aggregate_schema.sql, academy_cms_block_links_schema.sql and
-- academy_upload_schema.sql. Foreign keys (tenant scope included: every
-- reference carries its tenant) are generated in 010.
--
-- Rules that write elsewhere (the revision counters) start their WHEN with
-- `!$gd_copying`. So do the refusals of any UPDATE or DELETE of an immutable
-- row: `gd-hub migrate-to-surreal` rewrites rows it already copied (UPDATE …
-- CONTENT with the same values) when it runs again, and SQLite, the source,
-- already kept them immutable.

-- ---- academy_records ------------------------------------------------------------
-- CHECKs: kind, a non-empty source id, a JSON object payload, imported_ms >= 0.
DEFINE EVENT OVERWRITE academy_records_check ON TABLE academy_records WHEN $event IN ["CREATE", "UPDATE"] AND (
    $after.kind NOTINSIDE ['course', 'module', 'lesson', 'lesson_block', 'quiz', 'quiz_question', 'chart_exercise', 'video', 'blog_post']
    OR string::len($after.source_id) = 0
    OR $after.imported_ms < 0
    OR (($event = "CREATE" OR $before.payload != $after.payload) AND !type::is_object(encoding::json::decode($after.payload)))
) THEN {
    THROW "CHECK constraint failed: academy_records";
};

-- academy_record_initial_revision: every record starts at revision 1.
DEFINE EVENT OVERWRITE academy_record_initial_revision ON TABLE academy_records WHEN !$gd_copying AND $event = "CREATE" THEN {
    CREATE academy_cms_revisions SET tenant_id = $after.tenant_id, kind = $after.kind, source_id = $after.source_id, revision = 1;
};
-- academy_record_revision: a changed payload advances its record's revision.
DEFINE EVENT OVERWRITE academy_record_revision ON TABLE academy_records WHEN !$gd_copying AND $event = "UPDATE" AND $before.payload != $after.payload THEN {
    UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $after.tenant_id AND kind = $after.kind AND source_id = $after.source_id;
};
-- academy_cms_child_payload_revision: a changed block or question advances the
-- lesson or quiz that holds it.
DEFINE EVENT OVERWRITE academy_cms_child_payload_revision ON TABLE academy_records WHEN !$gd_copying AND $event = "UPDATE"
    AND $before.payload != $after.payload AND $after.kind IN ['lesson_block', 'quiz_question'] THEN {
    FOR $p IN (SELECT VALUE [parent_kind, parent_id] FROM academy_children WHERE tenant_id = $after.tenant_id AND child_kind = $after.kind AND child_id = $after.source_id) {
        UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $after.tenant_id AND kind = $p[0] AND source_id = $p[1];
    };
};

-- ---- academy_cms_revisions -------------------------------------------------------
DEFINE EVENT OVERWRITE academy_cms_revisions_check ON TABLE academy_cms_revisions WHEN $event IN ["CREATE", "UPDATE"] AND $after.revision <= 0 THEN {
    THROW "CHECK constraint failed: academy_cms_revisions";
};

-- ---- academy_children ------------------------------------------------------------
-- CHECKs: position >= 0; a course holds modules, a module lessons, a lesson
-- blocks and a quiz questions.
DEFINE EVENT OVERWRITE academy_children_check ON TABLE academy_children WHEN $event IN ["CREATE", "UPDATE"] AND (
    $after.position < 0
    OR [$after.parent_kind, $after.child_kind] NOTINSIDE [['course', 'module'], ['module', 'lesson'], ['lesson', 'lesson_block'], ['quiz', 'quiz_question']]
) THEN {
    THROW "CHECK constraint failed: academy_children";
};
-- academy_cms_children_{insert,delete,update}_revision: a lesson's or quiz's
-- ordered children are part of what its editor reviewed.
DEFINE EVENT OVERWRITE academy_cms_children_insert_revision ON TABLE academy_children WHEN !$gd_copying AND $event = "CREATE"
    AND $after.parent_kind IN ['lesson', 'quiz'] THEN {
    UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $after.tenant_id AND kind = $after.parent_kind AND source_id = $after.parent_id;
};
DEFINE EVENT OVERWRITE academy_cms_children_delete_revision ON TABLE academy_children WHEN !$gd_copying AND $event = "DELETE"
    AND $before.parent_kind IN ['lesson', 'quiz'] THEN {
    UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $before.tenant_id AND kind = $before.parent_kind AND source_id = $before.parent_id;
};
DEFINE EVENT OVERWRITE academy_cms_children_update_revision ON TABLE academy_children WHEN !$gd_copying AND $event = "UPDATE" AND (
    $before.tenant_id != $after.tenant_id OR $before.parent_kind != $after.parent_kind OR $before.parent_id != $after.parent_id
    OR $before.position != $after.position OR $before.child_kind != $after.child_kind OR $before.child_id != $after.child_id
) THEN {
    -- One UPDATE in SQLite: a parent named both before and after advances once.
    FOR $k IN array::distinct([[$before.tenant_id, $before.parent_kind, $before.parent_id], [$after.tenant_id, $after.parent_kind, $after.parent_id]]) {
        IF $k[1] IN ['lesson', 'quiz'] {
            UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $k[0] AND kind = $k[1] AND source_id = $k[2];
        };
    };
};

-- ---- academy_links ---------------------------------------------------------------
-- CHECK (academy_links_schema.sql): a course's prerequisite is another course;
-- a lesson or block names its quiz and chart exercise; a block names its video.
DEFINE EVENT OVERWRITE academy_links_check ON TABLE academy_links WHEN $event IN ["CREATE", "UPDATE"] AND !(
    ($after.relation = 'prerequisite' AND $after.parent_kind = 'course' AND $after.target_kind = 'course' AND $after.parent_id != $after.target_id)
    OR ($after.relation = 'quiz' AND $after.parent_kind IN ['lesson', 'lesson_block'] AND $after.target_kind = 'quiz')
    OR ($after.relation = 'chart_exercise' AND $after.parent_kind IN ['lesson', 'lesson_block'] AND $after.target_kind = 'chart_exercise')
    OR ($after.relation = 'video' AND $after.parent_kind = 'lesson_block' AND $after.target_kind = 'video')
) THEN {
    THROW "CHECK constraint failed: academy_links";
};
-- academy_cms_links_{insert,delete,update}_revision: a lesson's own quiz and
-- chart exercise references.
DEFINE EVENT OVERWRITE academy_cms_links_insert_revision ON TABLE academy_links WHEN !$gd_copying AND $event = "CREATE"
    AND $after.parent_kind = 'lesson' THEN {
    UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $after.tenant_id AND kind = 'lesson' AND source_id = $after.parent_id;
};
DEFINE EVENT OVERWRITE academy_cms_links_delete_revision ON TABLE academy_links WHEN !$gd_copying AND $event = "DELETE"
    AND $before.parent_kind = 'lesson' THEN {
    UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $before.tenant_id AND kind = 'lesson' AND source_id = $before.parent_id;
};
DEFINE EVENT OVERWRITE academy_cms_links_update_revision ON TABLE academy_links WHEN !$gd_copying AND $event = "UPDATE" AND (
    $before.tenant_id != $after.tenant_id OR $before.parent_kind != $after.parent_kind OR $before.parent_id != $after.parent_id
    OR $before.relation != $after.relation OR $before.target_kind != $after.target_kind OR $before.target_id != $after.target_id
) THEN {
    LET $old = IF $before.parent_kind = 'lesson' { [[$before.tenant_id, $before.parent_id]] } ELSE { [] };
    LET $new = IF $after.parent_kind = 'lesson' { [[$after.tenant_id, $after.parent_id]] } ELSE { [] };
    FOR $k IN array::union($old, $new) {
        UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $k[0] AND kind = 'lesson' AND source_id = $k[1];
    };
};
-- academy_cms_block_links_{insert,delete,update}_revision: a block's references
-- advance every lesson that holds the block.
DEFINE EVENT OVERWRITE academy_cms_block_links_insert_revision ON TABLE academy_links WHEN !$gd_copying AND $event = "CREATE"
    AND $after.parent_kind = 'lesson_block' THEN {
    FOR $lesson IN (SELECT VALUE parent_id FROM academy_children WHERE tenant_id = $after.tenant_id AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = $after.parent_id) {
        UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $after.tenant_id AND kind = 'lesson' AND source_id = $lesson;
    };
};
DEFINE EVENT OVERWRITE academy_cms_block_links_delete_revision ON TABLE academy_links WHEN !$gd_copying AND $event = "DELETE"
    AND $before.parent_kind = 'lesson_block' THEN {
    FOR $lesson IN (SELECT VALUE parent_id FROM academy_children WHERE tenant_id = $before.tenant_id AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = $before.parent_id) {
        UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $before.tenant_id AND kind = 'lesson' AND source_id = $lesson;
    };
};
DEFINE EVENT OVERWRITE academy_cms_block_links_update_revision ON TABLE academy_links WHEN !$gd_copying AND $event = "UPDATE" AND (
    $before.tenant_id != $after.tenant_id OR $before.parent_kind != $after.parent_kind OR $before.parent_id != $after.parent_id
    OR $before.relation != $after.relation OR $before.target_kind != $after.target_kind OR $before.target_id != $after.target_id
) THEN {
    LET $old = IF $before.parent_kind = 'lesson_block' {
        (SELECT VALUE [tenant_id, parent_id] FROM academy_children WHERE tenant_id = $before.tenant_id AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = $before.parent_id)
    } ELSE { [] };
    LET $new = IF $after.parent_kind = 'lesson_block' {
        (SELECT VALUE [tenant_id, parent_id] FROM academy_children WHERE tenant_id = $after.tenant_id AND parent_kind = 'lesson' AND child_kind = 'lesson_block' AND child_id = $after.parent_id)
    } ELSE { [] };
    FOR $k IN array::union($old, $new) {
        UPDATE academy_cms_revisions SET revision += 1 WHERE tenant_id = $k[0] AND kind = 'lesson' AND source_id = $k[1];
    };
};

-- ---- academy_cms_commands --------------------------------------------------------
DEFINE EVENT OVERWRITE academy_cms_commands_check ON TABLE academy_cms_commands WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.command_id) != 36
    OR $after.action NOTINSIDE ['create', 'update', 'publish', 'unpublish']
    OR $after.kind NOTINSIDE ['course', 'module', 'lesson', 'quiz', 'chart_exercise', 'video', 'blog_post']
    OR string::len($after.request_hash) != 64
    OR ($after.reviewed_revision != NONE AND $after.reviewed_revision <= 0)
    OR $after.resulting_revision <= 0
    OR $after.at_ms < 0 OR $after.at_ms > 9007199254740991
    OR !type::is_object(encoding::json::decode($after.result))
) THEN {
    THROW "CHECK constraint failed: academy_cms_commands";
};
-- academy_cms_command_immutable / academy_cms_command_no_delete.
DEFINE EVENT OVERWRITE academy_cms_command_immutable ON TABLE academy_cms_commands WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "Academy authoring receipts are immutable";
};
DEFINE EVENT OVERWRITE academy_cms_command_no_delete ON TABLE academy_cms_commands WHEN !$gd_copying AND $event = "DELETE" THEN {
    THROW "Academy authoring receipts are immutable";
};

-- ---- academy_media_uploads -------------------------------------------------------
DEFINE EVENT OVERWRITE academy_media_uploads_check ON TABLE academy_media_uploads WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.ident) != 36
    OR $after.purpose NOTINSIDE ['LessonImage', 'BlogImage', 'Mt5Screenshot', 'VideoSelfHosted']
    OR $after.max_bytes <= 0
    OR string::len($after.storage_binding) != 64
    OR $after.created_ms < 0 OR $after.created_ms > 9007199254740991
    OR $after.expires_ms <= $after.created_ms OR $after.expires_ms > 9007199254740991
    OR ($after.bytes != NONE AND ($after.bytes <= 0 OR $after.bytes > $after.max_bytes))
    OR ($after.verified_ms != NONE AND ($after.verified_ms < 0 OR $after.verified_ms > 9007199254740991))
    OR (($after.bytes = NONE) != ($after.verified_ms = NONE))
) THEN {
    THROW "CHECK constraint failed: academy_media_uploads";
};
-- academy_media_upload_actor: issued by a member of the brand, or of the platform.
DEFINE EVENT OVERWRITE academy_media_upload_actor ON TABLE academy_media_uploads WHEN $event = "CREATE"
    AND count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id)
        AND (tenant_id = $after.tenant_id OR type::record('tenants', tenant_id).platform = 1) LIMIT 1) = 0 THEN {
    THROW "Academy upload actor belongs to another tenant";
};
-- academy_media_upload_identity: only a pending upload changes, and only to confirmed.
DEFINE EVENT OVERWRITE academy_media_upload_identity ON TABLE academy_media_uploads WHEN !$gd_copying AND $event = "UPDATE" AND (
    $before.tenant_id != $after.tenant_id OR $before.ident != $after.ident
    OR $before.actor_id != $after.actor_id OR $before.purpose != $after.purpose
    OR $before.storage_key != $after.storage_key OR $before.content_type != $after.content_type
    OR $before.max_bytes != $after.max_bytes OR $before.storage_binding != $after.storage_binding
    OR $before.created_ms != $after.created_ms OR $before.expires_ms != $after.expires_ms
    OR $before.bytes != NONE OR $after.bytes = NONE OR $after.verified_ms = NONE
) THEN {
    THROW "Academy upload identity and confirmation are immutable";
};

-- ---- academy_media_upload_commands -----------------------------------------------
DEFINE EVENT OVERWRITE academy_media_upload_commands_check ON TABLE academy_media_upload_commands WHEN $event IN ["CREATE", "UPDATE"] AND (
    string::len($after.command_id) != 36
    OR $after.action NOTINSIDE ['issue', 'confirm']
    OR string::len($after.request_hash) != 64
    OR $after.at_ms < 0 OR $after.at_ms > 9007199254740991
    OR !type::is_object(encoding::json::decode($after.result))
) THEN {
    THROW "CHECK constraint failed: academy_media_upload_commands";
};
DEFINE EVENT OVERWRITE academy_media_upload_command_actor ON TABLE academy_media_upload_commands WHEN $event = "CREATE"
    AND count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id)
        AND (tenant_id = $after.tenant_id OR type::record('tenants', tenant_id).platform = 1) LIMIT 1) = 0 THEN {
    THROW "Academy upload command actor belongs to another tenant";
};
DEFINE EVENT OVERWRITE academy_media_upload_command_immutable ON TABLE academy_media_upload_commands WHEN !$gd_copying AND $event = "UPDATE" THEN {
    THROW "Academy upload command receipts are immutable";
};
DEFINE EVENT OVERWRITE academy_media_upload_command_delete ON TABLE academy_media_upload_commands WHEN !$gd_copying AND $event = "DELETE" THEN {
    THROW "Academy upload command receipts are immutable";
};
