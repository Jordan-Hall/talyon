import { Problem } from './http';

export interface NativePacketCodec {
  readonly command: number; readonly sequence: number; readonly flags: number; readonly body: Uint8Array;
  free(): void;
}
export interface NativeFrameCodec {
  feed(raw: Uint8Array): number;
  next(): NativePacketCodec | undefined;
  finish(): void; close(): void; free(): void;
}
export type NativePacket = { command: number; sequence: number; flags: number; body: Uint8Array };
type DirectSocket = { opened: Promise<unknown>; closed: Promise<unknown>; close(): Promise<unknown> };
type SocketStreams = { readable: ReadableStream<Uint8Array>; writable: WritableStream<BufferSource> };
const UNSUPPORTED = 'Native MT5 TCP requires an installed Chrome Isolated Web App with Direct Sockets permission. This browser context cannot open it.';
const CONNECTION_ERROR = 'The installed app could not open the native broker socket. Check its Direct Sockets permission and broker address.';
function record(value: unknown): value is Record<string, unknown> { return typeof value === 'object' && value !== null; }
function socket(value: unknown): value is DirectSocket {
  return record(value) && value.opened instanceof Promise && value.closed instanceof Promise && typeof value.close === 'function';
}
function streams(value: unknown): value is SocketStreams {
  return record(value) && value.readable instanceof ReadableStream && value.writable instanceof WritableStream && !value.readable.locked && !value.writable.locked;
}
function settle(action: () => unknown): Promise<unknown> {
  try { return Promise.resolve(action()); } catch (error) { return Promise.reject(error); }
}
export function nativeSocketCapability(): { available: boolean; reason: string } {
  const location: unknown = Reflect.get(globalThis, 'location');
  const available = record(location) && location.protocol === 'isolated-app:' && Reflect.get(globalThis, 'isSecureContext') === true && globalThis.crossOriginIsolated === true && typeof Reflect.get(globalThis, 'TCPSocket') === 'function';
  return { available, reason: available ? '' : UNSUPPORTED };
}

export type NativeTunnelConnector = (host: string, port: number, signal?: AbortSignal) => Promise<string>;

/** Adapts a zero-knowledge blind binary WebSocket relay into the same DirectSocket/streams shape
 *  so regular browsers run the exact same end-to-end encrypted mt5-native WASM codec as IWA. */
function openBlindTunnelSocket(wsUrl: string): DirectSocket {
  const ws = new WebSocket(wsUrl);
  ws.binaryType = 'arraybuffer';
  let closedResolve!: () => void;
  let closedReject!: (err: unknown) => void;
  const closed = new Promise<void>((res, rej) => {
    closedResolve = res;
    closedReject = rej;
  });
  let openedDone = false;
  const opened = new Promise<SocketStreams>((resolve, reject) => {
    let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
    const readable = new ReadableStream<Uint8Array>({
      start(controller) {
        streamController = controller;
      },
      cancel() {
        try { ws.close(); } catch { /* ignore */ }
      },
    });
    const writable = new WritableStream<BufferSource>({
      write(chunk) {
        if (ws.readyState !== WebSocket.OPEN) {
          throw new Problem('The encrypted broker tunnel is closed.');
        }
        ws.send(chunk);
      },
      close() {
        try { ws.close(); } catch { /* ignore */ }
      },
      abort() {
        try { ws.close(); } catch { /* ignore */ }
      },
    });
    ws.addEventListener('open', () => {
      openedDone = true;
      resolve({ readable, writable });
    });
    ws.addEventListener('message', (event) => {
      if (event.data instanceof ArrayBuffer && streamController) {
        streamController.enqueue(new Uint8Array(event.data));
      }
    });
    ws.addEventListener('error', () => {
      const err = new Problem('The encrypted broker tunnel could not connect.');
      if (!openedDone) reject(err);
      try { streamController?.error(err); } catch { /* ignore */ }
      closedReject(err);
    });
    ws.addEventListener('close', () => {
      if (!openedDone) reject(new Problem('The encrypted broker tunnel closed during connect.'));
      try { streamController?.close(); } catch { /* ignore */ }
      closedResolve();
    });
  });
  return {
    opened,
    closed,
    close: () => {
      try { ws.close(); } catch { /* ignore */ }
      return closed.catch(() => undefined);
    },
  };
}

/** Installed-app or blind-tunnel byte transport and framing only; all crypto stays in client WASM. */
export class InstalledNativeSocket {
  private reader: ReadableStreamDefaultReader<Uint8Array> | undefined;
  private writer: WritableStreamDefaultWriter<BufferSource> | undefined;
  private stopped = false;
  private ended = false;
  private error: Error = new Problem('The native broker socket is closed.');
  private closing: Promise<void> | undefined;
  private reading = false;
  private writing = false;
  private buffered: Uint8Array | undefined;
  private offset = 0;
  private peerClosed = false;
  private rejectTerminated!: (error: unknown) => void;
  private readonly terminated = new Promise<never>((_, reject) => { this.rejectTerminated = reject; });
  private readonly abort = () => { void this.stop(new DOMException('The native socket was cancelled.', 'AbortError')); };
  private constructor(private readonly connection: DirectSocket, private readonly codec: NativeFrameCodec, private readonly signal: AbortSignal | undefined, private readonly timeoutMs: number) {
    signal?.addEventListener('abort', this.abort, { once: true });
    void this.terminated.catch(() => undefined);
    // A read EOF owns graceful shutdown. Errors still terminate pending reads.
    void connection.closed.then(() => { this.peerClosed = true; }, () => this.stop(new Problem('The native broker socket failed. Reconnect before reading the account.')));
  }
  static async connect(options: { host: string; port: number; createDecoder(): NativeFrameCodec; signal?: AbortSignal; timeoutMs?: number; tunnelConnect?: NativeTunnelConnector }): Promise<InstalledNativeSocket> {
    const directAvailable = nativeSocketCapability().available;
    if (!directAvailable && !options.tunnelConnect) throw new Problem(UNSUPPORTED);
    if (!options.host || options.host.length > 253 || /[\s\p{Cc}/@?#]/u.test(options.host) || !Number.isInteger(options.port) || options.port < 1 || options.port > 65535) throw new Problem('Choose a broker host and TCP port from 1 to 65535.');
    const timeout = options.timeoutMs ?? 20_000;
    if (!Number.isFinite(timeout) || timeout <= 0) throw new Problem('Choose a positive native connection timeout.');
    if (options.signal?.aborted) throw new DOMException('The native socket was cancelled.', 'AbortError');
    const decoder = options.createDecoder();
    let value: unknown;
    try {
      if (directAvailable) {
        value = Reflect.construct(Reflect.get(globalThis, 'TCPSocket'), [options.host, options.port, { noDelay: true }]);
      } else {
        const wsUrl = await options.tunnelConnect!(options.host, options.port, options.signal);
        value = openBlindTunnelSocket(wsUrl);
      }
    } catch (err) {
      decoder.close(); decoder.free();
      throw err instanceof Problem || err instanceof DOMException ? err : new Problem(CONNECTION_ERROR);
    }
    if (!socket(value)) { decoder.close(); decoder.free(); throw new Problem('The installed browser returned an invalid Direct Sockets interface.'); }
    const transport = new InstalledNativeSocket(value, decoder, options.signal, timeout);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const failed = new Promise<never>((_, reject) => {
        timer = setTimeout(() => { const error = new Problem('The native broker connection timed out.'); void transport.stop(error); reject(error); }, timeout);
      });
      // Cancellation must reject immediately even if opened never settles.
      const aborted = new Promise<never>((_, reject) => {
        transport.openRejected = reject;
        if (transport.stopped || options.signal?.aborted) { transport.abort(); reject(transport.error); }
      });
      const opened = await Promise.race([value.opened, failed, aborted]);
      if (transport.stopped || transport.peerClosed) throw transport.error;
      if (!streams(opened)) throw new Problem('The installed browser returned invalid native socket streams.');
      transport.reader = opened.readable.getReader(); transport.writer = opened.writable.getWriter();
      return transport;
    } catch (error) {
      await transport.stop(error instanceof Problem || error instanceof DOMException ? error : new Problem(CONNECTION_ERROR));
      throw transport.error;
    } finally { clearTimeout(timer); transport.openRejected = undefined; }
  }
  private openRejected: ((error: unknown) => void) | undefined;
  get connected(): boolean { return !this.stopped && !this.peerClosed && this.reader !== undefined; }
  private packet(): NativePacket | undefined {
    const value = this.codec.next();
    if (!value) return undefined;
    try { return { command: value.command, sequence: value.sequence, flags: value.flags, body: value.body.slice() }; }
    finally { value.free(); }
  }
  /** `silenceMs`: how long the broker may say nothing before the connection counts as dead. */
  async read(signal?: AbortSignal, silenceMs = this.timeoutMs): Promise<NativePacket | null> {
    if (this.ended) return null;
    if (this.stopped || !this.reader) throw this.error;
    if (this.reading) throw new Problem('A native packet read is already in progress.');
    if (signal?.aborted) throw new DOMException('The native read was cancelled.', 'AbortError');
    this.reading = true;
    const abort = () => { void this.stop(new DOMException('The native read was cancelled.', 'AbortError')); };
    signal?.addEventListener('abort', abort, { once: true });
    const timer = setTimeout(() => { void this.stop(new Problem('The native packet read timed out. Reconnect before reading the account.')); }, silenceMs);
    try {
      while (!this.stopped) {
        const queued = this.packet(); if (queued) return queued;
        if (this.buffered) {
          const end = Math.min(this.offset + 1024, this.buffered.length);
          this.codec.feed(this.buffered.subarray(this.offset, end)); this.offset = end;
          if (end === this.buffered.length) { this.buffered = undefined; this.offset = 0; }
          continue;
        }
        const next = await Promise.race([this.reader.read(), this.terminated]);
        if (this.stopped) throw this.error;
        if (next.done) { this.codec.finish(); this.ended = true; await this.stop(new Problem('The native broker closed the stream.')); return null; }
        if (!(next.value instanceof Uint8Array) || next.value.length > 16 * 1024 * 1024 + 9) throw new Problem('The native broker returned invalid or oversized byte data.');
        if (next.value.length) this.buffered = next.value;
      }
      throw this.error;
    } catch (error) {
      void this.stop(error instanceof Problem || error instanceof DOMException ? error : new Problem('The native broker sent an invalid or incomplete frame.'));
      throw this.error;
    } finally { clearTimeout(timer); signal?.removeEventListener('abort', abort); this.reading = false; }
  }
  async write(bytes: Uint8Array, signal?: AbortSignal): Promise<void> {
    if (this.stopped || this.peerClosed || !this.writer) throw this.error;
    if (this.writing) throw new Problem('A native socket write is already in progress.');
    if (signal?.aborted) throw new DOMException('The native write was cancelled.', 'AbortError');
    if (!bytes.length || bytes.length > 16 * 1024 * 1024 + 9) throw new Problem('The native socket write exceeds its byte limit.');
    this.writing = true;
    const abort = () => { void this.stop(new DOMException('The native write was cancelled.', 'AbortError')); };
    signal?.addEventListener('abort', abort, { once: true });
    const timer = setTimeout(() => { void this.stop(new Problem('The native byte write timed out. Reconnect before continuing.')); }, this.timeoutMs);
    try { await Promise.race([this.writer.write(Uint8Array.from(bytes)), this.terminated]); if (this.stopped) throw this.error; }
    catch (error) { void this.stop(error instanceof DOMException ? error : new Problem('The native socket write could not be confirmed.')); throw this.error; }
    finally { clearTimeout(timer); signal?.removeEventListener('abort', abort); this.writing = false; }
  }
  close(): Promise<void> { return this.stop(new Problem('The native broker socket was closed.')); }
  private stop(error: Error): Promise<void> {
    if (this.closing) return this.closing;
    this.stopped = true; this.error = error; this.openRejected?.(error);
    this.rejectTerminated(error);
    this.signal?.removeEventListener('abort', this.abort);
    this.codec.close(); this.codec.free();
    this.buffered = undefined;
    this.closing = (async () => {
      const cancelled = settle(() => this.reader?.cancel()); const aborted = settle(() => this.writer?.abort());
      const releaseReader = settle(() => this.reader?.releaseLock()); const releaseWriter = settle(() => this.writer?.releaseLock());
      // Release stream locks before TCPSocket.close(), as required by its API.
      await Promise.allSettled([cancelled, aborted, releaseReader, releaseWriter, settle(() => this.connection.close())]);
    })();
    return this.closing;
  }
}
