// The parts of gd-core's WASM build that bring-your-own gold data uses: the
// dxLink messages, the contract-month rule and the on-device engine session
// (crates/talyon-orderflow, the same code the hub and Android run).
// Nothing here touches the network.

import { array, decodeJson, nullable, num, object, str, unknownValue, withDefault } from "../../api/decode";
import { Problem } from "../../api/http";
import { splitContract } from "./markets";
import { OrderflowUnavailable } from "../../wasm/orderflow";
import { loadExecutionPolicy } from "../../wasm/policy";

/** The contract size a member prefers: standard (GC) or micro (MGC). It stands for the same choice in every market. */
export type GoldRoot = "GC" | "MGC";
/** dxFeed's CME Globex order sources: `glbx` price levels, `GLBX` every order. */
export type DepthSource = "glbx" | "GLBX";

export interface DxSessionHandle {
  meta(): string;
  advance(now_ms: number): string;
  push_dxlink(text: string, now_ms: number, reset: boolean): string;
  free(): void;
}

/** What the gold connector needs from the WASM module; tests pass the real one or their own. */
export interface GoldEngineModule {
  OrderflowSession?: new (config_json: string) => DxSessionHandle;
  dxlink_handshake?: (token: string, symbol: string, order_source: string) => string;
  dxlink_resubscribe?: (symbol: string, order_source: string) => string;
  dxlink_keepalive?: () => string;
  cme_front_contract?: (now_ms: number, root: string) => string;
}

export const loadGoldEngine = async (): Promise<GoldEngine> => goldEngine((await loadExecutionPolicy()) as unknown as GoldEngineModule);

export interface Contract {
  /** The engine's symbol: "GCZ6". */
  short: string;
  /** The dxLink symbol: "/GCZ26:XCEC". */
  dxlink: string;
  /** When to move to the next contract, ms since the epoch. */
  roll_ms: number;
}

export interface DxOutput {
  /** False when the engine could not read the message; it is then skipped. */
  ok: boolean;
  frames: unknown[];
  resync: number[];
  /** "authorized", "unauthorized", the provider's own error text, or null. */
  notice: string | null;
}

const contractDecoder = object({ short: str, dxlink: str, roll_ms: num });
const outputDecoder = object({
  ok: withDefault(unknownValue, false),
  frames: withDefault(array(unknownValue), []),
  resync: withDefault(array(num), []),
  notice: withDefault(nullable(str), null),
});
const stringsDecoder = array(str);

/** The engine's functions, checked once so callers never meet a missing one. */
export interface GoldEngine {
  contract(nowMs: number, root: string): Contract;
  handshake(token: string, symbol: string, source: DepthSource): string[];
  resubscribe(symbol: string, source: DepthSource): string[];
  keepalive(): string;
  session(symbol: string): DxSession;
}

export interface DxSession {
  meta(): unknown;
  push(text: string, nowMs: number, reset: boolean): DxOutput;
  advance(nowMs: number): DxOutput;
  close(): void;
}

function readOutput(raw: string): DxOutput {
  try {
    const r = decodeJson(outputDecoder, raw);
    return { ok: r.ok === true, frames: r.frames, resync: r.resync, notice: r.notice };
  } catch {
    return { ok: false, frames: [], resync: [], notice: null };
  }
}

export function goldEngine(m: GoldEngineModule): GoldEngine {
  const { OrderflowSession: Ctor, dxlink_handshake, dxlink_resubscribe, dxlink_keepalive, cme_front_contract } = m;
  if (typeof Ctor !== "function" || typeof dxlink_handshake !== "function" || typeof dxlink_resubscribe !== "function" || typeof dxlink_keepalive !== "function" || typeof cme_front_contract !== "function") {
    throw new OrderflowUnavailable();
  }
  return {
    contract: (nowMs, root) => decodeJson(contractDecoder, cme_front_contract(Math.floor(nowMs), root)),
    handshake: (token, symbol, source) => decodeJson(stringsDecoder, dxlink_handshake(token, symbol, source)),
    resubscribe: (symbol, source) => decodeJson(stringsDecoder, dxlink_resubscribe(symbol, source)),
    keepalive: () => dxlink_keepalive(),
    session: (symbol) => {
      let handle: DxSessionHandle | null;
      try {
        handle = new Ctor(JSON.stringify({ preset: "cme", symbol }));
      } catch {
        throw new Problem("The order-flow engine could not start for this market.");
      }
      const live = () => {
        if (!handle) throw new Problem("This order-flow session has been closed.");
        return handle;
      };
      return {
        meta: () => JSON.parse(live().meta()) as unknown,
        push: (text, nowMs, reset) => readOutput(live().push_dxlink(text, Math.floor(nowMs), reset)),
        advance: (nowMs) => readOutput(live().advance(Math.floor(nowMs))),
        close: () => { handle?.free(); handle = null; },
      };
    },
  };
}

const MONTHS: Record<string, string> = { F: "January", G: "February", H: "March", J: "April", K: "May", M: "June", N: "July", Q: "August", U: "September", V: "October", X: "November", Z: "December" };

/** "December 2026 (GCZ6)". The year digit is read as this decade or the next. */
export function contractWords(short: string, nowMs: number): string {
  const m = splitContract(short);
  if (!m) return short;
  const nowYear = new Date(nowMs).getUTCFullYear();
  let year = nowYear - (nowYear % 10) + Number(m.year.slice(-1));
  if (year < nowYear) year += 10;
  return `${MONTHS[m.month]} ${year} (${short})`;
}
