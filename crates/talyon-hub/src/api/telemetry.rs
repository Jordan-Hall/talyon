//! Authenticated OpenTelemetry OTLP/HTTP JSON ingest relay & status endpoint.
//!
//! Mobile and desktop apps post W3C OpenTelemetry spans to `POST /v1/me/telemetry/traces`.
//! The hub strictly scrubs credentials/tokens, stamps server-verified identity
//! (`tenant.id`, `user.id`, `user.email`, `user.name`), forwards the OTLP JSON
//! asynchronously to the configured collector (`gd-otel:4318/v1/traces`), AND
//! mirrors MT5 login / error spans into `device_logs` so staff can review them
//! immediately in both Jaeger and Hub Staff Device Logs.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State as AxState;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, Caller, State};
use crate::device_logs::{Batch, DeviceIn, LogIn};

#[derive(Debug, Deserialize)]
struct SimpleBatch {
    #[serde(default)]
    service: String,
    #[serde(default)]
    device: DeviceIn,
    spans: Vec<talyon_otel::SpanRecord>,
}

/// Authenticated mobile/desktop OTLP trace ingest (`POST /v1/me/telemetry/traces`).
pub async fn ingest_traces(
    AxState(hub): AxState<State>,
    caller: Caller,
    Json(mut body): Json<Value>,
) -> ApiResult<Json<Value>> {
    super::journal::limit(&hub.limits.device_logs_user, &caller, "telemetry uploads")?;

    let mut identity = BTreeMap::new();
    identity.insert("tenant.id".into(), caller.user.tenant_id.clone());
    identity.insert("user.id".into(), caller.user.id.to_string());
    identity.insert("user.email".into(), caller.user.email.clone());
    identity.insert("user.name".into(), caller.user.name.clone());

    let (otlp_payload, span_count, mirrored_batch) = if body.get("resourceSpans").is_some() {
        let count = talyon_otel::enrich_otlp_payload(&mut body, &identity);
        if count == 0 {
            return Ok(Json(
                json!({ "ok": true, "accepted": 0, "forwarded": hub.otel.enabled(), "mirrored": 0 }),
            ));
        }
        if count > talyon_otel::MAX_SPANS_PER_BATCH {
            return Err(ApiError::bad(format!(
                "send at most {} spans per batch",
                talyon_otel::MAX_SPANS_PER_BATCH
            )));
        }
        let batch = extract_device_logs_from_otlp(&body, hub.now_ms());
        (body, count, batch)
    } else if body.get("spans").is_some() {
        let simple: SimpleBatch = serde_json::from_value(body).map_err(|_| {
            ApiError::bad("expected OTLP resourceSpans or {service?, device?, spans}")
        })?;
        if simple.spans.len() > talyon_otel::MAX_SPANS_PER_BATCH {
            return Err(ApiError::bad(format!(
                "send at most {} spans per batch",
                talyon_otel::MAX_SPANS_PER_BATCH
            )));
        }
        let count = simple.spans.len();
        let service = if simple.service.trim().is_empty() {
            "golddesk-client".to_string()
        } else {
            talyon_otel::clip_str(&simple.service, 80)
        };
        if !simple.device.model.is_empty() {
            identity.insert("device.model".into(), simple.device.model.clone());
        }
        if !simple.device.app_version.is_empty() {
            identity.insert("app.version".into(), simple.device.app_version.clone());
        }
        let otlp = talyon_otel::to_otlp_json(
            &service,
            &simple.device.app_version,
            &identity,
            &simple.spans,
        );
        let batch = extract_device_logs_from_records(&simple.device, &simple.spans, hub.now_ms());
        (otlp, count, batch)
    } else {
        return Err(ApiError::bad("expected OTLP resourceSpans or spans array"));
    };

    hub.otel.forward_otlp_json(otlp_payload, span_count);

    let mut mirrored = 0usize;
    if !mirrored_batch.logs.is_empty() {
        let c = hub.db.lock().unwrap();
        if let Ok(stored) = crate::device_logs::record(
            &c,
            &caller.user.tenant_id,
            caller.user.id,
            &mirrored_batch,
            hub.now_ms(),
        ) {
            mirrored = stored.stored;
        }
    }

    Ok(Json(json!({
        "ok": true,
        "accepted": span_count,
        "forwarded": hub.otel.enabled(),
        "mirrored": mirrored,
    })))
}

/// Admin health & stats for the OpenTelemetry collector (`GET /v1/admin/telemetry/status`).
pub async fn status(AxState(hub): AxState<State>, _actor: Actor) -> ApiResult<Json<Value>> {
    Ok(Json(hub.otel.status()))
}

/// Helper for hub-side handlers to emit a server span tagged with tenant/user metadata.
pub fn emit_hub_span(
    hub: &State,
    span: talyon_otel::SpanRecord,
    tenant_id: &str,
    user_id: Option<i64>,
    user_email: Option<&str>,
) {
    let mut res = BTreeMap::new();
    res.insert("tenant.id".into(), tenant_id.to_string());
    if let Some(uid) = user_id {
        res.insert("user.id".into(), uid.to_string());
    }
    if let Some(email) = user_email {
        res.insert("user.email".into(), email.to_string());
    }
    hub.otel.emit_span(span, res);
}

fn should_mirror(name: &str, is_error: bool) -> bool {
    is_error || name.starts_with("mt5.") || name.starts_with("auth.")
}

fn extract_device_logs_from_records(
    device: &DeviceIn,
    spans: &[talyon_otel::SpanRecord],
    now_ms: i64,
) -> Batch {
    let mut logs = Vec::new();
    for s in spans {
        let mut clean = s.clone();
        clean.sanitize();
        let is_error = clean.status == talyon_otel::SpanStatus::Error;
        if !should_mirror(&clean.name, is_error) {
            continue;
        }
        let account = clean
            .attributes
            .get("mt5.login")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        let at_ms = if clean.start_time_unix_nano > 0 {
            (clean.start_time_unix_nano / 1_000_000) as i64
        } else {
            now_ms
        };
        let duration_ms = clean
            .end_time_unix_nano
            .saturating_sub(clean.start_time_unix_nano)
            / 1_000_000;
        let mut detail = serde_json::Map::new();
        detail.insert("trace_id".into(), Value::String(clean.trace_id.clone()));
        detail.insert("span_id".into(), Value::String(clean.span_id.clone()));
        detail.insert("duration_ms".into(), json!(duration_ms));
        for (k, v) in &clean.attributes {
            detail.insert(k.clone(), Value::String(v.clone()));
        }
        let msg = if clean.status_message.is_empty() {
            format!("{} ({}ms)", clean.name, duration_ms)
        } else {
            format!("{}: {}", clean.name, clean.status_message)
        };
        logs.push(LogIn {
            id: format!("otel-{}", clean.span_id),
            at_ms,
            level: if is_error {
                "error".into()
            } else {
                "info".into()
            },
            kind: if clean.name.starts_with("mt5.") {
                "mt5_login".into()
            } else {
                "telemetry".into()
            },
            message: msg,
            detail: Value::Object(detail),
            account,
            currency: String::new(),
        });
    }
    Batch {
        device: device.clone(),
        logs,
    }
}

fn otlp_attr_str<'a>(attrs: &'a [Value], key: &str) -> Option<&'a str> {
    attrs.iter().find_map(|item| {
        if item.get("key").and_then(Value::as_str) == Some(key) {
            item.pointer("/value/stringValue").and_then(Value::as_str)
        } else {
            None
        }
    })
}

fn extract_device_logs_from_otlp(payload: &Value, now_ms: i64) -> Batch {
    let mut device = DeviceIn::default();
    let mut logs = Vec::new();
    let Some(rs_list) = payload.get("resourceSpans").and_then(Value::as_array) else {
        return Batch { device, logs };
    };
    for rs in rs_list {
        if let Some(res_attrs) = rs.pointer("/resource/attributes").and_then(Value::as_array) {
            if device.id.is_empty() {
                if let Some(v) = otlp_attr_str(res_attrs, "device.id") {
                    device.id = v.to_string();
                }
            }
            if device.model.is_empty() {
                if let Some(v) = otlp_attr_str(res_attrs, "device.model") {
                    device.model = v.to_string();
                }
            }
            if device.app_version.is_empty() {
                if let Some(v) = otlp_attr_str(res_attrs, "app.version")
                    .or_else(|| otlp_attr_str(res_attrs, "service.version"))
                {
                    device.app_version = v.to_string();
                }
            }
        }
        let Some(scope_spans) = rs.get("scopeSpans").and_then(Value::as_array) else {
            continue;
        };
        for ss in scope_spans {
            let Some(spans) = ss.get("spans").and_then(Value::as_array) else {
                continue;
            };
            for span in spans {
                let name = span.get("name").and_then(Value::as_str).unwrap_or("");
                let status_code = span
                    .pointer("/status/code")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let is_error = status_code == 2;
                if !should_mirror(name, is_error) {
                    continue;
                }
                let span_id = span
                    .get("spanId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("span");
                let trace_id = span.get("traceId").and_then(Value::as_str).unwrap_or("");
                let status_msg = span
                    .pointer("/status/message")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let start_ns = span
                    .get("startTimeUnixNano")
                    .and_then(|v| {
                        v.as_str()
                            .and_then(|s| s.parse::<u64>().ok())
                            .or_else(|| v.as_u64())
                    })
                    .unwrap_or(0);
                let end_ns = span
                    .get("endTimeUnixNano")
                    .and_then(|v| {
                        v.as_str()
                            .and_then(|s| s.parse::<u64>().ok())
                            .or_else(|| v.as_u64())
                    })
                    .unwrap_or(start_ns);
                let at_ms = if start_ns > 0 {
                    (start_ns / 1_000_000) as i64
                } else {
                    now_ms
                };
                let duration_ms = end_ns.saturating_sub(start_ns) / 1_000_000;
                let mut detail = serde_json::Map::new();
                detail.insert("trace_id".into(), Value::String(trace_id.into()));
                detail.insert("span_id".into(), Value::String(span_id.into()));
                detail.insert("duration_ms".into(), json!(duration_ms));
                let mut account = 0i64;
                if let Some(attrs) = span.get("attributes").and_then(Value::as_array) {
                    for item in attrs {
                        let Some(k) = item.get("key").and_then(Value::as_str) else {
                            continue;
                        };
                        let val_str = item
                            .pointer("/value/stringValue")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .or_else(|| {
                                item.pointer("/value/intValue")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .or_else(|| {
                                item.pointer("/value/intValue")
                                    .and_then(Value::as_i64)
                                    .map(|n| n.to_string())
                            })
                            .or_else(|| {
                                item.pointer("/value/boolValue")
                                    .and_then(Value::as_bool)
                                    .map(|b| b.to_string())
                            });
                        if let Some(v) = val_str {
                            if k == "mt5.login" {
                                account = v.parse::<i64>().unwrap_or(0);
                            }
                            detail.insert(k.to_string(), Value::String(v));
                        }
                    }
                }
                let msg = if status_msg.is_empty() {
                    format!("{name} ({duration_ms}ms)")
                } else {
                    format!("{name}: {status_msg}")
                };
                logs.push(LogIn {
                    id: format!("otel-{span_id}"),
                    at_ms,
                    level: if is_error {
                        "error".into()
                    } else {
                        "info".into()
                    },
                    kind: if name.starts_with("mt5.") {
                        "mt5_login".into()
                    } else {
                        "telemetry".into()
                    },
                    message: msg,
                    detail: Value::Object(detail),
                    account,
                    currency: String::new(),
                });
            }
        }
    }
    Batch { device, logs }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otlp_mt5_error_span_mirrors_into_device_logs_and_scrubs_secrets() {
        let mut payload = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [
                        { "key": "service.name", "value": { "stringValue": "golddesk-android" } },
                        { "key": "device.id", "value": { "stringValue": "dev-alex" } },
                        { "key": "device.model", "value": { "stringValue": "Pixel 9" } },
                        { "key": "app.version", "value": { "stringValue": "1.0.1795820000" } }
                    ]
                },
                "scopeSpans": [{
                    "spans": [{
                        "traceId": talyon_otel::new_trace_id(),
                        "spanId": "1122334455667788",
                        "name": "mt5.engine.start",
                        "startTimeUnixNano": "1795820000000000000",
                        "endTimeUnixNano": "1795820002500000000",
                        "attributes": [
                            { "key": "mt5.login", "value": { "stringValue": "27685493" } },
                            { "key": "mt5.server", "value": { "stringValue": "VantageMarkets-Live 6" } },
                            { "key": "mt5.password", "value": { "stringValue": "TopSecret99!" } }
                        ],
                        "status": { "code": 2, "message": "broker rejected credentials" }
                    }]
                }]
            }]
        });

        let mut id = BTreeMap::new();
        id.insert("tenant.id".into(), "tmt".into());
        id.insert("user.id".into(), "2".into());
        id.insert("user.email".into(), "taylor290716@gmail.com".into());
        assert_eq!(talyon_otel::enrich_otlp_payload(&mut payload, &id), 1);
        assert!(!payload.to_string().contains("TopSecret99!"));

        let batch = extract_device_logs_from_otlp(&payload, 1_795_820_005_000);
        assert_eq!(batch.device.model, "Pixel 9");
        assert_eq!(batch.logs.len(), 1);
        assert_eq!(batch.logs[0].kind, "mt5_login");
        assert_eq!(batch.logs[0].level, "error");
        assert_eq!(batch.logs[0].account, 27685493);
        assert!(
            batch.logs[0]
                .message
                .contains("broker rejected credentials")
        );
        assert!(!batch.logs[0].detail.to_string().contains("TopSecret99!"));
    }
}
