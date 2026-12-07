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
