import {useState} from 'react';
import {searchMarkets, whyKeepMarket} from './my-markets';

/**
 * "Your markets" beside the chart's market drop-down: search everything the
 * account offers and add a market, or remove one, asking first as a strategy's
 * delete does. A market with an open trade, a pending order or a strategy that
 * is on stays, and says why.
 */
export function MyMarketsPanel({list, all, positions, orders, readSettings, onAdd, onRemove}: {
  list: readonly string[];
  all: readonly string[];
  positions: readonly {symbol: string}[];
  orders: readonly {symbol: string}[];
  /** The engine's settings, read when a market is about to go: a strategy that is on keeps it. */
  readSettings: () => Promise<{symbols?: unknown; strategies?: unknown} | null>;
  onAdd: (symbol: string) => void;
  onRemove: (symbol: string) => void;
}) {
  const [query, setQuery] = useState('');
  const [asking, setAsking] = useState<string | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const found = searchMarkets(all, list, query, 30);
  async function ask(symbol: string) {
    setRefused(null);
    const settings = await readSettings().catch(() => null);
    const why = settings ? whyKeepMarket(symbol, list, positions, orders, settings)
      : 'Your strategies could not be checked just now. Try again in a moment.';
    if (why) { setAsking(null); setRefused(why); } else setAsking(symbol);
  }
  return (
    <details className="chart-settings">
      <summary>Your markets</summary>
      {refused && <p role="alert">{refused}</p>}
      <ul aria-label="Your markets" className="trading-muted">
        {list.map(symbol => (
          <li key={symbol}>
            {symbol}{' '}
            {asking === symbol ? (
              <span role="group" aria-label={`Remove ${symbol}?`}>
                Remove {symbol} from your drop-down? Nothing is traded or closed.{' '}
                <button type="button" onClick={() => { setAsking(null); onRemove(symbol); }}>Remove market</button>{' '}
                <button type="button" onClick={() => setAsking(null)}>Keep it</button>
              </span>
            ) : (
              <button type="button" aria-label={`Remove ${symbol}`} onClick={() => void ask(symbol)}>Remove</button>
            )}
          </li>
        ))}
      </ul>
      <label>
        Add a market{' '}
        <input type="search" value={query} placeholder="Search, e.g. EURUSD" onChange={e => setQuery(e.target.value)} />
      </label>
      {query.trim() !== '' && found.length === 0 && <p className="trading-muted">No market called "{query.trim()}" at your broker.</p>}
      <ul aria-label="Markets to add">
        {found.map(symbol => (
          <li key={symbol}>
            {symbol} <button type="button" aria-label={`Add ${symbol}`} onClick={() => { onAdd(symbol); setQuery(''); }}>Add</button>
          </li>
        ))}
      </ul>
      <p className="trading-muted">Prices for a market start when you open it on the chart. Adding one never makes a strategy trade it.</p>
    </details>
  );
}
