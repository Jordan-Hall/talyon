import { Problem } from './http';

export interface WebTermFrame {
  readonly command: number;
  readonly code: number;
  readonly body: Uint8Array;
  free(): void;
}
/** Exact wasm-bindgen session ABI. Secrets and wire validation belong to Rust. */
export interface WebTermSessionCodec {
  auth_request(): Uint8Array;
  accept_auth(raw: Uint8Array): void;
  login_request(login: string, password: string, server: string): Uint8Array;
  accept_login(raw: Uint8Array): void;
  decode(raw: Uint8Array): WebTermFrame;
  encode_read(command: number, body: Uint8Array): Uint8Array;
  encode_trade?(body: Uint8Array): Uint8Array;
  close(): void;
  free(): void;
}
export type ReadFrame = { command: number; code: number; body: Uint8Array };
type Pending = { resolve(frame: ReadFrame): void; reject(error: unknown): void; cleanup(): void };
type Phase = 'connection' | 'session auth' | 'account login' | 'ready' | 'closed';
const READ_COMMANDS = new Set([3, 4, 5, 7, 11, 18, 34, 51]);
const CONNECTION_ERROR = 'The browser could not connect to the broker. Its certificate must be trusted and the broker must accept this application’s Origin.';

/** A read-only browser-owned WSS session. Never arms execution or sends trades. */
export class BrowserWebTerminalSession {
  private phase: Phase = 'connection';
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly pending = new Map<number, Pending>();
  private readonly listeners = new Set<(frame: ReadFrame) => void>();
  private readonly socket: WebSocket;
  private password: string;
  private readonly ready: Promise<void>;
  private resolveReady!: () => void;
  private rejectReady!: (error: unknown) => void;
  private readonly abort = () => this.stop(new DOMException('The connection was cancelled.', 'AbortError'));

  private constructor(
    endpoint: string,
    private readonly login: string,
    password: string,
    private readonly server: string,
    private readonly codec: WebTermSessionCodec,
    private readonly signal: AbortSignal | undefined,
    private readonly timeoutMs: number,
    socketFactory: (endpoint: string) => WebSocket,
  ) {
    this.password = password;
    this.ready = new Promise<void>((resolve, reject) => { this.resolveReady = resolve; this.rejectReady = reject; });
    this.socket = socketFactory(endpoint);
    this.socket.binaryType = 'arraybuffer';
    this.socket.addEventListener('open', this.open);
    this.socket.addEventListener('message', this.message);
    this.socket.addEventListener('error', this.error);
    this.socket.addEventListener('close', this.disconnected);
    signal?.addEventListener('abort', this.abort, { once: true });
    this.deadline();
    if (signal?.aborted) this.abort();
  }
  static async connect(options: {
    endpoint: string; login: string; password: string; server: string;
    createCodec(): WebTermSessionCodec; signal?: AbortSignal; timeoutMs?: number;
    socketFactory?: (endpoint: string) => WebSocket;
  }): Promise<BrowserWebTerminalSession> {
    let url: URL;
    try { url = new URL(options.endpoint); }
    catch { throw new Problem('Choose a valid secure broker WebTerminal endpoint.'); }
    if (url.protocol !== 'wss:' || url.username || url.password || url.hash) throw new Problem('Choose a secure broker WebTerminal endpoint without URL credentials.');
    const timeout = options.timeoutMs ?? 20_000;
    if (!Number.isFinite(timeout) || timeout <= 0) throw new Problem('Choose a positive connection timeout.');
    if (options.signal?.aborted) throw new DOMException('The connection was cancelled.', 'AbortError');
    const codec = options.createCodec();
    let session: BrowserWebTerminalSession;
    try {
      session = new BrowserWebTerminalSession(url.href, options.login, options.password, options.server, codec, options.signal, timeout, options.socketFactory ?? (endpoint => new WebSocket(endpoint)));
    } catch {
      codec.close(); codec.free(); throw new Problem(CONNECTION_ERROR);
    }
    await session.ready;
    return session;
  }
  private deadline(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.stop(new Problem(`WebTerminal ${this.phase} timed out. Reconnect before reading the account.`)), this.timeoutMs);
  }
  private readonly open = () => {
    if (this.phase !== 'connection') return;
    this.phase = 'session auth'; this.deadline();
    try { this.socket.send(Uint8Array.from(this.codec.auth_request())); }
    catch { this.stop(new Problem('WebTerminal session authentication could not start.')); }
  };
  private readonly message = (event: MessageEvent<unknown>) => {
    if (this.phase === 'closed') return;
    if (!(event.data instanceof ArrayBuffer)) { this.stop(new Problem('The broker sent an invalid WebTerminal packet.')); return; }
    const raw = new Uint8Array(event.data);
    try {
      if (this.phase === 'session auth') {
        this.codec.accept_auth(raw);
        this.phase = 'account login'; this.deadline();
        const request = this.codec.login_request(this.login, this.password, this.server);
        this.password = ''; this.socket.send(Uint8Array.from(request)); return;
      }
      if (this.phase === 'account login') {
        this.codec.accept_login(raw);
        this.phase = 'ready'; clearTimeout(this.timer); this.resolveReady(); return;
      }
      if (this.phase !== 'ready') throw new Error('Unexpected packet');
      const decoded = this.codec.decode(raw);
      let frame: ReadFrame;
      try { frame = { command: decoded.command, code: decoded.code, body: decoded.body.slice() }; }
      finally { decoded.free(); }
      const pending = this.pending.get(frame.command);
      if (pending) {
        this.pending.delete(frame.command); pending.cleanup();
        if (frame.code !== 0) pending.reject(new Problem(`WebTerminal read was rejected with code ${frame.code}.`));
        else pending.resolve(frame);
      }
      for (const listener of this.listeners) {
        // Observer failures cannot change the broker session's authority.
        try { listener(frame); } catch { /* No diagnostic may expose account packets or secrets. */ }
      }
    } catch { this.stop(new Problem(`WebTerminal ${this.phase} received an invalid or rejected response.`)); }
  };
  private readonly error = () => this.stop(new Problem(CONNECTION_ERROR));
  private readonly disconnected = () => this.stop(new Problem('The broker disconnected the WebTerminal session. Reconnect before reading the account.'));
  get connected(): boolean { return this.phase === 'ready'; }
  subscribe(listener: (frame: ReadFrame) => void): () => void {
    if (this.phase !== 'ready') throw new Problem('The WebTerminal session is disconnected.');
    this.listeners.add(listener); return () => this.listeners.delete(listener);
  }
  read(command: number, body = new Uint8Array(), signal?: AbortSignal): Promise<ReadFrame> {
    if (!READ_COMMANDS.has(command)) return Promise.reject(new Problem('This browser session permits read commands only.'));
    if (this.phase !== 'ready') return Promise.reject(new Problem('The WebTerminal session is disconnected.'));
    if (signal?.aborted) return Promise.reject(new DOMException('The read was cancelled.', 'AbortError'));
    if (this.pending.has(command)) return Promise.reject(new Problem('This WebTerminal read is already in progress.'));
    return new Promise((resolve, reject) => {
      // Responses carry only a command, so an aborted/timed-out read closes the
      // session instead of allowing a late answer to satisfy a later request.
      const abort = () => this.stop(new DOMException('The read was cancelled.', 'AbortError'));
      const timer = setTimeout(() => this.stop(new Problem('The WebTerminal read timed out. Reconnect before reading the account.')), this.timeoutMs);
      const cleanup = () => { clearTimeout(timer); signal?.removeEventListener('abort', abort); };
      this.pending.set(command, { resolve, reject, cleanup });
      signal?.addEventListener('abort', abort, { once: true });
      try { this.socket.send(Uint8Array.from(this.codec.encode_read(command, body))); }
      catch { this.stop(new Problem('The WebTerminal read could not be sent.')); }
    });
  }
  sendTrade(opBody: Uint8Array, signal?: AbortSignal): Promise<ReadFrame> {
    if (this.phase !== 'ready') return Promise.reject(new Problem('The WebTerminal session is disconnected.'));
    if (!this.codec.encode_trade) return Promise.reject(new Problem('This WebTerminal WASM module does not support client trading.'));
    if (signal?.aborted) return Promise.reject(new DOMException('The trade was cancelled.', 'AbortError'));
    const CMD_TRADE = 12;
    if (this.pending.has(CMD_TRADE)) return Promise.reject(new Problem('Another WebTerminal trade request is already in flight.'));
    return new Promise((resolve, reject) => {
      const abort = () => {
        this.pending.delete(CMD_TRADE);
        reject(new DOMException('The trade was cancelled.', 'AbortError'));
      };
      const timer = setTimeout(() => {
        this.pending.delete(CMD_TRADE);
        reject(new Problem('The trade request timed out. Check your open positions before retrying.'));
      }, this.timeoutMs);
      const cleanup = () => { clearTimeout(timer); signal?.removeEventListener('abort', abort); };
      this.pending.set(CMD_TRADE, { resolve, reject, cleanup });
      signal?.addEventListener('abort', abort, { once: true });
      try { this.socket.send(Uint8Array.from(this.codec.encode_trade!(opBody))); }
      catch {
        this.pending.delete(CMD_TRADE);
        cleanup();
        reject(new Problem('The encrypted WebTerminal trade could not be sent.'));
      }
    });
  }
  close(): void { this.stop(new Problem('The WebTerminal session was closed.')); }
  private stop(error: Error): void {
    if (this.phase === 'closed') return;
    this.phase = 'closed'; this.password = ''; clearTimeout(this.timer);
    this.signal?.removeEventListener('abort', this.abort);
    this.socket.removeEventListener('open', this.open);
    this.socket.removeEventListener('message', this.message);
    this.socket.removeEventListener('error', this.error);
    this.socket.removeEventListener('close', this.disconnected);
    this.rejectReady(error);
    for (const pending of this.pending.values()) { pending.cleanup(); pending.reject(error); }
    this.pending.clear(); this.listeners.clear();
    this.codec.close(); this.codec.free();
    this.socket.close();
  }
}
