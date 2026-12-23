// Website requests use their own origin. An installed isolated app uses its
// configured HTTPS Hub for collaboration and refuses Hub trading requests.

import { decodeJson, type Decoder } from "./decode";
import { errorDecoder } from "./types";
import { hubPath } from './hub-origin';
import { Problem } from './problem';
export { Problem } from './problem';

/** A reply the hub refused, with its status and its own words. */
export class HubError extends Error {
  readonly status: number;
  /** The trading engine's words beside its code ({"error": "invalid", "detail": "…"}); "" when none. */
  readonly detail: string;
  constructor(status: number, message: string, detail = "") {
    super(message);
    this.name = "HubError";
    this.status = status;
    this.detail = detail;
  }
}

/** Something to tell a member, never a raw status or stack. */
export function friendlyError(e: unknown): string {
  if (e instanceof Problem) return e.message;
  if (e instanceof HubError) {
    if (e.status === 429) return "Too many tries. Wait a minute and try again.";
    if (e.status === 401 && e.message === "unauthorized")
      return "Please sign in again.";
    if (e.status >= 500 && e.status !== 503)
      return "The server had a problem. Try again in a moment.";
    // A refused change ("invalid"): the engine's own words say why.
    // A list of trades, so it can be longer than a refusal is.
    if (e.message === "close_incomplete" && e.detail) return e.detail;
    if (e.status === 400 && plainWords(e.detail)) return capitalise(e.detail);
    return capitalise(e.message);
  }
  if (e instanceof TypeError)
    return "Could not reach the server. Check your connection and try again.";
  return "Something went wrong. Try again in a moment.";
}

/** True for a sentence written for people; false for parser output ("missing field `x` at line 1 column 9"). */
function plainWords(s: string): boolean {
  const t = s.trim();
  if (t === "" || t.length > 200) return false;
  return !/[`{}<>\[\]]|line \d+|column \d+|missing field|unknown (field|variant)|invalid type|expected /i.test(t);
}

function capitalise(s: string): string {
  const t = s.trim();
  if (!t) return "Something went wrong.";
  const first = t.charAt(0).toUpperCase() + t.slice(1);
  return /[.!?]$/.test(first) ? first : `${first}.`;
}

export interface RequestOptions {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | undefined;
  body?: unknown;
  token?: string;
  signal?: AbortSignal;
  tenant?: string;
}

/** The engine's `detail` words from a failed reply, or "". */
function errorDetail(text: string): string {
  try {
    const detail = (JSON.parse(text) as { detail?: unknown } | null)?.detail;
    return typeof detail === "string" ? detail : "";
  } catch {
    return "";
  }
}

/** The hub's error text from a failed reply, if it sent one. */
function errorText(text: string, fallback: string): string {
  try {
    return decodeJson(errorDecoder, text).error;
  } catch {
    return fallback;
  }
}

export async function request<T>(
  path: string,
  decoder: Decoder<T>,
  opts: RequestOptions = {},
): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  if (opts.token) headers.Authorization = `Bearer ${opts.token}`;
  if (opts.tenant) headers["X-Tenant"] = opts.tenant;
  const init: RequestInit = {
    method: opts.method ?? "GET",
    headers,
    credentials: "same-origin",
    cache: "no-store",
  };
  if (opts.body !== undefined) init.body = JSON.stringify(opts.body);
  if (opts.signal) init.signal = opts.signal;
  const resp = await fetch(hubPath(path), init);
  const text = await resp.text();
  if (!resp.ok)
    throw new HubError(
      resp.status,
      errorText(text, resp.statusText || "request failed"),
      errorDetail(text),
    );
  return decodeJson(decoder, text);
}

/** A signed-in reply that is not JSON (a CSV download), as text. */
export async function requestText(
  path: string,
  opts: { token: string; tenant?: string; accept: string },
): Promise<string> {
  const headers: Record<string, string> = { Accept: opts.accept, Authorization: `Bearer ${opts.token}` };
  if (opts.tenant) headers["X-Tenant"] = opts.tenant;
  const resp = await fetch(hubPath(path), { method: "GET", headers, credentials: "same-origin", cache: "no-store" });
  const text = await resp.text();
  if (!resp.ok)
    throw new HubError(
      resp.status,
      errorText(text, resp.statusText || "request failed"),
    );
  return text;
}

/** Encode one path segment. */
export function seg(s: string | number): string {
  return encodeURIComponent(String(s));
}

/** Send raw bytes (an image) as the body, with the file's own content type. */
export async function upload<T>(
  path: string,
  decoder: Decoder<T>,
  body: Blob,
  opts: {
    method: "POST" | "PUT";
    token: string;
    contentType: string;
    tenant?: string;
    redirect?: "error";
  },
): Promise<T> {
  const resp = await fetch(hubPath(path), {
    method: opts.method,
    headers: {
      Accept: "application/json",
      "Content-Type": opts.contentType,
      Authorization: `Bearer ${opts.token}`,
      ...(opts.tenant ? { "X-Tenant": opts.tenant } : {}),
    },
    credentials: "same-origin",
    cache: "no-store",
    body,
    ...(opts.redirect ? {redirect: opts.redirect} : {}),
  });
  const text = await resp.text();
  if (!resp.ok)
    throw new HubError(
      resp.status,
      errorText(text, resp.statusText || "request failed"),
      errorDetail(text),
    );
  return decodeJson(decoder, text);
}

/**
 * An image the hub serves only to a signed-in member, as a `data:` URL. The
 * page's policy allows images from this origin and `data:` only, and an
 * `<img>` cannot carry the sign-in, so the bytes are fetched here.
 */
export async function imageDataUrl(
  path: string,
  token: string,
): Promise<string> {
  const resp = await fetch(hubPath(path), {
    headers: { Authorization: `Bearer ${token}` },
    credentials: "same-origin",
  });
  if (!resp.ok)
    throw new HubError(resp.status, resp.statusText || "image not found");
  const type =
    (resp.headers.get("content-type") ?? "").split(";")[0]?.trim() ?? "";
  if (!/^image\/(png|jpeg|webp)$/.test(type))
    throw new Problem("That picture is not a PNG, JPEG or WebP image.");
  const bytes = new Uint8Array(await resp.arrayBuffer());
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return `data:${type};base64,${btoa(binary)}`;
}
