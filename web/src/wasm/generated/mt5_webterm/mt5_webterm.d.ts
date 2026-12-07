/* tslint:disable */
/* eslint-disable */

export class WebTermFrame {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    readonly body: Uint8Array<ArrayBuffer>;
    readonly code: number;
    readonly command: number;
}

export class WebTermLiveBook {
    free(): void;
    [Symbol.dispose](): void;
    book_json(): string;
    close(): void;
    constructor();
    push(body: Uint8Array): void;
    seed(body: Uint8Array): void;
}

export class WebTermReadDecoder {
    free(): void;
    [Symbol.dispose](): void;
    constructor(catalog: Uint8Array);
    quotes_json(body: Uint8Array, command: number): string;
}

export class WebTermSession {
    free(): void;
    [Symbol.dispose](): void;
    accept_auth(raw: Uint8Array): void;
    accept_login(raw: Uint8Array): void;
    auth_request(): Uint8Array<ArrayBuffer>;
    close(): void;
    decode(raw: Uint8Array): WebTermFrame;
    encode_read(command: number, body: Uint8Array): Uint8Array<ArrayBuffer>;
    encode_trade(body: Uint8Array): Uint8Array<ArrayBuffer>;
    login_request(login: string, password: string, server: string): Uint8Array<ArrayBuffer>;
    constructor();
}

export class WebTermSpecRead {
    free(): void;
    [Symbol.dispose](): void;
    constructor(catalog: Uint8Array, names_json: string);
    request(): Uint8Array<ArrayBuffer>;
    specs_json(body: Uint8Array): string;
}

export function webterm_account_read_json(body: Uint8Array, login: string, server: string): string;

export function webterm_candle_history_json(body: Uint8Array, symbol: string, timeframe: string): string;

export function webterm_candle_request(symbol: string, timeframe: string, from: number, to: number): Uint8Array<ArrayBuffer>;

export function webterm_command(command: number, payload: Uint8Array): Uint8Array<ArrayBuffer>;

export function webterm_decrypt(key: Uint8Array, ciphertext: Uint8Array): Uint8Array<ArrayBuffer>;

export function webterm_encrypt(key: Uint8Array, plaintext: Uint8Array): Uint8Array<ArrayBuffer>;

export function webterm_login(login: bigint, password: string, server: string): Uint8Array<ArrayBuffer>;

export function webterm_login_book_json(body: Uint8Array): string;

export function webterm_symbol_catalog_json(body: Uint8Array): string;

export function webterm_trade_op(symbol: string, action_id: number, trade_action: number, volume_lots: number, digits: number, trade_type: number, price: number, sl: number, tp: number, trade_order: number, type_filling: number, comment: string, trade_position: number, price_trigger: number, price_deviation: number): Uint8Array<ArrayBuffer>;

export function webterm_wire(encrypted: Uint8Array): Uint8Array<ArrayBuffer>;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_webtermframe_free: (a: number, b: number) => void;
    readonly __wbg_webtermlivebook_free: (a: number, b: number) => void;
    readonly __wbg_webtermreaddecoder_free: (a: number, b: number) => void;
    readonly __wbg_webtermsession_free: (a: number, b: number) => void;
    readonly __wbg_webtermspecread_free: (a: number, b: number) => void;
    readonly webterm_account_read_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly webterm_candle_history_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly webterm_candle_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly webterm_command: (a: number, b: number, c: number, d: number) => void;
    readonly webterm_decrypt: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly webterm_encrypt: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly webterm_login: (a: number, b: bigint, c: number, d: number, e: number, f: number) => void;
    readonly webterm_login_book_json: (a: number, b: number, c: number) => void;
    readonly webterm_symbol_catalog_json: (a: number, b: number, c: number) => void;
    readonly webterm_trade_op: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number, q: number, r: number) => void;
    readonly webterm_wire: (a: number, b: number, c: number) => void;
    readonly webtermframe_body: (a: number, b: number) => void;
    readonly webtermframe_code: (a: number) => number;
    readonly webtermframe_command: (a: number) => number;
    readonly webtermlivebook_book_json: (a: number, b: number) => void;
    readonly webtermlivebook_close: (a: number) => void;
    readonly webtermlivebook_new: () => number;
    readonly webtermlivebook_push: (a: number, b: number, c: number, d: number) => void;
    readonly webtermlivebook_seed: (a: number, b: number, c: number, d: number) => void;
    readonly webtermreaddecoder_new: (a: number, b: number, c: number) => void;
    readonly webtermreaddecoder_quotes_json: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly webtermsession_accept_auth: (a: number, b: number, c: number, d: number) => void;
    readonly webtermsession_accept_login: (a: number, b: number, c: number, d: number) => void;
    readonly webtermsession_auth_request: (a: number, b: number) => void;
    readonly webtermsession_close: (a: number) => void;
    readonly webtermsession_decode: (a: number, b: number, c: number, d: number) => void;
    readonly webtermsession_encode_read: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly webtermsession_encode_trade: (a: number, b: number, c: number, d: number) => void;
    readonly webtermsession_login_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => void;
    readonly webtermsession_new: () => number;
    readonly webtermspecread_new: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly webtermspecread_request: (a: number, b: number) => void;
    readonly webtermspecread_specs_json: (a: number, b: number, c: number, d: number) => void;
    readonly __wbindgen_export: (a: number) => void;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export2: (a: number, b: number) => number;
    readonly __wbindgen_export3: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_export4: (a: number, b: number, c: number) => void;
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
