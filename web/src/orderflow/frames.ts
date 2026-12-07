// Order-flow frames, version 1 (docs/ORDERFLOW.md, "Frames"). Every frame is
// checked here, at the edge. Heat and trade columns arrive many times a
// second and hold hundreds of numbers each, so their number lists are checked
// with a plain loop into typed arrays instead of the generic decoders.

import { DecodeError } from "../api/decode";

export const FRAME_VERSION = 1;

export const KINDS = ["heat", "trades", "bar", "dom", "tape", "mark", "status"] as const;
export type Kind = (typeof KINDS)[number];

export const MARK_KINDS = ["large_lot", "sweep", "stop_run", "iceberg", "absorption", "pulled"] as const;
export type MarkKind = (typeof MARK_KINDS)[number];

export const VENUE_STATES = ["live", "empty", "syncing", "stale"] as const;
export type VenueState = (typeof VENUE_STATES)[number];

export interface Venue { id: number; label: string }

export interface MetaFrame {
  k: "meta"; sym: string; source: string;
  /** Price decimals: a price integer divided by 10^pd. */
  pd: number;
  /** Size decimals: one lot is `lot / 10^qd` coins. */
  qd: number; lot: number;
  heat_ms: number; bar_ms: number; venues: Venue[];
}

export interface HeatFrame {
  k: "heat"; sym: string; t: number; d: number; tick: number;
  /** Price of `q[0]`; `q[i]` sits at `p0 + i * tick`. */
  p0: number; q: Int32Array;
  bb: number; ba: number; bd: number; ad: number; lo: number; hi: number;
}

export interface TradesFrame {
  k: "trades"; sym: string; t: number; d: number; tick: number;
  /** Flattened rows: price, buy lots, sell lots. */
  r: Float64Array;
}

/** [price, buy lots, sell lots], ascending by price. */
export type BarRow = [number, number, number];

export interface BarFrame {
  k: "bar"; sym: string; t: number; d: number; tick: number;
  o: number | null; h: number | null; l: number | null; c: number | null;
  b: number; s: number; cvd: number; n: number; f: 0 | 1; r: BarRow[];
}

/** [price, bid, ask, session buy, session sell, recent buy, recent sell], descending. */
export type DomRow = [number, number, number, number, number, number, number];
export interface DomFrame { k: "dom"; sym: string; t: number; tick: number; bb: number; ba: number; r: DomRow[] }

/** One joined print. */
export interface Print {
  ms: number; venue: number; side: 1 | -1; price: number; lots: number;
  fills: number; levels: number; low: number; high: number;
}
export interface TapeFrame { k: "tape"; sym: string; p: Print[] }

export interface MarkFrame {
  k: "mark"; sym: string; what: MarkKind; t: number;
  /** Venue, or -1 when it came from the merged flow. */
  x: number; p: number; q: number; a: -1 | 0 | 1; r: "bid" | "ask" | null;
  lo: number; hi: number; n: number;
}

export interface VenueStatus { id: number; state: VenueState; gaps: number; basis: number; age: number }
export interface StatusFrame { k: "status"; sym: string; venues: VenueStatus[] }
export interface BacklogEndFrame { k: "backlog_end"; sym: string }
export interface GapFrame { k: "gap"; sym: string; dropped: number }

export type Frame =
  | MetaFrame | HeatFrame | TradesFrame | BarFrame | DomFrame | TapeFrame
  | MarkFrame | StatusFrame | BacklogEndFrame | GapFrame;

/** "certify": gold needs the member's non-professional answers first. */
export type RefusalReason = "off" | "certify" | "unknown_symbol" | "not_running" | "other";
export interface Refusal { type: "orderflow_refused"; sym: string; reason: RefusalReason }

export type Message = { type: "frame"; frame: Frame } | Refusal;

// ---- checks ---------------------------------------------------------------

const MAX_CELLS = 8192;
const MAX_ROWS = 4096;

function rec(v: unknown, path: string): Record<string, unknown> {
  if (typeof v !== "object" || v === null || Array.isArray(v)) throw new DecodeError(path, "an object");
  return v as Record<string, unknown>;
}

function int(v: unknown, path: string): number {
  if (typeof v !== "number" || !Number.isSafeInteger(v)) throw new DecodeError(path, "a whole number");
  return v;
}

function pos(v: unknown, path: string): number {
  const n = int(v, path);
  if (n <= 0) throw new DecodeError(path, "a positive whole number");
  return n;
}

function intOrNull(v: unknown, path: string): number | null {
  return v === null || v === undefined ? null : int(v, path);
}

function text(v: unknown, path: string): string {
  if (typeof v !== "string") throw new DecodeError(path, "text");
  return v;
}

function list(v: unknown, path: string, max: number): unknown[] {
  if (!Array.isArray(v)) throw new DecodeError(path, "a list");
  if (v.length > max) throw new DecodeError(path, `at most ${max} items`);
  return v;
}

/** Whole numbers into an Int32Array; sizes beyond its range are capped. */
function cells(v: unknown, path: string): Int32Array {
  const a = list(v, path, MAX_CELLS);
  const out = new Int32Array(a.length);
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    if (typeof x !== "number" || !Number.isSafeInteger(x) || x < 0) throw new DecodeError(`${path}[${i}]`, "a size");
    out[i] = x > 0x7fffffff ? 0x7fffffff : x;
  }
  return out;
}

/** Rows of exactly `width` whole numbers, flattened. */
function flatRows(v: unknown, path: string, width: number): Float64Array {
  const a = list(v, path, MAX_ROWS);
  const out = new Float64Array(a.length * width);
  for (let i = 0; i < a.length; i++) {
    const row = a[i];
    if (!Array.isArray(row) || row.length < width) throw new DecodeError(`${path}[${i}]`, `${width} numbers`);
    for (let j = 0; j < width; j++) {
      const x: unknown = row[j];
      if (typeof x !== "number" || !Number.isSafeInteger(x)) throw new DecodeError(`${path}[${i}][${j}]`, "a whole number");
      out[i * width + j] = x;
    }
  }
  return out;
}

function tuples<T extends number[]>(v: unknown, path: string, width: number): T[] {
  const flat = flatRows(v, path, width);
  const out: T[] = [];
  for (let i = 0; i < flat.length; i += width) out.push(Array.from(flat.subarray(i, i + width)) as T);
  return out;
}

function sign(v: unknown, path: string, zero: boolean): -1 | 0 | 1 {
  const n = int(v, path);
  if (n === 1 || n === -1 || (zero && n === 0)) return n as -1 | 0 | 1;
  throw new DecodeError(path, zero ? "1, 0 or -1" : "1 or -1");
}

function member<T extends string>(values: readonly T[], v: unknown, path: string): T {
  if (typeof v !== "string" || !(values as readonly string[]).includes(v)) throw new DecodeError(path, values.join(" or "));
  return v as T;
}

// ---- kinds ----------------------------------------------------------------

function meta(o: Record<string, unknown>, sym: string): MetaFrame {
  const venues = list(o.venues, "venues", 16).map((x, i) => {
    const v = rec(x, `venues[${i}]`);
    return { id: int(v.id, `venues[${i}].id`), label: text(v.label, `venues[${i}].label`) };
  });
  const pd = int(o.pd, "pd"), qd = int(o.qd, "qd");
  if (pd < 0 || pd > 12 || qd < 0 || qd > 12) throw new DecodeError("pd", "0 to 12 decimals");
  return {
    k: "meta", sym, source: text(o.source, "source"), pd, qd, lot: pos(o.lot, "lot"),
    heat_ms: pos(o.heat_ms, "heat_ms"), bar_ms: pos(o.bar_ms, "bar_ms"), venues,
  };
}

function heat(o: Record<string, unknown>, sym: string): HeatFrame {
  return {
    k: "heat", sym, t: int(o.t, "t"), d: pos(o.d, "d"), tick: pos(o.tick, "tick"), p0: int(o.p0, "p0"),
    q: cells(o.q, "q"), bb: int(o.bb, "bb"), ba: int(o.ba, "ba"), bd: int(o.bd, "bd"), ad: int(o.ad, "ad"),
    lo: int(o.lo, "lo"), hi: int(o.hi, "hi"),
  };
}

function trades(o: Record<string, unknown>, sym: string): TradesFrame {
  return { k: "trades", sym, t: int(o.t, "t"), d: pos(o.d, "d"), tick: pos(o.tick, "tick"), r: flatRows(o.r, "r", 3) };
}

function bar(o: Record<string, unknown>, sym: string): BarFrame {
  const f = int(o.f, "f");
  if (f !== 0 && f !== 1) throw new DecodeError("f", "0 or 1");
  return {
    k: "bar", sym, t: int(o.t, "t"), d: pos(o.d, "d"), tick: pos(o.tick, "tick"),
    o: intOrNull(o.o, "o"), h: intOrNull(o.h, "h"), l: intOrNull(o.l, "l"), c: intOrNull(o.c, "c"),
    b: int(o.b, "b"), s: int(o.s, "s"), cvd: int(o.cvd, "cvd"), n: int(o.n, "n"), f, r: tuples<BarRow>(o.r, "r", 3),
  };
}

function dom(o: Record<string, unknown>, sym: string): DomFrame {
  return {
    k: "dom", sym, t: int(o.t, "t"), tick: pos(o.tick, "tick"), bb: int(o.bb, "bb"), ba: int(o.ba, "ba"),
    r: tuples<DomRow>(o.r, "r", 7),
  };
}

function tape(o: Record<string, unknown>, sym: string): TapeFrame {
  const flat = flatRows(o.p, "p", 9);
  const p: Print[] = [];
  for (let i = 0; i < flat.length; i += 9) {
    const side = flat[i + 2];
    if (side !== 1 && side !== -1) throw new DecodeError(`p[${i / 9}][2]`, "1 or -1");
    p.push({
      ms: flat[i]!, venue: flat[i + 1]!, side, price: flat[i + 3]!, lots: flat[i + 4]!,
      fills: flat[i + 5]!, levels: flat[i + 6]!, low: flat[i + 7]!, high: flat[i + 8]!,
    });
  }
  return { k: "tape", sym, p };
}

function mark(o: Record<string, unknown>, sym: string): MarkFrame {
  const r = o.r === null || o.r === undefined ? null : member(["bid", "ask"] as const, o.r, "r");
  return {
    k: "mark", sym, what: member(MARK_KINDS, o.what, "what"), t: int(o.t, "t"), x: int(o.x, "x"),
    p: int(o.p, "p"), q: int(o.q, "q"), a: sign(o.a, "a", true), r,
    lo: int(o.lo, "lo"), hi: int(o.hi, "hi"), n: int(o.n, "n"),
  };
}

function status(o: Record<string, unknown>, sym: string): StatusFrame {
  return {
    k: "status", sym,
    venues: list(o.venues, "venues", 16).map((x, i) => {
      const v = rec(x, `venues[${i}]`), p = `venues[${i}]`;
      return {
        id: int(v.id, `${p}.id`), state: member(VENUE_STATES, v.state, `${p}.state`),
        gaps: int(v.gaps, `${p}.gaps`), basis: int(v.basis, `${p}.basis`), age: int(v.age, `${p}.age`),
      };
    }),
  };
}

const READERS: Record<string, (o: Record<string, unknown>, sym: string) => Frame> = {
  meta, heat, trades, bar, dom, tape, mark, status,
  backlog_end: (_o, sym) => ({ k: "backlog_end", sym }),
  gap: (o, sym) => ({ k: "gap", sym, dropped: int(o.dropped, "dropped") }),
};

/**
 * One message from the stream or the history endpoint. Returns null for
 * anything this client should ignore: another `type`, another frame version,
 * or a kind added after version 1. Throws DecodeError for a broken frame.
 */
export function decodeMessage(value: unknown): Message | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const o = value as Record<string, unknown>;
  if (o.type === "orderflow_refused") {
    const reason = o.reason === "off" || o.reason === "certify" || o.reason === "unknown_symbol" || o.reason === "not_running" ? o.reason : "other";
    return { type: "orderflow_refused", sym: typeof o.sym === "string" ? o.sym : "", reason };
  }
  if (o.type !== "orderflow" || o.v !== FRAME_VERSION) return null;
  const read = typeof o.k === "string" && Object.hasOwn(READERS, o.k) ? READERS[o.k] : undefined;
  if (!read) return null;
  return { type: "frame", frame: read(o, text(o.sym, "sym")) };
}

/** A frame alone, or null (refusals and ignored messages). */
export function decodeFrame(value: unknown): Frame | null {
  const m = decodeMessage(value);
  return m?.type === "frame" ? m.frame : null;
}

/** The plain JSON a bar frame came as, for the shared studies. */
export function barJson(b: BarFrame): { t: number; d: number; tick: number; o: number | null; h: number | null; l: number | null; c: number | null; b: number; s: number; cvd: number; n: number; f: 0 | 1; r: BarRow[] } {
  return { t: b.t, d: b.d, tick: b.tick, o: b.o, h: b.h, l: b.l, c: b.c, b: b.b, s: b.s, cvd: b.cvd, n: b.n, f: b.f, r: b.r };
}
