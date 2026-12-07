//! HTTP handlers for the Unified Training Platform (`/v1/public/training/*`,
//! `/v1/training/*`, and `/v1/admin/training/*`).

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::{HeaderMap, Uri};
use serde::Deserialize;
use serde_json::{Value, json};

use super::site;
use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::store;
use crate::training::{self, RiskGateAnswers};

/// `GET /v1/public/training/catalogue`: SEO-friendly public syllabus for all 9 tracks
/// (plus any published custom brand courses). Zero answer keys ever sent.
pub async fn public_catalogue(
    AxState(hub): AxState<State>,
    uri: Uri,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let tenant_id = site::request_host(&uri, &headers)
        .and_then(|h| site::brand_for_host(&hub, &h).ok().flatten())
        .map(|t| t.id)
        .unwrap_or_else(|| "talyon".into());
    let c = hub.db.lock().unwrap();
    let tracks = training::catalogue_for_tenant(&c, &tenant_id, false)?;
    Ok(Json(json!({
        "tracks": tracks,
        "uk_support": training::uk_support_resources(),
    })))
}

/// `GET /v1/training/me`: authenticated learner's state, Risk Gate status, Readiness Score,
/// and brand-scoped tracks.
pub async fn get_me(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let st = training::load_state(&c, caller.user.id)?;
    let tracks = training::catalogue_for_tenant(&c, &caller.user.tenant_id, false)?;
    Ok(Json(json!({
        "state": st,
        "tracks": tracks,
        "uk_support": training::uk_support_resources(),
    })))
}

/// `POST /v1/training/risk-gate`: mandatory Step 0 "Should You Be Trading?" assessment.
pub async fn submit_risk_gate(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(answers): Json<RiskGateAnswers>,
) -> ApiResult<Json<Value>> {
    let (status, reasons) = training::evaluate_risk_gate(&answers);
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let mut st = training::load_state(&c, caller.user.id)?;
    st.risk_status = status.into();
    st.risk_reasons = reasons;
    st.risk_updated_ms = now_ms;
    training::touch_streak(&mut st, now_ms);
    st.readiness_score = training::compute_readiness_score(&st);
    training::save_state(&c, &caller.user.tenant_id, caller.user.id, &st, now_ms)?;
    store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "training.risk_gate",
        &format!("user:{}", caller.user.id),
        json!({ "status": st.risk_status }),
    )?;
    Ok(Json(json!({
        "state": st,
        "uk_support": training::uk_support_resources(),
    })))
}

/// `POST /v1/training/lessons/:id/complete`: mark a lesson complete (enforces Risk Gate first).
pub async fn complete_lesson(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(lesson_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let lid = lesson_id.trim();
    if lid.is_empty() || lid.len() > 120 {
        return Err(ApiError::bad("invalid lesson id"));
    }
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let mut st = training::load_state(&c, caller.user.id)?;
    if st.risk_status != "cleared" {
        return Err(ApiError::forbid(
            "Complete Step 0 ('Should You Be Trading?') first before progressing through training lessons.",
        ));
    }
    if !st.completed_lessons.iter().any(|x| x == lid) {
        st.completed_lessons.push(lid.to_string());
    }
    training::touch_streak(&mut st, now_ms);
    st.readiness_score = training::compute_readiness_score(&st);
    training::save_state(&c, &caller.user.tenant_id, caller.user.id, &st, now_ms)?;
    Ok(Json(json!({ "state": st })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuizAttemptReq {
    pub answers: Vec<usize>,
}

/// `POST /v1/training/quizzes/:id/attempt`: server-side grading with explanations.
pub async fn submit_quiz(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(quiz_id): Path<String>,
    Json(req): Json<QuizAttemptReq>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let mut st = training::load_state(&c, caller.user.id)?;
    if st.risk_status != "cleared" {
        return Err(ApiError::forbid(
            "Complete Step 0 ('Should You Be Trading?') first before taking training assessments.",
        ));
    }
    let tracks = training::catalogue_for_tenant(&c, &caller.user.tenant_id, false)?;
    let track = tracks
        .into_iter()
        .find(|t| t.quiz_id == quiz_id)
        .ok_or_else(ApiError::not_found)?;
    if req.answers.len() != track.quiz_questions.len() {
        return Err(ApiError::bad(
            "please answer every question before submitting",
        ));
    }
    let mut correct = 0usize;
    let mut feedback = Vec::new();
    for (q, ans) in track.quiz_questions.iter().zip(req.answers.iter()) {
        let ok = *ans == q.correct_index;
        if ok {
            correct += 1;
        }
        feedback.push(json!({
            "question_id": q.id,
            "correct": ok,
            "explanation": q.explanation,
        }));
    }
    let total = track.quiz_questions.len().max(1);
    let score_pct = ((correct * 100) / total) as u32;
    let passed = score_pct >= track.quiz_pass_pct;

    let prev_passed = st
        .quiz_scores
        .get(&quiz_id)
        .and_then(|v| v.get("passed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let prev_best = st
        .quiz_scores
        .get(&quiz_id)
        .and_then(|v| v.get("best_pct"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    st.quiz_scores.insert(
        quiz_id.clone(),
        json!({
            "best_pct": prev_best.max(score_pct),
            "last_pct": score_pct,
            "passed": prev_passed || passed,
            "at_ms": now_ms,
        }),
    );
    training::touch_streak(&mut st, now_ms);
    st.readiness_score = training::compute_readiness_score(&st);
    training::save_state(&c, &caller.user.tenant_id, caller.user.id, &st, now_ms)?;

    Ok(Json(json!({
        "quiz_id": quiz_id,
        "score_pct": score_pct,
        "pass_pct": track.quiz_pass_pct,
        "passed": passed,
        "feedback": feedback,
        "state": st,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrillSubmitReq {
    pub passed: bool,
    pub score_pct: u32,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub max_risk_pct: f64,
}

/// `POST /v1/training/drills/:id/submit`: record Chart Drill / Replay Challenge / Pine Lab completion
/// and issue a verifiable Readiness Certificate when graduation criteria are met.
pub async fn submit_drill(
    AxState(hub): AxState<State>,
    caller: Caller,
    Path(drill_id): Path<String>,
    Json(req): Json<DrillSubmitReq>,
) -> ApiResult<Json<Value>> {
    let did = drill_id.trim();
    if did.is_empty() || did.len() > 120 {
        return Err(ApiError::bad("invalid drill id"));
    }
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let mut st = training::load_state(&c, caller.user.id)?;
    if st.risk_status != "cleared" {
        return Err(ApiError::forbid(
            "Complete Step 0 ('Should You Be Trading?') first.",
        ));
    }
    // Enforce max <= 1.0% risk discipline on replay drills
    let disciplined = req.passed && (req.max_risk_pct <= 1.05 || !did.starts_with("replay:"));
    st.drills_passed.insert(
        did.to_string(),
        json!({
            "passed": disciplined,
            "score_pct": req.score_pct.min(100),
            "summary": req.summary.chars().take(240).collect::<String>(),
            "max_risk_pct": req.max_risk_pct,
            "at_ms": now_ms,
        }),
    );

    let mut issued_cert: Option<Value> = None;
    let risk_quiz_ok = st
        .quiz_scores
        .get("quiz:risk_knowledge")
        .and_then(|v| v.get("passed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if disciplined
        && risk_quiz_ok
        && (did == "replay:graduation-challenge" || st.drills_passed.len() >= 3)
        && st.certificates.is_empty()
    {
        let cert = json!({
            "id": format!("cert_{}", crate::auth::random_token(6)),
            "title": "Risk-First Trading Readiness Certificate",
            "holder": if caller.user.name.trim().is_empty() { "Member" } else { caller.user.name.trim() },
            "tenant_id": caller.user.tenant_id,
            "issued_ms": now_ms,
        });
        st.certificates.push(cert.clone());
        issued_cert = Some(cert);
    }

    training::touch_streak(&mut st, now_ms);
    st.readiness_score = training::compute_readiness_score(&st);
    training::save_state(&c, &caller.user.tenant_id, caller.user.id, &st, now_ms)?;

    Ok(Json(json!({
        "drill_id": did,
        "passed": disciplined,
        "certificate_issued": issued_cert,
        "state": st,
    })))
}

/// `GET /v1/training/coach`: Journal-Driven Personalised Coach.
pub async fn coach(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let st = training::load_state(&c, caller.user.id)?;
    let out = training::build_personalised_coach(&c, caller.user.id, &st)?;
    Ok(Json(out))
}

// ---- Staff Training CMS & Safeguarding Review Queue (/v1/admin/training/*) ----

pub async fn admin_courses(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let tracks = training::catalogue_for_tenant(&c, &a.tenant, true)?;
    Ok(Json(json!({ "tracks": tracks })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpsertCmsCourseReq {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default = "d_sort")]
    pub sort_order: i64,
    #[serde(default = "d_true")]
    pub published: bool,
    #[serde(default)]
    pub lessons: Vec<training::TrainingLesson>,
}

fn d_sort() -> i64 {
    20
}
fn d_true() -> bool {
    true
}

pub async fn admin_upsert_course(
    AxState(hub): AxState<State>,
    a: Actor,
    Json(req): Json<UpsertCmsCourseReq>,
) -> ApiResult<Json<Value>> {
    let raw_id = req.id.trim().to_ascii_lowercase();
    if raw_id.is_empty()
        || raw_id.len() > 80
        || !raw_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':'))
    {
        return Err(ApiError::bad(
            "course id must use letters, digits, -, _ or :",
        ));
    }
    let cid = if raw_id.starts_with("custom:") {
        raw_id
    } else {
        format!("custom:{raw_id}")
    };
    let title = req.title.trim();
    if title.is_empty() || title.len() > 140 {
        return Err(ApiError::bad("title must be 1 to 140 characters"));
    }
    let payload = json!({ "lessons": req.lessons });
    let payload_str = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    crate::training::upsert_cms_course(
        &c,
        &cid,
        &a.tenant,
        title,
        req.summary.trim(),
        req.sort_order,
        req.published,
        &payload_str,
        a.id(),
        now_ms,
    )?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "training.cms_upsert",
        &cid,
        json!({ "title": title }),
    )?;
    Ok(Json(json!({ "ok": true, "id": cid })))
}

pub async fn admin_delete_course(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let cid = if id.starts_with("custom:") {
        id
    } else {
        format!("custom:{id}")
    };
    let c = hub.db.lock().unwrap();
    crate::training::delete_cms_course(&c, &a.tenant, &cid)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "training.cms_delete",
        &cid,
        json!({}),
    )?;
    Ok(Json(json!({ "ok": true, "deleted": cid })))
}

/// `GET /v1/admin/training/risk-reviews`: list brand learners currently on Safeguarding Hold + summary stats.
pub async fn admin_risk_reviews(AxState(hub): AxState<State>, a: Actor) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let mut holds = Vec::new();
    let mut cleared_count = 0i64;
    let mut hold_count = 0i64;
    if let Some(sq) = c.sqlite() {
        let (cl, hl): (i64, i64) = sq
            .query_row(
                "SELECT
                    COALESCE(SUM(CASE WHEN risk_status = 'cleared' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN risk_status = 'hold' THEN 1 ELSE 0 END), 0)
                 FROM training_states WHERE tenant_id = ?1",
                [&a.tenant],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(crate::storage::sqlite::error)?;
        cleared_count = cl;
        hold_count = hl;

        let mut stmt = sq
            .prepare(
                "SELECT t.user_id, COALESCE(u.name, ''), COALESCE(u.email, ''), t.risk_reasons, t.risk_updated_ms
                 FROM training_states t
                 JOIN users u ON u.id = t.user_id
                 WHERE t.tenant_id = ?1 AND t.risk_status = 'hold'
                 ORDER BY t.risk_updated_ms DESC LIMIT 50",
            )
            .map_err(crate::storage::sqlite::error)?;
        let rows = stmt
            .query_map([&a.tenant], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(crate::storage::sqlite::error)?;
        for row in rows {
            let (uid, name, email, reasons_str, updated_ms) =
                row.map_err(crate::storage::sqlite::error)?;
            let reasons: Vec<String> = serde_json::from_str(&reasons_str).unwrap_or_default();
            holds.push(json!({
                "user_id": uid,
                "name": name,
                "email": email,
                "reasons": reasons,
                "updated_ms": updated_ms,
            }));
        }
    }
    Ok(Json(json!({
        "cleared_learners": cleared_count,
        "hold_learners": hold_count,
        "holds": holds,
    })))
}

/// `POST /v1/admin/training/risk-reviews/:user_id/clear`: staff clears a learner's Safeguarding Hold after conversation.
pub async fn admin_clear_hold(
    AxState(hub): AxState<State>,
    a: Actor,
    Path(user_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let now_ms = hub.now_ms();
    let c = hub.db.lock().unwrap();
    let _target = store::user_in(&c, &a.tenant, user_id)?.ok_or_else(ApiError::not_found)?;
    let mut st = training::load_state(&c, user_id)?;
    st.risk_status = "cleared".into();
    st.risk_reasons.clear();
    st.risk_updated_ms = now_ms;
    st.readiness_score = training::compute_readiness_score(&st);
    training::save_state(&c, &a.tenant, user_id, &st, now_ms)?;
    store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "training.risk_hold_cleared",
        &format!("user:{user_id}"),
        json!({}),
    )?;
    Ok(Json(
        json!({ "ok": true, "user_id": user_id, "risk_status": "cleared" }),
    ))
}
