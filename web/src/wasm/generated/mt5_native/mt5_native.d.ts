/* tslint:disable */
/* eslint-disable */

export class NativeFrameDecoder {
    free(): void;
    [Symbol.dispose](): void;
    close(): void;
    feed(raw: Uint8Array | number[]): number;
    finish(): void;
    constructor();
    next(): NativePacket | undefined;
}

export class NativePacket {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    readonly body: Uint8Array<ArrayBuffer>;
    readonly command: number;
    readonly flags: number;
    readonly sequence: number;
}

export class NativeReadSession {
    free(): void;
    [Symbol.dispose](): void;
    accept(command: number, sequence: number, flags: number, body: Uint8Array | number[]): NativePacket | undefined;
    account_json(): string;
    auth(challenge: Uint8Array | number[], nonce: number, otp?: string | null): Uint8Array<ArrayBuffer>;
    close(): void;
    /**
     * Market ids for `native_quote_subscription`: these names, every open trade, and the pairs
     * that turn their money into the account's.
     */
    desk_follow(names: string[]): Int32Array<ArrayBuffer>;
    /**
     * The account as the engine writes it (`AccountSnapshot`). `only` names the markets whose
     * details are wanted; empty means all. Traded markets are always there.
     */
    desk_snapshot_json(now_ms: number, only: string[]): string;
    hello(nonce: number, random: number): Uint8Array<ArrayBuffer>;
    initial_snapshot_json(): string;
    live_book_json(): string;
    constructor(login: string, password: string, profile_json: string);
    quote_prices_json(): string;
    read(command: number, body: Uint8Array | number[]): Uint8Array<ArrayBuffer>;
    sync(unix_seconds: number): Uint8Array<ArrayBuffer>;
    /**
     * `[{symbol, time_ms, bid, ask}]` for every price that moved since the last call, in UTC.
     */
    take_desk_ticks_json(): string;
    /**
     * Final trade results since the last call: `[{request_id, status, order,
     * deal, volume_units, price, comment}]`, tickets as decimal strings.
     */
    take_trade_results_json(): string;
    /**
     * One signed trade request frame (command 108) for a JSON trade command.
     * An error starting "refused <code>: " produced no frame. A frame
     * must be written at most once; its request ID is spent.
     */
    trade(request_id: number, command_json: string, bid: number, ask: number): Uint8Array<ArrayBuffer>;
    readonly phase: string;
}

export function native_bar_history_json(body: Uint8Array | number[], symbol: string): string;

export function native_bar_month_request(symbol: string, year: number, month: number, day: number): Uint8Array<ArrayBuffer>;

/**
 * One history answer as chart candles of `frame` seconds, times in UTC.
 */
export function native_chart_bars_json(body: Uint8Array | number[], symbol: string, frame: number, offset_seconds: number): string;

export function native_deal_history_json(body: Uint8Array | number[]): string;

/**
 * The body of a deal-history read (command 101), broker-clock seconds.
 */
export function native_deal_history_request(from: number, to: number): Uint8Array<ArrayBuffer>;

export function native_frame(command: number, sequence: number, flags: number, payload: Uint8Array | number[]): Uint8Array<ArrayBuffer>;

export function native_quote_observations_json(body: Uint8Array | number[], command: number): string;

/**
 * The body that follows exactly these markets' prices (command 105). The broker answers with
 * quote messages, not with a reply to this command.
 */
export function native_quote_subscription(ids: Int32Array | number[]): Uint8Array<ArrayBuffer>;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_nativeframedecoder_free: (a: number, b: number) => void;
    readonly __wbg_nativepacket_free: (a: number, b: number) => void;
    readonly __wbg_nativereadsession_free: (a: number, b: number) => void;
    readonly native_bar_history_json: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly native_bar_month_request: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly native_chart_bars_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly native_deal_history_json: (a: number, b: number, c: number) => void;
    readonly native_deal_history_request: (a: number, b: number, c: number) => void;
    readonly native_frame: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly native_quote_observations_json: (a: number, b: number, c: number, d: number) => void;
    readonly native_quote_subscription: (a: number, b: number, c: number) => void;
    readonly nativeframedecoder_close: (a: number) => void;
    readonly nativeframedecoder_feed: (a: number, b: number, c: number, d: number) => void;
    readonly nativeframedecoder_finish: (a: number, b: number) => void;
    readonly nativeframedecoder_new: () => number;
    readonly nativeframedecoder_next: (a: number) => number;
    readonly nativepacket_body: (a: number, b: number) => void;
    readonly nativepacket_command: (a: number) => number;
    readonly nativepacket_flags: (a: number) => number;
    readonly nativepacket_sequence: (a: number) => number;
    readonly nativereadsession_accept: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly nativereadsession_account_json: (a: number, b: number) => void;
    readonly nativereadsession_auth: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly nativereadsession_close: (a: number) => void;
    readonly nativereadsession_desk_follow: (a: number, b: number, c: number, d: number) => void;
    readonly nativereadsession_desk_snapshot_json: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly nativereadsession_hello: (a: number, b: number, c: number, d: number) => void;
    readonly nativereadsession_initial_snapshot_json: (a: number, b: number) => void;
    readonly nativereadsession_live_book_json: (a: number, b: number) => void;
    readonly nativereadsession_new: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly nativereadsession_phase: (a: number, b: number) => void;
    readonly nativereadsession_quote_prices_json: (a: number, b: number) => void;
    readonly nativereadsession_read: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly nativereadsession_sync: (a: number, b: number, c: number) => void;
    readonly nativereadsession_take_desk_ticks_json: (a: number, b: number) => void;
    readonly nativereadsession_take_trade_results_json: (a: number, b: number) => void;
    readonly nativereadsession_trade: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly __wbindgen_export: (a: number, b: number) => number;
    readonly __wbindgen_export2: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_export3: (a: number, b: number, c: number) => void;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export4: (a: number) => void;
    readonly __wbindgen_export5: () => number;
    readonly __wbindgen_export6: (a: number, b: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
