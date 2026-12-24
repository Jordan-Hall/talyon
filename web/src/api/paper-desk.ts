// A paper account behind the same engine as an MT5 account, so the chart, the
// Trades page and the trader's own rules treat both alike. The hub holds the
// money and fills at live prices; this only speaks its language.
import { markAndEvaluateAccounts } from './anonPaper';
import type { DeskCandles, DeskCodec, DeskSession } from './browser-desk';
import { friendlyError, HubError } from './http';
import type { Hub } from './hub';
import { refusedHere, type NativeTradeCommand, type NativeTradeResult } from './native-session';
import { fetchPublicQuotes, PaperApi, subscribePublicTicks, type PaperAccount, type PaperSymbolQuote } from './paper';
import type { Account } from './types';

/** The hub numbers positions and waiting orders apart; here they share one list. */
const ORDER = 1_000_000_000;
const POLL_MS = 4_000;
const PAPER_SERVER = 'Paper';

/** An account in the list of accounts. Paper ones are numbered below zero, clear of every MT5 account. */
export type DeskAccount = Account & { paper?: PaperAccount };
export function paperAsAccount(paper: PaperAccount): DeskAccount {
  return { id: -paper.id, login: paper.id, server: PAPER_SERVER, broker: '', mode: 'demo', created_ms: paper.created_ms, paper };
}
/** How an account is named wherever one is picked. */
export function accountLabel(a: DeskAccount): string { return a.paper ? a.paper.name : `${a.login} on ${a.server}`; }
export function accountKind(a: DeskAccount): 'Paper' | 'Demo' | 'Real money' { return a.paper ? 'Paper' : a.mode === 'demo' ? 'Demo' : 'Real money'; }

type Sources = {
  api: Pick<PaperApi, 'list' | 'placeOrder' | 'modifyOrder' | 'cancelOrder' | 'modifyPosition' | 'closePosition'>;
  quotes?: typeof fetchPublicQuotes;
  ticks?: typeof subscribePublicTicks;
};

export class PaperSession {
  readonly connected = true;
  readonly account;
  private paper: PaperAccount;
  private quotes: PaperSymbolQuote[] = [];
  private readonly moved = new Set<string>();
  private readonly listeners = new Set<(frame: { command: number; body: Uint8Array }) => unknown>();
  private poll: ReturnType<typeof setTimeout> | undefined;
  private stopTicks: (() => void) | undefined;
  private closed = false;
  private asked = 0;
  private shown = 0;

  private constructor(private readonly id: number, paper: PaperAccount, quotes: PaperSymbolQuote[], private readonly o: Sources) {
    this.paper = paper;
    this.quotes = quotes;
    this.account = { login: String(id), server: PAPER_SERVER, mode: 'demo', read_only: false };
  }

  static async open(id: number, o: Sources): Promise<PaperSession> {
    const { accounts, symbols } = await o.api.list();
    const paper = accounts.find(a => a.id === id);
    if (!paper) throw refusedHere('This paper account no longer exists.');
    const session = new PaperSession(id, paper, symbols, o);
    session.stopTicks = (o.ticks ?? subscribePublicTicks)({
      onSnapshot: symbols => session.priced(symbols),
      onTick: tick => session.priced(session.quotes.map(q => q.symbol === tick.symbol ? { ...q, ...tick, note: tick.note ?? '' } : q), tick.symbol),
    });
    session.again();
    return session;
  }

  private tell(command: number): void { for (const heard of [...this.listeners]) heard({ command, body: new Uint8Array() }); }
  private priced(quotes: PaperSymbolQuote[], only?: string): void {
    if (this.closed) return;
    this.quotes = quotes;
    for (const q of quotes) if (!only || q.symbol === only) this.moved.add(q.symbol);
    this.tell(51);
  }
  /** Answers can cross; one older than what is shown is dropped. */
  private take(accounts: PaperAccount[], turn: number): void {
    if (turn < this.shown || this.closed) return;
    const next = accounts.find(a => a.id === this.id);
    if (!next) return;
    this.shown = turn;
    const book = (a: PaperAccount) => JSON.stringify([a.balance, a.status, a.positions.map(p => [p.id, p.volume, p.sl, p.tp]), a.orders]);
    const changed = book(next) !== book(this.paper);
    this.paper = next;
    if (changed) this.tell(55);
  }
  private again(): void {
    if (this.closed) return;
    this.poll = setTimeout(async () => {
      const turn = ++this.asked;
      try { const { accounts, symbols } = await this.o.api.list(); this.take(accounts, turn); this.priced(symbols); } catch { /* The next look tries again. */ }
      this.again();
    }, POLL_MS);
  }

  deskSnapshot(): string {
    const now = Date.now(), a = markAndEvaluateAccounts([this.paper], this.quotes, false).accounts[0]!;
    return JSON.stringify({
      login: this.id, account_mode: 'demo', server: PAPER_SERVER, currency: a.currency, balance: a.balance, credit: 0, equity: a.equity,
      margin: a.margin_used, margin_free: a.free_margin, margin_level: a.margin_level_pct, leverage: a.leverage, timestamp_ms: now, server_utc_offset_seconds: 0,
      positions: a.positions.map(p => ({ ticket: p.id, symbol: p.symbol, side: p.side, volume: p.volume, price_open: p.entry_price, sl: p.sl, tp: p.tp, profit: p.floating_pnl ?? 0, swap: 0, commission: 0, time_open: Math.floor(p.opened_ms / 1000), comment: p.comment, magic: 0 })),
      orders: a.orders.map(o => ({ ticket: ORDER + o.id, symbol: o.symbol, kind: o.kind, volume: o.volume, price: o.price, sl: o.sl, tp: o.tp, comment: o.comment, time_setup: Math.floor(o.created_ms / 1000), stop_limit: 0, expiry: 0 })),
      specs: Object.fromEntries(a.markets.map(m => {
        const tick = Number(`1e-${m.digits}`);
        return [m.symbol, { symbol: m.symbol, digits: m.digits, point: tick, tick_size: tick, tick_value: m.per_unit / 10 ** m.digits, volume_min: 0.01, volume_step: 0.01, volume_max: 100, contract_size: m.contract_size, stops_level_points: 0, freeze_level_points: 0 }];
      })),
      // The hub lists only prices it will fill at now, so each is as fresh as this answer.
      quotes: Object.fromEntries(this.quotes.map(q => [q.symbol, { symbol: q.symbol, bid: q.bid, ask: q.ask, time_ms: now }])),
    });
  }
  deskTicks(): string {
    const moved = this.quotes.filter(q => this.moved.has(q.symbol)).map(q => ({ symbol: q.symbol, bid: q.bid, ask: q.ask, time_ms: Date.now() }));
    this.moved.clear();
    return JSON.stringify(moved);
  }
  followIds(): number[] { return []; }
  async follow(): Promise<void> { /* Every paper market is always followed. */ }
  subscribe(heard: (frame: any) => unknown): () => void { this.listeners.add(heard); return () => this.listeners.delete(heard); }
  /** Only history is ever read, and it comes with the account. */
  async read(command: number): Promise<{ command: number; body: Uint8Array }> { return { command, body: new Uint8Array() }; }

  /** Closed trades and open ones as the deals a broker would list. */
  deals(): string {
    const units = (lots: number) => String(Math.round(lots * 1e8));
    const rows: object[] = [];
    // Parts of one trade share the moment it was opened; an open one keeps its own number.
    const parts = new Map<string, { id: number; volume: number; at: { symbol: string; side: string; entry_price: number; opened_ms: number; comment?: string } }>();
    const key = (t: { symbol: string; side: string; opened_ms: number }) => `${t.opened_ms} ${t.symbol} ${t.side}`;
    const part = (t: { id: number; symbol: string; side: string; entry_price: number; opened_ms: number; volume: number; comment?: string }, id: number) => {
      const p = parts.get(key(t)) ?? { id, volume: 0, at: t };
      p.volume += t.volume;
      parts.set(key(t), p);
      return p.id;
    };
    for (const p of this.paper.positions) part(p, p.id);
    for (const t of this.paper.recent_trades) {
      const position = part(t, t.opened_ms);
      rows.push({ ticket: t.id * 2 + 1, order: 0, position, symbol: t.symbol, kind: t.side === 'buy' ? 1 : 0, entry: 1, volume_units: units(t.volume), price: t.exit_price, profit: t.pnl, swap: 0, commission: 0, server_seconds: Math.floor(t.closed_ms / 1000), comment: t.reason });
    }
    for (const { id, volume, at } of parts.values())
      rows.push({ ticket: id * 2, order: 0, position: id, symbol: at.symbol, kind: at.side === 'buy' ? 0 : 1, entry: 0, volume_units: units(volume), price: at.entry_price, profit: 0, swap: 0, commission: 0, server_seconds: Math.floor(at.opened_ms / 1000), comment: at.comment ?? '' });
    return JSON.stringify({ deals: rows });
  }

  async sendTrade(command: NativeTradeCommand): Promise<NativeTradeResult> {
    if (this.closed) throw refusedHere('This paper account is no longer open here.');
    const turn = ++this.asked, before = new Set(this.paper.positions.map(p => p.id));
    let accounts: PaperAccount[];
    try { ({ accounts } = await this.placeOnce(command)); }
    catch (error) {
      // The hub said no, so nothing happened. No answer at all is left to be looked up.
      if (error instanceof HubError && error.status >= 400 && error.status < 500) throw refusedHere(error.status === 400 ? error.message : friendlyError(error));
      throw error;
    }
    this.take(accounts, turn);
    const now = accounts.find(a => a.id === this.id), made = now?.positions.find(p => !before.has(p.id));
    const waiting = command.type === 'pending' ? now?.orders[0]?.id : undefined;
    return {
      request_id: 0, status: 10009, order: String(waiting ? ORDER + waiting : 0), deal: String(command.type === 'market' ? made?.id ?? 0 : 0),
      volume_units: '0', price: command.type === 'market' ? made?.entry_price ?? 0 : 0,
    } as NativeTradeResult;
  }
  /** A new order whose answer was lost is asked about again under the same number, so it is never placed twice. */
  private async placeOnce(c: NativeTradeCommand): Promise<{ accounts: PaperAccount[] }> {
    if (c.type !== 'market' && c.type !== 'pending') return this.place(c, '');
    const id = crypto.randomUUID();
    for (let again = 0; ; again++) {
      try { return await this.place(c, id); }
      catch (error) {
        if (again >= 2 || this.closed || (error instanceof HubError && error.status >= 400 && error.status < 500)) throw error;
        await new Promise(done => setTimeout(done, 600 * (again + 1)));
      }
    }
  }
  private place(c: NativeTradeCommand, id: string): Promise<{ accounts: PaperAccount[] }> {
    const { api } = this.o, levels = (t: { sl?: number; tp?: number }) => ({ ...(t.sl ? { sl: t.sl } : {}), ...(t.tp ? { tp: t.tp } : {}) });
    switch (c.type) {
      case 'market': return api.placeOrder(this.id, { symbol: c.symbol, side: c.side, volume: c.volume, ...levels(c), comment: c.comment ?? '', client_mutation_id: id });
      case 'pending': return api.placeOrder(this.id, { symbol: c.symbol, side: c.kind.startsWith('buy') ? 'buy' : 'sell', volume: c.volume, price: c.price, ...levels(c), comment: c.comment ?? '', client_mutation_id: id });
      case 'modify_position': return api.modifyPosition(this.id, c.ticket, { sl: c.sl, tp: c.tp });
      case 'modify_order': return api.modifyOrder(this.id, c.ticket - ORDER, { price: c.price, sl: c.sl, tp: c.tp });
      case 'cancel_order': return api.cancelOrder(this.id, c.ticket - ORDER);
      case 'close_position': {
        const open = this.paper.positions.find(p => p.id === c.ticket);
        return api.closePosition(this.id, c.ticket, { close_pct: c.volume && open ? Math.min(100, (c.volume / open.volume) * 100) : 100, reason: 'Closed by you' });
      }
    }
  }

  async close(): Promise<void> { this.closed = true; clearTimeout(this.poll); this.stopTicks?.(); this.listeners.clear(); }
}

/** The two parts of the engine a paper account does its own way. */
export function paperParts(session: PaperSession, hub: Pick<Hub, 'bars'>): { session: DeskSession; codec: DeskCodec; candles: DeskCandles } {
  const none = () => new Uint8Array();
  return {
    session: session as unknown as DeskSession,
    codec: { barRequest: none, bars: () => ({ oldest: null, bars: [] }), dealRequest: none, deals: () => session.deals() },
    candles: { bars: (symbol, tf, count, before) => hub.bars(symbol, tf, count, before), tick: () => undefined, missed: () => undefined },
  };
}
