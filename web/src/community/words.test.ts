import { afterEach, describe, expect, it, vi } from "vitest";

import { tzMinutes, type BrandEventFull, type JournalEntry } from "../api/community";
import { HubError } from "../api/http";
import { clockOffset, entryPatch, equityPath, formFor, imageProblem, msUntil, placesWords, rsvpError, rsvpState, splitList, winRateWords } from "./words";

afterEach(() => vi.restoreAllMocks());

const entry: JournalEntry = {
  id: 41, source: "trade", account: 5001, ticket: 123456, symbol: "XAUUSD", side: "buy", lots: 0.1,
  open_price: 4390, close_price: 4388, stop_loss: 4380, take_profit: null, opened_ms: 1790000060000, closed_ms: 1790000660000,
  profit: -20, comment: "gd", origin: "Source VIP", setup: "Breakout", result: "loss", result_set: false, r: -0.2,
  mindset_before: 4, mindset_after: null, emotions: ["calm"], notes: "Waited.", tags: ["London"], images: [], open_comment: "", deals: [],
  created_ms: 0, updated_ms: 0,
};

const event: BrandEventFull = {
  id: 9, title: "UK tour", description: "", kind: "in_person", location: "Room 4", hub: { id: 3, name: "Manchester", city: "Manchester", address: "" },
  starts_ms: 2_000, ends_ms: 3_000, capacity: 40, going: 12, spots_left: 28, waiting: 0, members_only: false, locked: false,
  status: "scheduled", rsvp: false, my_booking: null, waiting_position: null, attended: false, join_url: null, cutoff_min: null,
  booking_closes_ms: null, booking_open: true, series_id: null, repeat_every: null, updated_ms: 0,
};

describe("countdown against the hub's clock", () => {
  it("adds how far the hub is ahead of this device", () => {
    const offset = clockOffset(1_000_000 + 120_000, 1_000_000);
    expect(offset).toBe(120_000);
    // The call is 10 minutes away by the hub; this device is 2 minutes slow.
    expect(msUntil(1_120_000 + 600_000, 1_000_000, offset)).toBe(600_000);
  });
});

describe("journal words", () => {
  it("sends tz as minutes east of UTC", () => {
    vi.spyOn(Date.prototype, "getTimezoneOffset").mockReturnValue(-60);
    expect(tzMinutes()).toBe(60);
    vi.spyOn(Date.prototype, "getTimezoneOffset").mockReturnValue(300);
    expect(tzMinutes()).toBe(-300);
    vi.spyOn(Date.prototype, "getTimezoneOffset").mockReturnValue(0);
    expect(Object.is(tzMinutes(), 0)).toBe(true);
  });

  it("says a win rate as a percentage, or a dash with nothing to count", () => {
    expect(winRateWords(0.5)).toBe("50%");
    expect(winRateWords(null)).toBe("—");
  });

  it("keeps a synced trade's numbers out of a change, and clears a blank mindset", () => {
    const body = entryPatch(entry, { ...formFor(entry), mindsetBefore: "", notes: "Late entry.", tags: "London, a+, A+" });
    expect(body).toEqual({ setup: "Breakout", result: "", mindset_before: null, mindset_after: null, emotions: ["calm"], notes: "Late entry.", tags: ["London", "a+"] });
    expect("profit" in body).toBe(false);
  });

  it("sends a manual trade's numbers, with a blank one as null", () => {
    const manual = { ...entry, source: "manual" };
    const body = entryPatch(manual, { ...formFor(manual), profit: "−12.5", stopLoss: "" });
    expect(body.profit).toBe(-12.5);
    expect(body.stop_loss).toBeNull();
    expect(body.lots).toBe(0.1);
  });

  it("splits lists and drops repeats in any case", () => {
    expect(splitList(" calm, Calm ,, rushed ")).toEqual(["calm", "rushed"]);
  });

  it("refuses a screenshot that is too big, the wrong kind, or one too many", () => {
    expect(imageProblem({ type: "image/png", size: 100 }, 0)).toBeNull();
    expect(imageProblem({ type: "image/gif", size: 100 }, 0)).toMatch(/PNG, JPEG or WebP/);
    expect(imageProblem({ type: "image/png", size: 3 * 1024 * 1024 }, 0)).toMatch(/over 2 MB/);
    expect(imageProblem({ type: "image/png", size: 100 }, 6)).toMatch(/at most 6/);
  });

  it("draws the curve from the starting balance", () => {
    const p = equityPath([{ t: 1, balance: 980, entry_id: 1 }, { t: 2, balance: 1030, entry_id: 2 }], 1000, 100, 50);
    expect(p?.min).toBe(980);
    expect(p?.max).toBe(1030);
    expect(p?.d.startsWith("M0.0,")).toBe(true);
    expect(p?.d.split("L")).toHaveLength(3);
    expect(equityPath([], null, 100, 50)).toBeNull();
  });
});

describe("RSVP", () => {
  it("knows what the member can do", () => {
    expect(rsvpState(event, 1_000)).toBe("open");
    expect(rsvpState({ ...event, rsvp: true }, 1_000)).toBe("going");
    expect(rsvpState({ ...event, spots_left: 0 }, 1_000)).toBe("full");
    expect(rsvpState({ ...event, locked: true }, 1_000)).toBe("locked");
    expect(rsvpState({ ...event, status: "cancelled" }, 1_000)).toBe("closed");
    expect(rsvpState(event, 5_000)).toBe("closed");
  });

  it("words a refusal plainly", () => {
    expect(rsvpError(new HubError(403, "this event is full"))).toBe("This event is full. Every place has been taken.");
    expect(rsvpError(new HubError(403, "this event is for members only"))).toMatch(/^This event is for members only\./);
    expect(rsvpError(new HubError(400, "this event is over"))).toMatch(/cancelled or is over/);
  });

  it("counts places", () => {
    expect(placesWords(event)).toBe("12 going · 28 places left");
    expect(placesWords({ ...event, spots_left: 0 })).toBe("12 going · full");
    expect(placesWords({ ...event, capacity: null })).toBe("12 going");
  });
});
