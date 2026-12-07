// Plain words for what the order-flow frames say. Venues are only ever
// "Exchange 1", "Exchange 2", "Exchange 3"; the source is whatever the meta
// frame's `source` says. No data vendor or exchange is ever named here.

import { toChartPrice } from "./align";
import { marketFor, splitContract } from "./gold/markets";
import type { MarkFrame, MarkKind, MetaFrame, RefusalReason, StatusFrame, VenueState } from "./frames";

const MINUS = "−";

/** What one size unit is called: "BTC" for BTCUSD, "contracts" for gold futures, "lots" otherwise. */
export function unitName(sym: string): string {
  if (splitContract(sym.toUpperCase())) return "contracts";
  const m = /^([A-Z]{3})USD[T]?$/.exec(sym.toUpperCase());
  return m && !marketFor(sym) ? m[1]! : "lots";
}

/** Lots as coins (or contracts): one lot is `lot / 10^qd`. */
export function lotsToSize(lots: number, meta: Pick<MetaFrame, "lot" | "qd">): number {
  return (lots * meta.lot) / 10 ** meta.qd;
}

/** Coins (or contracts) as whole lots, at least one lot when above zero. */
export function sizeToLots(size: number, meta: Pick<MetaFrame, "lot" | "qd">): number {
  if (!(size > 0)) return 0;
  return Math.max(1, Math.round((size * 10 ** meta.qd) / meta.lot));
}

export function formatSize(lots: number, meta: Pick<MetaFrame, "lot" | "qd">): string {
  const v = lotsToSize(lots, meta);
  const digits = v >= 100 ? 0 : v >= 10 ? 1 : v >= 1 ? 2 : 3;
  return v.toLocaleString("en-GB", { minimumFractionDigits: 0, maximumFractionDigits: digits });
}

/** Decimals worth showing for prices on this tick. */
export function priceDecimals(tick: number, pd: number): number {
  let d = pd, t = tick;
  while (d > 0 && t % 10 === 0) { t /= 10; d--; }
  return d;
}

export function formatPrice(price: number, decimals: number): string {
  const body = Math.abs(price).toLocaleString("en-GB", { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
  return price < 0 ? `${MINUS}${body}` : body;
}

/** A signed size: "+1.25" or "−0.40", none for zero. */
export function signedSize(lots: number, meta: Pick<MetaFrame, "lot" | "qd">): string {
  if (lots === 0) return "0";
  return `${lots > 0 ? "+" : MINUS}${formatSize(Math.abs(lots), meta)}`;
}

export const MARK_LABEL: Record<MarkKind, string> = {
  large_lot: "Large lot",
  sweep: "Sweep",
  stop_run: "Stop run",
  iceberg: "Iceberg",
  absorption: "Absorption",
  pulled: "Pulled",
};

/** The shape drawn for each mark, so marks differ by more than colour. */
export const MARK_SHAPE: Record<MarkKind, "square" | "chevrons" | "bolt" | "diamond" | "bar" | "cross"> = {
  large_lot: "square",
  sweep: "chevrons",
  stop_run: "bolt",
  iceberg: "diamond",
  absorption: "bar",
  pulled: "cross",
};

/** One glyph per mark for lists and the chart legend. */
export const MARK_GLYPH: Record<MarkKind, string> = {
  large_lot: "■", sweep: "»", stop_run: "⚡", iceberg: "◆", absorption: "▮", pulled: "✕",
};

export interface Pricing { meta: MetaFrame; offset: number; decimals: number }

function at(p: number, pr: Pricing): string {
  return formatPrice(toChartPrice(p, pr.meta, pr.offset), pr.decimals);
}

/** "Iceberg: 12.4 BTC refilled at 84,830", in chart prices. */
export function markWords(m: MarkFrame, pr: Pricing): string {
  const unit = unitName(pr.meta.sym);
  const size = `${formatSize(m.q, pr.meta)} ${unit}`;
  const arrow = m.a === 1 ? "▲ " : m.a === -1 ? "▼ " : "";
  const did = m.a === 1 ? "bought" : m.a === -1 ? "sold" : "traded";
  const range = m.lo !== m.hi ? `${at(m.lo, pr)}–${at(m.hi, pr)}` : at(m.p, pr);
  const side = m.r === "bid" ? "bid" : m.r === "ask" ? "offer" : "book";
  switch (m.what) {
    case "large_lot": return `Large lot: ${arrow}${size} ${did} at ${at(m.p, pr)}`;
    case "sweep": return `Sweep: ${arrow}${size} ${did} through ${m.n} levels, ${range}`;
    case "stop_run": return `Stop run: ${arrow}${size} ${did} through the recent ${m.a === -1 ? "low" : "high"}, ${range}`;
    case "iceberg": return `Iceberg: ${size} refilled at ${at(m.p, pr)} (${m.n} refills on the ${side})`;
    case "absorption": return `Absorption: ${size} ${did} into the ${side} at ${range} with little movement`;
    case "pulled": return `Pulled: ${size} removed from the ${side} at ${at(m.p, pr)} without trading`;
  }
}

export const STATE_WORDS: Record<VenueState, string> = {
  live: "live",
  empty: "waiting",
  syncing: "syncing",
  stale: "stale",
};

/** The shape beside each state (desk health shapes from docs/DESIGN.md). */
export const STATE_SHAPE: Record<VenueState, string> = { live: "●", empty: "○", syncing: "↻", stale: "▲" };

/** "Exchange 1 live · Exchange 2 syncing · Exchange 3 stale". */
export function venueStatusWords(status: StatusFrame | null, meta: MetaFrame | null, chosen: readonly number[]): { id: number; label: string; state: VenueState; text: string }[] {
  const out: { id: number; label: string; state: VenueState; text: string }[] = [];
  for (const id of chosen) {
    const label = meta?.venues.find((v) => v.id === id)?.label ?? `Exchange ${id + 1}`;
    const state = status?.venues.find((v) => v.id === id)?.state ?? "empty";
    out.push({ id, label, state, text: `${STATE_SHAPE[state]} ${label} ${STATE_WORDS[state]}` });
  }
  return out;
}

export function refusalWords(reason: RefusalReason): string {
  switch (reason) {
    case "off": return "Order flow is switched off for this brand.";
    case "certify": return "Your brand pays the exchange for this data for members who use it privately. Answer these to confirm that is you.";
    case "unknown_symbol": return "There is no order flow for this market.";
    case "not_running": return "Order flow is not running on the server right now. It reconnects on its own.";
    case "other": return "The server declined order flow for this market.";
  }
}
