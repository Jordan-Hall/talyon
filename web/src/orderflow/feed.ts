// One live order-flow feed: the stream, the store it fills, history fetched
// when the hub reports dropped frames, and the chart alignment. Views read the
// store and listen for changes; nothing here touches the page.

import { Aligner } from "./align";
import { fetchHistory, type Call } from "./api";
import { KINDS, type RefusalReason } from "./frames";
import { OrderflowStore } from "./store";
import { openOrderflowStream, type Stream, type StreamState, type Subscription } from "./stream";

export interface FeedOptions {
  sym: string;
  venues: readonly number[];
  /** Heat column length asked of history (1000, 5000, 15000). */
  res: number;
  /** Seconds of backlog to ask for, at most 3600. */
  backS?: number;
}

export interface FeedDeps {
  token: () => Promise<string>;
  call: Call;
  /** For tests: replaces the hub stream. */
  open?: (sub: Subscription, sink: Parameters<typeof openOrderflowStream>[2]) => Stream;
  now?: () => number;
}

/** The chart's own mid price and how old it is, or null when there is none. */
export type ChartMid = () => { mid: number; ageMs: number } | null;

export class OrderflowFeed {
  readonly store = new OrderflowStore();
  readonly aligner = new Aligner();
  state: StreamState = { kind: "connecting" };
  refused: RefusalReason | null = null;
  broken = 0;
  private stream: Stream | null = null;
  private readonly listeners = new Set<() => void>();
  private opts: FeedOptions;
  private fetching = false;
  private lastSample = 0;
  private readonly now: () => number;

  constructor(private readonly deps: FeedDeps, opts: FeedOptions, private chartMid: ChartMid = () => null) {
    this.opts = opts;
    this.now = deps.now ?? (() => Date.now());
    this.store.onGap = (since) => { void this.fill(since); };
  }

  private sub(): Subscription {
    return { sym: this.opts.sym, venues: this.opts.venues, kinds: KINDS, back_s: this.opts.backS ?? 3600 };
  }

  start(): void {
    if (this.stream) return;
    const sink = {
      message: (m: Parameters<Parameters<typeof openOrderflowStream>[2]["message"]>[0]) => {
        if (m.type === "orderflow_refused") { this.refused = m.reason; this.changed(); return; }
        if (m.frame.sym !== this.opts.sym) return;
        // A new meta starts a new backlog: drop what the last subscription left.
        if (m.frame.k === "meta" && this.store.meta) this.store.reset();
        this.refused = null;
        this.store.push(m.frame);
        if (m.frame.k === "heat" || m.frame.k === "dom") this.sample();
        this.changed();
      },
      state: (s: StreamState) => { this.state = s; this.changed(); },
      broken: () => { this.broken++; },
    };
    this.stream = (this.deps.open ?? ((sub, k) => openOrderflowStream(this.deps.token, sub, k)))(this.sub(), sink);
  }

  stop(): void {
    this.stream?.stop();
    this.stream = null;
  }

  /** Subscribe again from scratch (after the member answered the gold questions). */
  restart(): void {
    this.stop();
    this.refused = null;
    this.store.reset();
    this.start();
    this.changed();
  }

  /** New venues or symbol: start over with the new subscription. */
  update(opts: FeedOptions): void {
    const same = opts.sym === this.opts.sym && opts.venues.join() === this.opts.venues.join() && opts.backS === this.opts.backS;
    this.opts = opts;
    if (same) return;
    this.store.reset();
    this.aligner.clear();
    this.stream?.update(this.sub());
    this.changed();
  }

  setChartMid(fn: ChartMid): void { this.chartMid = fn; }

  /** The averaged offset now, chart price minus order-flow price. */
  offset(): number | null { return this.aligner.offset(this.now()); }

  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private changed(): void { for (const fn of this.listeners) fn(); }

  /** Pair the chart's mid with the order-flow mid, at most once a second. */
  sample(): void {
    const now = this.now();
    if (now - this.lastSample < 1000) return;
    const meta = this.store.meta, of = this.store.mid(), chart = this.chartMid();
    if (!meta || of === null || !chart || chart.ageMs > 10_000) return;
    this.lastSample = now;
    this.aligner.add(now, chart.mid, of / 10 ** meta.pd);
  }

  /** History from `since` to now, merged in (after a `gap`). */
  async fill(since: number): Promise<void> {
    if (this.fetching) return;
    this.fetching = true;
    try {
      const to = this.now();
      const from = since > 0 ? since : to - 15 * 60_000;
      const h = await fetchHistory(this.deps.call, {
        sym: this.opts.sym, from, to, venues: this.opts.venues, kinds: ["heat", "trades", "bar", "mark", "tape"],
        // Refill at the live column length so the gap matches its neighbours.
        res: this.store.meta?.heat_ms ?? 1000,
      });
      this.store.mergeHistory(h.frames);
      this.changed();
    } catch {
      // The live stream keeps going; the gap stays empty.
    } finally {
      this.fetching = false;
    }
  }
}

/** A delayed feed is no price to line futures up with. */
const MAX_BAR_AGE_MS = 180_000;

/**
 * A chart price for alignment when no account is connected: the newest
 * 1-minute close of the chart's own bars, polled while the page is open.
 */
export function pollChartClose(bars: (symbol: string) => Promise<{ close: number; time?: number }[]>, symbol: string, everyMs = 8000): { read: ChartMid; stop: () => void } {
  let last: { mid: number; at: number } | null = null;
  let stopped = false;
  const poll = () => {
    if (stopped || (typeof document !== "undefined" && document.visibilityState === "hidden")) return;
    bars(symbol).then((b) => { const n = b.at(-1), c = n?.close; if (c && c > 0 && (n.time === undefined || n.time * 1000 > Date.now() - MAX_BAR_AGE_MS)) last = { mid: c, at: Date.now() }; }).catch(() => undefined);
  };
  poll();
  const timer = setInterval(poll, everyMs);
  return {
    read: () => (last ? { mid: last.mid, ageMs: Date.now() - last.at } : null),
    stop: () => { stopped = true; clearInterval(timer); },
  };
}
