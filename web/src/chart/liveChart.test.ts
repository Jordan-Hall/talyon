import { describe, expect, it } from "vitest";
import type { ChartDrawing } from "./chart-math";
import { DEFAULT_LIVE, marketKey, readDrawings, readLive, writeDrawings, writeLive } from "./liveChart";

const line = (id: string, price = 1): ChartDrawing => ({ id, tool: "hline", points: [{ time: 10, price }], color: "#fff" });

describe("the live chart every app shares", () => {
  it("reads what the Android app wrote", () => {
    const live = readLive({ indicators: "ema:21,ema:50,bb:20", sub_charts: "volume:14,macd:14", line_chart: true, volume_placement: "off", rust_studies: ["supertrend"] });
    expect(live.overlays).toMatchObject({ ema20: false, ema50: true, bollinger: true, supertrend: true });
    expect(live).toMatchObject({ oscPane: "macd", style: "line", volumeDock: "off" });
  });

  it("keeps the defaults when nothing was ever saved, and they survive the first change", () => {
    expect(readLive({})).toEqual(DEFAULT_LIVE);
    const on = { ...DEFAULT_LIVE, overlays: { ...DEFAULT_LIVE.overlays, vwap: true } };
    expect(writeLive({}, DEFAULT_LIVE, on).indicators).toBe("ema:20,vwap:1");
  });

  it("writes only what changed, over what another device saved meanwhile", () => {
    const after = { ...DEFAULT_LIVE, oscPane: "rsi" as const, overlays: { ...DEFAULT_LIVE.overlays, ema20: false } };
    const out = writeLive({ indicators: "ema:20,ema:9", sub_charts: "volume:14", chart_split: "x", chart_scale: "log" }, DEFAULT_LIVE, after);
    expect(out).toEqual({ indicators: "ema:9", sub_charts: "rsi:14,volume:14", chart_split: "x", chart_scale: "log" });
  });

  it("carries where volume was placed, and puts it back", () => {
    const placed = { ...DEFAULT_LIVE, volumeDock: "bottom" as const, volumeBox: { x: 0.25, y: 0.1, w: 0.5, h: 0.3 } };
    const out = writeLive({}, DEFAULT_LIVE, placed);
    expect(readLive(JSON.parse(JSON.stringify(out)))).toEqual(placed);
    expect(readLive(writeLive(out, placed, { ...placed, volumeBox: null })).volumeBox).toBeNull();
    expect(readLive({ chart_volume_box: { x: 0.9, y: 0, w: 0.5, h: 0.2 } }).volumeBox).toBeNull();
  });

  it("moves one study without touching where another device put the rest", () => {
    const rsi = { x: 0.1, y: 0.1, w: 0.4, h: 0.2 };
    const phone = { stoch: { x: 0, y: 0, w: 1, h: 0.3 }, future: { odd: true } };
    const out = writeLive({ chart_study_boxes: phone }, DEFAULT_LIVE, { ...DEFAULT_LIVE, studyBoxes: { rsi } });
    expect(out.chart_study_boxes).toEqual({ ...phone, rsi });
    expect(readLive(out).studyBoxes).toEqual({ stoch: phone.stoch, rsi });
    const back = writeLive(out, readLive(out), { ...readLive(out), studyBoxes: { stoch: phone.stoch } });
    expect(back.chart_study_boxes).toEqual(phone);
    expect(readLive({ chart_study_boxes: [rsi] }).studyBoxes).toEqual({});
  });

  it("hides one study and one kind of line without undoing another device's", () => {
    const phone = { chart_hidden: ["rsi", "later"], chart_show: { grid: false, future: 1 } };
    const before = readLive(phone);
    expect(before.show).toMatchObject({ grid: false, trades: true });
    const after = { ...before, hidden: ["ema20", "later"], show: { ...before.show, trades: false } };
    const meanwhile = { chart_hidden: ["rsi", "later", "macd"], chart_show: { grid: true, future: 1 } };
    const out = writeLive(meanwhile, before, after);
    expect(out.chart_hidden).toEqual(["later", "macd", "ema20"]);
    expect(out.chart_show).toEqual({ grid: true, future: 1, trades: false });
    expect(readLive({ chart_hidden: "x", chart_show: [] })).toMatchObject({ hidden: [], show: DEFAULT_LIVE.show });
  });

  it("round-trips every style", () => {
    for (const style of ["candles", "hollow", "heikin_ashi", "line", "area"] as const) {
      const out = writeLive({}, { ...DEFAULT_LIVE, style: "bars" }, { ...DEFAULT_LIVE, style });
      expect(readLive(out).style).toBe(style);
    }
    expect(readLive({ chart_style: "area", line_chart: false }).style).toBe("candles");
  });

  it("merges drawings by id and leaves other markets and fields alone", () => {
    const extra = { drawings: { XAUUSD: [{ ...line("a"), width: 3 }, line("phone"), line("gone")], BTCUSD: [line("b")] } };
    const out = writeDrawings(extra, "XAUUSD+", [line("a"), line("gone")], [line("a", 5), line("new")]);
    expect(out.drawings).toEqual({ XAUUSD: [{ ...line("a", 5), width: 3 }, line("phone"), line("new")], BTCUSD: [line("b")] });
    expect(readDrawings(out, "XAUUSDm").map((d) => d.id)).toEqual(["a", "phone", "new"]);
    expect(readDrawings({ drawings: { XAUUSD: [{ id: "x" }, 4] } }, "XAUUSD")).toEqual([]);
  });

  it("knows one market under its brokers' names", () => {
    expect(["XAUUSD", "XAUUSD+", "XAUUSDm", "XAUUSD.r"].map(marketKey)).toEqual(Array(4).fill("XAUUSD"));
  });
});
