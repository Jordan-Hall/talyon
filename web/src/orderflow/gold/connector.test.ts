// @vitest-environment node
import { describe, expect, it } from "vitest";
import { BLOCKED_WORDS, DxLinkConnector, REFUSED_WORDS, type ConnectorState } from "./connector";
import type { GoldCredentials } from "./credentials";
import { FakeClock, FakeSocket, fakeEngine, ROLL_1 } from "./fakes";
import { testConnection } from "./runner";

const TOKEN = "tok-SECRET-123";
const CREDS: GoldCredentials = { address: "wss://feed.example/dxlink-ws", token: TOKEN, depth: "glbx", root: "GC" };
const START = Date.UTC(2026, 9, 3, 14);

function setup(creds: GoldCredentials = CREDS, start = START) {
  const clock = new FakeClock(start);
  const { engine, log } = fakeEngine();
  const sockets: FakeSocket[] = [];
  const states: ConnectorState[] = [];
  const frames: unknown[] = [];
  const contracts: string[] = [];
  const notices: string[] = [];
  let data = 0;
  const c = new DxLinkConnector(creds, {
    contract: (k) => contracts.push(k.short),
    frames: (f) => frames.push(...f),
    state: (s) => states.push(s),
    data: () => { data++; },
    notice: (w) => notices.push(w),
  }, { engine, timers: clock, now: clock.now, open: (url) => { const s = new FakeSocket(url); sockets.push(s); return s; } });
  return { c, clock, log, sockets, states, frames, contracts, notices, data: () => data, last: () => sockets.at(-1)! };
}

const fake = (o: object) => JSON.stringify({ fake: o });
const authorize = (s: FakeSocket) => { s.receive(fake({ notice: "unauthorized" })); s.receive(fake({ notice: "authorized" })); };

describe("dxLink connector", () => {
  it("sends the handshake in order once the socket opens, then a keepalive every 20 s", () => {
    const t = setup();
    t.c.start();
    expect(t.sockets).toHaveLength(1);
    expect(t.last().url).toBe(CREDS.address);
    expect(t.last().sent).toEqual([]);
    t.last().accept();
    expect(t.last().sent).toEqual(["SETUP", `AUTH ${TOKEN}`, "CHANNEL_REQUEST", "FEED_SETUP", "FEED_SUBSCRIPTION /GCZ26:XCEC glbx"]);
    t.clock.advance(19_999);
    expect(t.last().sent.filter((m) => m === "KEEPALIVE")).toHaveLength(0);
    t.clock.advance(1);
    expect(t.last().sent.filter((m) => m === "KEEPALIVE")).toHaveLength(1);
    t.clock.advance(20_000);
    expect(t.last().sent.filter((m) => m === "KEEPALIVE")).toHaveLength(2);
    const old = t.last();
    old.drop();
    const before = old.sent.length;
    t.clock.advance(60_000);
    expect(old.sent.length).toBe(before);
    t.c.stop();
  });

  it("asks the engine to close columns every 250 ms", () => {
    const t = setup();
    t.c.start();
    t.clock.advance(1000);
    expect(t.log.advances).toEqual([START + 250, START + 500, START + 750, START + 1000]);
    t.c.stop();
    t.clock.advance(1000);
    expect(t.log.advances).toHaveLength(4);
  });

  it("re-requests the book when the engine asks, and passes frames on", () => {
    const t = setup();
    t.c.start();
    t.last().accept();
    authorize(t.last());
    expect(t.states.at(-1)).toEqual({ kind: "live" });
    t.last().receive(fake({ frames: [{ k: "dom" }], resync: [0] }));
    expect(t.frames).toContainEqual({ k: "dom" });
    expect(t.last().sent.slice(-2)).toEqual(["REMOVE /GCZ26:XCEC glbx", "ADD /GCZ26:XCEC glbx"]);
    t.c.stop();
  });

  it("an early unauthorized followed by authorized is a success", () => {
    const t = setup();
    t.c.start();
    t.last().accept();
    t.last().receive(fake({ notice: "unauthorized" }));
    t.last().receive(fake({ notice: "authorized" }));
    t.clock.advance(30_000);
    expect(t.states.some((s) => s.kind === "refused")).toBe(false);
    expect(t.states.at(-1)).toEqual({ kind: "live" });
    t.c.stop();
  });

  it("a second unauthorized is a refusal: it stops and does not reconnect", () => {
    const t = setup();
    t.c.start();
    t.last().accept();
    t.last().receive(fake({ notice: "unauthorized" }));
    t.last().receive(fake({ notice: "unauthorized" }));
    expect(t.states.at(-1)).toEqual({ kind: "refused", words: REFUSED_WORDS });
    expect(t.last().closed).toBe(true);
    t.clock.advance(120_000);
    expect(t.sockets).toHaveLength(1);
    expect(REFUSED_WORDS).not.toContain(TOKEN);
  });

  it("a close after an unanswered unauthorized is a refusal too", () => {
    const t = setup();
    t.c.start();
    t.last().accept();
    t.last().receive(fake({ notice: "unauthorized" }));
    t.last().drop();
    expect(t.states.at(-1)?.kind).toBe("refused");
    t.clock.advance(60_000);
    expect(t.sockets).toHaveLength(1);
  });

  it("once the key has worked, a sign-in cut short later is retried, not refused", () => {
    const t = setup();
    t.c.start();
    t.last().accept();
    authorize(t.last());
    t.last().drop();
    t.clock.advance(1000);
    t.last().accept();
    t.last().receive(fake({ notice: "unauthorized" }));
    t.last().drop();
    expect(t.states.at(-1)).toMatchObject({ kind: "retrying" });
    t.c.stop();
  });

  it("on close marks the book stale and reconnects after 1, 2, 5, 10, then 30 s; sign-in resets the wait", () => {
    const t = setup();
    t.c.start();
    const waits: number[] = [];
    for (let i = 0; i < 6; i++) {
      const n = t.sockets.length;
      t.last().drop();
      const st = t.states.at(-1)!;
      expect(st.kind).toBe("retrying");
      if (st.kind === "retrying") waits.push(st.inMs);
      t.clock.advance(st.kind === "retrying" ? st.inMs - 1 : 0);
      expect(t.sockets).toHaveLength(n);
      t.clock.advance(1);
      expect(t.sockets).toHaveLength(n + 1);
    }
    expect(waits).toEqual([1000, 2000, 5000, 10_000, 30_000, 30_000]);
    expect(t.log.pushes.filter((p) => p.reset && p.text === "")).toHaveLength(6);
    expect(t.frames.filter((f) => (f as { k: string }).k === "reset")).toHaveLength(6);
    // A connection that signs in starts the waits again from 1 s.
    t.last().accept();
    authorize(t.last());
    t.last().drop();
    expect(t.states.at(-1)).toMatchObject({ kind: "retrying", inMs: 1000 });
    t.c.stop();
  });

  it("rolls to the next contract at its roll time with a new session and a new connection", () => {
    const t = setup(CREDS, ROLL_1 - 1000);
    t.c.start();
    t.last().accept();
    authorize(t.last());
    expect(t.contracts).toEqual(["GCZ6"]);
    const first = t.last();
    t.clock.advance(1000);
    expect(first.closed).toBe(true);
    expect(t.contracts).toEqual(["GCZ6", "GCG7"]);
    expect(t.log.sessions).toEqual(["GCZ6", "GCG7"]);
    expect(t.log.closed).toEqual(["GCZ6"]);
    expect(t.sockets).toHaveLength(2);
    // Not a failure: no retry wait, and the new connection asks for the new month.
    expect(t.states.some((s) => s.kind === "retrying")).toBe(false);
    t.last().accept();
    expect(t.last().sent.at(-1)).toBe("FEED_SUBSCRIPTION /GCG27:XCEC glbx");
    t.c.stop();
  });

  it("micro gold and every-order depth go into the subscription", () => {
    const t = setup({ ...CREDS, root: "MGC", depth: "GLBX" });
    t.c.start();
    t.last().accept();
    expect(t.last().sent.at(-1)).toBe("FEED_SUBSCRIPTION /MGCZ26:XCEC GLBX");
    t.c.stop();
  });

  it("clears the key out of anything the provider says", () => {
    const t = setup();
    t.c.start();
    t.last().accept();
    t.last().receive(fake({ notice: `bad token ${TOKEN} rejected` }));
    expect(t.notices).toEqual(["bad token [your key] rejected"]);
    t.c.stop();
  });

  it("says plainly when the address cannot be opened, without the address or key", () => {
    const clock = new FakeClock(START);
    const states: ConnectorState[] = [];
    const c = new DxLinkConnector({ ...CREDS, address: `wss://x.example/?k=${TOKEN}` }, { contract: () => undefined, frames: () => undefined, state: (s) => states.push(s) }, {
      engine: fakeEngine().engine, timers: clock, now: clock.now, open: () => { throw new Error(`SecurityError: blocked wss://x.example/?k=${TOKEN}`); },
    });
    c.start();
    expect(states.at(-1)).toEqual({ kind: "blocked", words: BLOCKED_WORDS });
    expect(BLOCKED_WORDS).not.toMatch(/wss:|SECRET/);
    expect(clock.pending()).toBe(0);
  });

  it("ignores a superseded socket", () => {
    const t = setup();
    t.c.start();
    const first = t.last();
    first.drop();
    t.clock.advance(1000);
    const n = t.states.length;
    first.receive(fake({ notice: "authorized" }));
    first.drop();
    expect(t.states.length).toBe(n);
    t.c.stop();
  });
});

describe("test connection", () => {
  const run = (script: (s: FakeSocket, clock: FakeClock) => void) => {
    const clock = new FakeClock(START);
    const { engine } = fakeEngine();
    const p = testConnection(CREDS, {
      engine: async () => engine, timers: clock, now: clock.now,
      open: (url) => { const s = new FakeSocket(url); queueMicrotask(() => script(s, clock)); return s; },
    }, (k) => k.short);
    return p;
  };

  it("reports the first prices", async () => {
    const r = await run((s) => { s.accept(); authorize(s); s.receive('{"type":"FEED_DATA","channel":1,"data":[]}'); });
    expect(r).toMatchObject({ ok: true, words: "Connected. Gold prices are arriving for GCZ6." });
  });

  it("reports a refused key", async () => {
    const r = await run((s) => { s.accept(); s.receive(fake({ notice: "unauthorized" })); s.receive(fake({ notice: "unauthorized" })); });
    expect(r).toEqual({ ok: false, words: REFUSED_WORDS });
  });

  it("gives up after 20 s with no prices, and says the key was accepted", async () => {
    const r = await run((s, clock) => { s.accept(); authorize(s); clock.advance(20_000); });
    expect(r.ok).toBe(false);
    expect(r.words).toMatch(/^Your key was accepted, but no gold prices arrived within 20 seconds/);
    expect(r.words).not.toContain(TOKEN);
  });

  it("gives up after 20 s when the address never answers", async () => {
    const r = await run((_s, clock) => { clock.advance(20_000); });
    expect(r).toEqual({ ok: false, words: "Could not reach that address within 20 seconds. Check the address and your internet connection." });
  });
});
