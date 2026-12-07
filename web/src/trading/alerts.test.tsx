import { StrictMode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Hub } from "../api/hub";
import { Trading, stateDecoder } from "../api/trading";
import { PriceAlerts, draftFromForm, emptyForm, formOf } from "./alerts";
import { alertDecoder, canonicalSymbol, describe, draftAt, draftOf, moved, sameMarket, statusWords, type Alert } from "./alert-rules";
import { alertNear, priceAtY } from "./chart-alerts";

afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });
const state = stateDecoder({ login: 42, server: "Demo", currency: "USD", balance: 10000, equity: 10000,
  timestamp_ms: 1, positions: [], orders: [], specs: { XAUUSD: { digits: 2, tick_size: .01, tick_value: 1, volume_min: .01, volume_step: .01, volume_max: 100, point: .01 } },
  quotes: { XAUUSD: { symbol: "XAUUSD", bid: 2000, ask: 2000.2, time_ms: 1 } },
}, "state");
const alert: Alert = { id: "gold-alert", symbol: "XAUUSD", trigger: { type: "cross", level: 2001, direction: "up" }, side: "ask",
  repeat: "every", cooldown_ms: 300_000, expires_ms: null, note: "Review breakout", sound: "chime", paused: false,
  version: 1, created_ms: 1, updated_ms: 1, status: "watching", fired_count: 0, last_fired_ms: null };

function hubFetch() {
  let rows: Alert[] = [];
  const calls: { method: string; url: string; body: unknown }[] = [];
  const fetch = vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
    const method = init?.method ?? "GET";
    const body = init?.body ? JSON.parse(String(init.body)) : undefined;
    calls.push({ method, url: String(url), body });
    if (method === "POST") { const saved = { ...alert, ...body, id: alert.id, version: 1 }; rows = [saved]; return new Response(JSON.stringify({ alert: saved }), { status: 201 }); }
    if (method === "PUT") { const saved = { ...rows[0], ...body, version: rows[0]!.version + 1, status: body.paused ? "paused" : "watching" }; rows = [saved]; return new Response(JSON.stringify({ alert: saved })); }
    if (method === "DELETE") { rows = []; return new Response(JSON.stringify({ deleted: alert.id })); }
    return new Response(JSON.stringify({ alerts: rows, orderflow: false }));
  });
  vi.stubGlobal("fetch", fetch);
  return calls;
}

it("adds, pauses and removes a member alert at the hub, and says who watches when the phone is off", async () => {
  const hub = new Hub("test");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("test-token");
  const calls = hubFetch();
  const report = vi.fn();
  render(<StrictMode><PriceAlerts api={new Trading(hub)} state={state} report={report} brandName="TMT" /></StrictMode>);
  await screen.findByText(/No price alerts yet/);
  expect(screen.getByText(/If your phone is off, TMT's server watches your alerts with its own prices/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Condition"), { target: { value: "cross" } });
  fireEvent.change(screen.getByLabelText("Price level"), { target: { value: "2001" } });
  fireEvent.change(screen.getByLabelText("Direction"), { target: { value: "up" } });
  fireEvent.click(screen.getByLabelText("Every time"));
  fireEvent.change(screen.getByLabelText("Pause between alerts (minutes)"), { target: { value: "5" } });
  fireEvent.change(screen.getByLabelText("Note"), { target: { value: "Review breakout" } });
  fireEvent.click(screen.getByRole("button", { name: "More options" }));
  fireEvent.change(screen.getByLabelText("Quote"), { target: { value: "ask" } });
  fireEvent.change(screen.getByLabelText("Sound"), { target: { value: "chime" } });
  fireEvent.click(screen.getByRole("button", { name: "Add alert" }));
  await screen.findByRole("button", { name: "Pause alert" });
  const posted = calls.find(c => c.method === "POST")!;
  expect(posted.url).toContain("/v1/me/alerts");
  expect(posted.body).toEqual({ symbol: "XAUUSD", trigger: { type: "cross", level: 2001, direction: "up" }, side: "ask",
    repeat: "every", cooldown_ms: 300_000, expires_ms: null, note: "Review breakout", sound: "chime", paused: false });
  expect(screen.getByText("Gold crosses up 2,001.00")).toBeTruthy();
  await waitFor(() => expect(screen.getByRole("button", { name: "Pause alert" }).hasAttribute("disabled")).toBe(false));
  fireEvent.click(screen.getByRole("button", { name: "Pause alert" }));
  await screen.findByRole("button", { name: "Resume alert" });
  await waitFor(() => expect(screen.getByRole("button", { name: "Remove XAUUSD alert" }).hasAttribute("disabled")).toBe(false));
  expect(calls.find(c => c.method === "PUT")!.body).toMatchObject({ paused: true, trigger: { level: 2001 } });
  fireEvent.click(screen.getByRole("button", { name: "Remove XAUUSD alert" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: /Remove XAUUSD/ })).toBeNull());
  expect(report).not.toHaveBeenCalled();
}, 20_000);

it("edits an alert in the same form and saves it as Save alert", async () => {
  const hub = new Hub("test");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("test-token");
  const calls = hubFetch();
  render(<PriceAlerts api={new Trading(hub)} state={state} report={vi.fn()} />);
  fireEvent.change(await screen.findByLabelText("Price level"), { target: { value: "2001" } });
  fireEvent.click(screen.getByRole("button", { name: "Add alert" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "Edit XAUUSD alert" }).hasAttribute("disabled")).toBe(false));
  fireEvent.click(screen.getByRole("button", { name: "Edit XAUUSD alert" }));
  fireEvent.change(screen.getByLabelText("Price level"), { target: { value: "2005" } });
  fireEvent.click(screen.getByRole("button", { name: "Save alert" }));
  await waitFor(() => expect(calls.some(c => c.method === "PUT")).toBe(true));
  expect(calls.find(c => c.method === "PUT")!.body).toMatchObject({ trigger: { type: "cross", level: 2005 } });
}, 20_000);

it("turns a form into the shared rule and refuses what no watcher can check", () => {
  expect(draftFromForm({ ...emptyForm("XAUUSD"), level: "" })).toBe("Enter the price to watch.");
  expect(draftFromForm({ ...emptyForm("XAUUSD"), kind: "pct_move", pct: "150" })).toMatch(/between 0 and 100/);
  expect(draftFromForm({ ...emptyForm("XAUUSD"), kind: "orderflow" })).toMatch(/Bitcoin for now/);
  expect(draftFromForm({ ...emptyForm("BTCUSD"), kind: "orderflow", event: "sweep" })).toMatchObject({ trigger: { type: "orderflow", event: "sweep" } });
  const pct = draftFromForm({ ...emptyForm("XAUUSD"), kind: "pct_move", pct: "1.5", windowMs: 900_000, direction: "down" });
  expect(pct).toMatchObject({ trigger: { type: "pct_move", pct: 1.5, window_ms: 900_000, direction: "down" }, repeat: "once" });
  expect(draftFromForm(formOf(alert))).toMatchObject({ trigger: alert.trigger, cooldown_ms: 300_000, sound: "chime", side: "ask" });
});

it("describes alerts in the apps' words and moves only price levels", () => {
  expect(describe(alert)).toBe("Gold crosses up 2001");
  expect(describe({ symbol: "BTCUSD", trigger: { type: "pct_move", pct: 2, window_ms: 3_600_000, direction: "either" } })).toBe("Bitcoin moves 2% within 1 hour");
  expect(describe({ symbol: "BTCUSD", trigger: { type: "orderflow", event: "iceberg", min_qty: null } })).toBe("Bitcoin: an iceberg in the order flow");
  expect(moved(alert, 2010).trigger).toEqual({ type: "cross", level: 2010, direction: "up" });
  expect(draftAt("XAUUSD", 1999.5).trigger).toEqual({ type: "cross", level: 1999.5, direction: "either" });
});

it("shows order-flow alerts paused by a stopped feed in the hub's words, and never sends that back", () => {
  const flow = alertDecoder({ ...alert, symbol: "BTCUSD", trigger: { type: "orderflow", event: "sweep", min_qty: null },
    flow_paused: true, flow_note: "Paused: no live order flow" }, "alert");
  expect(statusWords(flow)).toBe("○ Paused: no live order flow");
  expect(statusWords(alertDecoder(alert, "alert"))).toBe("● Watching");
  expect(statusWords({ ...flow, status: "paused" })).toBe("○ Paused");
  const draft = draftOf(flow) as Record<string, unknown>;
  expect(draft.flow_paused).toBeUndefined();
  expect(draft.flow_note).toBeUndefined();
});

it("rejects malformed hub replies", () => {
  expect(() => alertDecoder({ ...alert, trigger: { type: "near", level: 1 } }, "alert")).toThrow();
  expect(() => alertDecoder({ ...alert, side: "last" }, "alert")).toThrow();
  expect(() => alertDecoder({ ...alert, trigger: { type: "above", level: Infinity } }, "alert")).toThrow();
  expect(() => alertDecoder({ ...alert, status: "sleeping" }, "alert")).toThrow();
});

it("matches one market across broker spellings, as gd-core does", () => {
  expect(canonicalSymbol("xauusd.m")).toBe("XAUUSD");
  expect(sameMarket("XAUUSDm", "XAUUSD")).toBe(true);
  expect(sameMarket("BTCUSD", "XAUUSD")).toBe(false);
});

it("maps chart heights to prices and grabs the nearest alert line", () => {
  const high = 2100, range = 200;
  const y = (p: number) => 20 + ((high - p) / range) * 300;
  expect(priceAtY(y(2001), high, range)).toBeCloseTo(2001, 8);
  const other: Alert = { ...alert, id: "b", trigger: { type: "above", level: 2003 } };
  expect(alertNear([alert, other], y(2001) + 2, y)?.id).toBe("gold-alert");
  expect(alertNear([alert, other], y(2050), y)).toBeNull();
});
