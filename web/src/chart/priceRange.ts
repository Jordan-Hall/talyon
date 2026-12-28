// Where price is likely to end up, and the plain warnings beside a stop, as the account's own engine answers them
// (gd-core price_range.rs and stop_warning.rs). On the way price goes further than the range.
import { useEffect, useState } from "react";
import type { Shown } from "./liveChart";

export interface PriceRange {
  symbol: string;
  timeframe: string;
  /** Hours the market is open, not hours on the clock. */
  hours: number;
  /** The last close, and when it was. */
  price: number;
  at: number;
  half_50: number;
  half_80: number;
  half_95: number;
  crosses_close: boolean;
}

export interface PriceRanges {
  on: boolean;
  ranges: PriceRange[];
  missing: { hours: number; why: string }[];
}

export const NO_RANGES: PriceRanges = { on: false, ranges: [], missing: [] };

const rows = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter((x): x is Record<string, unknown> => typeof x === "object" && x !== null) : []);

/** The engine's answer. Off, or from an engine too old to know, is no range. */
export function readRanges(answer: unknown): PriceRanges {
  const a = (typeof answer === "object" && answer !== null ? answer : {}) as Record<string, unknown>;
  if (a.on !== true) return NO_RANGES;
  const ranges = rows(a.ranges).filter((r) => [r.hours, r.price, r.at, r.half_50, r.half_80, r.half_95].every((n) => typeof n === "number" && Number.isFinite(n)));
  return {
    on: true,
    ranges: (ranges as unknown as PriceRange[]).filter((r) => r.half_50 > 0 && r.half_95 >= r.half_50).sort((x, y) => x.hours - y.hours),
    missing: rows(a.missing).map((m) => ({ hours: Number(m.hours), why: String(m.why ?? "") })),
  };
}

/** Each range in candles from its start, only where the shorter one has ended. */
export function rangeBoxes(ranges: readonly PriceRange[], candleSeconds: number): { from: number; to: number; range: PriceRange }[] {
  let from = 0;
  return ranges.map((range) => {
    const box = { from, to: (range.hours * 3600) / Math.max(1, candleSeconds), range };
    from = box.to;
    return box;
  });
}

export interface StopWarning {
  id: string;
  text: string;
}

/** The reader's own clock, in minutes from UTC. */
export const utcOffsetMins = () => -new Date().getTimezoneOffset();

export const stopCheckPath = (symbol: string, distance: number, offset = utcOffsetMins()) =>
  `/stop-check?symbol=${encodeURIComponent(symbol)}${distance > 0 ? `&stop=${distance}` : ""}&utc_offset_mins=${offset}`;

/** The one line a ticket shows: the most serious the person has not turned off. */
export function firstWarning(answer: unknown, shows: (kind: string) => boolean): string {
  const a = (typeof answer === "object" && answer !== null ? answer : {}) as Record<string, unknown>;
  return String(rows(a.warnings).find((w) => shows(`warn_${String(w.id)}`) && w.text)?.text ?? "");
}

// The tickets away from the chart follow the switches set on it.
const KEPT = "talyon.stop-warnings";
export function keepWarnings(show: Record<Shown, boolean>): void {
  try {
    localStorage.setItem(KEPT, JSON.stringify(Object.fromEntries(Object.entries(show).filter(([k]) => k.startsWith("warn_")))));
  } catch {
    // Private browsing: the usual ones show.
  }
}
export function keptWarning(kind: string): boolean {
  try {
    const kept = (JSON.parse(localStorage.getItem(KEPT) ?? "{}") as Record<string, unknown>)[kind];
    if (typeof kept === "boolean") return kept;
  } catch {
    // Not readable: the usual ones show.
  }
  return kind === "warn_stuck" || kind === "warn_shuts" || kind === "warn_roll" || kind === "warn_size";
}

/**
 * The warning for a stop this far away, or "". It is asked again when the market or the stop changes, not with every
 * price, and it never holds an order back.
 */
export function useStopWarning(ask: ((path: string) => Promise<unknown>) | undefined, symbol: string, distance: number, shows: (kind: string) => boolean): string {
  const [answer, setAnswer] = useState<unknown>(null);
  const step = distance > 0 ? 10 ** (Math.floor(Math.log10(distance)) - 1) : 1;
  const about = Math.round(distance / step) * step;
  useEffect(() => {
    let alive = true;
    setAnswer(null);
    if (!ask || !Number.isFinite(about)) return;
    const wait = window.setTimeout(() => void ask(stopCheckPath(symbol, Number(about.toPrecision(3)))).then((a) => alive && setAnswer(a), () => undefined), 400);
    return () => {
      alive = false;
      window.clearTimeout(wait);
    };
  }, [ask, symbol, about]);
  return firstWarning(answer, shows);
}

export const sizeCheckPath = (symbol: string, lots: number) => `/size-check?symbol=${encodeURIComponent(symbol)}&lots=${lots}`;

const UNKNOWN = "The size could not be checked against your usual one.";
const FRESH = 120_000;
type Ask = (path: string) => Promise<unknown>;
/** Answers looked up ahead of a press, by account (its own `ask`), market and size. */
const ready = new WeakMap<Ask, Map<string, { at: number; question: string }>>();

async function lookUpSize(ask: Ask, symbol: string, lots: number): Promise<string> {
  // An engine that answers no has no such check; one that does not answer is not known.
  const refused = (e: unknown) => (typeof (e as { status?: unknown } | null)?.status === "number" && (e as { status: number }).status > 0 ? {} : null);
  const answer = await Promise.race([ask(sizeCheckPath(symbol, lots)).then((a) => a ?? {}, refused), new Promise<null>((done) => setTimeout(() => done(null), 3_000))]);
  if (answer === null) return UNKNOWN;
  const said = (answer as Record<string, unknown>).question;
  const question = typeof said === "string" ? said : "";
  const kept = ready.get(ask) ?? new Map<string, { at: number; question: string }>();
  if (kept.size > 200) kept.clear();
  ready.set(ask, kept.set(`${symbol}|${lots}`, { at: Date.now(), question }));
  return question;
}

/** Looks a size up before it is pressed, and again while it stands, so 1-click is neither slowed nor sent unchecked. */
export function useSizeReady(ask: Ask | undefined, symbol: string, lots: number): void {
  useEffect(() => {
    if (!ask || !(lots > 0) || !keptWarning("warn_size")) return;
    const look = () => void lookUpSize(ask, symbol, lots);
    const wait = window.setTimeout(look, 300);
    const again = window.setInterval(look, 45_000);
    return () => {
      window.clearTimeout(wait);
      window.clearInterval(again);
    };
  }, [ask, symbol, lots]);
}

/**
 * True when an order this large may go: nothing to ask, or the trader said yes. The engine decides whether to ask
 * (gd-core size_question.rs). It never changes a size. `atOnce` is an order nobody has reviewed: it uses the answer
 * looked up before, and asks when the engine gave none.
 */
export async function sizeAgreed(
  ask: Ask, symbol: string, lots: number, atOnce = false,
  shows: (kind: string) => boolean = keptWarning, confirm: (words: string) => boolean = (w) => window.confirm(w),
): Promise<boolean> {
  if (!shows("warn_size")) return true;
  const before = atOnce ? ready.get(ask)?.get(`${symbol}|${lots}`) : undefined;
  const question = before && Date.now() - before.at < FRESH ? before.question : await lookUpSize(ask, symbol, lots);
  if (!question || (question === UNKNOWN && !atOnce)) return true;
  return confirm(`Send ${lots} ${lots === 1 ? "lot" : "lots"}?\n\n${question}`);
}
