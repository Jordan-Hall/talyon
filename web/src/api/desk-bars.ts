// Candles read from the trader's own broker. The broker hands out one month of
// minutes at a time; each answer is kept as it came and built into whatever
// timeframe is asked for, with the minute in hand kept going by live prices.
import type { Bar } from './types';

export type DecodeBars = (body: Uint8Array, symbol: string, frame: number, offsetSeconds: number) => { oldest: number | null; bars: number[][] };
type Minute = { time: number; open: number; high: number; low: number; close: number; volume: number };
type Page = { oldest: number | null; body: Uint8Array; frames: Map<number, Minute[]> };
type Market = { pages: Page[]; done: boolean; readMs: number; gap: boolean; live: Map<number, Minute>; busy: Promise<void> | null; wanted: number };

const FRAMES: Record<string, number> = { M1: 60, M2: 120, M3: 180, M5: 300, M10: 600, M15: 900, M30: 1800, H1: 3600, H2: 7200, H4: 14400, H6: 21600, H8: 28800, H12: 43200, D1: 86400 };
/** Read again now and then, in case a price was missed. */
const REREAD_MS = 10 * 60_000;
const MOST_PAGES = 30;
const MOST_MARKETS = 12;

function join(older: Minute[], newer: Minute[]): Minute[] {
  const last = older.at(-1), first = newer[0];
  if (!last || !first || last.time !== first.time) return [...older, ...newer];
  return [...older.slice(0, -1), { ...first, open: last.open, high: Math.max(last.high, first.high), low: Math.min(last.low, first.low), volume: last.volume + first.volume }, ...newer.slice(1)];
}

export class DeskBars {
  private readonly markets = new Map<string, Market>();
  /** The broker answers one history question at a time. */
  private lane: Promise<unknown> = Promise.resolve();
  constructor(
    private readonly readMonth: (symbol: string, year: number, month: number, day: number) => Promise<Uint8Array>,
    private readonly decode: DecodeBars,
    private readonly offsetSeconds: () => number,
    private readonly now: () => number = Date.now,
  ) {}

  private market(symbol: string): Market {
    let m = this.markets.get(symbol);
    if (m) this.markets.delete(symbol);
    else m = { pages: [], done: false, readMs: 0, gap: true, live: new Map(), busy: null, wanted: 0 };
    this.markets.set(symbol, m); // Most recently used last.
    if (this.markets.size > MOST_MARKETS) {
      const oldest = this.markets.keys().next().value;
      if (oldest !== undefined) this.markets.delete(oldest);
    }
    return m;
  }

  /** A live price. Only markets already on a chart are kept going. */
  tick(symbol: string, bid: number, timeMs: number): void {
    const m = this.markets.get(symbol);
    if (!m || m.gap) return;
    const time = Math.floor(timeMs / 60_000) * 60;
    const bar = m.live.get(time);
    if (bar) { bar.high = Math.max(bar.high, bid); bar.low = Math.min(bar.low, bid); bar.close = bid; bar.volume++; }
    else m.live.set(time, { time, open: bid, high: bid, low: bid, close: bid, volume: 1 });
  }

  /** Prices stopped for this market, so what is held no longer joins up with now. */
  missed(symbol: string): void {
    const m = this.markets.get(symbol);
    if (m) { m.gap = true; m.live.clear(); }
  }

  private async page(symbol: string, before: number): Promise<Page> {
    const at = new Date(before * 1000);
    const turn = this.lane.then(() => this.readMonth(symbol, at.getUTCFullYear(), at.getUTCMonth() + 1, at.getUTCDate()));
    this.lane = turn.catch(() => undefined);
    const body = await turn;
    return { oldest: this.decode(body, symbol, 60, this.offsetSeconds()).oldest, body, frames: new Map() };
  }

  private async newest(symbol: string, m: Market): Promise<void> {
    const started = this.now();
    m.gap = false; // Prices from here on count, even while the read is under way.
    try {
      const page = await this.page(symbol, Math.floor(started / 1000) + this.offsetSeconds());
      if (m.pages[0] && m.pages[0].oldest !== page.oldest) { m.pages = []; m.done = false; }
      m.pages[0] = page;
      m.done ||= page.oldest === null;
      m.readMs = started;
      const minute = Math.floor(started / 60_000) * 60;
      for (const time of m.live.keys()) if (time < minute) m.live.delete(time);
    } catch (error) { m.gap = true; throw error; }
  }

  private async older(symbol: string, m: Market): Promise<void> {
    const oldest = m.pages.at(-1)?.oldest;
    if (oldest == null || m.pages.length >= MOST_PAGES) { m.done = true; return; }
    const page = await this.page(symbol, oldest - 1);
    if (page.oldest === null || page.oldest >= oldest) m.done = true;
    else m.pages.push(page);
  }

  private built(symbol: string, m: Market, frame: number): Minute[] {
    const offset = this.offsetSeconds();
    let all: Minute[] = [];
    for (const page of m.pages.toReversed()) {
      let bars = page.frames.get(frame);
      if (!bars) {
        bars = this.decode(page.body, symbol, frame, offset).bars.map(([time = 0, open = 0, high = 0, low = 0, close = 0, volume = 0]) => ({ time, open, high, low, close, volume }));
        page.frames.set(frame, bars);
      }
      all = join(all, bars);
    }
    for (const live of m.live.values()) {
      const time = Math.floor((live.time + offset) / frame) * frame - offset;
      const last = all.at(-1);
      if (last && last.time > time) continue;
      if (last?.time === time) all[all.length - 1] = { ...last, high: Math.max(last.high, live.high), low: Math.min(last.low, live.low), close: live.close, volume: last.volume + live.volume };
      else all.push({ ...live, time });
    }
    return all;
  }

  /**
   * The latest `count` candles, or those before a time. A long history comes
   * month by month: what has arrived is given at once and the rest is there
   * the next time it is asked for, unless `whole` waits for it.
   */
  async bars(symbol: string, timeframe: string, count: number, before?: number, whole = false): Promise<Bar[]> {
    const frame = FRAMES[timeframe.toUpperCase()];
    if (!frame) throw new RangeError('This timeframe is not available from your broker here.');
    const m = this.market(symbol);
    const enough = () => {
      const bars = this.built(symbol, m, frame);
      return before === undefined ? bars : bars.filter(b => b.time < before);
    };
    if (m.gap || this.now() - m.readMs > REREAD_MS) {
      // A chart that already has candles is not held up by a second look.
      const read = this.newest(symbol, m);
      if (m.pages.length && m.live.size) void read.catch(() => undefined); else await read;
    }
    let bars = enough(), quick = 2;
    while (bars.length < count && !m.done && (whole || quick-- > 0)) { await this.older(symbol, m); bars = enough(); }
    if (bars.length < count && !m.done) {
      m.busy ??= (async () => {
        try { while (!m.done && this.markets.get(symbol) === m && enough().length < count) await this.older(symbol, m); }
        catch { /* The next request for this chart tries again. */ }
        finally { m.busy = null; }
      })();
    }
    return bars.slice(-count);
  }
}
