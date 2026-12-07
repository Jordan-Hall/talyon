import type React from "react";
import { useMemo } from "react";
import type { ClosedTradeInput } from "./journal-analytics";

const MINUS = "\u2212";

export interface HeatmapQuote {
  symbol: string;
  label: string;
  category: string;
  price: number;
  changePct: number;
  spreadPips: number;
}

export interface CurrencyStrengthRow {
  currency: string;
  score: number; // average % move across pairs involving this currency
  pairs: number;
}

const KNOWN_CURRENCIES = ["XAU", "XAG", "BTC", "USD", "EUR", "GBP", "JPY", "AUD", "CAD", "CHF", "NZD"];

/** Derive relative currency strength from live quote % changes across FX & metals pairs. */
export function computeCurrencyStrength(quotes: readonly HeatmapQuote[]): CurrencyStrengthRow[] {
  const acc = new Map<string, { sum: number; count: number }>();
  const add = (ccy: string, val: number) => {
    const cur = acc.get(ccy) ?? { sum: 0, count: 0 };
    cur.sum += val;
    cur.count += 1;
    acc.set(ccy, cur);
  };
  for (const q of quotes) {
    const clean = q.symbol.toUpperCase().replace(/[^A-Z]/g, "");
    if (clean.length < 6) continue;
    const base = clean.slice(0, 3);
    const term = clean.slice(3, 6);
    if (KNOWN_CURRENCIES.includes(base) && KNOWN_CURRENCIES.includes(term)) {
      add(base, q.changePct);
      add(term, -q.changePct);
    }
  }
  return Array.from(acc.entries())
    .map(([currency, { sum, count }]) => ({ currency, score: sum / count, pairs: count }))
    .sort((a, b) => b.score - a.score);
}

/**
 * Market Tile Heatmap + Currency Strength Meter (calm cool-ink design, true minus, arrow + sign).
 */
export function MarketHeatmap({
  quotes,
  onSelectSymbol,
}: {
  quotes: readonly HeatmapQuote[];
  onSelectSymbol?: (symbol: string) => void;
}) {
  const maxAbs = useMemo(() => Math.max(0.25, ...quotes.map((q) => Math.abs(q.changePct))), [quotes]);
  const strength = useMemo(() => computeCurrencyStrength(quotes), [quotes]);

  if (quotes.length === 0) return null;

  return (
    <div style={{ display: "grid", gap: 14 }}>
      <section style={cardStyle}>
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline" }}>
          <div>
            <div style={{ fontWeight: 600, fontSize: 14 }}>Market heatmap</div>
            <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
              Live session change across your watched markets (tap a tile to open chart)
            </div>
          </div>
          <span style={{ fontSize: 11, color: "var(--gd-muted, #8a97a8)" }}>{quotes.length} markets</span>
        </div>

        <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(128px, 1fr))", gap: 6 }}>
          {quotes.map((q) => {
            const pos = q.changePct > 1e-4;
            const neg = q.changePct < -1e-4;
            const intensity = 0.12 + 0.34 * Math.min(1, Math.abs(q.changePct) / maxAbs);
            const bg = pos
              ? `rgba(63,191,127,${intensity.toFixed(2)})`
              : neg
                ? `rgba(224,82,79,${intensity.toFixed(2)})`
                : "var(--gd-surface-raised, #1a222c)";
            const color = pos ? "var(--gd-up, #3fbf7f)" : neg ? "var(--gd-down, #e0524f)" : "inherit";
            return (
              <button
                key={q.symbol}
                type="button"
                onClick={() => onSelectSymbol?.(q.symbol)}
                style={{
                  borderRadius: 10,
                  padding: "10px 10px",
                  border: "1px solid var(--gd-line, #22303d)",
                  background: bg,
                  color: "inherit",
                  textAlign: "left",
                  cursor: onSelectSymbol ? "pointer" : "default",
                  display: "grid",
                  gap: 4,
                  fontVariantNumeric: "tabular-nums",
                }}
              >
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 4 }}>
                  <strong style={{ fontSize: 13 }}>{q.symbol}</strong>
                  <span style={{ fontSize: 10, color: "var(--gd-muted, #8a97a8)" }}>{q.spreadPips.toFixed(1)}p</span>
                </div>
                <div style={{ fontSize: 13, fontWeight: 700, color }}>
                  {pos ? `▲ +${q.changePct.toFixed(2)}%` : neg ? `▼ ${MINUS}${Math.abs(q.changePct).toFixed(2)}%` : "0.00%"}
                </div>
                <div style={{ fontSize: 11, color: "var(--gd-muted, #8a97a8)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {q.label}
                </div>
              </button>
            );
          })}
        </div>
      </section>

      {strength.length >= 2 && (
        <section style={cardStyle}>
          <div>
            <div style={{ fontWeight: 600, fontSize: 14 }}>Currency &amp; asset strength</div>
            <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
              Relative session momentum derived from your live FX and metals pairs
            </div>
          </div>
          <div style={{ display: "grid", gap: 6 }}>
            {(() => {
              const peak = Math.max(0.1, ...strength.map((s) => Math.abs(s.score)));
              return strength.map((s) => {
                const pos = s.score >= 0;
                const color = pos ? "var(--gd-up, #3fbf7f)" : "var(--gd-down, #e0524f)";
                const pct = Math.max(4, Math.min(100, (Math.abs(s.score) / peak) * 100));
                return (
                  <div key={s.currency} style={{ display: "grid", gridTemplateColumns: "48px 1fr 74px", alignItems: "center", gap: 8, fontSize: 12, fontVariantNumeric: "tabular-nums" }}>
                    <strong>{s.currency}</strong>
                    <div style={{ height: 8, borderRadius: 4, background: "rgba(255,255,255,0.06)", overflow: "hidden" }}>
                      <div style={{ width: `${pct}%`, height: "100%", background: color }} />
                    </div>
                    <span style={{ textAlign: "right", fontWeight: 600, color }}>
                      {s.score > 1e-4 ? `▲ +${s.score.toFixed(2)}%` : s.score < -1e-4 ? `▼ ${MINUS}${Math.abs(s.score).toFixed(2)}%` : "0.00%"}
                    </span>
                  </div>
                );
              });
            })()}
          </div>
        </section>
      )}
    </div>
  );
}

/**
 * 2D Day-of-Week × 3-Hour UTC Block P&L Heatmap for Journal Analytics
 * (reveals exact winning vs bleeding trading hours at a glance).
 */
export function SessionHourHeatmap({
  rows,
  currency = "USD",
  scopeLabel,
}: {
  rows: readonly ClosedTradeInput[];
  currency?: string;
  scopeLabel?: string | undefined;
}) {
  const days = [
    { dow: 1, label: "Mon" },
    { dow: 2, label: "Tue" },
    { dow: 3, label: "Wed" },
    { dow: 4, label: "Thu" },
    { dow: 5, label: "Fri" },
  ];
  const blocks = [0, 3, 6, 9, 12, 15, 18, 21]; // 3-hour UTC buckets

  const { grid, maxAbs } = useMemo(() => {
    const map = new Map<string, { net: number; count: number }>();
    let peak = 1;
    for (const r of rows) {
      const dt = new Date(r.openMs > 0 ? r.openMs : r.closeMs);
      const dow = dt.getUTCDay();
      const blk = Math.floor(dt.getUTCHours() / 3) * 3;
      const key = `${dow}|${blk}`;
      const cur = map.get(key) ?? { net: 0, count: 0 };
      cur.net += r.net;
      cur.count += 1;
      map.set(key, cur);
      if (Math.abs(cur.net) > peak) peak = Math.abs(cur.net);
    }
    return { grid: map, maxAbs: peak };
  }, [rows]);

  if (rows.length === 0) return null;
  const sym = currency === "USD" ? "$" : currency === "GBP" ? "£" : currency === "EUR" ? "€" : "";

  return (
    <section style={cardStyle}>
      <div>
        <div style={{ fontWeight: 600, fontSize: 14 }}>Hour-of-day heatmap (UTC)</div>
        <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
          {scopeLabel
            ? `${scopeLabel} · net result across weekday and 3-hour UTC entry windows`
            : "Net result across weekday and 3-hour UTC entry windows"}
        </div>
      </div>
      <div style={{ display: "grid", gridTemplateColumns: `42px repeat(${blocks.length}, minmax(0, 1fr))`, gap: 4, fontSize: 10, fontVariantNumeric: "tabular-nums" }}>
        <div />
        {blocks.map((h) => (
          <div key={h} style={{ textAlign: "center", color: "var(--gd-muted, #8a97a8)" }}>{String(h).padStart(2, "0")}h</div>
        ))}
        {days.map((d) => (
          <>
            <div key={`d-${d.dow}`} style={{ alignSelf: "center", fontWeight: 600, color: "var(--gd-muted, #8a97a8)" }}>{d.label}</div>
            {blocks.map((h) => {
              const cell = grid.get(`${d.dow}|${h}`);
              const alpha = cell ? 0.14 + 0.36 * (Math.abs(cell.net) / maxAbs) : 0;
              const bg = !cell
                ? "rgba(255,255,255,0.03)"
                : cell.net > 1e-6
                  ? `rgba(63,191,127,${alpha.toFixed(2)})`
                  : cell.net < -1e-6
                    ? `rgba(224,82,79,${alpha.toFixed(2)})`
                    : "rgba(255,255,255,0.07)";
              const txt = cell
                ? `${cell.net >= 0 ? "+" : MINUS}${sym}${Math.abs(cell.net) >= 100 ? Math.abs(cell.net).toFixed(0) : Math.abs(cell.net).toFixed(1)}`
                : "";
              return (
                <div
                  key={`${d.dow}-${h}`}
                  title={cell ? `${d.label} ${String(h).padStart(2, "0")}:00–${String(h + 3).padStart(2, "0")}:00 UTC · ${cell.count} trades · ${txt}` : "No trades"}
                  style={{
                    minHeight: 30,
                    borderRadius: 6,
                    background: bg,
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "center",
                    fontWeight: 600,
                    color: !cell ? "transparent" : cell.net >= 0 ? "var(--gd-up, #3fbf7f)" : "var(--gd-down, #e0524f)",
                  }}
                >
                  {txt}
                </div>
              );
            })}
          </>
        ))}
      </div>
    </section>
  );
}

const cardStyle: React.CSSProperties = {
  background: "var(--gd-panel, #121820)",
  border: "1px solid var(--gd-line, #22303d)",
  borderRadius: 14,
  padding: 14,
  display: "grid",
  gap: 10,
};
