// The trading engine for an MT5 account this browser is logged in to. It
// answers the same questions as the engine on the phone and desktop, from the
// trader's own connection to their broker, and checks the same rules before
// anything is sent. It never trades by itself.
import type { DeskRules } from '../wasm/desk';
import type { Decoder } from './decode';
import { DeskBars, type DecodeBars } from './desk-bars';
import { countDeals, DAY, moneyKind, weekStart, type DeskCounts, type DeskDeal, type MoneyMove } from './desk-counts';
import { HubError, Problem } from './http';
import { tradeNotSent, type BrowserNativeSession, type NativeTradeCommand, type NativeTradeResult } from './native-session';
import type { TradingMethod, TradingRuntime } from './trading-worker';

type Obj = Record<string, unknown>;
export type DeskConfig = { version: number; settings: Obj; rulebook: unknown[] };
/** The account's rules and settings, kept by the hub and shared with the trader's other devices. */
export interface DeskConfigStore {
  read(): Promise<DeskConfig>;
  /** Refused with a 409 when another device saved since `baseVersion`. */
  write(baseVersion: number, settings: Obj, rulebook: unknown[]): Promise<void>;
}
export type DeskSession = Pick<BrowserNativeSession, 'connected' | 'account' | 'deskSnapshot' | 'deskTicks' | 'followIds' | 'follow' | 'subscribe' | 'read' | 'sendTrade' | 'close'>;
/** Where candles come from. */
export type DeskCandles = Pick<DeskBars, 'bars' | 'tick' | 'missed'>;
/** The broker's wire format, from the native module. */
export interface DeskCodec {
  barRequest(symbol: string, year: number, month: number, day: number): Uint8Array;
  bars: DecodeBars;
  dealRequest(fromServerSec: number, toServerSec: number): Uint8Array;
  deals(body: Uint8Array): string;
}

type Position = { ticket: number; symbol: string; side: string; volume: number; price_open: number; sl: number; tp: number; comment: string; time_open: number };
type Order = { ticket: number; symbol: string; kind: string; volume: number; price: number; sl: number; tp: number; comment: string };
type Quote = { symbol: string; bid: number; ask: number; time_ms: number };
type Snapshot = Obj & { login: number; server: string; currency: string; balance: number; equity: number; positions: Position[]; orders: Order[]; specs: Record<string, Obj>; quotes: Record<string, Quote>; server_utc_offset_seconds: number };
type Command = Obj & { type: string };
type Result = { ok: boolean; retcode: number | null; order: number | null; deal: number | null; position: number | null; price: number | null; error: string };
/** One order or change, written down before it is sent so it is never sent twice. */
type Receipt = { id: string; command: Command; before?: Position | Order; sent_ms: number; result?: Result };
/** A day's or week's start as first seen here: which one, the equity, when (seconds), and whether it was just beginning. */
type First = [number, number, number, boolean];
type Memory = {
  held?: unknown; peak?: number; dayFirst?: First; weekFirst?: First;
  /** The balance and what the account was worth with credit, when last looked at. */
  cash?: [number, number];
  /** The highs since the balance last changed, each with the second it began: they wait to join the peak until it is known what was a deposit. */
  highs?: [number, number][];
  /** The account when its history last explained it, and since when (ms) it has not, with the second it changed. */
  mark?: Obj & { at: number }; odd?: number;
  /** The changes in the balance seen here (when, how much, the equity just before), and what the account stood at before each payment, by ticket. */
  jumps?: [number, number, number][]; befores?: Record<string, number>;
  /** The peak by amount, which the Guardian measures from; `peak` is carried by share, for the trader's own rule. */
  peakMoney?: number;
  /** Said until it is read: a change in the balance that was taken on the safe side. */
  warning?: string;
  groups?: number[][];
  /** Orders in several parts that are not whole yet: every part, written down before the first was sent. */
  plans?: { id: string; legs: { id: string; command: Command; why?: string }[] }[];
  receipts?: Receipt[]; guardDays?: Obj;
};
type Listener = (event: string, value: unknown) => void;

const WATCH_MS = 90_000;
const CONFIG_MS = 60_000;
/** An order can wait with a dealer; only after this is one the broker never heard of called not placed. */
const SETTLED_MS = 120_000;
const FILL_MS = 6_000;
const PENDING_KEY = 'rulebook_pending';
const NEVER = 'Your broker has no record of it.';

const obj = (v: unknown): Obj => typeof v === 'object' && v !== null && !Array.isArray(v) ? v as Obj : {};
const invalid = (detail: string) => new HubError(400, 'invalid', detail);
const pause = (ms: number) => new Promise<void>(done => setTimeout(done, ms));
const near = (a: number, b: number) => Math.abs(a - b) < 1e-9;
const success = (extra: Partial<Result> = {}): Result => ({ ok: true, retcode: 10009, order: null, deal: null, position: null, price: null, error: '', ...extra });
const refused = (error: string, retcode: number | null = null): Result => ({ ok: false, retcode, order: null, deal: null, position: null, price: null, error });
const ticketOf = (text: string) => { const n = Number(text); return Number.isSafeInteger(n) && n > 0 ? n : null; };

export class BrowserDesk implements TradingRuntime {
  private armed: boolean;
  private config: (DeskConfig & { readMs: number }) | null = null;
  private readonly listeners = new Set<Listener>();
  private readonly watched = new Map<string, number>();
  private following = '';
  private specs: Record<string, Obj> = {};
  private specsMs = 0;
  private readonly bars: DeskCandles;
  private dealCache: { from: number; to: number; readMs: number; rows: DeskDeal[]; moves: MoneyMove[] } | null = null;
  private dealLane: Promise<unknown> = Promise.resolve();
  /** One order at a time: each is checked against the account the last one left. */
  private orders: Promise<unknown> = Promise.resolve();
  private readonly quotes = new Map<string, Quote>();
  private readonly moved = new Map<string, Quote>();
  private tickTimer: ReturnType<typeof setTimeout> | undefined;
  private bookTimer: ReturnType<typeof setTimeout> | undefined;
  private readonly pulse: ReturnType<typeof setInterval>;
  private readonly unsubscribe: () => void;
  private closed = false;

  constructor(private readonly o: {
    session: DeskSession; codec: DeskCodec; rules: DeskRules; config: DeskConfigStore;
    accountId: number; storageKey: string; armed?: boolean; /** Pretend money: always ready, never disarmed. */ paper?: boolean;
    /** Minutes to or since the nearest release that moves this market; null when the calendar cannot be read. */
    news?: (symbol: string) => Promise<{ high: number | null; any: number | null } | null>;
    candles?: DeskCandles; storage?: Storage; now?: () => number;
  }) {
    this.armed = o.armed === true && !o.session.account.read_only;
    this.bars = o.candles ?? new DeskBars(
      async (symbol, y, m, d) => (await o.session.read(102, o.codec.barRequest(symbol, y, m, d), undefined, true)).body,
      o.codec.bars, () => this.snapshot(['']).server_utc_offset_seconds, () => this.now(),
    );
    this.unsubscribe = o.session.subscribe(frame => this.heard(frame.command));
    this.pulse = setInterval(() => this.beat(), 2_000);
  }

  private now(): number { return this.o.now?.() ?? Date.now(); }
  get isArmed(): boolean { return this.armed; }
  /** Called once, when the connection has ended for whatever reason. */
  onClosed: (() => void) | undefined;
  get account(): { id: number; login: number; server: string } {
    const { login, server } = this.o.session.account;
    return { id: this.o.accountId, login: Number(login), server };
  }

  // The connection ---------------------------------------------------------

  private emit(event: string, value: unknown): void { for (const l of [...this.listeners]) l(event, value); }

  private heard(command: number): void {
    if (this.closed) return;
    if (command === 50 || command === 51) {
      for (const q of JSON.parse(this.o.session.deskTicks()) as Quote[]) {
        this.quotes.set(q.symbol, q);
        this.moved.set(q.symbol, q);
        this.bars.tick(q.symbol, q.bid, q.time_ms);
      }
      this.tickTimer ??= setTimeout(() => {
        this.tickTimer = undefined;
        const moved = [...this.moved.values()];
        this.moved.clear();
        for (const q of moved) this.emit('tick', q);
      }, 200);
    } else if (command === 55) {
      this.dealCache = null;
      this.bookTimer ??= setTimeout(() => { this.bookTimer = undefined; this.refollow(); this.settleOld(); this.emit('snapshot', {}); }, 150);
    }
  }

  private beat(): void {
    if (this.closed) return;
    if (!this.o.session.connected) { this.close(); return; }
    this.refollow();
    this.settleOld();
    try { if (this.snapshot(['']).positions.length) this.emit('snapshot', {}); } catch { /* Said when the account is next read. */ }
  }

  /** Follows what is on screen and what is open, and drops what nobody has looked at for a while. */
  private refollow(): void {
    const now = this.now();
    for (const [name, at] of this.watched) if (now - at > WATCH_MS) { this.watched.delete(name); this.bars.missed(name); }
    try {
      const ids = this.o.session.followIds([...this.watched.keys()]);
      const key = [...ids].sort((a, b) => a - b).join();
      if (!ids.length || key === this.following) return;
      this.following = key;
      void this.o.session.follow(ids).catch(() => { this.following = ''; });
    } catch { /* The account is not readable yet; the next beat tries again. */ }
  }

  private watch(symbols: string[]): void {
    const now = this.now();
    let added = false;
    for (const s of symbols) { added ||= !this.watched.has(s); this.watched.set(s, now); }
    if (added) this.refollow();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.pulse); clearTimeout(this.tickTimer); clearTimeout(this.bookTimer);
    this.unsubscribe();
    this.emit('transport', { up: false });
    for (const end of [...this.ends]) end();
    void this.o.session.close();
    this.onClosed?.();
  }

  // The account ------------------------------------------------------------

  /** `only` names markets; [''] asks for none beyond those traded. */
  private snapshot(only: string[]): Snapshot { return JSON.parse(this.o.session.deskSnapshot(only)) as Snapshot; }

  private names(): string[] {
    const now = this.now();
    if (!this.specsMs || now - this.specsMs > 60_000) { this.specs = this.snapshot([]).specs; this.specsMs = now; }
    return Object.keys(this.specs);
  }

  /** The broker's own name for a market. */
  private market(name: string): string {
    const names = this.names();
    if (name in this.specs) return name;
    const [found] = this.o.rules({ op: 'markets', wanted: [name], listed: names }) as (string | null)[];
    if (!found) throw new Problem(`Your broker does not list ${name}.`);
    return found;
  }

  private state(): Obj {
    this.names();
    const s = this.snapshot(['', ...this.watched.keys()]);
    Object.assign(this.specs, s.specs);
    this.remember(s);
    const memory = this.memory();
    const open = new Set([...s.positions, ...s.orders].map(t => t.ticket));
    return {
      ...s, specs: this.specs,
      quotes: { ...Object.fromEntries(this.quotes), ...s.quotes },
      trade_groups: (memory.groups ?? []).map(g => g.filter(t => open.has(t))).filter(g => g.length > 1),
      unfinished: this.unfinished(s), warning: memory.warning ?? '',
      engine: {
        armed: this.armed, transport_up: this.o.session.connected, lease_mine: true,
        uncertain: (memory.receipts ?? []).filter(r => !r.result).map(r => r.id), find_only: this.o.session.account.read_only,
      },
    };
  }

  // What this browser remembers about the account ---------------------------

  private get storage(): Storage { return this.o.storage ?? localStorage; }
  private memory(): Memory {
    try { return obj(JSON.parse(this.storage.getItem(this.o.storageKey) ?? '{}')) as Memory; } catch { return {}; }
  }
  private keep(change: (memory: Memory) => Memory): void { this.storage.setItem(this.o.storageKey, JSON.stringify(change(this.memory()))); }

  /** The equity last looked at, and when (ms): what it was just before money moved. */
  private lastSeen: [number, number] | null = null;

  /** Equity when the day and week were first seen here, and the most ever seen. */
  private remember(s: Snapshot): void {
    const now = this.now() / 1000, at = Math.floor(now), day = Math.floor(now / DAY), week = weekStart(now);
    const m = this.memory(), worth = s.balance + Number(s.credit ?? 0);
    // Money may have come in. Highs seen from here on are kept apart until the history says so.
    const jumped = !m.cash || Math.abs(s.balance - m.cash[0]) > 0.005 || Math.abs(worth - m.cash[1]) > Math.max(worth * 0.005, 1);
    const before = this.lastSeen && this.now() - this.lastSeen[0] < 120_000 ? this.lastSeen[1] : null;
    this.lastSeen = [this.now(), s.equity];
    const by = m.cash ? Math.abs(s.balance - m.cash[0]) > 0.005 ? s.balance - m.cash[0] : worth - m.cash[1] : 0;
    const high = m.highs?.at(-1)?.[1] ?? m.peak ?? 0;
    if (m.dayFirst?.[0] === day && m.weekFirst?.[0] === week && !jumped && high >= s.equity) return;
    try {
      this.keep(old => {
        const highs = [...(old.highs ?? []), ...(jumped ? [[at, s.equity] as [number, number]] : [])];
        const last = highs[highs.length - 1];
        if (last) last[1] = Math.max(last[1], s.equity);
        // Two that were never looked into become one, which began at the first: its peak can only be too high.
        const [oldest, next] = highs;
        if (highs.length > 40 && oldest && next) highs.splice(0, 2, [oldest[0], Math.max(oldest[1], next[1])]);
        return {
          ...old, cash: [s.balance, worth], highs, ...(jumped && by && before !== null ? { jumps: [...(old.jumps ?? []), [at, by, before] as [number, number, number]].slice(-40) } : {}), ...(last ? {} : { peak: Math.max(old.peak ?? 0, s.equity) }),
          ...(old.dayFirst?.[0] === day ? {} : { dayFirst: [day, s.equity, at, now - day * DAY < 60] as First }),
          ...(old.weekFirst?.[0] === week ? {} : { weekFirst: [week, s.equity, at, now - week < 60] as First }),
        };
      });
    } catch { /* A full store only costs the shortcut. */ }
  }

  /** The day's and week's start, the peak and the firm's own days, from the broker's history. Null: it does not explain the balance yet. */
  private async starts(from: number, guard: Obj | null): Promise<Pick<DeskCounts, 'day_start' | 'week_start' | 'peak'> & { guard_days: Obj | null; guard_peak: number } | null> {
    const priced = new Map<string, [string, number, number]>();
    for (let again = false; ; again = true) {
      const now = Math.floor(this.now() / 1000);
      const deals = await this.deals(from, now + 60), moves = (this.dealCache?.moves ?? []).filter(m => m.time >= from);
      const ask = () => {
        // As it is now, so a trade that closed while the history came is in both.
        const s = this.snapshot(['', ...new Set(deals.map(d => d.symbol))].filter(n => n === '' || n in this.specs));
        this.remember(s);
        const m = this.memory();
        const first = (f: First | undefined, which: number) => f?.[0] === which ? { equity: f[1], at: f[2], seen: f[3] } : null;
        return obj(this.o.rules({
          op: 'day_starts', now_ms: this.now(), snapshot: s, moves,
          deals: deals.filter(d => d.time >= weekStart(now) - DAY || d.ticket > Number(m.mark?.ticket ?? Infinity)),
          day: first(m.dayFirst, Math.floor(now / DAY)), week: first(m.weekFirst, weekStart(now)),
          mark: m.mark ?? null, odd: m.odd ?? null, jumps: m.jumps ?? [], befores: m.befores ?? {}, peak: m.peak ?? 0, peak_money: m.peakMoney ?? 0, highs: m.highs ?? [],
          guard: guard ? [obj(m.guardDays), guard.day_reset ?? 'utc'] : null, prices: [...priced.values()],
        }));
      };
      this.names();
      let a = ask();
      if (typeof a.unexplained === 'number') {
        if (!again) { this.dealCache = null; continue; }
        this.keep(m => ({ ...m, odd: m.odd ?? this.now() }));
        return null;
      }
      const wanted = (a.wanted as [string, number][]).filter(([symbol, at]) => !priced.has(`${symbol} ${at}`));
      for (const [symbol, at] of wanted) {
        const price = await this.priceAt(symbol, at);
        if (price !== null) priced.set(`${symbol} ${at}`, [symbol, at, price]);
      }
      if (wanted.length) { a = ask(); if (typeof a.unexplained === 'number') continue; }
      const peak = Number(a.peak);
      const guard_peak = Number(a.peak_money);
      this.keep(({ odd: _odd, jumps: _jumps, ...m }) => ({ ...m, peakMoney: guard_peak, befores: a.befores as Record<string, number>, ...(typeof a.warning === 'string' ? { warning: a.warning } : {}), mark: a.mark as NonNullable<Memory['mark']>, peak, highs: [], ...(a.guard_days ? { guardDays: a.guard_days as Obj } : {}) }));
      return { day_start: Number(a.day_start), week_start: Number(a.week_start), peak, guard_peak, guard_days: a.guard_days ? a.guard_days as Obj : null };
    }
  }

  private readonly pricesAt = new Map<string, number>();
  /** The broker's price at a moment, for a trade that was open then. Null when it cannot be had. */
  private async priceAt(symbol: string, at: number): Promise<number | null> {
    const key = `${symbol} ${at}`, known = this.pricesAt.get(key);
    if (known !== undefined) return known;
    try {
      for (const [count, on] of at % 900 ? [[240, 7_200]] as const : [[16, 7_200], [600, 2 * DAY]] as const) {
        const bars = await this.bars.bars(symbol, at % 900 ? 'M1' : 'M15', count, Math.min(at + on, Math.floor(this.now() / 1000) + 60), true);
        const price = this.o.rules({ op: 'price_at', bars: bars.map(b => ({ ...b, volume: b.volume ?? 0 })), at });
        if (typeof price === 'number') { this.pricesAt.set(key, price); return price; }
      }
    } catch { /* The higher of two starts is used instead. */ }
    return null;
  }

  // History ----------------------------------------------------------------

  private async deals(from: number, to: number): Promise<DeskDeal[]> {
    const held = this.dealCache;
    if (held && held.from <= from && this.now() - held.readMs < 15_000 && held.to >= to - 60) return held.rows.filter(d => d.time >= from && d.time <= to);
    const run = this.dealLane.then(async () => {
      const offset = this.snapshot(['']).server_utc_offset_seconds;
      const readMs = this.now();
      const frame = await this.o.session.read(101, this.o.codec.dealRequest(from + offset, to + offset), undefined, true);
      const { deals } = JSON.parse(this.o.codec.deals(frame.body)) as { deals: Obj[] };
      const moves = deals.flatMap((d): MoneyMove[] => {
        const amount = Number(d.profit) + Number(d.swap) + Number(d.commission), kind = moneyKind(Number(d.kind), amount);
        return kind ? [{ ticket: Number(d.ticket), time: Number(d.server_seconds) - offset, amount, kind }] : [];
      });
      const rows = deals.filter(d => d.kind === 0 || d.kind === 1).map((d): DeskDeal => ({
        ticket: Number(d.ticket), order: Number(d.order), position_id: Number(d.position), symbol: String(d.symbol),
        side: d.kind === 0 ? 'buy' : 'sell', entry: d.entry === 0 ? 'in' : d.entry === 2 ? 'in_out' : 'out',
        volume: Number(d.volume_units) / 1e8, price: Number(d.price), profit: Number(d.profit), swap: Number(d.swap),
        commission: Number(d.commission), time: Number(d.server_seconds) - offset, comment: String(d.comment ?? ''),
      }));
      this.dealCache = { from, to, readMs, rows, moves };
      return rows;
    });
    this.dealLane = run.catch(() => undefined);
    return run;
  }

  // Rules and settings ------------------------------------------------------

  private async readConfig(maxAge = 0): Promise<DeskConfig> {
    if (this.config && this.now() - this.config.readMs < maxAge) return this.config;
    this.config = { ...await this.o.config.read(), readMs: this.now() };
    return this.config;
  }
  /** Changes the newest copy, again if another device saved in between. */
  private async change(edit: (c: DeskConfig) => { settings: Obj; rulebook: unknown[] }): Promise<void> {
    for (let attempt = 0; ; attempt++) {
      const c = await this.readConfig();
      const next = edit(c);
      try {
        await this.o.config.write(c.version, next.settings, next.rulebook);
        this.config = { ...next, version: c.version + 1, readMs: this.now() };
        return;
      } catch (e) { this.config = null; if (attempt >= 2 || !(e instanceof HubError && e.status === 409)) throw e; }
    }
  }
  private book(c: DeskConfig): Obj { return { rules: c.rulebook, pending: Array.isArray(c.settings[PENDING_KEY]) ? c.settings[PENDING_KEY] : [] }; }

  private async rulebook(path: string, method: TradingMethod, body: unknown): Promise<unknown> {
    const ask = (q: Obj) => {
      try { return this.o.rules(q); } catch (e) { throw e instanceof Problem ? invalid(e.message) : e; }
    };
    const b = obj(body);
    if (path === '/rulebook/read') return ask({ op: 'read', text: String(b.text ?? '') });
    if (path === '/rulebook/clarify') return ask({ op: 'clarify', sentence: String(b.sentence ?? ''), answers: b.answers ?? {} });
    if (path === '/rulebook/status') {
      const symbol = this.market(String(b.symbol ?? ''));
      const desk = await this.facts(symbol, this.snapshot([symbol]));
      return ask({ op: 'status', ...desk, symbol, buy: String(b.side).toLowerCase() !== 'sell', lots: Number(b.lots ?? 0), sl: Number(b.sl ?? 0), tp: Number(b.tp ?? 0) });
    }
    const id = decodeURIComponent(path.split('/')[3] ?? '');
    const op = path === '/rulebook' && method === 'GET' ? { op: 'view', held: this.memory().held ?? {} }
      : path === '/rulebook/rules' && method === 'POST' ? { op: 'add', rule: body }
      : path.startsWith('/rulebook/rules/') && method === 'PUT' ? { op: 'change', id, rule: body }
      : path.startsWith('/rulebook/rules/') && method === 'DELETE' ? { op: 'remove', id }
      : path.startsWith('/rulebook/pending/') && method === 'DELETE' ? { op: 'cancel', id } : null;
    if (!op) throw new HubError(404, 'not_found');
    const run = (c: DeskConfig) => ask({ ...op, book: this.book(c), now_ms: this.now() }) as { view: Obj; book: { rules: unknown[]; pending: unknown[] } };
    const now = await this.readConfig(), seen = run(now);
    if (op.op === 'view' && JSON.stringify(seen.book.rules) === JSON.stringify(now.rulebook)) return seen.view;
    let view = seen.view;
    await this.change(c => {
      const out = run(c);
      view = out.view;
      return { settings: { ...c.settings, [PENDING_KEY]: out.book.pending }, rulebook: out.book.rules };
    });
    this.emit('rulebook', {});
    return view;
  }

  /** Everything the rules read about the account now. What no rule asks about is not fetched. */
  private async facts(symbol: string, snapshot: Snapshot, entry = true): Promise<Obj> {
    let c: DeskConfig;
    try { c = await this.readConfig(CONFIG_MS); }
    catch (e) {
      // Rules read earlier still stand; none ever read is not the same as having none.
      if (!this.config) throw e instanceof HubError && e.status === 401 ? e : invalid('Your own rules could not be read, so nothing was sent. Check your connection and try again.');
      c = this.config;
    }
    const book = this.book(c), rules = c.rulebook, guard = obj(c.settings.prop_guard).enabled === true;
    let counts: Partial<DeskCounts> = {}, guard_days: Obj | null = null, guard_peak: number | null = null;
    const trend: Record<string, number[]> = {};
    const asked = JSON.stringify(rules);
    const news = asked.includes('"minutes_to_') || guard && Number(obj(c.settings.prop_guard).news_blackout_minutes) > 0
      ? await this.o.news?.(symbol).catch(() => null) : null;
    if (rules.length || guard) {
      const now = Math.floor(this.now() / 1000);
      const mark = this.memory().mark?.at;
      const from = Math.min(weekStart(now), mark === undefined ? Infinity : Math.max(mark - DAY, now - 365 * DAY));
      let deals: DeskDeal[] | null = null, starts: Awaited<ReturnType<BrowserDesk['starts']>> = null;
      try { deals = await this.deals(from, now + 60); starts = await this.starts(from, guard ? obj(c.settings.prop_guard) : null); }
      // Closing a trade or moving its stop is never held up for this.
      catch { if (entry) throw invalid('Today’s trades could not be read from your broker, so your rules could not be checked. Nothing was sent.'); }
      if (!starts && entry) throw invalid('Your balance has changed and your broker’s history does not show why yet, so your loss rules could not be checked. Nothing was sent. Try again in a moment.');
      if (deals && starts) {
        guard_days = starts.guard_days;
        guard_peak = Math.max(starts.guard_peak, snapshot.equity);
        counts = countDeals(deals, new Set(snapshot.positions.map(p => p.ticket)), symbol, this.now(), { day_start: starts.day_start, week_start: starts.week_start, peak: Math.max(starts.peak, snapshot.equity) });
      }
      if (asked.includes('"with_trend"')) {
        await Promise.all(['H1', 'H4', 'D1'].map(async tf => {
          // A trend that cannot be read is refused by the rule itself.
          trend[tf.toLowerCase()] = (await this.bars.bars(symbol, tf, 120, undefined, true).catch(() => [])).map(b => b.close);
        }));
      }
    }
    return { now_ms: this.now(), book, snapshot, counts, trend, ...(news ? { news } : {}), ...(guard_days ? { guard_days } : {}), ...(guard_peak === null ? {} : { guard_peak }), held: this.memory().held ?? {}, limits: c.settings };
  }

  // Orders -------------------------------------------------------------------

  private inTurn<T>(run: () => Promise<T>): Promise<T> {
    const turn = this.orders.then(run);
    this.orders = turn.catch(() => undefined);
    return turn;
  }

  private refuse(refusal: unknown): void {
    if (!refusal) return;
    const { kind, reason } = obj(refusal), words = String(reason ?? '');
    if (kind === 'stale_quote' || kind === 'stale') throw new HubError(409, kind === 'stale' ? 'stale_state' : 'stale_quote');
    if (kind === 'uncertain') throw invalid('An earlier order like this one has had no answer yet. Nothing new was sent.');
    throw invalid(words === 'trade_changed_refresh_and_review' ? 'This trade has changed since you looked. Check it and try again.'
      : words === 'account_changed_refresh_required' ? 'The account has changed. Refresh the page.' : words.replace(/^non-negotiable: /, ''));
  }

  private ready(): void {
    if (!this.o.session.connected) throw new Problem('Your broker is not connected. Nothing was sent.');
    if (!this.armed) throw new HubError(409, 'not_armed');
  }

  private async priced(symbol: string): Promise<Snapshot> {
    this.watch([symbol]);
    for (let left = 20; ; left--) {
      const s = this.snapshot([symbol]);
      if (s.quotes[symbol] || left === 0) return s;
      await pause(150);
    }
  }

  private known(id: string): Result | null {
    const r = this.memory().receipts?.find(r => r.id === id);
    if (!r) return null;
    const result = r.result ?? this.settle(r);
    if (!result) throw new HubError(409, 'uncertain');
    return result;
  }

  private async order(body: unknown, oneClick: boolean): Promise<Result> {
    const b = obj(body), id = String(b.client_mutation_id ?? ''), command = { ...obj(b.command) } as Command;
    if (!id || (command.type !== 'market' && command.type !== 'pending')) throw invalid('That is not a new order.');
    return this.inTurn(async () => {
      const known = this.known(id);
      if (known) return known;
      this.ready();
      const symbol = command.symbol = this.market(String(command.symbol ?? ''));
      // The trader's own note, and a mark this order can be found by if its answer is lost.
      const tag = [...crypto.getRandomValues(new Uint8Array(4))].map(n => n.toString(16).padStart(2, '0')).join('');
      command.comment = `${String(command.comment ?? '').replaceAll('#', '').replace(/^st:/, '').trim().slice(0, 21) || 'web'} #${tag}`;
      const snapshot = await this.priced(symbol);
      const uncertain = (this.memory().receipts ?? []).filter(r => !r.result).map(r => [r.id, JSON.stringify(r.command)]);
      const verdict = obj(this.o.rules({
        op: 'entry', ...await this.facts(symbol, snapshot), id, command, one_click: oneClick, uncertain,
        ...(typeof b.risk_cash === 'number' ? { risk_cash: b.risk_cash } : {}),
      }));
      this.keep(m => ({ ...m, held: verdict.held }));
      this.refuse(verdict.refusal);
      return this.send({ id, command, sent_ms: this.now() }, snapshot.quotes[symbol]);
    });
  }

  // Orders in several parts (gd-core order_plan.rs) --------------------------

  private readonly planning = new Set<string>();
  /** What became of one part. Sends nothing. */
  private part(leg: { id: string }): 'in' | 'sent' | 'refused' | 'waiting' {
    const r = this.memory().receipts?.find(r => r.id === leg.id);
    return !r ? 'waiting' : !r.result ? 'sent' : r.result.ok ? 'in' : 'refused';
  }

  private unfinished(s: Snapshot): Obj[] {
    return (this.memory().plans ?? []).filter(p => !this.planning.has(p.id)).flatMap(p => {
      const parts = p.legs.map(l => ({ l, is: this.part(l) }));
      if (parts.every(x => x.is === 'in') || parts.every(x => x.is === 'waiting' || x.is === 'refused')) return [];
      const words = (c: Command) => `${c.side === 'buy' ? 'Buy' : 'Sell'} ${Number(c.volume)} lots of ${String(c.symbol)} at the market${Number(c.sl) > 0 ? `, stop ${Number(c.sl)}` : ', no stop'}${Number(c.tp) > 0 ? `, target ${Number(c.tp)}` : ''}`;
      const out = parts.some(x => x.is === 'sent');
      return [{
        id: p.id, title: `Your order on ${String(p.legs[0]?.command.symbol ?? '')} is only partly in place`,
        in_place: parts.filter(x => x.is === 'in').map(({ l }) => {
          const r = this.memory().receipts?.find(r => r.id === l.id)?.result, ticket = r?.position ?? r?.order, open = s.positions.find(t => t.ticket === ticket);
          return open ? `${words(l.command)}, is open (#${ticket})` : `${words(l.command)}, went in as #${ticket} and is no longer open`;
        }),
        missing: parts.filter(x => x.is !== 'in').map(({ l, is }) => `${words(l.command)}: ${is === 'sent' ? 'your broker has not said yet whether it went in' : l.why ? `not done. ${l.why}` : 'not sent'}`),
        finish: out ? null : 'Send the rest', finish_note: out ? 'This is checked with your broker by itself, within a few minutes.' : 'The rest goes at today’s price and is checked against your limits again.',
        cancel: out ? null : 'Leave it as it is', cancel_note: out ? '' : 'Nothing more is sent. Open trades stay as they are.',
      }];
    });
  }

  private async plan(body: unknown): Promise<Obj> {
    const b = obj(body), id = String(b.id ?? ''), legs = (Array.isArray(b.legs) ? b.legs : []).map(l => ({ id: String(obj(l).id ?? ''), command: obj(obj(l).command) as Command }));
    if (!id || !legs.length || legs.length > 6 || legs.some(l => !l.id || l.command.type !== 'market') || b.link || b.guard || b.partials) throw invalid('Linked orders and partial closes work in the phone and desktop apps, not in the browser.');
    this.ready();
    if (!this.memory().plans?.some(p => p.id === id)) this.keep(m => ({ ...m, plans: [...(m.plans ?? []), { id, legs }].slice(-20) }));
    return this.runPlan(id, false);
  }

  private async runPlan(id: string, again: boolean): Promise<Obj> {
    if (this.planning.has(id)) throw invalid('This is already being sent. Wait for it to finish.');
    const change = (at: number, leg: { id?: string; why?: string }) => this.keep(m => ({ ...m, plans: (m.plans ?? []).map(p => p.id === id ? { ...p, legs: p.legs.map((l, i) => i === at ? { ...l, ...leg } : l) } : p) }));
    const forget = () => this.keep(m => ({ ...m, plans: (m.plans ?? []).filter(p => p.id !== id) }));
    this.planning.add(id);
    try {
      const plan = this.memory().plans?.find(p => p.id === id);
      if (!plan) throw invalid('This order is already settled.');
      if (again && plan.legs.some(l => this.part(l) === 'sent')) throw invalid('Your broker has not answered for part of this yet. Nothing was sent.');
      let placed = 0;
      for (const [i, leg] of plan.legs.entries()) {
        const is = this.part(leg);
        if (is === 'in') { placed++; continue; }
        // A refusal is what its old name answers with from now on.
        const name = again && is === 'refused' ? `${leg.id.split('.')[0]}.${this.now()}` : leg.id;
        if (name !== leg.id) change(i, { id: name });
        let stopped: string | null = null, unknown = false;
        try {
          const r = await this.order({ client_mutation_id: name, command: leg.command }, !(Number(leg.command.sl) > 0));
          if (!r.ok) stopped = r.error || 'Refused by the broker.';
        } catch (e) {
          unknown = !(e instanceof HubError && e.status >= 400 && e.status < 500 && e.message !== 'uncertain');
          stopped = e instanceof HubError ? e.detail || e.message : e instanceof Error ? e.message : 'No answer.';
        }
        if (stopped === null) { placed++; continue; }
        if (!unknown) change(i, { why: stopped });
        if (placed === 0 && !unknown) forget();
        return { ok: false, placed, results: [], stopped, unknown, missing: [] };
      }
      forget();
      return { ok: true, placed, results: [], stopped: null, unknown: false, missing: [] };
    } finally { this.planning.delete(id); this.emit('snapshot', {}); }
  }

  private cancelPlan(id: string): Obj {
    const plan = this.memory().plans?.find(p => p.id === id);
    if (!plan) throw invalid('This order is already settled.');
    if (this.planning.has(id) || plan.legs.some(l => this.part(l) === 'sent')) throw invalid('Your broker has not answered for part of this yet, so it cannot be cancelled yet.');
    this.keep(m => ({ ...m, plans: (m.plans ?? []).filter(p => p.id !== id) }));
    this.emit('snapshot', {});
    return { ok: true };
  }

  private async tradeAction(body: unknown): Promise<Result> {
    const b = obj(body), id = String(b.mutation_id ?? ''), ticket = Number(b.ticket);
    if (!id) throw invalid('That change has no reference.');
    return this.inTurn(async () => {
      const known = this.known(id);
      if (known) return known;
      this.ready();
      const all = this.snapshot(['']);
      const before = all.positions.find(p => p.ticket === ticket) ?? all.orders.find(o => o.ticket === ticket);
      if (!before) throw invalid('This trade is no longer open.');
      const snapshot = await this.priced(before.symbol);
      const verdict = obj(this.o.rules({ op: 'trade_change', ...await this.facts(before.symbol, snapshot, false), account: b.account, ticket, expected: b.expected, operation: b.operation }));
      this.refuse(verdict.refusal);
      return this.send({ id, command: verdict.command as Command, before, sent_ms: this.now() }, snapshot.quotes[before.symbol]);
    });
  }

  private write(receipt: Receipt): void {
    this.keep(m => ({ ...m, receipts: [...(m.receipts ?? []).filter(r => r.id !== receipt.id), receipt].slice(-100) }));
  }
  private finish(receipt: Receipt, result: Result): Result {
    // The answer is real even if this browser has no room to note it.
    try { this.write({ ...receipt, result }); } catch { /* Asked again, it is looked up at the broker. */ }
    this.dealCache = null;
    this.emit('mutation', { id: receipt.id });
    return result;
  }

  private async send(receipt: Receipt, quote: Quote | undefined): Promise<Result> {
    try { this.write(receipt); }
    catch { throw invalid('This browser could not note the order down first, so it was not sent. Free some storage and try again.'); }
    let row: NativeTradeResult;
    try {
      row = await this.o.session.sendTrade(receipt.command as unknown as NativeTradeCommand, quote?.bid ?? 0, quote?.ask ?? 0, undefined, late => {
        if (!this.closed) this.finish(receipt, this.answer(receipt, late) ?? success({ order: ticketOf(late.order) }));
      });
    } catch (e) {
      if (!tradeNotSent(e)) throw new HubError(409, 'uncertain');
      const code = /^refused (\d+): /.exec((e as Error).message);
      return this.finish(receipt, refused(code ? this.words(Number(code[1])) : (e as Error).message, code ? Number(code[1]) : null));
    }
    for (let waited = 0; ; waited += 150) {
      const result = this.answer(receipt, row) ?? this.found(receipt);
      if (result) return this.finish(receipt, result);
      if (waited >= FILL_MS || this.closed) throw new HubError(409, 'uncertain');
      await pause(150);
    }
  }

  private words(code: number): string { return String(this.o.rules({ op: 'refused', code })); }

  /** What the broker's answer means; null for a market order taken but not filled yet. */
  private answer(receipt: Receipt, row: NativeTradeResult): Result | null {
    if (row.status < 10008 || row.status > 10010) return refused(this.words(row.status), row.status);
    const deal = ticketOf(row.deal), order = ticketOf(row.order);
    if (receipt.command.type === 'market' && row.status === 10008 && deal === null) {
      const p = order === null ? undefined : this.snapshot(['']).positions.find(p => p.ticket === order);
      return p ? success({ order, position: p.ticket, price: p.price_open }) : null;
    }
    return success({ retcode: row.status, order, deal, price: row.price > 0 ? row.price : null });
  }

  /** The account itself showing that an order or change went through. */
  private found(r: Receipt): Result | null {
    if (!this.o.session.connected) return null;
    let s: Snapshot;
    try { s = this.snapshot(['']); } catch { return null; }
    const c = r.command, ticket = Number(c.ticket);
    if (c.type === 'market' || c.type === 'pending') {
      const tag = /#[0-9a-f]{8}$/.exec(String(c.comment))?.[0];
      if (!tag) return null;
      const p = s.positions.find(p => p.symbol === c.symbol && p.comment.includes(tag));
      const o = c.type === 'pending' ? s.orders.find(o => o.symbol === c.symbol && o.comment.includes(tag)) : undefined;
      const d = this.dealCache?.rows.find(d => d.symbol === c.symbol && d.comment.includes(tag));
      if (p) return success({ position: p.ticket, price: p.price_open });
      if (o) return success({ order: o.ticket });
      return d ? success({ deal: d.ticket, position: d.position_id, price: d.price }) : null;
    }
    const p = s.positions.find(p => p.ticket === ticket), o = s.orders.find(o => o.ticket === ticket);
    const levels = (t: Position | Order | undefined) => !!t && near(t.sl, Number(c.sl)) && near(t.tp, Number(c.tp));
    const done = c.type === 'modify_position' ? levels(p)
      : c.type === 'modify_order' ? levels(o) && near(o!.price, Number(c.price))
      : c.type === 'cancel_order' ? !o
      : c.type === 'close_position' ? !p || (typeof c.volume === 'number' && !!r.before && p.volume < r.before.volume - 1e-9) : false;
    return done ? success() : null;
  }

  /** Looks for an order that had no answer. Once the broker has had ample time and never heard of it, it was not placed. */
  private settle(r: Receipt): Result | null {
    const found = this.found(r);
    if (found) return this.finish(r, found);
    const cache = this.dealCache;
    const entry = r.command.type === 'market' || r.command.type === 'pending';
    if (!this.o.session.connected || this.now() - r.sent_ms < SETTLED_MS) return null;
    if (entry && !(cache && cache.from * 1000 < r.sent_ms - 60_000 && cache.readMs > r.sent_ms + SETTLED_MS)) return null;
    return this.finish(r, refused(NEVER));
  }

  private settling = false;
  private settleOld(): void {
    const waiting = (this.memory().receipts ?? []).filter(r => !r.result && this.now() - r.sent_ms > FILL_MS + 2_000);
    if (!waiting.length || this.settling) return;
    this.settling = true;
    void (async () => {
      try {
        const now = Math.floor(this.now() / 1000), from = Math.min(...waiting.map(r => Math.floor(r.sent_ms / 1000))) - 3_600;
        await this.deals(from, now + 60).catch(() => undefined);
        for (const r of waiting) this.settle(r);
      } finally { this.settling = false; }
    })();
  }

  // Requests -----------------------------------------------------------------

  async request<T>(path: string, decoder: Decoder<T>, method: TradingMethod, body?: unknown): Promise<T> {
    return decoder(await this.answerTo(path, method, body), '$');
  }

  private async answerTo(full: string, method: TradingMethod, body: unknown): Promise<unknown> {
    const url = new URL(full, 'https://desk.invalid'), q = url.searchParams, b = obj(body);
    if (url.pathname === '/status') return { connected: !this.closed && this.o.session.connected, account_id: this.closed ? null : this.o.accountId, transport: 'mt5-native', server_trading_enabled: true };
    if (url.pathname === '/disconnect') { this.close(); return { ok: true }; }
    if (this.closed || !this.o.session.connected) throw new Problem('Your broker is not connected. Log in again.');
    const path = url.pathname.replace(/^\/core/, '');
    if (path.startsWith('/rulebook')) return this.rulebook(path, method, body);
    const [, planned, press] = /^\/orders\/plan\/([\w.-]+)\/(finish|cancel)$/.exec(method === 'POST' ? path : '') ?? [];
    if (planned) {
      if (press === 'cancel') return this.cancelPlan(planned);
      this.ready();
      return this.runPlan(planned, true);
    }
    switch (`${method} ${path}`) {
      case 'GET /state': return this.state();
      case 'POST /watch': {
        const names = (Array.isArray(b.symbols) ? b.symbols : []).slice(0, 20).map(s => this.market(String(s)));
        this.watch(names);
        return { streaming: [...this.watched.keys()] };
      }
      case 'GET /bars': {
        const symbol = this.market(q.get('symbol') ?? ''), before = q.get('before');
        this.watch([symbol]);
        return this.bars.bars(symbol, q.get('tf') ?? '', Math.min(5000, Math.max(1, Number(q.get('count')) || 500)), before === null ? undefined : Number(before));
      }
      case 'GET /deals': {
        const now = Math.floor(this.now() / 1000);
        return this.deals(Number(q.get('from')) || now - 30 * DAY, Number(q.get('to')) || now + 60);
      }
      case 'GET /propguard': return this.guard();
      case 'PUT /propguard':
        await this.change(c => {
          const saved = obj(c.settings.prop_guard);
          const answer = obj(this.o.rules({ op: 'guard_save', ...('enabled' in saved ? { saved } : {}), sent: b }));
          if (!answer.rules) throw invalid(String(answer.refused));
          const next = obj(answer.rules), typed = (r: Obj) => r.custom ? JSON.stringify([r.initial_balance, obj(r.custom).highest_day_end]) : '';
          // Another start or highest day is another evaluation: what was seen before is not its.
          if (typed(next) && typed(next) !== typed(saved)) this.keep(m => ({ ...m, guardDays: { ...obj(m.guardDays), high: 0 } }));
          return { settings: { ...c.settings, prop_guard: next }, rulebook: c.rulebook };
        });
        return { ok: true, ...await this.guard() };
      case 'GET /propguard/best-day': {
        const rules = obj((await this.readConfig()).settings.prop_guard), cap_pct = Number(rules.consistency_cap_pct ?? 0), now = Math.floor(this.now() / 1000);
        if (rules.enabled !== true || !(cap_pct > 0)) return { best_day: null };
        const deals = await this.deals(now - 365 * DAY, now + 60);
        return { best_day: this.o.rules({ op: 'guard_best_day', results: deals.map(d => [d.time, d.profit + d.swap + d.commission]), reset: rules.day_reset ?? 'utc', cap_pct }) };
      }
      case 'GET /propguard/presets': {
        const s = this.snapshot(['']), saved = (await this.guard()).rules as { enabled?: boolean; initial_balance?: number } | null;
        // While the Guardian is on, its own starting balance counts: today's, after a loss, would move the floor down.
        const balance = saved?.enabled && (saved.initial_balance ?? 0) > 0 ? saved.initial_balance! : s.balance > 0 ? s.balance : s.equity;
        return { presets: balance > 0 ? this.o.rules({ op: 'guard_presets', balance }) : [] };
      }
      case 'POST /orders/batch':
        if (b.kind !== 'emergency_flatten_and_disarm') break;
        return this.closeEverything();
      case 'POST /warning/read': this.keep(({ warning: _read, ...m }) => m); this.emit('snapshot', {}); return { ok: true };
      case 'POST /orders/plan': return this.plan(body);
      case 'POST /mutate': return this.order(body, false);
      case 'POST /one-click': return this.order(body, true);
      case 'POST /execution/trade-action': return this.tradeAction(body);
      case 'GET /execution': return { account: { paused: false, pause_reason: '', hard_stop: null } };
      case 'POST /arm':
        if (this.o.session.account.read_only) throw invalid('This is the read-only password, so the account can only be looked at. Log in with the main MT5 password to trade.');
        if (b.warning_read !== true) throw invalid('Read and accept the risk warning first.');
        if (this.o.session.account.mode === 'real' && b.real_account !== true) throw invalid('Confirm that this account uses real money first.');
        this.armed = true;
        this.emit('lease', {});
        return { armed: true };
      case 'POST /disarm': this.armed = false; this.emit('lease', {}); return { armed: false };
      case 'GET /settings': { const { [PENDING_KEY]: _, ...settings } = (await this.readConfig()).settings; return settings; }
      case 'PUT /settings':
        await this.change(c => ({ settings: { ...b, ...(PENDING_KEY in c.settings ? { [PENDING_KEY]: c.settings[PENDING_KEY] } : {}) }, rulebook: c.rulebook }));
        return this.answerTo('/settings', 'GET', undefined);
      case 'POST /trade-groups': case 'POST /trade-groups/split': {
        const tickets = (Array.isArray(b.tickets) ? b.tickets : []).map(Number).filter(Number.isSafeInteger);
        const rest = (g: number[]) => g.filter(t => !tickets.includes(t));
        this.keep(m => ({ ...m, groups: [...(m.groups ?? []).map(rest).filter(g => g.length > 1), ...(path.endsWith('split') ? [] : [tickets])] }));
        return { ok: true, trade_groups: this.memory().groups ?? [] };
      }
    }
    throw new Problem('This works in the phone and desktop apps, not in the browser.');
  }

  private async guard(): Promise<Obj> {
    const { settings } = await this.readConfig();
    return { rules: settings.prop_guard ?? null, status: this.o.rules({ op: 'guard', ...await this.facts('', this.snapshot([''])) }) };
  }

  /** Cancels every waiting order, closes every trade, after disarming. Works disarmed too: it only ever takes risk away. */
  private closeEverything(): Promise<Obj> {
    return this.inTurn(async () => {
      if (!this.o.session.connected) throw new Problem('Your broker is not connected. Nothing was closed.');
      // First, so nothing else is sent while these are being closed. Pretend money is never armed or disarmed.
      if (!this.o.paper) { this.armed = false; this.emit('lease', {}); }
      const { positions, orders } = this.snapshot(['']);
      const jobs = [
        ...orders.map(o => ({ before: o, command: { type: 'cancel_order', ticket: o.ticket } as Command })),
        ...positions.map(p => ({ before: p, command: { type: 'close_position', ticket: p.ticket } as Command })),
      ];
      const left: string[] = [];
      for (const { before, command } of jobs) {
        const name = `${before.symbol} #${before.ticket}`;
        try {
          const s = await this.priced(before.symbol);
          const result = await this.send({ id: crypto.randomUUID(), command, before, sent_ms: this.now() }, s.quotes[before.symbol]);
          if (!result.ok) left.push(`${name}: ${String(result.error ?? 'refused')}`);
        } catch (e) { left.push(`${name}: ${e instanceof HubError && e.message === 'uncertain' ? 'no answer yet' : (e as Error).message}`); }
      }
      if (left.length) throw invalid(`${jobs.length - left.length} of ${jobs.length} were closed${this.o.paper ? '' : ' and trading is disarmed'}. Still to check: ${left.join('; ')}`);
      return { ok: true, closed: positions.length, cancelled: orders.length };
    });
  }

  private readonly ends = new Set<() => void>();
  events(signal: AbortSignal, receive: Listener): Promise<void> {
    if (this.closed) return Promise.reject(new Problem('Your broker is not connected. Log in again.'));
    return new Promise((resolve, reject) => {
      const stop = () => { this.listeners.delete(receive); this.ends.delete(ended); signal.removeEventListener('abort', aborted); };
      const ended = () => { stop(); resolve(); };
      const aborted = () => { stop(); reject(new DOMException('The request was cancelled.', 'AbortError')); };
      if (signal.aborted) { aborted(); return; }
      this.listeners.add(receive); this.ends.add(ended);
      signal.addEventListener('abort', aborted, { once: true });
      queueMicrotask(() => { if (this.listeners.has(receive)) receive('snapshot', {}); });
    });
  }
}
