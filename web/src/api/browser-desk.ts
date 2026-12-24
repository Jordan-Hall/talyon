// The trading engine for an MT5 account this browser is logged in to. It
// answers the same questions as the engine on the phone and desktop, from the
// trader's own connection to their broker, and checks the same rules before
// anything is sent. It never trades by itself.
import type { DeskRules } from '../wasm/desk';
import type { Decoder } from './decode';
import { DeskBars, type DecodeBars } from './desk-bars';
import { countDeals, DAY, weekStart, type DeskCounts, type DeskDeal } from './desk-counts';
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
type Memory = { held?: unknown; peak?: number; day?: [number, number]; week?: [number, number]; groups?: number[][]; receipts?: Receipt[]; guardDays?: Obj };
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
  private dealCache: { from: number; to: number; readMs: number; rows: DeskDeal[] } | null = null;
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

  /** Equity when the day and week were first seen here, and the most ever seen. */
  private remember(s: Snapshot): void {
    const now = this.now() / 1000, day = Math.floor(now / DAY), week = weekStart(now);
    const m = this.memory();
    if (m.day?.[0] === day && m.week?.[0] === week && (m.peak ?? 0) >= s.equity) return;
    try {
      this.keep(old => ({
        ...old, peak: Math.max(old.peak ?? 0, s.equity),
        // First seen part-way through is worked out from the deals instead, so only midnight's own value is kept.
        ...(old.day?.[0] === day ? {} : { day: [day, now - day * DAY < 60 ? s.equity : 0] as [number, number] }),
        ...(old.week?.[0] === week ? {} : { week: [week, now - week < 60 ? s.equity : 0] as [number, number] }),
      }));
    } catch { /* A full store only costs the shortcut. */ }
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
      const rows = deals.filter(d => d.kind === 0 || d.kind === 1).map((d): DeskDeal => ({
        ticket: Number(d.ticket), order: Number(d.order), position_id: Number(d.position), symbol: String(d.symbol),
        side: d.kind === 0 ? 'buy' : 'sell', entry: d.entry === 0 ? 'in' : d.entry === 2 ? 'in_out' : 'out',
        volume: Number(d.volume_units) / 1e8, price: Number(d.price), profit: Number(d.profit), swap: Number(d.swap),
        commission: Number(d.commission), time: Number(d.server_seconds) - offset, comment: String(d.comment ?? ''),
      }));
      this.dealCache = { from, to, readMs, rows };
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
  private async facts(symbol: string, snapshot: Snapshot): Promise<Obj> {
    let c: DeskConfig;
    try { c = await this.readConfig(CONFIG_MS); }
    catch (e) {
      // Rules read earlier still stand; none ever read is not the same as having none.
      if (!this.config) throw e instanceof HubError && e.status === 401 ? e : invalid('Your own rules could not be read, so nothing was sent. Check your connection and try again.');
      c = this.config;
    }
    const book = this.book(c), rules = c.rulebook, guard = obj(c.settings.prop_guard).enabled === true;
    let counts: Partial<DeskCounts> = {};
    const trend: Record<string, number[]> = {};
    const asked = JSON.stringify(rules);
    const news = asked.includes('"minutes_to_') || guard && Number(obj(c.settings.prop_guard).news_blackout_minutes) > 0
      ? await this.o.news?.(symbol).catch(() => null) : null;
    if (rules.length || guard) {
      const now = Math.floor(this.now() / 1000);
      let deals: DeskDeal[];
      try { deals = await this.deals(weekStart(now), now + 60); }
      catch { throw invalid('Today’s trades could not be read from your broker, so your rules could not be checked. Nothing was sent.'); }
      const m = this.memory();
      counts = countDeals(deals, new Set(snapshot.positions.map(p => p.ticket)), symbol, this.now(), snapshot.balance + Number(snapshot.credit ?? 0), {
        peak: Math.max(m.peak ?? 0, snapshot.equity),
        ...(m.day && m.day[0] === Math.floor(now / DAY) && m.day[1] > 0 ? { day: m.day[1] } : {}),
        ...(m.week && m.week[0] === weekStart(now) && m.week[1] > 0 ? { week: m.week[1] } : {}),
      });
      if (asked.includes('"with_trend"')) {
        await Promise.all(['H1', 'H4', 'D1'].map(async tf => {
          // A trend that cannot be read is refused by the rule itself.
          trend[tf.toLowerCase()] = (await this.bars.bars(symbol, tf, 120, undefined, true).catch(() => [])).map(b => b.close);
        }));
      }
    }
    const guard_days = guard ? this.guardDays(obj(c.settings.prop_guard), snapshot, counts.day_start ?? 0) : null;
    return { now_ms: this.now(), book, snapshot, counts, trend, ...(news ? { news } : {}), ...(guard_days ? { guard_days } : {}), held: this.memory().held ?? {}, limits: c.settings };
  }

  /** The firm's own days on this account: where today started and the highest balance one ended on. */
  private guardDays(rules: Obj, s: Snapshot, first_start: number): Obj {
    const old = obj(this.memory().guardDays);
    const days = obj(this.o.rules({
      op: 'guard_days', days: old, reset: rules.day_reset ?? 'utc', now_ms: this.now(),
      balance: s.balance + Number(s.credit ?? 0), equity: s.equity, first_start,
    }));
    if (JSON.stringify(days) !== JSON.stringify(old)) this.keep(m => ({ ...m, guardDays: days }));
    return days;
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
      const verdict = obj(this.o.rules({ op: 'trade_change', ...await this.facts(before.symbol, snapshot), account: b.account, ticket, expected: b.expected, operation: b.operation }));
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
