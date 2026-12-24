import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { DEFAULT_LIVE, readLive, writeLive } from "./liveChart";
import { continues, loadStudies } from "./studies";
import { OWN_SPECS, fieldsOf, ownName, withSetting } from "./studySettings";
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

describe("a study's own settings", () => {
  it("draws with the member's numbers, and with the usual ones for any it cannot use", async () => {
    const e = await engine();
    const usual = e.draw(bars, ["mfi"]).drawn[0]!, mine = e.draw(bars, ["mfi"], { mfi: { period: 5 } }).drawn[0]!;
    expect(mine.key).toBe("mfi");
    expect(mine.lines[0]!.values[6]).not.toBeNull();
    expect(usual.lines[0]!.values[6]).toBeNull();
    expect(e.draw(bars, ["mfi"], { mfi: { period: 0 } }).drawn[0]!.lines).toEqual(usual.lines);
  });

  it("can set every study that has a number, and the engine takes each change", async () => {
    const e = await engine();
    for (const s of e.catalogue) {
      for (const f of fieldsOf(s.spec!, undefined)) {
        const value = f.kind === "bool" ? !f.value : f.kind === "string" ? f.options!.find((o) => o !== f.value)! : f.kind === "int" ? Number(f.value) + 1 : Number(f.value) * 1.5;
        const set = withSetting({}, s.key, s.spec!, f.name, value)!;
        expect([s.key, f.name, set[s.key]]).toEqual([s.key, f.name, { [f.name]: value }]);
        expect([s.key, f.name, e.draw(bars, [s.key], set).failed]).toEqual([s.key, f.name, []]);
      }
    }
  });

  it("keeps only what differs, and refuses what cannot be drawn", () => {
    const spec = OWN_SPECS.ema20!;
    expect(withSetting({}, "ema20", spec, "period", 34)).toEqual({ ema20: { period: 34 } });
    expect(withSetting({ ema20: { period: 34 } }, "ema20", spec, "period", 20)).toEqual({});
    for (const bad of [0, -3, 2.5, 501, NaN, "34"]) expect(withSetting({}, "ema20", spec, "period", bad)).toBeNull();
    expect(ownName({ ema20: { period: 34 } }, "ema20")).toBe("EMA 34");
  });

  it("shares a length with the phone in the phone's own words", () => {
    const extra = { indicators: "ema:20,ema:9", sub_charts: "rsi:14,volume:14" };
    const was = readLive(extra);
    const next = writeLive(extra, was, { ...was, settings: { ema20: { period: 34 }, rsi: { period: 7 } } });
    expect(next).toMatchObject({ indicators: "ema:9,ema:34", sub_charts: "rsi:7,volume:14", chart_study_settings: { ema20: { period: 34 } } });
    expect(readLive(next)).toMatchObject({ overlays: { ema20: true }, oscPane: "rsi", settings: { ema20: { period: 34 }, rsi: { period: 7 } } });
    expect(readLive({ ...next, sub_charts: "rsi:21" }).settings.rsi).toEqual({ period: 21 });
    expect(readLive({ ...next, sub_charts: "rsi:14" }).settings.rsi).toBeUndefined();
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
