import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { Hub } from "../api/hub";
import { intentKey, settleIntent } from "../trading/intent";
import { TradingPage } from "./trading";

const { app } = vi.hoisted(() => ({ app: vi.fn() }));
vi.mock("../app/context", () => ({ useApp: app }));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  settleIntent(intentKey("brand", 7, 12));
});

it("sends an order with no stop or target when the trader leaves them empty", async () => {
  const hub = new Hub("brand");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
  vi.spyOn(hub, "accounts").mockResolvedValue([{ id: 12, login: 17, server: "Demo-A", broker: "", mode: "demo", created_ms: 0 }]);
  app.mockReturnValue({ hub, user: { id: 7 } });
  const state = () => ({
    login: 17, server: "Demo-A", account_mode: "demo", currency: "USD", balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [], orders: [],
    quotes: { XAUUSD: { symbol: "XAUUSD", time_ms: Date.now(), bid: 2499, ask: 2500 } },
    specs: { XAUUSD: { digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, point: 0.01 } },
    engine: { armed: true, transport_up: true, lease_mine: true, find_only: false, uncertain: [] },
  });
  const fetch = vi.fn(async (path: string, _options?: RequestInit) => {
    if (path.endsWith("/events")) return new Response(new ReadableStream({ start: (c) => c.enqueue(new TextEncoder().encode("event: snapshot\ndata: {}\n\n")) }), { status: 200 });
    const body = path.endsWith("/status") ? { connected: true, account_id: 12, transport: "native" } : path.endsWith("/state") ? state() : { ok: true };
    return new Response(JSON.stringify(body), { status: 200 });
  });
  vi.stubGlobal("fetch", fetch);
  render(<TradingPage initialTab="New order" />);
  const review = await screen.findByRole("button", { name: "Review order" }, { timeout: 10000 });
  await waitFor(() => expect(review.hasAttribute("disabled")).toBe(false), { timeout: 10000 });

  // Sizing by risk has nothing to measure without a stop, and says so.
  fireEvent.change(screen.getByLabelText("Sizing mode"), { target: { value: "percent" } });
  expect(screen.getByText("Add a stop to size by risk, or choose fixed lots.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Sizing mode"), { target: { value: "lots" } });

  fireEvent.click(review);
  expect(await screen.findByText(/no stop, no target/)).toBeTruthy();
  const sent = () => fetch.mock.calls.filter(([path]) => /\/(one-click|mutate)$/.test(path));
  expect(sent()).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Confirm / check same order" }));
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(sent()[0]![0]).toMatch(/one-click$/);
  expect(JSON.parse(String(sent()[0]![1]?.body)).command).toMatchObject({ type: "market", side: "buy", volume: 0.01, sl: 0, tp: 0 });
}, 30000);
