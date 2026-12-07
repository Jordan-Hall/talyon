import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { CandleBar } from "./chart-math";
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
  window.localStorage.clear();
});

function chart() {
  const { container } = render(<UnifiedChart bars={bars} symbol="XAUUSD" timeframe="M15" dark digits={2} />);
  const canvas = container.querySelector("canvas")!;
  const press = (x: number, y: number, toX = x, toY = y) => {
    fireEvent.pointerDown(canvas, { clientX: x, clientY: y, pointerId: 1 });
    if (toX !== x || toY !== y) fireEvent.pointerMove(canvas, { clientX: toX, clientY: toY, pointerId: 1 });
    fireEvent.pointerUp(canvas, { clientX: toX, clientY: toY, pointerId: 1 });
  };
  fireEvent.keyDown(window, { key: "h", altKey: true });
  return { press, pick: (title: string) => fireEvent.click(screen.getByTitle(title)) };
}
const bar = () => screen.queryByRole("group", { name: "Selected drawing" });

describe("drawing on the web chart", () => {
  it("has every tool Android has", () => {
    chart();
    for (const t of ["Trend line", "Horizontal line", "Horizontal ray", "Vertical line", "Ray", "Parallel channel", "Arrow", "Path",
      "Zone box", "Ellipse", "Fibonacci", "Fibonacci extension", "Anchored VWAP", "Volume profile of a range", "Price range",
      "Text", "Long R:R", "Short R:R", "Measure"]) expect(screen.getByTitle(t)).toBeTruthy();
  });

  it("selects a drawing by pressing it, deletes only that one, and undoes it", () => {
    const { press } = chart();
    press(100, 80);
    expect(bar()?.textContent).toContain("Horizontal line");
    press(100, 200); // empty chart: nothing selected
    expect(bar()).toBeNull();
    press(200, 80);
    expect(bar()).not.toBeNull();
    fireEvent.keyDown(window, { key: "Delete" });
    press(200, 80);
    expect(bar()).toBeNull();
    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    press(200, 80);
    expect(bar()).not.toBeNull();
  });

  it("moves the selected drawing to where it is dragged, in one undo step", () => {
    const { press } = chart();
    press(100, 80);
    press(250, 80, 250, 160);
    fireEvent.keyDown(window, { key: "Escape" });
    press(250, 80);
    expect(bar()).toBeNull();
    press(250, 160);
    expect(bar()).not.toBeNull();
    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    fireEvent.keyDown(window, { key: "Escape" });
    press(250, 80);
    expect(bar()).not.toBeNull();
  });

  it("keeps two points placed quickly one after the other", () => {
    const { press, pick } = chart();
    pick("Trend line");
    press(100, 80);
    press(220, 140);
    expect(bar()?.textContent).toContain("Trend line");
  });

  it("finishes a path when told to", () => {
    const { press, pick } = chart();
    pick("Path");
    for (const [x, y] of [[100, 80], [140, 120], [180, 80]] as const) press(x, y);
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(bar()?.textContent).toContain("Path");
  });

  it("takes the words of a note", () => {
    const { press, pick } = chart();
    pick("Text");
    press(120, 100);
    fireEvent.change(screen.getByRole("textbox", { name: "Text" }), { target: { value: "Retest" } });
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Text" }).value).toBe("Retest");
  });
});
