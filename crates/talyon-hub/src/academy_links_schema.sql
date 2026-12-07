ALTER TABLE academy_links RENAME TO academy_links_v15;
CREATE TABLE academy_links (
    tenant_id TEXT NOT NULL,
    parent_kind TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    relation TEXT NOT NULL CHECK (relation IN ('prerequisite','quiz','chart_exercise','video')),
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    PRIMARY KEY (tenant_id, parent_kind, parent_id, relation),
    FOREIGN KEY (tenant_id, parent_kind, parent_id) REFERENCES academy_records(tenant_id, kind, source_id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, target_kind, target_id) REFERENCES academy_records(tenant_id, kind, source_id),
    CHECK ((relation = 'prerequisite' AND parent_kind = 'course' AND target_kind = 'course' AND parent_id <> target_id) OR
           (relation = 'quiz' AND parent_kind IN ('lesson','lesson_block') AND target_kind = 'quiz') OR
           (relation = 'chart_exercise' AND parent_kind IN ('lesson','lesson_block') AND target_kind = 'chart_exercise') OR
           (relation = 'video' AND parent_kind = 'lesson_block' AND target_kind = 'video'))
);
INSERT INTO academy_links SELECT * FROM academy_links_v15;
DROP TABLE academy_links_v15;
