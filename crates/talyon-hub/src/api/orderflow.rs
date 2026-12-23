//! Order flow over HTTP: what is offered, and past frames for scrolling back
//! and replay. Live frames are on the stream (api/stream.rs). With the
//! brand's switch off, or a member not in good standing, both answer 404.
use axum::Json;
use axum::extract::{Query, State as AxState};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, Caller, State};
use crate::orderflow;
use talyon_orderflow::frame::Kinds;

/// The longest span one history request covers.
const MAX_SPAN_MS: i64 = 6 * 3_600_000;

fn allowed(hub: &State, caller: &Caller, sym: &str) -> ApiResult<bool> {
    let c = hub.db.lock().unwrap();
    Ok(orderflow::allowed(&c, &hub.btc_users(), &caller.user, sym)?)
}

/// `GET /v1/orderflow`: the instruments this member can see.
pub async fn list(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let mut symbols = Vec::new();
    for f in hub.orderflow.visible_to(&caller.user.tenant_id) {
        if !allowed(&hub, &caller, f.symbol())? {
            continue;
        }
        let meta: Value = serde_json::from_str(&f.meta()).unwrap_or(Value::Null);
        symbols.push(json!({
            "sym": f.symbol(), "source": meta["source"], "pd": meta["pd"], "qd": meta["qd"], "lot": meta["lot"],
            "venues": meta["venues"], "res": [f.cfg.heat_ms, f.cfg.heat_ms * 5, f.cfg.heat_ms * 15],
        }));
    }
    let enabled = {
        let c = hub.db.lock().unwrap();
        crate::charts::in_good_standing(&caller.user)
            && orderflow::btc_allowed(&c, &hub.btc_users(), caller.user.id, &caller.user.tenant_id)?
    };
    let gold = {
        let c = hub.db.lock().unwrap();
        let on = crate::community::enabled(
            &c,
            &caller.user.tenant_id,
            crate::community::Feature::OrderflowGoldHub,
        )?;
        let running = hub
            .orderflow
            .for_tenant(&caller.user.tenant_id, "XAUUSD")
            .is_some();
        let certified =
            orderflow::licence::may_receive(&c, &caller.user.tenant_id, caller.user.id)?;
        json!({"offered": on && running, "certified": certified})
    };
    Ok(Json(
        json!({"enabled": enabled, "symbols": symbols, "brand_gold": gold}),
    ))
}

/// `GET /v1/me/orderflow/certification`: the questions and my answers.
/// Only where the brand serves its own licensed gold data.
pub async fn certification(AxState(hub): AxState<State>, caller: Caller) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    crate::community::require(
        &c,
        &caller.user,
        crate::community::Feature::OrderflowGoldHub,
    )?;
    let mine = orderflow::licence::certification(&c, &caller.user.tenant_id, caller.user.id)?;
    let questions: Vec<Value> = orderflow::licence::QUESTIONS
        .iter()
        .map(|(k, q)| json!({"key": k, "question": q}))
        .collect();
    Ok(Json(
        json!({"version": orderflow::licence::VERSION, "questions": questions, "certification": mine}),
    ))
}

/// `PUT /v1/me/orderflow/certification` `{"answers":{key: bool}}`: answer the
/// non-professional questions. Any "yes" (or no answer) is professional.
pub async fn certify(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    let answers = v
        .get("answers")
        .filter(|a| a.is_object())
        .ok_or_else(|| ApiError::bad("answers must be an object"))?;
    let c = hub.db.lock().unwrap();
    crate::community::require(
        &c,
        &caller.user,
        crate::community::Feature::OrderflowGoldHub,
    )?;
    let cert = orderflow::licence::certify(
        &c,
        &caller.user.tenant_id,
        caller.user.id,
        answers,
        hub.now_ms(),
    )?;
    crate::store::audit(
        &c,
        &caller.user.tenant_id,
        Some(caller.user.id),
        "orderflow.certify",
        &format!("user:{}", caller.user.id),
        json!({"status": cert.status}),
    )?;
    Ok(Json(json!({"certification": cert})))
}

#[derive(Debug, Deserialize)]
pub struct UsageQuery {
    month: String,
}

/// `GET /v1/admin/orderflow/usage?month=2026-10`: CSV, one line per member
/// who received the brand's licensed gold data that month.
pub async fn usage(
    AxState(hub): AxState<State>,
    a: super::Actor,
    Query(q): Query<UsageQuery>,
) -> ApiResult<axum::response::Response> {
    let ok = q.month.len() == 7
        && q.month.as_bytes()[4] == b'-'
        && q.month
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || b.is_ascii_digit());
    if !ok {
        return Err(ApiError::bad("month must be YYYY-MM"));
    }
    let c = hub.db.lock().unwrap();
    let csv = orderflow::licence::usage_csv(&c, &a.tenant, &q.month)?;
    crate::store::audit(
        &c,
        &a.tenant,
        Some(a.id()),
        "orderflow.usage_export",
        &format!("month:{}", q.month),
        json!({}),
    )?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=\"orderflow-usage.csv\"",
            ),
        ],
        csv,
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct LiveQuery {
    sym: String,
    since: Option<i64>,
}

/// `GET /v1/orderflow/live?sym=BTCUSD&since=ms`: whether the live exchange
/// order flow is running, and its finished one-minute bars since `since`
/// (at most a day back), for a phone's strategies with an order-flow check.
/// Answers `live: false` with a reason rather than 404, so the phone can say
/// why: "off" (the brand's order flow is off or the member may not see it)
/// or "stale" (no feed, or no exchange message for a minute).
pub async fn live(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<LiveQuery>,
) -> ApiResult<Json<Value>> {
    let now = hub.now_ms();
    if !allowed(&hub, &caller, &q.sym)? {
        return Ok(Json(
            json!({"sym": q.sym, "live": false, "reason": "off", "minutes": []}),
        ));
    }
    let Some(flow) = hub.orderflow.for_tenant(&caller.user.tenant_id, &q.sym) else {
        return Ok(Json(
            json!({"sym": q.sym, "live": false, "reason": "stale", "minutes": []}),
        ));
    };
    let live = flow.is_live(now);
    let since = q.since.unwrap_or(0).max(now - 86_400_000);
    let minutes: Vec<Value> = if live {
        flow.finished_bars(since)
            .into_iter()
            .map(|(t, b, s)| json!([t, b, s]))
            .collect()
    } else {
        Vec::new()
    };
    Ok(Json(
        json!({"sym": q.sym, "live": live, "reason": if live { "" } else { "stale" }, "last_ms": flow.last_msg_ms(), "minutes": minutes}),
    ))
}

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    sym: String,
    from: i64,
    to: i64,
    venues: Option<String>,
    kinds: Option<String>,
    res: Option<i64>,
}

/// `GET /v1/orderflow/history`: stored frames in a time range.
pub async fn history(
    AxState(hub): AxState<State>,
    caller: Caller,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Response> {
    if !allowed(&hub, &caller, &q.sym)? {
        return Err(ApiError::not_found());
    }
    let Some(flow) = hub.orderflow.for_tenant(&caller.user.tenant_id, &q.sym) else {
        return Err(ApiError::not_found());
    };
    if q.to < q.from || q.to - q.from > MAX_SPAN_MS {
        return Err(ApiError::bad(
            "from and to must be in order and at most six hours apart",
        ));
    }
    let res = q.res.unwrap_or(flow.cfg.heat_ms);
    if ![1, 5, 15].iter().any(|m| res == flow.cfg.heat_ms * m) {
        return Err(ApiError::bad("res must be 1000, 5000 or 15000"));
    }
    if orderflow::is_gold(&q.sym) {
        // Past licensed data is still data received this month.
        let c = hub.db.lock().unwrap();
        orderflow::licence::record_use(
            &c,
            &caller.user.tenant_id,
            caller.user.id,
            orderflow::GOLD_PRODUCT,
            hub.now_ms(),
        )?;
    }
    let req = orderflow::Request::from_query(&q.sym, q.venues.as_deref(), q.kinds.as_deref(), None);
    // The ladder, status and the bar in progress are live only.
    let kinds =
        Kinds(req.kinds.0 & (Kinds::HEAT | Kinds::TRADES | Kinds::BAR | Kinds::MARK | Kinds::TAPE));
    let (frames, truncated) = flow.history(q.from, q.to, kinds, req.mask, res);
    // The frames are JSON already: joined, not parsed and written again.
    let size = frames.iter().map(|f| f.len() + 1).sum::<usize>();
    let mut body = String::with_capacity(size + 512);
    body.push_str("{\"meta\":");
    body.push_str(&flow.meta());
    body.push_str(",\"frames\":[");
    for (i, f) in frames.iter().enumerate() {
        if i > 0 {
            body.push(',');
        }
        body.push_str(f);
    }
    body.push_str(if truncated {
        "],\"truncated\":true}"
    } else {
        "],\"truncated\":false}"
    });
    Ok(([(CONTENT_TYPE, "application/json")], body).into_response())
}
