// The member's own gold data key and address. They live in this page's
// memory, or in sessionStorage (gone when the tab closes) only when the
// member ticks "Remember until I close this tab". They are never put in
// localStorage, never sent to the hub, never logged and never put in a URL or
// an error message. Only choices that are not secret (which source, provider,
// depth and contract) are kept in localStorage.

import type { DepthSource, GoldRoot } from "./engine";
import type { ProviderId } from "./providers";

export interface GoldCredentials {
  /** The provider's `wss://` address, already checked. */
  address: string;
  token: string;
  depth: DepthSource;
  root: GoldRoot;
}

/** Where gold order flow comes from on an XAUUSD chart. */
export type GoldSource = "own" | "brand" | "broker";

export interface GoldPrefs {
  source: GoldSource;
  provider: ProviderId;
  depth: DepthSource;
  root: GoldRoot;
}

export const DEFAULT_PREFS: GoldPrefs = { source: "own", provider: "dxfeed", depth: "glbx", root: "GC" };

type Who = number | string | null;
const keyName = (who: Who) => `gd.orderflow.gold.key.${who ?? "anon"}`;
const prefsName = (who: Who) => `gd.orderflow.gold.${who ?? "anon"}`;

const memory = new Map<string, GoldCredentials>();

function session(): Storage | null {
  try { return typeof window === "undefined" ? null : window.sessionStorage; } catch { return null; }
}
function local(): Storage | null {
  try { return typeof window === "undefined" ? null : window.localStorage; } catch { return null; }
}

function valid(v: unknown): GoldCredentials | null {
  if (typeof v !== "object" || v === null) return null;
  const o = v as Record<string, unknown>;
  if (typeof o.address !== "string" || typeof o.token !== "string" || !o.address || !o.token) return null;
  return {
    address: o.address,
    token: o.token,
    depth: o.depth === "GLBX" ? "GLBX" : "glbx",
    root: o.root === "MGC" ? "MGC" : "GC",
  };
}

/** Hold the key for this page; also in sessionStorage when `remember` is ticked. */
export function holdCredentials(who: Who, c: GoldCredentials, remember: boolean, store: Storage | null = session()): void {
  memory.set(keyName(who), { ...c });
  try {
    if (remember) store?.setItem(keyName(who), JSON.stringify(c));
    else store?.removeItem(keyName(who));
  } catch {
    // Storage blocked: the key stays in memory only.
  }
}

/** The held key: memory first, then this tab's sessionStorage. */
export function heldCredentials(who: Who, store: Storage | null = session()): { creds: GoldCredentials; remembered: boolean } | null {
  let remembered = false;
  try {
    const text = store?.getItem(keyName(who));
    const saved = text ? valid(JSON.parse(text)) : null;
    if (saved) {
      remembered = true;
      if (!memory.has(keyName(who))) memory.set(keyName(who), saved);
    }
  } catch {
    // A broken entry is ignored.
  }
  const c = memory.get(keyName(who));
  return c ? { creds: { ...c }, remembered } : null;
}

/** Forget the key everywhere this page put it. */
export function forgetCredentials(who: Who, store: Storage | null = session()): void {
  memory.delete(keyName(who));
  try { store?.removeItem(keyName(who)); } catch { /* blocked storage holds nothing */ }
}

export function loadGoldPrefs(who: Who, store: Pick<Storage, "getItem"> | null = local()): GoldPrefs {
  try {
    const text = store?.getItem(prefsName(who));
    const o = text ? (JSON.parse(text) as Record<string, unknown>) : {};
    return {
      source: o.source === "brand" ? "brand" : "own",
      provider: (["dxfeed", "databento", "rithmic", "cqg", "barchart"] as const).find((p) => p === o.provider) ?? "dxfeed",
      depth: o.depth === "GLBX" ? "GLBX" : "glbx",
      root: o.root === "MGC" ? "MGC" : "GC",
    };
  } catch {
    return { ...DEFAULT_PREFS };
  }
}

/** Only the non-secret choices: never the key or the address. */
export function saveGoldPrefs(who: Who, p: GoldPrefs, store: Pick<Storage, "setItem"> | null = local()): void {
  const clean: GoldPrefs = { source: p.source === "brand" ? "brand" : "own", provider: p.provider, depth: p.depth, root: p.root };
  try { store?.setItem(prefsName(who), JSON.stringify(clean)); } catch { /* the defaults still work */ }
}

/** Replace every copy of the key in `text`, for anything shown on screen. */
export function scrub(text: string, token: string): string {
  if (!token) return text;
  return text.split(token).join("[your key]");
}
