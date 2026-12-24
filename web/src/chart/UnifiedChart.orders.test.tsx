import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { CandleBar } from "./chart-math";
import type { ChartOrders } from "./OrderOnChart";
import { UnifiedChart } from "./UnifiedChart";

const bars: CandleBar[] = Array.from({ length: 120 }, (_, i) => ({ time: 1_700_000_100 + i * 900, open: 2000 + i, high: 2003 + i, low: 1998 + i, close: 2001 + i }));
const quote = { bid: 2120, ask: 2120.4 };

beforeEach(() => {
  const ctx = new Proxy({ measureText: (t: string) => ({ width: t.length * 6 }) } as Record<string | symbol, unknown>, { get: (t, k) => (k in t ? t[k] : () => {}), set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => ctx as unknown as CanvasRenderingContext2D);
  HTMLElement.prototype.setPointerCapture = () => {};
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); window.localStorage.clear(); });

function chart(over: Partial<ChartOrders> = {}, shared = {}) {
  const orders: ChartOrders = {
    terms: { digits: 2, tickSize: 0.01, tickValue: 1, volumeMin: 0.01, volumeStep: 0.01, volumeMax: 50 },
    quote, stopRule: null, currency: "GBP", account: "Account 7, real money", blocked: null, waiting: null,
    send: vi.fn(async () => ({ state: "placed" as const, words: "ok" })), check: vi.fn(async () => ({ state: "placed" as const, words: "ok" })), ...over,
  };
  const ui = (o: ChartOrders) => <UnifiedChart bars={bars} symbol="XAUUSD" timeframe="M15" dark digits={2} liveQuote={{ bid: 1, ask: 2 }} orders={o} shared={shared} />;
  const { rerender } = render(ui(orders));
  return Object.assign(orders, { tick: (q: ChartOrders["quote"]) => rerender(ui({ ...orders, quote: q })) });
}
const side = (s: string) => screen.getByRole("button", { name: new RegExp(`^[▲▼] ${s}`) });
const card = () => screen.queryByRole("form", { name: "Confirm order" });
const dragOut = (el: Element, y: number, end = "pointerUp" as "pointerUp" | "pointerCancel") => {
  fireEvent.pointerDown(el, { clientX: 100, clientY: 600, pointerId: 1 });
  fireEvent.pointerMove(el, { clientX: 100, clientY: y + 30, pointerId: 1 });
  fireEvent.pointerMove(el, { clientX: 100, clientY: y, pointerId: 1 });
  fireEvent[end](el, { clientX: 100, clientY: y, pointerId: 1 });
};

describe("placing orders on the web chart", () => {
  it("asks before it sends, and says the account and the money", async () => {
    const orders = chart();
    fireEvent.click(side("Buy"));
    expect(orders.send).not.toHaveBeenCalled();
    expect(card()!.textContent).toContain("Account 7, real money");
    expect(card()!.textContent).toContain("No stop set");
    fireEvent.click(screen.getByRole("button", { name: "▲ Place buy" }));
    await waitFor(() => expect(card()).toBeNull());
    expect(orders.send).toHaveBeenCalledTimes(1);
    expect(vi.mocked(orders.send).mock.calls[0]![0]).toMatchObject({ type: "market", side: "buy", symbol: "XAUUSD", volume: 0.01, sl: 0, tp: 0 });
  });

  it("sets a price by dragging Buy onto the chart, and still asks", () => {
    const orders = chart();
    const buy = side("Buy");
    dragOut(buy, 300);
    fireEvent.click(buy);
    expect(card()!.textContent).toMatch(/Buy (limit|stop)/);
    expect(orders.send).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(card()).toBeNull();
  });

  it("drops the order when the drag ends off the chart or is interrupted", () => {
    chart();
    dragOut(side("Sell"), 5000);
    expect(card()).toBeNull();
    dragOut(side("Sell"), 300, "pointerCancel");
    expect(card()).toBeNull();
  });

  it("will not send a stop on the wrong side, and keeps a refused order to change", async () => {
    const orders = chart({ send: vi.fn(async () => ({ state: "refused" as const, words: "Refused: non-negotiable: too much risk" })) });
    fireEvent.click(side("Buy"));
    fireEvent.click(screen.getByRole("button", { name: "+ Stop" }));
    expect(card()!.textContent).toMatch(/At the stop: −\d/);
    const stop = screen.getByLabelText("Stop");
    const good = (stop as HTMLInputElement).value;
    fireEvent.change(stop, { target: { value: "9999" } });
    expect(screen.getByRole("alert").textContent).toBe("The stop must be below the entry.");
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "▲ Place buy" }).disabled).toBe(true);
    fireEvent.change(stop, { target: { value: "" } });
    expect(screen.getByRole("alert").textContent).toBe("Enter the stop, or remove it.");
    fireEvent.change(stop, { target: { value: good } });
    fireEvent.submit(card()!);
    expect((await screen.findByRole("alert")).textContent).toContain("too much risk");
    expect(orders.send).toHaveBeenCalledTimes(1);
    expect(card()).not.toBeNull();
  });

  it("starts with a stop only when the trader's rule asks for one", () => {
    chart({ stopRule: "Every trade carries a stop" });
    fireEvent.click(side("Buy"));
    expect(screen.getByLabelText("Stop")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Remove stop" }));
    expect(screen.getByRole("alert").textContent).toContain("Your rule: Every trade carries a stop");
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "▲ Place buy" }).disabled).toBe(true);
  });

  it("asks before 1-click is on, then sends taps and drops at once", () => {
    const orders = chart();
    const one = () => screen.getByRole("button", { name: /^1-click/ });
    fireEvent.click(one());
    expect(screen.getByRole("alertdialog").textContent).toContain("Account 7, real money");
    fireEvent.click(screen.getByRole("button", { name: "Keep asking me" }));
    fireEvent.click(side("Buy"));
    expect(orders.send).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    fireEvent.click(one());
    fireEvent.click(screen.getByRole("button", { name: "Turn on 1-click" }));
    expect(one().getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(side("Sell"));
    expect(orders.send).toHaveBeenCalledTimes(1);
    const buy = side("Buy");
    dragOut(buy, 300);
    fireEvent.click(buy);
    expect(orders.send).toHaveBeenCalledTimes(2);
    expect(vi.mocked(orders.send).mock.calls[1]![0]).toMatchObject({ type: "pending", sl: 0 });
    dragOut(side("Buy"), 5000);
    expect(orders.send).toHaveBeenCalledTimes(2);
    expect(card()).toBeNull();
  });

  it("keeps 1-click to the account it was turned on for, and stops for a rule", () => {
    window.localStorage.setItem("uc.one_click_account", "Account 8, practice money");
    let orders = chart();
    fireEvent.click(side("Buy"));
    expect(orders.send).not.toHaveBeenCalled();
    cleanup();
    window.localStorage.setItem("uc.one_click_account", "Account 7, real money");
    orders = chart({ stopRule: "Every trade carries a stop" });
    fireEvent.click(side("Buy"));
    expect(orders.send).not.toHaveBeenCalled();
    expect(card()).not.toBeNull();
  });

  it("stops, and says so, when the price passes the entry while the card is open", () => {
    const orders = chart();
    dragOut(side("Buy"), 300);
    const kind = /Buy (limit|stop)/.exec(card()!.textContent!)![1];
    orders.tick(kind === "limit" ? { bid: 1, ask: 1.4 } : { bid: 9000, ask: 9000.4 });
    expect(card()!.textContent).toContain(`Buy ${kind}`);
    expect(screen.getByRole("alert").textContent).toMatch(/passed your entry/);
    fireEvent.submit(card()!);
    expect(orders.send).not.toHaveBeenCalled();
  });

  it("waits for the broker's own price, whatever another feed says", () => {
    chart({ quote: null });
    expect((side("Buy") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Waiting for a live price.")).toBeTruthy();
  });

  it("offers no new order while one has no answer, only to check that one", () => {
    const orders = chart({ waiting: "buy, 0.1 lots, XAUUSD." });
    expect((side("Buy") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Check again" }));
    expect(orders.check).toHaveBeenCalledTimes(1);
  });

  it("says why when trading is off, and can be hidden", () => {
    chart({ blocked: "Trading is off for this account. Turn it on in Trade." });
    expect((side("Sell") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(/Trading is off/)).toBeTruthy();
    cleanup();
    chart({}, { chart_trade_bar: "hidden" });
    expect(screen.queryByRole("group", { name: "Buy and sell" })).toBeNull();
  });
});
