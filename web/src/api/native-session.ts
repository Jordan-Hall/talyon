import { Problem } from './http';
import { InstalledNativeSocket, nativeSocketCapability, type NativeTunnelConnector } from './native-socket';
import type { NativeFrameCodec, NativePacket } from './native-socket';
import {nativeReadSnapshot,type NativeReadSnapshot} from './native-snapshot';
import {nativeLiveBook,type NativeLiveBook} from './native-live-book';
import {nativeQuotePrices,type NativeQuotePrices} from './native-quote-prices';

export type NativeTradeCommand =
  | { type: 'market'; symbol: string; side: 'buy' | 'sell'; volume: number; sl?: number; tp?: number; comment?: string }
  | { type: 'modify_position'; ticket: number; sl: number; tp: number }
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
  close(): void;
  free(): void;
}
export type NativeAccount = Readonly<{ login: string; server: string; mode: 'demo' | 'contest' | 'real'; balance: number; credit: number; blocked: number; leverage: number; trade_flags: number; read_only: boolean }>;
type Phase = 'connection' | 'hello' | 'auth' | 'sync' | 'ready' | 'closed';
type Pending = { sequence: number; resolve(frame: NativePacket): void; reject(error: unknown): void; cleanup(): void };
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
  private nextTradeId = 1;
  private readonly listeners = new Set<(frame: NativePacket) => unknown>();
  private writing = false;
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
    return structuredClone(this.book);
  }
  get quotePrices(): NativeQuotePrices {
    if (!this.connected || !this.prices) throw this.error;
    return structuredClone(this.prices);
  }
  subscribe(listener: (frame: NativePacket) => unknown): () => void {
    if (!this.connected) throw this.error;
    this.listeners.add(listener); return () => this.listeners.delete(listener);
  }
  private async pump(): Promise<void> {
    try {
      while (this.phase === 'ready') {
        const packet = await this.socket?.read(this.controller.signal);
        if (this.phase !== 'ready') return;
        if (!packet) throw problem('The native broker closed the account stream.');
        const frame = this.codec.accept(packet);
        if (!frame) continue;
        if (frame.command === 55) {
          this.current = accountProjection(this.codec.account_json(), this.login);
          this.book = nativeLiveBook(JSON.parse(this.codec.live_book_json()),'native_observed_book');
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
                }
              }
            } catch { /* ignore malformed trade result json */ }
          }
        }
        if (frame.command === 55 || frame.command === 50 || frame.command === 51) {
          this.prices = nativeQuotePrices(JSON.parse(this.codec.quote_prices_json()),'native_quote_prices');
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
  async read(command: number, body: Uint8Array = new Uint8Array(), signal?: AbortSignal): Promise<NativePacket> {
    if (!this.connected) throw this.error;
    if (!Number.isInteger(command) || !READ_COMMANDS.has(command) || body.length > 16 * 1024 * 1024) {
      await this.stop(problem('This native session permits only bounded read-only requests.')); throw this.error;
    }
    if (signal?.aborted) { await this.stop(new DOMException('The native read was cancelled.', 'AbortError')); throw this.error; }
    if (this.writing || this.pending.has(command)) throw problem('A native request for this command or a socket write is already in progress.');
    let bytes: Uint8Array;
    try { bytes = this.codec.read(command, body); }
    catch (error) { await this.stop(sanitized(error, this.phase)); throw this.error; }
    const sequence = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint16(5, true);
    const reply = new Promise<NativePacket>((resolve, reject) => {
      const abort = () => { void this.stop(new DOMException('The native read was cancelled.', 'AbortError')); };
      const timer = setTimeout(() => { void this.stop(problem('The native read reply timed out. Reconnect before issuing another request.')); }, this.timeoutMs);
      signal?.addEventListener('abort', abort, { once: true });
      this.pending.set(command, { sequence, resolve, reject, cleanup: () => { clearTimeout(timer); signal?.removeEventListener('abort', abort); } });
    });
    // Attach rejection handling before the transport write can synchronously fail.
    void reply.catch(() => undefined);
    this.writing = true;
    try { await this.socket?.write(bytes, signal); }
    catch (error) { await this.stop(sanitized(error, this.phase)); }
    finally { this.writing = false; }
    return reply;
  }
  async sendTrade(command: NativeTradeCommand, bid: number, ask: number, signal?: AbortSignal): Promise<NativeTradeResult> {
    if (!this.connected) throw this.error;
    if (!this.codec.trade) throw problem('This native WASM module does not support client trade framing.');
    if (this.current?.read_only) throw problem('This broker login is investor/read-only and cannot send trades.');
    if (signal?.aborted) throw new DOMException('The trade was cancelled.', 'AbortError');
    if (this.writing) throw problem('A native socket write is already in progress.');
    const requestId = this.nextTradeId++;
    let bytes: Uint8Array;
    try {
      bytes = this.codec.trade(requestId, JSON.stringify(command), bid, ask);
    } catch (err) {
      const msg = typeof err === 'string' ? err : err instanceof Error ? err.message : 'Trade refused before sending.';
      throw problem(msg);
    }
    const resultPromise = new Promise<NativeTradeResult>((resolve, reject) => {
      const abort = () => {
        this.pendingTrades.delete(requestId);
        reject(new DOMException('The trade confirmation wait was cancelled.', 'AbortError'));
      };
      const timer = setTimeout(() => {
        this.pendingTrades.delete(requestId);
        reject(problem('Trade sent to broker, but confirmation timed out. Check your positions before retrying.'));
      }, this.timeoutMs);
      signal?.addEventListener('abort', abort, { once: true });
      this.pendingTrades.set(requestId, {
        resolve,
        reject,
        cleanup: () => {
          clearTimeout(timer);
          signal?.removeEventListener('abort', abort);
        },
      });
    });
    void resultPromise.catch(() => undefined);
    this.writing = true;
    try {
      await this.socket?.write(bytes, signal);
    } catch (error) {
      const w = this.pendingTrades.get(requestId);
      if (w) {
        this.pendingTrades.delete(requestId);
        w.cleanup();
      }
      await this.stop(sanitized(error, this.phase));
      throw this.error;
    } finally {
      this.writing = false;
    }
    return resultPromise;
  }
  async ping(signal?: AbortSignal): Promise<void> {
    if (!this.connected) throw this.error;
    if (this.writing) throw problem('A native socket write is already in progress.');
    if (signal?.aborted) { await this.stop(new DOMException('The native ping was cancelled.', 'AbortError')); throw this.error; }
    this.writing = true;
    try { await this.socket?.write(this.codec.read(10, new Uint8Array()), signal); }
    catch (error) { await this.stop(sanitized(error, this.phase)); throw this.error; }
    finally { this.writing = false; }
  }
  private stop(error: Error): Promise<void> {
    if (this.closing) return this.closing;
    this.error = error; this.phase = 'closed'; clearTimeout(this.startupTimer); this.startupTimer = undefined; this.signal?.removeEventListener('abort', this.abort);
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
