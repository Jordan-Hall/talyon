// Test doubles for the gold connector: a socket, a clock with timers, and an
// engine whose answers the test writes into the messages it sends.

import type { Timers } from "../stream";
import type { SocketLike } from "./connector";
import type { Contract, DxOutput, DxSession, GoldEngine } from "./engine";

export class FakeSocket implements SocketLike {
  readyState = 0;
  readonly sent: string[] = [];
  closed = false;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  constructor(readonly url: string) {}
  send(text: string): void { this.sent.push(text); }
  close(): void { this.closed = true; this.readyState = 3; }
  /** The server accepts the connection. */
  accept(): void { this.readyState = 1; this.onopen?.({}); }
  /** The server sends one message. */
  receive(m: unknown): void { this.onmessage?.({ data: typeof m === "string" ? m : JSON.stringify(m) }); }
  /** The connection drops. */
  drop(): void { this.readyState = 3; this.onerror?.({}); this.onclose?.({ code: 1006 }); }
}

export class FakeClock implements Timers {
  t: number;
  private seq = 0;
  private queue: { at: number; id: number; fn: () => void }[] = [];
  constructor(start: number) { this.t = start; }
  now = (): number => this.t;
  set = (fn: () => void, ms: number): unknown => {
    const id = ++this.seq;
    this.queue.push({ at: this.t + ms, id, fn });
    return id;
  };
  clear = (h: unknown): void => { this.queue = this.queue.filter((x) => x.id !== h); };
  /** Move time on by `ms`, running each timer when it falls due. */
  advance(ms: number): void {
    const end = this.t + ms;
    for (;;) {
      this.queue.sort((a, b) => a.at - b.at || a.id - b.id);
      const next = this.queue[0];
      if (!next || next.at > end) break;
      this.queue.shift();
      this.t = next.at;
      next.fn();
    }
    this.t = end;
  }
  pending(): number { return this.queue.length; }
}

export const ROLL_1 = 1_795_392_000_000;
export const ROLL_2 = ROLL_1 + 60 * 86_400_000;

/**
 * An engine double. The handshake names its parts; a pushed message
 * `{"fake":{...}}` answers with those fields, and a reset answers one
 * `{"k":"reset"}` frame.
 */
export function fakeEngine() {
  const log = {
    sessions: [] as string[],
    closed: [] as string[],
    pushes: [] as { text: string; now: number; reset: boolean }[],
    advances: [] as number[],
  };
  const contract = (now: number, root: string): Contract => now < ROLL_1
    ? { short: `${root}Z6`, dxlink: `/${root}Z26:XCEC`, roll_ms: ROLL_1 }
    : { short: `${root}G7`, dxlink: `/${root}G27:XCEC`, roll_ms: ROLL_2 };
  const engine: GoldEngine = {
    contract,
    handshake: (token, symbol, source) => ["SETUP", `AUTH ${token}`, "CHANNEL_REQUEST", "FEED_SETUP", `FEED_SUBSCRIPTION ${symbol} ${source}`],
    resubscribe: (symbol, source) => [`REMOVE ${symbol} ${source}`, `ADD ${symbol} ${source}`],
    keepalive: () => "KEEPALIVE",
    session: (symbol): DxSession => {
      log.sessions.push(symbol);
      return {
        meta: () => ({ type: "orderflow", v: 1, sym: symbol, k: "meta", source: "COMEX gold futures order flow", pd: 1, qd: 0, lot: 1, heat_ms: 1000, bar_ms: 60000, venues: [{ id: 0, label: "COMEX" }] }),
        push: (text, now, reset): DxOutput => {
          log.pushes.push({ text, now, reset });
          if (reset) return { ok: true, frames: [{ k: "reset" }], resync: [], notice: null };
          try {
            const o = (JSON.parse(text) as { fake?: Partial<DxOutput> }).fake ?? {};
            return { ok: o.ok ?? true, frames: o.frames ?? [], resync: o.resync ?? [], notice: o.notice ?? null };
          } catch {
            return { ok: false, frames: [], resync: [], notice: null };
          }
        },
        advance: (now) => { log.advances.push(now); return { ok: true, frames: [], resync: [], notice: null }; },
        close: () => { log.closed.push(symbol); },
      };
    },
  };
  return { engine, log };
}
