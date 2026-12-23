// Lightweight synchronized secondary chart pane for Multi-Chart Layouts (2h, 2v, 1+2, 2x2).
// Fetches its own symbol/timeframe bars from Hub (or broker) and renders the exact same UnifiedChart engine.

import { useCallback, useEffect, useState } from "react";
import type { Bar } from "../api/types";
import { cleanBars, type BarSource, type Timeframe } from "./bars";
import { UnifiedChart } from "./UnifiedChart";

interface SecondaryChartPaneProps {
  source: BarSource;
  symbol: string;
  timeframe: Timeframe;
  /** The broker's digits for this symbol, when the page has its spec. */
  digits?: number | undefined;
  symbols: string[];
  dark: boolean;
  syncedTimeSec?: number | null | undefined;
  onCrosshairTimeChange?: ((timeSec: number | null) => void) | undefined;
  replayCutoffTime?: number | null | undefined;
  onSymbolChange: (s: string) => void;
  onTimeframeChange: (tf: Timeframe) => void;
}

export function SecondaryChartPane({
  source,
  symbol,
  timeframe,
  digits,
  symbols,
  dark,
  syncedTimeSec = null,
  onCrosshairTimeChange,
  replayCutoffTime = null,
  onSymbolChange,
  onTimeframeChange,
}: SecondaryChartPaneProps) {
  const [bars, setBars] = useState<Bar[]>([]);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    const load = async () => {
      try {
        const raw = await source.bars(symbol, timeframe, 300);
        if (alive) setBars(cleanBars(raw));
      } catch {
        // Keep last good bars on transient poll hiccup
      } finally {
        if (alive) setLoading(false);
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 15_000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [source, symbol, timeframe]);

  const loadCompare = useCallback((s: string, tf: Timeframe) => source.bars(s, tf, 500).then(cleanBars), [source]);

  return (
    <UnifiedChart
      secondary
      bars={bars}
      symbol={symbol}
      timeframe={timeframe}
      dark={dark}
      digits={digits}
      symbols={symbols}
      loadCompare={loadCompare}
      onSymbolChange={onSymbolChange}
      onTimeframeChange={onTimeframeChange}
      syncedTimeSec={syncedTimeSec}
      onCrosshairTimeChange={onCrosshairTimeChange}
      replayCutoffTime={replayCutoffTime}
      loading={loading && bars.length === 0}
    />
  );
}
