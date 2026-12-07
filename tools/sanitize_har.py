#!/usr/bin/env python3
"""Sanitise browser HAR files before sharing/reviewing them.

Removes cookies, auth headers, credentials, bearer/session/token-like values and
sensitive login request bodies while preserving URLs, methods, status codes,
timing and non-sensitive JSON structures useful for protocol analysis.
"""
from __future__ import annotations

import argparse
import json
import re
from pathlib import Path
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit

SENSITIVE_HEADERS = {
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "x-auth-token",
    "x-csrf-token",
    "x-xsrf-token",
}
SENSITIVE_KEYS = re.compile(
    r"(pass(word)?|secret|token|session|cookie|authorization|auth|jwt|bearer|"
    r"api[_-]?key|access[_-]?key|refresh[_-]?token|client[_-]?secret|otp|pin)",
    re.IGNORECASE,
)
LOGIN_HINTS = re.compile(r"(login|signin|sign-in|authenticate|authentication|session)", re.IGNORECASE)
REDACTED = "<REDACTED>"


def redact_mapping(value):
    if isinstance(value, dict):
        result = {}
        for key, item in value.items():
            result[key] = REDACTED if SENSITIVE_KEYS.search(str(key)) else redact_mapping(item)
        return result
    if isinstance(value, list):
        return [redact_mapping(item) for item in value]
    return value


def sanitize_url(url: str) -> str:
    parts = urlsplit(url)
    query = []
    for key, value in parse_qsl(parts.query, keep_blank_values=True):
        query.append((key, REDACTED if SENSITIVE_KEYS.search(key) else value))
    return urlunsplit((parts.scheme, parts.netloc, parts.path, urlencode(query), parts.fragment))


def sanitize_headers(headers):
    result = []
    for header in headers or []:
        if not isinstance(header, dict):
            continue
        copy = dict(header)
        name = str(copy.get("name", "")).lower()
        if name in SENSITIVE_HEADERS or SENSITIVE_KEYS.search(name):
            copy["value"] = REDACTED
        result.append(copy)
    return result


def sanitize_post_data(post_data, url: str):
    if not isinstance(post_data, dict):
        return post_data
    result = dict(post_data)
    text = result.get("text")
    if text is not None:
        if LOGIN_HINTS.search(url):
            result["text"] = REDACTED
        else:
            try:
                parsed = json.loads(text)
                result["text"] = json.dumps(redact_mapping(parsed), separators=(",", ":"))
            except (TypeError, ValueError):
                result["text"] = REDACTED if SENSITIVE_KEYS.search(str(text)) else text
    params = []
    for param in result.get("params") or []:
        if not isinstance(param, dict):
            continue
        copy = dict(param)
        if SENSITIVE_KEYS.search(str(copy.get("name", ""))):
            copy["value"] = REDACTED
        params.append(copy)
    if "params" in result:
        result["params"] = params
    return result


def sanitize_har(payload: dict) -> dict:
    payload = redact_mapping(payload)
    log = payload.get("log")
    if not isinstance(log, dict):
        return payload
    for entry in log.get("entries") or []:
        if not isinstance(entry, dict):
            continue
        request = entry.get("request")
        if isinstance(request, dict):
            original_url = str(request.get("url", ""))
            request["url"] = sanitize_url(original_url)
            request["headers"] = sanitize_headers(request.get("headers"))
            request["cookies"] = []
            if "postData" in request:
                request["postData"] = sanitize_post_data(request.get("postData"), original_url)
        response = entry.get("response")
        if isinstance(response, dict):
            response["headers"] = sanitize_headers(response.get("headers"))
            response["cookies"] = []
            content = response.get("content")
            if isinstance(content, dict) and isinstance(content.get("text"), str):
                try:
                    parsed = json.loads(content["text"])
                    content["text"] = json.dumps(redact_mapping(parsed), separators=(",", ":"))
                except (TypeError, ValueError):
                    pass
    return payload


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("input")
    parser.add_argument("output")
    args = parser.parse_args()
    source = Path(args.input)
    target = Path(args.output)
    payload = json.loads(source.read_text(encoding="utf-8"))
    target.write_text(json.dumps(sanitize_har(payload), indent=2), encoding="utf-8")
    print(f"sanitised HAR written to {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
