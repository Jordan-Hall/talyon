// Order-flow settings, kept per user in this browser. Storage can be missing
// or blocked (private windows, previews), so every read and write is guarded
// and the defaults always work.

import { MARK_KINDS, type MarkKind } from "./frames";

export type FootprintMode = "bidask" | "delta" | "volume" | "imbalance";
export type ProfileRange = "session" | "visible" | "fixed";

export interface OrderflowSettings {
  venues: number[];
  /** Heat column length for history and replay: 1, 5 or 15 seconds. */
  heatRes: 1000 | 5000 | 15000;
  scale: "auto" | "fixed";
  /** Fixed colour scale, in coins (BTC) or contracts. */
  fixedLo: number;
  fixedHi: number;
  /** Bubbles smaller than this many coins are not drawn. */
  bubbleMin: number;
  /** Prints and ladder rows at least this big are highlighted. */
  largeLot: number;
  tapeMin: number;
  tapeSide: "all" | "buy" | "sell";
  /** -1 for every venue. */
  tapeVenue: number;
  footprintMode: FootprintMode;
  /** Imbalance ratio in percent: 300 is 3×. */
  ratioPct: number;
  stack: number;
  barMinutes: 1 | 5 | 15 | 60;
  profileRange: ProfileRange;
  /** Fixed profile range, ms since the epoch (0 when not set). */
  profileFrom: number;
  profileTo: number;
  marks: Record<MarkKind, boolean>;
  /** Frames per second at most: 30 or 60. */
  fpsCap: 30 | 60;
  colourBlind: boolean;
}

export const DEFAULT_SETTINGS: OrderflowSettings = {
  venues: [0, 1, 2],
  heatRes: 1000,
  scale: "auto",
  fixedLo: 0.1,
  fixedHi: 25,
  bubbleMin: 0.05,
  largeLot: 2,
  tapeMin: 0.1,
  tapeSide: "all",
  tapeVenue: -1,
  footprintMode: "bidask",
  ratioPct: 300,
  stack: 3,
  barMinutes: 1,
  profileRange: "session",
  profileFrom: 0,
  profileTo: 0,
  marks: { large_lot: true, sweep: true, stop_run: true, iceberg: true, absorption: true, pulled: true },
  fpsCap: 60,
  colourBlind: true,
};

const KEY = "gd.orderflow.settings";

function storageKey(userId: number | string | null): string {
  return userId === null || userId === "" ? KEY : `${KEY}.${userId}`;
}

const finite = (v: unknown, lo: number, hi: number): number | undefined =>
  typeof v === "number" && Number.isFinite(v) && v >= lo && v <= hi ? v : undefined;
function pick<T>(values: readonly T[], v: unknown): T | undefined {
  return values.includes(v as T) ? (v as T) : undefined;
}

/** Whatever was stored, checked field by field; a bad field keeps its default. */
export function cleanSettings(raw: unknown): OrderflowSettings {
  const d = DEFAULT_SETTINGS;
  if (typeof raw !== "object" || raw === null) return { ...d, venues: [...d.venues], marks: { ...d.marks } };
  const o = raw as Record<string, unknown>;
  const venues = Array.isArray(o.venues) ? [...new Set(o.venues.filter((v): v is number => v === 0 || v === 1 || v === 2))].sort() : null;
  const marks = { ...d.marks };
  if (typeof o.marks === "object" && o.marks !== null) {
    for (const k of MARK_KINDS) {
      const v = (o.marks as Record<string, unknown>)[k];
      if (typeof v === "boolean") marks[k] = v;
    }
  }
  const s: OrderflowSettings = {
    venues: venues && venues.length ? venues : [...d.venues],
    heatRes: pick([1000, 5000, 15000] as const, o.heatRes) ?? d.heatRes,
    scale: pick(["auto", "fixed"] as const, o.scale) ?? d.scale,
    fixedLo: finite(o.fixedLo, 0.0001, 1e6) ?? d.fixedLo,
    fixedHi: finite(o.fixedHi, 0.0001, 1e6) ?? d.fixedHi,
    bubbleMin: finite(o.bubbleMin, 0, 1e6) ?? d.bubbleMin,
    largeLot: finite(o.largeLot, 0.0001, 1e6) ?? d.largeLot,
    tapeMin: finite(o.tapeMin, 0, 1e6) ?? d.tapeMin,
    tapeSide: pick(["all", "buy", "sell"] as const, o.tapeSide) ?? d.tapeSide,
    tapeVenue: pick([-1, 0, 1, 2] as const, o.tapeVenue) ?? d.tapeVenue,
    footprintMode: pick(["bidask", "delta", "volume", "imbalance"] as const, o.footprintMode) ?? d.footprintMode,
    ratioPct: finite(o.ratioPct, 100, 10_000) ?? d.ratioPct,
    stack: finite(o.stack, 1, 50) ?? d.stack,
    barMinutes: pick([1, 5, 15, 60] as const, o.barMinutes) ?? d.barMinutes,
    profileRange: pick(["session", "visible", "fixed"] as const, o.profileRange) ?? d.profileRange,
    profileFrom: finite(o.profileFrom, 0, 1e15) ?? d.profileFrom,
    profileTo: finite(o.profileTo, 0, 1e15) ?? d.profileTo,
    marks,
    fpsCap: pick([30, 60] as const, o.fpsCap) ?? d.fpsCap,
    colourBlind: typeof o.colourBlind === "boolean" ? o.colourBlind : d.colourBlind,
  };
  if (s.fixedHi <= s.fixedLo) { s.fixedLo = d.fixedLo; s.fixedHi = d.fixedHi; }
  return s;
}

export function loadSettings(userId: number | string | null, storage: Pick<Storage, "getItem"> | null = safeStorage()): OrderflowSettings {
  try {
    const text = storage?.getItem(storageKey(userId));
    return cleanSettings(text ? JSON.parse(text) : null);
  } catch {
    return cleanSettings(null);
  }
}

export function saveSettings(userId: number | string | null, s: OrderflowSettings, storage: Pick<Storage, "setItem"> | null = safeStorage()): boolean {
  try {
    storage?.setItem(storageKey(userId), JSON.stringify(s));
    return !!storage;
  } catch {
    return false;
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}
