import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { CandleBar } from "./chart-math";
import type { Extra } from "./liveChart";
import { UnifiedChart, type UnifiedChartProps } from "./UnifiedChart";

const bars: CandleBar[] = Array.from({ length: 120 }, (_, i) => ({
  time: 1_700_000_100 + i * 900, open: 2000, high: 2010, low: 1990, close: 2000, volume: 100,
}));
let words: string[] = [];
beforeEach(() => {
  words = [];
  const ctx = new Proxy({ measureText: (t: string) => ({ width: t.length * 6 }), fillText: (t: string) => words.push(t) } as Record<string | symbol, unknown>, {
    get: (t, k) => (k in t ? t[k] : () => {}),
    set: () => true,
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => ctx as unknown as CanvasRenderingContext2D);
  HTMLElement.prototype.setPointerCapture = () => {};
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.localStorage.clear();
});

function chart(shared: Extra = {}, props: Partial<UnifiedChartProps> = {}) {
  const onShared = vi.fn();
  const { container } = render(<UnifiedChart bars={bars} symbol="XAUUSD" timeframe="M15" dark digits={2} shared={shared} onShared={onShared} {...props} />);
  return {
    canvas: container.querySelector("canvas")!,
    saved: () => {
      vi.advanceTimersByTime(1000);
      return onShared.mock.calls.reduce<Extra>((s, [change]) => (change as (e: Extra) => Extra)(s), shared);
    },
  };
}
const press = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));
const rows = () => within(screen.getByRole("list", { name: "On the chart" })).getAllByRole("listitem").map((r) => r.textContent);
const own = (id: string, enabled = true) => ({ id, title: `Script ${id}`, source: "x", inputs: { Len: 9 }, enabled, overlay: true });

describe("what is on the chart, and its controls there", () => {
  it("lists every study and script, hides one, and takes one off", () => {
    vi.useFakeTimers();
    const { saved } = chart({ indicators: "ema:20,vwap:1", chart_levels: false, sub_charts: "rsi:14", volume_placement: "bottom" }, { pineScripts: [own("a")] });
    expect(rows()).toHaveLength(5);
    press("Hide EMA 20");
    press("Hide RSI 14");
    expect(screen.queryByRole("button", { name: /⠿ RSI$|^RSI$/ })).toBeNull();
    press("Remove VWAP");
    expect(saved()).toMatchObject({ indicators: "ema:20", sub_charts: "rsi:14", chart_hidden: ["ema20", "rsi"] });
    // Off and on again, it is drawn.
    press("Remove EMA 20");
    expect(saved().chart_hidden).toEqual(["rsi"]);
  });

  it("hides everything at once and saves the member's own scripts once", () => {
    vi.useFakeTimers();
    const onApplyPineScripts = vi.fn();
    const { saved } = chart({ indicators: "ema:20", chart_levels: false, volume_placement: "off" }, { pineScripts: [own("a"), own("b")], onApplyPineScripts });
    press("+ Add a script or study");
    press("Hide all");
    expect(onApplyPineScripts).toHaveBeenCalledTimes(1);
    expect(onApplyPineScripts.mock.calls[0]![0]).toMatchObject([{ id: "a", enabled: false }, { id: "b", enabled: false }]);
    expect(saved().chart_hidden).toEqual(["ema20"]);
  });

  it("changes a script's settings, and leaves one it cannot read as it was", () => {
    const onScriptInputs = vi.fn();
    chart({}, { pineScripts: [own("a")], scriptRuns: { a: { inputs: [{ name: "Len", kind: "int", value: 14 }] } }, onScriptInputs, onRemovePineScript: vi.fn() });
    press("Script a settings");
    const box = screen.getByLabelText<HTMLInputElement>("Len");
    expect(box.value).toBe("9");
    fireEvent.change(box, { target: { value: "abc" } });
    fireEvent.blur(box);
    expect(box.value).toBe("9");
    expect(onScriptInputs).not.toHaveBeenCalled();
    fireEvent.change(box, { target: { value: "21" } });
    fireEvent.blur(box);
    expect(onScriptInputs).toHaveBeenCalledWith("a", { Len: 21 });
  });

  it("says why a script is not drawn", () => {
    chart({}, { pineScripts: [own("a")], scriptRuns: { a: { inputs: [], problem: "line 3: unknown name" } } });
    expect(screen.getByText("▲ line 3: unknown name")).toBeTruthy();
  });

  it("adds a script from the marketplace, and says when it could not", async () => {
    const onAdd = vi.fn().mockRejectedValueOnce(new Error("start a trial first")).mockResolvedValue(undefined);
    const find = vi.fn().mockResolvedValue({ mine: [], market: [{ id: "hub-7", name: "Sessions", about: "Ana", on: false, action: "Install" }] });
    chart({}, { scripts: { find, onAdd, onRemove: vi.fn() } });
    press("+ Add a script or study");
    fireEvent.click(await screen.findByRole("button", { name: "Install Sessions" }));
    expect(await screen.findByText("Sessions: start a trial first")).toBeTruthy();
    press("Install Sessions");
    await waitFor(() => expect(onAdd).toHaveBeenCalledTimes(2));
  });

  it("turns each kind of line off and back to standard", () => {
    vi.useFakeTimers();
    const { saved } = chart({}, { liveTrades: [{ ticket: 5, isPending: false, side: "buy", volume: 0.1, entry: 2000, sl: 0, tp: 0, pnl: 1 }] });
    const drawn = () => words.some((w) => w.includes("0.1"));
    expect(drawn()).toBe(true);
    words = [];
    press("Layout");
    fireEvent.click(screen.getByRole("switch", { name: /^My trades and orders/ }));
    expect(drawn()).toBe(false);
    fireEvent.click(screen.getByRole("switch", { name: /^Grid/ }));
    fireEvent.click(screen.getByRole("switch", { name: /^Account beside the market/ }));
    expect(saved().chart_show).toEqual({ trades: false, grid: false, switches: false });
    press("Back to standard");
    expect(drawn()).toBe(true);
  });

  it("brings volume back the way it was", () => {
    vi.useFakeTimers();
    const { saved } = chart({ volume_placement: "left" });
    press("Layout");
    const volume = screen.getByRole("switch", { name: /^Volume/ });
    fireEvent.click(volume);
    expect(saved().volume_placement).toBe("off");
    fireEvent.click(volume);
    expect(saved().volume_placement).toBe("left");
  });

  it("moves an alert by its line, only when it was dragged", () => {
    const onMoveAlert = vi.fn();
    const { canvas } = chart({}, { alertLines: [{ id: "al", price: 2000, paused: false }], onMoveAlert });
    expect(words.some((w) => w.startsWith("Alert 2000.00"))).toBe(true);
    // The middle of the plot is the middle of the range.
    const y = 248;
    const drag = (by: number) => {
      fireEvent.pointerDown(canvas, { clientX: 200, clientY: y, pointerId: 1 });
      if (by) fireEvent.pointerMove(canvas, { clientX: 200, clientY: y + by, pointerId: 1 });
      fireEvent.pointerUp(canvas, { clientX: 200, clientY: y + by, pointerId: 1 });
    };
    drag(0);
    expect(onMoveAlert).not.toHaveBeenCalled();
    drag(60);
    expect(onMoveAlert).toHaveBeenCalledTimes(1);
    expect(onMoveAlert.mock.calls[0]![1]).toBeLessThan(2000);
  });

  it("places the picked order where it is pressed, and refuses the wrong side of the price", () => {
    const orders: NonNullable<UnifiedChartProps["orders"]> = {
      terms: { digits: 2, tickSize: 0.01, tickValue: 1, volumeMin: 0.01, volumeStep: 0.01, volumeMax: 10 },
      quote: { bid: 1999.9, ask: 2000.1 }, currency: "USD", stopRule: null, account: "Account 1, practice money", blocked: null, waiting: null,
      send: vi.fn(), check: vi.fn(),
    };
    const { canvas } = chart({}, { orders });
    expect(screen.getByRole("link", { name: "Account 1, practice money" })).toBeTruthy();
    press("Limit or stop order");
    fireEvent.click(screen.getByRole("button", { name: /Buy limit/ }));
    const at = (y: number) => fireEvent.pointerDown(canvas, { clientX: 200, clientY: y, pointerId: 1 });
    at(100);
    expect(screen.getByText("A buy limit goes below the price now.")).toBeTruthy();
    at(350);
    expect(screen.queryByText(/goes below/)).toBeNull();
    expect(screen.getAllByText(/Buy limit/).length).toBeGreaterThan(0);
    expect(orders.send).not.toHaveBeenCalled();
  });
});
