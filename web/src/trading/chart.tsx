import { displayPrice } from "./format";
import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent } from "react";
import { CloudLayers } from "./cloud-layers";
import { array } from "../api/decode";
import {
  Trading,
  barDecoder,
  jsonObjectDecoder,
  type CoreState,
  type Json,
} from "../api/trading";
import { list, number, record, text, type Document } from "./advanced";
import {candleWindow, mergeCandles, moveCandleWindow, MAX_STORED_CANDLES} from './chart-window';
import {useChartStudies, StudyLines, StudyPane, VolumePane, ChartStudyControls} from './chart-study-rendering';
import {computeChartMarkup, markupRankerDecoder} from '../wasm/markup';
import {useChartAlerts} from './chart-alerts';
import {LABEL_STYLES, PERIODS, PERIOD_NAME_MAX, PERIOD_WORD, SWATCHES, anyPeriodOn, colourOf, defaultPeriodPrefs, loadPeriodPrefs, parsePeriods, periodLineText, periodLineTitle, periodLines, savePeriodPrefs, type LabelStyle, type PeriodPrefs} from './period-levels';
import {INDEX_MARKETS, chartMarkets} from './markets';
import {addMarket, loadMarketEdits, marketAccountKey, marketList, removeMarket, saveMarketEdits, type MarketEdits} from './my-markets';
import {MyMarketsPanel} from './my-markets-panel';
import {AXIS_LINE_HEIGHT, fallbackDigits, priceAxis} from '../chart/priceAxis';

/** The candle plot is 300 units tall (y 20 to 320 of the 340 viewBox); axis text is 10 units. */
const PLOT_HEIGHT = 300;
const AXIS_FONT = 10;

const subscribeChartVisibility = (notify: () => void) => {
  document.addEventListener('visibilitychange', notify);
  return () => document.removeEventListener('visibilitychange', notify);
};
const isIndex = (symbol: string) => (INDEX_MARKETS as readonly string[]).includes(symbol);
export function BrokerChart({
  api,
  state,
  report,
}: {
  api: Trading;
  state: CoreState | null;
  report: (e: unknown) => void;
}) {
  const visible = useSyncExternalStore(subscribeChartVisibility, () => document.visibilityState !== 'hidden', () => true);
  const chartContainer = useRef<HTMLDivElement>(null);
  const [plotWidth, setPlotWidth] = useState(1000);
  const [symbol, setSymbol] = useState(""),
    [tf, setTf] = useState("M15"),
    [loadedBars, setBars] = useState<ReturnType<typeof barDecoder>[]>([]),
    [drawings, setDrawings] = useState<Document[]>([]),
    [markup, setMarkup] = useState<Document>({}),
    [showMarkup, setShowMarkup] = useState(true),
    [kind, setKind] = useState("hline"),
    [firstPrice, setFirstPrice] = useState(""),
    [secondPrice, setSecondPrice] = useState(""),
    [firstTime, setFirstTime] = useState(""),
    [secondTime, setSecondTime] = useState(""),
    [note, setNote] = useState("");
  const [periodPrefs, setPeriodPrefs] = useState<PeriodPrefs>(() => loadPeriodPrefs());
  // The member's markets on top of today's list, per MT5 account (my-markets.ts).
  const marketAccount = marketAccountKey(state?.login, state?.server);
  const [marketEditsFor, setMarketEditsFor] = useState<{account: string; edits: MarketEdits} | null>(null);
  const marketEdits = marketEditsFor?.account === marketAccount ? marketEditsFor.edits : loadMarketEdits(marketAccount);
  function changeMarketEdits(next: MarketEdits) { saveMarketEdits(marketAccount, next); setMarketEditsFor({account: marketAccount, edits: next}); }
  const levelsOn = anyPeriodOn(periodPrefs);
  const analysisOn = showMarkup || levelsOn;
  function changePeriodPrefs(patch: Partial<PeriodPrefs>) {
    setPeriodPrefs(current => { const next = {...current, ...patch}; savePeriodPrefs(next); return next; });
  }
  const [visibleCount, setVisibleCount] = useState(100);
  const [endTime, setEndTime] = useState<number | null>(null);
  const [olderBusy, setOlderBusy] = useState(false);
  const olderJob = useRef<object | null>(null);
  const resource = `${state?.login}:${state?.server}:${symbol}:${tf}:${visible}`;
  const markupSpecKey = JSON.stringify(state?.specs[symbol]);
  const currentResource = useRef(resource); currentResource.current = resource;
  const latestSpecs = useRef(state?.specs); latestSpecs.current = state?.specs;
  const loadRevision = useRef(0);
  const bars = candleWindow(loadedBars, visibleCount, endTime);
  const [overlay, setOverlay] = useState('none');
  const [pane, setPane] = useState('none');
  const [overlayPeriod, setOverlayPeriod] = useState('20');
  const [studyPeriod, setStudyPeriod] = useState('14');
  const studyScope = `${resource}:${loadRevision.current}:${loadedBars.length}`;
  const overlayStudy = useChartStudies(visible ? overlay : 'none', overlayPeriod, studyScope, loadedBars);
  const paneStudy = useChartStudies(visible ? pane : 'none', studyPeriod, studyScope, loadedBars);
  const hasBars = bars.length > 0;
  useEffect(() => {
    const container = chartContainer.current;
    if (!container) return;
    const measure = () => {
      if (container.clientWidth > 0) setPlotWidth(container.clientWidth);
    };
    measure();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(container);
    return () => observer.disconnect();
  }, [hasBars]);
  useEffect(() => {
    // An index the broker has not sent yet stays chosen: asking for its candles starts its prices.
    if (state && (!symbol || !(symbol in state.specs || isIndex(symbol)))) setSymbol(Object.keys(state.specs)[0] ?? "");
  }, [state, symbol]);
  async function load(signal?: AbortSignal) {
    if (document.visibilityState === 'hidden') return;
    const revision = ++loadRevision.current;
    const [b, d] = await Promise.all([
      api.core(
        `/bars?symbol=${encodeURIComponent(symbol)}&tf=${tf}&count=300`,
        array(barDecoder),
        "GET",
        undefined,
        signal,
      ),
      api.core(
        `/drawings?symbol=${encodeURIComponent(symbol)}`,
        array(jsonObjectDecoder),
        "GET",
        undefined,
        signal,
      ),
    ]);
    if (signal?.aborted || currentResource.current !== resource || loadRevision.current !== revision) return;
    setBars(current => mergeCandles(current, b));
    setDrawings(d);
  }
  useEffect(() => {
    if (!visible || !analysisOn || !loadedBars.length || !state?.specs[symbol]) {setMarkup({}); return;}
    let active = true;
    const controller = new AbortController();
    const spec = {...state.specs[symbol],symbol,reference_price:loadedBars.at(-1)?.close ?? 0,
      contract_size:0,stops_level_points:0,freeze_level_points:0};
    const timeframeSeconds: Record<string,number> = {M1:60,M2:120,M3:180,M4:240,M5:300,M6:360,M10:600,M12:720,M15:900,M20:1200,M30:1800,H1:3600,H2:7200,H3:10800,H4:14400,H6:21600,H8:28800,H12:43200,D1:86400,W1:604800,MN1:2592000};
    const duration = timeframeSeconds[tf] ?? 900;
    const boundary = Math.floor(Date.now()/1000/duration)*duration;
    const analysisBars = loadedBars.filter(bar => bar.time < boundary);
    void Promise.all([
      api.core('/settings',jsonObjectDecoder,'GET',undefined,controller.signal),
      api.core('/ranker',markupRankerDecoder,'GET',undefined,controller.signal),
      // The levels need the day still forming as the newest candle: gd-core reads it as today.
      levelsOn
        ? api.core(`/bars?symbol=${encodeURIComponent(symbol)}&tf=D1&count=120`,array(barDecoder),'GET',undefined,controller.signal).catch(() => [])
        : Promise.resolve([]),
    ]).then(([settings,ranker,daily]) => computeChartMarkup({symbol,timeframe:tf,bars:analysisBars,spec,
      config:jsonObjectDecoder(settings.markup,'settings.markup'),ranker,daily}))
      .then(result => {if (active && currentResource.current === resource) setMarkup(result);})
      .catch(error => {if (active && !controller.signal.aborted) report(error);});
    return () => {active = false; controller.abort();};
  },[api,resource,loadedBars,analysisOn,levelsOn,markupSpecKey,report]);
  useEffect(() => {
    setBars([]); setDrawings([]); setMarkup({}); setEndTime(null); setNote('');
    olderJob.current = null; setOlderBusy(false);
    if (!visible || !symbol || !state || !(symbol in state.specs || isIndex(symbol))) return;
    const controller = new AbortController();
    // An index this account has not sent yet may not exist under that name: say so once, quietly.
    const failed = (e: unknown) => {
      if (controller.signal.aborted) return;
      if (isIndex(symbol) && !(symbol in (latestSpecs.current ?? {}))) setNote(`This account has not sent ${symbol} prices yet.`);
      else report(e);
    };
    void load(controller.signal).catch(failed);
    const timer = setInterval(() => {
      if (document.visibilityState === 'hidden') return;
      void api
        .core("/watch", jsonObjectDecoder, "POST", { symbols: [symbol] })
        .catch(failed);
      void load(controller.signal).catch(failed);
    }, 10000);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [api, resource, report]);
  async function olderCandles() {
    const before = loadedBars[0]?.time;
    if (!before || olderJob.current || loadedBars.length >= MAX_STORED_CANDLES) return;
    const job = {}; olderJob.current = job; setOlderBusy(true);
    try {
      const older = await api.core(`/bars?symbol=${encodeURIComponent(symbol)}&tf=${tf}&count=300&before=${before}`, array(barDecoder));
      if (currentResource.current !== resource || olderJob.current !== job) return;
      setBars(current => mergeCandles(older, current));
      if (!older.some(candle => candle.time < before)) setNote('No earlier candles were returned by the broker.');
    } catch (error) { if (currentResource.current === resource && olderJob.current === job) report(error); }
    finally { if (olderJob.current === job) { olderJob.current = null; setOlderBusy(false); } }
  }
  async function saveDrawing(e: FormEvent) {
    e.preventDefault();
    try {
      const t1 = firstTime
        ? Math.floor(new Date(firstTime).getTime() / 1000)
        : (bars[0]?.time ?? Math.floor(Date.now() / 1000));
      const t2 = secondTime
        ? Math.floor(new Date(secondTime).getTime() / 1000)
        : (bars.at(-1)?.time ?? t1);
      const points: Json[] =
        kind === "hline"
          ? [[t1, Number(firstPrice)]]
          : [
              [t1, Number(firstPrice)],
              [t2, Number(secondPrice)],
            ];
      await api.core("/drawings", jsonObjectDecoder, "PUT", {
        id: crypto.randomUUID(),
        symbol,
        kind,
        points,
        props: {
          color: 0xffe0b25c,
          width: 2,
          source: "manual",
          timeframe: tf,
          alert: false,
        },
        updated_ms: Date.now(),
      });
      await load();
      setNote("Drawing saved to this trading account.");
    } catch (e) {
      report(e);
    }
  }
  const visibleTimes = new Set(bars.map(bar => bar.time));
  const overlayPrices = overlayStudy.results.flatMap(study => study.values.filter((value, index): value is number => value !== null && visibleTimes.has(loadedBars[index]?.time ?? -1)));
  const low = bars.length ? Math.min(...bars.map((b) => b.low), ...overlayPrices) : 0,
    high = bars.length ? Math.max(...bars.map((b) => b.high), ...overlayPrices) : 1,
    range = high - low || 1;
  const y = (p: number) => 20 + ((high - p) / range) * 300,
    first = bars[0]?.time ?? 0,
    last = bars.at(-1)?.time ?? 1,
    candleWidth = plotWidth / Math.max(1, bars.length),
    x = (t: number) => candleWidth / 2 + ((t - first) / (last - first || 1)) * Math.max(0, plotWidth - candleWidth);
  const digits = state?.specs[symbol]?.digits ?? 2;
  const chartAlerts = useChartAlerts({ api, symbol, high, range, y, report, round: p => Number(p.toFixed(digits)) });
  function points(d: Document): number[][] {
    return Array.isArray(d.points)
      ? d.points
          .filter(Array.isArray)
          .map((p) => p.filter((v): v is number => typeof v === "number"))
      : [];
  }
  const overlays = [
    ...(state?.positions
      .filter((p) => p.symbol === symbol)
      .map((p) => ({
        ticket: p.ticket,
        entry: p.price_open,
        sl: p.sl,
        tp: p.tp,
      })) ?? []),
    ...(state?.orders
      .filter((p) => p.symbol === symbol)
      .map((p) => ({ ticket: p.ticket, entry: p.price, sl: p.sl, tp: p.tp })) ??
      []),
  ];
  const levelLines = periodLines(parsePeriods(markup), periodPrefs).filter(line => line.price >= low && line.price <= high);
  const defaultMarkets = chartMarkets(Object.keys(state?.specs ?? {}));
  const shownMarkets = marketList(defaultMarkets, marketEdits);
  const markets = shownMarkets.length > 0 ? shownMarkets : defaultMarkets;
  const allMarkets = [...Object.keys(state?.specs ?? {}), ...INDEX_MARKETS];
  // Axis labels on round steps with the market's digits: the Android rule (chart/priceAxis.ts).
  // The broker's spec gives the digits; an index it has not sent yet has none, so read the candles.
  const axisDigits = state?.specs[symbol]?.digits ?? fallbackDigits(bars.map((b) => b.close));
  const axis = bars.length
    ? priceAxis({min: low, max: low + range, plotHeightPx: PLOT_HEIGHT, lineHeightPx: AXIS_FONT * AXIS_LINE_HEIGHT, digits: axisDigits})
    : null;
  const gridPrices = axis?.ticks.map((tick) => tick.value) ?? [];
  // Same grouping as every other price on this chart (displayPrice), with the decimals the step needs.
  const axisText = (p: number) => p.toLocaleString(undefined, {minimumFractionDigits: axis?.decimals ?? axisDigits, maximumFractionDigits: axis?.decimals ?? axisDigits});
  const lastPrice = state?.quotes[symbol]?.bid ?? bars.at(-1)?.close ?? null;
  if (!visible) return <section className="chart-terminal"><div className="chart-topbar"><h2>Broker chart</h2></div><p role="status" className="chart-bias-strip">Chart paused while this window is in the background.</p></section>;
  return (
    <section className="chart-terminal">
      <div className="chart-topbar">
        <label>
          Market
          <select value={symbol} onChange={(e) => setSymbol(e.target.value)}>
            {markets.map((s) => (
              <option key={s}>{s}</option>
            ))}
          </select>
        </label>
        <label>
          Timeframe
          {/* MT5's list; the engine builds the ones it does not store from a smaller one, on the broker's clock. */}
          <select value={tf} onChange={(e) => setTf(e.target.value)}>
            {([
              ["Minutes", ["M1", "M2", "M3", "M4", "M5", "M6", "M10", "M12", "M15", "M20", "M30"]],
              ["Hours", ["H1", "H2", "H3", "H4", "H6", "H8", "H12"]],
              ["Days", ["D1", "W1", "MN1"]],
            ] as const).map(([group, frames]) => (
              <optgroup key={group} label={group}>
                {frames.map((t) => <option key={t}>{t}</option>)}
              </optgroup>
            ))}
          </select>
        </label>
        <ChartStudyControls overlay={overlay} pane={pane} overlayPeriod={overlayPeriod} studyPeriod={studyPeriod}
          setOverlay={setOverlay} setPane={setPane} setOverlayPeriod={setOverlayPeriod} setStudyPeriod={setStudyPeriod} />
        <MyMarketsPanel list={markets} all={allMarkets} positions={state?.positions ?? []} orders={state?.orders ?? []}
          readSettings={() => api.core('/settings', jsonObjectDecoder)}
          onAdd={(s) => { changeMarketEdits(addMarket(marketEdits, defaultMarkets, s)); setSymbol(s); }}
          onRemove={(s) => {
            const next = removeMarket(marketEdits, defaultMarkets, s);
            changeMarketEdits(next);
            if (s === symbol) setSymbol(marketList(defaultMarkets, next)[0] ?? '');
          }} />
        <label>
          <input
            type="checkbox"
            checked={showMarkup}
            onChange={(e) => setShowMarkup(e.target.checked)}
          />{" "}
          Automatic analysis
        </label>
        <details className="chart-settings">
          <summary>Chart settings</summary>
          <fieldset>
            <legend>Day / week / month levels</legend>
            <p className="trading-muted">Draws the previous day's, week's and month's high, low and middle, where many traders' orders sit. Always the period that has finished, never the one still running.</p>
            {PERIODS.map(period => (
              <div key={period} className="chart-level-row">
                <label>
                  <input type="checkbox" role="switch" checked={periodPrefs[period]} onChange={(e) => changePeriodPrefs({[period]: e.target.checked})} />{" "}
                  <span className="chart-level-dot" style={{background: colourOf(period, periodPrefs)}} aria-hidden="true" />
                  Previous {period}
                </label>
                {periodPrefs[period] && (
                  <span className="chart-level-edit">
                    <span role="radiogroup" aria-label={`${PERIOD_WORD[period]} colour`} className="chart-level-swatches">
                      {SWATCHES.map(([hex, name]) => (
                        <button key={hex} type="button" role="radio" aria-checked={colourOf(period, periodPrefs) === hex} title={name} aria-label={name}
                          className="chart-level-swatch" style={{background: hex}}
                          onClick={() => changePeriodPrefs({colours: {...periodPrefs.colours, [period]: hex}})} />
                      ))}
                    </span>
                    <input type="text" className="chart-level-name" maxLength={PERIOD_NAME_MAX} placeholder={`Own name, e.g. ${period === 'day' ? 'Yesterday' : period === 'week' ? 'Last week' : 'Last month'}`}
                      aria-label={`${PERIOD_WORD[period]} name`} value={periodPrefs.names[period]}
                      onChange={(e) => changePeriodPrefs({names: {...periodPrefs.names, [period]: e.target.value}})} />
                  </span>
                )}
              </div>
            ))}
            <label>
              <input type="checkbox" role="switch" checked={periodPrefs.mids} onChange={(e) => changePeriodPrefs({mids: e.target.checked})} />{" "}
              Middle (50%) of each range
            </label>
            <label>
              Labels{" "}
              <select value={periodPrefs.labels} onChange={(e) => changePeriodPrefs({labels: e.target.value as LabelStyle})}>
                {LABEL_STYLES.map(([style, words]) => <option key={style} value={style}>{words}</option>)}
              </select>
            </label>
            <button type="button" className="secondary" onClick={() => { const next = defaultPeriodPrefs(); savePeriodPrefs(next); setPeriodPrefs(next); }}>Reset levels</button>
          </fieldset>
        </details>
        <div className="chart-live-quote">
          <span className="is-neg">
            Bid {state?.quotes[symbol] ? displayPrice(state.quotes[symbol].bid, symbol, state) : "—"}
          </span>
          <span className="is-pos">
            Ask {state?.quotes[symbol] ? displayPrice(state.quotes[symbol].ask, symbol, state) : "—"}
          </span>
        </div>
      </div>
      <div className="chart-navigation" role="group" aria-label="Chart navigation">
        <button className="btn-compact" disabled={!bars.length || bars[0]?.time === loadedBars[0]?.time} onClick={() => setEndTime(moveCandleWindow(loadedBars, bars, 'older'))}>Earlier candles</button>
        <button className="btn-compact" disabled={endTime === null} onClick={() => setEndTime(moveCandleWindow(loadedBars, bars, 'newer'))}>Later candles</button>
        <button className="btn-compact" aria-pressed={endTime === null} disabled={endTime === null} onClick={() => setEndTime(null)}>Latest candles</button>
        <label>Visible candles<input type="range" min="8" max="500" step="1" value={visibleCount} onChange={event => setVisibleCount(Number(event.target.value))} /></label>
        <span className="trading-muted" aria-live="polite">{bars.length} visible · {loadedBars.length} loaded{endTime === null ? ' · Following latest' : ' · Historical view'}</span>
      </div>
      {showMarkup && text(record(markup.bias).summary) && <p className="chart-bias-strip">{text(record(markup.bias).summary)}</p>}
      {(overlayStudy.loading || paneStudy.loading) && <p role="status" className="chart-bias-strip">Calculating chart studies...</p>}
      {(overlayStudy.error || paneStudy.error) && <p role="status" className="chart-bias-strip">{overlayStudy.error || paneStudy.error}</p>}
      {bars.length ? (
        <div className="trading-chart-viewport" ref={chartContainer}>
          <svg
            viewBox={`0 0 ${plotWidth} 340`}
            className="trading-chart"
            role="img"
            aria-label={`${symbol} ${tf} broker candles, trading levels and drawings`}
            aria-description="Long-press or right-click a price to add an alert there; drag an alert line to move it."
            style={{ touchAction: chartAlerts.dragging ? "none" : undefined }}
            {...chartAlerts.handlers}
          >
            {gridPrices.map((p, idx) => (
              <g key={`grid-${idx}`}>
                <line
                  x1="0"
                  x2={plotWidth}
                  y1={y(p)}
                  y2={y(p)}
                  stroke="rgba(148, 163, 184, 0.14)"
                  strokeWidth="1"
                />
                <text
                  x={plotWidth - 6}
                  y={y(p) - 3}
                  textAnchor="end"
                  fill="rgba(148, 163, 184, 0.72)"
                  fontSize={AXIS_FONT}
                  fontFamily="ui-monospace, monospace"
                >
                  {axisText(p)}
                </text>
              </g>
            ))}
            {lastPrice !== null && lastPrice >= low && lastPrice <= high && (
              <g>
                <line
                  x1="0"
                  x2={plotWidth}
                  y1={y(lastPrice)}
                  y2={y(lastPrice)}
                  stroke="var(--chart-accent)"
                  strokeOpacity="0.65"
                  strokeDasharray="3 3"
                />
                <rect
                  x={plotWidth - 68}
                  y={y(lastPrice) - 9}
                  width={66}
                  height={18}
                  rx={4}
                  fill="var(--chart-accent)"
                />
                <text
                  x={plotWidth - 35}
                  y={y(lastPrice) + 3.5}
                  textAnchor="middle"
                  fill="var(--chart-on-accent)"
                  fontSize="10"
                  fontWeight="700"
                  fontFamily="ui-monospace, monospace"
                >
                  {displayPrice(lastPrice, symbol, state)}
                </text>
              </g>
            )}
            {showMarkup &&
              list(markup.levels).map((l, i) => (
                <rect
                  key={`zone-${i}`}
                  x="0"
                  width={plotWidth}
                  y={y(number(l.hi))}
                  height={Math.max(1, y(number(l.lo)) - y(number(l.hi)))}
                  fill="var(--chart-ema50)"
                  opacity=".15"
                />
              ))}
            {bars.map((b) => (
              <g
                key={b.time}
                stroke={b.close >= b.open ? "var(--chart-up)" : "var(--chart-down)"}
                fill={b.close >= b.open ? "var(--chart-up)" : "var(--chart-down)"}
              >
                <title>{`${new Date(b.time * 1000).toISOString()}; open ${b.open}; high ${b.high}; low ${b.low}; close ${b.close}; broker volume ${b.volume}`}</title>
                <line
                  x1={x(b.time)}
                  x2={x(b.time)}
                  y1={y(b.high)}
                  y2={y(b.low)}
                />
                <rect
                  x={x(b.time) - candleWidth * 0.4}
                  width={Math.max(1, candleWidth * 0.8)}
                  y={Math.min(y(b.open), y(b.close))}
                  height={Math.max(1, Math.abs(y(b.open) - y(b.close)))}
                />
              </g>
            ))}
            {levelLines.map(line => (
              <PeriodLineMark key={`period-${line.key}`} line={line} y={y(line.price)} width={plotWidth}
                text={periodLineText(line, displayPrice(line.price, symbol, state))} title={periodLineTitle(line, displayPrice(line.price, symbol, state))} />
            ))}
            {overlayStudy.results.map((study, index) => <StudyLines key={index} study={study} loadedBars={loadedBars} bars={bars} x={x} y={y} color={index === 0 ? 'var(--chart-accent)' : 'var(--chart-ema50)'} />)}
            {showMarkup &&
              list(markup.trend_lines).map((l, i) => (
                <line
                  key={`line-${i}`}
                  x1={x(number(l.t1))}
                  x2={x(number(l.t2))}
                  y1={y(number(l.p1))}
                  y2={y(number(l.p2))}
                  stroke="var(--chart-ema50)"
                />
              ))}
            {overlays.flatMap((p) =>
              [
                ["Entry", p.entry],
                ["SL", p.sl],
                ["TP", p.tp],
              ].map(([label, price]) =>
                typeof price === "number" && price > 0 ? (
                  <g key={`${p.ticket}-${label}`}>
                    <line
                      x1="0"
                      x2={plotWidth}
                      y1={y(price)}
                      y2={y(price)}
                      stroke={
                        label === "SL"
                          ? "var(--chart-down)"
                          : label === "TP"
                            ? "var(--chart-up)"
                            : "var(--chart-accent)"
                      }
                      strokeDasharray="5 4"
                      strokeWidth="1.25"
                    />
                    <rect
                      x="4"
                      y={y(price) - 16}
                      width={Math.max(118, (`#${p.ticket} ${label} ${displayPrice(price, symbol, state)}`).length * 6.8 + 12)}
                      height={16}
                      rx={3}
                      fill={
                        label === "SL"
                          ? "var(--chart-down)"
                          : label === "TP"
                            ? "var(--chart-up)"
                            : "var(--chart-accent)"
                      }
                    />
                    <text x="10" y={y(price) - 4.5} fill="var(--chart-on-accent)" fontSize="10.5" fontWeight="700" fontFamily="ui-monospace, monospace">
                      #{p.ticket} {label} {displayPrice(price, symbol, state)}
                    </text>
                  </g>
                ) : null,
              ),
            )}
            {chartAlerts.lines.map(line => (
              <g key={`alert-${line.id}`} className="trading-chart-alert">
                <line x1="0" x2={plotWidth} y1={y(line.level)} y2={y(line.level)} stroke="#c58cff" strokeDasharray={line.paused ? "2 6" : "8 4"} strokeWidth="2" />
                <text x={plotWidth - 6} y={y(line.level) - 4} textAnchor="end" fill="#c58cff" fontSize="13">
                  {line.paused ? "○ Alert paused" : "◆ Alert"} {displayPrice(line.level, symbol, state)}
                </text>
              </g>
            ))}
            {drawings.map((d) => {
              const p = points(d),
                a = p[0],
                b = p[1];
              if (!a || a[1] === undefined) return null;
              if (d.kind === "hline")
                return (
                  <line
                    key={text(d.id)}
                    x1="0"
                    x2={plotWidth}
                    y1={y(a[1])}
                    y2={y(a[1])}
                    stroke="var(--chart-accent)"
                  />
                );
              return b &&
                a[0] !== undefined &&
                b[0] !== undefined &&
                b[1] !== undefined ? (
                <line
                  key={text(d.id)}
                  x1={x(a[0])}
                  x2={x(b[0])}
                  y1={y(a[1])}
                  y2={y(b[1])}
                  stroke="var(--chart-accent)"
                />
              ) : null;
            })}
            <CloudLayers
              api={api}
              symbol={symbol}
              tf={tf}
              bars={bars}
              plotWidth={plotWidth}
              x={x}
              y={y}
              report={report}
            />
          </svg>
          {paneStudy.results.map((study, index) => <StudyPane key={index} study={study} loadedBars={loadedBars} bars={bars} x={x} width={plotWidth} />)}
          {pane === 'volume' && <VolumePane bars={bars} x={x} width={plotWidth} />}
        </div>
      ) : (
        <p className="chart-bias-strip">Loading broker candles…</p>
      )}
      {chartAlerts.pending !== null && (
        <div className="chart-footer-bar" role="group" aria-label="Alert at this price">
          <span>{displayPrice(chartAlerts.pending, symbol, state)}</span>
          <button className="btn-compact btn-primary" onClick={() => void chartAlerts.addHere()}>Add alert here</button>
          <button className="btn-compact" onClick={chartAlerts.dismiss}>Cancel</button>
        </div>
      )}
      <div className="chart-footer-bar">
        <button className="btn-compact" disabled={olderBusy || !loadedBars.length || loadedBars.length >= MAX_STORED_CANDLES} onClick={() => { void olderCandles(); }}>
          {olderBusy ? 'Loading earlier candles…' : loadedBars.length >= MAX_STORED_CANDLES ? '5,000 candle history loaded' : 'Load older candles'}
        </button>
        <span className="trading-muted">Right-click or long-press chart to place a price alert.</span>
      </div>
      <details className="chart-drawer">
        <summary>Draw on this chart</summary>
        <form onSubmit={saveDrawing} className="trading-grid">
          <label>
            Drawing
            <select value={kind} onChange={(e) => setKind(e.target.value)}>
              <option value="hline">Horizontal level</option>
              <option value="trend_line">Trend line</option>
            </select>
          </label>
          <label>
            First price
            <input
              type="number"
              step="any"
              min="0.00000001"
              required
              value={firstPrice}
              onChange={(e) => setFirstPrice(e.target.value)}
            />
          </label>
          <label>
            First time (optional)
            <input
              type="datetime-local"
              value={firstTime}
              onChange={(e) => setFirstTime(e.target.value)}
            />
          </label>
          {kind === "trend_line" && (
            <>
              <label>
                Second price
                <input
                  type="number"
                  step="any"
                  min="0.00000001"
                  required
                  value={secondPrice}
                  onChange={(e) => setSecondPrice(e.target.value)}
                />
              </label>
              <label>
                Second time (optional)
                <input
                  type="datetime-local"
                  value={secondTime}
                  onChange={(e) => setSecondTime(e.target.value)}
                />
              </label>
            </>
          )}
          <button className="btn-primary">Save drawing</button>
        </form>
        {drawings.map((d) => (
          <div className="trading-toolbar" key={text(d.id)}>
            <span>
              {text(d.kind)} ·{" "}
              {points(d)
                .map((p) => p[1])
                .join(" → ")}
            </span>
            <button
              className="btn-compact btn-danger-outline"
              onClick={() =>
                void api
                  .core(
                    `/drawings/${encodeURIComponent(text(d.id))}`,
                    jsonObjectDecoder,
                    "DELETE",
                  )
                  .then(() => load())
                  .catch(report)
              }
            >
              Delete drawing
            </button>
          </div>
        ))}
      </details>
      {showMarkup && (
        <details className="chart-drawer">
          <summary>Train chart analysis</summary>
          {list(markup.trend_lines).map((l, i) => (
            <div key={i} className="trading-toolbar">
              <span>
                {text(l.kind)} · {text(l.touches)} touches · score{" "}
                {text(l.score)}
              </span>
              {[true, false].map((positive) => (
                <button
                  key={String(positive)}
                  className="btn-compact"
                  onClick={() =>
                    void api
                      .core("/labels", jsonObjectDecoder, "POST", {
                        id: crypto.randomUUID(),
                        symbol,
                        timeframe: tf,
                        kind: "keep",
                        features: l.features ?? [],
                        positive,
                        created_ms: Date.now(),
                      })
                      .then(() => setNote("Chart feedback saved."))
                      .catch(report)
                  }
                >
                  {positive ? "Keep" : "Reject"} line
                </button>
              ))}
            </div>
          ))}
          <button
            className="btn-compact btn-primary"
            onClick={() =>
              void api
                .core("/ranker/train", jsonObjectDecoder, "POST", {})
                .then(() => setNote("Chart ranker trained."))
                .catch(report)
            }
          >
            Train ranker
          </button>
        </details>
      )}
      {note && <p role="status" className="chart-bias-strip">{note}</p>}
    </section>
  );
}

/** One previous-period line across the plot, its name and price in a tag of its colour at the right edge. */
function PeriodLineMark({line, y, width, text, title}: {line: import('./period-levels').PeriodLine; y: number; width: number; text: string; title: string}) {
  const tagWidth = Math.round(text.length * 6.6 + 10);
  return (
    <g className={`chart-period-level chart-period-${line.period}${line.taken ? " is-taken" : ""}`}>
      <title>{title}</title>
      <line x1="0" x2={width} y1={y} y2={y} stroke={line.colour} strokeWidth={line.dashed ? 1 : 1.5} strokeDasharray={line.dashed ? "6 4" : undefined} />
      <rect x={width - tagWidth - 2} y={y - 9} width={tagWidth} height={18} rx={9} fill={line.colour} />
      <text x={width - 2 - tagWidth / 2} y={y + 4} textAnchor="middle" fontSize="11" fill="#fff">{text}</text>
    </g>
  );
}
