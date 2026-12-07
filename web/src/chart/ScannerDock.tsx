// Dockable Live Multi-Market Confluence Scanner (Phase 5 — mirrors Rust `gd-scanner`).
// Scans symbols in parallel for SuperTrend, EMA21/50 alignment, RSI(14), BB/KC Squeeze,
// and composite confluence score (-100..+100), jumping the chart in 1 click. Zero inline styles.

import { useCallback, useEffect, useState } from "react";
import { cleanBars, type BarSource, type Timeframe } from "./bars";
import { scanBars, type ScanCell } from "./scanner-calc";

interface ScannerDockProps {
  source: BarSource;
  symbols: string[];
  timeframe: Timeframe;
  activeSymbol: string;
  onSelectSymbol: (sym: string) => void;
  onClose?: () => void;
}

export function ScannerDock({
  source,
  symbols,
  timeframe,
  activeSymbol,
  onSelectSymbol,
  onClose,
}: ScannerDockProps) {
  const [cells, setCells] = useState<ScanCell[]>([]);
  const [loading, setLoading] = useState(true);
  const [onlySqueeze, setOnlySqueeze] = useState(false);

  const scanAll = useCallback(async () => {
    setLoading(true);
    const list = symbols.slice(0, 12);
    const results = await Promise.all(
      list.map(async (sym) => {
        try {
          const bars = cleanBars(await source.bars(sym, timeframe, 80));
          return scanBars(sym, timeframe, bars);
        } catch {
          return null;
        }
      }),
    );
    const valid = results.filter((c): c is ScanCell => c !== null);
    valid.sort((a, b) => Math.abs(b.score) - Math.abs(a.score) || a.symbol.localeCompare(b.symbol));
    setCells(valid);
    setLoading(false);
  }, [source, symbols, timeframe]);

  useEffect(() => {
    void scanAll();
    const timer = window.setInterval(() => void scanAll(), 30_000);
    return () => window.clearInterval(timer);
  }, [scanAll]);

  const visible = onlySqueeze ? cells.filter((c) => c.squeezeOn) : cells;

  return (
    <aside className="uc-scanner-dock" aria-label="Live market confluence scanner">
      <div className="uc-dom-head">
        <div>
          <strong>Confluence Scanner · {timeframe}</strong>
        </div>
        <div className="uc-btn-group">
          <button
            type="button"
            className={`uc-btn${onlySqueeze ? " is-active" : ""}`}
            onClick={() => setOnlySqueeze((v) => !v)}
          >
            Squeeze
          </button>
          <button type="button" className="uc-btn" onClick={() => void scanAll()} disabled={loading}>
            {loading ? "…" : "↻"}
          </button>
          {onClose && (
            <button type="button" className="uc-btn" onClick={onClose} aria-label="Close scanner">
              ✕
            </button>
          )}
        </div>
      </div>

      {loading && cells.length === 0 ? (
        <div className="uc-palette-empty">Scanning {Math.min(12, symbols.length)} markets…</div>
      ) : visible.length === 0 ? (
        <div className="uc-palette-empty">
          {onlySqueeze ? "No markets currently in BB/KC squeeze." : "No scanner data yet."}
        </div>
      ) : (
        <div className="uc-scanner-list">
          {visible.map((c) => (
            <button
              key={c.symbol}
              type="button"
              className={`uc-scanner-row${c.symbol === activeSymbol ? " is-active" : ""}`}
              onClick={() => onSelectSymbol(c.symbol)}
            >
              <div className="uc-scanner-main">
                <strong>{c.symbol}</strong>
                <span className="uc-scanner-meta">{c.summary}</span>
              </div>
              <div className="uc-scanner-right">
                <span className={`uc-score-pill is-${c.bias}`}>
                  {c.score > 0 ? `+${c.score}` : c.score}
                </span>
                <span className="uc-scanner-px">{c.price.toFixed(c.price >= 1000 ? 2 : 4)}</span>
              </div>
            </button>
          ))}
        </div>
      )}
    </aside>
  );
}
