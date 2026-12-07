// The whole order-flow view rendered once with the recorded frames arriving
// over SSE (the browser path). The chart canvas is stubbed (no canvas in jsdom) and
// the WASM module is one that predates order flow.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { fixtureLines } from "./fixture";

vi.mock("./OrderflowChart", () => ({ OrderflowChart: () => <div data-testid="chart" /> }));
vi.mock("../wasm/policy", () => ({ loadExecutionPolicy: async () => ({}) }));

import { OrderflowView } from "./OrderflowView";
import { resetTransportChoice } from "./stream";

afterEach(() => { cleanup(); vi.unstubAllGlobals(); resetTransportChoice(); });

it("renders status, ladder and every tab from live frames", { timeout: 30_000 }, async () => {
  const body = fixtureLines().map((l) => `event: orderflow
data: ${JSON.stringify(l)}

`).join("");
  const fetch = vi.fn(async (_url: string, _init?: RequestInit) => new Response(body, { headers: { "Content-Type": "text/event-stream" } }));
  vi.stubGlobal("fetch", fetch);
  const socket = vi.fn();
  vi.stubGlobal("WebSocket", socket);
  const hub = {
    session: { accessToken: async () => "t" },
    call: vi.fn(async () => ({ enabled: true, symbols: [{ sym: "BTCUSD", source: "Exchange data", pd: 2, qd: 8, lot: 10000, venues: [], res: [1000] }] })),
  };
  render(<OrderflowView hub={hub as never} userId={1} dark={true} />);
  await act(async () => { await new Promise((r) => setTimeout(r, 400)); });
  // Straight to SSE: a browser cannot put the bearer header on a socket.
  expect(socket).not.toHaveBeenCalled();
  expect(String(fetch.mock.calls[0]![0])).toMatch(/^\/v1\/stream\/sse\?orderflow=BTCUSD&venues=0,1,2&kinds=/);
  expect(screen.getByText("Exchange data")).toBeTruthy();
  expect(document.body.textContent).toMatch(/Exchange 1/);
  expect(document.querySelectorAll(".of-ladder-table tbody tr").length).toBeGreaterThan(5);
  expect(document.body.textContent).toMatch(/Connect your MT5 account to place orders/);
  for (const name of ["Profile", "Smart tape", "Replay", "Settings", "Footprint"]) {
    fireEvent.click(screen.getByRole("tab", { name: new RegExp(name) }));
    await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
  }
  fireEvent.click(screen.getByRole("tab", { name: /Footprint/ }));
  fireEvent.click(screen.getByRole("button", { name: /Imbalance/ }));
  await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
  expect(document.body.textContent).toMatch(/need the latest engine update/);
});
