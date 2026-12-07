//! Exact installed-origin CORS; authentication remains the existing route guard.
use super::{ApiError, State};
use axum::{
    extract::{Request, State as AxState},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
const METHODS: &str = "GET, POST, PUT, PATCH, DELETE";
const HEADERS: &str = "authorization, content-type, x-tenant";
fn denied(message: &str) -> Response {
    let mut response = ApiError(StatusCode::FORBIDDEN, message.into()).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::VARY,
        HeaderValue::from_static(
            "Origin, Access-Control-Request-Method, Access-Control-Request-Headers",
        ),
    );
    response
}
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
fn decode(path: &[u8]) -> (Vec<u8>, bool) {
    let mut output = Vec::with_capacity(path.len());
    let mut at = 0;
    let mut changed = false;
    while at < path.len() {
        if path[at] == b'%' && at + 2 < path.len() {
            if let (Some(a), Some(b)) = (hex(path[at + 1]), hex(path[at + 2])) {
                output.push(a * 16 + b);
                at += 3;
                changed = true;
                continue;
            }
        }
        output.push(path[at]);
        at += 1;
    }
    (output, changed)
}
fn trading_path(path: &str) -> bool {
    let mut bytes = path.as_bytes().to_vec();
    for _ in 0..8 {
        let (next, changed) = decode(&bytes);
        bytes = next;
        if !changed {
            break;
        }
    }
    // Excessively nested encodings have ambiguous intermediary routing.
    if decode(&bytes).1 {
        return true;
    }
    let mut parts: Vec<&[u8]> = vec![];
    for part in bytes.split(|b| matches!(b, b'/' | b'\\')) {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.first().is_some_and(|p| p.eq_ignore_ascii_case(b"v1"))
        && parts
            .get(1)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"trading"))
}
pub async fn installed(AxState(hub): AxState<State>, request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/v1/") || request.uri().path() == "/health";
    let preflight = request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    let from_installed = request
        .headers()
        .get_all(header::ORIGIN)
        .iter()
        .any(|value| {
            value.to_str().is_ok_and(|text| {
                hub.cfg
                    .web
                    .installed_app_origins
                    .iter()
                    .any(|o| o.as_str() == text)
            })
        });
    // An installed app executes broker work in its local WASM transport. CORS
    // must not reopen the legacy server trading path, even with a valid token.
    if from_installed && trading_path(request.uri().path()) {
        return denied("installed_app_broker_execution_must_be_local");
    }
    let origin = if api && request.headers().get_all(header::ORIGIN).iter().count() == 1 {
        request
            .headers()
            .get(header::ORIGIN)
            .filter(|value| {
                value.to_str().is_ok_and(|text| {
                    hub.cfg
                        .web
                        .installed_app_origins
                        .iter()
                        .any(|o| o.as_str() == text)
                })
            })
            .cloned()
    } else {
        None
    };
    if preflight {
        let Some(origin) = origin else {
            return denied("cors_origin_denied");
        };
        let method = request
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_METHOD)
            .and_then(|v| v.to_str().ok());
        let permitted =
            method.is_some_and(|method| METHODS.split(", ").any(|allowed| allowed == method));
        let header_values = request
            .headers()
            .get_all(header::ACCESS_CONTROL_REQUEST_HEADERS);
        let permitted_headers = header_values.iter().all(|value| {
            value.to_str().is_ok_and(|text| {
                text.len() <= 1024
                    && text.split(',').all(|name| {
                        HEADERS
                            .split(", ")
                            .any(|allowed| name.trim().eq_ignore_ascii_case(allowed))
                    })
            })
        });
        if !permitted
            || !permitted_headers
            || request
                .headers()
                .get_all(header::ACCESS_CONTROL_REQUEST_METHOD)
                .iter()
                .count()
                != 1
        {
            return denied("cors_preflight_denied");
        }
        let mut response = StatusCode::NO_CONTENT.into_response();
        response
            .headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static(METHODS),
        );
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(HEADERS),
        );
        response.headers_mut().insert(
            header::VARY,
            HeaderValue::from_static(
                "Origin, Access-Control-Request-Method, Access-Control-Request-Headers",
            ),
        );
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    }
    let mut response = next.run(request).await;
    if api {
        // Vary even on an unapproved origin so a shared cache cannot reuse a
        // response with another app's CORS grant. Preserve other Vary values.
        response
            .headers_mut()
            .append(header::VARY, HeaderValue::from_static("Origin"));
        if let Some(origin) = origin {
            response
                .headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_trading_guard_covers_encoded_and_normalized_aliases() {
        for path in [
            "/v1/trading",
            "/v1/trading/connect",
            "/v1/%74rading/connect",
            "/%76%31/%74rading",
            "/v1/%2574rading/connect",
            "/v1/journals/../trading/connect",
            "/v1/journals/%2e%2e/%74rading",
            "/v1\\trading\\connect",
            "/V1/TRADING",
        ] {
            assert!(trading_path(path), "{path}")
        }
        for path in [
            "/v1/auth/login",
            "/v1/journals/1",
            "/v1/charts/1",
            "/v1/trading-extra",
            "/health",
        ] {
            assert!(!trading_path(path), "{path}")
        }
    }
}
