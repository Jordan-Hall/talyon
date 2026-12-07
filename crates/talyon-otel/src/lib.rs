//! Lightweight OpenTelemetry OTLP/HTTP JSON tracing with strict secret scrubbing.
//!
//! Emits spec-compliant `ExportTraceServiceRequest` JSON payloads to any OTLP/HTTP
//! receiver (Jaeger v2, OpenTelemetry Collector, Grafana Tempo) on `/v1/traces`
//! without pulling in heavy gRPC/protobuf codegen.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_ATTR_VALUE_LEN: usize = 2048;
pub const MAX_STATUS_MSG_LEN: usize = 2048;
pub const MAX_SPANS_PER_BATCH: usize = 200;

/// Returns a W3C TraceContext 16-byte trace ID encoded as 32 lowercase hex chars.
pub fn new_trace_id() -> String {
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    if b.iter().all(|&x| x == 0) {
        b[15] = 1;
    }
    hex_encode(&b)
}

/// Returns a W3C TraceContext 8-byte span ID encoded as 16 lowercase hex chars.
pub fn new_span_id() -> String {
    let mut b = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut b);
    if b.iter().all(|&x| x == 0) {
        b[7] = 1;
    }
    hex_encode(&b)
}

pub fn now_unix_nanos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Validates a lowercase hex ID of exact expected byte length (`16` for trace_id, `8` for span_id).
pub fn is_valid_hex_id(s: &str, bytes: usize) -> bool {
    s.len() == bytes * 2
        && s.bytes().all(|b| b.is_ascii_hexdigit())
        && !s.bytes().all(|b| b == b'0')
}

/// Returns true if an attribute or JSON key could carry credentials or secrets.
pub fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "passphrase",
        "token",
        "secret",
        "authorization",
        "cookie",
        "api_key",
        "apikey",
        "private_key",
        "credential",
    ]
    .iter()
    .any(|needle| k.contains(needle))
}

pub fn clip_str(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

/// Recursively blanks any JSON values whose keys look like secrets or tokens.
/// Also handles OTLP attribute arrays of `{ "key": "...", "value": { ... } }`.
pub fn scrub_json(v: &mut Value) {
    match v {
        Value::Object(map) => {
            // Handle OTLP KeyValue object: { "key": "...", "value": { "stringValue": "..." } }
            let is_secret_kv = map
                .get("key")
                .and_then(Value::as_str)
                .is_some_and(is_secret_key)
                && map.contains_key("value");
            if is_secret_kv {
                map.insert("value".into(), json!({ "stringValue": "(removed)" }));
                return;
            }
            for (k, val) in map.iter_mut() {
                if is_secret_key(k) {
                    *val = Value::String("(removed)".into());
                } else {
                    scrub_json(val);
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter_mut() {
                scrub_json(item);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpanStatus {
    #[default]
    Unset,
    Ok,
    Error,
}

impl SpanStatus {
    /// OTLP StatusCode enum: 0 = UNSET, 1 = OK, 2 = ERROR.
    pub fn otlp_code(self) -> u8 {
        match self {
            SpanStatus::Unset => 0,
            SpanStatus::Ok => 1,
            SpanStatus::Error => 2,
        }
    }
}

/// OTLP SpanKind enum: 1 = INTERNAL, 2 = SERVER, 3 = CLIENT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpanKind {
    #[default]
    Internal,
    Server,
    Client,
}

impl SpanKind {
    pub fn otlp_code(self) -> u8 {
        match self {
            SpanKind::Internal => 1,
            SpanKind::Server => 2,
            SpanKind::Client => 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpanRecord {
    #[serde(default = "new_trace_id")]
    pub trace_id: String,
    #[serde(default = "new_span_id")]
    pub span_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_span_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub kind: SpanKind,
    #[serde(default = "now_unix_nanos")]
    pub start_time_unix_nano: u64,
    #[serde(default = "now_unix_nanos")]
    pub end_time_unix_nano: u64,
    #[serde(default)]
    pub status: SpanStatus,
    #[serde(default)]
    pub status_message: String,
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
}

impl SpanRecord {
    pub fn sanitize(&mut self) {
        if !is_valid_hex_id(&self.trace_id, 16) {
            self.trace_id = new_trace_id();
        } else {
            self.trace_id = self.trace_id.to_ascii_lowercase();
        }
        if !is_valid_hex_id(&self.span_id, 8) {
            self.span_id = new_span_id();
        } else {
            self.span_id = self.span_id.to_ascii_lowercase();
        }
        if let Some(ref p) = self.parent_span_id {
            if !is_valid_hex_id(p, 8) {
                self.parent_span_id = None;
            } else {
                self.parent_span_id = Some(p.to_ascii_lowercase());
            }
        }
        self.name = clip_str(&self.name, 160);
        if self.name.is_empty() {
            self.name = "unnamed.span".into();
        }
        if self.end_time_unix_nano < self.start_time_unix_nano {
            self.end_time_unix_nano = self.start_time_unix_nano;
        }
        self.status_message = clip_str(&self.status_message, MAX_STATUS_MSG_LEN);
        let mut clean = BTreeMap::new();
        for (k, v) in &self.attributes {
            let key = clip_str(k, 128);
            if key.is_empty() {
                continue;
            }
            if is_secret_key(&key) {
                clean.insert(key, "(removed)".into());
            } else {
                clean.insert(key, clip_str(v, MAX_ATTR_VALUE_LEN));
            }
        }
        self.attributes = clean;
    }

    pub fn to_otlp_span(&self) -> Value {
        let mut copy = self.clone();
        copy.sanitize();
        let attrs: Vec<Value> = copy
            .attributes
            .iter()
            .map(|(k, v)| json!({ "key": k, "value": { "stringValue": v } }))
            .collect();
        let mut obj = json!({
            "traceId": copy.trace_id,
            "spanId": copy.span_id,
            "name": copy.name,
            "kind": copy.kind.otlp_code(),
            "startTimeUnixNano": copy.start_time_unix_nano.to_string(),
            "endTimeUnixNano": copy.end_time_unix_nano.to_string(),
            "attributes": attrs,
            "status": {
                "code": copy.status.otlp_code(),
                "message": copy.status_message,
            }
        });
        if let Some(parent) = copy.parent_span_id {
            obj["parentSpanId"] = Value::String(parent);
        }
        obj
    }
}

/// Ergonomic span timer/builder for instrumenting handlers and native broker calls.
pub struct SpanBuilder {
    record: SpanRecord,
}

impl SpanBuilder {
    pub fn start(name: impl Into<String>, kind: SpanKind) -> Self {
        let now = now_unix_nanos();
        Self {
            record: SpanRecord {
                trace_id: new_trace_id(),
                span_id: new_span_id(),
                parent_span_id: None,
                name: name.into(),
                kind,
                start_time_unix_nano: now,
                end_time_unix_nano: now,
                status: SpanStatus::Unset,
                status_message: String::new(),
                attributes: BTreeMap::new(),
            },
        }
    }

    pub fn with_trace(
        mut self,
        trace_id: impl Into<String>,
        parent_span_id: Option<String>,
    ) -> Self {
        self.record.trace_id = trace_id.into();
        self.record.parent_span_id = parent_span_id;
        self
    }

    pub fn attr(mut self, key: impl Into<String>, value: impl ToString) -> Self {
        self.set_attr(key, value);
        self
    }

    pub fn set_attr(&mut self, key: impl Into<String>, value: impl ToString) {
        let k = key.into();
        if is_secret_key(&k) {
            self.record.attributes.insert(k, "(removed)".into());
        } else {
            self.record
                .attributes
                .insert(k, clip_str(&value.to_string(), MAX_ATTR_VALUE_LEN));
        }
    }

    pub fn ok(mut self) -> SpanRecord {
        self.record.status = SpanStatus::Ok;
        self.record.end_time_unix_nano = now_unix_nanos().max(self.record.start_time_unix_nano);
        self.record.sanitize();
        self.record
    }

    pub fn error(mut self, message: impl Into<String>) -> SpanRecord {
        self.record.status = SpanStatus::Error;
        self.record.status_message = clip_str(&message.into(), MAX_STATUS_MSG_LEN);
        self.record.end_time_unix_nano = now_unix_nanos().max(self.record.start_time_unix_nano);
        self.record.sanitize();
        self.record
    }

    pub fn finish(mut self) -> SpanRecord {
        self.record.end_time_unix_nano = now_unix_nanos().max(self.record.start_time_unix_nano);
        self.record.sanitize();
        self.record
    }
}

/// Builds a spec-compliant OTLP/HTTP JSON `ExportTraceServiceRequest`.
pub fn to_otlp_json(
    service_name: &str,
    service_version: &str,
    resource_attrs: &BTreeMap<String, String>,
    spans: &[SpanRecord],
) -> Value {
    let mut res_attrs = vec![
        json!({ "key": "service.name", "value": { "stringValue": clip_str(service_name, 128) } }),
        json!({ "key": "service.version", "value": { "stringValue": clip_str(service_version, 64) } }),
    ];
    for (k, v) in resource_attrs {
        if k == "service.name" || k == "service.version" {
            continue;
        }
        let val = if is_secret_key(k) {
            "(removed)".to_string()
        } else {
            clip_str(v, MAX_ATTR_VALUE_LEN)
        };
        res_attrs.push(json!({ "key": clip_str(k, 128), "value": { "stringValue": val } }));
    }
    let otlp_spans: Vec<Value> = spans
        .iter()
        .take(MAX_SPANS_PER_BATCH)
        .map(SpanRecord::to_otlp_span)
        .collect();
    json!({
        "resourceSpans": [
            {
                "resource": { "attributes": res_attrs },
                "scopeSpans": [
                    {
                        "scope": { "name": "gd-otel", "version": env!("CARGO_PKG_VERSION") },
                        "spans": otlp_spans,
                    }
                ]
            }
        ]
    })
}

/// Scrubs secrets from an incoming client OTLP JSON payload and stamps server-verified
/// resource attributes (`tenant.id`, `user.id`, `user.email`, etc.) onto every resourceSpan.
/// Returns the total span count found.
pub fn enrich_otlp_payload(
    payload: &mut Value,
    extra_resource_attrs: &BTreeMap<String, String>,
) -> usize {
    scrub_json(payload);
    let mut total_spans = 0usize;
    let Some(rs_list) = payload
        .get_mut("resourceSpans")
        .and_then(Value::as_array_mut)
    else {
        return 0;
    };
    for rs in rs_list.iter_mut() {
        let Some(rs_obj) = rs.as_object_mut() else {
            continue;
        };
        let resource = rs_obj
            .entry("resource")
            .or_insert_with(|| json!({ "attributes": [] }));
        if !resource.is_object() {
            *resource = json!({ "attributes": [] });
        }
        let attrs = resource
            .as_object_mut()
            .unwrap()
            .entry("attributes")
            .or_insert_with(|| Value::Array(Vec::new()));
        if !attrs.is_array() {
            *attrs = Value::Array(Vec::new());
        }
        let arr = attrs.as_array_mut().unwrap();
        // Remove any client-supplied copies of server-verified keys so clients cannot spoof identity.
        arr.retain(|entry| {
            let key = entry.get("key").and_then(Value::as_str).unwrap_or("");
            !extra_resource_attrs.contains_key(key)
        });
        for (k, v) in extra_resource_attrs {
            arr.push(
                json!({ "key": k, "value": { "stringValue": clip_str(v, MAX_ATTR_VALUE_LEN) } }),
            );
        }
        if let Some(scope_spans) = rs_obj.get("scopeSpans").and_then(Value::as_array) {
            for ss in scope_spans {
                if let Some(spans) = ss.get("spans").and_then(Value::as_array) {
                    total_spans += spans.len();
                }
            }
        }
    }
    total_spans
}

/// Normalizes an OTLP endpoint URL so both `http://gd-otel:4318` and
/// `http://gd-otel:4318/v1/traces` work seamlessly.
pub fn normalize_traces_endpoint(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return None;
    }
    if trimmed.ends_with("/v1/traces") {
        Some(trimmed.to_string())
    } else {
        Some(format!("{trimmed}/v1/traces"))
    }
}

#[cfg(feature = "http")]
mod exporter {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct Inner {
        service_name: String,
        service_version: String,
        endpoint: Option<String>,
        http: reqwest::Client,
        sent_batches: AtomicU64,
        sent_spans: AtomicU64,
        failed_batches: AtomicU64,
        last_error: Mutex<Option<String>>,
    }

    #[derive(Clone)]
    pub struct OtelExporter {
        inner: Arc<Inner>,
    }

    impl OtelExporter {
        pub fn from_env(
            service_name: impl Into<String>,
            service_version: impl Into<String>,
        ) -> Self {
            let endpoint = std::env::var("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT")
                .ok()
                .or_else(|| std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT").ok())
                .and_then(|s| normalize_traces_endpoint(&s));
            Self::new(service_name, service_version, endpoint)
        }

        pub fn new(
            service_name: impl Into<String>,
            service_version: impl Into<String>,
            endpoint: Option<String>,
        ) -> Self {
            let http = reqwest::Client::builder()
                .timeout(Duration::from_millis(2500))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new());
            Self {
                inner: Arc::new(Inner {
                    service_name: service_name.into(),
                    service_version: service_version.into(),
                    endpoint: endpoint.and_then(|s| normalize_traces_endpoint(&s)),
                    http,
                    sent_batches: AtomicU64::new(0),
                    sent_spans: AtomicU64::new(0),
                    failed_batches: AtomicU64::new(0),
                    last_error: Mutex::new(None),
                }),
            }
        }

        pub fn disabled(service_name: impl Into<String>) -> Self {
            Self::new(service_name, "0.1.0", None)
        }

        pub fn enabled(&self) -> bool {
            self.inner.endpoint.is_some()
        }

        pub fn endpoint(&self) -> Option<&str> {
            self.inner.endpoint.as_deref()
        }

        /// Non-blocking fire-and-forget emission of a single span.
        pub fn emit_span(&self, span: SpanRecord, resource_attrs: BTreeMap<String, String>) {
            if !self.enabled() {
                return;
            }
            let payload = to_otlp_json(
                &self.inner.service_name,
                &self.inner.service_version,
                &resource_attrs,
                &[span],
            );
            self.forward_otlp_json(payload, 1);
        }

        /// Non-blocking fire-and-forget forwarding of a full OTLP JSON payload.
        pub fn forward_otlp_json(&self, payload: Value, span_count: usize) {
            let Some(endpoint) = self.inner.endpoint.clone() else {
                return;
            };
            let inner = self.inner.clone();
            let Ok(handle) = tokio::runtime::Handle::try_current() else {
                return;
            };
            handle.spawn(async move {
                match inner
                    .http
                    .post(&endpoint)
                    .header("content-type", "application/json")
                    .json(&payload)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        inner.sent_batches.fetch_add(1, Ordering::Relaxed);
                        inner
                            .sent_spans
                            .fetch_add(span_count as u64, Ordering::Relaxed);
                        if let Ok(mut err) = inner.last_error.lock() {
                            *err = None;
                        }
                    }
                    Ok(resp) => {
                        let status = resp.status();
                        let body = resp.text().await.unwrap_or_default();
                        let msg =
                            format!("OTLP receiver returned {status}: {}", clip_str(&body, 200));
                        inner.failed_batches.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut err) = inner.last_error.lock() {
                            *err = Some(msg.clone());
                        }
                        tracing::debug!("gd-otel export failed: {msg}");
                    }
                    Err(e) => {
                        let msg = clip_str(&e.to_string(), 240);
                        inner.failed_batches.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut err) = inner.last_error.lock() {
                            *err = Some(msg.clone());
                        }
                        tracing::debug!("gd-otel export error: {msg}");
                    }
                }
            });
        }

        pub fn status(&self) -> Value {
            let last_error = self.inner.last_error.lock().ok().and_then(|g| g.clone());
            json!({
                "enabled": self.enabled(),
                "endpoint": self.inner.endpoint,
                "service": self.inner.service_name,
                "sent_batches": self.inner.sent_batches.load(Ordering::Relaxed),
                "sent_spans": self.inner.sent_spans.load(Ordering::Relaxed),
                "failed_batches": self.inner.failed_batches.load(Ordering::Relaxed),
                "last_error": last_error,
            })
        }
    }
}

#[cfg(feature = "http")]
pub use exporter::OtelExporter;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w3c_ids_have_valid_lengths_and_hex() {
        let tid = new_trace_id();
        let sid = new_span_id();
        assert_eq!(tid.len(), 32);
        assert_eq!(sid.len(), 16);
        assert!(is_valid_hex_id(&tid, 16));
        assert!(is_valid_hex_id(&sid, 8));
        assert!(!is_valid_hex_id(&"0".repeat(32), 16));
    }

    #[test]
    fn span_builder_scrubs_secrets_and_builds_valid_otlp_json() {
        let span = SpanBuilder::start("mt5.connect.attempt", SpanKind::Client)
            .attr("mt5.server", "VantageMarkets-Live 6")
            .attr("mt5.login", 27685493)
            .attr("mt5.password", "SuperSecret123!")
            .attr("auth_token", "jwt-abc")
            .error("invalid account credentials");

        assert_eq!(
            span.attributes.get("mt5.server").map(String::as_str),
            Some("VantageMarkets-Live 6")
        );
        assert_eq!(
            span.attributes.get("mt5.password").map(String::as_str),
            Some("(removed)")
        );
        assert_eq!(
            span.attributes.get("auth_token").map(String::as_str),
            Some("(removed)")
        );

        let mut res = BTreeMap::new();
        res.insert("tenant.id".into(), "tmt".into());
        let otlp = to_otlp_json("gd-hub", "0.1.0", &res, &[span]);
        let s = otlp.to_string();
        assert!(!s.contains("SuperSecret123!"));
        assert!(!s.contains("jwt-abc"));
        assert!(s.contains("VantageMarkets-Live 6"));
        assert_eq!(
            otlp["resourceSpans"][0]["scopeSpans"][0]["spans"][0]["status"]["code"],
            2
        );
    }

    #[test]
    fn enrich_otlp_payload_scrubs_and_overwrites_spoofed_identity() {
        let mut payload = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [
                        { "key": "service.name", "value": { "stringValue": "golddesk-android" } },
                        { "key": "tenant.id", "value": { "stringValue": "spoofed-tenant" } },
                        { "key": "mt5_password", "value": { "stringValue": "hunter2" } }
                    ]
                },
                "scopeSpans": [{
                    "spans": [{
                        "traceId": new_trace_id(),
                        "spanId": new_span_id(),
                        "name": "mt5.engine.start",
                        "attributes": [
                            { "key": "password", "value": { "stringValue": "hunter2" } },
                            { "key": "mt5.server", "value": { "stringValue": "VantageMarkets-Live 6" } }
                        ]
                    }]
                }]
            }]
        });

        let mut extra = BTreeMap::new();
        extra.insert("tenant.id".into(), "tmt".into());
        extra.insert("user.id".into(), "2".into());
        extra.insert("user.email".into(), "taylor290716@gmail.com".into());

        let count = enrich_otlp_payload(&mut payload, &extra);
        assert_eq!(count, 1);
        let serialized = payload.to_string();
        assert!(!serialized.contains("hunter2"));
        assert!(!serialized.contains("spoofed-tenant"));
        assert!(serialized.contains("taylor290716@gmail.com"));
    }

    #[test]
    fn normalize_endpoint_handles_base_and_full_url() {
        assert_eq!(
            normalize_traces_endpoint("http://gd-otel:4318").as_deref(),
            Some("http://gd-otel:4318/v1/traces")
        );
        assert_eq!(
            normalize_traces_endpoint("http://gd-otel:4318/v1/traces/").as_deref(),
            Some("http://gd-otel:4318/v1/traces")
        );
        assert_eq!(normalize_traces_endpoint(""), None);
        assert_eq!(normalize_traces_endpoint("ftp://bad"), None);
    }
}
