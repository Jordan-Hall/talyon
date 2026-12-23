import { afterEach, describe, expect, it, vi } from "vitest";
import { deflateRawSync } from "node:zlib";
import { fetchHistory, historyPath, sortForReplay } from "./api";
import type { Frame, Message } from "./frames";
import { fixtureLines } from "./fixture";
import { eventStream, openOrderflowStream, resetTransportChoice, socketStream, ssePath, subscribeMessage, UNSUBSCRIBE, type SocketLike, type StreamState, type Subscription } from "./stream";

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); resetTransportChoice(); });

const SUB: Subscription = { sym: "BTCUSD", venues: [0, 1, 2], kinds: ["heat", "trades", "bar", "dom", "tape", "mark", "status"], back_s: 900 };

class FakeSocket implements SocketLike {
  readyState = 0;
  sent: string[] = [];
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  send(d: string) { this.sent.push(d); }
  close() { this.readyState = 3; this.onclose?.({}); }
  open() { this.readyState = 1; this.onopen?.({}); }
  drop() { this.readyState = 3; this.onclose?.({}); }
  deliver(v: unknown) { this.onmessage?.({ data: typeof v === "string" ? v : JSON.stringify(v) }); }
}

function sink() {
  const messages: Message[] = [];
  const states: StreamState[] = [];
  return { messages, states, s: { message: (m: Message) => messages.push(m), state: (x: StreamState) => states.push(x), broken: vi.fn() } };
}

describe("subscription messages", () => {
  it("match the hub protocol", () => {
    expect(subscribeMessage(SUB)).toEqual({ type: "orderflow_subscribe", sym: "BTCUSD", venues: [0, 1, 2], kinds: ["heat", "trades", "bar", "dom", "tape", "mark", "status"], back_s: 900 });
    expect(subscribeMessage({ ...SUB, back_s: 99999 }).back_s).toBe(3600);
    expect(UNSUBSCRIBE).toEqual({ type: "orderflow_unsubscribe" });
    expect(ssePath({ ...SUB, kinds: ["heat", "dom"], back_s: 600 })).toBe("/v1/stream/sse?orderflow=BTCUSD&venues=0,1,2&kinds=heat,dom&back_s=600&z=1");
    vi.stubGlobal("DecompressionStream", undefined);
    expect(ssePath({ ...SUB, kinds: ["heat", "dom"], back_s: 600 })).toBe("/v1/stream/sse?orderflow=BTCUSD&venues=0,1,2&kinds=heat,dom&back_s=600");
    expect(historyPath({ sym: "BTCUSD", from: 1, to: 2, venues: [0, 2], kinds: ["heat", "bar"], res: 5000 })).toBe("/v1/orderflow/history?sym=BTCUSD&from=1&to=2&venues=0,2&kinds=heat,bar&res=5000");
  });
});

describe("socket stream", () => {
  it("subscribes on open, again after a reconnect, and unsubscribes on stop", () => {
    vi.useFakeTimers();
    const sockets: FakeSocket[] = [];
    const { s, messages } = sink();
    const stream = socketStream(() => { const x = new FakeSocket(); sockets.push(x); return x; }, SUB, s, vi.fn());
    sockets[0]!.open();
    expect(JSON.parse(sockets[0]!.sent[0]!)).toEqual(subscribeMessage(SUB));
    for (const line of fixtureLines().slice(0, 5)) sockets[0]!.deliver(line);
    sockets[0]!.deliver({ type: "hello", latest_id: 1 });
    expect(messages).toHaveLength(5);
    sockets[0]!.drop();
    vi.advanceTimersByTime(1000);
    expect(sockets).toHaveLength(2);
    sockets[1]!.open();
    expect(JSON.parse(sockets[1]!.sent[0]!)).toEqual(subscribeMessage(SUB));
    stream.update({ ...SUB, venues: [1] });
    expect(sockets[1]!.sent.slice(1).map((x) => JSON.parse(x))).toEqual([UNSUBSCRIBE, subscribeMessage({ ...SUB, venues: [1] })]);
    stream.stop();
    expect(JSON.parse(sockets[1]!.sent.at(-1)!)).toEqual(UNSUBSCRIBE);
    vi.advanceTimersByTime(60_000);
    expect(sockets).toHaveLength(2);
  });

  it("stays closed after a refusal for good, and counts broken frames", () => {
    vi.useFakeTimers();
    const sockets: FakeSocket[] = [];
    const { s, states } = sink();
    socketStream(() => { const x = new FakeSocket(); sockets.push(x); return x; }, SUB, s, vi.fn());
    sockets[0]!.open();
    sockets[0]!.deliver("{not json");
    sockets[0]!.deliver({ type: "orderflow", v: 1, sym: "BTCUSD", k: "heat", q: "bad" });
    expect(s.broken).toHaveBeenCalledTimes(2);
    sockets[0]!.deliver({ type: "orderflow_refused", sym: "BTCUSD", reason: "off" });
    expect(states.at(-1)).toEqual({ kind: "refused", reason: "off" });
    sockets[0]!.drop();
    vi.advanceTimersByTime(120_000);
    expect(sockets).toHaveLength(1);
  });

  it("falls back to SSE when the first socket never opens", async () => {
    vi.useFakeTimers();
    const body = fixtureLines().slice(0, 3).map((l) => `event: orderflow\ndata: ${JSON.stringify(l)}\n\n`).join("") + 'event: chart\ndata: {"type":"chart"}\n\n';
    const fetch = vi.fn(async () => new Response(body, { headers: { "Content-Type": "text/event-stream" } }));
    vi.stubGlobal("fetch", fetch);
    const sockets: FakeSocket[] = [];
    const { s, messages, states } = sink();
    const stream = openOrderflowStream(async () => "tok", SUB, s, () => { const x = new FakeSocket(); sockets.push(x); return x; });
    sockets[0]!.drop();
    await vi.advanceTimersByTimeAsync(0);
    expect(fetch).toHaveBeenCalledWith(`/v1/stream/sse?orderflow=BTCUSD&venues=0,1,2&kinds=heat,trades,bar,dom,tape,mark,status&back_s=900&z=1`, expect.objectContaining({ headers: { Accept: "text/event-stream", Authorization: "Bearer tok" } }));
    expect(messages).toHaveLength(3);
    expect(states.some((x) => x.kind === "open" && x.via === "events")).toBe(true);
    stream.stop();
    // Later streams on this page go straight to SSE.
    const again = openOrderflowStream(async () => "tok", SUB, s, () => { throw new Error("should not open a socket"); });
    again.stop();
  });
});

describe("event stream", () => {
  it("reads a compressed backlog in order with the live frames after it", async () => {
    const lines = fixtureLines().slice(0, 4).map((l) => (typeof l === "string" ? l : JSON.stringify(l)));
    const z = deflateRawSync(lines.slice(0, 3).join("\n") + "\n").toString("base64");
    const body = `event: orderflow_z\ndata: ${z}\n\nevent: orderflow_z\ndata: AAAA\n\nevent: orderflow\ndata: ${lines[3]}\n\n`;
    vi.stubGlobal("fetch", vi.fn(async () => new Response(body, { headers: { "Content-Type": "text/event-stream" } })));
    const { s, messages } = sink();
    const stream = eventStream(async () => "tok", SUB, s);
    await vi.waitFor(() => expect(messages).toHaveLength(4));
    stream.stop();
    const plain = sink();
    const again = eventStream(async () => "tok", SUB, plain.s);
    vi.stubGlobal("fetch", vi.fn(async () => new Response(lines.map((l) => `event: orderflow\ndata: ${l}\n\n`).join(""), { headers: { "Content-Type": "text/event-stream" } })));
    await vi.waitFor(() => expect(plain.messages).toHaveLength(4));
    again.stop();
    expect(messages).toEqual(plain.messages);
    expect(s.broken).toHaveBeenCalledTimes(1);
  });

  it("reconnects with the new subscription and after reauth", async () => {
    vi.useFakeTimers();
    const fetch = vi.fn()
      .mockResolvedValueOnce(new Response('data: {"type":"reauth"}\n\n', { headers: { "Content-Type": "text/event-stream" } }))
      .mockResolvedValue(new Response("", { headers: { "Content-Type": "text/event-stream" } }));
    vi.stubGlobal("fetch", fetch);
    const token = vi.fn().mockResolvedValueOnce("a").mockResolvedValue("b");
    const { s } = sink();
    const stream = eventStream(token, SUB, s);
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(0);
    expect(fetch.mock.calls[1]?.[1]).toMatchObject({ headers: { Authorization: "Bearer b" } });
    stream.update({ ...SUB, venues: [2] });
    await vi.advanceTimersByTimeAsync(0);
    expect(String(fetch.mock.calls.at(-1)?.[0])).toContain("venues=2&");
    stream.stop();
  });
});

describe("history", () => {
  it("decodes frames, skips broken ones and sorts them for replay", async () => {
    const lines = fixtureLines();
    const call = vi.fn(async () => ({ frames: [...lines.slice(2).reverse(), { type: "orderflow", v: 1, sym: "BTCUSD", k: "heat" }], truncated: true })) as never;
    const h = await fetchHistory(call, { sym: "BTCUSD", from: 0, to: 1, venues: [0], kinds: ["heat"], res: 1000 });
    expect(h.truncated).toBe(true);
    expect(h.broken).toBe(1);
    expect(h.frames).toHaveLength(lines.length - 2);
    const times = h.frames.filter((f): f is Extract<Frame, { k: "heat" }> => f.k === "heat").map((f) => f.t);
    expect(times).toEqual([...times].sort((a, b) => a - b));
    expect(sortForReplay([])).toEqual([]);
  });
});
