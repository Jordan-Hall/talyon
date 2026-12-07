// Everything the order-flow views draw from, held in memory with a hard
// limit. Heat and trade columns, bars, marks and prints are kept in time
// order with one entry per time, so live frames and history can arrive in any
// order and never draw twice.

import type {
  BarFrame, DomFrame, Frame, HeatFrame, MarkFrame, MetaFrame, Print, StatusFrame, TradesFrame,
} from "./frames";

export interface StoreLimits {
  /** Heat and trade columns together, in bytes. */
  maxBytes: number;
  maxBars: number;
  maxMarks: number;
  maxPrints: number;
}

export const DEFAULT_LIMITS: StoreLimits = { maxBytes: 48 * 1024 * 1024, maxBars: 2880, maxMarks: 2000, maxPrints: 5000 };

/** Bumped when a layer changes, so renderers redraw only what moved. */
export interface Revisions {
  meta: number; heat: number; trades: number; bars: number; marks: number; tape: number; dom: number; status: number;
}

type Timed = { t: number };

/** Where an item landed in a time-ordered list. */
type Placed = "append" | "insert" | "replace" | "skip";

function lowerBound<T extends Timed>(items: readonly T[], t: number): number {
  let lo = 0, hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (items[mid]!.t < t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** First index whose `t` is at or after `t`. */
export function indexAtOrAfter<T extends Timed>(items: readonly T[], t: number): number {
  return lowerBound(items, t);
}

function place<T extends Timed>(items: T[], item: T, replace: (old: T, next: T) => boolean): { how: Placed; old?: T } {
  const last = items.at(-1);
  if (!last || last.t < item.t) { items.push(item); return { how: "append" }; }
  const i = lowerBound(items, item.t);
  const at = items[i];
  if (at && at.t === item.t) {
    if (!replace(at, item)) return { how: "skip" };
    items[i] = item;
    return { how: "replace", old: at };
  }
  items.splice(i, 0, item);
  return { how: "insert" };
}

const heatBytes = (h: HeatFrame) => h.q.byteLength + 128;
const tradeBytes = (t: TradesFrame) => t.r.byteLength + 96;
const markKey = (m: MarkFrame) => `${m.what}|${m.t}|${m.x}|${m.p}|${m.q}`;
const printKey = (p: Print) => `${p.ms}|${p.venue}|${p.side}|${p.price}|${p.lots}`;

export class OrderflowStore {
  meta: MetaFrame | null = null;
  readonly heat: HeatFrame[] = [];
  readonly trades: TradesFrame[] = [];
  readonly bars: BarFrame[] = [];
  readonly marks: MarkFrame[] = [];
  readonly prints: Print[] = [];
  dom: DomFrame | null = null;
  status: StatusFrame | null = null;
  /** True once `backlog_end` arrived: what follows is live. */
  live = false;
  /** Frames the hub dropped for this client since the last history fetch. */
  dropped = 0;
  readonly rev: Revisions = { meta: 0, heat: 0, trades: 0, bars: 0, marks: 0, tape: 0, dom: 0, status: 0 };
  /**
   * Bumped whenever heat columns change other than by appending a newer one
   * (history filled in behind, a column replaced, the store cleared), so the
   * heatmap rebuilds instead of extending.
   */
  heatEpoch = 0;
  /** Called with the newest column time when the hub reports dropped frames. */
  onGap: ((sinceMs: number) => void) | null = null;
  private bytes = 0;
  private readonly markKeys = new Set<string>();

  constructor(readonly limits: StoreLimits = DEFAULT_LIMITS) {}

  get usedBytes(): number { return this.bytes; }

  /** Drop everything (a new symbol or venue choice). */
  reset(): void {
    this.meta = null;
    this.heat.length = 0; this.trades.length = 0; this.bars.length = 0;
    this.marks.length = 0; this.prints.length = 0; this.markKeys.clear();
    this.dom = null; this.status = null; this.live = false; this.dropped = 0; this.bytes = 0;
    this.heatEpoch++;
    for (const k of Object.keys(this.rev) as (keyof Revisions)[]) this.rev[k]++;
  }

  push(f: Frame): void {
    switch (f.k) {
      case "meta":
        this.meta = f; this.rev.meta++; return;
      case "backlog_end":
        this.live = true; this.rev.status++; return;
      case "gap": {
        this.dropped += f.dropped;
        const since = Math.max(this.heat.at(-1)?.t ?? 0, this.trades.at(-1)?.t ?? 0, this.bars.at(-1)?.t ?? 0);
        this.onGap?.(since);
        return;
      }
      case "heat": this.addHeat(f); this.trim(); return;
      case "trades": this.addTrades(f); this.trim(); return;
      case "bar": this.addBar(f); this.trimCounts(); return;
      case "mark": this.addMark(f); this.trimCounts(); return;
      case "tape":
        for (const p of f.p) this.prints.push(p);
        if (f.p.length) this.rev.tape++;
        this.trimCounts();
        return;
      case "dom": this.dom = f; this.rev.dom++; return;
      case "status": this.status = f; this.rev.status++; return;
    }
  }

  /** Frames from `GET /v1/orderflow/history`, merged without duplicates. */
  mergeHistory(frames: readonly Frame[]): void {
    const keys = new Set<string>();
    const first = frames.reduce((m, f) => (f.k === "tape" && f.p[0] ? Math.min(m, f.p[0].ms) : m), Infinity);
    if (first !== Infinity) for (const p of this.prints) if (p.ms >= first) keys.add(printKey(p));
    const added: Print[] = [];
    for (const f of frames) {
      if (f.k === "tape") {
        for (const p of f.p) {
          const k = printKey(p);
          if (!keys.has(k)) { keys.add(k); added.push(p); }
        }
      } else if (f.k === "heat" || f.k === "trades" || f.k === "bar" || f.k === "mark" || f.k === "meta") {
        if (f.k === "heat") this.addHeat(f, true);
        else this.push(f);
      }
    }
    if (added.length) {
      this.prints.push(...added);
      this.prints.sort((a, b) => a.ms - b.ms);
      this.rev.tape++;
    }
    this.dropped = 0;
    this.trim();
    this.trimCounts();
  }

  /** The order-flow mid in price units, from the newest best bid and ask. */
  mid(): number | null {
    const d = this.dom;
    if (d && d.bb > 0 && d.ba > 0) return (d.bb + d.ba) / 2;
    for (let i = this.heat.length - 1; i >= Math.max(0, this.heat.length - 5); i--) {
      const h = this.heat[i]!;
      if (h.bb > 0 && h.ba > 0) return (h.bb + h.ba) / 2;
    }
    return null;
  }

  private addHeat(h: HeatFrame, history = false): void {
    // A live column wins over the same second from history.
    const r = place(this.heat, h, () => !history);
    if (r.how === "skip") return;
    this.bytes += heatBytes(h) - (r.old ? heatBytes(r.old) : 0);
    if (r.how !== "append") this.heatEpoch++;
    this.rev.heat++;
  }

  private addTrades(t: TradesFrame): void {
    const r = place(this.trades, t, () => true);
    this.bytes += tradeBytes(t) - (r.old ? tradeBytes(r.old) : 0);
    this.rev.trades++;
  }

  private addBar(b: BarFrame): void {
    // The bar in progress is replaced by each newer copy; a final bar is never
    // replaced by a partial one.
    const r = place(this.bars, b, (old, next) => next.f >= old.f);
    if (r.how !== "skip") this.rev.bars++;
  }

  private addMark(m: MarkFrame): void {
    const k = markKey(m);
    if (this.markKeys.has(k)) return;
    this.markKeys.add(k);
    const last = this.marks.at(-1);
    if (!last || last.t <= m.t) this.marks.push(m);
    else this.marks.splice(lowerBound(this.marks, m.t + 1), 0, m);
    this.rev.marks++;
  }

  private trim(): void {
    let evictedHeat = false;
    while (this.bytes > this.limits.maxBytes && (this.heat.length || this.trades.length)) {
      const h = this.heat[0], t = this.trades[0];
      if (h && (!t || h.t <= t.t)) { this.heat.shift(); this.bytes -= heatBytes(h); evictedHeat = true; }
      else if (t) { this.trades.shift(); this.bytes -= tradeBytes(t); this.rev.trades++; }
    }
    if (evictedHeat) this.rev.heat++;
  }

  private trimCounts(): void {
    const { maxBars, maxMarks, maxPrints } = this.limits;
    if (this.bars.length > maxBars) { this.bars.splice(0, this.bars.length - maxBars); this.rev.bars++; }
    if (this.marks.length > maxMarks) {
      for (const m of this.marks.splice(0, this.marks.length - maxMarks)) this.markKeys.delete(markKey(m));
      this.rev.marks++;
    }
    // Prints are trimmed in chunks so a busy tape does not shift every frame.
    if (this.prints.length > maxPrints + Math.max(1, maxPrints >> 3)) {
      this.prints.splice(0, this.prints.length - maxPrints);
      this.rev.tape++;
    }
  }
}
