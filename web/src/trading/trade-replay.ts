// Trade Review: a closed trade on the chart at the time it was taken, with a
// replay that reveals candles one at a time. Pure logic, the same rules as the
// Android app (android/.../chart/TradeReplay.kt), so it is unit-tested here.
// Times are unix seconds throughout; a journal entry's milliseconds are
// converted where it is read.

export type MarkKind = 'signal' | 'entry' | 'partial' | 'exit';

export interface TradeMark { kind: MarkKind; time: number; price: number | null; volume: number }

export const MARK_LABEL: Record<MarkKind, string> = { signal: 'Signal', entry: 'Entry', partial: 'Part', exit: 'Exit' };

export interface TradeReview {
  symbol: string;
  isBuy: boolean;
  openTime: number;
  closeTime: number;
  entry: number;
  exit: number | null;
  stop: number | null;
  targets: number[];
  marks: TradeMark[];
  net: number | null;
}

/** The deal fields a review reads (the core's `/deals` rows). */
export interface ReviewDeal {
  ticket: number;
  position_id: number;
  symbol: string;
  side: string;
  entry: string;
  volume: number;
  price: number;
  profit: number;
  swap: number;
  commission: number;
  time: number;
  comment: string;
}

const STAMP = /\[(sl|tp)\s+([0-9]+(?:\.[0-9]+)?)/;

function weighted(rows: readonly ReviewDeal[]): number {
  const volume = rows.reduce((s, d) => s + d.volume, 0);
  return volume > 0 ? rows.reduce((s, d) => s + d.price * d.volume, 0) / volume : rows[rows.length - 1]!.price;
}

/**
 * From one position's deals: every "in" is an entry, every "out" before the
 * last a partial close, the last "out" the exit. The stop or target is known
 * only when the broker stamped the closing deal "[sl 2640.5]" or "[tp 2660]".
 */
export function reviewFromDeals(
  deals: readonly ReviewDeal[], signalTime: number | null = null, stop: number | null = null, targets: readonly number[] = [],
): TradeReview | null {
  const sorted = [...deals].sort((a, b) => a.time - b.time);
  const ins = sorted.filter((d) => d.entry === 'in' || d.entry === 'in_out');
  const outs = sorted.filter((d) => d.entry === 'out' || d.entry === 'in_out' || d.entry === 'out_by');
  const first = ins[0];
  if (!first) return null;
  const marks: TradeMark[] = [];
  if (signalTime !== null) marks.push({ kind: 'signal', time: signalTime, price: null, volume: 0 });
  for (const d of ins) marks.push({ kind: 'entry', time: d.time, price: d.price, volume: d.volume });
  outs.forEach((d, i) => marks.push({ kind: i === outs.length - 1 ? 'exit' : 'partial', time: d.time, price: d.price, volume: d.volume }));
  let sl = stop;
  const tps = [...targets];
  for (const d of outs) {
    const m = STAMP.exec(d.comment.toLowerCase());
    if (!m) continue;
    const level = Number(m[2]);
    if (!Number.isFinite(level)) continue;
    if (m[1] === 'sl' && sl === null) sl = level;
    if (m[1] === 'tp' && !tps.includes(level)) tps.push(level);
  }
  const last = outs[outs.length - 1] ?? ins[ins.length - 1]!;
  return {
    symbol: first.symbol, isBuy: first.side === 'buy', openTime: first.time, closeTime: last.time,
    entry: weighted(ins), exit: outs.length ? weighted(outs) : null, stop: sl, targets: tps, marks,
    net: outs.length ? sorted.reduce((s, d) => s + d.profit + d.swap + d.commission, 0) : null,
  };
}

/** Closed positions from a list of deals, newest exit first. */
export function closedTrades(deals: readonly ReviewDeal[]): { positionId: number; deals: ReviewDeal[]; review: TradeReview }[] {
  const byPosition = new Map<number, ReviewDeal[]>();
  for (const d of deals) {
    if (!d.position_id) continue;
    const list = byPosition.get(d.position_id) ?? [];
    list.push(d);
    byPosition.set(d.position_id, list);
  }
  const out: { positionId: number; deals: ReviewDeal[]; review: TradeReview }[] = [];
  for (const [positionId, rows] of byPosition) {
    const review = reviewFromDeals(rows);
    if (review && review.exit !== null) out.push({ positionId, deals: rows, review });
  }
  return out.sort((a, b) => b.review.closeTime - a.review.closeTime);
}

/** The journal entry fields a review reads. */
export interface ReviewJournalEntry {
  symbol: string;
  side: string;
  opened_ms: number;
  closed_ms: number | null;
  open_price: number | null;
  close_price: number | null;
  stop_loss: number | null;
  take_profit: number | null;
  profit: number | null;
  /** The trade's deals from the hub (oldest first); empty for a manual entry or an older app. */
  deals?: readonly { time_ms: number; volume: number; price: number; type: string; comment: string }[];
}

export function reviewFromJournal(e: ReviewJournalEntry, signalTime: number | null = null): TradeReview | null {
  if (!e.symbol.trim() || e.opened_ms <= 0 || e.open_price === null) return null;
  const open = Math.floor(e.opened_ms / 1000);
  const closeRaw = e.closed_ms === null ? null : Math.floor(e.closed_ms / 1000);
  const close = closeRaw !== null && closeRaw >= open ? closeRaw : null;
  const marks: TradeMark[] = [];
  if (signalTime !== null) marks.push({ kind: 'signal', time: signalTime, price: null, volume: 0 });
  const deals = [...(e.deals ?? [])].sort((a, b) => a.time_ms - b.time_ms);
  let stop = e.stop_loss;
  const targets = e.take_profit === null ? [] : [e.take_profit];
  if (deals.some((d) => d.type === 'in')) {
    // The deals say when it opened, each part closed, and when the rest closed.
    for (const d of deals) {
      const time = Math.floor(d.time_ms / 1000);
      if (d.type === 'in') marks.push({ kind: 'entry', time, price: d.price, volume: d.volume });
      else if (d.type === 'partial') marks.push({ kind: 'partial', time, price: d.price, volume: d.volume });
      else if (d.type === 'out') marks.push({ kind: 'exit', time, price: d.price, volume: d.volume });
      if (d.type === 'in') continue;
      const m = STAMP.exec(d.comment.toLowerCase());
      const level = m ? Number(m[2]) : NaN;
      if (m && Number.isFinite(level)) {
        if (m[1] === 'sl' && stop === null) stop = level;
        if (m[1] === 'tp' && !targets.includes(level)) targets.push(level);
      }
    }
  } else {
    marks.push({ kind: 'entry', time: open, price: e.open_price, volume: 0 });
    if (close !== null) marks.push({ kind: 'exit', time: close, price: e.close_price, volume: 0 });
  }
  return {
    symbol: e.symbol, isBuy: e.side === 'buy', openTime: open, closeTime: close ?? open,
    entry: e.open_price, exit: e.close_price, stop,
    targets, marks, net: e.profit,
  };
}

/**
 * A signal trade's message time: the opening comment ends with the channel
 * message id ("Omegas Pulses 4203"), which the core's signal history records.
 */
export function signalTimeFor(openComment: string, history: readonly unknown[]): number | null {
  const m = /^(.*\S)\s+(\d+)$/.exec(openComment.trim());
  if (!m) return null;
  const channel = m[1]!, id = Number(m[2]);
  for (const row of history) {
    if (typeof row !== 'object' || row === null) continue;
    const message = (row as Record<string, unknown>).message;
    if (typeof message !== 'object' || message === null) continue;
    const msg = message as Record<string, unknown>;
    if (msg.message_id !== id) continue;
    if (typeof msg.channel === 'string' && msg.channel !== channel) continue;
    if (typeof msg.at_ms === 'number' && Number.isFinite(msg.at_ms) && msg.at_ms > 0) return Math.floor(msg.at_ms / 1000);
  }
  return null;
}

// ---- which candles ----------------------------------------------------------

export const REVIEW_TIMEFRAMES = ['M1', 'M5', 'M15', 'H1'] as const;
export type ReviewTimeframe = (typeof REVIEW_TIMEFRAMES)[number];
export const REVIEW_SECONDS: Record<ReviewTimeframe, number> = { M1: 60, M5: 300, M15: 900, H1: 3600 };
export const WARMUP = 150;
export const LEAD = 40;
export const TAIL = 30;
export const MAX_BARS = 2000;
/** The longest trade, in candles, the default timeframe aims to fit. */
export const SPAN_TARGET = 120;

export interface ReviewWindow {
  timeframe: ReviewTimeframe;
  tfSeconds: number;
  /** Bars strictly before this time. */
  before: number;
  count: number;
  /** The first candle the replay reveals from. */
  replayFrom: number;
  /** The trade is too long for this timeframe and its start is cut. */
  truncated: boolean;
}

export function defaultTimeframe(openTime: number, closeTime: number): ReviewTimeframe {
  const duration = Math.max(0, closeTime - openTime);
  return REVIEW_TIMEFRAMES.find((tf) => Math.floor(duration / REVIEW_SECONDS[tf]) <= SPAN_TARGET) ?? 'H1';
}

export function reviewWindow(timeframe: ReviewTimeframe, openTime: number, closeTime: number): ReviewWindow {
  const tf = REVIEW_SECONDS[timeframe];
  const openBar = Math.floor(openTime / tf) * tf;
  const closeBar = Math.floor(Math.max(openTime, closeTime) / tf) * tf;
  const span = (closeBar - openBar) / tf + 1;
  return {
    timeframe, tfSeconds: tf,
    before: closeBar + (TAIL + 1) * tf,
    count: Math.min(WARMUP + span + TAIL, MAX_BARS),
    replayFrom: openBar - LEAD * tf,
    truncated: span + TAIL > MAX_BARS,
  };
}

/** Index of the candle containing `time`: the last opening at or before it, or null off either end. */
export function candleAt(times: readonly number[], time: number, tfSeconds: number): number | null {
  const n = times.length;
  if (n === 0 || time < times[0]! || time >= times[n - 1]! + tfSeconds) return null;
  let lo = 0, hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (times[mid]! <= time) lo = mid; else hi = mid - 1;
  }
  return lo;
}

export interface PlacedMark { mark: TradeMark; index: number }

export function placeMarks(marks: readonly TradeMark[], times: readonly number[], tfSeconds: number): PlacedMark[] {
  const out: PlacedMark[] = [];
  for (const mark of marks) {
    const index = candleAt(times, mark.time, tfSeconds);
    if (index !== null) out.push({ mark, index });
  }
  return out;
}

export function revealedMarks(placed: readonly PlacedMark[], cursor: number): PlacedMark[] {
  return placed.filter((p) => p.index < cursor);
}

/** Only what was known once `cursor` candles had closed: no look-ahead. */
export function knownEvents<E extends { known_at: number }>(events: readonly E[], cursor: number): E[] {
  return events.filter((e) => e.known_at < cursor);
}

// ---- the replay ---------------------------------------------------------------

export const SPEEDS = [1, 2, 5, 10] as const;
export type Speed = (typeof SPEEDS)[number];

/** How many candles are revealed (`cursor`, 1..total), whether it plays and how fast. */
export interface Replay { total: number; start: number; cursor: number; playing: boolean; speed: Speed }

export type ReplayAction =
  | { type: 'play' } | { type: 'pause' } | { type: 'toggle' } | { type: 'tick' }
  | { type: 'stepForward' } | { type: 'stepBack' } | { type: 'scrub'; to: number }
  | { type: 'speed'; speed: number } | { type: 'showAll' } | { type: 'restart' };

/**
 * A replay over these candle times. It opens fully revealed (the finished
 * trade, marked up); playing starts again from `from`, with the candles
 * before it already shown.
 */
export function replayOver(times: readonly number[], from: number): Replay {
  if (times.length < 1) throw new Error('A replay needs at least one candle.');
  let start = 0;
  while (start < times.length && times[start]! < from) start++;
  start = Math.min(Math.max(start, 1), times.length);
  return { total: times.length, start, cursor: times.length, playing: false, speed: 1 };
}

export function intervalMs(r: Replay): number {
  return 1000 / r.speed;
}

export function replayReducer(r: Replay, action: ReplayAction): Replay {
  switch (action.type) {
    case 'play': return r.cursor >= r.total ? { ...r, cursor: r.start, playing: true } : { ...r, playing: true };
    case 'pause': return { ...r, playing: false };
    case 'toggle': return replayReducer(r, { type: r.playing ? 'pause' : 'play' });
    case 'tick':
      if (!r.playing) return r;
      return r.cursor + 1 >= r.total ? { ...r, cursor: r.total, playing: false } : { ...r, cursor: r.cursor + 1 };
    case 'stepForward': return { ...r, cursor: Math.min(r.total, r.cursor + 1), playing: false };
    case 'stepBack': return { ...r, cursor: Math.max(1, r.cursor - 1), playing: false };
    case 'scrub': return Number.isFinite(action.to) ? { ...r, cursor: Math.min(r.total, Math.max(1, Math.round(action.to))) } : r;
    case 'speed': return (SPEEDS as readonly number[]).includes(action.speed) ? { ...r, speed: action.speed as Speed } : r;
    case 'showAll': return { ...r, cursor: r.total, playing: false };
    case 'restart': return { ...r, cursor: r.start, playing: false };
  }
}

/** Candles the study accepts: one per time, oldest first, finite, wicks covering the body. */
export function reviewBars<B extends { time: number; open: number; high: number; low: number; close: number }>(bars: readonly B[]): B[] {
  const byTime = new Map<number, B>();
  for (const b of bars) {
    const prices = [b.open, b.high, b.low, b.close];
    if (!Number.isSafeInteger(b.time) || b.time <= 0 || prices.some((p) => !Number.isFinite(p) || p <= 0)) continue;
    byTime.set(b.time, { ...b, high: Math.max(...prices), low: Math.min(...prices) });
  }
  return [...byTime.values()].sort((a, b) => a.time - b.time);
}

export interface ReviewStep { id: 'before' | 'entry' | 'exit' | 'after'; label: string; cursor: number }
/** The parts a trade has: an open one has no exit, and one that closed on the last candle nothing after it. `cursor` is how many candles are shown there. */
export function reviewSteps(entry: number, exit: number | null, total: number): ReviewStep[] {
  const steps: ReviewStep[] = [
    { id: 'before', label: 'Before', cursor: Math.max(1, entry) },
    { id: 'entry', label: 'Entry', cursor: entry + 1 },
  ];
  if (exit !== null) steps.push({ id: 'exit', label: 'Exit', cursor: exit + 1 });
  if (total > (exit ?? entry) + 1) steps.push({ id: 'after', label: exit === null ? 'Now' : 'After', cursor: total });
  return steps;
}

/** The line under the result: how many trades it is made of, and how many won. */
export function historyWords(count: number, won: number, days: number): string {
  const over = `in the last ${days === 7 ? 'week' : days === 30 ? 'month' : days === 365 ? 'year' : `${days} days`}`;
  if (count === 0) return `No closed trades ${over}`;
  return `${count} closed ${count === 1 ? 'trade' : 'trades'} ${over}, ${won} won (${Math.round((won / count) * 100)}%)`;
}
