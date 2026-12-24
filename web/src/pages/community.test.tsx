import { cleanup, configure, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";

import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { App } from "../app/App";
import { AppProvider } from "../app/context";

// Each test waits on several hub round trips; a busy machine needs more than the default second.
configure({ asyncUtilTimeout: 5000 });

const user = { id: 1, tenant_id: "tmt", email: "sam@example.com", name: "Sam", role: "customer" };
const tokens = { access_token: "acc", access_expires_in: 900, refresh_token: "ref-1", refresh_expires_in: 86400, user };
const brand: Brand = { id: "tmt", name: "Partner Brand", accent: "#3366FF", logo_url: null, registration: "closed" };

const ALL_ON = { journal: true, live_calls: true, hubs_and_events: true, trader_profiles: true };
const ALL_OFF = { journal: false, live_calls: false, hubs_and_events: false, trader_profiles: false };

type Reply = { status?: number; body?: unknown; bytes?: Uint8Array; type?: string };
type Handler = (url: URL, init: RequestInit | undefined) => Reply;

let routes: Record<string, Handler>;
let calls: { method: string; url: URL; body: unknown }[];

const summary = {
  account: null, currencies: ["GBP"], starting_balance: 1000, balance: 1030, trades: 2, open: 0, wins: 1, losses: 1, breakeven: 0,
  win_rate: 0.5, net: 30, gross_win: 50, gross_loss: 20, profit_factor: 2.5, average_win: 50, average_loss: -20, best: 50, worst: -20,
  average_r: 0.15, r_trades: 2, mindset: { before: 4, after: null },
  by_setup: [{ setup: "Breakout", trades: 1, wins: 0, losses: 1, net: -20, win_rate: 0 }],
  by_tag: [], by_day: [{ day: "2026-09-21", trades: 2, wins: 1, losses: 1, net: 30, win_rate: 0.5 }],
  equity: [{ t: 1790000660000, balance: 980, entry_id: 41 }, { t: 1790001920000, balance: 1030, entry_id: 42 }],
};

const entry = {
  id: 41, source: "trade", account: 5001, ticket: 123456, symbol: "XAUUSD", side: "buy", lots: 0.1, open_price: 4390, close_price: 4388,
  stop_loss: 4380, take_profit: null, opened_ms: 1790000060000, closed_ms: 1790000660000, profit: -20, comment: "gd", origin: "Source VIP",
  setup: "Breakout", result: "loss", result_set: false, r: -0.2, mindset_before: 4, mindset_after: null, emotions: ["calm"],
  notes: "Waited for the retest.", tags: ["London"],
  images: [{ id: 7, content_type: "image/png", size: 4, url: "/v1/me/journal/images/7", created_ms: 1790000700000 }],
  created_ms: 1790000100000, updated_ms: 1790000700000,
};

const event = {
  id: 9, title: "UK tour: Manchester", description: "", location: "Room 4", hub: { id: 3, name: "Manchester", city: "Manchester" },
  starts_ms: Date.now() + 86_400_000, ends_ms: Date.now() + 90_000_000, capacity: 40, going: 12, spots_left: 28,
  members_only: false, locked: false, status: "scheduled", rsvp: false, updated_ms: 1,
};

function me(switches: typeof ALL_ON) {
  return () => ({ body: { user: { ...user, provider: false }, tenant: { id: "tmt", name: brand.name, switches }, accounts: [] } });
}

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  calls = [];
  routes = {
    "POST /v1/auth/refresh": () => ({ body: tokens }),
    "GET /v1/signals": () => ({ body: { events: [], latest_id: 0 } }),
    "GET /v1/accounts": () => ({ body: { accounts: [] } }),
    "GET /v1/channels": () => ({ body: { channels: [] } }),
  };
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), "http://site.test");
      const method = init?.method ?? "GET";
      let body: unknown = init?.body;
      if (typeof body === "string") body = JSON.parse(body);
      calls.push({ method, url, body });
      const route = routes[`${method} ${url.pathname}`];
      const reply = route ? route(url, init) : { status: 404, body: { error: "not found" } };
      if (reply.bytes) return new Response(reply.bytes.buffer as ArrayBuffer, { status: 200, headers: { "content-type": reply.type ?? "image/png" } });
      return new Response(JSON.stringify(reply.body ?? {}), { status: reply.status ?? 200 });
    }),
  );
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function renderAt(path: string) {
  window.history.replaceState(null, "", path);
  return render(
    <AppProvider hub={new Hub(brand.id)} brand={brand}>
      <App />
    </AppProvider>,
  );
}

const sent = (method: string, path: string) => calls.filter((c) => c.method === method && c.url.pathname === path);

describe("switch gating", () => {
  it("keeps Unavailable on Home and no links while the brand's switches are off", async () => {
    routes["GET /v1/me"] = me(ALL_OFF);
    renderAt("/");
    expect(await screen.findByRole("region", { name: "Journal" })).toBeTruthy();
    await waitFor(() => expect(sent("GET", "/v1/me")).toHaveLength(1));
    expect(screen.getAllByText("Unavailable").length).toBeGreaterThanOrEqual(4);
    expect(screen.queryByRole("link", { name: "Log a trade" })).toBeNull();
    // The journal has no menu entry of its own: it is inside History. Home's card links to it once it is on.
    expect(screen.queryByRole("link", { name: "Open Journal" })).toBeNull();
    expect(sent("GET", "/v1/me/journal/summary")).toHaveLength(0);
  });

  it("says a switched-off section is not open, rather than failing", async () => {
    routes["GET /v1/me"] = me(ALL_OFF);
    renderAt("/journal");
    expect(await screen.findByText(/The journal is not open at Partner Brand yet/)).toBeTruthy();
  });

  it("shows the journal's net and win rate on Home once it is on, with the day buckets in local time", async () => {
    routes["GET /v1/me"] = me({ ...ALL_OFF, journal: true });
    routes["GET /v1/me/journal/summary"] = () => ({ body: { summary } });
    renderAt("/");
    expect(await screen.findByText("▲ +£30.00")).toBeTruthy();
    expect(screen.getByText("50%")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Log a trade" }).getAttribute("href")).toBe("/journal/new");
    expect(screen.getByRole("link", { name: "Open Journal" })).toBeTruthy();
    expect(screen.queryByRole("link", { name: "Journal" })).toBeNull();
    const tz = sent("GET", "/v1/me/journal/summary")[0]?.url.searchParams.get("tz");
    expect(tz).toBe(String(-new Date().getTimezoneOffset() || 0));
  });
});

describe("journal", () => {
  beforeEach(() => {
    routes["GET /v1/me"] = me(ALL_ON);
  });

  it("draws the dashboard: figures, curve and breakdowns", async () => {
    routes["GET /v1/me/journal/summary"] = () => ({ body: { summary } });
    routes["GET /v1/me/journal/accounts"] = () => ({ body: { accounts: [] } });
    renderAt("/journal");
    expect(await screen.findByText("2.50")).toBeTruthy();
    expect(screen.getByRole("img", { name: /Balance from 1,000.00 to 1,030.00 over 2 closed trades/ })).toBeTruthy();
    expect(screen.getByRole("region", { name: "By setup" })).toBeTruthy();
    expect(screen.getByText("▼ −£20.00", { selector: "td span" })).toBeTruthy();
  });

  it("changes only the notes of a synced trade, and shows its screenshot as a data URL", async () => {
    routes["GET /v1/me/journal/41"] = () => ({ body: { entry } });
    routes["GET /v1/me/journal/images/7"] = () => ({ bytes: new Uint8Array([137, 80, 78, 71]), type: "image/png" });
    routes["PATCH /v1/me/journal/41"] = () => ({ body: { entry: { ...entry, notes: "Chased it." } } });
    renderAt("/journal/41");
    const notes = await screen.findByLabelText("Notes");
    const img = (await screen.findByAltText(/Screenshot added/)) as HTMLImageElement;
    expect(img.src).toBe("data:image/png;base64,iVBORw==");
    expect(sent("GET", "/v1/me/journal/images/7")[0]?.url.pathname).toBe("/v1/me/journal/images/7");
    expect(screen.queryByRole("button", { name: "Delete…" })).toBeNull();
    fireEvent.change(notes, { target: { value: "Chased it." } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Saved.")).toBeTruthy();
    const body = sent("PATCH", "/v1/me/journal/41")[0]?.body as Record<string, unknown>;
    expect(body.notes).toBe("Chased it.");
    expect(Object.keys(body).sort()).toEqual(["emotions", "mindset_after", "mindset_before", "notes", "result", "setup", "tags"]);
  });

  it("sends a manual trade's numbers too, and offers Delete", async () => {
    const manual = { ...entry, source: "manual", images: [] };
    routes["GET /v1/me/journal/41"] = () => ({ body: { entry: manual } });
    routes["PATCH /v1/me/journal/41"] = () => ({ body: { entry: manual } });
    renderAt("/journal/41");
    fireEvent.change(await screen.findByLabelText("Profit or loss"), { target: { value: "-5" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved.");
    const body = sent("PATCH", "/v1/me/journal/41")[0]?.body as Record<string, unknown>;
    expect(body.profit).toBe(-5);
    expect(body.take_profit).toBeNull();
    expect(screen.getByRole("button", { name: "Delete…" })).toBeTruthy();
  });

  it("sets an account's starting balance", async () => {
    routes["GET /v1/me/journal/accounts"] = () => ({ body: { accounts: [] } });
    routes["GET /v1/me/journal/shares"] = () => ({ body: { shared_with: [], shared_to_me: [] } });
    routes["GET /v1/traders"] = () => ({ body: { traders: [] } });
    routes["GET /v1/providers"] = () => ({ body: { providers: [] } });
    routes["PUT /v1/me/journal/accounts/5001"] = () => ({ body: { account: {} } });
    renderAt("/journal/settings");
    fireEvent.change(await screen.findByLabelText("MT5 account number"), { target: { value: "5001" } });
    fireEvent.change(screen.getByLabelText("Starting balance"), { target: { value: "1000" } });
    fireEvent.click(screen.getByRole("button", { name: "Set a starting balance" }));
    expect(await screen.findByText(/Starting balance for #5001 saved/)).toBeTruthy();
    expect(sent("PUT", "/v1/me/journal/accounts/5001")[0]?.body).toEqual({ starting_balance: 1000, currency: "GBP" });
    expect(screen.getByText("Nobody can read your journal. It is private to you.")).toBeTruthy();
  });
});

describe("live calls", () => {
  it("counts down by the hub's clock and turns alerts on", async () => {
    routes["GET /v1/me"] = me({ ...ALL_OFF, live_calls: true });
    // The hub's clock is two hours ahead of this device; the call starts an hour after the hub's now.
    const hubNow = Date.now() + 2 * 3_600_000;
    const session = {
      id: 3, title: "Gold weekly", description: "", educator: { id: 7, name: "Omega" }, starts_ms: hubNow + 3_600_000, duration_min: 60,
      ends_ms: hubNow + 7_200_000, members_only: false, status: "scheduled", entitled: true, join_url: null, recording_url: null, updated_ms: 1,
    };
    routes["GET /v1/live-calls/next"] = () => ({ body: { session, alerts: false, now_ms: hubNow } });
    routes["PUT /v1/me/live-alerts"] = () => ({ body: { on: true, leads_min: [1440, 15] } });
    renderAt("/");
    expect(await screen.findByText(/^Starts in 0(0:59:5\d|1:00:00)$/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Alerts off/ }));
    expect(await screen.findByRole("button", { name: /Alerts on/ })).toBeTruthy();
    expect(sent("PUT", "/v1/me/live-alerts")[0]?.body).toEqual({ on: true });
  });
});

describe("events", () => {
  beforeEach(() => {
    routes["GET /v1/me"] = me({ ...ALL_OFF, hubs_and_events: true });
  });

  it("says plainly when an event is full", async () => {
    routes["GET /v1/events/9"] = () => ({ body: { event } });
    routes["PUT /v1/events/9/rsvp"] = () => ({ status: 403, body: { error: "this event is full" } });
    renderAt("/events/9");
    fireEvent.click(await screen.findByRole("button", { name: "Book a place · 28 left" }));
    expect(await screen.findByText("This event is full. Every place has been taken.")).toBeTruthy();
  });

  it("says when an event is for members only", async () => {
    routes["GET /v1/events/9"] = () => ({ body: { event } });
    routes["PUT /v1/events/9/rsvp"] = () => ({ status: 403, body: { error: "this event is for members only" } });
    renderAt("/events/9");
    fireEvent.click(await screen.findByRole("button", { name: "Book a place · 28 left" }));
    expect(await screen.findByText(/^This event is for members only\./)).toBeTruthy();
  });

  it("reads the event again after cancelling a booking on an older hub", async () => {
    let going = true;
    routes["GET /v1/events/9"] = () => ({ body: { event: { ...event, rsvp: going, going: going ? 13 : 12, spots_left: going ? 27 : 28 } } });
    routes["DELETE /v1/events/9/rsvp"] = () => {
      going = false;
      return { body: { rsvp: false } };
    };
    renderAt("/events/9");
    fireEvent.click(await screen.findByRole("button", { name: "Cancel my booking" }));
    fireEvent.click(within(await screen.findByRole("group", { name: "Cancel my booking?" })).getByRole("button", { name: "Cancel my booking" }));
    expect(await screen.findByRole("button", { name: "Book a place · 28 left" })).toBeTruthy();
    expect(screen.getByText("12 going · 28 places left")).toBeTruthy();
    expect(sent("GET", "/v1/events/9")).toHaveLength(2);
  });

  it("joins the waiting list of a full event and says where they stand", async () => {
    const full = { ...event, going: 40, spots_left: 0, waiting: 2 };
    routes["GET /v1/events/9"] = () => ({ body: { event: full } });
    routes["PUT /v1/events/9/rsvp"] = () => ({ body: { event: { ...full, waiting: 3, my_booking: "waiting", waiting_position: 3 } } });
    renderAt("/events/9");
    fireEvent.click(await screen.findByRole("button", { name: "Join the waiting list · position 3" }));
    expect(await screen.findByRole("button", { name: "Leave the waiting list" })).toBeTruthy();
    expect(screen.getByText(/^You are number 3 on the waiting list\./)).toBeTruthy();
    expect(sent("PUT", "/v1/events/9/rsvp")[0]!.url.search).toBe("?waitlist=true");
  });

  it("shows the join link only once booked, and offers the event as a calendar file", async () => {
    const online = { ...event, kind: "online", hub: null, location: "", capacity: null, spots_left: null };
    routes["GET /v1/events/9"] = () => ({ body: { event: online } });
    routes["PUT /v1/events/9/rsvp"] = () => ({ body: { event: { ...online, rsvp: true, my_booking: "booked", join_url: "https://zoom.us/j/9" } } });
    routes["GET /v1/events/9/ics"] = () => ({ body: "BEGIN:VCALENDAR" });
    const created = vi.fn(() => "blob:ics");
    const kept = { createObjectURL: URL.createObjectURL, revokeObjectURL: URL.revokeObjectURL };
    Object.assign(URL, { createObjectURL: created, revokeObjectURL: vi.fn() });
    onTestFinished(() => void Object.assign(URL, kept));
    renderAt("/events/9");
    expect(screen.queryByRole("link", { name: "Join online" })).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: "I'm coming" }));
    expect((await screen.findByRole("link", { name: "Join online" })).getAttribute("href")).toBe("https://zoom.us/j/9");
    fireEvent.click(screen.getByRole("button", { name: "Add to my calendar" }));
    await waitFor(() => expect(sent("GET", "/v1/events/9/ics")).toHaveLength(1));
    await waitFor(() => expect(created).toHaveBeenCalled());
  });

  it("shows a locked event's lock and no booking", async () => {
    routes["GET /v1/events/9"] = () => ({ body: { event: { ...event, members_only: true, locked: true, location: "" } } });
    renderAt("/events/9");
    expect(await screen.findByText(/^Members only\./)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Book a place/ })).toBeNull();
    expect(screen.getByText("Manchester", { selector: "dd" })).toBeTruthy();
  });

  it("lays the month out as a calendar and lists a picked day's events", async () => {
    const today = new Date();
    const starts = new Date(today.getFullYear(), today.getMonth(), 15, 18).getTime();
    routes["GET /v1/events"] = () => ({ body: { events: [{ ...event, starts_ms: starts, ends_ms: starts + 7_200_000, my_booking: "booked", rsvp: true }], member: true } });
    routes["GET /v1/hubs"] = () => ({ body: { hubs: [], member: true } });
    routes["GET /v1/me/calendar-feed"] = () => ({ body: { active: false, created_ms: null } });
    renderAt("/events");
    const day = await screen.findByRole("button", { name: /\b15\b.*: 1 event$/ });
    fireEvent.click(day);
    expect(await screen.findByRole("link", { name: "UK tour: Manchester" })).toBeTruthy();
    const q = sent("GET", "/v1/events")[0]!.url.searchParams;
    expect(Number(q.get("to_ms"))).toBeGreaterThan(Number(q.get("from_ms")));
    fireEvent.click(screen.getByRole("button", { name: "Online" }));
    expect(await screen.findByText(/^No online events in this time\./)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "List" }));
    await waitFor(() => expect(sent("GET", "/v1/events").length).toBeGreaterThanOrEqual(2));
  });

  it("makes a private calendar link to subscribe to", async () => {
    let active = false;
    routes["GET /v1/events"] = () => ({ body: { events: [], member: true } });
    routes["GET /v1/hubs"] = () => ({ body: { hubs: [], member: true } });
    routes["GET /v1/me/calendar-feed"] = () => ({ body: { active, created_ms: active ? 1 : null } });
    routes["POST /v1/me/calendar-feed"] = () => {
      active = true;
      return { body: { active: true, created_ms: 1, path: "/v1/calendar/secret123.ics" } };
    };
    renderAt("/events");
    expect(await screen.findByText(/^Nothing is scheduled in this time\./)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Make my calendar link" }));
    const sub = await screen.findByRole("link", { name: "Subscribe on this device" });
    expect(sub.getAttribute("href")).toMatch(/^webcal:\/\/[^/]+\/v1\/calendar\/secret123\.ics$/);
    expect(await screen.findByRole("button", { name: "Turn off my calendar link" })).toBeTruthy();
  });
});

describe("traders", () => {
  it("follows a trader from their profile", async () => {
    routes["GET /v1/me"] = me({ ...ALL_OFF, trader_profiles: true });
    const trader = {
      id: 7, name: "Omega", headline: "Gold scalper", specialities: ["XAU", "EMA"], avatar_url: null, followers: 31, following: false,
      bio: "Ten years on gold.", learning_notes: "", updated_ms: 1,
      path: [{ kind: "course", title: "Foundations", url: "", course_id: "", note: "" }, { kind: "link", title: "My notes", url: "https://example.com", course_id: "", note: "" }],
    };
    routes["GET /v1/traders/7"] = () => ({ body: { trader } });
    routes["PUT /v1/follows/7"] = () => ({ body: {} });
    renderAt("/traders/7");
    expect(await screen.findByText("Ten years on gold.")).toBeTruthy();
    expect(screen.getByRole("link", { name: "My notes" }).getAttribute("href")).toBe("https://example.com");
    fireEvent.click(screen.getByRole("button", { name: "Follow" }));
    expect(await screen.findByRole("button", { name: "✓ Following" })).toBeTruthy();
    expect(screen.getByText("32 followers")).toBeTruthy();
    expect(sent("PUT", "/v1/follows/7")).toHaveLength(1);
  });
});
