// The events calendar's rules, apart from React so they are tested alone:
// the month grid, the week, the agenda, the filters, the one right booking
// action, the map link, and a repeating event's dates. Days are the
// reader's local calendar days; weeks start on Monday.

import type { BrandEventFull } from "../api/community";

/** What the calendar needs of an event. */
export interface Timed {
  starts_ms: number;
  ends_ms: number;
}

/** `YYYY-MM-DD` of a local date. */
export function dayKey(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** Local midnight of the day `ms` falls on. */
export function startOfDay(ms: number): Date {
  const d = new Date(ms);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}

/** The Monday on or before `d`, at local midnight. */
export function startOfWeek(d: Date): Date {
  const back = (d.getDay() + 6) % 7;
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - back);
}

function addDays(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
}

/** Every local day an event touches: a multi-day event appears on each. An end at midnight does not count the next day. */
export function daysOf(e: Timed): string[] {
  const end = Math.max(e.ends_ms || e.starts_ms, e.starts_ms);
  const last = startOfDay(end > e.starts_ms ? end - 1 : end);
  const out: string[] = [];
  for (let d = startOfDay(e.starts_ms); d <= last && out.length < 366; d = addDays(d, 1)) out.push(dayKey(d));
  return out;
}

/** Events per local day, each day's events soonest first. */
export function byDay<E extends Timed>(events: E[]): Map<string, E[]> {
  const out = new Map<string, E[]>();
  for (const e of [...events].sort((a, b) => a.starts_ms - b.starts_ms)) {
    for (const k of daysOf(e)) {
      const list = out.get(k);
      if (list) list.push(e);
      else out.set(k, [e]);
    }
  }
  return out;
}

export interface CalendarDay<E> {
  key: string;
  date: Date;
  /** False for the days of the months before and after, shown to fill the weeks. */
  inMonth: boolean;
  today: boolean;
  events: E[];
}

/** The weeks of a month (`month` 0-11), Monday first, only as many rows as the month needs (4 to 6). */
export function monthGrid<E extends Timed>(year: number, month: number, events: E[], nowMs = Date.now()): CalendarDay<E>[][] {
  const first = new Date(year, month, 1);
  const last = new Date(year, month + 1, 0);
  const from = startOfWeek(first);
  const days = byDay(events);
  const today = dayKey(new Date(nowMs));
  const weeks: CalendarDay<E>[][] = [];
  for (let start = from; start <= last; start = addDays(start, 7)) {
    const week: CalendarDay<E>[] = [];
    for (let i = 0; i < 7; i++) {
      const date = addDays(start, i);
      const key = dayKey(date);
      week.push({ key, date, inMonth: date.getMonth() === month, today: key === today, events: days.get(key) ?? [] });
    }
    weeks.push(week);
  }
  return weeks;
}

/** The time a month grid covers, for asking the hub: its first Monday to the day after its last Sunday. */
export function monthRange(year: number, month: number): { from: number; to: number } {
  const from = startOfWeek(new Date(year, month, 1));
  const lastWeek = startOfWeek(new Date(year, month + 1, 0));
  return { from: from.getTime(), to: addDays(lastWeek, 7).getTime() };
}

/** The seven days of the week holding `anchor`, Monday first. */
export function weekDays<E extends Timed>(anchor: Date, events: E[], nowMs = Date.now()): CalendarDay<E>[] {
  const start = startOfWeek(anchor);
  const days = byDay(events);
  const today = dayKey(new Date(nowMs));
  return Array.from({ length: 7 }, (_, i) => {
    const date = addDays(start, i);
    const key = dayKey(date);
    return { key, date, inMonth: true, today: key === today, events: days.get(key) ?? [] };
  });
}

export function weekRange(anchor: Date): { from: number; to: number } {
  const start = startOfWeek(anchor);
  return { from: start.getTime(), to: addDays(start, 7).getTime() };
}

/** The agenda: only days with events, in order. An event over several days shows on its first day only. */
export function agenda<E extends Timed>(events: E[]): { key: string; date: Date; events: E[] }[] {
  const groups = new Map<string, { key: string; date: Date; events: E[] }>();
  for (const e of [...events].sort((a, b) => a.starts_ms - b.starts_ms)) {
    const date = startOfDay(e.starts_ms);
    const key = dayKey(date);
    const g = groups.get(key);
    if (g) g.events.push(e);
    else groups.set(key, { key, date, events: [e] });
  }
  return [...groups.values()];
}

/** How far ahead the agenda looks. */
export const AGENDA_DAYS = 90;

export function agendaRange(nowMs: number): { from: number; to: number } {
  const from = startOfDay(nowMs);
  return { from: from.getTime(), to: addDays(from, AGENDA_DAYS).getTime() };
}

// ---- filters ------------------------------------------------------------------------

export type KindFilter = "all" | "in_person" | "online";

export interface Filters {
  kind: KindFilter;
  /** Only events I have a place on or am waiting for. */
  mine: boolean;
}

export const NO_FILTERS: Filters = { kind: "all", mine: false };

/** The member's booking, from the new field or, on an older hub, `rsvp`. */
export function myBooking(e: BrandEventFull): "booked" | "waiting" | null {
  return e.my_booking ?? (e.rsvp ? "booked" : null);
}

export function applyFilters(events: BrandEventFull[], f: Filters): BrandEventFull[] {
  return events.filter((e) => (f.kind === "all" || e.kind === f.kind) && (!f.mine || myBooking(e) !== null));
}

/** The marks a day shows for an event. Each has its own shape and words, never colour alone. */
export interface Mark {
  /** booked: filled ●; waiting: ring ○; open: small dot ·. */
  booking: "booked" | "waiting" | "open";
  /** Online events also carry a ◇. */
  online: boolean;
  cancelled: boolean;
  label: string;
}

export function markOf(e: BrandEventFull): Mark {
  const b = myBooking(e);
  const booking = b ?? "open";
  const cancelled = e.status === "cancelled";
  const parts = [e.title, e.kind === "online" ? "online" : "in person"];
  if (cancelled) parts.push("cancelled");
  if (b === "booked") parts.push("you have a place");
  if (b === "waiting") parts.push("you are on the waiting list");
  return { booking, online: e.kind === "online", cancelled, label: parts.join(", ") };
}

export const MARK_GLYPH: Record<Mark["booking"], string> = { booked: "●", waiting: "○", open: "•" };

// ---- the one right action ---------------------------------------------------------------

/** What pressing the event's main button does. */
export type BookingDoes = "book" | "coming" | "waitlist" | "cancel" | "leave";

export interface BookingAction {
  /** The single button, or none when nothing can be done. */
  button: { label: string; does: BookingDoes } | null;
  /** One plain line about where the member stands. */
  note: string | null;
  /** The online join link, only for a member with a place. */
  joinUrl: string | null;
}

function closesWords(e: BrandEventFull): string | null {
  if (e.booking_closes_ms === null) return null;
  return `Bookings close ${new Date(e.booking_closes_ms).toLocaleString(undefined, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })}.`;
}

/** The single right action for this member now (docs: the event booking contract). */
export function bookingAction(e: BrandEventFull, nowMs: number): BookingAction {
  const none = (note: string): BookingAction => ({ button: null, note, joinUrl: null });
  if (e.status === "cancelled") return none("This event was cancelled.");
  if ((e.ends_ms || e.starts_ms) <= nowMs) return none("This event has ended.");
  const mine = myBooking(e);
  if (mine === "booked") {
    return {
      button: { label: "Cancel my booking", does: "cancel" },
      note: e.capacity === null ? "✓ You are coming." : "✓ You have a place.",
      joinUrl: e.join_url && e.join_url.startsWith("https://") ? e.join_url : null,
    };
  }
  if (mine === "waiting") {
    const n = e.waiting_position;
    return {
      button: { label: "Leave the waiting list", does: "leave" },
      note: n ? `You are number ${n} on the waiting list. If a place opens up, it is yours and we will tell you.` : "You are on the waiting list.",
      joinUrl: null,
    };
  }
  if (e.locked) return none("Members only. Link an MT5 account under the brand to see where it is and to book.");
  if (!e.booking_open) return none("Bookings have closed.");
  const closes = closesWords(e);
  if (e.capacity === null) return { button: { label: "I'm coming", does: "coming" }, note: closes, joinUrl: null };
  const left = e.spots_left ?? e.capacity - e.going;
  if (left > 0) return { button: { label: `Book a place · ${left} left`, does: "book" }, note: closes, joinUrl: null };
  return {
    button: { label: `Join the waiting list · position ${e.waiting + 1}`, does: "waitlist" },
    note: "Every place is taken. If someone cancels, the next person waiting gets their place.",
    joinUrl: null,
  };
}

/** What the member is told after the action worked. */
export function doneWords(does: BookingDoes, after: BrandEventFull): string {
  const now = myBooking(after);
  if (does === "cancel") return "Your booking is cancelled. Your place goes to the next person waiting.";
  if (does === "leave") return "You have left the waiting list.";
  if (now === "waiting") return `You are on the waiting list, number ${after.waiting_position ?? after.waiting}.`;
  if (does === "coming") return "✓ You are coming. It is in your bookings.";
  return "✓ Your place is booked. It is in your bookings.";
}

// ---- places --------------------------------------------------------------------------

/** A map search for an in-person event's address, or null when there is nothing to show (or it is locked). */
export function mapLink(e: BrandEventFull): string | null {
  if (e.kind === "online" || e.locked) return null;
  const parts = e.hub?.address.trim() ? [e.hub.address, e.hub.city] : [e.location, e.hub?.city ?? ""];
  const where = parts.map((s) => s.trim()).filter(Boolean).join(", ");
  if (!where) return null;
  return `https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(where)}`;
}

// ---- repeating events -------------------------------------------------------------------

export type RepeatEvery = "week" | "month";

/**
 * The starts of a repeating event's later occurrences (`count` in all, the
 * first included), in local time so the clock time stays put when the
 * clocks change. Monthly repeats keep the date; a month without that date
 * (the 31st in April) is skipped.
 */
export function repeatStarts(firstMs: number, every: RepeatEvery, count: number): number[] {
  const first = new Date(firstMs);
  const out: number[] = [];
  for (let i = 1; out.length < count - 1 && i < count * 3; i++) {
    if (every === "week") {
      out.push(new Date(first.getFullYear(), first.getMonth(), first.getDate() + 7 * i, first.getHours(), first.getMinutes(), first.getSeconds(), first.getMilliseconds()).getTime());
    } else {
      const d = new Date(first.getFullYear(), first.getMonth() + i, first.getDate(), first.getHours(), first.getMinutes(), first.getSeconds(), first.getMilliseconds());
      if (d.getDate() === first.getDate()) out.push(d.getTime());
    }
  }
  return out;
}

export const MAX_REPEATS = 52;

/** Hours before the start as the hub's `cutoff_min`; blank means no cut-off. */
export function cutoffMinutes(hours: string): number | null {
  const t = hours.trim();
  if (!t) return null;
  const n = Number(t);
  if (!Number.isFinite(n) || n < 0 || n > 8760) throw new Error("Enter the cut-off as hours before the start, from 0 to 8760, or leave it empty.");
  return Math.round(n * 60);
}

