import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { DEFAULT_LIVE, readLive, writeLive } from "./liveChart";
import { continues, loadStudies } from "./studies";
import { paneScale, panes, studyValue } from "./studyDrawing";
import { applyToChart, readSuggestion } from "./suggestions";
import { decodeWorkspacePayload, encodeWorkspacePayload } from "./workspace";

const bar = (i: number) => ({ time: i * 60, open: 100 + Math.sin(i), high: 102 + Math.sin(i), low: 98, close: 100 + Math.cos(i), volume: 10 + (i % 7) });
const bars = Array.from({ length: 300 }, (_, i) => bar(i));
const engine = () => loadStudies(readFileSync("src/wasm/generated/talyon_core/talyon_core_bg.wasm"));

describe("the engine's studies", () => {
  it("draws every listed study, one value for each candle", async () => {
    const e = await engine();
    expect(e.catalogue.length).toBeGreaterThan(20);
    const { drawn, failed } = e.draw(bars, e.catalogue.map((s) => s.key));
    expect(failed).toEqual([]);
    for (const s of drawn) for (const l of s.lines) expect([s.key, l.values.length]).toEqual([s.key, bars.length]);
    expect(drawn.some((s) => s.boxes.length > 0)).toBe(true);
  });

  it("costs only itself when one is unknown", async () => {
    const { drawn, failed } = (await engine()).draw(bars, ["mfi", "nonsense"]);
    expect([drawn.map((s) => s.key), failed]).toEqual([["mfi"], ["nonsense"]]);
  });

  it("lets the computer's AI suggest one once it has loaded", async () => {
    await engine();
    const s = readSuggestion("propose_study", { study: "keltner" }, [])!;
    expect(readLive(applyToChart({}, s, "a", "#fff", 1)!).studies).toEqual(["keltner"]);
  });

  it("knows one history growing from another market's", () => {
    expect(continues(bars.slice(0, 200), bars)).toBe(true);
    expect(continues(bars.slice(0, 200), bars.slice(1))).toBe(false);
    expect(continues(bars, bars.slice(0, 200))).toBe(false);
  });
});

describe("the shared settings", () => {
  it("keeps the phone's own entries and tokens", () => {
    const extra = { rust_studies: ["tpo", "mfi", "supertrend"], sub_charts: "rsi:14,stoch:14,volume:14" };
    const was = readLive(extra);
    expect(was.studies).toEqual(["mfi", "stoch"]);
    const next = writeLive(extra, was, { ...was, studies: ["adx", "hma"] });
    expect(next.rust_studies).toEqual(["tpo", "supertrend", "hma"]);
    expect(next.sub_charts).toBe("rsi:14,volume:14,adx:14");
    expect(readLive(next).studies).toEqual(["adx", "hma"]);
  });

  it("does not send a list back in another order", () => {
    const a = readLive({ rust_studies: ["obv", "hma"] });
    expect(readLive({ rust_studies: ["hma", "obv"] })).toEqual(a);
    expect(writeLive({}, DEFAULT_LIVE, DEFAULT_LIVE)).toEqual({});
  });

  it("keeps a view's studies, and what another app put in the view", () => {
    const raw = { views: [{ id: "a", name: "A", studies: ["mfi", 4, "a,b"], theirs: { x: 1 } }] };
    const out = encodeWorkspacePayload(decodeWorkspacePayload(1, raw)).views as Record<string, unknown>[];
    expect(out[0]).toMatchObject({ studies: ["mfi"], theirs: { x: 1 } });
  });
});

describe("panes", () => {
  const s = { key: "x", name: "X", pane: "sub" as const, lines: [{ name: "a", values: [null, 5, 7] }], boxes: [], flags: [], roles: ["main"], levels: [6, 9], volume: false };
  it("scales to what is on screen and the levels", () => {
    expect(paneScale(s, 0, 2)).toEqual([5, 9]);
    expect(paneScale(s, 0, 0)).toBeNull();
    expect(paneScale({ ...s, range: [0, 100] }, 0, 2)).toEqual([0, 100]);
    expect(paneScale({ ...s, levels: [] }, 1, 1)).toEqual([4.95, 5.05]);
  });
  it("leaves the candles at least 160 px, and says no more than fits", () => {
    expect(panes(0, 600, 24)).toEqual({ count: 0, each: 0 });
    for (const h of [400, 600, 900]) {
      const p = panes(12, h, 24);
      expect(h - 24 - p.count * p.each).toBeGreaterThanOrEqual(160);
      expect(p.count).toBeLessThan(13);
    }
  });
  it("prints enough figures to read", () => {
    expect([54000.4, 43.21, 0.5, 0.00123].map(studyValue)).toEqual(["54,000", "43.2", "0.50", "0.00123"]);
  });
});
