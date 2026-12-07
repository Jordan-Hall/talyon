// One chart in a browser window of its own (/chart?symbol=XAUUSD&tf=M15&popout=1).
// Only the chart, with a slim bar: market, candle length, close. Each window
// keeps its own market and candle length in its address, and remembers where
// it was last left on the screen.

import { siteOf } from "../api/types";
import { useEffect, useMemo, useState } from "react";

import { useApp } from "../app/context";
import { navigationHref } from "../app/navigation-path";
import { navigate } from "../app/router";
import { useDark } from "../app/theme";
import { TIMEFRAMES, isTimeframe, type Timeframe } from "../chart/bars";
import { buildPopoutUrl, savePopoutBounds, type PopoutChart, type PopoutParams } from "../chart/popout";
import { SecondaryChartPane } from "../chart/SecondaryChartPane";
import { chartSymbolsFor, hubBars, publicHubBars } from "./chart";
import { DEFAULT_MARKET } from "../trading/markets";

export function ChartPopoutPage({ initial }: { initial: PopoutParams }) {
  const { hub, user, brand } = useApp();
  const dark = useDark();
  const source = useMemo(() => (user ? hubBars(hub) : publicHubBars(hub)), [hub, user]);
  const [symbol, setSymbol] = useState(initial.symbol ?? DEFAULT_MARKET);
  const [timeframe, setTimeframe] = useState<Timeframe>(initial.timeframe ?? "M15");
  // The digits came with the market the window was opened on; another market reads its own.
  const digits = symbol === initial.symbol ? initial.digits : undefined;
  const symbols = useMemo(
    () => [...new Set([...(initial.symbol ? [initial.symbol] : []), ...chartSymbolsFor(Boolean(user))])],
    [initial.symbol, user],
  );

  // The address says what this window shows, so a reload brings the same chart back.
  useEffect(() => {
    const chart: PopoutChart = { symbol, timeframe, ...(digits === undefined ? {} : { digits }) };
    navigate(buildPopoutUrl(chart), true);
    document.title = `${symbol} ${timeframe} · ${siteOf(brand).name}`;
  }, [symbol, timeframe, digits, brand]);

  // Remember this window's size and place under the name it was opened with.
  useEffect(() => {
    const name = window.name;
    if (!name) return;
    const save = () =>
      savePopoutBounds(name, {
        width: window.outerWidth,
        height: window.outerHeight,
        left: window.screenX,
        top: window.screenY,
      });
    // Browsers report a resize but not a move, so the place is also read now and then.
    const timer = window.setInterval(save, 3000);
    window.addEventListener("resize", save);
    window.addEventListener("pagehide", save);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("resize", save);
      window.removeEventListener("pagehide", save);
    };
  }, []);

  return (
    <section className="chart-workspace is-popout" aria-label={`${symbol} chart`}>
      <div className="uc-workspace-strip uc-popout-bar" role="toolbar" aria-label="Chart window">
        <label className="uc-popout-field">
          <span className="visually-hidden">Market</span>
          <select className="uc-chip" value={symbol} onChange={(e) => setSymbol(e.target.value)}>
            {symbols.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>
        </label>
        <label className="uc-popout-field">
          <span className="visually-hidden">Candle length</span>
          <select
            className="uc-chip"
            value={timeframe}
            onChange={(e) => {
              if (isTimeframe(e.target.value)) setTimeframe(e.target.value);
            }}
          >
            {TIMEFRAMES.map((t) => (
              <option key={t.id} value={t.id}>
                {t.label}
              </option>
            ))}
          </select>
        </label>
        <span className="uc-popout-spacer" />
        <a className="uc-chip" href={navigationHref("/chart", window.location.protocol)} target="_blank" rel="noopener">
          Full chart page
        </a>
        <button type="button" className="uc-chip" onClick={() => window.close()}>
          Close
        </button>
      </div>
      <div className="uc-terminal-row">
        <div className="uc-terminal-main">
          <SecondaryChartPane
            source={source}
            symbol={symbol}
            timeframe={timeframe}
            digits={digits}
            symbols={symbols}
            dark={dark}
            onSymbolChange={setSymbol}
            onTimeframeChange={setTimeframe}
          />
        </div>
      </div>
    </section>
  );
}
