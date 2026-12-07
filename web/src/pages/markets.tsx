import { useEffect, useMemo, useState } from "react";

import { stateDecoder, Trading } from "../api/trading";
import { useApp } from "../app/context";
import { navigate } from "../app/router";
import { MarketHeatmap, type HeatmapQuote } from "../trading/MarketHeatmap";
import { Page } from "../ui/ui";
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
  const { hub } = useApp();
  const trading = useMemo(() => new Trading(hub), [hub]);
  const [watchlist, setWatchlist] = useState<string[]>(() => loadWatchlist());
  const [brokerSymbols, setBrokerSymbols] = useState<string[]>([]);
  const [quotes, setQuotes] = useState<Record<string, QuoteRow>>({});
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

  // Poll live MT5 state from the trading endpoint when active, auto-adding any traded pair.
  useEffect(() => {
    let alive = true;
    async function poll() {
      try {
        const res = await trading.core("/state", stateDecoder);
        if (!alive) return;
        const specs = res.specs;
        const liveQuotes = res.quotes;
        const positions = res.positions;
        const orders = res.orders;

        const allSyms = Object.keys(specs).sort();
        if (allSyms.length > 0) setBrokerSymbols(allSyms);

        // Auto-add any symbol traded on MT5.
        const traded = Array.from(new Set([...positions.map((p) => p.symbol), ...orders.map((o) => o.symbol)])).filter(Boolean);
        if (traded.length > 0) {
          setWatchlist((prev) => {
            const missing = traded.filter((s) => !prev.some((p) => p.toLowerCase() === s.toLowerCase()));
            return missing.length === 0 ? prev : [...prev, ...missing];
          });
        }

        const next: Record<string, QuoteRow> = {};
        const targetSyms = new Set([...watchlist, ...traded, ...Object.keys(liveQuotes)]);
        for (const sym of targetSyms) {
          const q = liveQuotes[sym];
          const sp = specs[sym];
          const symPos = positions.filter((p) => p.symbol.toLowerCase() === sym.toLowerCase());
          const symOrd = orders.filter((o) => o.symbol.toLowerCase() === sym.toLowerCase());
          const digits = sp?.digits ?? (classifySymbol(sym) === "Forex" ? (sym.includes("JPY") ? 3 : 5) : 2);
          const pipSize =
            digits === 5 ? 0.0001 : digits === 3 ? 0.01 : digits === 2 ? 0.1 : Math.pow(10, -digits);
          next[sym] = {
            symbol: sym,
            bid: q?.bid ?? 0,
            ask: q?.ask ?? 0,
            digits,
            pipSize,
            openPositions: symPos.length,
            openPnl: symPos.reduce((acc, p) => acc + (p.profit || 0), 0),
            pendingOrders: symOrd.length,
          };
        }
        setQuotes(next);
        setSparklines((prev) => {
          const updated = { ...prev };
          for (const [sym, row] of Object.entries(next)) {
            if (row.bid > 0) {
              const arr = updated[sym] ?? [];
              if (arr[arr.length - 1] !== row.bid) {
                updated[sym] = [...arr.slice(-27), row.bid];
              }
            }
          }
          return updated;
        });
      } catch {
        // Offline or no active trading session yet — keep watchlist usable.
      }
    }
    void poll();
    const timer = window.setInterval(() => void poll(), 3000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [trading, watchlist]);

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
    <Page title="Quotes & Markets">
      <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 10, alignItems: "center", justifyContent: "space-between" }}>
          <div>
            <p style={{ margin: 0, opacity: 0.78, fontSize: 13 }}>
              Live MT5 quotes · click any pair to chart · pairs you trade on MT5 are added automatically
            </p>
          </div>
          <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter watchlist…"
              style={{
                padding: "8px 12px",
                borderRadius: 10,
                border: "1px solid var(--border, rgba(255,255,255,0.16))",
                background: "var(--surface, rgba(255,255,255,0.04))",
                color: "inherit",
                minWidth: 200,
              }}
            />
            <button
              type="button"
              onClick={() => setCatalogOpen((v) => !v)}
              style={{
                padding: "8px 14px",
                borderRadius: 10,
                border: "none",
                background: "var(--accent, #d4a64a)",
                color: "#0b0f14",
                fontWeight: 600,
                cursor: "pointer",
              }}
            >
              {catalogOpen ? "Close catalog" : "+ Add pair"}
            </button>
          </div>
        </div>

        <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center", justifyContent: "space-between" }}>
          <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
            {cats.map((c) => {
              const active = category === c;
              return (
                <button
                  key={c}
                  type="button"
                  onClick={() => setCategory(c)}
                  style={{
                    padding: "6px 12px",
                    borderRadius: 999,
                    border: `1px solid ${active ? "var(--accent, #d4a64a)" : "rgba(255,255,255,0.14)"}`,
                    background: active ? "rgba(212,166,74,0.18)" : "transparent",
                    color: active ? "var(--accent, #d4a64a)" : "inherit",
                    fontSize: 12,
                    fontWeight: 600,
                    cursor: "pointer",
                  }}
                >
                  {c}
                </button>
              );
            })}
          </div>
          <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
            <button
              type="button"
              aria-pressed={viewMode === "list"}
              onClick={() => setViewMode("list")}
              style={{
                padding: "6px 10px",
                borderRadius: 8,
                border: `1px solid ${viewMode === "list" ? "var(--accent, #d4a64a)" : "rgba(255,255,255,0.16)"}`,
                background: viewMode === "list" ? "rgba(212,166,74,0.16)" : "transparent",
                color: viewMode === "list" ? "var(--accent, #d4a64a)" : "inherit",
                fontSize: 12,
                fontWeight: 600,
                cursor: "pointer",
              }}
            >
              List
            </button>
            <button
              type="button"
              aria-pressed={viewMode === "heatmap"}
              onClick={() => setViewMode("heatmap")}
              style={{
                padding: "6px 10px",
                borderRadius: 8,
                border: `1px solid ${viewMode === "heatmap" ? "var(--accent, #d4a64a)" : "rgba(255,255,255,0.16)"}`,
                background: viewMode === "heatmap" ? "rgba(212,166,74,0.16)" : "transparent",
                color: viewMode === "heatmap" ? "var(--accent, #d4a64a)" : "inherit",
                fontSize: 12,
                fontWeight: 600,
                cursor: "pointer",
              }}
            >
              Heatmap
            </button>
            <select
              aria-label="Sort pairs"
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as "watchlist" | "open" | "spread" | "az")}
              style={{
                padding: "6px 10px",
                borderRadius: 8,
                border: "1px solid rgba(255,255,255,0.16)",
                background: "rgba(255,255,255,0.04)",
                color: "inherit",
                fontSize: 12,
              }}
            >
              <option value="watchlist">Sort: Watchlist</option>
              <option value="open">Sort: Open trades first</option>
              <option value="spread">Sort: Tightest spread</option>
              <option value="az">Sort: A–Z</option>
            </select>
          </div>
        </div>

        {catalogOpen && (
          <div
            style={{
              padding: 14,
              borderRadius: 14,
              border: "1px solid rgba(255,255,255,0.14)",
              background: "rgba(255,255,255,0.03)",
              display: "flex",
              flexDirection: "column",
              gap: 10,
            }}
          >
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <strong>MT5 Broker Symbol Catalog</strong>
              <input
                type="search"
                value={catalogQuery}
                onChange={(e) => setCatalogQuery(e.target.value)}
                placeholder="Search any pair (EURUSD, GBPJPY, NAS100, Oil)…"
                style={{
                  padding: "7px 11px",
                  borderRadius: 8,
                  border: "1px solid rgba(255,255,255,0.16)",
                  background: "rgba(0,0,0,0.25)",
                  color: "inherit",
                  minWidth: 260,
                }}
              />
            </div>
            <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(210px, 1fr))", gap: 8, maxHeight: 260, overflowY: "auto" }}>
              {catalogMatches.map((sym) => {
                const added = watchlist.includes(sym);
                return (
                  <button
                    key={sym}
                    type="button"
                    onClick={() => toggleSymbol(sym)}
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      padding: "9px 11px",
                      borderRadius: 10,
                      border: `1px solid ${added ? "rgba(34,197,94,0.45)" : "rgba(255,255,255,0.12)"}`,
                      background: added ? "rgba(34,197,94,0.10)" : "rgba(255,255,255,0.02)",
                      color: "inherit",
                      cursor: "pointer",
                      textAlign: "left",
                    }}
                  >
                    <div>
                      <div style={{ fontWeight: 600, fontSize: 13 }}>{sym}</div>
                      <div style={{ fontSize: 11, opacity: 0.7 }}>{describeSymbol(sym)}</div>
                    </div>
                    <span style={{ fontSize: 12, fontWeight: 600, color: added ? "#22c55e" : "var(--accent, #d4a64a)" }}>
                      {added ? "✓ Added" : "+ Add"}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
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

        {viewMode === "list" && <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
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
              <div
                key={r.symbol}
                onClick={() => navigate(`/chart?symbol=${encodeURIComponent(r.symbol)}`)}
                style={{
                  display: "grid",
                  gridTemplateColumns: "minmax(170px, 1.4fr) 80px 64px minmax(110px, 0.9fr) minmax(110px, 0.9fr) auto",
                  alignItems: "center",
                  gap: 10,
                  padding: "12px 14px",
                  borderRadius: 14,
                  border: `1px solid ${r.openPositions > 0 ? "rgba(212,166,74,0.45)" : "rgba(255,255,255,0.12)"}`,
                  background: "rgba(255,255,255,0.03)",
                  cursor: "pointer",
                }}
              >
                <div>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <strong style={{ fontSize: 15 }}>{r.symbol}</strong>
                    <span style={{ fontSize: 11, opacity: 0.65 }}>{classifySymbol(r.symbol)}</span>
                    {r.openPositions > 0 && (
                      <span
                        style={{
                          fontSize: 11,
                          padding: "2px 7px",
                          borderRadius: 999,
                          background: r.openPnl >= 0 ? "rgba(34,197,94,0.15)" : "rgba(239,68,68,0.15)",
                          color: r.openPnl >= 0 ? "#22c55e" : "#ef4444",
                          fontVariantNumeric: "tabular-nums",
                        }}
                      >
                        {r.openPositions} open · {r.openPnl >= 0 ? "▲ +" : "▼ −"}
                        {Math.abs(r.openPnl).toFixed(2)}
                      </span>
                    )}
                  </div>
                  <div style={{ fontSize: 12, opacity: 0.7 }}>{describeSymbol(r.symbol)}</div>
                </div>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "center" }}>
                  {sparkPath ? (
                    <svg width={72} height={22} viewBox="0 0 72 22" aria-hidden="true">
                      <path d={sparkPath} fill="none" stroke={sparkUp ? "#22c55e" : "#ef4444"} strokeWidth={1.6} strokeLinecap="round" />
                    </svg>
                  ) : (
                    <span style={{ fontSize: 11, opacity: 0.4 }}>—</span>
                  )}
                </div>
                <div style={{ fontSize: 12, opacity: 0.72, fontVariantNumeric: "tabular-nums", textAlign: "center" }}>
                  {spread}
                </div>
                <div
                  style={{
                    textAlign: "right",
                    padding: "6px 9px",
                    borderRadius: 8,
                    background: "rgba(239,68,68,0.08)",
                    border: "1px solid rgba(239,68,68,0.25)",
                    fontVariantNumeric: "tabular-nums",
                  }}
                >
                  <span style={{ fontSize: 11, opacity: 0.75 }}>{bidParts.prefix}</span>
                  <strong style={{ fontSize: 16 }}>{bidParts.big}</strong>
                  <sup style={{ fontSize: 10 }}>{bidParts.pipette}</sup>
                </div>
                <div
                  style={{
                    textAlign: "right",
                    padding: "6px 9px",
                    borderRadius: 8,
                    background: "rgba(34,197,94,0.08)",
                    border: "1px solid rgba(34,197,94,0.25)",
                    fontVariantNumeric: "tabular-nums",
                  }}
                >
                  <span style={{ fontSize: 11, opacity: 0.75 }}>{askParts.prefix}</span>
                  <strong style={{ fontSize: 16 }}>{askParts.big}</strong>
                  <sup style={{ fontSize: 10 }}>{askParts.pipette}</sup>
                </div>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    toggleSymbol(r.symbol);
                  }}
                  title="Remove from watchlist"
                  style={{
                    padding: "6px 9px",
                    borderRadius: 8,
                    border: "1px solid rgba(255,255,255,0.12)",
                    background: "transparent",
                    color: "inherit",
                    opacity: 0.7,
                    cursor: "pointer",
                  }}
                >
                  ✕
                </button>
              </div>
            );
          })}
        </div>}
      </div>
    </Page>
  );
}
