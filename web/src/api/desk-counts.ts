// What the trader's rules count (trades and losses today, runs, day and week
// starts), read from the broker's own deals so it is right on any device.

export type DeskDeal = { ticket: number; order: number; position_id: number; symbol: string; side: 'buy' | 'sell'; entry: 'in' | 'out' | 'in_out'; volume: number; price: number; profit: number; swap: number; commission: number; time: number; comment: string };
export type DeskCounts = { day_start: number; week_start: number; peak: number; trades_day: number; trades_day_symbol: number; losses_day: number; loss_streak: number; win_streak: number; last_loss_ms: number | null; last_loss_symbol_ms: number | null };

export const DAY = 86_400;
/** Seconds since 1970 of this week's Monday, UTC. */
export const weekStart = (nowSec: number) => { const day = Math.floor(nowSec / DAY); return (day - ((day + 3) % 7)) * DAY; };

/** Trades the engine placed by itself are not the trader's own entries. */
const automatic = (comment: string) => /^(st:|gd:|sig)/i.test(comment);

/** Money that is not a trade: `deposit` (also a withdrawal), `credit`, or a `cost` such as a fee. */
export type MoneyMove = { ticket: number; time: number; amount: number; kind: 'deposit' | 'credit' | 'cost' };
/** From MetaTrader's own deal types, as the engine reads them (MoneyMove::from_mt5). */
export function moneyKind(kind: number, amount: number): MoneyMove['kind'] | null {
  if (kind === 0 || kind === 1 || !Number.isFinite(amount) || amount === 0) return null;
  if (kind === 2) return 'deposit';
  if (kind === 3 || kind === 6) return 'credit';
  return kind === 4 || kind >= 7 && kind <= 17 || amount < 0 ? 'cost' : 'deposit';
}

/** `starts`: the day's and week's start and the peak, which the rules module works out. */
export function countDeals(deals: readonly DeskDeal[], open: ReadonlySet<number>, symbol: string, nowMs: number, starts: Pick<DeskCounts, 'day_start' | 'week_start' | 'peak'>): DeskCounts {
  const now = Math.floor(nowMs / 1000), today = Math.floor(now / DAY) * DAY;
  const net = (d: DeskDeal) => d.profit + d.swap + d.commission;
  const entries = new Map<number, DeskDeal>();
  const trades = new Map<number, { symbol: string; money: number; closed: number }>();
  for (const d of [...deals].sort((a, b) => a.time - b.time || a.ticket - b.ticket)) {
    if (d.entry === 'in' && d.time >= today && !automatic(d.comment) && !entries.has(d.position_id)) entries.set(d.position_id, d);
    const t = trades.get(d.position_id) ?? { symbol: d.symbol, money: 0, closed: 0 };
    t.money += net(d);
    if (d.entry !== 'in') t.closed = d.time;
    trades.set(d.position_id, t);
  }
  // A trade part closed is not over yet.
  const closed = [...trades].filter(([id, t]) => t.closed > 0 && !open.has(id)).map(([, t]) => t).sort((a, b) => a.closed - b.closed);
  let losses = 0, lossRun = 0, winRun = 0;
  for (const t of closed.filter(t => t.closed >= today)) {
    if (t.money < 0) { losses++; lossRun++; winRun = 0; } else if (t.money > 0) { winRun++; lossRun = 0; }
  }
  const lost = (of: typeof closed) => { const at = of.findLast(t => t.money < 0)?.closed; return at === undefined ? null : at * 1000; };
  return {
    ...starts,
    trades_day: entries.size, trades_day_symbol: [...entries.values()].filter(d => d.symbol === symbol).length,
    losses_day: losses, loss_streak: lossRun, win_streak: winRun,
    last_loss_ms: lost(closed), last_loss_symbol_ms: lost(closed.filter(t => t.symbol === symbol)),
  };
}
