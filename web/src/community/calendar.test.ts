import { describe, expect, it } from "vitest";

import type { BrandEventFull } from "../api/community";
import {
  agenda,
  applyFilters,
  bookingAction,
  byDay,
  cutoffMinutes,
  daysOf,
  dayKey,
  mapLink,
  markOf,
  monthGrid,
  monthRange,
  repeatStarts,
  weekDays,
  weekRange,
} from "./calendar";

const at = (y: number, m: number, d: number, h = 0, min = 0) => new Date(y, m, d, h, min).getTime();
const HOUR = 3_600_000;

function ev(over: Partial<BrandEventFull> = {}): BrandEventFull {
  const starts = over.starts_ms ?? at(2026, 9, 14, 18);
  return {
    id: 1, title: "Gold evening", description: "", kind: "in_person", location: "Room 4",
    hub: { id: 3, name: "Manchester", city: "Manchester", address: "2 Mill Rd" },
    starts_ms: starts, ends_ms: starts + 2 * HOUR, capacity: 10, going: 4, spots_left: 6, waiting: 0,
    members_only: false, locked: false, status: "scheduled", rsvp: false, my_booking: null, waiting_position: null,
    attended: false, join_url: null, cutoff_min: null, booking_closes_ms: null, booking_open: true,
    series_id: null, repeat_every: null, updated_ms: 0, ...over,
  };
}

describe("month grid", () => {
  it("starts on Monday, flags days outside the month and uses only the rows it needs", () => {
    // October 2026 starts on a Thursday and ends on a Saturday: five weeks.
    const weeks = monthGrid(2026, 9, [], at(2026, 9, 3, 12));
    expect(weeks).toHaveLength(5);
    expect(weeks.every((w) => w.length === 7)).toBe(true);
    expect(weeks[0]![0]!.key).toBe("2026-09-28");
    expect(weeks[0]![0]!.date.getDay()).toBe(1);
    expect(weeks[0]![0]!.inMonth).toBe(false);
    expect(weeks[0]![3]!.key).toBe("2026-10-01");
    expect(weeks[0]![3]!.inMonth).toBe(true);
    expect(weeks[4]![6]!.key).toBe("2026-11-01");
    expect(weeks.flat().filter((d) => d.today).map((d) => d.key)).toEqual(["2026-10-03"]);
  });

  it("is six rows when the month needs them and four for a neat February", () => {
    expect(monthGrid(2026, 7, [])).toHaveLength(6); // August 2026: Saturday 1st, Monday 31st
    expect(monthGrid(2021, 1, [])).toHaveLength(4); // February 2021: Monday 1st, Sunday 28th
  });

  it("puts events on their local day, and a multi-day event on each day it touches", () => {
    const a = ev({ id: 1, starts_ms: at(2026, 9, 14, 18), ends_ms: at(2026, 9, 14, 20) });
    const b = ev({ id: 2, starts_ms: at(2026, 9, 16, 9), ends_ms: at(2026, 9, 18, 17) });
    const days = byDay([b, a]);
    expect(days.get("2026-10-14")!.map((e) => e.id)).toEqual([1]);
    expect(["2026-10-16", "2026-10-17", "2026-10-18"].every((k) => days.get(k)?.[0]?.id === 2)).toBe(true);
    expect(days.has("2026-10-19")).toBe(false);
    const grid = monthGrid(2026, 9, [a, b]).flat();
    expect(grid.find((d) => d.key === "2026-10-17")!.events.map((e) => e.id)).toEqual([2]);
  });

  it("does not count the next day for an event ending at midnight", () => {
    expect(daysOf({ starts_ms: at(2026, 9, 14, 20), ends_ms: at(2026, 9, 15) })).toEqual(["2026-10-14"]);
  });

  it("asks the hub for exactly the days the grid shows", () => {
    const r = monthRange(2026, 9);
    expect(dayKey(new Date(r.from))).toBe("2026-09-28");
    expect(dayKey(new Date(r.to))).toBe("2026-11-02");
  });
});

describe("week and agenda", () => {
  it("shows Monday to Sunday of the week holding the day", () => {
    const days = weekDays(new Date(2026, 9, 3), [ev({ starts_ms: at(2026, 9, 1, 19) })]);
    expect(days.map((d) => d.key)).toEqual(["2026-09-28", "2026-09-29", "2026-09-30", "2026-10-01", "2026-10-02", "2026-10-03", "2026-10-04"]);
    expect(days[3]!.events).toHaveLength(1);
    const r = weekRange(new Date(2026, 9, 3));
    expect(r.to - r.from).toBeGreaterThanOrEqual(7 * 24 * HOUR - HOUR);
  });

  it("groups by day in order and leaves out empty days", () => {
    const groups = agenda([ev({ id: 2, starts_ms: at(2026, 9, 20, 9) }), ev({ id: 1, starts_ms: at(2026, 9, 14, 18) }), ev({ id: 3, starts_ms: at(2026, 9, 20, 7) })]);
    expect(groups.map((g) => g.key)).toEqual(["2026-10-14", "2026-10-20"]);
    expect(groups[1]!.events.map((e) => e.id)).toEqual([3, 2]);
  });
});

describe("the one right action", () => {
  const now = at(2026, 9, 3, 12);
  const label = (e: BrandEventFull) => bookingAction(e, now).button?.label ?? null;

  it("cancelled: no action", () => {
    const a = bookingAction(ev({ status: "cancelled", my_booking: "booked" }), now);
    expect(a.button).toBeNull();
    expect(a.note).toBe("This event was cancelled.");
  });

  it("ended: no action", () => {
    const a = bookingAction(ev({ starts_ms: now - 3 * HOUR, ends_ms: now - HOUR }), now);
    expect(a.button).toBeNull();
    expect(a.note).toBe("This event has ended.");
  });

  it("booked: cancel, with the join link for an online event", () => {
    const a = bookingAction(ev({ my_booking: "booked", rsvp: true, kind: "online", join_url: "https://zoom.us/j/1" }), now);
    expect(a.button).toEqual({ label: "Cancel my booking", does: "cancel" });
    expect(a.joinUrl).toBe("https://zoom.us/j/1");
    expect(bookingAction(ev({ my_booking: "booked", join_url: "javascript:alert(1)" }), now).joinUrl).toBeNull();
  });

  it("an older hub's rsvp counts as booked", () => {
    expect(label(ev({ rsvp: true }))).toBe("Cancel my booking");
  });

  it("waiting: leave the waiting list, and where they stand", () => {
    const a = bookingAction(ev({ my_booking: "waiting", waiting_position: 2, spots_left: 0, waiting: 3 }), now);
    expect(a.button).toEqual({ label: "Leave the waiting list", does: "leave" });
    expect(a.note).toMatch(/^You are number 2 on the waiting list\./);
  });

  it("locked: members only, no action", () => {
    const a = bookingAction(ev({ locked: true, members_only: true }), now);
    expect(a.button).toBeNull();
    expect(a.note).toMatch(/^Members only\./);
  });

  it("closed: bookings have closed", () => {
    const a = bookingAction(ev({ booking_open: false }), now);
    expect(a.button).toBeNull();
    expect(a.note).toBe("Bookings have closed.");
  });

  it("no limit: I'm coming", () => {
    expect(bookingAction(ev({ capacity: null, spots_left: null }), now).button).toEqual({ label: "I'm coming", does: "coming" });
  });

  it("places left: book a place, with how many", () => {
    expect(bookingAction(ev({ spots_left: 6 }), now).button).toEqual({ label: "Book a place · 6 left", does: "book" });
  });

  it("full: join the waiting list, with the position it would be", () => {
    expect(bookingAction(ev({ spots_left: 0, going: 10, waiting: 2 }), now).button).toEqual({ label: "Join the waiting list · position 3", does: "waitlist" });
  });
});

describe("filters and marks", () => {
  const events = [
    ev({ id: 1 }),
    ev({ id: 2, kind: "online", my_booking: "waiting" }),
    ev({ id: 3, rsvp: true }),
  ];
  it("keeps in person, online, or only my bookings", () => {
    const ids = (f: Parameters<typeof applyFilters>[1]) => applyFilters(events, f).map((e) => e.id);
    expect(ids({ kind: "all", mine: false })).toEqual([1, 2, 3]);
    expect(ids({ kind: "in_person", mine: false })).toEqual([1, 3]);
    expect(ids({ kind: "online", mine: false })).toEqual([2]);
    expect(ids({ kind: "all", mine: true })).toEqual([2, 3]);
    expect(ids({ kind: "in_person", mine: true })).toEqual([3]);
  });

  it("marks differ by shape and words, not colour", () => {
    expect(markOf(events[0]!)).toMatchObject({ booking: "open", online: false });
    expect(markOf(events[1]!)).toMatchObject({ booking: "waiting", online: true });
    expect(markOf(events[1]!).label).toContain("waiting list");
    expect(markOf(events[2]!).label).toContain("you have a place");
  });
});

describe("map link", () => {
  it("searches the hub's address, or the location without one", () => {
    expect(mapLink(ev())).toBe("https://www.google.com/maps/search/?api=1&query=2%20Mill%20Rd%2C%20Manchester");
    expect(mapLink(ev({ hub: null, location: "The Lowry, Salford" }))).toBe("https://www.google.com/maps/search/?api=1&query=The%20Lowry%2C%20Salford");
  });
  it("has none for an online, locked or placeless event", () => {
    expect(mapLink(ev({ kind: "online" }))).toBeNull();
    expect(mapLink(ev({ locked: true }))).toBeNull();
    expect(mapLink(ev({ hub: null, location: "" }))).toBeNull();
  });
});

describe("repeating events", () => {
  it("weekly keeps the local clock time across a clock change", () => {
    const first = at(2026, 9, 14, 18, 30);
    const starts = repeatStarts(first, "week", 4);
    expect(starts).toHaveLength(3);
    expect(starts.map((s) => dayKey(new Date(s)))).toEqual(["2026-10-21", "2026-10-28", "2026-11-04"]);
    expect(starts.every((s) => new Date(s).getHours() === 18 && new Date(s).getMinutes() === 30)).toBe(true);
  });

  it("monthly keeps the date and skips months without it", () => {
    const starts = repeatStarts(at(2026, 0, 31, 19), "month", 4);
    expect(starts.map((s) => dayKey(new Date(s)))).toEqual(["2026-03-31", "2026-05-31", "2026-07-31"]);
    expect(repeatStarts(at(2026, 0, 15, 19), "month", 3).map((s) => dayKey(new Date(s)))).toEqual(["2026-02-15", "2026-03-15"]);
  });

  it("cut-off hours become the hub's minutes", () => {
    expect(cutoffMinutes("")).toBeNull();
    expect(cutoffMinutes("24")).toBe(1440);
    expect(cutoffMinutes("1.5")).toBe(90);
    expect(() => cutoffMinutes("-1")).toThrow();
    expect(() => cutoffMinutes("soon")).toThrow();
  });
});
