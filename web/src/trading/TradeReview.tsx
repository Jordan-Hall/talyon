// Trade Review: one closed trade on the chart at the time it was taken, with
// smooth auto-following replay, point-in-time indicators (EMA 20/50 + VWAP),
// shared gd-core market structure, and post-exit "what we missed" learning.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  LineStyle, createKedgeChart,
  type ChartMarker, type KedgeCandleSeries, type KedgeChart, type KedgeLineSeries, type PriceLineHandle,
} from '../chart/kedge-chart';

import { friendlyError } from '../api/http';
import { useDark } from '../app/theme';
import { computeMarketStructure, type StructureEvent } from '../wasm/structure';
import { analyzeTradeReplay, computeEma, computeSessionVwap } from './replay-learning';
import {
  MARK_LABEL, REVIEW_TIMEFRAMES, SPEEDS, defaultTimeframe, intervalMs, knownEvents, placeMarks, replayOver,
  replayReducer, revealedMarks, reviewBars, reviewWindow,
  type PlacedMark, type Replay, type ReplayAction, type ReviewTimeframe, type ReviewWindow, type TradeReview,
} from './trade-replay';
import './trade-review.css';

export interface ReviewBar { time: number; open: number; high: number; low: number; close: number; volume?: number }
/** Bars strictly before `before`, oldest first. Must honour the signal. */
export type ReviewBarLoader = (symbol: string, timeframe: ReviewTimeframe, count: number, before: number, signal: AbortSignal) => Promise<ReviewBar[]>;

type Load =
  | { state: 'loading' }
  | { state: 'failed'; message: string }
  | { state: 'ready'; bars: ReviewBar[]; events: StructureEvent[]; structureNote: string | null; window: ReviewWindow; placed: PlacedMark[] };

function colours(dark: boolean) {
  return dark
    ? { text: '#c9d1d9', grid: '#21262d', up: '#4C92F2', down: '#F0902F', neutral: '#a8b2c1', mark: '#e8ecf1', ema20: '#58a6ff', ema50: '#d29922', vwap: '#bc8cff' }
    : { text: '#24292f', grid: '#eaeef2', up: '#1D5FC1', down: '#A84B00', neutral: '#55606f', mark: '#0b0f14', ema20: '#1f6feb', ema50: '#9a6700', vwap: '#8250df' };
}

const STRUCTURE_LINES = 40;
const ORDER_BLOCKS = 12;
const FOLLOW_WINDOW = 56;
const RIGHT_PAD = 12;

function utc(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString('en-GB', { timeZone: 'UTC', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }) + ' UTC';
}

function fmt(price: number, digits: number): string {
  return price.toFixed(digits);
}

export function TradeReviewPanel({ review, title, digits = 2, loadBars, onClose }: {
  review: TradeReview;
  title: string;
  digits?: number;
  loadBars: ReviewBarLoader;
  onClose: () => void;
}) {
  const dark = useDark();
  const [timeframe, setTimeframe] = useState<ReviewTimeframe>(() => defaultTimeframe(review.openTime, review.closeTime));
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [replay, setReplay] = useState<Replay | null>(null);
  const [autoFollow, setAutoFollow] = useState(true);
  const [showEma, setShowEma] = useState(true);
  const [showVwap, setShowVwap] = useState(true);
  const [showStructure, setShowStructure] = useState(true);
  const [showLearning, setShowLearning] = useState(true);
  const act = useCallback((action: ReplayAction) => setReplay((r) => (r ? replayReducer(r, action) : r)), []);

  useEffect(() => {
    const controller = new AbortController();
    let live = true;
    setLoad({ state: 'loading' });
    setReplay(null);
    setAutoFollow(true);
    const window = reviewWindow(timeframe, review.openTime, review.closeTime);
    (async () => {
      const bars = reviewBars(await loadBars(review.symbol, timeframe, window.count, window.before, controller.signal))
        .filter((b) => b.time < window.before);
      if (!live) return;
      if (bars.length === 0) { setLoad({ state: 'failed', message: 'No prices for this market at that time.' }); return; }
      let events: StructureEvent[] = [], structureNote: string | null = null;
      try { events = await computeMarketStructure(bars); }
      catch (e) { structureNote = `Market structure is not available: ${friendlyError(e)}`; }
      if (!live) return;
      const placed = placeMarks(review.marks, bars.map((b) => b.time), window.tfSeconds);
      setLoad({ state: 'ready', bars, events, structureNote, window, placed });
      setReplay(replayOver(bars.map((b) => b.time), window.replayFrom));
    })().catch((e: unknown) => { if (live) setLoad({ state: 'failed', message: friendlyError(e) }); });
    return () => { live = false; controller.abort(); };
  }, [review, timeframe, loadBars]);

  const playing = replay?.playing ?? false, speed = replay?.speed ?? 1;
  useEffect(() => {
    if (!playing) return;
    const id = setInterval(() => act({ type: 'tick' }), intervalMs({ total: 1, start: 1, cursor: 1, playing: true, speed }));
    return () => clearInterval(id);
  }, [playing, speed, act]);

  // Keyboard shortcuts: Space = Play/Pause, Left/Right = Step 1 candle, Escape = Close
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if (e.key === ' ') { e.preventDefault(); act({ type: 'toggle' }); }
      else if (e.key === 'ArrowRight') { e.preventDefault(); setAutoFollow(true); act({ type: 'stepForward' }); }
      else if (e.key === 'ArrowLeft') { e.preventDefault(); setAutoFollow(true); act({ type: 'stepBack' }); }
      else if (e.key === 'Escape') { onClose(); }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [act, onClose]);

  const ready = load.state === 'ready' ? load : null;
  const cursor = replay?.cursor ?? 0;
  const marks = useMemo(() => (ready ? revealedMarks(ready.placed, cursor) : []), [ready, cursor]);
  const entryShown = marks.some((p) => p.mark.kind === 'entry');
  const entryCandle = ready?.placed.find((p) => p.mark.kind === 'entry')?.index ?? null;
  const exitCandle = ready?.placed.find((p) => p.mark.kind === 'exit')?.index ?? null;
  const now = ready && cursor > 0 ? ready.bars[cursor - 1]!.time : null;

  const learning = useMemo(
    () => (ready ? analyzeTradeReplay(ready.bars, review, entryCandle, exitCandle, ready.events) : null),
    [ready, review, entryCandle, exitCandle],
  );

  const jumpTo = useCallback((idx: number) => {
    setAutoFollow(true);
    act({ type: 'scrub', to: Math.max(1, idx + 1) });
  }, [act]);

  return (
    <div className="trade-review" role="dialog" aria-modal="true" aria-label={`Trade review: ${title}`}>
      <div className="trade-review-box">
        <header className="trade-review-head">
          <div>
            <h2>{title}</h2>
            <p className="muted small" style={{ margin: '4px 0 0', fontVariantNumeric: 'tabular-nums' }}>
              Entry {fmt(review.entry, digits)}
              {review.exit !== null && <> → exit {fmt(review.exit, digits)}</>}
              {review.stop !== null && <> · Stop {fmt(review.stop, digits)}</>}
              {review.targets.map((t) => <span key={t}> · Target {fmt(t, digits)}</span>)}
              {review.net !== null && <> · net {review.net >= 0 ? '▲ +' : '▼ −'}{Math.abs(review.net).toFixed(2)}</>}
            </p>
          </div>
          <button type="button" className="trade-review-pill" onClick={onClose}>Close</button>
        </header>

        <div className="trade-review-toolbar">
          <div className="trade-review-tfs" role="group" aria-label="Timeframe">
            {REVIEW_TIMEFRAMES.map((tf) => (
              <button key={tf} type="button" className="trade-review-pill" aria-pressed={tf === timeframe} onClick={() => setTimeframe(tf)}>{tf}</button>
            ))}
          </div>
          <div className="trade-review-layers" role="group" aria-label="Chart layers at the time">
            <button type="button" className="trade-review-pill" aria-pressed={showEma} onClick={() => setShowEma((v) => !v)}>EMA 20/50</button>
            <button type="button" className="trade-review-pill" aria-pressed={showVwap} onClick={() => setShowVwap((v) => !v)}>VWAP</button>
            <button type="button" className="trade-review-pill" aria-pressed={showStructure} onClick={() => setShowStructure((v) => !v)}>Structure</button>
            {learning && (
              <button type="button" className="trade-review-pill" aria-pressed={showLearning} onClick={() => setShowLearning((v) => !v)}>
                What we missed
              </button>
            )}
          </div>
        </div>

        <div className="trade-review-chart-wrap">
          {ready && (
            <button
              type="button"
              className="trade-review-follow-badge"
              data-following={autoFollow}
              onClick={() => setAutoFollow(true)}
            >
              {autoFollow ? '● Auto-follow on' : '↻ Re-center on candle'}
            </button>
          )}
          <ReviewChart
            load={ready}
            cursor={cursor}
            marks={marks}
            entryShown={entryShown}
            entryCandle={entryCandle}
            review={review}
            digits={digits}
            dark={dark}
            playing={playing}
            autoFollow={autoFollow}
            onManualPan={() => setAutoFollow(false)}
            showEma={showEma}
            showVwap={showVwap}
            showStructure={showStructure}
          />
        </div>

        {load.state === 'loading' && <p className="chart-note" aria-live="polite">Loading prices… broker history can take up to half a minute.</p>}
        {load.state === 'failed' && <p className="chart-note" role="alert">Prices are not available. {load.message}</p>}
        {ready?.structureNote && <p className="muted small">{ready.structureNote}</p>}
        {ready?.window.truncated && <p className="muted small">This trade is longer than {timeframe} history allows: choose a higher timeframe to see the start.</p>}

        {ready && replay && (
          <div className="trade-review-transport">
            <div className="trade-review-scrubber">
              {entryCandle !== null && replay.total > 1 && (
                <span className="trade-review-tick" title="Entry" style={{ left: `${(entryCandle / (replay.total - 1)) * 100}%`, background: '#e8ecf1' }} />
              )}
              {exitCandle !== null && replay.total > 1 && (
                <span className="trade-review-tick" title="Exit" style={{ left: `${(exitCandle / (replay.total - 1)) * 100}%`, background: (review.net ?? 0) >= 0 ? '#3fbf7f' : '#e0524f' }} />
              )}
              <input
                type="range"
                min={1}
                max={replay.total}
                value={replay.cursor}
                aria-label="Replay position"
                onChange={(e) => { setAutoFollow(true); act({ type: 'scrub', to: Number(e.target.value) }); }}
              />
            </div>

            <div className="trade-review-toolbar">
              <div className="trade-review-buttons">
                <button type="button" className="trade-review-pill" onClick={() => { setAutoFollow(true); act({ type: 'restart' }); }} aria-label="Back to replay start">⏮ Start</button>
                <button type="button" className="trade-review-pill" onClick={() => { setAutoFollow(true); act({ type: 'stepBack' }); }} aria-label="One candle back">◀ 1</button>
                <button type="button" className="trade-review-play" onClick={() => { setAutoFollow(true); act({ type: 'toggle' }); }}>
                  {replay.playing ? '⏸ Pause' : '▶ Play'}
                </button>
                <button type="button" className="trade-review-pill" onClick={() => { setAutoFollow(true); act({ type: 'stepForward' }); }} aria-label="One candle forward">1 ▶</button>
                <button type="button" className="trade-review-pill" onClick={() => { setAutoFollow(true); act({ type: 'showAll' }); }} aria-label="Show whole trade">⏭ All</button>
                {entryCandle !== null && (
                  <button type="button" className="trade-review-pill" onClick={() => jumpTo(entryCandle)}>Entry</button>
                )}
                {exitCandle !== null && (
                  <button type="button" className="trade-review-pill" onClick={() => jumpTo(exitCandle)}>Exit</button>
                )}
              </div>

              <span role="group" aria-label="Replay speed" className="trade-review-speeds">
                {SPEEDS.map((s) => (
                  <button key={s} type="button" className="trade-review-pill" aria-pressed={replay.speed === s} onClick={() => act({ type: 'speed', speed: s })}>{s}x</button>
                ))}
              </span>
            </div>

            <p className="muted small" style={{ margin: 0, fontVariantNumeric: 'tabular-nums' }} aria-live="off">
              Candle {replay.cursor} of {replay.total}{now !== null && <> · {utc(now)}</>}
              {entryCandle !== null && replay.cursor <= entryCandle && <> · entry in {entryCandle - replay.cursor + 1} candles</>}
              {' · '}indicators &amp; structure show only what was known at this candle (Space = play/pause, ←/→ = step)
            </p>
          </div>
        )}

        {ready && learning && showLearning && (
          <section className="trade-review-learning" aria-label="Post-trade learning">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 8 }}>
              <strong style={{ fontSize: 13 }}>What happened &amp; what we missed</strong>
              <span className="muted small" style={{ fontVariantNumeric: 'tabular-nums' }}>
                Heat −{learning.maePts.toFixed(2)} · Peak +{learning.mfePts.toFixed(2)} · Captured {learning.exitCapturePct.toFixed(0)}%
                {learning.leftOnTablePts > 0.01 && <> · After exit +{learning.leftOnTablePts.toFixed(2)}</>}
              </span>
            </div>
            <p style={{ margin: 0, fontSize: 13 }}>{learning.lesson}</p>
            {learning.missedSetups.length > 0 && (
              <div className="trade-review-missed-list">
                <div className="muted small">Other high-follow-through setups in this window:</div>
                {learning.missedSetups.map((m) => (
                  <div key={`${m.kind}-${m.index}`} className="trade-review-missed-row">
                    <span>
                      <strong>{m.label}</strong> @ {fmt(m.price, digits)} ({utc(m.time)}) · moved +{m.followThroughPts.toFixed(2)} pts
                    </span>
                    <button type="button" className="trade-review-pill" onClick={() => jumpTo(m.index)}>
                      Jump to candle
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>
        )}
      </div>
    </div>
  );
}

function ReviewChart({
  load, cursor, marks, entryShown, entryCandle, review, digits, dark, playing,
  autoFollow, onManualPan, showEma, showVwap, showStructure,
}: {
  load: Extract<Load, { state: 'ready' }> | null;
  cursor: number;
  marks: PlacedMark[];
  entryShown: boolean;
  entryCandle: number | null;
  review: TradeReview;
  digits: number;
  dark: boolean;
  playing: boolean;
  autoFollow: boolean;
  onManualPan: () => void;
  showEma: boolean;
  showVwap: boolean;
  showStructure: boolean;
}) {
  const box = useRef<HTMLDivElement>(null);
  const chart = useRef<KedgeChart | null>(null);
  const candles = useRef<KedgeCandleSeries | null>(null);
  const ema20Series = useRef<KedgeLineSeries | null>(null);
  const ema50Series = useRef<KedgeLineSeries | null>(null);
  const vwapSeries = useRef<KedgeLineSeries | null>(null);
  const lines = useRef(new Map<string, KedgeLineSeries>());
  const priceLines = useRef<PriceLineHandle[]>([]);
  const shown = useRef<{ bars: ReviewBar[] | null; cursor: number }>({ bars: null, cursor: 0 });
  const settingRangeRef = useRef(false);
  // The chart is built once per digits; the latest pan handler is read from a ref so a
  // new handler on each parent render does not tear the chart down.
  const onManualPanRef = useRef(onManualPan);
  onManualPanRef.current = onManualPan;

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const c = createKedgeChart(el, {
      rightOffset: RIGHT_PAD,
      precision: digits,
      showOhlcHud: true,
      showLastPriceLine: true,
    });
    chart.current = c;
    candles.current = c.candles();
    candles.current.applyOptions({ borderVisible: false, precision: digits });
    ema20Series.current = c.addLineSeries({ lineWidth: 1 });
    ema50Series.current = c.addLineSeries({ lineWidth: 1 });
    vwapSeries.current = c.addLineSeries({ lineWidth: 2, lineStyle: LineStyle.Dashed });

    const onPointerDown = () => { if (!settingRangeRef.current) onManualPanRef.current(); };
    el.addEventListener('pointerdown', onPointerDown);

    const lineMap = lines.current;
    return () => {
      el.removeEventListener('pointerdown', onPointerDown);
      c.remove();
      chart.current = null; candles.current = null;
      ema20Series.current = null; ema50Series.current = null; vwapSeries.current = null;
      lineMap.clear(); priceLines.current = [];
      shown.current = { bars: null, cursor: 0 };
    };
  }, [digits]);

  const palette = colours(dark);
  useEffect(() => {
    chart.current?.applyOptions({ textColor: palette.text, gridColor: palette.grid });
    candles.current?.applyOptions({ upColor: palette.up, downColor: palette.down, wickUpColor: palette.up, wickDownColor: palette.down });
    ema20Series.current?.applyOptions({ color: palette.ema20, visible: showEma });
    ema50Series.current?.applyOptions({ color: palette.ema50, visible: showEma });
    vwapSeries.current?.applyOptions({ color: palette.vwap, visible: showVwap });
  }, [palette.text, palette.grid, palette.up, palette.down, palette.ema20, palette.ema50, palette.vwap, showEma, showVwap]);

  // Candles + smooth auto-scroll follow on EVERY step, play tick, scrub, or jump!
  useEffect(() => {
    const series = candles.current, c = chart.current;
    if (!series || !c) return;
    if (!load) {
      series.setData([]);
      ema20Series.current?.setData([]);
      ema50Series.current?.setData([]);
      vwapSeries.current?.setData([]);
      shown.current = { bars: null, cursor: 0 };
      return;
    }
    const slice = load.bars.slice(0, cursor);
    const toPoint = (b: ReviewBar) => ({ time: b.time, open: b.open, high: b.high, low: b.low, close: b.close });
    const prev = shown.current;

    if (prev.bars === load.bars && cursor === prev.cursor + 1) {
      series.update(toPoint(load.bars[cursor - 1]!));
    } else {
      series.setData(slice.map(toPoint));
    }

    // Point-in-time chart context (strictly computed on `slice` — zero lookahead!)
    if (showEma) {
      ema20Series.current?.setData(computeEma(slice, 20).map((p) => ({ time: p.time, value: p.value })));
      ema50Series.current?.setData(computeEma(slice, 50).map((p) => ({ time: p.time, value: p.value })));
    }
    if (showVwap) {
      vwapSeries.current?.setData(computeSessionVwap(slice).map((p) => ({ time: p.time, value: p.value })));
    }

    // Smooth auto-follow camera: keeps leading candle framed with RIGHT_PAD breathing room!
    if (autoFollow || prev.bars !== load.bars) {
      const ts = c.timeScale();
      const curRange = ts.getVisibleLogicalRange();
      const span = curRange && prev.bars === load.bars
        ? Math.max(24, Math.min(140, curRange.to - curRange.from))
        : FOLLOW_WINDOW;
      const to = cursor - 1 + RIGHT_PAD;
      const from = Math.max(-2, to - span);
      settingRangeRef.current = true;
      ts.setVisibleLogicalRange({ from, to });
      settingRangeRef.current = false;
    }
    shown.current = { bars: load.bars, cursor };
  }, [load, cursor, playing, autoFollow, showEma, showVwap]);

  // Structure and trade marks known by the cursor.
  useEffect(() => {
    const series = candles.current, c = chart.current;
    if (!series || !c) return;
    const bars = load?.bars ?? [];
    const events = load && showStructure ? knownEvents(load.events, cursor) : [];
    const t = (i: number) => bars[i]!.time;
    const list: ChartMarker[] = [];
    for (const e of events) {
      const colour = e.direction === 'bullish' ? palette.up : palette.down;
      const arrow = e.direction === 'bullish' ? '▲' : '▼';
      if (e.kind === 'swing_high') list.push({ time: t(e.index), position: 'aboveBar', shape: 'circle', color: palette.neutral, text: 'H', size: 0.5 });
      else if (e.kind === 'swing_low') list.push({ time: t(e.index), position: 'belowBar', shape: 'circle', color: palette.neutral, text: 'L', size: 0.5 });
      else if (e.kind === 'order_block') list.push({ time: t(e.index), position: 'inBar', shape: 'square', color: colour, text: `OB ${arrow}`, size: 0.6 });
      else list.push({
        time: t(e.known_at), position: e.direction === 'bullish' ? 'belowBar' : 'aboveBar',
        shape: e.direction === 'bullish' ? 'arrowUp' : 'arrowDown', color: colour, text: `${e.kind === 'bos' ? 'BOS' : 'CHoCH'} ${arrow}`,
      });
    }
    for (const p of marks) {
      const m = p.mark, time = t(p.index);
      const label = MARK_LABEL[m.kind] + (m.price !== null ? ` ${fmt(m.price, digits)}` : '');
      if (m.kind === 'entry') list.push({ time, position: review.isBuy ? 'belowBar' : 'aboveBar', shape: review.isBuy ? 'arrowUp' : 'arrowDown', color: palette.mark, text: label, size: 1.4 });
      else if (m.kind === 'signal') list.push({ time, position: 'aboveBar', shape: 'circle', color: palette.mark, text: label });
      else list.push({ time, position: 'inBar', shape: m.kind === 'exit' ? 'square' : 'circle', color: palette.mark, text: label, size: 1.2 });
    }
    list.sort((a, b) => a.time - b.time);
    series.setMarkers(list);

    const wanted = new Map<string, { data: { time: number; value: number }[]; colour: string; style: LineStyle }>();
    const breaks = events.filter((e) => e.kind === 'bos' || e.kind === 'choch').slice(-STRUCTURE_LINES);
    for (const e of breaks) {
      wanted.set(`b:${e.index}:${e.known_at}`, { data: [{ time: t(e.index), value: e.price }, { time: t(e.known_at), value: e.price }],
        colour: e.direction === 'bullish' ? palette.up : palette.down, style: LineStyle.Dashed });
    }
    for (const e of events.filter((x) => x.kind === 'order_block').slice(-ORDER_BLOCKS)) {
      const colour = e.direction === 'bullish' ? palette.up : palette.down;
      for (const [edge, value] of [['top', e.price], ['bottom', e.bottom]] as const) {
        wanted.set(`o:${edge}:${e.index}:${e.known_at}`, { data: [{ time: t(e.index), value }, { time: t(e.known_at), value }], colour, style: LineStyle.Dotted });
      }
    }
    for (const [key, s] of lines.current) {
      if (!wanted.has(key)) { c.removeLineSeries(s); lines.current.delete(key); }
    }
    for (const [key, w] of wanted) {
      let s = lines.current.get(key);
      if (!s) {
        s = c.addLineSeries({ lineWidth: 1 });
        lines.current.set(key, s);
        s.setData(w.data);
      }
      s.applyOptions({ color: w.colour, lineStyle: w.style });
    }
  }, [load, cursor, marks, review.isBuy, digits, showStructure, palette.up, palette.down, palette.neutral, palette.mark]);

  // The trade's levels, once its entry has been revealed.
  useEffect(() => {
    const series = candles.current;
    if (!series) return;
    for (const p of priceLines.current) series.removePriceLine(p);
    priceLines.current = [];
    if (!load || !entryShown || entryCandle === null) return;
    const add = (price: number, title: string, color: string, lineStyle: LineStyle) =>
      priceLines.current.push(series.createPriceLine({ price, title, color, lineStyle, lineWidth: 1, axisLabelVisible: true }));
    add(review.entry, 'Entry', palette.mark, LineStyle.Solid);
    if (review.stop !== null) add(review.stop, 'Stop', palette.down, LineStyle.Dashed);
    for (const tp of review.targets) add(tp, 'Target', palette.up, LineStyle.Dashed);
  }, [load, entryShown, entryCandle, review, palette.mark, palette.up, palette.down]);

  return <div className="trade-review-chart" ref={box} role="img" aria-label={`${review.symbol} replay chart with point-in-time indicators and market structure`} />;
}
