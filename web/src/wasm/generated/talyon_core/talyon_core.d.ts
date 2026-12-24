/* tslint:disable */
/* eslint-disable */

/**
 * The order-flow engine running in the browser, for data that must stay on
 * the member's device (their own futures subscription). It returns the same
 * frames the hub streams.
 */
export class OrderflowSession {
    free(): void;
    [Symbol.dispose](): void;
    /**
     * `now_ms` as f64: JavaScript numbers.
     */
    advance(now_ms: number): string;
    meta(): string;
    /**
     * `config_json` is a gd-orderflow engine config. Throws on a bad config.
     */
    constructor(config_json: string);
    push(msg_json: string): string;
    /**
     * One dxLink message from the member's own futures feed; `reset` after
     * a reconnect. The result adds `notice` (authorized / unauthorized / error).
     */
    push_dxlink(text: string, now_ms: number, reset: boolean): string;
    /**
     * Venue bits and kind bits (heat 1, trades 2, bar 4, dom 8, tape 16, mark 32, status 64).
     */
    set_view(mask: number, kinds: number): void;
}

/**
 * `{"bars": [...], "specs": [{"key": "mfi"}]}` drawn: `{"studies", "failed"}`, or `{"error"}`.
 */
export function chart_studies(request: string): string;

/**
 * The contract of `root` ("ES", "MES") to follow now, as [`gold_front_contract`], or "null".
 */
export function cme_front_contract(now_ms: number, root: string): string;

/**
 * The market a broker's symbol is, as in [`cme_markets`], or "null".
 */
export function cme_market(symbol: string): string;

/**
 * Every market a customer's own CME data covers, for lists and symbol matching.
 */
export function cme_markets(): string;

/**
 * The dxLink messages to send after connecting, as a JSON array of strings.
 * The token stays in the browser: it is only put into the AUTH message.
 */
export function dxlink_handshake(token: string, symbol: string, order_source: string): string;

export function dxlink_keepalive(): string;

/**
 * Re-request the book after a gap: the remove then add messages.
 */
export function dxlink_resubscribe(symbol: string, order_source: string): string;

/**
 * Pure cap preview using host-trusted strategy settings. The host still owns
 * provider authority, current committed exposure and atomic reservation.
 */
export function evaluate_admission_cap(input_json: string): string;

/**
 * Pure native chart annotations over caller-supplied candles and settings.
 */
export function evaluate_chart_markup(input_json: string): string;

export function evaluate_chart_script(input_json: string): string;

/**
 * Native chart formulas only, with explicit null warmup samples.
 */
export function evaluate_chart_study(input_json: string): string;

/**
 * The trader's own rules and the checks on a new order, for a broker session the browser
 * holds itself. One operation in, one answer out; see `desk`.
 */
export function evaluate_desk(input_json: string): string;

/**
 * Unified pure-Rust on-device AI entrypoint for Browser WASM, Android JNI, iOS C-FFI & Desktop.
 */
export function evaluate_edge_ai(input_json: string): string;

/**
 * Pre-reservation checks only. Hosts must establish authority and book
 * completeness and enforce the shared cap before atomic reservation/dispatch.
 */
export function evaluate_entry_preflight(input_json: string): string;

/**
 * Bounded, synchronous preview using the same formulas as native gd-core.
 */
export function evaluate_execution_policy(input_json: string): string;

/**
 * Market structure (swings, BOS, CHoCH, order blocks), each event stamped
 * with the candle at which it became known. Same code as the Android host.
 */
export function evaluate_market_structure(input_json: string): string;

/**
 * Order-flow studies over bar frames: `{"op":"footprint"|"profile"|"merge",...}`.
 * Same code as the Android host and the hub.
 */
export function evaluate_orderflow(input_json: string): string;

/**
 * Pure Pine Script dual-mode strategy backtester in WASM.
 */
export function evaluate_pine_backtest(input_json: string): string;

/**
 * Pure Pine Script Grid / Genetic optimizer in WASM.
 */
export function evaluate_pine_optimize(input_json: string): string;

/**
 * Pure Pine Script v4/v5/v6 evaluation in WASM (no I/O, deterministic).
 */
export function evaluate_pine_run(input_json: string): string;

/**
 * One quote or order-flow mark against one price alert (`crate::alert_rules`):
 * the same rule the phone engine and the hub backstop use.
 */
export function evaluate_price_alert(input_json: string): string;

/**
 * Pure receipt decision: the caller must atomically persist Fresh before any
 * dispatch. Replay (including corrupt-result refusal) never releases risk.
 */
export function evaluate_receipt_start(input_json: string): string;

/**
 * Compute any built-in chart study in WASM.
 */
export function evaluate_study_compute(input_json: string): string;

/**
 * The COMEX gold contract to follow now (`root` "GC" or "MGC"):
 * `{"short":"GCZ6","dxlink":"/GCZ26:XCEC","roll_ms":...}`.
 */
export function gold_front_contract(now_ms: number, root: string): string;

/**
 * Built-in 34+ study catalog JSON for web & mobile charts.
 */
export function study_catalog_json(): string;

/**
 * Every chart study, what it shows and how each of its lines is drawn.
 */
export function study_catalogue(): string;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_orderflowsession_free: (a: number, b: number) => void;
    readonly chart_studies: (a: number, b: number, c: number) => void;
    readonly cme_front_contract: (a: number, b: number, c: number, d: number) => void;
    readonly cme_market: (a: number, b: number, c: number) => void;
    readonly cme_markets: (a: number) => void;
    readonly dxlink_handshake: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly dxlink_keepalive: (a: number) => void;
    readonly dxlink_resubscribe: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly evaluate_admission_cap: (a: number, b: number, c: number) => void;
    readonly evaluate_chart_markup: (a: number, b: number, c: number) => void;
    readonly evaluate_chart_script: (a: number, b: number, c: number) => void;
    readonly evaluate_chart_study: (a: number, b: number, c: number) => void;
    readonly evaluate_desk: (a: number, b: number, c: number) => void;
    readonly evaluate_edge_ai: (a: number, b: number, c: number) => void;
    readonly evaluate_entry_preflight: (a: number, b: number, c: number) => void;
    readonly evaluate_execution_policy: (a: number, b: number, c: number) => void;
    readonly evaluate_market_structure: (a: number, b: number, c: number) => void;
    readonly evaluate_orderflow: (a: number, b: number, c: number) => void;
    readonly evaluate_pine_backtest: (a: number, b: number, c: number) => void;
    readonly evaluate_pine_optimize: (a: number, b: number, c: number) => void;
    readonly evaluate_pine_run: (a: number, b: number, c: number) => void;
    readonly evaluate_price_alert: (a: number, b: number, c: number) => void;
    readonly evaluate_receipt_start: (a: number, b: number, c: number) => void;
    readonly evaluate_study_compute: (a: number, b: number, c: number) => void;
    readonly gold_front_contract: (a: number, b: number, c: number, d: number) => void;
    readonly orderflowsession_advance: (a: number, b: number, c: number) => void;
    readonly orderflowsession_meta: (a: number, b: number) => void;
    readonly orderflowsession_new: (a: number, b: number, c: number) => void;
    readonly orderflowsession_push: (a: number, b: number, c: number, d: number) => void;
    readonly orderflowsession_push_dxlink: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly orderflowsession_set_view: (a: number, b: number, c: number) => void;
    readonly study_catalog_json: (a: number) => void;
    readonly study_catalogue: (a: number) => void;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export: (a: number, b: number) => number;
    readonly __wbindgen_export2: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_export3: (a: number, b: number, c: number) => void;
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
