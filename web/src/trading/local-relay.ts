// Optional user-run loopback WebSocket-to-TCP relay. Stored only in this
// browser's localStorage and never sent to the hub.

import { Problem } from "../api/http";

export const LOCAL_RELAY_KEY = "talyon.localRelayUrl";
export const DEFAULT_LOCAL_RELAY_URL = "ws://127.0.0.1:9443";

const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "[::1]", "::1"]);

/** Validates and normalizes a local loopback relay URL (or empty string to clear). */
export function parseLocalRelayUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    throw new Problem("Enter a local relay URL like ws://127.0.0.1:9443.");
  }
  if (url.protocol !== "ws:" && url.protocol !== "wss:") {
    throw new Problem("A local relay URL must start with ws:// or wss://.");
  }
  if (!LOOPBACK_HOSTS.has(url.hostname.toLowerCase())) {
    throw new Problem("For security, a custom relay must run locally on 127.0.0.1, localhost, or [::1].");
  }
  if (url.username || url.password || url.search || url.hash) {
    throw new Problem("Leave credentials, query parameters, and fragments out of the local relay URL.");
  }
  const port = Number(url.port);
  if (!url.port || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Problem("Include the port number in your local relay URL, e.g. ws://127.0.0.1:9443.");
  }
  const path = url.pathname === "/" ? "" : url.pathname.replace(/\/+$/, "");
  return `${url.origin}${path}`;
}

export function readLocalRelayUrl(): string | null {
  try {
    const raw = window.localStorage.getItem(LOCAL_RELAY_KEY);
    return raw ? parseLocalRelayUrl(raw) : null;
  } catch {
    return null;
  }
}

export function writeLocalRelayUrl(raw: string): string | null {
  const normalized = parseLocalRelayUrl(raw);
  try {
    if (normalized) window.localStorage.setItem(LOCAL_RELAY_KEY, normalized);
    else window.localStorage.removeItem(LOCAL_RELAY_KEY);
  } catch {
    // Private browsing or disabled storage: ignore write errors.
  }
  return normalized;
}

/** Builds the WebSocket endpoint for a validated local loopback relay. */
export function buildLocalRelayWsUrl(baseUrl: string, host: string, port: number): string {
  const normalized = parseLocalRelayUrl(baseUrl);
  if (!normalized) throw new Problem("Local relay URL is empty.");
  if (!host || host.length > 253 || /[\s/@?#]/.test(host) || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Problem("Invalid broker host or port for local relay.");
  }
  const url = new URL(normalized);
  url.searchParams.set("host", host);
  url.searchParams.set("port", String(port));
  return url.href;
}
