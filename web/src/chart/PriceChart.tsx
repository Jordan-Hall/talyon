// Native Canvas candle chart powered by KedgeChart (zero external chart licences).

import { useEffect, useRef, useState } from "react";

import { friendlyError } from "../api/http";
import { cleanBars, type BarSource, type Timeframe } from "./bars";
import { createKedgeChart, type KedgeChart } from "./kedge-chart";

interface Props {
  source: BarSource;
  symbol: string;
  timeframe: Timeframe;
  /** Light or dark, so the chart matches the page. */
  dark: boolean;
  /** The broker's digits for this symbol, when the caller has its spec. */
  digits?: number | undefined;
}

type Load = { state: "loading" } | { state: "ready"; count: number } | { state: "failed"; message: string };

const COUNT = 500;

function palette(dark: boolean) {
  return dark
    ? { text: "#c9d1d9", grid: "#21262d", up: "#3fb950", down: "#f85149" }
    : { text: "#24292f", grid: "#eaeef2", up: "#1a7f37", down: "#cf222e" };
}

export function PriceChart({ source, symbol, timeframe, dark, digits }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const chart = useRef<KedgeChart | null>(null);
  const [load, setLoad] = useState<Load>({ state: "loading" });

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const c = createKedgeChart(el, { showOhlcHud: true, showLastPriceLine: true });
    chart.current = c;
    return () => {
      c.remove();
      chart.current = null;
    };
  }, []);

  useEffect(() => {
    const p = palette(dark);
    chart.current?.applyOptions({ textColor: p.text, gridColor: p.grid });
    chart.current?.candles().applyOptions({
      upColor: p.up,
      downColor: p.down,
      wickUpColor: p.up,
      wickDownColor: p.down,
      borderVisible: false,
    });
  }, [dark]);

  useEffect(() => {
    // -1 hands the choice back to the chart's own fallback (inferPrecision).
    chart.current?.applyOptions({ precision: digits ?? -1 });
  }, [digits]);

  useEffect(() => {
    let live = true;
    setLoad({ state: "loading" });
    source
      .bars(symbol, timeframe, COUNT)
      .then((raw) => {
        if (!live) return;
        const bars = cleanBars(raw);
        chart.current?.candles().setData(bars);
        chart.current?.timeScale().fitContent();
        setLoad({ state: "ready", count: bars.length });
      })
      .catch((e: unknown) => {
        if (live) setLoad({ state: "failed", message: friendlyError(e) });
      });
    return () => {
      live = false;
    };
  }, [source, symbol, timeframe]);

  return (
    <div className="chart">
      <div className="chart-canvas" ref={box} role="img" aria-label={`${symbol} price chart`} />
      {load.state === "loading" && <p className="chart-note" aria-live="polite">Loading prices…</p>}
      {load.state === "failed" && (
        <p className="chart-note" role="alert">
          Prices are not available right now. {load.message}
        </p>
      )}
      {load.state === "ready" && load.count === 0 && <p className="chart-note">No prices for this market yet.</p>}
    </div>
  );
}
