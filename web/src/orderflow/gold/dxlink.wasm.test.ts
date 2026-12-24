// @vitest-environment node
/// <reference types="node" />
// The real gd-core WASM behind the gold connector: the dxLink handshake it
// builds, and synthetic dxLink data (COMPACT and FULL) turned into the same
// frames the hub streams, in the same store, lined up with the spot chart.
import { readFile } from "node:fs/promises";
import { beforeAll, describe, expect, it } from "vitest";
import { alignmentLabel } from "../align";
import { ladderOrder } from "../ladder";
import { unitName } from "../words";
import { loadExecutionPolicy } from "../../wasm/policy";
import { DxLinkConnector } from "./connector";
import type { GoldCredentials } from "./credentials";
import { contractWords, goldEngine, type GoldEngine, type GoldEngineModule } from "./engine";
import { FakeClock, FakeSocket } from "./fakes";
import { GoldRunner } from "./runner";

let engine: GoldEngine;
beforeAll(async () => {
  const m = await loadExecutionPolicy(Uint8Array.from(await readFile(new URL("../../wasm/generated/talyon_core/talyon_core_bg.wasm", import.meta.url))));
  engine = goldEngine(m as unknown as GoldEngineModule);
});

const TOKEN = "tok-SECRET-123";
const CREDS: GoldCredentials = { address: "wss://feed.example/dxlink-ws", token: TOKEN, depth: "glbx", root: "GC" };
const START = Date.UTC(2026, 9, 3, 14);
const SYM = "/GCZ26:XCEC";

const COMPACT_CONFIG = {
  type: "FEED_CONFIG", channel: 1, dataFormat: "COMPACT",
  eventFields: {
    Quote: ["eventType", "eventSymbol", "bidPrice", "askPrice"],
    Order: ["eventType", "eventSymbol", "eventFlags", "index", "orderSide", "price", "size"],
    TimeAndSale: ["eventType", "eventSymbol", "eventFlags", "time", "price", "size", "aggressorSide", "type", "spreadLeg"],
  },
};

function signIn(s: FakeSocket, config: object) {
  s.accept();
  s.receive({ type: "SETUP", channel: 0, keepaliveTimeout: 60, acceptKeepaliveTimeout: 60, version: "1.0" });
  s.receive({ type: "AUTH_STATE", channel: 0, state: "UNAUTHORIZED" });
  s.receive({ type: "AUTH_STATE", channel: 0, state: "AUTHORIZED", userId: "member" });
  s.receive({ type: "CHANNEL_OPENED", channel: 1, service: "FEED", parameters: {} });
  s.receive(config);
}

async function running(chartMid = () => ({ mid: 2626.6, ageMs: 0 })) {
  const clock = new FakeClock(START);
  const sockets: FakeSocket[] = [];
  const runner = new GoldRunner({ engine: async () => engine, timers: clock, now: clock.now, open: (url) => { const s = new FakeSocket(url); sockets.push(s); return s; } }, chartMid);
  await runner.connect(CREDS);
  return { runner, clock, socket: sockets[0]! };
}

it("works out this month's contract and words it", () => {
  const c = engine.contract(START, "GC");
  expect(c).toMatchObject({ short: "GCZ6", dxlink: SYM });
  expect(contractWords(c.short, START)).toBe("December 2026 (GCZ6)");
  expect(engine.contract(START, "MGC").dxlink).toBe("/MGCZ26:XCEC");
});

it("sends the engine's handshake in order, the key only in AUTH", () => {
  const clock = new FakeClock(START);
  let socket: FakeSocket | null = null;
  const c = new DxLinkConnector(CREDS, { contract: () => undefined, frames: () => undefined, state: () => undefined }, { engine, timers: clock, now: clock.now, open: (u) => (socket = new FakeSocket(u)) });
  c.start();
  socket!.accept();
  const sent = socket!.sent.map((m) => JSON.parse(m) as Record<string, unknown>);
  expect(sent.map((m) => m.type)).toEqual(["SETUP", "AUTH", "CHANNEL_REQUEST", "FEED_SETUP", "FEED_SUBSCRIPTION"]);
  expect(sent[1]).toEqual({ type: "AUTH", channel: 0, token: TOKEN });
  expect(sent[4]!.add).toEqual([{ type: "Quote", symbol: SYM }, { type: "TimeAndSale", symbol: SYM }, { type: "Order", symbol: SYM, source: "glbx" }]);
  expect(socket!.sent.filter((m) => m.includes(TOKEN))).toHaveLength(1);
  clock.advance(20_000);
  expect(JSON.parse(socket!.sent.at(-1)!)).toEqual({ type: "KEEPALIVE", channel: 0 });
  c.stop();
});

describe("frames from synthetic dxLink data", () => {
  it("COMPACT: book, trade and bar in contracts, aligned to spot", async () => {
    const { runner, clock, socket } = await running();
    signIn(socket, COMPACT_CONFIG);
    expect(runner.state).toEqual({ kind: "live" });
    socket.receive({ type: "FEED_DATA", channel: 1, data: ["Quote", ["Quote", SYM, 2650.0, 2650.1]] });
    socket.receive({ type: "FEED_DATA", channel: 1, data: ["Order", ["Order", SYM, 0, 12, "BUY", 2650.0, 40, "Order", SYM, 0, 8, "SELL", 2650.1, 5]] });
    clock.advance(30);
    socket.receive({ type: "FEED_DATA", channel: 1, data: ["TimeAndSale", ["TimeAndSale", SYM, 0, clock.t, 2650.1, 3, "BUY", "NEW", false]] });
    clock.advance(61_000);
    const s = runner.store;
    expect(s.meta).toMatchObject({ sym: "GCZ6", source: "COMEX gold futures order flow", pd: 1, qd: 0, lot: 1 });
    expect(unitName(s.meta!.sym)).toBe("contracts");
    expect(s.live).toBe(true);
    expect(s.dom).toMatchObject({ bb: 26500, ba: 26501 });
    expect(s.heat.length).toBeGreaterThan(30);
    expect(s.bars.find((b) => b.f === 1)).toMatchObject({ b: 3, s: 0, r: [[26501, 3, 0]] });
    expect(s.status?.venues[0]?.state).toBe("live");
    // Spot 2626.60 against a futures mid of 2650.05.
    const off = runner.offset()!;
    expect(off).toBeCloseTo(-23.45, 6);
    expect(runner.aligner.ready(clock.t)).toBe(true);
    expect(alignmentLabel(s.meta!.source, off)).toBe("COMEX gold futures order flow, aligned to spot by −$23.45");
    // A ladder click at the futures best bid becomes a spot limit order.
    const r = ladderOrder({ price: 26500 }, "buy", { meta: s.meta!, offset: off, symbol: "XAUUSD", spec: { tick_size: 0.01, digits: 2 }, quote: { bid: 2626.5, ask: 2626.7 }, decimals: 1 });
    expect(r).toMatchObject({ ok: true, order: { symbol: "XAUUSD", kind: "buy_limit", price: 2626.55, orderflowPrice: 26500 } });
    runner.disconnect();
  });

  it("FULL: event objects work the same, and a sell print counts as a sell", async () => {
    const { runner, clock, socket } = await running();
    signIn(socket, { type: "FEED_CONFIG", channel: 1, dataFormat: "FULL" });
    socket.receive({ type: "FEED_DATA", channel: 1, data: [
      { eventType: "Order", eventSymbol: SYM, eventFlags: 0, index: 1, orderSide: "BUY", price: 2650.0, size: 9 },
      { eventType: "Order", eventSymbol: SYM, eventFlags: 0, index: 2, orderSide: "SELL", price: 2650.2, size: 4 },
    ] });
    clock.advance(10);
    socket.receive({ type: "FEED_DATA", channel: 1, data: [
      { eventType: "TimeAndSale", eventSymbol: SYM, eventFlags: 0, time: clock.t, price: 2650.0, size: 2, aggressorSide: "SELL", type: "NEW", spreadLeg: false },
    ] });
    clock.advance(61_000);
    expect(runner.store.dom).toMatchObject({ bb: 26500, ba: 26502 });
    expect(runner.store.bars.find((b) => b.f === 1)).toMatchObject({ b: 0, s: 2 });
    expect(runner.store.prints.at(-1)).toMatchObject({ side: -1, price: 26500, lots: 2 });
    runner.disconnect();
  });

  it("a dropped connection marks the book stale, and the provider's words never carry the key", async () => {
    const { runner, clock, socket } = await running();
    signIn(socket, COMPACT_CONFIG);
    socket.receive({ type: "FEED_DATA", channel: 1, data: ["Order", ["Order", SYM, 0, 12, "BUY", 2650.0, 40, "Order", SYM, 0, 8, "SELL", 2650.1, 5]] });
    clock.advance(2000);
    socket.receive({ type: "ERROR", channel: 0, error: "BAD_ACTION", message: `token ${TOKEN} is not valid here` });
    expect(runner.notice).toBe("token [your key] is not valid here");
    socket.drop();
    expect(runner.state).toMatchObject({ kind: "retrying", inMs: 1000 });
    clock.advance(500);
    expect(runner.store.status?.venues[0]?.state).not.toBe("live");
    runner.disconnect();
  });
});
