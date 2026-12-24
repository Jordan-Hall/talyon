-- GENERATED from the SQLite schema by gd-hub (src/storage/schema.rs). Do not edit:
-- regenerate with `GD_HUB_WRITE_SCHEMA=1 cargo test -p gd-hub generated_schema_is_current`.
-- The hub store's tables, for the store database only (not the mirror's `hub`).
-- Keys: a primary-key column named `id` is the record id; any other primary key
-- is a UNIQUE index (`<table>_pk`); a key column named `id` beside others is `ident`.

-- Integer ids, one counter per table (storage::Q::new_id).
DEFINE TABLE OVERWRITE seq SCHEMAFULL;
DEFINE FIELD OVERWRITE n ON seq TYPE int DEFAULT 0;

-- ---- academy_attempts (key: [tenant_id, user_id, id]) ----
DEFINE TABLE OVERWRITE academy_attempts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_attempts TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_attempts TYPE int;
DEFINE FIELD OVERWRITE ident ON academy_attempts TYPE string;
DEFINE FIELD OVERWRITE kind ON academy_attempts TYPE string;
DEFINE FIELD OVERWRITE quiz_id ON academy_attempts TYPE string;
DEFINE FIELD OVERWRITE course_id ON academy_attempts TYPE string;
DEFINE FIELD OVERWRITE attempt_no ON academy_attempts TYPE int;
DEFINE FIELD OVERWRITE snapshot ON academy_attempts TYPE string;
DEFINE FIELD OVERWRITE created_ms ON academy_attempts TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON academy_attempts TYPE int;
DEFINE FIELD OVERWRITE result ON academy_attempts TYPE option<string>;
DEFINE INDEX OVERWRITE academy_attempts_pk ON academy_attempts FIELDS tenant_id, user_id, ident UNIQUE;
-- CHECK (kind IN ('Quiz','Risk'))
-- CHECK (attempt_no>0)
-- CHECK (json_valid(snapshot))
-- CHECK (created_ms>=0)
-- CHECK (expires_ms>created_ms)
-- CHECK (result IS NULL OR json_valid(result))

-- ---- academy_chart_attempts (key: [tenant_id, user_id, id]) ----
DEFINE TABLE OVERWRITE academy_chart_attempts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_chart_attempts TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_chart_attempts TYPE int;
DEFINE FIELD OVERWRITE ident ON academy_chart_attempts TYPE string;
DEFINE FIELD OVERWRITE exercise_id ON academy_chart_attempts TYPE string;
DEFINE FIELD OVERWRITE course_id ON academy_chart_attempts TYPE string;
DEFINE FIELD OVERWRITE attempt_no ON academy_chart_attempts TYPE int;
DEFINE FIELD OVERWRITE snapshot ON academy_chart_attempts TYPE string;
DEFINE FIELD OVERWRITE created_ms ON academy_chart_attempts TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON academy_chart_attempts TYPE int;
DEFINE FIELD OVERWRITE result ON academy_chart_attempts TYPE option<string>;
DEFINE FIELD OVERWRITE evidence ON academy_chart_attempts TYPE option<string>;
DEFINE INDEX OVERWRITE academy_chart_attempts_pk ON academy_chart_attempts FIELDS tenant_id, user_id, ident UNIQUE;
-- CHECK (attempt_no>0)
-- CHECK (json_valid(snapshot))
-- CHECK (created_ms>=0)
-- CHECK (expires_ms>created_ms)
-- CHECK (result IS NULL OR json_valid(result))
-- CHECK (evidence IS NULL OR json_valid(evidence))
-- CHECK ((result IS NULL)=(evidence IS NULL))

-- ---- academy_children (key: [tenant_id, parent_kind, parent_id, position]) ----
DEFINE TABLE OVERWRITE academy_children SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_children TYPE string;
DEFINE FIELD OVERWRITE parent_kind ON academy_children TYPE string;
DEFINE FIELD OVERWRITE parent_id ON academy_children TYPE string;
DEFINE FIELD OVERWRITE position ON academy_children TYPE int;
DEFINE FIELD OVERWRITE child_kind ON academy_children TYPE string;
DEFINE FIELD OVERWRITE child_id ON academy_children TYPE string;
DEFINE INDEX OVERWRITE academy_children_pk ON academy_children FIELDS tenant_id, parent_kind, parent_id, position UNIQUE;
DEFINE INDEX OVERWRITE academy_children_tenant_id_parent_kind_parent_id_child_kind_child_id ON academy_children FIELDS tenant_id, parent_kind, parent_id, child_kind, child_id UNIQUE;
-- CHECK (position >= 0)
-- CHECK ((parent_kind = 'course' AND child_kind = 'module') OR (parent_kind = 'module' AND child_kind = 'lesson') OR (parent_kind = 'lesson' AND child_kind = 'lesson_block') OR (parent_kind = 'quiz' AND child_kind = 'quiz_question'))

-- ---- academy_cms_commands (key: [tenant_id, command_id]) ----
DEFINE TABLE OVERWRITE academy_cms_commands SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE command_id ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE actor_id ON academy_cms_commands TYPE int;
DEFINE FIELD OVERWRITE action ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE kind ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE source_id ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE request_hash ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE reviewed_revision ON academy_cms_commands TYPE option<int>;
DEFINE FIELD OVERWRITE resulting_revision ON academy_cms_commands TYPE int;
DEFINE FIELD OVERWRITE result ON academy_cms_commands TYPE string;
DEFINE FIELD OVERWRITE at_ms ON academy_cms_commands TYPE int;
DEFINE INDEX OVERWRITE academy_cms_commands_pk ON academy_cms_commands FIELDS tenant_id, command_id UNIQUE;
-- CHECK (length(command_id) = 36)
-- CHECK (action IN ('create','update','publish','unpublish'))
-- CHECK (kind IN ('course','module','lesson','quiz','chart_exercise','video','blog_post'))
-- CHECK (length(request_hash) = 64)
-- CHECK (reviewed_revision > 0)
-- CHECK (resulting_revision > 0)
-- CHECK (json_valid(result) AND json_type(result) = 'object')
-- CHECK (typeof(at_ms) = 'integer' AND at_ms BETWEEN 0 AND 9007199254740991)

-- ---- academy_cms_revisions (key: [tenant_id, kind, source_id]) ----
DEFINE TABLE OVERWRITE academy_cms_revisions SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_cms_revisions TYPE string;
DEFINE FIELD OVERWRITE kind ON academy_cms_revisions TYPE string;
DEFINE FIELD OVERWRITE source_id ON academy_cms_revisions TYPE string;
DEFINE FIELD OVERWRITE revision ON academy_cms_revisions TYPE int;
DEFINE INDEX OVERWRITE academy_cms_revisions_pk ON academy_cms_revisions FIELDS tenant_id, kind, source_id UNIQUE;
-- CHECK (typeof(revision) = 'integer' AND revision > 0)

-- ---- academy_course_offers (key: [tenant_id, owner_tenant, course_id]) ----
DEFINE TABLE OVERWRITE academy_course_offers SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_course_offers TYPE string;
DEFINE FIELD OVERWRITE owner_tenant ON academy_course_offers TYPE string;
DEFINE FIELD OVERWRITE course_id ON academy_course_offers TYPE string;
DEFINE FIELD OVERWRITE actor_id ON academy_course_offers TYPE int;
DEFINE FIELD OVERWRITE offered_ms ON academy_course_offers TYPE int;
DEFINE INDEX OVERWRITE academy_course_offers_pk ON academy_course_offers FIELDS tenant_id, owner_tenant, course_id UNIQUE;
DEFINE INDEX OVERWRITE academy_course_offers_owner ON academy_course_offers FIELDS owner_tenant, course_id;
-- CHECK (offered_ms >= 0)
-- CHECK (tenant_id <> owner_tenant)

-- ---- academy_course_shares (key: [owner_tenant, course_id]) ----
DEFINE TABLE OVERWRITE academy_course_shares SCHEMAFULL;
DEFINE FIELD OVERWRITE owner_tenant ON academy_course_shares TYPE string;
DEFINE FIELD OVERWRITE kind ON academy_course_shares TYPE string DEFAULT "course";
DEFINE FIELD OVERWRITE course_id ON academy_course_shares TYPE string;
DEFINE FIELD OVERWRITE actor_id ON academy_course_shares TYPE int;
DEFINE FIELD OVERWRITE shared_ms ON academy_course_shares TYPE int;
DEFINE INDEX OVERWRITE academy_course_shares_pk ON academy_course_shares FIELDS owner_tenant, course_id UNIQUE;
-- CHECK (kind = 'course')
-- CHECK (course_id <> 'course:risk_foundation')
-- CHECK (shared_ms >= 0)

-- ---- academy_identities (key: [tenant_id, source_user]) ----
DEFINE TABLE OVERWRITE academy_identities SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_identities TYPE string;
DEFINE FIELD OVERWRITE source_user ON academy_identities TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_identities TYPE int;
DEFINE FIELD OVERWRITE imported_ms ON academy_identities TYPE int;
DEFINE INDEX OVERWRITE academy_identities_pk ON academy_identities FIELDS tenant_id, source_user UNIQUE;
DEFINE INDEX OVERWRITE academy_identities_tenant_id_user_id ON academy_identities FIELDS tenant_id, user_id UNIQUE;
-- CHECK (length(source_user) > 0)
-- CHECK (imported_ms >= 0)

-- ---- academy_instruments (key: [tenant_id, version]) ----
DEFINE TABLE OVERWRITE academy_instruments SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_instruments TYPE string;
DEFINE FIELD OVERWRITE version ON academy_instruments TYPE int;
DEFINE FIELD OVERWRITE payload ON academy_instruments TYPE string;
DEFINE FIELD OVERWRITE approved_by ON academy_instruments TYPE int;
DEFINE FIELD OVERWRITE approved_ms ON academy_instruments TYPE int;
DEFINE INDEX OVERWRITE academy_instruments_pk ON academy_instruments FIELDS tenant_id, version UNIQUE;
-- CHECK (version>0)
-- CHECK (json_valid(payload) AND json_type(payload)='object')
-- CHECK (approved_ms>=0)

-- ---- academy_learner_facts (key: [tenant_id, user_id, kind, source_id]) ----
DEFINE TABLE OVERWRITE academy_learner_facts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_learner_facts TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_learner_facts TYPE int;
DEFINE FIELD OVERWRITE kind ON academy_learner_facts TYPE string;
DEFINE FIELD OVERWRITE source_id ON academy_learner_facts TYPE string;
DEFINE FIELD OVERWRITE payload ON academy_learner_facts TYPE string;
DEFINE INDEX OVERWRITE academy_learner_facts_pk ON academy_learner_facts FIELDS tenant_id, user_id, kind, source_id UNIQUE;
-- CHECK (kind IN ('progress','risk','quiz','chart','assessment','override'))
-- CHECK (length(source_id)>0)
-- CHECK (json_valid(payload) AND json_type(payload)='object')

-- ---- academy_learners (key: [tenant_id, user_id]) ----
DEFINE TABLE OVERWRITE academy_learners SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_learners TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_learners TYPE int;
DEFINE FIELD OVERWRITE origin ON academy_learners TYPE string;
DEFINE FIELD OVERWRITE source_user ON academy_learners TYPE option<string>;
DEFINE FIELD OVERWRITE manifest ON academy_learners TYPE string;
DEFINE FIELD OVERWRITE imported_ms ON academy_learners TYPE int;
DEFINE INDEX OVERWRITE academy_learners_pk ON academy_learners FIELDS tenant_id, user_id UNIQUE;
-- CHECK (origin IN ('new','legacy'))
-- CHECK (json_valid(manifest))
-- CHECK (imported_ms>=0)
-- CHECK ((origin='new' AND source_user IS NULL) OR (origin='legacy' AND length(source_user)>0))

-- ---- academy_links (key: [tenant_id, parent_kind, parent_id, relation]) ----
DEFINE TABLE OVERWRITE academy_links SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_links TYPE string;
DEFINE FIELD OVERWRITE parent_kind ON academy_links TYPE string;
DEFINE FIELD OVERWRITE parent_id ON academy_links TYPE string;
DEFINE FIELD OVERWRITE relation ON academy_links TYPE string;
DEFINE FIELD OVERWRITE target_kind ON academy_links TYPE string;
DEFINE FIELD OVERWRITE target_id ON academy_links TYPE string;
DEFINE INDEX OVERWRITE academy_links_pk ON academy_links FIELDS tenant_id, parent_kind, parent_id, relation UNIQUE;
-- CHECK (relation IN ('prerequisite','quiz','chart_exercise','video'))
-- CHECK ((relation = 'prerequisite' AND parent_kind = 'course' AND target_kind = 'course' AND parent_id <> target_id) OR (relation = 'quiz' AND parent_kind IN ('lesson','lesson_block') AND target_kind = 'quiz') OR (relation = 'chart_exercise' AND parent_kind IN ('lesson','lesson_block') AND target_kind = 'chart_exercise') OR (relation = 'video' AND parent_kind = 'lesson_block' AND target_kind = 'video'))

-- ---- academy_live_facts (key: [tenant_id, user_id, kind, id]) ----
DEFINE TABLE OVERWRITE academy_live_facts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_live_facts TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_live_facts TYPE int;
DEFINE FIELD OVERWRITE kind ON academy_live_facts TYPE string;
DEFINE FIELD OVERWRITE ident ON academy_live_facts TYPE string;
DEFINE FIELD OVERWRITE payload ON academy_live_facts TYPE string;
DEFINE INDEX OVERWRITE academy_live_facts_pk ON academy_live_facts FIELDS tenant_id, user_id, kind, ident UNIQUE;
-- CHECK (kind IN ('quiz','risk','assessment'))
-- CHECK (json_valid(payload))

-- ---- academy_media_upload_commands (key: [tenant_id, command_id]) ----
DEFINE TABLE OVERWRITE academy_media_upload_commands SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_media_upload_commands TYPE string;
DEFINE FIELD OVERWRITE command_id ON academy_media_upload_commands TYPE string;
DEFINE FIELD OVERWRITE actor_id ON academy_media_upload_commands TYPE int;
DEFINE FIELD OVERWRITE upload_id ON academy_media_upload_commands TYPE string;
DEFINE FIELD OVERWRITE action ON academy_media_upload_commands TYPE string;
DEFINE FIELD OVERWRITE request_hash ON academy_media_upload_commands TYPE string;
DEFINE FIELD OVERWRITE result ON academy_media_upload_commands TYPE string;
DEFINE FIELD OVERWRITE at_ms ON academy_media_upload_commands TYPE int;
DEFINE INDEX OVERWRITE academy_media_upload_commands_pk ON academy_media_upload_commands FIELDS tenant_id, command_id UNIQUE;
-- CHECK (length(command_id)=36)
-- CHECK (action IN ('issue','confirm'))
-- CHECK (length(request_hash)=64)
-- CHECK (json_valid(result) AND json_type(result)='object')
-- CHECK (at_ms BETWEEN 0 AND 9007199254740991)

-- ---- academy_media_uploads (key: [tenant_id, id]) ----
DEFINE TABLE OVERWRITE academy_media_uploads SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_media_uploads TYPE string;
DEFINE FIELD OVERWRITE ident ON academy_media_uploads TYPE string;
DEFINE FIELD OVERWRITE actor_id ON academy_media_uploads TYPE int;
DEFINE FIELD OVERWRITE purpose ON academy_media_uploads TYPE string;
DEFINE FIELD OVERWRITE storage_key ON academy_media_uploads TYPE string;
DEFINE FIELD OVERWRITE content_type ON academy_media_uploads TYPE string;
DEFINE FIELD OVERWRITE max_bytes ON academy_media_uploads TYPE int;
DEFINE FIELD OVERWRITE storage_binding ON academy_media_uploads TYPE string;
DEFINE FIELD OVERWRITE created_ms ON academy_media_uploads TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON academy_media_uploads TYPE int;
DEFINE FIELD OVERWRITE bytes ON academy_media_uploads TYPE option<int>;
DEFINE FIELD OVERWRITE verified_ms ON academy_media_uploads TYPE option<int>;
DEFINE INDEX OVERWRITE academy_media_uploads_pk ON academy_media_uploads FIELDS tenant_id, ident UNIQUE;
DEFINE INDEX OVERWRITE academy_media_uploads_storage_key ON academy_media_uploads FIELDS storage_key UNIQUE;
-- CHECK (length(id)=36)
-- CHECK (purpose IN ('LessonImage','BlogImage','Mt5Screenshot','VideoSelfHosted'))
-- CHECK (max_bytes>0)
-- CHECK (length(storage_binding)=64)
-- CHECK (created_ms BETWEEN 0 AND 9007199254740991)
-- CHECK (expires_ms>created_ms AND expires_ms<=9007199254740991)
-- CHECK (bytes>0 AND bytes<=max_bytes)
-- CHECK (verified_ms BETWEEN 0 AND 9007199254740991)
-- CHECK ((bytes IS NULL)=(verified_ms IS NULL))

-- ---- academy_path_order (key: [tenant_id, owner_tenant, course_id]) ----
DEFINE TABLE OVERWRITE academy_path_order SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_path_order TYPE string;
DEFINE FIELD OVERWRITE position ON academy_path_order TYPE int;
DEFINE FIELD OVERWRITE owner_tenant ON academy_path_order TYPE string;
DEFINE FIELD OVERWRITE course_id ON academy_path_order TYPE string;
DEFINE INDEX OVERWRITE academy_path_order_pk ON academy_path_order FIELDS tenant_id, owner_tenant, course_id UNIQUE;
DEFINE INDEX OVERWRITE academy_path_order_tenant_id_position ON academy_path_order FIELDS tenant_id, position UNIQUE;
-- CHECK (position >= 0)
-- CHECK (length(course_id) BETWEEN 1 AND 512)

-- ---- academy_progress (key: [tenant_id, user_id, lesson_id]) ----
DEFINE TABLE OVERWRITE academy_progress SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_progress TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_progress TYPE int;
DEFINE FIELD OVERWRITE lesson_id ON academy_progress TYPE string;
DEFINE FIELD OVERWRITE state ON academy_progress TYPE string;
DEFINE FIELD OVERWRITE started_ms ON academy_progress TYPE int;
DEFINE FIELD OVERWRITE completed_ms ON academy_progress TYPE option<int>;
DEFINE FIELD OVERWRITE last_position ON academy_progress TYPE option<int>;
DEFINE FIELD OVERWRITE updated_ms ON academy_progress TYPE int;
DEFINE INDEX OVERWRITE academy_progress_pk ON academy_progress FIELDS tenant_id, user_id, lesson_id UNIQUE;
-- CHECK (state IN ('InProgress','Completed'))
-- CHECK (started_ms>=0)
-- CHECK (completed_ms>=started_ms)
-- CHECK (last_position>=0 AND last_position<=4294967295)
-- CHECK (updated_ms>=started_ms)
-- CHECK ((state='Completed')=(completed_ms IS NOT NULL))

-- ---- academy_records (key: [tenant_id, kind, source_id]) ----
DEFINE TABLE OVERWRITE academy_records SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_records TYPE string;
DEFINE FIELD OVERWRITE kind ON academy_records TYPE string;
DEFINE FIELD OVERWRITE source_id ON academy_records TYPE string;
DEFINE FIELD OVERWRITE payload ON academy_records TYPE string;
DEFINE FIELD OVERWRITE imported_ms ON academy_records TYPE int;
DEFINE INDEX OVERWRITE academy_records_pk ON academy_records FIELDS tenant_id, kind, source_id UNIQUE;
-- CHECK (kind IN ('course','module','lesson','lesson_block','quiz','quiz_question','chart_exercise','video','blog_post'))
-- CHECK (length(source_id) > 0)
-- CHECK (json_valid(payload) AND json_type(payload) = 'object')
-- CHECK (imported_ms >= 0)

-- ---- academy_risk_reviews (key: [tenant_id, user_id, attempt_id]) ----
DEFINE TABLE OVERWRITE academy_risk_reviews SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_risk_reviews TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_risk_reviews TYPE int;
DEFINE FIELD OVERWRITE attempt_id ON academy_risk_reviews TYPE string;
DEFINE FIELD OVERWRITE actor_id ON academy_risk_reviews TYPE int;
DEFINE FIELD OVERWRITE cleared_ms ON academy_risk_reviews TYPE int;
DEFINE FIELD OVERWRITE note ON academy_risk_reviews TYPE option<string>;
DEFINE INDEX OVERWRITE academy_risk_reviews_pk ON academy_risk_reviews FIELDS tenant_id, user_id, attempt_id UNIQUE;
-- CHECK (cleared_ms>=0)
-- CHECK (note IS NULL OR length(note)<=4096)

-- ---- academy_saved_lessons (key: [tenant_id, user_id, lesson_id]) ----
DEFINE TABLE OVERWRITE academy_saved_lessons SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON academy_saved_lessons TYPE string;
DEFINE FIELD OVERWRITE user_id ON academy_saved_lessons TYPE int;
DEFINE FIELD OVERWRITE lesson_id ON academy_saved_lessons TYPE string;
DEFINE FIELD OVERWRITE saved_ms ON academy_saved_lessons TYPE int;
DEFINE INDEX OVERWRITE academy_saved_lessons_pk ON academy_saved_lessons FIELDS tenant_id, user_id, lesson_id UNIQUE;
DEFINE INDEX OVERWRITE academy_saved_user ON academy_saved_lessons FIELDS user_id, saved_ms;
-- CHECK (length(lesson_id) BETWEEN 1 AND 512)
-- CHECK (saved_ms >= 0)

-- ---- access_tokens (key: integer record id) ----
DEFINE TABLE OVERWRITE access_tokens SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON access_tokens TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON access_tokens TYPE string;
DEFINE FIELD OVERWRITE token_hash ON access_tokens TYPE bytes;
DEFINE FIELD OVERWRITE name ON access_tokens TYPE string;
DEFINE FIELD OVERWRITE scopes ON access_tokens TYPE string;
DEFINE FIELD OVERWRITE created_ms ON access_tokens TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON access_tokens TYPE int;
DEFINE FIELD OVERWRITE last_used_ms ON access_tokens TYPE option<int>;
DEFINE INDEX OVERWRITE access_tokens_user ON access_tokens FIELDS user_id;
DEFINE INDEX OVERWRITE access_tokens_token_hash ON access_tokens FIELDS token_hash UNIQUE;

-- ---- account_configs (key: [account_id]) ----
DEFINE TABLE OVERWRITE account_configs SCHEMAFULL;
DEFINE FIELD OVERWRITE account_id ON account_configs TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON account_configs TYPE string;
DEFINE FIELD OVERWRITE user_id ON account_configs TYPE int;
DEFINE FIELD OVERWRITE version ON account_configs TYPE int DEFAULT 1;
DEFINE FIELD OVERWRITE updated_ms ON account_configs TYPE int;
DEFINE FIELD OVERWRITE updated_by ON account_configs TYPE string DEFAULT "client";
DEFINE FIELD OVERWRITE updated_actor ON account_configs TYPE option<int>;
DEFINE FIELD OVERWRITE note ON account_configs TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE settings_json ON account_configs TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE rulebook_json ON account_configs TYPE string DEFAULT "[]";
DEFINE INDEX OVERWRITE account_configs_pk ON account_configs FIELDS account_id UNIQUE;
DEFINE INDEX OVERWRITE account_configs_tenant ON account_configs FIELDS tenant_id;
DEFINE INDEX OVERWRITE account_configs_user ON account_configs FIELDS user_id;
-- CHECK (version >= 1)
-- CHECK (updated_by IN ('client', 'admin', 'cli', 'web'))
-- CHECK (length(note) <= 400)
-- CHECK (json_valid(settings_json))
-- CHECK (json_valid(rulebook_json))

-- ---- account_leases (key: [tenant_id, login, server]) ----
DEFINE TABLE OVERWRITE account_leases SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON account_leases TYPE string;
DEFINE FIELD OVERWRITE login ON account_leases TYPE int;
DEFINE FIELD OVERWRITE server ON account_leases TYPE string;
DEFINE FIELD OVERWRITE user_id ON account_leases TYPE int;
DEFINE FIELD OVERWRITE device_id ON account_leases TYPE string;
DEFINE FIELD OVERWRITE device_name ON account_leases TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE taken_ms ON account_leases TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON account_leases TYPE int;
DEFINE INDEX OVERWRITE account_leases_pk ON account_leases FIELDS tenant_id, login, server UNIQUE;
DEFINE INDEX OVERWRITE account_leases_user ON account_leases FIELDS user_id;

-- ---- affiliates (key: integer record id) ----
DEFINE TABLE OVERWRITE affiliates SCHEMAFULL;
DEFINE FIELD OVERWRITE code ON affiliates TYPE string;
DEFINE FIELD OVERWRITE name ON affiliates TYPE string;
DEFINE FIELD OVERWRITE email ON affiliates TYPE string;
DEFINE FIELD OVERWRITE website ON affiliates TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE upline ON affiliates TYPE option<int>;
DEFINE FIELD OVERWRITE status ON affiliates TYPE string;
DEFINE FIELD OVERWRITE token_hash ON affiliates TYPE string;
DEFINE FIELD OVERWRITE code_hash ON affiliates TYPE string;
DEFINE FIELD OVERWRITE code_ms ON affiliates TYPE int;
DEFINE FIELD OVERWRITE tries ON affiliates TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON affiliates TYPE int;
DEFINE FIELD OVERWRITE decided_ms ON affiliates TYPE option<int>;
DEFINE INDEX OVERWRITE affiliates_email ON affiliates FIELDS email;
DEFINE INDEX OVERWRITE affiliates_token ON affiliates FIELDS token_hash;
DEFINE INDEX OVERWRITE affiliates_code ON affiliates FIELDS code UNIQUE;

-- ---- ai_calls (key: [opened_ms, symbol, mode, side, made_by]) ----
DEFINE TABLE OVERWRITE ai_calls SCHEMAFULL;
DEFINE FIELD OVERWRITE symbol ON ai_calls TYPE string;
DEFINE FIELD OVERWRITE mode ON ai_calls TYPE string;
DEFINE FIELD OVERWRITE side ON ai_calls TYPE string;
DEFINE FIELD OVERWRITE made_by ON ai_calls TYPE string;
DEFINE FIELD OVERWRITE rule ON ai_calls TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE confidence ON ai_calls TYPE number;
DEFINE FIELD OVERWRITE entry ON ai_calls TYPE number;
DEFINE FIELD OVERWRITE stop ON ai_calls TYPE number;
DEFINE FIELD OVERWRITE target ON ai_calls TYPE number;
DEFINE FIELD OVERWRITE feed ON ai_calls TYPE string;
DEFINE FIELD OVERWRITE scheduled ON ai_calls TYPE int;
DEFINE FIELD OVERWRITE state ON ai_calls TYPE string;
DEFINE FIELD OVERWRITE opened_ms ON ai_calls TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON ai_calls TYPE int;
DEFINE FIELD OVERWRITE closed_ms ON ai_calls TYPE option<int>;
DEFINE FIELD OVERWRITE exit_price ON ai_calls TYPE option<number>;
DEFINE FIELD OVERWRITE r ON ai_calls TYPE option<number>;
DEFINE INDEX OVERWRITE ai_calls_pk ON ai_calls FIELDS opened_ms, symbol, mode, side, made_by UNIQUE;
DEFINE INDEX OVERWRITE ai_calls_state ON ai_calls FIELDS state;
-- CHECK (mode IN ('auto','scalp','swing'))
-- CHECK (side IN ('buy','sell'))
-- CHECK (entry > 0)
-- CHECK (stop > 0)
-- CHECK (target > 0)
-- CHECK (state IN ('open','target','stop','time','unknown'))

-- ---- audit (key: integer record id) ----
DEFINE TABLE OVERWRITE audit SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON audit TYPE string;
DEFINE FIELD OVERWRITE at_ms ON audit TYPE int;
DEFINE FIELD OVERWRITE actor ON audit TYPE option<int>;
DEFINE FIELD OVERWRITE action ON audit TYPE string;
DEFINE FIELD OVERWRITE target ON audit TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE detail ON audit TYPE string DEFAULT "{}";
DEFINE INDEX OVERWRITE audit_tenant ON audit FIELDS tenant_id;

-- ---- auth_codes (key: integer record id) ----
DEFINE TABLE OVERWRITE auth_codes SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON auth_codes TYPE int;
DEFINE FIELD OVERWRITE purpose ON auth_codes TYPE string;
DEFINE FIELD OVERWRITE code_hash ON auth_codes TYPE bytes;
DEFINE FIELD OVERWRITE expires_ms ON auth_codes TYPE int;
DEFINE FIELD OVERWRITE attempts ON auth_codes TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE used ON auth_codes TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON auth_codes TYPE int;
DEFINE INDEX OVERWRITE auth_codes_user ON auth_codes FIELDS user_id, purpose;
-- CHECK (purpose IN ('reset','signin','enrol_email'))

-- ---- brand_payments (key: integer record id) ----
DEFINE TABLE OVERWRITE brand_payments SCHEMAFULL;
DEFINE FIELD OVERWRITE application ON brand_payments TYPE int;
DEFINE FIELD OVERWRITE reference ON brand_payments TYPE string;
DEFINE FIELD OVERWRITE amount ON brand_payments TYPE int;
DEFINE FIELD OVERWRITE paid_ms ON brand_payments TYPE int;
DEFINE FIELD OVERWRITE refunded_ms ON brand_payments TYPE option<int>;
DEFINE FIELD OVERWRITE created_ms ON brand_payments TYPE int;
DEFINE INDEX OVERWRITE brand_payments_application_reference ON brand_payments FIELDS application, reference UNIQUE;

-- ---- calendar_feeds (key: [user_id]) ----
DEFINE TABLE OVERWRITE calendar_feeds SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON calendar_feeds TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON calendar_feeds TYPE string;
DEFINE FIELD OVERWRITE token_sha ON calendar_feeds TYPE string;
DEFINE FIELD OVERWRITE created_ms ON calendar_feeds TYPE int;
DEFINE FIELD OVERWRITE used_ms ON calendar_feeds TYPE option<int>;
DEFINE INDEX OVERWRITE calendar_feeds_pk ON calendar_feeds FIELDS user_id UNIQUE;
DEFINE INDEX OVERWRITE calendar_feeds_token_sha ON calendar_feeds FIELDS token_sha UNIQUE;

-- ---- call_outcomes (key: [event_id]) ----
DEFINE TABLE OVERWRITE call_outcomes SCHEMAFULL;
DEFINE FIELD OVERWRITE event_id ON call_outcomes TYPE int;
DEFINE FIELD OVERWRITE channel_id ON call_outcomes TYPE int;
DEFINE FIELD OVERWRITE symbol ON call_outcomes TYPE string;
DEFINE FIELD OVERWRITE side ON call_outcomes TYPE string;
DEFINE FIELD OVERWRITE entry ON call_outcomes TYPE number;
DEFINE FIELD OVERWRITE stop ON call_outcomes TYPE number;
DEFINE FIELD OVERWRITE target ON call_outcomes TYPE number;
DEFINE FIELD OVERWRITE state ON call_outcomes TYPE string;
DEFINE FIELD OVERWRITE opened_ms ON call_outcomes TYPE int;
DEFINE FIELD OVERWRITE filled_ms ON call_outcomes TYPE option<int>;
DEFINE FIELD OVERWRITE closed_ms ON call_outcomes TYPE option<int>;
DEFINE FIELD OVERWRITE r ON call_outcomes TYPE option<number>;
DEFINE FIELD OVERWRITE start_price ON call_outcomes TYPE number;
DEFINE INDEX OVERWRITE call_outcomes_pk ON call_outcomes FIELDS event_id UNIQUE;
DEFINE INDEX OVERWRITE call_outcomes_channel ON call_outcomes FIELDS channel_id, opened_ms;
DEFINE INDEX OVERWRITE call_outcomes_state ON call_outcomes FIELDS state;
-- CHECK (side IN ('buy','sell'))

-- ---- channel_pins (key: [parent_id, message_id]) ----
DEFINE TABLE OVERWRITE channel_pins SCHEMAFULL;
DEFINE FIELD OVERWRITE parent_id ON channel_pins TYPE int;
DEFINE FIELD OVERWRITE message_id ON channel_pins TYPE int;
DEFINE FIELD OVERWRITE channel_key ON channel_pins TYPE int;
DEFINE FIELD OVERWRITE text ON channel_pins TYPE string;
DEFINE FIELD OVERWRITE at_ms ON channel_pins TYPE int;
DEFINE FIELD OVERWRITE seen_ms ON channel_pins TYPE int;
DEFINE INDEX OVERWRITE channel_pins_pk ON channel_pins FIELDS parent_id, message_id UNIQUE;

-- ---- channels (key: integer record id) ----
DEFINE TABLE OVERWRITE channels SCHEMAFULL;
DEFINE FIELD OVERWRITE name ON channels TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE default_symbol ON channels TYPE string DEFAULT "XAUUSD";
DEFINE FIELD OVERWRITE dialect ON channels TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE enabled ON channels TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON channels TYPE int;
DEFINE FIELD OVERWRITE topic ON channels TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE removed_ms ON channels TYPE int DEFAULT 0;

-- ---- chart_copies (key: [user_id, chart_id]) ----
DEFINE TABLE OVERWRITE chart_copies SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON chart_copies TYPE int;
DEFINE FIELD OVERWRITE chart_id ON chart_copies TYPE int;
DEFINE FIELD OVERWRITE created_ms ON chart_copies TYPE int;
DEFINE INDEX OVERWRITE chart_copies_pk ON chart_copies FIELDS user_id, chart_id UNIQUE;
DEFINE INDEX OVERWRITE chart_copies_chart ON chart_copies FIELDS chart_id;

-- ---- chart_workspaces (key: [user_id]) ----
DEFINE TABLE OVERWRITE chart_workspaces SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON chart_workspaces TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON chart_workspaces TYPE string;
DEFINE FIELD OVERWRITE version ON chart_workspaces TYPE int DEFAULT 1;
DEFINE FIELD OVERWRITE updated_ms ON chart_workspaces TYPE int;
DEFINE FIELD OVERWRITE workspace_json ON chart_workspaces TYPE string DEFAULT "{}";
DEFINE INDEX OVERWRITE chart_workspaces_pk ON chart_workspaces FIELDS user_id UNIQUE;
DEFINE INDEX OVERWRITE chart_workspaces_tenant ON chart_workspaces FIELDS tenant_id;
-- CHECK (version >= 1)
-- CHECK (json_valid(workspace_json))

-- ---- charts (key: integer record id) ----
DEFINE TABLE OVERWRITE charts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON charts TYPE string;
DEFINE FIELD OVERWRITE owner_id ON charts TYPE int;
DEFINE FIELD OVERWRITE symbol ON charts TYPE string;
DEFINE FIELD OVERWRITE timeframe ON charts TYPE string DEFAULT "H1";
DEFINE FIELD OVERWRITE visibility ON charts TYPE string DEFAULT "followers";
DEFINE FIELD OVERWRITE live ON charts TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE version ON charts TYPE int DEFAULT 1;
DEFINE FIELD OVERWRITE created_ms ON charts TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON charts TYPE int;
DEFINE INDEX OVERWRITE charts_owner ON charts FIELDS owner_id, symbol;
DEFINE INDEX OVERWRITE charts_tenant ON charts FIELDS tenant_id;
-- CHECK (length(symbol) BETWEEN 1 AND 20)
-- CHECK (visibility IN ('brand','followers','private'))
-- CHECK (live IN (0, 1))

-- ---- commissions (key: integer record id) ----
DEFINE TABLE OVERWRITE commissions SCHEMAFULL;
DEFINE FIELD OVERWRITE payment ON commissions TYPE int;
DEFINE FIELD OVERWRITE affiliate ON commissions TYPE int;
DEFINE FIELD OVERWRITE amount ON commissions TYPE int;
DEFINE FIELD OVERWRITE at_ms ON commissions TYPE int;
DEFINE FIELD OVERWRITE paid_ms ON commissions TYPE option<int>;
DEFINE INDEX OVERWRITE commissions_affiliate ON commissions FIELDS affiliate;

-- ---- device_logs (key: integer record id) ----
DEFINE TABLE OVERWRITE device_logs SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON device_logs TYPE string;
DEFINE FIELD OVERWRITE user_id ON device_logs TYPE int;
DEFINE FIELD OVERWRITE event_id ON device_logs TYPE string;
DEFINE FIELD OVERWRITE device_id ON device_logs TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE device_model ON device_logs TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE app_version ON device_logs TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE account ON device_logs TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE currency ON device_logs TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE at_ms ON device_logs TYPE int;
DEFINE FIELD OVERWRITE level ON device_logs TYPE string;
DEFINE FIELD OVERWRITE kind ON device_logs TYPE string;
DEFINE FIELD OVERWRITE message ON device_logs TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE detail ON device_logs TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE received_ms ON device_logs TYPE int;
DEFINE INDEX OVERWRITE device_logs_event ON device_logs FIELDS user_id, event_id UNIQUE;
DEFINE INDEX OVERWRITE device_logs_received ON device_logs FIELDS received_ms;
DEFINE INDEX OVERWRITE device_logs_user_at ON device_logs FIELDS user_id, at_ms;

-- ---- devices (key: integer record id) ----
DEFINE TABLE OVERWRITE devices SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON devices TYPE string;
DEFINE FIELD OVERWRITE user_id ON devices TYPE int;
DEFINE FIELD OVERWRITE kind ON devices TYPE string;
DEFINE FIELD OVERWRITE address ON devices TYPE string;
DEFINE FIELD OVERWRITE p256dh ON devices TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE auth ON devices TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE created_ms ON devices TYPE int;
DEFINE FIELD OVERWRITE family ON devices TYPE option<string>;
DEFINE INDEX OVERWRITE devices_family ON devices FIELDS family;
DEFINE INDEX OVERWRITE devices_kind_address ON devices FIELDS kind, address UNIQUE;
-- CHECK (kind IN ('webpush','apns'))

-- ---- event_snapshots (key: [event_id]) ----
DEFINE TABLE OVERWRITE event_snapshots SCHEMAFULL;
DEFINE FIELD OVERWRITE event_id ON event_snapshots TYPE int;
DEFINE FIELD OVERWRITE snapshot_id ON event_snapshots TYPE string;
DEFINE FIELD OVERWRITE notified ON event_snapshots TYPE int DEFAULT 0;
DEFINE INDEX OVERWRITE event_snapshots_pk ON event_snapshots FIELDS event_id UNIQUE;
DEFINE INDEX OVERWRITE event_snapshots_snapshot ON event_snapshots FIELDS snapshot_id, notified;

-- ---- events (key: integer record id) ----
DEFINE TABLE OVERWRITE events SCHEMAFULL;
DEFINE FIELD OVERWRITE channel_id ON events TYPE int;
DEFINE FIELD OVERWRITE message_id ON events TYPE int;
DEFINE FIELD OVERWRITE edited ON events TYPE int;
DEFINE FIELD OVERWRITE text_hash ON events TYPE bytes;
DEFINE FIELD OVERWRITE kind ON events TYPE string;
DEFINE FIELD OVERWRITE body ON events TYPE string;
DEFINE FIELD OVERWRITE received_ms ON events TYPE int;
DEFINE INDEX OVERWRITE events_message ON events FIELDS channel_id, message_id;

-- ---- follows (key: [follower_id, provider_id]) ----
DEFINE TABLE OVERWRITE follows SCHEMAFULL;
DEFINE FIELD OVERWRITE follower_id ON follows TYPE int;
DEFINE FIELD OVERWRITE provider_id ON follows TYPE int;
DEFINE FIELD OVERWRITE created_ms ON follows TYPE int;
DEFINE INDEX OVERWRITE follows_pk ON follows FIELDS follower_id, provider_id UNIQUE;
DEFINE INDEX OVERWRITE follows_provider ON follows FIELDS provider_id;
-- CHECK (follower_id <> provider_id)

-- ---- grants (key: [user_id, channel_id]) ----
DEFINE TABLE OVERWRITE grants SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON grants TYPE int;
DEFINE FIELD OVERWRITE channel_id ON grants TYPE int;
DEFINE FIELD OVERWRITE allow ON grants TYPE int;
DEFINE FIELD OVERWRITE created_ms ON grants TYPE int;
DEFINE INDEX OVERWRITE grants_pk ON grants FIELDS user_id, channel_id UNIQUE;

-- ---- ib_captures (key: integer record id) ----
DEFINE TABLE OVERWRITE ib_captures SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON ib_captures TYPE string;
DEFINE FIELD OVERWRITE taken_ms ON ib_captures TYPE int;
DEFINE FIELD OVERWRITE accounts ON ib_captures TYPE string;
DEFINE FIELD OVERWRITE rows ON ib_captures TYPE string;
DEFINE INDEX OVERWRITE ib_captures_tenant ON ib_captures FIELDS tenant_id, taken_ms;

-- ---- ib_clients (key: [tenant_id, login, server]) ----
DEFINE TABLE OVERWRITE ib_clients SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON ib_clients TYPE string;
DEFINE FIELD OVERWRITE login ON ib_clients TYPE int;
DEFINE FIELD OVERWRITE server ON ib_clients TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE email ON ib_clients TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE name ON ib_clients TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE source ON ib_clients TYPE string;
DEFINE FIELD OVERWRITE imported_ms ON ib_clients TYPE int;
DEFINE INDEX OVERWRITE ib_clients_pk ON ib_clients FIELDS tenant_id, login, server UNIQUE;

-- ---- ib_rebate_days (key: [tenant_id, date]) ----
DEFINE TABLE OVERWRITE ib_rebate_days SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON ib_rebate_days TYPE string;
DEFINE FIELD OVERWRITE date ON ib_rebate_days TYPE string;
DEFINE FIELD OVERWRITE rebate ON ib_rebate_days TYPE number;
DEFINE FIELD OVERWRITE lots ON ib_rebate_days TYPE number;
DEFINE FIELD OVERWRITE notional ON ib_rebate_days TYPE number;
DEFINE FIELD OVERWRITE currency ON ib_rebate_days TYPE string;
DEFINE FIELD OVERWRITE taken_ms ON ib_rebate_days TYPE int;
DEFINE INDEX OVERWRITE ib_rebate_days_pk ON ib_rebate_days FIELDS tenant_id, date UNIQUE;

-- ---- ib_rebates (no primary key) ----
DEFINE TABLE OVERWRITE ib_rebates SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON ib_rebates TYPE string;
DEFINE FIELD OVERWRITE from_date ON ib_rebates TYPE string;
DEFINE FIELD OVERWRITE to_date ON ib_rebates TYPE string;
DEFINE FIELD OVERWRITE account ON ib_rebates TYPE int;
DEFINE FIELD OVERWRITE user_id ON ib_rebates TYPE int;
DEFINE FIELD OVERWRITE account_type ON ib_rebates TYPE string;
DEFINE FIELD OVERWRITE currency ON ib_rebates TYPE string;
DEFINE FIELD OVERWRITE rebate ON ib_rebates TYPE number;
DEFINE FIELD OVERWRITE lots ON ib_rebates TYPE number;
DEFINE FIELD OVERWRITE notional ON ib_rebates TYPE number;
DEFINE FIELD OVERWRITE products ON ib_rebates TYPE string;
DEFINE FIELD OVERWRITE taken_ms ON ib_rebates TYPE int;
DEFINE INDEX OVERWRITE ib_rebates_range ON ib_rebates FIELDS tenant_id, from_date, to_date;

-- ---- journal_accounts (key: [user_id, account]) ----
DEFINE TABLE OVERWRITE journal_accounts SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON journal_accounts TYPE int;
DEFINE FIELD OVERWRITE account ON journal_accounts TYPE int;
DEFINE FIELD OVERWRITE starting_balance ON journal_accounts TYPE number;
DEFINE FIELD OVERWRITE currency ON journal_accounts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE updated_ms ON journal_accounts TYPE int;
DEFINE INDEX OVERWRITE journal_accounts_pk ON journal_accounts FIELDS user_id, account UNIQUE;
-- CHECK (account > 0)

-- ---- journal_entries (key: integer record id) ----
DEFINE TABLE OVERWRITE journal_entries SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON journal_entries TYPE string;
DEFINE FIELD OVERWRITE user_id ON journal_entries TYPE int;
DEFINE FIELD OVERWRITE source ON journal_entries TYPE string;
DEFINE FIELD OVERWRITE account ON journal_entries TYPE option<int>;
DEFINE FIELD OVERWRITE ticket ON journal_entries TYPE option<int>;
DEFINE FIELD OVERWRITE symbol ON journal_entries TYPE string;
DEFINE FIELD OVERWRITE side ON journal_entries TYPE string;
DEFINE FIELD OVERWRITE lots ON journal_entries TYPE number DEFAULT 0;
DEFINE FIELD OVERWRITE open_price ON journal_entries TYPE option<number>;
DEFINE FIELD OVERWRITE close_price ON journal_entries TYPE option<number>;
DEFINE FIELD OVERWRITE stop_loss ON journal_entries TYPE option<number>;
DEFINE FIELD OVERWRITE take_profit ON journal_entries TYPE option<number>;
DEFINE FIELD OVERWRITE opened_ms ON journal_entries TYPE int;
DEFINE FIELD OVERWRITE closed_ms ON journal_entries TYPE option<int>;
DEFINE FIELD OVERWRITE profit ON journal_entries TYPE option<number>;
DEFINE FIELD OVERWRITE comment ON journal_entries TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE origin ON journal_entries TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE setup ON journal_entries TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE result ON journal_entries TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE mindset_before ON journal_entries TYPE option<int>;
DEFINE FIELD OVERWRITE mindset_after ON journal_entries TYPE option<int>;
DEFINE FIELD OVERWRITE emotions ON journal_entries TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE notes ON journal_entries TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE tags ON journal_entries TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE created_ms ON journal_entries TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON journal_entries TYPE int;
DEFINE FIELD OVERWRITE deals ON journal_entries TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE open_comment ON journal_entries TYPE string DEFAULT "";
-- partial index journal_trade (user_id, account, ticket): ported by hand in a rules file
DEFINE INDEX OVERWRITE journal_user ON journal_entries FIELDS user_id, opened_ms;
-- CHECK (source IN ('trade','manual'))
-- CHECK (account IS NULL OR account > 0)
-- CHECK (ticket IS NULL OR ticket > 0)
-- CHECK (length(symbol) BETWEEN 1 AND 20)
-- CHECK (side IN ('buy','sell'))
-- CHECK (result IN ('','win','loss','breakeven'))
-- CHECK (mindset_before IS NULL OR mindset_before BETWEEN 1 AND 5)
-- CHECK (mindset_after IS NULL OR mindset_after BETWEEN 1 AND 5)
-- CHECK (json_valid(deals) AND json_type(deals) = 'array')
-- CHECK (source = 'manual' OR (account IS NOT NULL AND ticket IS NOT NULL))

-- ---- journal_images (key: integer record id) ----
DEFINE TABLE OVERWRITE journal_images SCHEMAFULL;
DEFINE FIELD OVERWRITE entry_id ON journal_images TYPE int;
DEFINE FIELD OVERWRITE user_id ON journal_images TYPE int;
DEFINE FIELD OVERWRITE content_type ON journal_images TYPE string;
DEFINE FIELD OVERWRITE bytes ON journal_images TYPE bytes;
DEFINE FIELD OVERWRITE size ON journal_images TYPE int;
DEFINE FIELD OVERWRITE created_ms ON journal_images TYPE int;
DEFINE INDEX OVERWRITE journal_images_entry ON journal_images FIELDS entry_id;
-- CHECK (size <= 2097152)

-- ---- journal_shares (key: [owner_id, viewer_id]) ----
DEFINE TABLE OVERWRITE journal_shares SCHEMAFULL;
DEFINE FIELD OVERWRITE owner_id ON journal_shares TYPE int;
DEFINE FIELD OVERWRITE viewer_id ON journal_shares TYPE int;
DEFINE FIELD OVERWRITE created_ms ON journal_shares TYPE int;
DEFINE INDEX OVERWRITE journal_shares_pk ON journal_shares FIELDS owner_id, viewer_id UNIQUE;
DEFINE INDEX OVERWRITE journal_shares_viewer ON journal_shares FIELDS viewer_id;
-- CHECK (owner_id <> viewer_id)

-- ---- live_alerts (key: [user_id]) ----
DEFINE TABLE OVERWRITE live_alerts SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON live_alerts TYPE int;
DEFINE FIELD OVERWRITE created_ms ON live_alerts TYPE int;
DEFINE INDEX OVERWRITE live_alerts_pk ON live_alerts FIELDS user_id UNIQUE;

-- ---- live_reminders (key: [session_id, starts_ms, lead_min]) ----
DEFINE TABLE OVERWRITE live_reminders SCHEMAFULL;
DEFINE FIELD OVERWRITE session_id ON live_reminders TYPE int;
DEFINE FIELD OVERWRITE starts_ms ON live_reminders TYPE int;
DEFINE FIELD OVERWRITE lead_min ON live_reminders TYPE int;
DEFINE FIELD OVERWRITE sent_ms ON live_reminders TYPE int;
DEFINE INDEX OVERWRITE live_reminders_pk ON live_reminders FIELDS session_id, starts_ms, lead_min UNIQUE;

-- ---- live_sessions (key: integer record id) ----
DEFINE TABLE OVERWRITE live_sessions SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON live_sessions TYPE string;
DEFINE FIELD OVERWRITE educator_id ON live_sessions TYPE option<int>;
DEFINE FIELD OVERWRITE title ON live_sessions TYPE string;
DEFINE FIELD OVERWRITE description ON live_sessions TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE starts_ms ON live_sessions TYPE int;
DEFINE FIELD OVERWRITE duration_min ON live_sessions TYPE int;
DEFINE FIELD OVERWRITE join_url ON live_sessions TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE recording_url ON live_sessions TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE members_only ON live_sessions TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE status ON live_sessions TYPE string DEFAULT "scheduled";
DEFINE FIELD OVERWRITE created_by ON live_sessions TYPE option<int>;
DEFINE FIELD OVERWRITE created_ms ON live_sessions TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON live_sessions TYPE int;
DEFINE INDEX OVERWRITE live_sessions_tenant ON live_sessions FIELDS tenant_id, starts_ms;
-- CHECK (length(title) BETWEEN 1 AND 120)
-- CHECK (length(description) <= 2000)
-- CHECK (duration_min BETWEEN 1 AND 720)
-- CHECK (members_only IN (0, 1))
-- CHECK (status IN ('scheduled','cancelled'))

-- ---- markup (key: [chart_id, id]) ----
DEFINE TABLE OVERWRITE markup SCHEMAFULL;
DEFINE FIELD OVERWRITE chart_id ON markup TYPE int;
DEFINE FIELD OVERWRITE ident ON markup TYPE string;
DEFINE FIELD OVERWRITE kind ON markup TYPE string;
DEFINE FIELD OVERWRITE geometry ON markup TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE text ON markup TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE colour ON markup TYPE option<string>;
DEFINE FIELD OVERWRITE estimated ON markup TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON markup TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON markup TYPE int;
DEFINE INDEX OVERWRITE markup_pk ON markup FIELDS chart_id, ident UNIQUE;
-- CHECK (kind IN ('level','zone','trend','label','alert'))
-- CHECK (estimated IN (0, 1))

-- ---- meetup_reminders (key: [meetup_id, starts_ms, lead_min]) ----
DEFINE TABLE OVERWRITE meetup_reminders SCHEMAFULL;
DEFINE FIELD OVERWRITE meetup_id ON meetup_reminders TYPE int;
DEFINE FIELD OVERWRITE starts_ms ON meetup_reminders TYPE int;
DEFINE FIELD OVERWRITE lead_min ON meetup_reminders TYPE int;
DEFINE FIELD OVERWRITE sent_ms ON meetup_reminders TYPE int;
DEFINE INDEX OVERWRITE meetup_reminders_pk ON meetup_reminders FIELDS meetup_id, starts_ms, lead_min UNIQUE;

-- ---- meetup_rsvps (key: [meetup_id, user_id]) ----
DEFINE TABLE OVERWRITE meetup_rsvps SCHEMAFULL;
DEFINE FIELD OVERWRITE meetup_id ON meetup_rsvps TYPE int;
DEFINE FIELD OVERWRITE user_id ON meetup_rsvps TYPE int;
DEFINE FIELD OVERWRITE created_ms ON meetup_rsvps TYPE int;
DEFINE FIELD OVERWRITE state ON meetup_rsvps TYPE string DEFAULT "booked";
DEFINE FIELD OVERWRITE seq ON meetup_rsvps TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE attended_ms ON meetup_rsvps TYPE option<int>;
DEFINE INDEX OVERWRITE meetup_rsvps_pk ON meetup_rsvps FIELDS meetup_id, user_id UNIQUE;
DEFINE INDEX OVERWRITE meetup_rsvps_queue ON meetup_rsvps FIELDS meetup_id, state, seq;
DEFINE INDEX OVERWRITE meetup_rsvps_user ON meetup_rsvps FIELDS user_id;
-- CHECK (state IN ('booked', 'waiting'))

-- ---- meetups (key: integer record id) ----
DEFINE TABLE OVERWRITE meetups SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON meetups TYPE string;
DEFINE FIELD OVERWRITE venue_id ON meetups TYPE option<int>;
DEFINE FIELD OVERWRITE title ON meetups TYPE string;
DEFINE FIELD OVERWRITE description ON meetups TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE location ON meetups TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE starts_ms ON meetups TYPE int;
DEFINE FIELD OVERWRITE ends_ms ON meetups TYPE int;
DEFINE FIELD OVERWRITE capacity ON meetups TYPE option<int>;
DEFINE FIELD OVERWRITE members_only ON meetups TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE status ON meetups TYPE string DEFAULT "scheduled";
DEFINE FIELD OVERWRITE created_by ON meetups TYPE option<int>;
DEFINE FIELD OVERWRITE created_ms ON meetups TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON meetups TYPE int;
DEFINE FIELD OVERWRITE kind ON meetups TYPE string DEFAULT "in_person";
DEFINE FIELD OVERWRITE join_url ON meetups TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE cutoff_min ON meetups TYPE option<int>;
DEFINE FIELD OVERWRITE series_id ON meetups TYPE option<int>;
DEFINE FIELD OVERWRITE repeat_every ON meetups TYPE option<string>;
-- partial index meetups_series (series_id): ported by hand in a rules file
DEFINE INDEX OVERWRITE meetups_tenant ON meetups FIELDS tenant_id, starts_ms;
-- CHECK (length(title) BETWEEN 1 AND 120)
-- CHECK (length(description) <= 4000)
-- CHECK (length(location) <= 300)
-- CHECK (capacity IS NULL OR capacity > 0)
-- CHECK (members_only IN (0, 1))
-- CHECK (status IN ('scheduled','cancelled'))
-- CHECK (kind IN ('in_person', 'online'))
-- CHECK (length(join_url) <= 500)
-- CHECK (cutoff_min IS NULL OR cutoff_min BETWEEN 0 AND 525600)
-- CHECK (repeat_every IS NULL OR repeat_every IN ('week', 'month'))
-- CHECK (ends_ms > starts_ms)

-- ---- mfa_challenges (key: [token_hash]) ----
DEFINE TABLE OVERWRITE mfa_challenges SCHEMAFULL;
DEFINE FIELD OVERWRITE token_hash ON mfa_challenges TYPE bytes;
DEFINE FIELD OVERWRITE user_id ON mfa_challenges TYPE int;
DEFINE FIELD OVERWRITE device ON mfa_challenges TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE expires_ms ON mfa_challenges TYPE int;
DEFINE FIELD OVERWRITE attempts ON mfa_challenges TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE done ON mfa_challenges TYPE int DEFAULT 0;
DEFINE INDEX OVERWRITE mfa_challenges_pk ON mfa_challenges FIELDS token_hash UNIQUE;

-- ---- mt5_accounts (key: integer record id) ----
DEFINE TABLE OVERWRITE mt5_accounts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON mt5_accounts TYPE string;
DEFINE FIELD OVERWRITE user_id ON mt5_accounts TYPE int;
DEFINE FIELD OVERWRITE login ON mt5_accounts TYPE int;
DEFINE FIELD OVERWRITE server ON mt5_accounts TYPE string;
DEFINE FIELD OVERWRITE broker ON mt5_accounts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE mode ON mt5_accounts TYPE string DEFAULT "real";
DEFINE FIELD OVERWRITE ib_state ON mt5_accounts TYPE string DEFAULT "unverified";
DEFINE FIELD OVERWRITE ib_source ON mt5_accounts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE ib_note ON mt5_accounts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE ib_changed_ms ON mt5_accounts TYPE option<int>;
DEFINE FIELD OVERWRITE created_ms ON mt5_accounts TYPE int;
DEFINE INDEX OVERWRITE mt5_accounts_tenant_id_server_login ON mt5_accounts FIELDS tenant_id, server, login UNIQUE;
-- CHECK (login > 0)
-- CHECK (mode IN ('demo','contest','real'))
-- CHECK (ib_state IN ('unverified','listed','verified','rejected'))

-- ---- native_profile_clock (key: integer record id) ----
DEFINE TABLE OVERWRITE native_profile_clock SCHEMAFULL;
DEFINE FIELD OVERWRITE updated_ms ON native_profile_clock TYPE int;
-- CHECK (id = 1)
-- CHECK (updated_ms >= 0)

-- ---- native_profiles (key: [tenant_id, server]) ----
DEFINE TABLE OVERWRITE native_profiles SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON native_profiles TYPE string;
DEFINE FIELD OVERWRITE server ON native_profiles TYPE string;
DEFINE FIELD OVERWRITE broker ON native_profiles TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE nonce ON native_profiles TYPE bytes;
DEFINE FIELD OVERWRITE ciphertext ON native_profiles TYPE bytes;
DEFINE FIELD OVERWRITE updated_ms ON native_profiles TYPE int;
DEFINE FIELD OVERWRITE updated_by ON native_profiles TYPE int;
DEFINE INDEX OVERWRITE native_profiles_pk ON native_profiles FIELDS tenant_id, server UNIQUE;

-- ---- orderflow_certifications (key: [tenant_id, user_id]) ----
DEFINE TABLE OVERWRITE orderflow_certifications SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON orderflow_certifications TYPE string;
DEFINE FIELD OVERWRITE user_id ON orderflow_certifications TYPE int;
DEFINE FIELD OVERWRITE status ON orderflow_certifications TYPE string;
DEFINE FIELD OVERWRITE version ON orderflow_certifications TYPE int;
DEFINE FIELD OVERWRITE answers ON orderflow_certifications TYPE string;
DEFINE FIELD OVERWRITE certified_ms ON orderflow_certifications TYPE int;
DEFINE INDEX OVERWRITE orderflow_certifications_pk ON orderflow_certifications FIELDS tenant_id, user_id UNIQUE;
-- CHECK (status IN ('non_professional', 'professional'))
-- CHECK (json_valid(answers))

-- ---- orderflow_usage (key: [tenant_id, user_id, month, product]) ----
DEFINE TABLE OVERWRITE orderflow_usage SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON orderflow_usage TYPE string;
DEFINE FIELD OVERWRITE user_id ON orderflow_usage TYPE int;
DEFINE FIELD OVERWRITE month ON orderflow_usage TYPE string;
DEFINE FIELD OVERWRITE product ON orderflow_usage TYPE string;
DEFINE FIELD OVERWRITE first_ms ON orderflow_usage TYPE int;
DEFINE FIELD OVERWRITE last_ms ON orderflow_usage TYPE int;
DEFINE INDEX OVERWRITE orderflow_usage_pk ON orderflow_usage FIELDS tenant_id, user_id, month, product UNIQUE;
-- CHECK (length(month) = 7)

-- ---- paper_accounts (key: integer record id) ----
DEFINE TABLE OVERWRITE paper_accounts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON paper_accounts TYPE string;
DEFINE FIELD OVERWRITE user_id ON paper_accounts TYPE int;
DEFINE FIELD OVERWRITE name ON paper_accounts TYPE string;
DEFINE FIELD OVERWRITE currency ON paper_accounts TYPE string DEFAULT "USD";
DEFINE FIELD OVERWRITE starting_balance ON paper_accounts TYPE number;
DEFINE FIELD OVERWRITE balance ON paper_accounts TYPE number;
DEFINE FIELD OVERWRITE peak_equity ON paper_accounts TYPE number;
DEFINE FIELD OVERWRITE day_start_equity ON paper_accounts TYPE number;
DEFINE FIELD OVERWRITE day_key ON paper_accounts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE leverage ON paper_accounts TYPE int DEFAULT 100;
DEFINE FIELD OVERWRITE daily_dd_limit_pct ON paper_accounts TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE max_dd_limit_pct ON paper_accounts TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE profit_target_pct ON paper_accounts TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE status ON paper_accounts TYPE string DEFAULT "active";
DEFINE FIELD OVERWRITE created_ms ON paper_accounts TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON paper_accounts TYPE int;
DEFINE FIELD OVERWRITE config_version ON paper_accounts TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE settings_json ON paper_accounts TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE rulebook_json ON paper_accounts TYPE string DEFAULT "[]";
DEFINE INDEX OVERWRITE paper_accounts_user ON paper_accounts FIELDS tenant_id, user_id;
-- CHECK (length(name) BETWEEN 1 AND 80)
-- CHECK (currency IN ('USD','GBP','EUR'))
-- CHECK (starting_balance > 0)
-- CHECK (status IN ('active','breached','passed'))

-- ---- paper_orders (key: integer record id) ----
DEFINE TABLE OVERWRITE paper_orders SCHEMAFULL;
DEFINE FIELD OVERWRITE account_id ON paper_orders TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON paper_orders TYPE string;
DEFINE FIELD OVERWRITE user_id ON paper_orders TYPE int;
DEFINE FIELD OVERWRITE symbol ON paper_orders TYPE string;
DEFINE FIELD OVERWRITE kind ON paper_orders TYPE string;
DEFINE FIELD OVERWRITE volume ON paper_orders TYPE number;
DEFINE FIELD OVERWRITE price ON paper_orders TYPE number;
DEFINE FIELD OVERWRITE sl ON paper_orders TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE tp ON paper_orders TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE created_ms ON paper_orders TYPE int;
DEFINE FIELD OVERWRITE comment ON paper_orders TYPE string DEFAULT "";
DEFINE INDEX OVERWRITE paper_orders_account ON paper_orders FIELDS account_id;
-- CHECK (kind IN ('buy_limit','buy_stop','sell_limit','sell_stop'))
-- CHECK (volume > 0)
-- CHECK (price > 0)

-- ---- paper_positions (key: integer record id) ----
DEFINE TABLE OVERWRITE paper_positions SCHEMAFULL;
DEFINE FIELD OVERWRITE account_id ON paper_positions TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON paper_positions TYPE string;
DEFINE FIELD OVERWRITE user_id ON paper_positions TYPE int;
DEFINE FIELD OVERWRITE symbol ON paper_positions TYPE string;
DEFINE FIELD OVERWRITE side ON paper_positions TYPE string;
DEFINE FIELD OVERWRITE volume ON paper_positions TYPE number;
DEFINE FIELD OVERWRITE entry_price ON paper_positions TYPE number;
DEFINE FIELD OVERWRITE sl ON paper_positions TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE tp ON paper_positions TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE opened_ms ON paper_positions TYPE int;
DEFINE FIELD OVERWRITE comment ON paper_positions TYPE string DEFAULT "";
DEFINE INDEX OVERWRITE paper_positions_account ON paper_positions FIELDS account_id;
-- CHECK (side IN ('buy','sell'))
-- CHECK (volume > 0)
-- CHECK (entry_price > 0)

-- ---- paper_requests (key: [account_id, request_id]) ----
DEFINE TABLE OVERWRITE paper_requests SCHEMAFULL;
DEFINE FIELD OVERWRITE account_id ON paper_requests TYPE int;
DEFINE FIELD OVERWRITE request_id ON paper_requests TYPE string;
DEFINE FIELD OVERWRITE sent ON paper_requests TYPE string;
DEFINE FIELD OVERWRITE answer ON paper_requests TYPE string;
DEFINE FIELD OVERWRITE created_ms ON paper_requests TYPE int;
DEFINE INDEX OVERWRITE paper_requests_pk ON paper_requests FIELDS account_id, request_id UNIQUE;

-- ---- paper_trades (key: integer record id) ----
DEFINE TABLE OVERWRITE paper_trades SCHEMAFULL;
DEFINE FIELD OVERWRITE account_id ON paper_trades TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON paper_trades TYPE string;
DEFINE FIELD OVERWRITE user_id ON paper_trades TYPE int;
DEFINE FIELD OVERWRITE symbol ON paper_trades TYPE string;
DEFINE FIELD OVERWRITE side ON paper_trades TYPE string;
DEFINE FIELD OVERWRITE volume ON paper_trades TYPE number;
DEFINE FIELD OVERWRITE entry_price ON paper_trades TYPE number;
DEFINE FIELD OVERWRITE exit_price ON paper_trades TYPE number;
DEFINE FIELD OVERWRITE sl ON paper_trades TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE tp ON paper_trades TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE pnl ON paper_trades TYPE number;
DEFINE FIELD OVERWRITE r_multiple ON paper_trades TYPE number DEFAULT 0.0f;
DEFINE FIELD OVERWRITE reason ON paper_trades TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE opened_ms ON paper_trades TYPE int;
DEFINE FIELD OVERWRITE closed_ms ON paper_trades TYPE int;
DEFINE INDEX OVERWRITE paper_trades_account ON paper_trades FIELDS account_id, closed_ms;

-- ---- partner_applications (key: integer record id) ----
DEFINE TABLE OVERWRITE partner_applications SCHEMAFULL;
DEFINE FIELD OVERWRITE brand ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE contact ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE email ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE website ON partner_applications TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE message ON partner_applications TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE introduced_by ON partner_applications TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE plan ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE billing ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE terms ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE status ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE token_hash ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE code_hash ON partner_applications TYPE string;
DEFINE FIELD OVERWRITE tries ON partner_applications TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE tenant_id ON partner_applications TYPE option<string>;
DEFINE FIELD OVERWRITE owner_user ON partner_applications TYPE option<int>;
DEFINE FIELD OVERWRITE address ON partner_applications TYPE option<string>;
DEFINE FIELD OVERWRITE created_ms ON partner_applications TYPE int;
DEFINE FIELD OVERWRITE decided_ms ON partner_applications TYPE option<int>;
DEFINE INDEX OVERWRITE partner_applications_address ON partner_applications FIELDS address;
DEFINE INDEX OVERWRITE partner_applications_token ON partner_applications FIELDS token_hash;

-- ---- price_alert_triggers (key: [user_id, trigger_id]) ----
DEFINE TABLE OVERWRITE price_alert_triggers SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON price_alert_triggers TYPE int;
DEFINE FIELD OVERWRITE trigger_id ON price_alert_triggers TYPE string;
DEFINE FIELD OVERWRITE alert_id ON price_alert_triggers TYPE string;
DEFINE FIELD OVERWRITE version ON price_alert_triggers TYPE int;
DEFINE FIELD OVERWRITE at_ms ON price_alert_triggers TYPE int;
DEFINE FIELD OVERWRITE claimed_ms ON price_alert_triggers TYPE int;
DEFINE FIELD OVERWRITE price ON price_alert_triggers TYPE option<number>;
DEFINE FIELD OVERWRITE source ON price_alert_triggers TYPE string;
DEFINE FIELD OVERWRITE notified ON price_alert_triggers TYPE int;
DEFINE INDEX OVERWRITE price_alert_triggers_pk ON price_alert_triggers FIELDS user_id, trigger_id UNIQUE;
DEFINE INDEX OVERWRITE price_alert_triggers_alert ON price_alert_triggers FIELDS user_id, alert_id, version, claimed_ms;
-- CHECK (source IN ('device', 'hub'))
-- CHECK (notified IN (0, 1))

-- ---- price_alerts (key: [user_id, id]) ----
DEFINE TABLE OVERWRITE price_alerts SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON price_alerts TYPE int;
DEFINE FIELD OVERWRITE ident ON price_alerts TYPE string;
DEFINE FIELD OVERWRITE tenant_id ON price_alerts TYPE string;
DEFINE FIELD OVERWRITE symbol ON price_alerts TYPE string;
DEFINE FIELD OVERWRITE market ON price_alerts TYPE string;
DEFINE FIELD OVERWRITE rule ON price_alerts TYPE string;
DEFINE FIELD OVERWRITE version ON price_alerts TYPE int;
DEFINE FIELD OVERWRITE created_ms ON price_alerts TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON price_alerts TYPE int;
DEFINE INDEX OVERWRITE price_alerts_pk ON price_alerts FIELDS user_id, ident UNIQUE;
DEFINE INDEX OVERWRITE price_alerts_market ON price_alerts FIELDS market;
-- CHECK (length(id) BETWEEN 1 AND 128)
-- CHECK (json_valid(rule))
-- CHECK (version >= 1)

-- ---- recovery_codes (key: integer record id) ----
DEFINE TABLE OVERWRITE recovery_codes SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON recovery_codes TYPE int;
DEFINE FIELD OVERWRITE code_hash ON recovery_codes TYPE bytes;
DEFINE FIELD OVERWRITE used_ms ON recovery_codes TYPE option<int>;

-- ---- refresh_tokens (key: integer record id) ----
DEFINE TABLE OVERWRITE refresh_tokens SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON refresh_tokens TYPE int;
DEFINE FIELD OVERWRITE family ON refresh_tokens TYPE string;
DEFINE FIELD OVERWRITE token_hash ON refresh_tokens TYPE bytes;
DEFINE FIELD OVERWRITE expires_ms ON refresh_tokens TYPE int;
DEFINE FIELD OVERWRITE used ON refresh_tokens TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE revoked ON refresh_tokens TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE device ON refresh_tokens TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE created_ms ON refresh_tokens TYPE int;
DEFINE INDEX OVERWRITE refresh_family ON refresh_tokens FIELDS family;
DEFINE INDEX OVERWRITE refresh_tokens_token_hash ON refresh_tokens FIELDS token_hash UNIQUE;

-- ---- role_caps (key: [role_id, cap]) ----
DEFINE TABLE OVERWRITE role_caps SCHEMAFULL;
DEFINE FIELD OVERWRITE role_id ON role_caps TYPE int;
DEFINE FIELD OVERWRITE cap ON role_caps TYPE string;
DEFINE INDEX OVERWRITE role_caps_pk ON role_caps FIELDS role_id, cap UNIQUE;

-- ---- roles (key: integer record id) ----
DEFINE TABLE OVERWRITE roles SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON roles TYPE string;
DEFINE FIELD OVERWRITE key ON roles TYPE string;
DEFINE FIELD OVERWRITE name ON roles TYPE string;
DEFINE FIELD OVERWRITE builtin ON roles TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON roles TYPE int;
DEFINE INDEX OVERWRITE roles_tenant_id_key ON roles FIELDS tenant_id, key UNIQUE;
-- CHECK (key GLOB '[a-z0-9_]*' AND length(key) BETWEEN 2 AND 40)

-- ---- script_boosts (key: [script_id, user_id]) ----
DEFINE TABLE OVERWRITE script_boosts SCHEMAFULL;
DEFINE FIELD OVERWRITE script_id ON script_boosts TYPE int;
DEFINE FIELD OVERWRITE user_id ON script_boosts TYPE int;
DEFINE FIELD OVERWRITE rating ON script_boosts TYPE int DEFAULT 5;
DEFINE FIELD OVERWRITE review ON script_boosts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE created_ms ON script_boosts TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON script_boosts TYPE int;
DEFINE INDEX OVERWRITE script_boosts_pk ON script_boosts FIELDS script_id, user_id UNIQUE;
DEFINE INDEX OVERWRITE script_boosts_script ON script_boosts FIELDS script_id;
-- CHECK (rating BETWEEN 1 AND 5)

-- ---- script_entitlements (key: [script_id, user_id]) ----
DEFINE TABLE OVERWRITE script_entitlements SCHEMAFULL;
DEFINE FIELD OVERWRITE script_id ON script_entitlements TYPE int;
DEFINE FIELD OVERWRITE user_id ON script_entitlements TYPE int;
DEFINE FIELD OVERWRITE kind ON script_entitlements TYPE string DEFAULT "paid";
DEFINE FIELD OVERWRITE expires_ms ON script_entitlements TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON script_entitlements TYPE int;
DEFINE INDEX OVERWRITE script_entitlements_pk ON script_entitlements FIELDS script_id, user_id UNIQUE;
-- CHECK (kind IN ('paid', 'trial', 'invite'))

-- ---- script_installs (key: [user_id, script_id]) ----
DEFINE TABLE OVERWRITE script_installs SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON script_installs TYPE int;
DEFINE FIELD OVERWRITE script_id ON script_installs TYPE int;
DEFINE FIELD OVERWRITE inputs ON script_installs TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE created_ms ON script_installs TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON script_installs TYPE int;
DEFINE INDEX OVERWRITE script_installs_pk ON script_installs FIELDS user_id, script_id UNIQUE;
DEFINE INDEX OVERWRITE script_installs_script ON script_installs FIELDS script_id;

-- ---- script_versions (key: [script_id, version]) ----
DEFINE TABLE OVERWRITE script_versions SCHEMAFULL;
DEFINE FIELD OVERWRITE script_id ON script_versions TYPE int;
DEFINE FIELD OVERWRITE version ON script_versions TYPE int;
DEFINE FIELD OVERWRITE source ON script_versions TYPE string;
DEFINE FIELD OVERWRITE created_ms ON script_versions TYPE int;
DEFINE INDEX OVERWRITE script_versions_pk ON script_versions FIELDS script_id, version UNIQUE;
-- CHECK (length(CAST(source AS BLOB)) <= 65536)

-- ---- scripts (key: integer record id) ----
DEFINE TABLE OVERWRITE scripts SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON scripts TYPE string;
DEFINE FIELD OVERWRITE owner_id ON scripts TYPE int;
DEFINE FIELD OVERWRITE name ON scripts TYPE string;
DEFINE FIELD OVERWRITE description ON scripts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE visibility ON scripts TYPE string DEFAULT "private";
DEFINE FIELD OVERWRITE version ON scripts TYPE int DEFAULT 1;
DEFINE FIELD OVERWRITE forked_from ON scripts TYPE option<int>;
DEFINE FIELD OVERWRITE forked_version ON scripts TYPE option<int>;
DEFINE FIELD OVERWRITE created_ms ON scripts TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON scripts TYPE int;
DEFINE FIELD OVERWRITE language ON scripts TYPE string DEFAULT "rhai";
DEFINE FIELD OVERWRITE kind ON scripts TYPE string DEFAULT "indicator";
DEFINE FIELD OVERWRITE access_tier ON scripts TYPE string DEFAULT "open";
DEFINE FIELD OVERWRITE price_cents ON scripts TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE trial_days ON scripts TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE category ON scripts TYPE string DEFAULT "General";
DEFINE FIELD OVERWRITE tags ON scripts TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE verified_backtest ON scripts TYPE string DEFAULT "";
DEFINE INDEX OVERWRITE scripts_forked_from ON scripts FIELDS forked_from;
DEFINE INDEX OVERWRITE scripts_tenant ON scripts FIELDS tenant_id, visibility;
DEFINE INDEX OVERWRITE scripts_owner_id_name ON scripts FIELDS owner_id, name UNIQUE;
-- CHECK (length(name) BETWEEN 1 AND 60)
-- CHECK (length(description) <= 500)
-- CHECK (visibility IN ('private','followers','brand','public'))

-- ---- shared_chart_views (key: [slug]) ----
DEFINE TABLE OVERWRITE shared_chart_views SCHEMAFULL;
DEFINE FIELD OVERWRITE slug ON shared_chart_views TYPE string;
DEFINE FIELD OVERWRITE tenant_id ON shared_chart_views TYPE string;
DEFINE FIELD OVERWRITE owner_user_id ON shared_chart_views TYPE int;
DEFINE FIELD OVERWRITE owner_name ON shared_chart_views TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE title ON shared_chart_views TYPE string;
DEFINE FIELD OVERWRITE view_json ON shared_chart_views TYPE string;
DEFINE FIELD OVERWRITE created_ms ON shared_chart_views TYPE int;
DEFINE INDEX OVERWRITE shared_chart_views_pk ON shared_chart_views FIELDS slug UNIQUE;
DEFINE INDEX OVERWRITE shared_chart_views_tenant ON shared_chart_views FIELDS tenant_id, created_ms;
-- CHECK (length(title) BETWEEN 1 AND 120)
-- CHECK (json_valid(view_json))

-- ---- snapshots (key: text record id) ----
DEFINE TABLE OVERWRITE snapshots SCHEMAFULL;
DEFINE FIELD OVERWRITE state ON snapshots TYPE string;
DEFINE FIELD OVERWRITE content_type ON snapshots TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE bytes ON snapshots TYPE option<bytes>;
DEFINE FIELD OVERWRITE size ON snapshots TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE error ON snapshots TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE fetched_ms ON snapshots TYPE int;
-- CHECK (state IN ('ready','failed'))
-- CHECK (size <= 5242880)

-- ---- social_identities (key: [user_id, provider]) ----
DEFINE TABLE OVERWRITE social_identities SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON social_identities TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON social_identities TYPE string;
DEFINE FIELD OVERWRITE provider ON social_identities TYPE string;
DEFINE FIELD OVERWRITE subject ON social_identities TYPE string;
DEFINE FIELD OVERWRITE label ON social_identities TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE created_ms ON social_identities TYPE int;
DEFINE FIELD OVERWRITE last_used_ms ON social_identities TYPE option<int>;
DEFINE INDEX OVERWRITE social_identities_pk ON social_identities FIELDS user_id, provider UNIQUE;
DEFINE INDEX OVERWRITE social_identities_subject ON social_identities FIELDS provider, subject UNIQUE;
-- CHECK (provider IN ('google','facebook','x'))

-- ---- speed_samples (key: integer record id) ----
DEFINE TABLE OVERWRITE speed_samples SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON speed_samples TYPE int;
DEFINE FIELD OVERWRITE device ON speed_samples TYPE string;
DEFINE FIELD OVERWRITE kind ON speed_samples TYPE string;
DEFINE FIELD OVERWRITE symbol ON speed_samples TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE ms ON speed_samples TYPE int;
DEFINE FIELD OVERWRITE at_ms ON speed_samples TYPE int;
DEFINE INDEX OVERWRITE speed_samples_at ON speed_samples FIELDS at_ms;

-- ---- telegram_bot_versions (key: [tenant_id]) ----
DEFINE TABLE OVERWRITE telegram_bot_versions SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON telegram_bot_versions TYPE string;
DEFINE FIELD OVERWRITE version ON telegram_bot_versions TYPE int;
DEFINE INDEX OVERWRITE telegram_bot_versions_pk ON telegram_bot_versions FIELDS tenant_id UNIQUE;
-- CHECK (version > 0)

-- ---- telegram_bots (key: [tenant_id]) ----
DEFINE TABLE OVERWRITE telegram_bots SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON telegram_bots TYPE string;
DEFINE FIELD OVERWRITE nonce ON telegram_bots TYPE bytes;
DEFINE FIELD OVERWRITE token ON telegram_bots TYPE bytes;
DEFINE FIELD OVERWRITE username ON telegram_bots TYPE string;
DEFINE FIELD OVERWRITE groups ON telegram_bots TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE next_update ON telegram_bots TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE updated_ms ON telegram_bots TYPE int;
DEFINE INDEX OVERWRITE telegram_bots_pk ON telegram_bots FIELDS tenant_id UNIQUE;

-- ---- telegram_links (key: [code_hash]) ----
DEFINE TABLE OVERWRITE telegram_links SCHEMAFULL;
DEFINE FIELD OVERWRITE code_hash ON telegram_links TYPE bytes;
DEFINE FIELD OVERWRITE user_id ON telegram_links TYPE int;
DEFINE FIELD OVERWRITE expires_ms ON telegram_links TYPE int;
DEFINE INDEX OVERWRITE telegram_links_pk ON telegram_links FIELDS code_hash UNIQUE;

-- ---- telegram_members (key: [tenant_id, chat_id, telegram_id]) ----
DEFINE TABLE OVERWRITE telegram_members SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON telegram_members TYPE string;
DEFINE FIELD OVERWRITE chat_id ON telegram_members TYPE int;
DEFINE FIELD OVERWRITE telegram_id ON telegram_members TYPE int;
DEFINE FIELD OVERWRITE user_id ON telegram_members TYPE int;
DEFINE FIELD OVERWRITE joined_ms ON telegram_members TYPE int;
DEFINE FIELD OVERWRITE removed_ms ON telegram_members TYPE option<int>;
DEFINE INDEX OVERWRITE telegram_members_pk ON telegram_members FIELDS tenant_id, chat_id, telegram_id UNIQUE;

-- ---- tenant_ancestors (key: [tenant_id, ancestor_id]) ----
DEFINE TABLE OVERWRITE tenant_ancestors SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON tenant_ancestors TYPE string;
DEFINE FIELD OVERWRITE ancestor_id ON tenant_ancestors TYPE string;
DEFINE INDEX OVERWRITE tenant_ancestors_pk ON tenant_ancestors FIELDS tenant_id, ancestor_id UNIQUE;
-- CHECK (tenant_id <> ancestor_id)

-- ---- tenant_channels (key: [tenant_id, channel_id]) ----
DEFINE TABLE OVERWRITE tenant_channels SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON tenant_channels TYPE string;
DEFINE FIELD OVERWRITE channel_id ON tenant_channels TYPE int;
DEFINE FIELD OVERWRITE access ON tenant_channels TYPE string DEFAULT "grant";
DEFINE FIELD OVERWRITE label ON tenant_channels TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE created_ms ON tenant_channels TYPE int;
DEFINE FIELD OVERWRITE trailing_allowed ON tenant_channels TYPE int DEFAULT 1;
DEFINE INDEX OVERWRITE tenant_channels_pk ON tenant_channels FIELDS tenant_id, channel_id UNIQUE;
-- CHECK (access IN ('grant','ib'))
-- CHECK (trailing_allowed IN (0, 1))

-- ---- tenant_domains (key: [host]) ----
DEFINE TABLE OVERWRITE tenant_domains SCHEMAFULL;
DEFINE FIELD OVERWRITE host ON tenant_domains TYPE string;
DEFINE FIELD OVERWRITE tenant_id ON tenant_domains TYPE string;
DEFINE FIELD OVERWRITE verified_ms ON tenant_domains TYPE option<int>;
DEFINE FIELD OVERWRITE created_ms ON tenant_domains TYPE int;
DEFINE FIELD OVERWRITE created_by ON tenant_domains TYPE option<int>;
DEFINE INDEX OVERWRITE tenant_domains_pk ON tenant_domains FIELDS host UNIQUE;
DEFINE INDEX OVERWRITE tenant_domains_tenant ON tenant_domains FIELDS tenant_id;

-- ---- tenants (key: text record id) ----
DEFINE TABLE OVERWRITE tenants SCHEMAFULL;
DEFINE FIELD OVERWRITE name ON tenants TYPE string;
DEFINE FIELD OVERWRITE accent ON tenants TYPE string DEFAULT "#D9A441";
DEFINE FIELD OVERWRITE status ON tenants TYPE string DEFAULT "active";
DEFINE FIELD OVERWRITE registration ON tenants TYPE string DEFAULT "open";
DEFINE FIELD OVERWRITE platform ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE logo_type ON tenants TYPE option<string>;
DEFINE FIELD OVERWRITE logo ON tenants TYPE option<bytes>;
DEFINE FIELD OVERWRITE created_ms ON tenants TYPE int;
DEFINE FIELD OVERWRITE providers_can_share ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE members_can_share ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE live_streaming ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE copy_markup ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE tradingview_snapshots ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE public_scripts ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE journal ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE live_calls ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE hubs_and_events ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE trader_profiles ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE academy ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE orderflow ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE orderflow_gold_hub ON tenants TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE parent_id ON tenants TYPE option<string>;
DEFINE FIELD OVERWRITE academy_risk_gate ON tenants TYPE int DEFAULT 0;
-- partial index one_platform (platform): ported by hand in a rules file
-- CHECK (id GLOB '[a-z0-9]*' AND length(id) BETWEEN 2 AND 40)
-- CHECK (status IN ('active','suspended'))
-- CHECK (registration IN ('open','closed'))
-- CHECK (platform IN (0, 1))
-- CHECK (providers_can_share IN (0, 1))
-- CHECK (members_can_share IN (0, 1))
-- CHECK (live_streaming IN (0, 1))
-- CHECK (copy_markup IN (0, 1))
-- CHECK (public_scripts IN (0, 1))
-- CHECK (journal IN (0, 1))
-- CHECK (live_calls IN (0, 1))
-- CHECK (hubs_and_events IN (0, 1))
-- CHECK (trader_profiles IN (0, 1))
-- CHECK (academy IN (0, 1))
-- CHECK (orderflow IN (0, 1))
-- CHECK (orderflow_gold_hub IN (0, 1))
-- CHECK (academy_risk_gate IN (0, 1))

-- ---- trader_path (key: [user_id, position]) ----
DEFINE TABLE OVERWRITE trader_path SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON trader_path TYPE int;
DEFINE FIELD OVERWRITE position ON trader_path TYPE int;
DEFINE FIELD OVERWRITE kind ON trader_path TYPE string;
DEFINE FIELD OVERWRITE title ON trader_path TYPE string;
DEFINE FIELD OVERWRITE url ON trader_path TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE course_id ON trader_path TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE note ON trader_path TYPE string DEFAULT "";
DEFINE INDEX OVERWRITE trader_path_pk ON trader_path FIELDS user_id, position UNIQUE;
-- CHECK (position >= 0)
-- CHECK (kind IN ('course','lesson','link','note'))
-- CHECK (length(title) BETWEEN 1 AND 120)
-- CHECK (length(note) <= 1000)

-- ---- trader_profiles (key: [user_id]) ----
DEFINE TABLE OVERWRITE trader_profiles SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON trader_profiles TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON trader_profiles TYPE string;
DEFINE FIELD OVERWRITE headline ON trader_profiles TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE bio ON trader_profiles TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE specialities ON trader_profiles TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE learning_notes ON trader_profiles TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE avatar_type ON trader_profiles TYPE option<string>;
DEFINE FIELD OVERWRITE avatar ON trader_profiles TYPE option<bytes>;
DEFINE FIELD OVERWRITE updated_ms ON trader_profiles TYPE int;
DEFINE INDEX OVERWRITE trader_profiles_pk ON trader_profiles FIELDS user_id UNIQUE;
-- CHECK (length(headline) <= 120)
-- CHECK (length(bio) <= 4000)
-- CHECK (length(learning_notes) <= 8000)

-- ---- training_cms_courses (key: [tenant_id, id]) ----
DEFINE TABLE OVERWRITE training_cms_courses SCHEMAFULL;
DEFINE FIELD OVERWRITE ident ON training_cms_courses TYPE string;
DEFINE FIELD OVERWRITE tenant_id ON training_cms_courses TYPE string;
DEFINE FIELD OVERWRITE title ON training_cms_courses TYPE string;
DEFINE FIELD OVERWRITE summary ON training_cms_courses TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE sort_order ON training_cms_courses TYPE int DEFAULT 20;
DEFINE FIELD OVERWRITE published ON training_cms_courses TYPE int DEFAULT 1;
DEFINE FIELD OVERWRITE payload_json ON training_cms_courses TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE updated_by ON training_cms_courses TYPE option<int>;
DEFINE FIELD OVERWRITE updated_ms ON training_cms_courses TYPE int;
DEFINE INDEX OVERWRITE training_cms_courses_pk ON training_cms_courses FIELDS tenant_id, ident UNIQUE;
-- CHECK (length(title) BETWEEN 1 AND 140)
-- CHECK (published IN (0, 1))
-- CHECK (json_valid(payload_json))

-- ---- training_states (key: [user_id]) ----
DEFINE TABLE OVERWRITE training_states SCHEMAFULL;
DEFINE FIELD OVERWRITE user_id ON training_states TYPE int;
DEFINE FIELD OVERWRITE tenant_id ON training_states TYPE string;
DEFINE FIELD OVERWRITE risk_status ON training_states TYPE string DEFAULT "not_started";
DEFINE FIELD OVERWRITE risk_reasons ON training_states TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE risk_updated_ms ON training_states TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE completed_json ON training_states TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE quizzes_json ON training_states TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE drills_json ON training_states TYPE string DEFAULT "{}";
DEFINE FIELD OVERWRITE certs_json ON training_states TYPE string DEFAULT "[]";
DEFINE FIELD OVERWRITE streak_days ON training_states TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE last_active_day ON training_states TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE updated_ms ON training_states TYPE int DEFAULT 0;
DEFINE INDEX OVERWRITE training_states_pk ON training_states FIELDS user_id UNIQUE;
DEFINE INDEX OVERWRITE training_states_tenant ON training_states FIELDS tenant_id, risk_status;
-- CHECK (risk_status IN ('not_started','hold','cleared'))
-- CHECK (json_valid(risk_reasons))
-- CHECK (json_valid(completed_json))
-- CHECK (json_valid(quizzes_json))
-- CHECK (json_valid(drills_json))
-- CHECK (json_valid(certs_json))

-- ---- users (key: integer record id) ----
DEFINE TABLE OVERWRITE users SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON users TYPE string;
DEFINE FIELD OVERWRITE email ON users TYPE string;
DEFINE FIELD OVERWRITE name ON users TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE password_hash ON users TYPE string;
DEFINE FIELD OVERWRITE role_id ON users TYPE int;
DEFINE FIELD OVERWRITE status ON users TYPE string DEFAULT "active";
DEFINE FIELD OVERWRITE telegram ON users TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE created_ms ON users TYPE int;
DEFINE FIELD OVERWRITE totp_nonce ON users TYPE option<bytes>;
DEFINE FIELD OVERWRITE totp_secret ON users TYPE option<bytes>;
DEFINE FIELD OVERWRITE totp_enabled ON users TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE totp_last_step ON users TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE email_codes ON users TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE whatsapp ON users TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE telegram_id ON users TYPE option<int>;
DEFINE FIELD OVERWRITE vantage_user_id ON users TYPE option<int>;
DEFINE FIELD OVERWRITE member_status ON users TYPE string DEFAULT "active";
DEFINE FIELD OVERWRITE provider ON users TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE erased_ms ON users TYPE option<int>;
DEFINE FIELD OVERWRITE must_change_password ON users TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE share_anonymized_stats ON users TYPE int DEFAULT 1;
DEFINE INDEX OVERWRITE users_tenant_id_email ON users FIELDS tenant_id, email UNIQUE;
DEFINE INDEX OVERWRITE users_telegram ON users FIELDS tenant_id, telegram_id;
DEFINE INDEX OVERWRITE users_vantage ON users FIELDS tenant_id, vantage_user_id;
-- CHECK (status IN ('active','disabled'))
-- CHECK (provider IN (0, 1))
-- CHECK (must_change_password IN (0, 1))
-- CHECK (share_anonymized_stats IN (0, 1))

-- ---- venues (key: integer record id) ----
DEFINE TABLE OVERWRITE venues SCHEMAFULL;
DEFINE FIELD OVERWRITE tenant_id ON venues TYPE string;
DEFINE FIELD OVERWRITE name ON venues TYPE string;
DEFINE FIELD OVERWRITE city ON venues TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE address ON venues TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE description ON venues TYPE string DEFAULT "";
DEFINE FIELD OVERWRITE members_only ON venues TYPE int DEFAULT 0;
DEFINE FIELD OVERWRITE created_ms ON venues TYPE int;
DEFINE FIELD OVERWRITE updated_ms ON venues TYPE int;
DEFINE INDEX OVERWRITE venues_tenant ON venues FIELDS tenant_id;
-- CHECK (length(name) BETWEEN 1 AND 80)
-- CHECK (length(city) <= 80)
-- CHECK (length(address) <= 300)
-- CHECK (length(description) <= 2000)
-- CHECK (members_only IN (0, 1))

-- ---- foreign keys ----
DEFINE EVENT OVERWRITE fk_academy_attempts_0 ON TABLE academy_attempts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.user_id != $after.user_id))) AND $after.tenant_id != NONE AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_attempts.tenant_id,user_id -> academy_learners" };
};
DEFINE EVENT OVERWRITE fk_academy_attempts_0_parent ON TABLE academy_learners WHEN $event = "DELETE" THEN {
    DELETE academy_attempts WHERE tenant_id = $before.tenant_id AND user_id = $before.user_id;
};
DEFINE EVENT OVERWRITE fk_academy_chart_attempts_0 ON TABLE academy_chart_attempts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.user_id != $after.user_id))) AND $after.tenant_id != NONE AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_chart_attempts.tenant_id,user_id -> academy_learners" };
};
DEFINE EVENT OVERWRITE fk_academy_chart_attempts_0_parent ON TABLE academy_learners WHEN $event = "DELETE" THEN {
    DELETE academy_chart_attempts WHERE tenant_id = $before.tenant_id AND user_id = $before.user_id;
};
DEFINE EVENT OVERWRITE fk_academy_children_0 ON TABLE academy_children WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.child_kind != $after.child_kind OR $before.child_id != $after.child_id))) AND $after.tenant_id != NONE AND $after.child_kind != NONE AND $after.child_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.tenant_id AND kind = $after.child_kind AND source_id = $after.child_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_children.tenant_id,child_kind,child_id -> academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_children_0_parent ON TABLE academy_records WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_children WHERE tenant_id = $before.tenant_id AND child_kind = $before.kind AND child_id = $before.source_id LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_children still points at academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_children_1 ON TABLE academy_children WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.parent_kind != $after.parent_kind OR $before.parent_id != $after.parent_id))) AND $after.tenant_id != NONE AND $after.parent_kind != NONE AND $after.parent_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.tenant_id AND kind = $after.parent_kind AND source_id = $after.parent_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_children.tenant_id,parent_kind,parent_id -> academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_children_1_parent ON TABLE academy_records WHEN $event = "DELETE" THEN {
    DELETE academy_children WHERE tenant_id = $before.tenant_id AND parent_kind = $before.kind AND parent_id = $before.source_id;
};
DEFINE EVENT OVERWRITE fk_academy_cms_commands_0 ON TABLE academy_cms_commands WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.actor_id != $after.actor_id))) AND $after.actor_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_cms_commands.actor_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_cms_commands_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_cms_commands WHERE actor_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_cms_commands still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_cms_commands_1 ON TABLE academy_cms_commands WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_cms_commands.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_cms_commands_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_cms_commands WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_cms_commands still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_cms_revisions_0 ON TABLE academy_cms_revisions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.kind != $after.kind OR $before.source_id != $after.source_id))) AND $after.tenant_id != NONE AND $after.kind != NONE AND $after.source_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.tenant_id AND kind = $after.kind AND source_id = $after.source_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_cms_revisions.tenant_id,kind,source_id -> academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_cms_revisions_0_parent ON TABLE academy_records WHEN $event = "DELETE" THEN {
    DELETE academy_cms_revisions WHERE tenant_id = $before.tenant_id AND kind = $before.kind AND source_id = $before.source_id;
};
DEFINE EVENT OVERWRITE fk_academy_course_offers_0 ON TABLE academy_course_offers WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.owner_tenant != $after.owner_tenant OR $before.course_id != $after.course_id))) AND $after.owner_tenant != NONE AND $after.course_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_course_shares WHERE owner_tenant = $after.owner_tenant AND course_id = $after.course_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_course_offers.owner_tenant,course_id -> academy_course_shares" };
};
DEFINE EVENT OVERWRITE fk_academy_course_offers_0_parent ON TABLE academy_course_shares WHEN $event = "DELETE" THEN {
    DELETE academy_course_offers WHERE owner_tenant = $before.owner_tenant AND course_id = $before.course_id;
};
DEFINE EVENT OVERWRITE fk_academy_course_offers_1 ON TABLE academy_course_offers WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.actor_id != $after.actor_id))) AND $after.actor_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_course_offers.actor_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_course_offers_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_course_offers WHERE actor_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_course_offers still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_course_offers_2 ON TABLE academy_course_offers WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_course_offers.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_course_offers_2_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_course_offers WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_course_offers still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_course_shares_0 ON TABLE academy_course_shares WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.owner_tenant != $after.owner_tenant OR $before.kind != $after.kind OR $before.course_id != $after.course_id))) AND $after.owner_tenant != NONE AND $after.kind != NONE AND $after.course_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.owner_tenant AND kind = $after.kind AND source_id = $after.course_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_course_shares.owner_tenant,kind,course_id -> academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_course_shares_0_parent ON TABLE academy_records WHEN $event = "DELETE" THEN {
    DELETE academy_course_shares WHERE owner_tenant = $before.tenant_id AND kind = $before.kind AND course_id = $before.source_id;
};
DEFINE EVENT OVERWRITE fk_academy_course_shares_1 ON TABLE academy_course_shares WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.actor_id != $after.actor_id))) AND $after.actor_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_course_shares.actor_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_course_shares_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_course_shares WHERE actor_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_course_shares still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_identities_0 ON TABLE academy_identities WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_identities.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_identities_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE academy_identities WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_academy_identities_1 ON TABLE academy_identities WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_identities.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_identities_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_identities WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_identities still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_instruments_0 ON TABLE academy_instruments WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.approved_by != $after.approved_by))) AND $after.approved_by != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.approved_by) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_instruments.approved_by -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_instruments_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_instruments WHERE approved_by = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_instruments still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_instruments_1 ON TABLE academy_instruments WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_instruments.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_instruments_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_instruments WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_instruments still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_learner_facts_0 ON TABLE academy_learner_facts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.user_id != $after.user_id))) AND $after.tenant_id != NONE AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_learner_facts.tenant_id,user_id -> academy_learners" };
};
DEFINE EVENT OVERWRITE fk_academy_learner_facts_0_parent ON TABLE academy_learners WHEN $event = "DELETE" THEN {
    DELETE academy_learner_facts WHERE tenant_id = $before.tenant_id AND user_id = $before.user_id;
};
DEFINE EVENT OVERWRITE fk_academy_learners_0 ON TABLE academy_learners WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.source_user != $after.source_user))) AND $after.tenant_id != NONE AND $after.source_user != NONE THEN {
    IF count(SELECT VALUE id FROM academy_identities WHERE tenant_id = $after.tenant_id AND source_user = $after.source_user LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_learners.tenant_id,source_user -> academy_identities" };
};
DEFINE EVENT OVERWRITE fk_academy_learners_0_parent ON TABLE academy_identities WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $before.tenant_id AND source_user = $before.source_user LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_learners still points at academy_identities" };
};
DEFINE EVENT OVERWRITE fk_academy_learners_1 ON TABLE academy_learners WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_learners.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_learners_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE academy_learners WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_academy_learners_2 ON TABLE academy_learners WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_learners.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_learners_2_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_learners still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_links_0 ON TABLE academy_links WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.target_kind != $after.target_kind OR $before.target_id != $after.target_id))) AND $after.tenant_id != NONE AND $after.target_kind != NONE AND $after.target_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.tenant_id AND kind = $after.target_kind AND source_id = $after.target_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_links.tenant_id,target_kind,target_id -> academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_links_0_parent ON TABLE academy_records WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_links WHERE tenant_id = $before.tenant_id AND target_kind = $before.kind AND target_id = $before.source_id LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_links still points at academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_links_1 ON TABLE academy_links WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.parent_kind != $after.parent_kind OR $before.parent_id != $after.parent_id))) AND $after.tenant_id != NONE AND $after.parent_kind != NONE AND $after.parent_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = $after.tenant_id AND kind = $after.parent_kind AND source_id = $after.parent_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_links.tenant_id,parent_kind,parent_id -> academy_records" };
};
DEFINE EVENT OVERWRITE fk_academy_links_1_parent ON TABLE academy_records WHEN $event = "DELETE" THEN {
    DELETE academy_links WHERE tenant_id = $before.tenant_id AND parent_kind = $before.kind AND parent_id = $before.source_id;
};
DEFINE EVENT OVERWRITE fk_academy_live_facts_0 ON TABLE academy_live_facts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.user_id != $after.user_id))) AND $after.tenant_id != NONE AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_live_facts.tenant_id,user_id -> academy_learners" };
};
DEFINE EVENT OVERWRITE fk_academy_live_facts_0_parent ON TABLE academy_learners WHEN $event = "DELETE" THEN {
    DELETE academy_live_facts WHERE tenant_id = $before.tenant_id AND user_id = $before.user_id;
};
DEFINE EVENT OVERWRITE fk_academy_media_upload_commands_0 ON TABLE academy_media_upload_commands WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.upload_id != $after.upload_id))) AND $after.tenant_id != NONE AND $after.upload_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_media_uploads WHERE tenant_id = $after.tenant_id AND ident = $after.upload_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_media_upload_commands.tenant_id,upload_id -> academy_media_uploads" };
};
DEFINE EVENT OVERWRITE fk_academy_media_upload_commands_0_parent ON TABLE academy_media_uploads WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_media_upload_commands WHERE tenant_id = $before.tenant_id AND upload_id = $before.ident LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_media_upload_commands still points at academy_media_uploads" };
};
DEFINE EVENT OVERWRITE fk_academy_media_upload_commands_1 ON TABLE academy_media_upload_commands WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.actor_id != $after.actor_id))) AND $after.actor_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_media_upload_commands.actor_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_media_upload_commands_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_media_upload_commands WHERE actor_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_media_upload_commands still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_media_uploads_0 ON TABLE academy_media_uploads WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.actor_id != $after.actor_id))) AND $after.actor_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_media_uploads.actor_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_media_uploads_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_media_uploads WHERE actor_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_media_uploads still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_media_uploads_1 ON TABLE academy_media_uploads WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_media_uploads.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_media_uploads_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_media_uploads WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_media_uploads still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_path_order_0 ON TABLE academy_path_order WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_path_order.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_path_order_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_path_order WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_path_order still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_progress_0 ON TABLE academy_progress WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.user_id != $after.user_id))) AND $after.tenant_id != NONE AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_progress.tenant_id,user_id -> academy_learners" };
};
DEFINE EVENT OVERWRITE fk_academy_progress_0_parent ON TABLE academy_learners WHEN $event = "DELETE" THEN {
    DELETE academy_progress WHERE tenant_id = $before.tenant_id AND user_id = $before.user_id;
};
DEFINE EVENT OVERWRITE fk_academy_records_0 ON TABLE academy_records WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_records.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_records_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_records WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_records still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_risk_reviews_0 ON TABLE academy_risk_reviews WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id OR $before.user_id != $after.user_id))) AND $after.tenant_id != NONE AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM academy_learners WHERE tenant_id = $after.tenant_id AND user_id = $after.user_id LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_risk_reviews.tenant_id,user_id -> academy_learners" };
};
DEFINE EVENT OVERWRITE fk_academy_risk_reviews_0_parent ON TABLE academy_learners WHEN $event = "DELETE" THEN {
    DELETE academy_risk_reviews WHERE tenant_id = $before.tenant_id AND user_id = $before.user_id;
};
DEFINE EVENT OVERWRITE fk_academy_risk_reviews_1 ON TABLE academy_risk_reviews WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.actor_id != $after.actor_id))) AND $after.actor_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.actor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_risk_reviews.actor_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_risk_reviews_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_risk_reviews WHERE actor_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_risk_reviews still points at users" };
};
DEFINE EVENT OVERWRITE fk_academy_saved_lessons_0 ON TABLE academy_saved_lessons WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_saved_lessons.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_academy_saved_lessons_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE academy_saved_lessons WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_academy_saved_lessons_1 ON TABLE academy_saved_lessons WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: academy_saved_lessons.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_academy_saved_lessons_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM academy_saved_lessons WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: academy_saved_lessons still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_access_tokens_0 ON TABLE access_tokens WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: access_tokens.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_access_tokens_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM access_tokens WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: access_tokens still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_access_tokens_1 ON TABLE access_tokens WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: access_tokens.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_access_tokens_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE access_tokens WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_account_configs_0 ON TABLE account_configs WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: account_configs.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_account_configs_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE account_configs WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_account_configs_1 ON TABLE account_configs WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: account_configs.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_account_configs_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM account_configs WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: account_configs still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_account_configs_2 ON TABLE account_configs WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.account_id != $after.account_id))) AND $after.account_id != NONE THEN {
    IF count(SELECT VALUE id FROM mt5_accounts WHERE id = type::record('mt5_accounts', $after.account_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: account_configs.account_id -> mt5_accounts" };
};
DEFINE EVENT OVERWRITE fk_account_configs_2_parent ON TABLE mt5_accounts WHEN $event = "DELETE" THEN {
    DELETE account_configs WHERE account_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_auth_codes_0 ON TABLE auth_codes WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: auth_codes.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_auth_codes_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE auth_codes WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_calendar_feeds_0 ON TABLE calendar_feeds WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: calendar_feeds.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_calendar_feeds_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM calendar_feeds WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: calendar_feeds still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_calendar_feeds_1 ON TABLE calendar_feeds WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: calendar_feeds.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_calendar_feeds_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE calendar_feeds WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_chart_copies_0 ON TABLE chart_copies WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.chart_id != $after.chart_id))) AND $after.chart_id != NONE THEN {
    IF count(SELECT VALUE id FROM charts WHERE id = type::record('charts', $after.chart_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: chart_copies.chart_id -> charts" };
};
DEFINE EVENT OVERWRITE fk_chart_copies_0_parent ON TABLE charts WHEN $event = "DELETE" THEN {
    DELETE chart_copies WHERE chart_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_chart_copies_1 ON TABLE chart_copies WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: chart_copies.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_chart_copies_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE chart_copies WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_chart_workspaces_0 ON TABLE chart_workspaces WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: chart_workspaces.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_chart_workspaces_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM chart_workspaces WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: chart_workspaces still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_chart_workspaces_1 ON TABLE chart_workspaces WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: chart_workspaces.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_chart_workspaces_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE chart_workspaces WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_charts_0 ON TABLE charts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.owner_id != $after.owner_id))) AND $after.owner_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.owner_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: charts.owner_id -> users" };
};
DEFINE EVENT OVERWRITE fk_charts_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE charts WHERE owner_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_charts_1 ON TABLE charts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: charts.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_charts_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM charts WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: charts still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_devices_0 ON TABLE devices WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: devices.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_devices_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE devices WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_devices_1 ON TABLE devices WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: devices.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_devices_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM devices WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: devices still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_follows_0 ON TABLE follows WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.provider_id != $after.provider_id))) AND $after.provider_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.provider_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: follows.provider_id -> users" };
};
DEFINE EVENT OVERWRITE fk_follows_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE follows WHERE provider_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_follows_1 ON TABLE follows WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.follower_id != $after.follower_id))) AND $after.follower_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.follower_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: follows.follower_id -> users" };
};
DEFINE EVENT OVERWRITE fk_follows_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE follows WHERE follower_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_grants_0 ON TABLE grants WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.channel_id != $after.channel_id))) AND $after.channel_id != NONE THEN {
    IF count(SELECT VALUE id FROM channels WHERE id = type::record('channels', $after.channel_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: grants.channel_id -> channels" };
};
DEFINE EVENT OVERWRITE fk_grants_0_parent ON TABLE channels WHEN $event = "DELETE" THEN {
    DELETE grants WHERE channel_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_grants_1 ON TABLE grants WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: grants.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_grants_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE grants WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_ib_captures_0 ON TABLE ib_captures WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: ib_captures.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_captures_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM ib_captures WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: ib_captures still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_clients_0 ON TABLE ib_clients WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: ib_clients.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_clients_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM ib_clients WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: ib_clients still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_rebate_days_0 ON TABLE ib_rebate_days WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: ib_rebate_days.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_rebate_days_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM ib_rebate_days WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: ib_rebate_days still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_rebates_0 ON TABLE ib_rebates WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: ib_rebates.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_ib_rebates_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM ib_rebates WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: ib_rebates still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_journal_accounts_0 ON TABLE journal_accounts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_accounts.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_journal_accounts_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE journal_accounts WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_journal_entries_0 ON TABLE journal_entries WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_entries.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_journal_entries_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE journal_entries WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_journal_entries_1 ON TABLE journal_entries WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_entries.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_journal_entries_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM journal_entries WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: journal_entries still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_journal_images_0 ON TABLE journal_images WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_images.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_journal_images_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE journal_images WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_journal_images_1 ON TABLE journal_images WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.entry_id != $after.entry_id))) AND $after.entry_id != NONE THEN {
    IF count(SELECT VALUE id FROM journal_entries WHERE id = type::record('journal_entries', $after.entry_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_images.entry_id -> journal_entries" };
};
DEFINE EVENT OVERWRITE fk_journal_images_1_parent ON TABLE journal_entries WHEN $event = "DELETE" THEN {
    DELETE journal_images WHERE entry_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_journal_shares_0 ON TABLE journal_shares WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.viewer_id != $after.viewer_id))) AND $after.viewer_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.viewer_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_shares.viewer_id -> users" };
};
DEFINE EVENT OVERWRITE fk_journal_shares_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE journal_shares WHERE viewer_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_journal_shares_1 ON TABLE journal_shares WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.owner_id != $after.owner_id))) AND $after.owner_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.owner_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: journal_shares.owner_id -> users" };
};
DEFINE EVENT OVERWRITE fk_journal_shares_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE journal_shares WHERE owner_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_live_alerts_0 ON TABLE live_alerts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: live_alerts.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_live_alerts_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE live_alerts WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_live_reminders_0 ON TABLE live_reminders WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.session_id != $after.session_id))) AND $after.session_id != NONE THEN {
    IF count(SELECT VALUE id FROM live_sessions WHERE id = type::record('live_sessions', $after.session_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: live_reminders.session_id -> live_sessions" };
};
DEFINE EVENT OVERWRITE fk_live_reminders_0_parent ON TABLE live_sessions WHEN $event = "DELETE" THEN {
    DELETE live_reminders WHERE session_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_live_sessions_0 ON TABLE live_sessions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.educator_id != $after.educator_id))) AND $after.educator_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.educator_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: live_sessions.educator_id -> users" };
};
DEFINE EVENT OVERWRITE fk_live_sessions_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    UPDATE live_sessions SET educator_id = NONE WHERE educator_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_live_sessions_1 ON TABLE live_sessions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: live_sessions.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_live_sessions_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM live_sessions WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: live_sessions still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_markup_0 ON TABLE markup WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.chart_id != $after.chart_id))) AND $after.chart_id != NONE THEN {
    IF count(SELECT VALUE id FROM charts WHERE id = type::record('charts', $after.chart_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: markup.chart_id -> charts" };
};
DEFINE EVENT OVERWRITE fk_markup_0_parent ON TABLE charts WHEN $event = "DELETE" THEN {
    DELETE markup WHERE chart_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_meetup_reminders_0 ON TABLE meetup_reminders WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.meetup_id != $after.meetup_id))) AND $after.meetup_id != NONE THEN {
    IF count(SELECT VALUE id FROM meetups WHERE id = type::record('meetups', $after.meetup_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: meetup_reminders.meetup_id -> meetups" };
};
DEFINE EVENT OVERWRITE fk_meetup_reminders_0_parent ON TABLE meetups WHEN $event = "DELETE" THEN {
    DELETE meetup_reminders WHERE meetup_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_meetup_rsvps_0 ON TABLE meetup_rsvps WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: meetup_rsvps.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_meetup_rsvps_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE meetup_rsvps WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_meetup_rsvps_1 ON TABLE meetup_rsvps WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.meetup_id != $after.meetup_id))) AND $after.meetup_id != NONE THEN {
    IF count(SELECT VALUE id FROM meetups WHERE id = type::record('meetups', $after.meetup_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: meetup_rsvps.meetup_id -> meetups" };
};
DEFINE EVENT OVERWRITE fk_meetup_rsvps_1_parent ON TABLE meetups WHEN $event = "DELETE" THEN {
    DELETE meetup_rsvps WHERE meetup_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_meetups_0 ON TABLE meetups WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.venue_id != $after.venue_id))) AND $after.venue_id != NONE THEN {
    IF count(SELECT VALUE id FROM venues WHERE id = type::record('venues', $after.venue_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: meetups.venue_id -> venues" };
};
DEFINE EVENT OVERWRITE fk_meetups_0_parent ON TABLE venues WHEN $event = "DELETE" THEN {
    UPDATE meetups SET venue_id = NONE WHERE venue_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_meetups_1 ON TABLE meetups WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: meetups.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_meetups_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM meetups WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: meetups still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_mfa_challenges_0 ON TABLE mfa_challenges WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: mfa_challenges.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_mfa_challenges_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE mfa_challenges WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_mt5_accounts_0 ON TABLE mt5_accounts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: mt5_accounts.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_mt5_accounts_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE mt5_accounts WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_mt5_accounts_1 ON TABLE mt5_accounts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: mt5_accounts.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_mt5_accounts_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM mt5_accounts WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: mt5_accounts still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_native_profiles_0 ON TABLE native_profiles WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: native_profiles.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_native_profiles_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM native_profiles WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: native_profiles still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_orderflow_certifications_0 ON TABLE orderflow_certifications WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: orderflow_certifications.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_orderflow_certifications_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE orderflow_certifications WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_orderflow_certifications_1 ON TABLE orderflow_certifications WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: orderflow_certifications.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_orderflow_certifications_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM orderflow_certifications WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: orderflow_certifications still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_orderflow_usage_0 ON TABLE orderflow_usage WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: orderflow_usage.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_orderflow_usage_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE orderflow_usage WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_orderflow_usage_1 ON TABLE orderflow_usage WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: orderflow_usage.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_orderflow_usage_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM orderflow_usage WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: orderflow_usage still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_accounts_0 ON TABLE paper_accounts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_accounts.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_paper_accounts_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE paper_accounts WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_accounts_1 ON TABLE paper_accounts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_accounts.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_accounts_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM paper_accounts WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: paper_accounts still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_orders_0 ON TABLE paper_orders WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_orders.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_paper_orders_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE paper_orders WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_orders_1 ON TABLE paper_orders WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_orders.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_orders_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM paper_orders WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: paper_orders still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_orders_2 ON TABLE paper_orders WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.account_id != $after.account_id))) AND $after.account_id != NONE THEN {
    IF count(SELECT VALUE id FROM paper_accounts WHERE id = type::record('paper_accounts', $after.account_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_orders.account_id -> paper_accounts" };
};
DEFINE EVENT OVERWRITE fk_paper_orders_2_parent ON TABLE paper_accounts WHEN $event = "DELETE" THEN {
    DELETE paper_orders WHERE account_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_positions_0 ON TABLE paper_positions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_positions.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_paper_positions_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE paper_positions WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_positions_1 ON TABLE paper_positions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_positions.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_positions_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM paper_positions WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: paper_positions still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_positions_2 ON TABLE paper_positions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.account_id != $after.account_id))) AND $after.account_id != NONE THEN {
    IF count(SELECT VALUE id FROM paper_accounts WHERE id = type::record('paper_accounts', $after.account_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_positions.account_id -> paper_accounts" };
};
DEFINE EVENT OVERWRITE fk_paper_positions_2_parent ON TABLE paper_accounts WHEN $event = "DELETE" THEN {
    DELETE paper_positions WHERE account_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_requests_0 ON TABLE paper_requests WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.account_id != $after.account_id))) AND $after.account_id != NONE THEN {
    IF count(SELECT VALUE id FROM paper_accounts WHERE id = type::record('paper_accounts', $after.account_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_requests.account_id -> paper_accounts" };
};
DEFINE EVENT OVERWRITE fk_paper_requests_0_parent ON TABLE paper_accounts WHEN $event = "DELETE" THEN {
    DELETE paper_requests WHERE account_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_trades_0 ON TABLE paper_trades WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_trades.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_paper_trades_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE paper_trades WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_paper_trades_1 ON TABLE paper_trades WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_trades.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_trades_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM paper_trades WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: paper_trades still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_paper_trades_2 ON TABLE paper_trades WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.account_id != $after.account_id))) AND $after.account_id != NONE THEN {
    IF count(SELECT VALUE id FROM paper_accounts WHERE id = type::record('paper_accounts', $after.account_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: paper_trades.account_id -> paper_accounts" };
};
DEFINE EVENT OVERWRITE fk_paper_trades_2_parent ON TABLE paper_accounts WHEN $event = "DELETE" THEN {
    DELETE paper_trades WHERE account_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_price_alert_triggers_0 ON TABLE price_alert_triggers WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: price_alert_triggers.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_price_alert_triggers_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE price_alert_triggers WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_price_alerts_0 ON TABLE price_alerts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: price_alerts.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_price_alerts_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM price_alerts WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: price_alerts still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_price_alerts_1 ON TABLE price_alerts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: price_alerts.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_price_alerts_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE price_alerts WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_recovery_codes_0 ON TABLE recovery_codes WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: recovery_codes.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_recovery_codes_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE recovery_codes WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_refresh_tokens_0 ON TABLE refresh_tokens WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: refresh_tokens.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_refresh_tokens_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE refresh_tokens WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_role_caps_0 ON TABLE role_caps WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.role_id != $after.role_id))) AND $after.role_id != NONE THEN {
    IF count(SELECT VALUE id FROM roles WHERE id = type::record('roles', $after.role_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: role_caps.role_id -> roles" };
};
DEFINE EVENT OVERWRITE fk_role_caps_0_parent ON TABLE roles WHEN $event = "DELETE" THEN {
    DELETE role_caps WHERE role_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_roles_0 ON TABLE roles WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: roles.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_roles_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    DELETE roles WHERE tenant_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_boosts_0 ON TABLE script_boosts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_boosts.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_script_boosts_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE script_boosts WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_boosts_1 ON TABLE script_boosts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.script_id != $after.script_id))) AND $after.script_id != NONE THEN {
    IF count(SELECT VALUE id FROM scripts WHERE id = type::record('scripts', $after.script_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_boosts.script_id -> scripts" };
};
DEFINE EVENT OVERWRITE fk_script_boosts_1_parent ON TABLE scripts WHEN $event = "DELETE" THEN {
    DELETE script_boosts WHERE script_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_entitlements_0 ON TABLE script_entitlements WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_entitlements.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_script_entitlements_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE script_entitlements WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_entitlements_1 ON TABLE script_entitlements WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.script_id != $after.script_id))) AND $after.script_id != NONE THEN {
    IF count(SELECT VALUE id FROM scripts WHERE id = type::record('scripts', $after.script_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_entitlements.script_id -> scripts" };
};
DEFINE EVENT OVERWRITE fk_script_entitlements_1_parent ON TABLE scripts WHEN $event = "DELETE" THEN {
    DELETE script_entitlements WHERE script_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_installs_0 ON TABLE script_installs WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.script_id != $after.script_id))) AND $after.script_id != NONE THEN {
    IF count(SELECT VALUE id FROM scripts WHERE id = type::record('scripts', $after.script_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_installs.script_id -> scripts" };
};
DEFINE EVENT OVERWRITE fk_script_installs_0_parent ON TABLE scripts WHEN $event = "DELETE" THEN {
    DELETE script_installs WHERE script_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_installs_1 ON TABLE script_installs WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_installs.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_script_installs_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE script_installs WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_script_versions_0 ON TABLE script_versions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.script_id != $after.script_id))) AND $after.script_id != NONE THEN {
    IF count(SELECT VALUE id FROM scripts WHERE id = type::record('scripts', $after.script_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: script_versions.script_id -> scripts" };
};
DEFINE EVENT OVERWRITE fk_script_versions_0_parent ON TABLE scripts WHEN $event = "DELETE" THEN {
    DELETE script_versions WHERE script_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_scripts_0 ON TABLE scripts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.forked_from != $after.forked_from))) AND $after.forked_from != NONE THEN {
    IF count(SELECT VALUE id FROM scripts WHERE id = type::record('scripts', $after.forked_from) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: scripts.forked_from -> scripts" };
};
DEFINE EVENT OVERWRITE fk_scripts_0_parent ON TABLE scripts WHEN $event = "DELETE" THEN {
    UPDATE scripts SET forked_from = NONE WHERE forked_from = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_scripts_1 ON TABLE scripts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.owner_id != $after.owner_id))) AND $after.owner_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.owner_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: scripts.owner_id -> users" };
};
DEFINE EVENT OVERWRITE fk_scripts_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE scripts WHERE owner_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_scripts_2 ON TABLE scripts WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: scripts.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_scripts_2_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM scripts WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: scripts still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_shared_chart_views_0 ON TABLE shared_chart_views WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.owner_user_id != $after.owner_user_id))) AND $after.owner_user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.owner_user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: shared_chart_views.owner_user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_shared_chart_views_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE shared_chart_views WHERE owner_user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_shared_chart_views_1 ON TABLE shared_chart_views WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: shared_chart_views.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_shared_chart_views_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM shared_chart_views WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: shared_chart_views still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_social_identities_0 ON TABLE social_identities WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: social_identities.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_social_identities_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM social_identities WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: social_identities still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_social_identities_1 ON TABLE social_identities WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: social_identities.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_social_identities_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE social_identities WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_telegram_bot_versions_0 ON TABLE telegram_bot_versions WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: telegram_bot_versions.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_telegram_bot_versions_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM telegram_bot_versions WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: telegram_bot_versions still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_telegram_bots_0 ON TABLE telegram_bots WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: telegram_bots.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_telegram_bots_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM telegram_bots WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: telegram_bots still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_telegram_links_0 ON TABLE telegram_links WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: telegram_links.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_telegram_links_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE telegram_links WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_telegram_members_0 ON TABLE telegram_members WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: telegram_members.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_telegram_members_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM telegram_members WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: telegram_members still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_tenant_ancestors_0 ON TABLE tenant_ancestors WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.ancestor_id != $after.ancestor_id))) AND $after.ancestor_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.ancestor_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: tenant_ancestors.ancestor_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_tenant_ancestors_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    DELETE tenant_ancestors WHERE ancestor_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_tenant_ancestors_1 ON TABLE tenant_ancestors WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: tenant_ancestors.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_tenant_ancestors_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    DELETE tenant_ancestors WHERE tenant_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_tenant_channels_0 ON TABLE tenant_channels WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.channel_id != $after.channel_id))) AND $after.channel_id != NONE THEN {
    IF count(SELECT VALUE id FROM channels WHERE id = type::record('channels', $after.channel_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: tenant_channels.channel_id -> channels" };
};
DEFINE EVENT OVERWRITE fk_tenant_channels_0_parent ON TABLE channels WHEN $event = "DELETE" THEN {
    DELETE tenant_channels WHERE channel_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_tenant_channels_1 ON TABLE tenant_channels WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: tenant_channels.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_tenant_channels_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    DELETE tenant_channels WHERE tenant_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_tenant_domains_0 ON TABLE tenant_domains WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: tenant_domains.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_tenant_domains_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    DELETE tenant_domains WHERE tenant_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_tenants_0 ON TABLE tenants WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.parent_id != $after.parent_id))) AND $after.parent_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.parent_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: tenants.parent_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_tenants_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM tenants WHERE parent_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: tenants still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_trader_path_0 ON TABLE trader_path WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: trader_path.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_trader_path_0_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE trader_path WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_trader_profiles_0 ON TABLE trader_profiles WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: trader_profiles.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_trader_profiles_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM trader_profiles WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: trader_profiles still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_trader_profiles_1 ON TABLE trader_profiles WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: trader_profiles.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_trader_profiles_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE trader_profiles WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_training_cms_courses_0 ON TABLE training_cms_courses WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: training_cms_courses.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_training_cms_courses_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM training_cms_courses WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: training_cms_courses still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_training_states_0 ON TABLE training_states WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: training_states.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_training_states_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM training_states WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: training_states still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_training_states_1 ON TABLE training_states WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.user_id != $after.user_id))) AND $after.user_id != NONE THEN {
    IF count(SELECT VALUE id FROM users WHERE id = type::record('users', $after.user_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: training_states.user_id -> users" };
};
DEFINE EVENT OVERWRITE fk_training_states_1_parent ON TABLE users WHEN $event = "DELETE" THEN {
    DELETE training_states WHERE user_id = record::id($before.id);
};
DEFINE EVENT OVERWRITE fk_users_0 ON TABLE users WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.role_id != $after.role_id))) AND $after.role_id != NONE THEN {
    IF count(SELECT VALUE id FROM roles WHERE id = type::record('roles', $after.role_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: users.role_id -> roles" };
};
DEFINE EVENT OVERWRITE fk_users_0_parent ON TABLE roles WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM users WHERE role_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: users still points at roles" };
};
DEFINE EVENT OVERWRITE fk_users_1 ON TABLE users WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: users.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_users_1_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM users WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: users still points at tenants" };
};
DEFINE EVENT OVERWRITE fk_venues_0 ON TABLE venues WHEN ($event = "CREATE" OR ($event = "UPDATE" AND ($before.tenant_id != $after.tenant_id))) AND $after.tenant_id != NONE THEN {
    IF count(SELECT VALUE id FROM tenants WHERE id = type::record('tenants', $after.tenant_id) LIMIT 1) = 0 { THROW "FOREIGN KEY constraint failed: venues.tenant_id -> tenants" };
};
DEFINE EVENT OVERWRITE fk_venues_0_parent ON TABLE tenants WHEN $event = "DELETE" THEN {
    IF count(SELECT VALUE id FROM venues WHERE tenant_id = record::id($before.id) LIMIT 1) > 0 { THROW "FOREIGN KEY constraint failed: venues still points at tenants" };
};
