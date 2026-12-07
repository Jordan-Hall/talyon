// The browser's own connection to the member's dxLink address
// (docs/ORDERFLOW_GOLD.md, "dxFeed (dxLink)"). The socket goes straight from
// this page to the member's provider with the member's key: nothing passes
// through the hub. Every message is handed to the on-device engine, which
// returns the same frames the hub streams.
//
// - After the socket opens: the handshake messages, in order.
// - Every 20 s: a keepalive.
// - When the engine asks for a fresh book: remove and re-add the subscription.
// - When the socket closes: tell the engine its book is stale, then connect
//   again after 1, 2, 5, 10, then every 30 seconds.
// - At the contract's roll time: a new engine session and a new connection
//   for the next contract month.
// - Every 250 ms: the engine closes whatever columns are due.

import type { Timers } from "../stream";
import { scrub, type GoldCredentials } from "./credentials";
import type { Contract, DxOutput, DxSession, GoldEngine } from "./engine";

/** The part of a WebSocket the connector uses; tests pass a fake. */
export interface SocketLike {
  readonly readyState: number;
  send(text: string): void;
  close(code?: number, reason?: string): void;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: { code: number }) => void) | null;
  onerror: ((ev: unknown) => void) | null;
}

export type OpenSocket = (url: string) => SocketLike;

export const BACKOFF_MS = [1000, 2000, 5000, 10_000, 30_000] as const;
export const KEEPALIVE_MS = 20_000;
export const TICK_MS = 250;
/** How long after an early "unauthorized" the provider has to accept the key. */
export const AUTH_WAIT_MS = 10_000;

export type ConnectorState =
  | { kind: "connecting" }
  | { kind: "signing_in" }
  | { kind: "live" }
  | { kind: "retrying"; inMs: number; failures: number; /** The socket opened before it closed. */ reached: boolean }
  | { kind: "refused"; words: string }
  | { kind: "blocked"; words: string }
  | { kind: "stopped" };

export interface ConnectorSink {
  /** A new engine session started (first connect or a contract roll); `meta` is its meta frame. */
  contract(c: Contract, meta: unknown): void;
  /** Frames from the engine, as the hub would send them (undecoded). */
  frames(frames: unknown[]): void;
  state(s: ConnectorState): void;
  /** The first market data on this connection arrived. */
  data?(): void;
  /** Something the provider said, already cleared of the key. */
  notice?(words: string): void;
  /** The engine could not read a message. */
  broken?(): void;
}

/** `root` is the market's own contract: "GC", "ES", "MES". */
export type ConnectorCredentials = Omit<GoldCredentials, "root"> & { root: string };

export interface ConnectorDeps {
  engine: GoldEngine;
  open?: OpenSocket;
  timers?: Timers;
  now?: () => number;
}

const realTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

const realOpen: OpenSocket = (url) => new WebSocket(url) as unknown as SocketLike;

export const REFUSED_WORDS = "Your data provider refused this key. Check the key and that your subscription is active, then connect again.";
export const BLOCKED_WORDS = "This page could not open a connection to that address. Check the address. If it is right, this site may not be allowed to reach it yet: ask your brand's support.";

function isFeedData(text: string): boolean {
  return /"type"\s*:\s*"FEED_DATA"/.test(text.slice(0, 256));
}

export class DxLinkConnector {
  private socket: SocketLike | null = null;
  private session: DxSession | null = null;
  private contractNow: Contract | null = null;
  private token: string;
  private failures = 0;
  private unauthorized = 0;
  private authorized = false;
  /** The key worked on some connection: a later sign-in cut short is a network problem, not a refusal. */
  private everAuthorized = false;
  private opened = false;
  private gotData = false;
  private stopped = true;
  private retryTimer: unknown = null;
  private keepTimer: unknown = null;
  private tickTimer: unknown = null;
  private authTimer: unknown = null;
  private readonly timers: Timers;
  private readonly open: OpenSocket;
  private readonly now: () => number;

  constructor(private readonly creds: Readonly<ConnectorCredentials>, private readonly sink: ConnectorSink, private readonly deps: ConnectorDeps) {
    this.token = creds.token;
    this.timers = deps.timers ?? realTimers;
    this.open = deps.open ?? realOpen;
    this.now = deps.now ?? (() => Date.now());
  }

  get contract(): Contract | null { return this.contractNow; }

  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    this.newSession();
    this.scheduleTick();
    this.connect();
  }

  /** Close everything and forget the key. */
  stop(): void {
    if (this.stopped) return;
    this.stopped = true;
    this.dropSocket();
    for (const t of [this.retryTimer, this.tickTimer, this.authTimer]) if (t !== null) this.timers.clear(t);
    this.retryTimer = this.tickTimer = this.authTimer = null;
    this.session?.close();
    this.session = null;
    this.token = "";
    this.sink.state({ kind: "stopped" });
  }

  private newSession(): void {
    this.session?.close();
    this.contractNow = this.deps.engine.contract(this.now(), this.creds.root);
    this.session = this.deps.engine.session(this.contractNow.short);
    this.sink.contract(this.contractNow, this.session.meta());
  }

  private connect(): void {
    if (this.stopped) return;
    this.retryTimer = null;
    this.opened = false;
    this.authorized = false;
    this.unauthorized = 0;
    this.gotData = false;
    let ws: SocketLike;
    try {
      ws = this.open(this.creds.address);
    } catch {
      // A blocked or malformed address throws here; retrying cannot help.
      this.finish({ kind: "blocked", words: BLOCKED_WORDS });
      return;
    }
    this.socket = ws;
    this.sink.state({ kind: "connecting" });
    ws.onopen = () => { if (this.socket === ws) this.onOpen(); };
    ws.onmessage = (ev) => { if (this.socket === ws && typeof ev.data === "string") this.onMessage(ev.data); };
    ws.onerror = () => undefined;
    ws.onclose = () => { if (this.socket === ws) this.onClose(); };
  }

  private onOpen(): void {
    const contract = this.contractNow;
    if (!contract) return;
    this.opened = true;
    this.sink.state({ kind: "signing_in" });
    for (const m of this.deps.engine.handshake(this.token, contract.dxlink, this.creds.depth)) this.send(m);
    this.scheduleKeepalive();
  }

  private onMessage(text: string): void {
    const session = this.session;
    if (!session) return;
    const out = session.push(text, this.now(), false);
    if (!out.ok) { this.sink.broken?.(); return; }
    this.handle(out);
    if (!this.gotData && isFeedData(text)) { this.gotData = true; this.sink.data?.(); }
    if (out.notice === "authorized") {
      this.authorized = true;
      this.everAuthorized = true;
      this.failures = 0;
      if (this.authTimer !== null) { this.timers.clear(this.authTimer); this.authTimer = null; }
      this.sink.state({ kind: "live" });
    } else if (out.notice === "unauthorized") {
      // Servers may say "unauthorized" first to ask for the key; a second one is a refusal.
      this.unauthorized++;
      if (this.unauthorized >= 2 && !this.authorized) { this.finish({ kind: "refused", words: REFUSED_WORDS }); return; }
      if (this.authTimer === null) {
        this.authTimer = this.timers.set(() => {
          this.authTimer = null;
          if (!this.authorized && !this.stopped) this.finish({ kind: "refused", words: REFUSED_WORDS });
        }, AUTH_WAIT_MS);
      }
    } else if (out.notice) {
      this.sink.notice?.(scrub(out.notice, this.token));
    }
  }

  private handle(out: DxOutput): void {
    if (out.frames.length) this.sink.frames(out.frames);
    if (out.resync.length && this.contractNow && this.authorized) {
      for (const m of this.deps.engine.resubscribe(this.contractNow.dxlink, this.creds.depth)) this.send(m);
    }
  }

  private onClose(): void {
    const refused = this.opened && this.unauthorized > 0 && !this.authorized && !this.everAuthorized;
    const reached = this.opened;
    this.dropSocket();
    this.markStale();
    if (refused) { this.finish({ kind: "refused", words: REFUSED_WORDS }); return; }
    const inMs = BACKOFF_MS[Math.min(this.failures, BACKOFF_MS.length - 1)]!;
    this.failures++;
    this.sink.state({ kind: "retrying", inMs, failures: this.failures, reached });
    this.retryTimer = this.timers.set(() => this.connect(), inMs);
  }

  /** The book is stale until the next connection's snapshot. */
  private markStale(): void {
    if (!this.session) return;
    const out = this.session.push("", this.now(), true);
    if (out.ok && out.frames.length) this.sink.frames(out.frames);
  }

  private finish(state: ConnectorState): void {
    this.stop();
    this.sink.state(state);
  }

  private dropSocket(): void {
    const ws = this.socket;
    this.socket = null;
    if (this.keepTimer !== null) { this.timers.clear(this.keepTimer); this.keepTimer = null; }
    if (this.authTimer !== null) { this.timers.clear(this.authTimer); this.authTimer = null; }
    if (!ws) return;
    ws.onopen = ws.onmessage = ws.onclose = ws.onerror = null;
    try { ws.close(1000); } catch { /* already closed */ }
  }

  private send(text: string): void {
    const ws = this.socket;
    if (!ws) return;
    try { ws.send(text); } catch { /* the close handler reconnects */ }
  }

  private scheduleKeepalive(): void {
    this.keepTimer = this.timers.set(() => {
      this.keepTimer = null;
      if (!this.socket || this.stopped) return;
      this.send(this.deps.engine.keepalive());
      this.scheduleKeepalive();
    }, KEEPALIVE_MS);
  }

  private scheduleTick(): void {
    this.tickTimer = this.timers.set(() => {
      this.tickTimer = null;
      if (this.stopped) return;
      this.tick();
      if (!this.stopped) this.scheduleTick();
    }, TICK_MS);
  }

  private tick(): void {
    const now = this.now();
    if (this.contractNow && now >= this.contractNow.roll_ms) { this.roll(); return; }
    if (this.session) this.handle(this.session.advance(now));
  }

  /** The next contract month: a new engine session and a fresh connection, not counted as a failure. */
  private roll(): void {
    this.dropSocket();
    if (this.retryTimer !== null) { this.timers.clear(this.retryTimer); this.retryTimer = null; }
    this.newSession();
    this.connect();
  }
}
