/**
 * The member's markets on the chart's market drop-down, as the phone keeps them
 * (android data/MyMarkets.kt): today's list (the defaults), plus markets added
 * from everything the account offers, minus the ones removed. Kept per MT5
 * account in this browser, as edits on top of the defaults.
 */
export interface MarketEdits { added: string[]; removed: string[] }

export const NO_EDITS: MarketEdits = {added: [], removed: []};

/** "login@server", or "none" before an account answers. */
export function marketAccountKey(login: number | undefined, server: string | undefined): string {
  return !login || login <= 0 ? 'none' : `${login}@${(server ?? '').trim()}`;
}

/** The defaults not removed, in their order, then the added ones. */
export function marketList(defaults: readonly string[], edits: MarketEdits): string[] {
  const removed = new Set(edits.removed);
  return [...new Set([...defaults, ...edits.added].filter(s => !removed.has(s)))];
}

export function addMarket(edits: MarketEdits, defaults: readonly string[], symbol: string): MarketEdits {
  return {
    added: defaults.includes(symbol) || edits.added.includes(symbol) ? edits.added : [...edits.added, symbol],
    removed: edits.removed.filter(s => s !== symbol),
  };
}

export function removeMarket(edits: MarketEdits, defaults: readonly string[], symbol: string): MarketEdits {
  const removed = edits.removed.filter(s => s !== symbol);
  return {added: edits.added.filter(s => s !== symbol), removed: defaults.includes(symbol) ? [...removed, symbol].sort() : removed};
}

/** Markets from `all` not on `shown` matching `query`; names starting with it first. */
export function searchMarkets(all: readonly string[], shown: readonly string[], query: string, limit = 60): string[] {
  const q = query.trim().toUpperCase();
  const candidates = [...new Set(all)].filter(s => !shown.includes(s)).sort();
  if (!q) return candidates.slice(0, limit);
  const matching = candidates.filter(s => s.toUpperCase().includes(q));
  return [...matching.filter(s => s.toUpperCase().startsWith(q)), ...matching.filter(s => !s.toUpperCase().startsWith(q))].slice(0, limit);
}

interface StrategyLike { name?: unknown; enabled?: unknown; symbols?: unknown }

/** Why `symbol` stays on the list, in plain words, or null when it may go. */
export function whyKeepMarket(symbol: string, list: readonly string[], positions: readonly {symbol: string}[], orders: readonly {symbol: string}[],
  settings: {symbols?: unknown; strategies?: unknown} | null): string | null {
  const same = (s: unknown) => typeof s === 'string' && s.toUpperCase() === symbol.toUpperCase();
  if (list.length <= 1 && list.includes(symbol)) return 'Keep at least one market on your list.';
  if (positions.some(p => same(p.symbol))) return `${symbol} has an open trade. Close it first, then remove the market.`;
  if (orders.some(o => same(o.symbol))) return `${symbol} has a pending order. Cancel it first, then remove the market.`;
  const account = Array.isArray(settings?.symbols) ? settings.symbols : [];
  const strategies = Array.isArray(settings?.strategies) ? settings.strategies as StrategyLike[] : [];
  const on = strategies.find(st => st.enabled === true
    && ((Array.isArray(st.symbols) && st.symbols.length > 0) ? st.symbols : account).some(same));
  if (on) return `Your strategy ${typeof on.name === 'string' ? on.name : ''} is on for ${symbol}. Turn it off first, then remove the market.`;
  return null;
}

const KEY = 'gd.chart.markets.v1.';
function storage(): Storage | null {
  try { return typeof window === 'undefined' ? null : window.localStorage; } catch { return null; }
}
const names = (v: unknown): string[] => Array.isArray(v) ? [...new Set(v.filter((s): s is string => typeof s === 'string' && s.trim() !== ''))] : [];

export function loadMarketEdits(account: string): MarketEdits {
  try {
    const raw = JSON.parse(storage()?.getItem(KEY + account) ?? 'null') as {added?: unknown; removed?: unknown} | null;
    return raw ? {added: names(raw.added), removed: names(raw.removed)} : NO_EDITS;
  } catch { return NO_EDITS; }
}

export function saveMarketEdits(account: string, edits: MarketEdits): void {
  try { storage()?.setItem(KEY + account, JSON.stringify(edits)); } catch { /* private mode: kept for this visit only */ }
}
