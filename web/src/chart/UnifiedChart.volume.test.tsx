import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { CandleBar } from "./chart-math";
import type { Extra } from "./liveChart";
import { UnifiedChart } from "./UnifiedChart";

const bars: CandleBar[] = Array.from({ length: 120 }, (_, i) => ({
  time: 1_700_000_100 + i * 900, open: 2000 + i, high: 2003 + i, low: 1998 + i, close: 2001 + i, volume: 100,
}));

beforeEach(() => {
  const ctx = new Proxy({ measureText: (t: string) => ({ width: t.length * 6 }) } as Record<string | symbol, unknown>, {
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

const drag = (el: Element, dx: number, dy: number) => {
  fireEvent.pointerDown(el, { clientX: 300, clientY: 300, pointerId: 1 });
  fireEvent.pointerMove(el, { clientX: 300 + dx, clientY: 300 + dy, pointerId: 1 });
  fireEvent.pointerUp(el, { clientX: 300 + dx, clientY: 300 + dy, pointerId: 1 });
};

function chart(shared: Extra = { volume_placement: "bottom" }) {
  const onShared = vi.fn();
  const { container } = render(<UnifiedChart bars={bars} symbol="XAUUSD" timeframe="M15" dark digits={2} shared={shared} onShared={onShared} />);
  return { onShared, frame: () => container.querySelector<HTMLElement>(".uc-box"), grip: (g: string) => container.querySelector(`.uc-box-grip.at-${g}`)!, canvas: container.querySelector("canvas")! };
}
const name = () => screen.getByTitle(/^Drag to move/);

describe("placing volume on the web chart", () => {
  it("shows its name only when volume bars are on", () => {
    expect(chart({ volume_placement: "right" }).frame()).toBeNull();
    cleanup();
    expect(chart().frame()).not.toBeNull();
  });

  it("moves by its name, sizes by its edge, and saves where it was put", () => {
    vi.useFakeTimers();
    const { frame, grip, onShared } = chart();
    const top = parseFloat(frame()!.style.top);
    const wide = parseFloat(frame()!.style.width);
    drag(name(), 0, -150);
    expect(parseFloat(frame()!.style.top)).toBeCloseTo(top - 150, 0);
    drag(grip("w"), 200, 0);
    expect(parseFloat(frame()!.style.width)).toBeCloseTo(wide - 200, 0);
    vi.advanceTimersByTime(1000);
    const saved = onShared.mock.calls.reduce<Extra>((s, [change]) => (change as (e: Extra) => Extra)(s), {});
    expect(saved.chart_volume_box).toMatchObject({ h: 0.18 });
    expect((saved.chart_volume_box as { w: number }).w).toBeLessThan(0.8);
  });

  it("puts the handles away when the chart is pressed, and goes back to its standard place", () => {
    const { frame, canvas } = chart();
    const home = frame()!.style.cssText;
    drag(name(), 0, -150);
    fireEvent.pointerDown(canvas, { clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerUp(canvas, { clientX: 100, clientY: 100, pointerId: 1 });
    expect(screen.queryByRole("toolbar", { name: "Volume placement" })).toBeNull();
    drag(name(), 0, 0);
    fireEvent.click(screen.getByRole("button", { name: "Standard place" }));
    expect(frame()!.style.cssText).toBe(home);
  });

  it("opens a place saved on another device, and can be turned off there", () => {
    const { frame } = chart({ volume_placement: "bottom", chart_volume_box: { x: 0.5, y: 0, w: 0.5, h: 0.5 } });
    expect(frame()!.style.top).toBe("0px");
    fireEvent.click(name(), { detail: 0 });
    fireEvent.click(screen.getByRole("button", { name: "Turn off" }));
    expect(frame()).toBeNull();
  });
});

describe("placing lower studies on the web chart", () => {
  const saved = (onShared: ReturnType<typeof vi.fn>, from: Extra) => {
    vi.advanceTimersByTime(1000);
    return onShared.mock.calls.reduce<Extra>((s, [change]) => (change as (e: Extra) => Extra)(s), from);
  };

  it("lifts RSI out of its pane, saves it, and puts it back", () => {
    vi.useFakeTimers();
    const from = { volume_placement: "off", sub_charts: "rsi:14" };
    const { frame, onShared } = chart(from);
    expect(frame()).toBeNull();
    drag(screen.getByRole("button", { name: /RSI$/ }), 0, 0);
    expect(frame()).not.toBeNull();
    expect(Object.keys(saved(onShared, from).chart_study_boxes as object)).toEqual(["rsi"]);
    fireEvent.click(screen.getByRole("button", { name: "Own pane" }));
    expect(frame()).toBeNull();
    expect(screen.getByRole("button", { name: /RSI$/ }).className).toContain("uc-pane-handle");
    expect(saved(onShared, from).chart_study_boxes).toEqual({});
  });

  it("opens a placed study from another device, and turns it off", () => {
    vi.useFakeTimers();
    const from = { volume_placement: "off", sub_charts: "macd:14", chart_study_boxes: { macd: { x: 0.5, y: 0, w: 0.5, h: 0.4 } } };
    const { frame, onShared } = chart(from);
    expect(frame()!.style.top).toBe("0px");
    drag(screen.getByRole("button", { name: /MACD$/ }), 0, 0);
    fireEvent.click(screen.getByRole("button", { name: "Turn off" }));
    expect(frame()).toBeNull();
    expect(saved(onShared, from)).toMatchObject({ sub_charts: "", chart_study_boxes: {} });
  });
});
