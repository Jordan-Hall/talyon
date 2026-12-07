import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { writePaletteChoice } from "../app/palette";
import type { CandleBar } from "./chart-math";
import { UnifiedChart } from "./UnifiedChart";

// jsdom has no canvas: a stand-in that records what the chart paints with.
function recordingCanvas() {
  const fills: string[] = [];
  const strokes: string[] = [];
  const texts: string[] = [];
  const store: Record<string | symbol, unknown> = {
    measureText: (t: string) => ({ width: t.length * 6 }),
    fillText: (t: string) => void texts.push(t),
  };
  const ctx = new Proxy(store, {
    get: (t, k) => (k in t ? t[k] : () => {}),
    set: (t, k, v) => {
      if (k === "fillStyle") fills.push(String(v));
      if (k === "strokeStyle") strokes.push(String(v));
      t[k] = v;
      return true;
    },
  });
  return { ctx, fills, strokes, texts };
}

/** Rising then falling 15-minute candles, so both directions are drawn. */
function bars(n = 120): CandleBar[] {
  return Array.from({ length: n }, (_, i) => {
    const up = i % 2 === 0;
    const open = 2000 + i * 0.5;
    const close = up ? open + 2 : open - 2;
    return { time: 1_700_000_100 + i * 900, open, high: Math.max(open, close) + 1, low: Math.min(open, close) - 1, close, volume: 100 };
  });
}

let canvas: ReturnType<typeof recordingCanvas>;

beforeEach(() => {
  canvas = recordingCanvas();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => canvas.ctx as unknown as CanvasRenderingContext2D,
  );
});

afterEach(() => {
  cleanup();
  window.localStorage.clear();
});

describe("UnifiedChart colours", () => {
  it("paints green and red candles from the tokens by default, and the gold last-price tag", () => {
    render(<UnifiedChart bars={bars()} symbol="XAUUSD" timeframe="M15" dark digits={2} />);
    expect(canvas.fills).toContain("#3FBF7F");
    expect(canvas.fills).toContain("#E0524F");
    expect(canvas.fills).toContain("#0B0F14");
    expect(canvas.fills).toContain("#E0B25C");
    expect(canvas.strokes).toContain("#E0B25C");
    // The old hard-coded palette is gone.
    for (const old of ["#10b981", "#ef4444", "#080c12"]) {
      expect(canvas.fills).not.toContain(old);
      expect(canvas.strokes).not.toContain(old);
    }
    // The tag carries the last close with the symbol's digits.
    const last = bars().at(-1)!.close.toFixed(2);
    expect(canvas.texts).toContain(last);
  });

  it("uses the light theme's deeper pair on a light page", () => {
    render(<UnifiedChart bars={bars()} symbol="XAUUSD" timeframe="M15" dark={false} digits={2} />);
    expect(canvas.fills).toContain("#087C59");
    expect(canvas.fills).toContain("#B93838");
    expect(canvas.fills).toContain("#FAFBFC");
  });

  it("repaints in blue and orange when the member picks the colour-blind palette", () => {
    render(<UnifiedChart bars={bars()} symbol="XAUUSD" timeframe="M15" dark digits={2} />);
    canvas.fills.length = 0;
    canvas.strokes.length = 0;
    act(() => writePaletteChoice("colourBlind"));
    expect(canvas.fills).toContain("#4C92F2");
    expect(canvas.fills).toContain("#F0902F");
    expect(canvas.fills).not.toContain("#3FBF7F");
    expect(canvas.fills).not.toContain("#E0524F");
  });

  it("shows direction with an arrow and a sign, not colour alone", () => {
    render(<UnifiedChart bars={bars()} symbol="XAUUSD" timeframe="M15" dark digits={2} />);
    // The last candle fell: the header says so with a down arrow and a minus.
    const change = document.querySelector(".uc-sym-chg");
    expect(change?.textContent).toMatch(/^▼ −\d+\.\d\d%$/);
    expect(screen.getAllByText("▼", { exact: false }).length).toBeGreaterThan(0);
  });
});
