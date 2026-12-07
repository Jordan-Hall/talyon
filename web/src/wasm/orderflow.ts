// Order-flow studies and the on-device engine from gd-core's WASM build: the
// same Rust (crates/talyon-orderflow) the hub and Android run.
//
// `evaluate_orderflow(input_json)` takes ops `footprint`, `profile` and
// `merge` over bars exactly as `bar` frames carry them. `OrderflowSession`
// runs the whole engine on the device for data that must not pass through
// our servers. Both are reached defensively: a module built before order flow
// existed has neither, and the views say so instead of failing.

import { array, bool, decodeJson, nullable, num, object, str, withDefault, type Infer } from "../api/decode";
import { Problem } from "../api/http";
import type { BarFrame, BarRow } from "../orderflow/frames";
import { barJson } from "../orderflow/frames";
import { loadExecutionPolicy } from "./policy";

/** What the views need from the WASM module; tests pass their own. */
export interface OrderflowModule {
  evaluate_orderflow?: (input: string) => string;
  OrderflowSession?: new (config_json: string) => OrderflowSessionHandle;
}

export interface OrderflowSessionHandle {
  meta(): string;
  push(msg_json: string): string;
  advance(now_ms: number): string;
  set_view(mask: number, kinds_bits: number): void;
  free(): void;
}

export type ModuleLoader = () => Promise<OrderflowModule>;

export const loadOrderflowModule: ModuleLoader = async () => (await loadExecutionPolicy()) as unknown as OrderflowModule;

/** Thrown when the loaded module predates order flow. */
export class OrderflowUnavailable extends Problem {
  constructor() {
    super("Footprint imbalances and profiles need the latest engine update on this site.");
  }
}

const MAX_BARS = 10_000;

const errorDecoder = object({ ok: bool, error: withDefault(nullable(str), null) });

async function evaluate<T>(load: ModuleLoader, input: object, decode: (raw: string) => T): Promise<T> {
  const module = await load();
  const fn = module.evaluate_orderflow;
  if (typeof fn !== "function") throw new OrderflowUnavailable();
  const text = JSON.stringify(input);
  if (text.length > 4 * 1024 * 1024) throw new Problem("Too many bars for one order-flow study.");
  const raw: unknown = fn(text);
  if (typeof raw !== "string") throw new Problem("The order-flow study returned invalid data.");
  const head = decodeJson(errorDecoder, raw);
  if (!head.ok) throw new Problem(`The order-flow study refused these bars (${head.error ?? "unknown"}).`);
  return decode(raw);
}

function checkBars(bars: readonly BarFrame[]): void {
  if (bars.length > MAX_BARS) throw new Problem("Order-flow studies read at most 10,000 bars.");
}

// ---- footprint ---------------------------------------------------------------

const stackDecoder = object({ side: num, low: num, high: num, levels: num });
const footprintBarDecoder = object({
  poc: nullable(num),
  max_volume: withDefault(num, 0),
  max_abs_delta: withDefault(num, 0),
  cells: array(array(num)),
  stacks: withDefault(array(stackDecoder), []),
});
const footprintDecoder = object({ ok: bool, bars: array(footprintBarDecoder) });

/** [price, buy, sell, imbalance 1 buy / −1 sell / 0]. */
export type FootprintCell = [number, number, number, -1 | 0 | 1];
export type Stack = Infer<typeof stackDecoder>;
export interface FootprintBar { poc: number | null; max_volume: number; max_abs_delta: number; cells: FootprintCell[]; stacks: Stack[] }

export interface FootprintOptions {
  /** Diagonal imbalance ratio in percent: 300 means 3×. */
  ratio_pct: number;
  /** Ignore cells smaller than this many lots. */
  min_qty: number;
  /** Imbalances in a row that make a stack. */
  stack: number;
}

export async function footprint(bars: readonly BarFrame[], opts: FootprintOptions, load: ModuleLoader = loadOrderflowModule): Promise<FootprintBar[]> {
  checkBars(bars);
  return evaluate(load, { op: "footprint", bars: bars.map(barJson), ratio_pct: Math.round(opts.ratio_pct), min_qty: Math.max(0, Math.round(opts.min_qty)), stack: Math.round(opts.stack) }, (raw) => {
    const r = decodeJson(footprintDecoder, raw);
    if (r.bars.length !== bars.length) throw new Problem("The footprint study returned a different number of bars.");
    return r.bars.map((b) => ({
      ...b,
      cells: b.cells.map((c) => {
        const imb = c[3] ?? 0;
        return [c[0] ?? 0, c[1] ?? 0, c[2] ?? 0, imb > 0 ? 1 : imb < 0 ? -1 : 0] as FootprintCell;
      }),
    }));
  });
}

// ---- profile -------------------------------------------------------------------

const profileDecoder = object({
  ok: bool,
  tick: num,
  total: withDefault(num, 0),
  poc: nullable(num),
  val: nullable(num),
  vah: nullable(num),
  rows: array(array(num)),
  developing_poc: withDefault(array(nullable(num)), []),
});

export interface Profile {
  tick: number; total: number; poc: number | null; val: number | null; vah: number | null;
  /** [price, buy, sell] ascending. */
  rows: BarRow[];
  /** The point of control after each bar. */
  developing_poc: (number | null)[];
}

export async function volumeProfile(bars: readonly BarFrame[], tick: number, valueAreaPct = 70, load: ModuleLoader = loadOrderflowModule): Promise<Profile> {
  checkBars(bars);
  if (!(tick > 0)) throw new Problem("Choose a profile row size above zero.");
  return evaluate(load, { op: "profile", bars: bars.map(barJson), tick: Math.round(tick), value_area_pct: Math.round(valueAreaPct) }, (raw) => {
    const r = decodeJson(profileDecoder, raw);
    return { ...r, rows: r.rows.map((x) => [x[0] ?? 0, x[1] ?? 0, x[2] ?? 0] as BarRow) };
  });
}

// ---- merge ----------------------------------------------------------------------

const mergedDecoder = object({
  ok: bool,
  bars: array(object({
    t: num, d: num, tick: num, o: nullable(num), h: nullable(num), l: nullable(num), c: nullable(num),
    b: num, s: num, cvd: num, n: num, r: array(array(num)),
  })),
});

/** Bars joined into longer ones of `durMs`, on `tick`. The joined bar is final when all its parts are. */
export async function mergeBars(bars: readonly BarFrame[], durMs: number, tick: number, load: ModuleLoader = loadOrderflowModule): Promise<BarFrame[]> {
  checkBars(bars);
  if (!bars.length) return [];
  const sym = bars[0]!.sym;
  return evaluate(load, { op: "merge", bars: bars.map(barJson), dur_ms: Math.round(durMs), tick: Math.round(tick) }, (raw) =>
    decodeJson(mergedDecoder, raw).bars.map((b) => {
      const end = b.t + b.d;
      const final = bars.every((x) => x.t < b.t || x.t >= end || x.f === 1) ? 1 : 0;
      return { k: "bar", sym, ...b, f: final, r: b.r.map((x) => [x[0] ?? 0, x[1] ?? 0, x[2] ?? 0] as BarRow) } satisfies BarFrame;
    }),
  );
}

// ---- device session ------------------------------------------------------------

const KIND_BITS = { heat: 1, trades: 2, bar: 4, dom: 8, tape: 16, mark: 32, status: 64 } as const;
export type KindName = keyof typeof KIND_BITS;

export function kindBits(kinds: readonly KindName[]): number {
  return kinds.reduce((a, k) => a | KIND_BITS[k], 0);
}

export function venueMask(venues: readonly number[]): number {
  return venues.reduce((a, v) => (v >= 0 && v < 8 ? a | (1 << v) : a), 0);
}

const pushDecoder = object({ ok: bool, error: withDefault(nullable(str), null), frames: withDefault(array((v: unknown) => v), []), resync: withDefault(array(num), []) });

export interface SessionOutput {
  /** Frames as the hub would send them; decode each with `decodeMessage`. */
  frames: unknown[];
  /** Venues whose book needs a fresh snapshot. */
  resync: number[];
}

/**
 * The order-flow engine running in this browser (bring-your-own data). The
 * member's data and key never leave the device: this wrapper has no network.
 */
export class OrderflowDeviceSession {
  private handle: OrderflowSessionHandle | null;

  private constructor(handle: OrderflowSessionHandle) { this.handle = handle; }

  static async open(config: object, load: ModuleLoader = loadOrderflowModule): Promise<OrderflowDeviceSession> {
    const module = await load();
    const Ctor = module.OrderflowSession;
    if (typeof Ctor !== "function") throw new OrderflowUnavailable();
    let handle: OrderflowSessionHandle;
    try { handle = new Ctor(JSON.stringify(config)); } catch (e) {
      throw new Problem(`The order-flow engine refused its settings (${e instanceof Error ? e.message : String(e)}).`);
    }
    return new OrderflowDeviceSession(handle);
  }

  private live(): OrderflowSessionHandle {
    if (!this.handle) throw new Problem("This order-flow session has been closed.");
    return this.handle;
  }

  meta(): unknown { return JSON.parse(this.live().meta()) as unknown; }

  /** One normalised book or trade message: `{venue, t, snapshot|diff|trade|reset}`. */
  push(message: object): SessionOutput { return this.read(this.live().push(JSON.stringify(message))); }

  /** Close whatever is due at `nowMs`. */
  advance(nowMs: number): SessionOutput { return this.read(this.live().advance(Math.floor(nowMs))); }

  setView(venues: readonly number[], kinds: readonly KindName[]): void { this.live().set_view(venueMask(venues), kindBits(kinds)); }

  close(): void { this.handle?.free(); this.handle = null; }

  private read(raw: string): SessionOutput {
    const r = decodeJson(pushDecoder, raw);
    if (!r.ok) throw new Problem(`The order-flow engine refused a message (${r.error ?? "unknown"}).`);
    return { frames: r.frames, resync: r.resync };
  }
}
