import { useEffect, useMemo, useRef, useState } from "react";

import { subscribePublicTicks } from "../api/paper";
import { jsonDecoder } from "../api/trading";
import { Link, navigate } from "../app/router";
import { MarketHeatmap, type HeatmapQuote } from "../trading/MarketHeatmap";
import { Page } from "../ui/ui";
import { useDesk, useDeskLive } from "../trading/desk";
import { DEFAULT_MARKETS } from "../trading/markets";

export type MarketCategory = "All" | "Open" | "Metals" | "Forex" | "Indices" | "Crypto" | "Energy" | "Other";

interface QuoteRow {
  symbol: string;
  bid: number;
  ask: number;
  digits: number;
  pipSize: number;
  openPositions: number;
  openPnl: number;
  pendingOrders: number;
}

const CURRENCIES: Record<string, string> = {
  USD: "US Dollar", EUR: "Euro", GBP: "British Pound", JPY: "Japanese Yen",
  CHF: "Swiss Franc", AUD: "Australian Dollar", NZD: "New Zealand Dollar",
  CAD: "Canadian Dollar", XAU: "Gold", XAG: "Silver",
};

const CRYPTO: Record<string, string> = {
  BTC: "Bitcoin", ETH: "Ethereum", SOL: "Solana", XRP: "XRP", LTC: "Litecoin",
};

const INDICES: Array<[string, string]> = [
  ["NAS100", "Nasdaq 100 Index"], ["USTEC", "Nasdaq 100 Index"], ["US100", "Nasdaq 100 Index"],
  ["US30", "Dow Jones 30 Index"], ["SPX500", "S&P 500 Index"], ["US500", "S&P 500 Index"],
  ["GER40", "DAX 40 Index"], ["UK100", "FTSE 100 Index"], ["DXY", "US Dollar Index"], ["USDX", "US Dollar Index"],
];

const ENERGY: Array<[string, string]> = [
  ["USOIL", "WTI Crude Oil"], ["WTI", "WTI Crude Oil"], ["XTI", "WTI Crude Oil"],
  ["UKOIL", "Brent Crude Oil"], ["BRENT", "Brent Crude Oil"], ["XBR", "Brent Crude Oil"], ["NGAS", "Natural Gas"],
];

export function rootSymbol(symbol: string): string {
  const raw = symbol.trim().split(".")[0]?.split("_")[0]?.split("-")[0]?.replace(/[+#]+$/, "") ?? "";
  if (raw.length === 7 && /[a-z]/.test(raw[6] ?? "") && /^[A-Z]{6}$/.test(raw.slice(0, 6))) {
    return raw.slice(0, 6);
  }
  return raw.toUpperCase();
}

export function classifySymbol(symbol: string): MarketCategory {
  const r = rootSymbol(symbol);
  if (/^(XAU|XAG|XPT|XPD|GOLD|SILVER)/.test(r)) return "Metals";
  if (ENERGY.some(([k]) => r === k || (k.length >= 3 && r.startsWith(k)))) return "Energy";
  if (Object.keys(CRYPTO).some((c) => r === c || r.startsWith(`${c}USD`) || r.startsWith(`${c}EUR`))) return "Crypto";
  if (INDICES.some(([k]) => r === k || r.startsWith(k))) return "Indices";
  if (r.length >= 6 && CURRENCIES[r.slice(0, 3)] && CURRENCIES[r.slice(3, 6)]) return "Forex";
  return "Other";
}

export function describeSymbol(symbol: string): string {
  const r = rootSymbol(symbol);
  if (r.startsWith("GOLD")) return "Gold vs US Dollar";
  if (r.startsWith("SILVER")) return "Silver vs US Dollar";
  for (const [k, desc] of ENERGY) if (r === k || (k.length >= 3 && r.startsWith(k))) return desc;
  for (const [k, desc] of INDICES) if (r === k || r.startsWith(k)) return desc;
  for (const [c, name] of Object.entries(CRYPTO)) {
    if (r === c || r.startsWith(`${c}USD`)) return `${name} vs US Dollar`;
  }
  if (r.length >= 6) {
    const b = CURRENCIES[r.slice(0, 3)];
    const q = CURRENCIES[r.slice(3, 6)];
    if (b && q) return `${b} vs ${q}`;
  }
  return classifySymbol(symbol);
}

function splitPrice(price: number, digits: number): { prefix: string; big: string; pipette: string } {
  if (!Number.isFinite(price) || price <= 0) return { prefix: "", big: "—", pipette: "" };
  const s = price.toFixed(Math.max(0, Math.min(8, digits)));
  if (digits === 5 || digits === 3) {
    return { prefix: s.slice(0, -3), big: s.slice(-3, -1), pipette: s.slice(-1) };
  }
  if (digits >= 2) {
    return { prefix: s.slice(0, -2), big: s.slice(-2), pipette: "" };
  }
  return { prefix: "", big: s, pipette: "" };
}

const STORAGE_KEY = "gd.web.watchlist.v1";

function loadWatchlist(): string[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return [...DEFAULT_MARKETS];
    const parsed = JSON.parse(raw) as unknown;
    if (Array.isArray(parsed) && parsed.length > 0) return parsed.map(String);
  } catch {
    // ignore storage failures
  }
  return [...DEFAULT_MARKETS];
}

export function MarketsPage() {
  const { trading, link } = useDesk();
  const { state } = useDeskLive();
  const [free, setFree] = useState<Record<string, { bid: number; ask: number }>>({});
  const [watchlist, setWatchlist] = useState<string[]>(() => loadWatchlist());
  const [sparklines, setSparklines] = useState<Record<string, number[]>>({});
  const [category, setCategory] = useState<MarketCategory>("All");
  const [sortBy, setSortBy] = useState<"watchlist" | "open" | "spread" | "az">("watchlist");
  const [viewMode, setViewMode] = useState<"list" | "heatmap">("list");
  const [query, setQuery] = useState("");
  const [catalogOpen, setCatalogOpen] = useState(false);
  const [catalogQuery, setCatalogQuery] = useState("");

  useEffect(() => {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(watchlist));
    } catch {
      // ignore
    }
  }, [watchlist]);

  // The hub's own prices, for anyone with no broker connected and markets a broker does not send.
  useEffect(() => {
    const keep = (list: { symbol: string; bid: number; ask: number }[]) =>
      setFree((old) => ({ ...old, ...Object.fromEntries(list.filter((q) => q.bid > 0 && q.ask > 0).map((q) => [q.symbol.toUpperCase(), { bid: q.bid, ask: q.ask }])) }));
    return subscribePublicTicks({ onSnapshot: keep, onTick: (t) => keep([t]) });
  }, []);
  // A broker sends prices only for the markets asked for.
  const asked = watchlist.join();
  useEffect(() => {
    if (link.state !== "on") return;
    const ask = () => void trading.core("/watch", jsonDecoder, "POST", { symbols: asked.split(",") }).catch(() => undefined);
    ask();
    // The engine forgets a watched market after a minute and a half.
    const again = window.setInterval(ask, 60_000);
    return () => window.clearInterval(again);
  }, [trading, link.state, asked]);

  const brokerSymbols = useMemo(() => Object.keys(state?.specs ?? {}).sort(), [state?.specs]);
  const traded = [...new Set([...(state?.positions ?? []), ...(state?.orders ?? [])].map((t) => t.symbol).filter(Boolean))].sort().join();
  useEffect(() => {
    if (traded) setWatchlist((prev) => {
      const missing = traded.split(",").filter((s) => !prev.some((p) => p.toLowerCase() === s.toLowerCase()));
      return missing.length === 0 ? prev : [...prev, ...missing];
    });
  }, [traded]);
  const quotes = useMemo(() => Object.fromEntries(watchlist.map((sym): [string, QuoteRow] => {
    const same = (t: { symbol: string }) => t.symbol.toLowerCase() === sym.toLowerCase();
    const q = state?.quotes[sym] ?? free[sym.toUpperCase()], open = state?.positions.filter(same) ?? [];
    const digits = state?.specs[sym]?.digits ?? (classifySymbol(sym) === "Forex" ? (sym.includes("JPY") ? 3 : 5) : 2);
    return [sym, {
      symbol: sym, bid: q?.bid ?? 0, ask: q?.ask ?? 0, digits,
      pipSize: digits === 5 ? 0.0001 : digits === 3 ? 0.01 : digits === 2 ? 0.1 : Math.pow(10, -digits),
      openPositions: open.length, openPnl: open.reduce((sum, p) => sum + p.profit, 0), pendingOrders: state?.orders.filter(same).length ?? 0,
    }];
  })), [watchlist, state, free]);
  const latest = useRef(quotes);
  latest.current = quotes;
  // One point every few seconds, so the line shows a move and not every tick.
  useEffect(() => {
    const timer = window.setInterval(() => setSparklines((prev) => {
      const next = { ...prev };
      for (const [sym, row] of Object.entries(latest.current)) {
        const line = next[sym] ?? [];
        if (row.bid > 0 && line.at(-1) !== row.bid) next[sym] = [...line.slice(-27), row.bid];
      }
      return next;
    }), 3000);
    return () => window.clearInterval(timer);
  }, []);

  const rows = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = watchlist
      .filter((sym) => {
        const row = quotes[sym];
        if (category === "Open" && !row?.openPositions && !row?.pendingOrders) return false;
        if (category !== "All" && category !== "Open" && classifySymbol(sym) !== category) return false;
        if (!q) return true;
        return sym.toLowerCase().includes(q) || describeSymbol(sym).toLowerCase().includes(q);
      })
      .map((sym) => quotes[sym] ?? {
        symbol: sym,
        bid: 0,
        ask: 0,
        digits: classifySymbol(sym) === "Forex" ? (sym.includes("JPY") ? 3 : 5) : 2,
        pipSize: classifySymbol(sym) === "Forex" ? (sym.includes("JPY") ? 0.01 : 0.0001) : 0.1,
        openPositions: 0,
        openPnl: 0,
        pendingOrders: 0,
      });
    if (sortBy === "open") return [...list].sort((a, b) => (b.openPositions + b.pendingOrders) - (a.openPositions + a.pendingOrders));
    if (sortBy === "az") return [...list].sort((a, b) => a.symbol.localeCompare(b.symbol));
    if (sortBy === "spread") {
      const sp = (r: QuoteRow) => (r.bid > 0 && r.ask >= r.bid ? (r.ask - r.bid) / r.pipSize : Number.POSITIVE_INFINITY);
      return [...list].sort((a, b) => sp(a) - sp(b));
    }
    return list;
  }, [watchlist, quotes, category, query, sortBy]);

  const catalogMatches = useMemo(() => {
    const pool = brokerSymbols.length > 0
      ? brokerSymbols
      : ["XAUUSD", "XAGUSD", "EURUSD", "GBPUSD", "USDJPY", "GBPJPY", "AUDUSD", "USDCAD", "USDCHF", "EURJPY", "NAS100", "US30", "SPX500", "GER40", "UK100", "BTCUSD", "ETHUSD", "USOIL", "UKOIL"];
    const q = catalogQuery.trim().toLowerCase();
    return pool.filter((s) => !q || s.toLowerCase().includes(q) || describeSymbol(s).toLowerCase().includes(q) || classifySymbol(s).toLowerCase().includes(q)).slice(0, 80);
  }, [brokerSymbols, catalogQuery]);

  function toggleSymbol(sym: string) {
    setWatchlist((prev) =>
      prev.includes(sym) ? (prev.length > 1 ? prev.filter((x) => x !== sym) : prev) : [...prev, sym],
    );
  }

  const cats: MarketCategory[] = ["All", "Open", "Metals", "Forex", "Indices", "Crypto", "Energy"];

  return (
    <Page title="Markets">
      <div className="mk">
        <p className="muted small">
          {state && !state.server.startsWith("Paper") ? `Prices from ${state.server}.` : "Live market prices. Your broker's own may differ a little."} Markets you trade are added for you.
        </p>
        <div className="mk-bar">
          <input type="search" aria-label="Filter your markets" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Filter your markets" />
          <button type="button" className="primary" aria-expanded={catalogOpen} onClick={() => setCatalogOpen((v) => !v)}>{catalogOpen ? "Done adding" : "+ Add a market"}</button>
        </div>
        <div className="mk-bar is-split">
          <div className="quick" role="group" aria-label="Kind of market">
            {cats.map((c) => <button key={c} type="button" aria-pressed={category === c} onClick={() => setCategory(c)}>{c}</button>)}
          </div>
          <div className="mk-bar">
            <div className="quick" role="group" aria-label="View">
              <button type="button" aria-pressed={viewMode === "list"} onClick={() => setViewMode("list")}>List</button>
              <button type="button" aria-pressed={viewMode === "heatmap"} onClick={() => setViewMode("heatmap")}>Heatmap</button>
            </div>
            <select aria-label="Sort pairs" value={sortBy} onChange={(e) => setSortBy(e.target.value as "watchlist" | "open" | "spread" | "az")}>
              <option value="watchlist">Your order</option>
              <option value="open">Open trades first</option>
              <option value="spread">Tightest spread</option>
              <option value="az">A to Z</option>
            </select>
          </div>
        </div>

        {catalogOpen && (
          <section className="card mk-catalog" aria-label="Add a market">
            <input type="search" aria-label="Search every market" value={catalogQuery} onChange={(e) => setCatalogQuery(e.target.value)} placeholder="Search every market, such as EURUSD, NAS100 or oil" />
            <div className="mk-catalog-list">
              {catalogMatches.map((sym) => {
                const added = watchlist.includes(sym);
                return (
                  <button key={sym} type="button" aria-pressed={added} onClick={() => toggleSymbol(sym)}>
                    <span><strong>{sym}</strong><span className="muted small">{describeSymbol(sym)}</span></span>
                    <span>{added ? "✓ Added" : "+ Add"}</span>
                  </button>
                );
              })}
            </div>
          </section>
        )}

        {viewMode === "heatmap" && (
          <MarketHeatmap
            quotes={rows.map<HeatmapQuote>((r) => {
              const pts = sparklines[r.symbol] ?? [];
              const first = pts[0] ?? r.bid;
              const last = pts[pts.length - 1] ?? r.bid;
              const changePct = first > 0 ? ((last - first) / first) * 100 : 0;
              const spreadPips = r.bid > 0 && r.ask >= r.bid ? (r.ask - r.bid) / r.pipSize : 0;
              return {
                symbol: r.symbol,
                label: describeSymbol(r.symbol),
                category: classifySymbol(r.symbol),
                price: r.bid,
                changePct,
                spreadPips,
              };
            })}
            onSelectSymbol={(sym) => navigate(`/chart?symbol=${encodeURIComponent(sym)}`)}
          />
        )}

        {viewMode === "list" && <div className="mk-list">
          {rows.map((r) => {
            const bidParts = splitPrice(r.bid, r.digits);
            const askParts = splitPrice(r.ask, r.digits);
            const spread = r.bid > 0 && r.ask >= r.bid ? ((r.ask - r.bid) / r.pipSize).toFixed(1) + "p" : "—";
            const pts = sparklines[r.symbol] ?? [];
            const sparkUp = pts.length >= 2 ? (pts[pts.length - 1] ?? 0) >= (pts[0] ?? 0) : true;
            const sparkPath = (() => {
              if (pts.length < 2) return "";
              const lo = Math.min(...pts);
              const hi = Math.max(...pts);
              const span = hi - lo || 1;
              return pts
                .map((v, i) => {
                  const x = (i / (pts.length - 1)) * 72;
                  const y = 20 - ((v - lo) / span) * 16 - 2;
                  return `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
                })
                .join(" ");
            })();
            return (
              <div key={r.symbol} className="mk-row" data-open={r.openPositions > 0 || undefined}>
                <Link to={`/chart?symbol=${encodeURIComponent(r.symbol)}`} className="mk-name" aria-label={`${r.symbol}, ${describeSymbol(r.symbol)}. Open its chart`}>
                  <strong>{r.symbol}</strong>
                  <span className="muted small">{describeSymbol(r.symbol)}</span>
                  {r.openPositions > 0 && <span className={`small ${r.openPnl >= 0 ? "is-pos" : "is-neg"}`}>{r.openPositions} open, {r.openPnl >= 0 ? "▲ +" : "▼ −"}{Math.abs(r.openPnl).toFixed(2)}</span>}
                </Link>
                <span className="mk-spark">
                  {sparkPath && <svg width={72} height={22} viewBox="0 0 72 22" aria-hidden="true"><path d={sparkPath} fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinecap="round" className={sparkUp ? "is-pos" : "is-neg"} /></svg>}
                </span>
                <span className="mk-spread muted small" title="Spread">{spread}</span>
                {([["Sell", bidParts, "is-sell"], ["Buy", askParts, "is-buy"]] as const).map(([side, p, tone]) => (
                  <span key={side} className={`mk-price ${tone}`}><span className="mk-side">{side}</span><span>{p.prefix}<strong>{p.big}</strong><sup>{p.pipette}</sup></span></span>
                ))}
                <button type="button" className="icon-button" aria-label={`Take ${r.symbol} off your markets`} title="Take it off your markets" onClick={() => toggleSymbol(r.symbol)}>×</button>
              </div>
            );
          })}
        </div>}
      </div>
    </Page>
  );
}
