// @vitest-environment node
import { describe, expect, it } from "vitest";
import { DecodeError } from "../api/decode";
import { fixtureFrames, fixtureLines } from "./fixture";
import { barJson, decodeFrame, decodeMessage } from "./frames";

describe("order-flow frames", () => {
  it("decodes every recorded frame, of every kind", () => {
    const lines = fixtureLines();
    const frames = fixtureFrames();
    expect(frames).toHaveLength(lines.length);
    const kinds = new Set(frames.map((f) => f.k));
    for (const k of ["meta", "backlog_end", "heat", "trades", "bar", "dom", "tape", "mark", "status"]) expect(kinds.has(k as never)).toBe(true);
    const meta = frames[0];
    expect(meta).toMatchObject({ k: "meta", source: "Exchange data", pd: 2, qd: 8, lot: 10000, heat_ms: 1000, bar_ms: 60000 });
    expect(frames[1]?.k).toBe("backlog_end");
  });

  it("keeps heat sizes in a typed array with the prices that go with them", () => {
    const heat = fixtureFrames().find((f) => f.k === "heat");
    if (heat?.k !== "heat") throw new Error("no heat");
    expect(heat.q).toBeInstanceOf(Int32Array);
    expect(heat.q.length).toBe(199);
    expect(heat.q[0]).toBe(7117);
    expect(heat.p0).toBe(8472500);
    expect(heat.bb).toBe(8482499);
    expect(heat.ba).toBe(8482500);
  });

  it("reads trades rows flat and tape prints by name", () => {
    const frames = fixtureFrames();
    const trades = frames.find((f) => f.k === "trades");
    if (trades?.k !== "trades") throw new Error("no trades");
    expect(Array.from(trades.r)).toEqual([8482400, 0, 1, 8482500, 3, 0]);
    const tape = frames.find((f) => f.k === "tape");
    if (tape?.k !== "tape") throw new Error("no tape");
    expect(tape.p[0]).toEqual({ ms: 1791045558250, venue: 0, side: 1, price: 8482500, lots: 3, fills: 1, levels: 1, low: 8482500, high: 8482500 });
  });

  it("reads marks with their resting side and aggressor", () => {
    const lines = fixtureLines().filter((l) => (l as { k?: string }).k === "mark");
    const marks = fixtureFrames().filter((f) => f.k === "mark");
    expect(marks).toHaveLength(lines.length);
    expect(marks.map((m) => (m.k === "mark" ? m.what : ""))).toEqual(lines.map((l) => (l as { what: string }).what));
    const stop = marks.find((m) => m.k === "mark" && m.what === "stop_run");
    expect(stop).toMatchObject({ a: -1, r: null, n: 14 });
    const pulled = marks.find((m) => m.k === "mark" && m.what === "pulled");
    expect(pulled).toMatchObject({ a: 0, r: "bid", x: 1 });
  });

  it("gives a bar back as the JSON it came as, for the shared studies", () => {
    const line = fixtureLines().find((v) => (v as { k?: string }).k === "bar") as Record<string, unknown>;
    const bar = decodeFrame(line);
    if (bar?.k !== "bar") throw new Error("no bar");
    const { type: _t, v: _v, sym: _s, k: _k, ...rest } = line;
    expect(barJson(bar)).toEqual(rest);
  });

  it("ignores other messages, other versions and kinds added later", () => {
    expect(decodeMessage({ type: "hello", latest_id: 3 })).toBeNull();
    expect(decodeMessage({ type: "orderflow", v: 2, sym: "BTCUSD", k: "heat" })).toBeNull();
    expect(decodeMessage({ type: "orderflow", v: 1, sym: "BTCUSD", k: "hologram", x: 1 })).toBeNull();
    expect(decodeMessage({ type: "orderflow", v: 1, sym: "BTCUSD", k: "toString" })).toBeNull();
    expect(decodeMessage(null)).toBeNull();
    expect(decodeMessage([1, 2])).toBeNull();
  });

  it("reads refusals and gaps", () => {
    expect(decodeMessage({ type: "orderflow_refused", sym: "BTCUSD", reason: "off" })).toEqual({ type: "orderflow_refused", sym: "BTCUSD", reason: "off" });
    expect(decodeMessage({ type: "orderflow_refused", sym: "X", reason: "weird" })).toMatchObject({ reason: "other" });
    expect(decodeFrame({ type: "orderflow", v: 1, sym: "BTCUSD", k: "gap", dropped: 12 })).toEqual({ k: "gap", sym: "BTCUSD", dropped: 12 });
  });

  it("refuses broken frames of known kinds", () => {
    const heat = { type: "orderflow", v: 1, sym: "BTCUSD", k: "heat", t: 1, d: 1000, tick: 100, p0: 5, bb: 0, ba: 0, bd: 0, ad: 0, lo: 0, hi: 0 };
    expect(() => decodeFrame({ ...heat, q: [1, "2"] })).toThrow(DecodeError);
    expect(() => decodeFrame({ ...heat, q: [1, -2] })).toThrow(DecodeError);
    expect(() => decodeFrame({ ...heat, q: [1.5] })).toThrow(DecodeError);
    expect(() => decodeFrame({ ...heat, d: 0, q: [] })).toThrow(DecodeError);
    expect(() => decodeFrame({ ...heat, q: new Array(9000).fill(0) })).toThrow(DecodeError);
    expect(() => decodeFrame({ type: "orderflow", v: 1, sym: "BTCUSD", k: "mark", what: "spoof", t: 1, x: 0, p: 1, q: 1, a: 0, r: null, lo: 1, hi: 1, n: 1 })).toThrow(DecodeError);
    expect(() => decodeFrame({ type: "orderflow", v: 1, sym: "BTCUSD", k: "tape", p: [[1, 0, 0, 1, 1, 1, 1, 1, 1]] })).toThrow(DecodeError);
    expect(() => decodeFrame({ type: "orderflow", v: 1, sym: "BTCUSD", k: "bar", t: 1, d: 1, tick: 1, o: null, h: null, l: null, c: null, b: 0, s: 0, cvd: 0, n: 0, f: 2, r: [] })).toThrow(DecodeError);
    expect(() => decodeFrame({ type: "orderflow", v: 1, k: "backlog_end" })).toThrow(DecodeError);
  });
});
