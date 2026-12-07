// The words and numbers the journal, live calls, events and traders pages
// show, kept free of React so they can be tested.

import type { BrandEventFull, EquityPoint, JournalEntry } from "../api/community";
import { friendlyError, HubError } from "../api/http";

/**
 * How far the hub's clock is ahead of this device's: the hub's `now_ms`
 * less the local time the answer arrived. A countdown adds it to the local
 * clock, so a phone or laptop set a few minutes out still counts to the
 * hub's start time.
 */
export function clockOffset(serverNowMs: number, localAtReceiptMs: number): number {
  return serverNowMs - localAtReceiptMs;
}

/** Milliseconds until `startsMs` by the hub's clock. */
export function msUntil(startsMs: number, localNowMs: number, offsetMs: number): number {
  return startsMs - (localNowMs + offsetMs);
}

// ---- journal --------------------------------------------------------------------

/** "55%" or "—" when there were no wins or losses to count. */
export function winRateWords(rate: number | null): string {
  return rate === null ? "—" : `${Math.round(rate * 100)}%`;
}

/** A plain number to two places, or "—". */
export function plain(n: number | null, digits = 2): string {
  return n === null ? "—" : n.toLocaleString("en-GB", { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

/** "+0.15 R" / "−0.20 R" / "—". */
export function rWords(r: number | null): string {
  if (r === null) return "—";
  const abs = Math.abs(r).toFixed(2);
  return r > 0.004 ? `+${abs} R` : r < -0.004 ? `−${abs} R` : `${abs} R`;
}

/** The outcome as a mark and a word, never colour alone. */
export function resultWords(result: string): string {
  switch (result) {
    case "win":
      return "✓ Win";
    case "loss":
      return "✕ Loss";
    case "breakeven":
      return "– Breakeven";
    case "open":
      return "○ Open";
    default:
      return "No result yet";
  }
}

/** "▲ Buy" / "▼ Sell". */
export function sideWords(side: string): string {
  return side.toLowerCase() === "sell" ? "▼ Sell" : "▲ Buy";
}

/** Where an entry came from, in words. */
export function sourceWords(source: string): string {
  return source === "manual" ? "Logged by hand" : "From your MT5 account";
}

/** "4 of 5", or "—". */
export function mindsetWords(n: number | null): string {
  return n === null ? "—" : `${n} of 5`;
}

/** "London, A+ , london" → ["London", "A+"]: trimmed, blank dropped, repeats (any case) dropped. */
export function splitList(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split(",")) {
    const w = raw.trim();
    if (!w || seen.has(w.toLowerCase())) continue;
    seen.add(w.toLowerCase());
    out.push(w);
  }
  return out;
}

/** What the entry form holds, as text the member typed. */
export interface EntryForm {
  setup: string;
  result: string;
  mindsetBefore: string;
  mindsetAfter: string;
  emotions: string;
  notes: string;
  tags: string;
  /** Only a manual entry's numbers can change. */
  lots: string;
  openPrice: string;
  closePrice: string;
  stopLoss: string;
  takeProfit: string;
  profit: string;
}

function numberOrNull(s: string): number | null {
  const t = s.trim().replace(/,/g, "");
  if (!t) return null;
  const n = Number(t.replace("−", "-"));
  return Number.isFinite(n) ? n : null;
}

function mindset(s: string): number | null {
  const n = numberOrNull(s);
  return n === null ? null : Math.min(5, Math.max(1, Math.round(n)));
}

export function formFor(e: JournalEntry): EntryForm {
  const n = (v: number | null) => (v === null ? "" : String(v));
  return {
    setup: e.setup,
    result: e.result_set ? e.result : "",
    mindsetBefore: n(e.mindset_before),
    mindsetAfter: n(e.mindset_after),
    emotions: e.emotions.join(", "),
    notes: e.notes,
    tags: e.tags.join(", "),
    lots: n(e.lots),
    openPrice: n(e.open_price),
    closePrice: n(e.close_price),
    stopLoss: n(e.stop_loss),
    takeProfit: n(e.take_profit),
    profit: n(e.profit),
  };
}

/**
 * The body of `PATCH /v1/me/journal/{id}`. A trade synced from an account
 * sends only what the member writes: its numbers change only by sync, and
 * sending them is refused. A blank mindset is sent as null, which clears it.
 */
export function entryPatch(entry: JournalEntry, f: EntryForm): Record<string, unknown> {
  const body: Record<string, unknown> = {
    setup: f.setup.trim(),
    result: f.result,
    mindset_before: mindset(f.mindsetBefore),
    mindset_after: mindset(f.mindsetAfter),
    emotions: splitList(f.emotions),
    notes: f.notes,
    tags: splitList(f.tags),
  };
  if (entry.source === "manual") {
    body.lots = numberOrNull(f.lots);
    body.open_price = numberOrNull(f.openPrice);
    body.close_price = numberOrNull(f.closePrice);
    body.stop_loss = numberOrNull(f.stopLoss);
    body.take_profit = numberOrNull(f.takeProfit);
    body.profit = numberOrNull(f.profit);
  }
  return body;
}

/** A number the member typed, for the Log a trade form: undefined when blank or not a number. */
export function typedNumber(s: string): number | undefined {
  return numberOrNull(s) ?? undefined;
}

export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/webp"] as const;
export const MAX_IMAGE_BYTES = 2 * 1024 * 1024;
export const MAX_IMAGES = 6;

/** Why a screenshot cannot be added, or null when it can. */
export function imageProblem(file: { type: string; size: number }, already: number, maxBytes = MAX_IMAGE_BYTES, maxWords = "2 MB", most = MAX_IMAGES): string | null {
  if (already >= most) return `An entry holds at most ${most} screenshots. Remove one first.`;
  if (!(IMAGE_TYPES as readonly string[]).includes(file.type)) return "Pictures must be PNG, JPEG or WebP images.";
  if (file.size > maxBytes) return `That picture is over ${maxWords}. Save it smaller and try again.`;
  return null;
}

/**
 * The equity curve as an SVG path in a `width` × `height` box: from the
 * starting balance (when one is set) through each closed trade's balance.
 */
export function equityPath(points: EquityPoint[], start: number | null, width: number, height: number): { d: string; min: number; max: number } | null {
  const values = [...(start === null ? [] : [start]), ...points.map((p) => p.balance)];
  if (values.length < 2) return null;
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || 1;
  const step = width / (values.length - 1);
  const d = values
    .map((v, i) => `${i === 0 ? "M" : "L"}${(i * step).toFixed(1)},${(height - ((v - min) / span) * height).toFixed(1)}`)
    .join(" ");
  return { d, min, max };
}

// ---- events -----------------------------------------------------------------------

export type RsvpState = "going" | "open" | "full" | "locked" | "closed";

/** What the RSVP button can do for this member now. */
export function rsvpState(e: BrandEventFull, nowMs: number): RsvpState {
  if (e.status === "cancelled" || (e.ends_ms || e.starts_ms) <= nowMs) return "closed";
  if (e.rsvp) return "going";
  if (e.locked) return "locked";
  if (e.spots_left !== null && e.spots_left <= 0) return "full";
  return "open";
}

/** A refused RSVP in plain words. */
export function rsvpError(e: unknown): string {
  if (e instanceof HubError) {
    const m = e.message.toLowerCase();
    if (e.status === 403 && m.includes("full")) return "This event is full. Every place has been taken.";
    if (e.status === 403 && m.includes("members only")) return "This event is for members only. Link an MT5 account under the brand to join.";
    if (e.status === 400) return "This event has been cancelled or is over, so places are closed.";
  }
  return friendlyError(e);
}

/** "12 going · 28 places left", "12 going · full", "12 going". */
export function placesWords(e: BrandEventFull): string {
  const going = `${e.going} going`;
  if (e.capacity === null) return going;
  if (e.spots_left !== null && e.spots_left <= 0) return `${going} · full`;
  return `${going} · ${e.spots_left ?? e.capacity} ${e.spots_left === 1 ? "place" : "places"} left`;
}

/** Where an event is: "Room 4, Manchester", or what a locked event hides. */
export function placeWords(e: BrandEventFull): string {
  const parts = [e.location, e.hub?.name ?? ""].filter((s) => s.trim().length > 0);
  if (parts.length) return parts.join(", ");
  return e.locked ? "Place shown to members" : "Place to be confirmed";
}
