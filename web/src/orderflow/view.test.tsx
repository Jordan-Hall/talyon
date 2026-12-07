import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fixtureFrames, fixtureLines } from "./fixture";
import { OrderflowFeed } from "./feed";
import type { Message } from "./frames";
import { filterTape, Ladder, Tape } from "./panels";
import { DEFAULT_SETTINGS } from "./settings";
import { OrderflowStore } from "./store";
import type { StreamSink, Subscription } from "./stream";
import { decodeMessage } from "./frames";

afterEach(cleanup);

/** Role queries walk the whole table and are slow in jsdom; labels are enough here. */
const buttons = (prefix: string) => [...document.querySelectorAll<HTMLButtonElement>("button[aria-label]")].filter((b) => b.getAttribute("aria-label")!.startsWith(prefix));

function loaded() {
  const store = new OrderflowStore();
  for (const f of fixtureFrames()) store.push(f);
  return { store, meta: store.meta! };
}

describe("depth ladder", () => {
  it("opens a limit order at the broker price through the order ticket", { timeout: 20_000 }, () => {
    const { store, meta } = loaded();
    const send = vi.fn();
    const best = store.dom!.bb;
    render(
      <Ladder
        store={store} meta={meta} offset={-12.4} decimals={2} settings={DEFAULT_SETTINGS}
        gate={{ connected: true, aligned: true, quoteAgeMs: 100, venuesLive: true, replaying: false }}
        order={{ account: "4411203 on Demo", symbol: "BTCUSD", spec: { tick_size: 0.01, digits: 2 }, quote: { bid: best / 100 - 12.4, ask: best / 100 - 11.4 }, send }}
      />,
    );
    expect(screen.getByText(/Trading here uses your MT5 account 4411203 on Demo/)).toBeTruthy();
    const buys = buttons("Buy limit at");
    // The lowest bid row is well below the ask.
    fireEvent.click(buys.at(-1)!);
    expect(send).toHaveBeenCalledOnce();
    expect(send.mock.calls[0]![0]).toMatchObject({ symbol: "BTCUSD", kind: "buy_limit" });
    // A sell limit below the bid is refused in words.
    fireEvent.click(buttons("Sell limit at").at(-1)!);
    expect(send).toHaveBeenCalledOnce();
    expect(screen.getByRole("alert").textContent).toMatch(/must be above the bid/);
  });

  it("says why it cannot trade and disables the prices", () => {
    const { store, meta } = loaded();
    render(
      <Ladder store={store} meta={meta} offset={0} decimals={0} settings={DEFAULT_SETTINGS}
        gate={{ connected: true, aligned: false, quoteAgeMs: 100, venuesLive: true, replaying: false }}
        order={{ account: "1", symbol: "BTCUSD", spec: { tick_size: 0.01, digits: 2 }, quote: { bid: 1, ask: 2 }, send: vi.fn() }} />,
    );
    expect(screen.getByText(/Still lining up/)).toBeTruthy();
    for (const b of document.querySelectorAll("button")) expect(b.disabled).toBe(true);
  });

  it("without an account it shows prices only", () => {
    const { store, meta } = loaded();
    render(<Ladder store={store} meta={meta} offset={0} decimals={0} settings={DEFAULT_SETTINGS} gate={{ connected: false, aligned: false, quoteAgeMs: null, venuesLive: true, replaying: false }} order={null} />);
    expect(screen.getByText(/Connect your MT5 account to place orders/)).toBeTruthy();
    expect(document.querySelectorAll("tbody tr").length).toBeGreaterThan(10);
  });
});

describe("smart tape", () => {
  it("filters by size, side and exchange and never names an exchange", () => {
    const { store, meta } = loaded();
    const all = filterTape(store.prints, meta, { tapeMin: 0, tapeSide: "all", tapeVenue: -1 });
    const buys = filterTape(store.prints, meta, { tapeMin: 0, tapeSide: "buy", tapeVenue: -1 });
    expect(buys.every((p) => p.side === 1)).toBe(true);
    expect(buys.length).toBeLessThan(all.length);
    expect(filterTape(store.prints, meta, { tapeMin: 1000, tapeSide: "all", tapeVenue: -1 })).toHaveLength(0);
    expect(filterTape(store.prints, meta, { tapeMin: 0, tapeSide: "all", tapeVenue: 2 }).every((p) => p.venue === 2)).toBe(true);
    render(<Tape store={store} meta={meta} offset={0} decimals={0} settings={{ ...DEFAULT_SETTINGS, tapeMin: 0 }} onSettings={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).toMatch(/Exchange 1/);
    expect(text).toMatch(/▲ Buy/);
  });
});

describe("feed", () => {
  it("fills the store from the stream, aligns to the chart and fetches history after a gap", async () => {
    let sink: StreamSink | null = null;
    const subs: Subscription[] = [];
    const call = vi.fn(async () => ({ frames: fixtureLines().filter((l) => (l as { k?: string }).k === "mark"), truncated: false })) as never;
    let now = 1_791_045_560_000;
    const feed = new OrderflowFeed(
      { token: async () => "t", call, now: () => now, open: (sub, k) => { subs.push(sub); sink = k; return { update: (s) => subs.push(s), stop: vi.fn() }; } },
      { sym: "BTCUSD", venues: [0, 1, 2], res: 1000 },
      () => ({ mid: 84_812.0, ageMs: 100 }),
    );
    const changed = vi.fn();
    feed.onChange(changed);
    feed.start();
    expect(subs[0]).toMatchObject({ sym: "BTCUSD", venues: [0, 1, 2], back_s: 3600 });
    for (const l of fixtureLines()) {
      now += 300;
      const m = decodeMessage(l) as Message;
      sink!.message(m);
    }
    expect(feed.store.heat).toHaveLength(new Set(fixtureFrames().filter((f) => f.k === "heat").map((f) => (f.k === "heat" ? f.t : 0))).size);
    expect(changed).toHaveBeenCalled();
    const off = feed.offset();
    expect(off).not.toBeNull();
    expect(Math.abs(off!)).toBeLessThan(50);
    sink!.message({ type: "frame", frame: { k: "gap", sym: "BTCUSD", dropped: 3 } });
    await vi.waitFor(() => expect(call).toHaveBeenCalledOnce());
    expect(String((call as unknown as { mock: { calls: unknown[][] } }).mock.calls[0]![0])).toMatch(/^\/v1\/orderflow\/history\?sym=BTCUSD&from=\d+&to=\d+&venues=0,1,2&kinds=heat,trades,bar,mark,tape&res=1000$/);
    feed.update({ sym: "BTCUSD", venues: [1], res: 1000 });
    expect(subs.at(-1)?.venues).toEqual([1]);
    expect(feed.store.heat).toHaveLength(0);
    sink!.message({ type: "orderflow_refused", sym: "BTCUSD", reason: "off" });
    expect(feed.refused).toBe("off");
  });
});
