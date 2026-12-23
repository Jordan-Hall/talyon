import { Problem } from './http';
import { steadyTimer } from './keepalive';
import { InstalledNativeSocket, nativeSocketCapability, type NativeTunnelConnector } from './native-socket';
import type { NativeFrameCodec, NativePacket } from './native-socket';
import {nativeReadSnapshot,type NativeReadSnapshot} from './native-snapshot';
import {nativeLiveBook,type NativeLiveBook} from './native-live-book';
import {nativeQuotePrices,type NativeQuotePrices} from './native-quote-prices';

export type PendingKind = 'buy_limit' | 'sell_limit' | 'buy_stop' | 'sell_stop' | 'buy_stop_limit' | 'sell_stop_limit';
export type NativeTradeCommand =
  | { type: 'market'; symbol: string; side: 'buy' | 'sell'; volume: number; sl?: number; tp?: number; comment?: string }
  | { type: 'pending'; symbol: string; kind: PendingKind; volume: number; price: number; sl?: number; tp?: number; stop_limit?: number; expiry?: number; comment?: string }
  | { type: 'modify_position'; ticket: number; sl: number; tp: number }
  | { type: 'modify_order'; ticket: number; price: number; sl: number; tp: number }
  | { type: 'close_position'; ticket: number; volume?: number }
  | { type: 'cancel_order'; ticket: number };

export type NativeTradeResult = Readonly<{
  request_id: number;
  status: number;
  order: string;
  deal: string;
  volume_units: string;
  price: number;
  comment: string;
}>;

/** Opaque Rust session adapter; all credentials, cipher keys, and HMAC trade signing stay in WASM. */
export interface NativeReadSessionCodec {
  readonly phase: string;
  hello(nonce: number, random: number): Uint8Array;
  auth(challenge: Uint8Array, nonce: number, otp?: string): Uint8Array;
  sync(unixSeconds: number): Uint8Array;
  accept(packet: NativePacket): NativePacket | undefined;
  read(command: number, body: Uint8Array): Uint8Array;
  trade?(requestId: number, commandJson: string, bid: number, ask: number): Uint8Array;
  take_trade_results_json?(): string;
  account_json(): string;
  initial_snapshot_json(): string;
  live_book_json(): string;
  quote_prices_json(): string;
  /** The account as the engine writes it; `only` limits the market details (empty: all). */
  desk_snapshot_json?(nowMs: number, only: string[]): string;
  /** Market ids to follow so these names and every open trade can be valued. */
  desk_follow?(names: string[]): Int32Array;
  /** Prices that moved since the last call. */
  take_desk_ticks_json?(): string;
  quote_subscription?(ids: Int32Array): Uint8Array;
  close(): void;
  free(): void;
}
export type NativeAccount = Readonly<{ login: string; server: string; mode: 'demo' | 'contest' | 'real'; balance: number; credit: number; blocked: number; leverage: number; trade_flags: number; read_only: boolean }>;
type Phase = 'connection' | 'hello' | 'auth' | 'sync' | 'ready' | 'closed';
type Pending = { sequence: number; resolve(frame: NativePacket): void; reject(error: unknown): void; cleanup(): void };
/** Brokers drop a session that says nothing; ask for a sign of life well inside that. */
const KEEPALIVE_MS = 10_000;
/** With an answer due every ten seconds, this much silence is a dead connection. */
const SILENCE_MS = 45_000;
const READ_COMMANDS = new Set([51, 52, 101, 102, 105]);
function record(value: unknown): value is Record<string, unknown> { return typeof value === 'object' && value !== null && !Array.isArray(value); }
function accountProjection(raw: string, login: string): NativeAccount {
  const value: unknown = JSON.parse(raw);
  if (!record(value)) throw new Error('Invalid account');
  const row: Record<string, unknown> = value;
  if (row.login !== login || typeof row.server !== 'string' || !row.server || row.server.length > 254 || (row.mode !== 'demo' && row.mode !== 'contest' && row.mode !== 'real') || typeof row.read_only !== 'boolean') throw new Error('Invalid account identity');
  const number = (field: string): number => { const value = row[field]; if (typeof value !== 'number' || !Number.isFinite(value)) throw new Error('Invalid account value'); return value; };
  const integer = (field: string): number => { const value = number(field); if (!Number.isInteger(value) || value < -2147483648 || value > 2147483647) throw new Error('Invalid account integer'); return value; };
  return { login, server: row.server, mode: row.mode, read_only: row.read_only, balance: number('balance'), credit: number('credit'), blocked: number('blocked'), leverage: integer('leverage'), trade_flags: integer('trade_flags') };
}
function randomness(length: number): Uint8Array<ArrayBuffer> {
  try { return globalThis.crypto.getRandomValues(new Uint8Array(length)); }
  catch { throw problem('Secure browser randomness is unavailable for native authentication.'); }
}
function word(bytes: Uint8Array, size: 2 | 4): number {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return size === 2 ? view.getUint16(0, true) : view.getUint32(0, true);
}
const sessionErrors = new WeakSet<Error>();
const unsent = new WeakSet<Error>();
/** True when a trade was refused here, before anything left for the broker. */
export function tradeNotSent(error: unknown): boolean { return error instanceof Error && unsent.has(error); }
/** An error for a trade that was certainly not sent, or was turned down for good. */
export function refusedHere(message: string): Problem { const error = problem(message); unsent.add(error); return error; }
function problem(message: string): Problem { const error = new Problem(message); sessionErrors.add(error); return error; }
function sanitized(error: unknown, phase: Phase): Error {
  if (error instanceof Error && sessionErrors.has(error)) return error;
  if (error instanceof DOMException && error.name === 'AbortError') return new DOMException('The native session was cancelled.', 'AbortError');
  if (error instanceof Problem && error.message === 'The native packet read timed out. Reconnect before reading the account.') return problem('The native account stream timed out. Reconnect before reading the account.');
  if (typeof error === 'string' && error.includes('certificate authentication is unsupported')) return problem('This native account requires certificate authentication, which this browser read session does not support.');
  return problem(phase === 'connection' ? 'The native broker connection failed. Check Direct Sockets permission and the broker address.' : `The native broker ${phase === 'sync' ? 'synchronization' : 'session'} reply was refused. Reconnect before reading the account.`);
}

/**
 * How far a login got before it failed. `unreachable`: nothing that proves the
 * password was sent, so another of the broker's access points may be tried.
 * `refused`: the broker said no to the login; repeating it anywhere can get
 * the account locked. `account`: logged in, but the account did not open.
 */
export type LoginFailure = 'unreachable' | 'refused' | 'account';
const loginFailures = new WeakMap<Error, LoginFailure>();
/** Marks how far the login behind this error got. */
export function failedAt<E extends Error>(error: E, failure: LoginFailure): E { loginFailures.set(error, failure); return error; }
export function loginFailure(error: unknown): LoginFailure | undefined {
  return error instanceof Error ? loginFailures.get(error) : undefined;
}

/** Browser-owned read-only TCP session. Never installs or arms a trading provider. */
export class BrowserNativeSession {
  private phase: Phase = 'connection';
  /** The last step a login started, kept after a failure closes the session. */
  private reached: Phase = 'connection';
  private socket: InstalledNativeSocket | undefined;
  private current: NativeAccount | undefined;
  private baseline: NativeReadSnapshot | undefined;
  private book: NativeLiveBook | undefined;
  private prices: NativeQuotePrices | undefined;
  private readonly controller = new AbortController();
  private readonly pending = new Map<number, Pending>();
  private readonly pendingTrades = new Map<number, { resolve(res: NativeTradeResult): void; reject(err: unknown): void; cleanup(): void }>();
  /** From the clock, so an answer to an order of an earlier session is never taken for a new one. */
  private nextTradeId = Math.floor(Date.now() / 1000) % 2_000_000_000 + 1;
  /** Orders whose answer did not come in time; it may still. */
  private readonly lateTrades = new Map<number, (row: NativeTradeResult) => void>();
  private stopKeepalive: (() => void) | undefined;
  /** Frames are numbered and enciphered in order, so each is made at its turn to be written. */
  private lane: Promise<void> = Promise.resolve();
  private bookStale = false;
  private pricesStale = false;
  private readonly listeners = new Set<(frame: NativePacket) => unknown>();
  private startupTimer: ReturnType<typeof setTimeout> | undefined;
  private closing: Promise<void> | undefined;
  private error: Error = problem('The native read session is closed.');
  private rejectTerminated!: (error: unknown) => void;
  private readonly terminated = new Promise<never>((_, reject) => { this.rejectTerminated = reject; });
  private readonly abort = () => { void this.stop(new DOMException('The native session was cancelled.', 'AbortError')); };
  private constructor(private readonly codec: NativeReadSessionCodec, private readonly login: string, private readonly timeoutMs: number, private readonly signal: AbortSignal | undefined) {
    void this.terminated.catch(() => undefined);
    signal?.addEventListener('abort', this.abort, { once: true });
    if (signal?.aborted) this.abort();
  }
  static async connect(options: {
    host: string; port: number; login: string; password: string; profileJson: string; otp?: string;
    createCodec(login: string, password: string, profileJson: string): NativeReadSessionCodec;
    createDecoder(): NativeFrameCodec; signal?: AbortSignal; timeoutMs?: number; tunnelConnect?: NativeTunnelConnector;
  }): Promise<BrowserNativeSession> {
    const capability = nativeSocketCapability();
    if (!capability.available && !options.tunnelConnect) throw problem(capability.reason);
    const timeout = options.timeoutMs ?? 20_000;
    if (!Number.isFinite(timeout) || timeout <= 0) throw problem('Choose a positive native session timeout.');
    if (options.signal?.aborted) throw new DOMException('The native session was cancelled.', 'AbortError');
    // Verify entropy and the profile before dialing. The class retains neither password nor OTP.
    const helloNonce = randomness(1)[0] ?? 0;
    const helloRandom = word(randomness(4), 4);
    let codec: NativeReadSessionCodec;
    try { codec = options.createCodec(options.login, options.password, options.profileJson); }
    catch { throw problem('The native login or compatibility profile is invalid.'); }
    const session = new BrowserNativeSession(codec, options.login, timeout, options.signal);
    try {
      if (session.phase === 'closed') throw session.error;
      session.startupTimer = setTimeout(() => { void session.stop(problem(`Native ${session.phase} timed out. Reconnect before reading the account.`)); }, timeout);
      const socket = await InstalledNativeSocket.connect({ host: options.host, port: options.port, createDecoder: options.createDecoder, signal: session.controller.signal, timeoutMs: timeout, ...(options.tunnelConnect ? { tunnelConnect: options.tunnelConnect } : {}) });
      if (session.controller.signal.aborted) { await socket.close(); throw session.error; }
      session.socket = socket;
      await session.advance('hello', 'challenge', () => codec.hello(helloNonce, helloRandom));
      await session.advance('auth', 'authenticated', () => codec.auth(randomness(16), word(randomness(2), 2), options.otp));
      await session.advance('sync', 'ready', () => codec.sync(Math.floor(Date.now() / 1000)));
      session.current = accountProjection(codec.account_json(), options.login);
      session.baseline = nativeReadSnapshot(JSON.parse(codec.initial_snapshot_json()),'native_initial_snapshot');
      session.book = nativeLiveBook(JSON.parse(codec.live_book_json()),'native_observed_book');
      session.prices = nativeQuotePrices(JSON.parse(codec.quote_prices_json()),'native_quote_prices');
      if (session.baseline.account.login !== options.login) throw problem('The native synchronization account does not match this session.');
      session.phase = 'ready'; clearTimeout(session.startupTimer); session.startupTimer = undefined;
      session.stopKeepalive = steadyTimer(KEEPALIVE_MS, () => { void session.ping().catch(() => undefined); });
      void session.pump();
      return session;
    } catch (error) {
      await session.stop(sanitized(error, session.phase));
      if (session.error.name !== 'AbortError') failedAt(session.error, session.reached === 'connection' || session.reached === 'hello' ? 'unreachable' : session.reached === 'auth' ? 'refused' : 'account');
      throw session.error;
    }
  }
  private async advance(phase: 'hello' | 'auth' | 'sync', readyPhase: string, request: () => Uint8Array): Promise<void> {
    this.phase = this.reached = phase;
    const socket = this.socket;
    if (!socket) throw problem('The native connection is unavailable.');
    const operation = (async () => {
      await socket.write(request(), this.controller.signal);
      while (this.codec.phase !== readyPhase) {
        const packet = await socket.read(this.controller.signal);
        if (!packet || this.phase === 'closed') throw problem('The native broker closed before account verification.');
        this.codec.accept(packet);
      }
    })();
    await Promise.race([operation, this.terminated]);
  }
  get connected(): boolean { return this.phase === 'ready' && this.socket?.connected === true; }
  get account(): NativeAccount {
    if (!this.connected || !this.current) throw this.error;
    return { ...this.current };
  }
  /** Initial records only. Unknown section completeness never becomes a verified empty book. */
  get initialSnapshot(): NativeReadSnapshot {
    if (!this.connected || !this.baseline) throw this.error;
    return structuredClone(this.baseline);
  }
  get liveBook(): NativeLiveBook {
    if (!this.connected || !this.book) throw this.error;
    if (this.bookStale) {
      try { this.book = nativeLiveBook(JSON.parse(this.codec.live_book_json()),'native_observed_book'); this.bookStale = false; }
      catch (error) { void this.stop(sanitized(error, this.phase)); throw this.error; }
    }
    return structuredClone(this.book);
  }
  get quotePrices(): NativeQuotePrices {
    if (!this.connected || !this.prices) throw this.error;
    if (this.pricesStale) {
      try { this.prices = nativeQuotePrices(JSON.parse(this.codec.quote_prices_json()),'native_quote_prices'); this.pricesStale = false; }
      catch (error) { void this.stop(sanitized(error, this.phase)); throw this.error; }
    }
    return structuredClone(this.prices);
  }
  private desk<K extends 'desk_snapshot_json' | 'desk_follow' | 'take_desk_ticks_json' | 'quote_subscription'>(name: K): NonNullable<NativeReadSessionCodec[K]> {
    if (!this.connected) throw this.error;
    const run = this.codec[name];
    if (!run) throw problem('This native WASM module cannot value an account.');
    return run as NonNullable<NativeReadSessionCodec[K]>;
  }
  /** The account in its own money and UTC times, as JSON. What cannot be worked out is said, and the session stays open. */
  deskSnapshot(only: string[]): string {
    const read = this.desk('desk_snapshot_json');
    try { return read(Date.now(), only); }
    catch (error) { throw problem(`Your account could not be worked out: ${typeof error === 'string' ? error : 'the broker sent something unexpected'}.`); }
  }
  /** Prices that moved since the last call, as JSON. */
  deskTicks(): string { return this.desk('take_desk_ticks_json')(); }
  followIds(names: string[]): Int32Array { return this.desk('desk_follow')(names); }
  /** Replaces the list of markets the broker sends prices for. It answers with prices, not with a reply. */
  async follow(ids: Int32Array): Promise<void> {
    const body = this.desk('quote_subscription')(ids);
    await this.write(() => this.codec.read(105, body));
  }
  /** Writes one frame at its turn. `encode` runs only when nothing else is being written. */
  private write(encode: () => Uint8Array): Promise<void> {
    const turn = this.lane.then(async () => {
      if (!this.connected) throw this.error;
      let bytes: Uint8Array;
      try { bytes = encode(); }
      catch (error) { if (tradeNotSent(error)) throw error; await this.stop(sanitized(error, this.phase)); throw this.error; }
      try { await this.socket?.write(bytes); }
      catch (error) { await this.stop(sanitized(error, this.phase)); throw this.error; }
    });
    this.lane = turn.catch(() => undefined);
    return turn;
  }
  subscribe(listener: (frame: NativePacket) => unknown): () => void {
    if (!this.connected) throw this.error;
    this.listeners.add(listener); return () => this.listeners.delete(listener);
  }
  private async pump(): Promise<void> {
    try {
      while (this.phase === 'ready') {
        const packet = await this.socket?.read(this.controller.signal, SILENCE_MS);
        if (this.phase !== 'ready') return;
        if (!packet) throw problem('The native broker closed the account stream.');
        const frame = this.codec.accept(packet);
        if (!frame) continue;
        if (frame.command === 55) {
          this.current = accountProjection(this.codec.account_json(), this.login);
          this.bookStale = true;
          const rawResults = this.codec.take_trade_results_json?.();
          if (rawResults) {
            try {
              const rows = JSON.parse(rawResults) as NativeTradeResult[];
              for (const row of rows) {
                const waiter = this.pendingTrades.get(row.request_id);
                if (waiter) {
                  this.pendingTrades.delete(row.request_id);
                  waiter.cleanup();
                  waiter.resolve(row);
                } else {
                  const late = this.lateTrades.get(row.request_id);
                  this.lateTrades.delete(row.request_id);
                  late?.(row);
                }
              }
            } catch { /* ignore malformed trade result json */ }
          }
        }
        if (frame.command === 55 || frame.command === 50 || frame.command === 51) {
          this.pricesStale = true;
        }
        const pending = this.pending.get(frame.command);
        if (pending && pending.sequence === frame.sequence) { this.pending.delete(frame.command); pending.cleanup(); pending.resolve({ ...frame, body: frame.body.slice() }); }
        for (const listener of this.listeners) {
          try { void Promise.resolve(listener({ ...frame, body: frame.body.slice() })).catch(() => undefined); } catch { /* An observer cannot invalidate the authenticated transport. */ }
          if (this.phase !== 'ready') break;
        }
      }
    } catch (error) { await this.stop(sanitized(error, this.phase)); }
  }
  /**
   * One request and its reply. `quiet` is for a read the session can do
   * without: when no reply comes, or it is no longer wanted, only that read
   * fails and the account stays connected.
   */
  async read(command: number, body: Uint8Array = new Uint8Array(), signal?: AbortSignal, quiet = false): Promise<NativePacket> {
    if (!this.connected) throw this.error;
    if (!Number.isInteger(command) || !READ_COMMANDS.has(command) || body.length > 16 * 1024 * 1024) {
      await this.stop(problem('This native session permits only bounded read-only requests.')); throw this.error;
    }
    const fail = (error: Error) => {
      if (!quiet) { void this.stop(error); return; }
      const waiting = this.pending.get(command);
      if (waiting) { this.pending.delete(command); waiting.cleanup(); waiting.reject(error); }
    };
    const cancelled = () => new DOMException('The native read was cancelled.', 'AbortError');
    if (signal?.aborted) { if (quiet) throw cancelled(); await this.stop(cancelled()); throw this.error; }
    if (this.pending.has(command)) throw problem('A native request for this command is already in progress.');
    let take!: (frame: NativePacket) => void, refuse!: (error: unknown) => void;
    const reply = new Promise<NativePacket>((resolve, reject) => { take = resolve; refuse = reject; });
    // Attach rejection handling before the transport write can synchronously fail.
    void reply.catch(() => undefined);
    const abort = () => fail(cancelled());
    const timer = setTimeout(() => fail(problem('The native read reply timed out. Reconnect before issuing another request.')), this.timeoutMs);
    signal?.addEventListener('abort', abort, { once: true });
    const waiting: Pending = { sequence: -1, resolve: take, reject: refuse, cleanup: () => { clearTimeout(timer); signal?.removeEventListener('abort', abort); } };
    this.pending.set(command, waiting);
    void this.write(() => {
      const bytes = this.codec.read(command, body);
      waiting.sequence = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint16(5, true);
      return bytes;
    }).catch(() => undefined);
    return reply;
  }
  /**
   * Sends one trade, once. `tradeNotSent` tells a refusal made here from an
   * answer that never came; for the latter `late` still hears it if it does.
   */
  async sendTrade(command: NativeTradeCommand, bid: number, ask: number, signal?: AbortSignal, late?: (row: NativeTradeResult) => void): Promise<NativeTradeResult> {
    if (!this.connected) throw refusedHere(this.error.message);
    const trade = this.codec.trade;
    if (!trade) throw refusedHere('This native WASM module does not support client trade framing.');
    if (this.current?.read_only) throw refusedHere('This broker login is investor/read-only and cannot send trades.');
    if (signal?.aborted) throw new DOMException('The trade was cancelled.', 'AbortError');
    const requestId = this.nextTradeId++;
    let framed = false;
    let take!: (row: NativeTradeResult) => void, refuse!: (error: unknown) => void;
    const answer = new Promise<NativeTradeResult>((resolve, reject) => { take = resolve; refuse = reject; });
    void answer.catch(() => undefined);
    const giveUp = (error: unknown) => {
      const waiting = this.pendingTrades.get(requestId);
      if (!waiting) return;
      this.pendingTrades.delete(requestId); waiting.cleanup();
      if (framed && late) this.lateTrades.set(requestId, late);
      waiting.reject(error);
    };
    const abort = () => giveUp(new DOMException('The trade confirmation wait was cancelled.', 'AbortError'));
    const timer = setTimeout(() => giveUp(framed
      ? problem('Trade sent to broker, but confirmation timed out. Check your positions before retrying.')
      : refusedHere('The connection to your broker was busy, so the trade was not sent.')), this.timeoutMs);
    signal?.addEventListener('abort', abort, { once: true });
    this.pendingTrades.set(requestId, { resolve: take, reject: refuse, cleanup: () => { clearTimeout(timer); signal?.removeEventListener('abort', abort); } });
    void this.write(() => {
      // Given up on while it waited its turn: it must not go out now.
      if (!this.pendingTrades.has(requestId)) throw refusedHere('The trade was not sent.');
      let bytes: Uint8Array;
      try { bytes = trade(requestId, JSON.stringify(command), bid, ask); }
      catch (error) { throw refusedHere(typeof error === 'string' ? error : error instanceof Error ? error.message : 'Trade refused before sending.'); }
      framed = true;
      return bytes;
    }).catch(error => giveUp(framed || tradeNotSent(error) ? error : refusedHere('The connection to your broker closed before the trade was sent.')));
    return answer;
  }
  async ping(signal?: AbortSignal): Promise<void> {
    if (!this.connected) throw this.error;
    if (signal?.aborted) { await this.stop(new DOMException('The native ping was cancelled.', 'AbortError')); throw this.error; }
    await this.write(() => this.codec.read(10, new Uint8Array()));
  }
  private stop(error: Error): Promise<void> {
    if (this.closing) return this.closing;
    this.error = error; this.phase = 'closed'; this.stopKeepalive?.(); this.lateTrades.clear(); clearTimeout(this.startupTimer); this.startupTimer = undefined; this.signal?.removeEventListener('abort', this.abort);
    this.rejectTerminated(error); this.controller.abort();
    for (const pending of this.pending.values()) { pending.cleanup(); pending.reject(error); }
    for (const pending of this.pendingTrades.values()) { pending.cleanup(); pending.reject(error); }
    this.pendingTrades.clear();
    this.pending.clear(); this.listeners.clear(); this.current = undefined; this.baseline = undefined; this.book = undefined; this.prices = undefined;
    try { this.codec.close(); } catch { /* Cleanup continues through every owned resource. */ }
    try { this.codec.free(); } catch { /* The socket still needs to close. */ }
    this.closing = this.socket?.close().catch(() => undefined) ?? Promise.resolve();
    return this.closing;
  }
  close(): Promise<void> { return this.stop(problem('The native read session was closed.')); }
}
