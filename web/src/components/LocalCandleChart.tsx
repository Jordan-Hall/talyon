import {useId, useMemo, useRef, useState} from 'react';

import {useChartStudies, StudyLines, StudyPane, VolumePane, ChartStudyControls} from '../trading/chart-study-rendering';

import {candleWindow, moveCandleWindow} from '../trading/chart-window';
import type {LocalHistoryResult} from '../api/local-account-provider';

import './LocalCandleChart.css';

type Bar=LocalHistoryResult['value']['history']['candles'][number];

const WINDOW=160;

export function localCandleGeometry(candles:readonly Bar[], additionalPrices: readonly number[] = [], count = WINDOW, endTime: number | null = null){

 if(!candles.length)return {kind:'empty'} satisfies {kind:'empty'};

 if(candles.length>50000)return {kind:'invalid'} satisfies {kind:'invalid'};

 let previous:bigint|null=null;

 for(const bar of candles){if(!/^(0|[1-9]\d*|-[1-9]\d*)$/.test(bar.server_seconds)||bar.server_seconds.length>20)return {kind:'invalid'} satisfies {kind:'invalid'};const time=BigInt(bar.server_seconds);if(time<BigInt(Number.MIN_SAFE_INTEGER)||time>BigInt(Number.MAX_SAFE_INTEGER)||previous!==null&&time<=previous||![bar.open,bar.high,bar.low,bar.close].every(Number.isFinite)||bar.low>Math.min(bar.open,bar.close)||bar.high<Math.max(bar.open,bar.close)||bar.low>bar.high)return {kind:'invalid'} satisfies {kind:'invalid'};previous=time;}

 const visible=candleWindow(candles.map(bar=>({...bar,time:Number(bar.server_seconds)})),count,endTime);const first=visible[0];const last=visible[visible.length-1];if(!first||!last)return {kind:'empty'} satisfies {kind:'empty'};

 const scale=Math.max(...visible.flatMap(bar=>[Math.abs(bar.low),Math.abs(bar.high)]),...additionalPrices.map(Math.abs),1);const low=Math.min(...visible.map(bar=>bar.low/scale), ...additionalPrices.map(price=>price/scale));const high=Math.max(...visible.map(bar=>bar.high/scale), ...additionalPrices.map(price=>price/scale));const span=high-low;const y=(price:number)=>span===0?150:250-(price/scale-low)/span*200;

 const start=BigInt(first.server_seconds);const duration=BigInt(last.server_seconds)-start;const x=(time:number)=>duration===0n?420:50+Number(BigInt(time)-start)/Number(duration)*740;

 const positions=visible.map(bar=>({bar,x:x(Number(bar.server_seconds)),open:y(bar.open),close:y(bar.close),high:y(bar.high),low:y(bar.low)}));const gaps=positions.slice(1).map((position,index)=>position.x-(positions[index]?.x??position.x));const width=Math.max(.6,Math.min(10,(gaps.length?Math.min(...gaps):14)*.65));

 return {kind:'ready',positions,width,x,y,first:first.server_seconds,last:last.server_seconds,high:Math.max(...visible.map(bar=>bar.high), ...additionalPrices),low:Math.min(...visible.map(bar=>bar.low), ...additionalPrices),count:visible.length,total:candles.length} satisfies {kind:'ready';positions:typeof positions;width:number;x:typeof x;y:typeof y;first:string;last:string;high:number;low:number;count:number;total:number};

}

export function LocalCandleChart({history}: {history: LocalHistoryResult}) {

  const title = useId(), description = useId();

  const source = history.value.history.candles;

  const symbol = history.engine === 'mt5-native' ? history.value.history.symbol : history.value.history.requested_symbol;

  const timeframe = history.engine === 'mt5-native' ? history.value.history.timeframe : history.value.history.requested_timeframe;

  const revision = useRef({history, generation: 0});

  if (revision.current.history !== history) revision.current = {history, generation: revision.current.generation + 1};

  const scope = `${history.engine}:${symbol}:${timeframe}:${revision.current.generation}`;

  const [overlay, setOverlay] = useState('none'), [pane, setPane] = useState('none');

  const [overlayPeriod, setOverlayPeriod] = useState('20'), [studyPeriod, setStudyPeriod] = useState('14');

  const [visibleCount, setVisibleCount] = useState(WINDOW);
  const [anchor, setAnchor] = useState<{scope: string; time: number | null} | null>(null);
  const endTime = anchor?.scope === scope ? anchor.time : null;
  const baseGeometry = localCandleGeometry(source, [], visibleCount, endTime);

  const loadedBars = useMemo(() => source.map(bar => ({time: Number(bar.server_seconds), close: bar.close})), [source]);

  const overlayStudy = useChartStudies(baseGeometry.kind === 'ready' ? overlay : 'none', overlayPeriod, scope, loadedBars);

  const paneStudy = useChartStudies(baseGeometry.kind === 'ready' ? pane : 'none', studyPeriod, scope, loadedBars);

  const visibleBars = baseGeometry.kind === 'ready' ? baseGeometry.positions.map(position => ({time: Number(position.bar.server_seconds), close: position.bar.close})) : [];

  const visibleTimes = new Set(visibleBars.map(bar => bar.time));

  const overlayPrices = overlayStudy.results.flatMap(study => study.values.filter((value, index): value is number => value !== null && visibleTimes.has(loadedBars[index]?.time ?? NaN)));

  const geometry = localCandleGeometry(source, overlayPrices, visibleCount, endTime);

  const volume = localVolumeBars(baseGeometry.kind === 'ready' ? baseGeometry.positions.map(position => position.bar) : []);

  if (geometry.kind === 'empty') return <p>No candles were returned for this request.</p>;

  if (geometry.kind === 'invalid') return <p role="status">This history cannot be plotted safely. Review the exact broker values in the table.</p>;

  return <figure className="local-candle-chart">

    <figcaption><strong>{symbol} · {timeframe}</strong><span>{endTime === null ? 'Latest' : 'Historical'} {geometry.count} of {geometry.total} returned candles</span></figcaption>

    <div className="trading-toolbar">

      <ChartStudyControls overlay={overlay} pane={pane} overlayPeriod={overlayPeriod} studyPeriod={studyPeriod}

        setOverlay={setOverlay} setPane={setPane} setOverlayPeriod={setOverlayPeriod} setStudyPeriod={setStudyPeriod} />

    </div>

    <div className="trading-toolbar chart-navigation" role="group" aria-label="Chart navigation">
      <button disabled={visibleBars[0]?.time === loadedBars[0]?.time} onClick={() => setAnchor({scope, time: moveCandleWindow(loadedBars, visibleBars, 'older')})}>Earlier candles</button>
      <button disabled={endTime === null} onClick={() => setAnchor({scope, time: moveCandleWindow(loadedBars, visibleBars, 'newer')})}>Later candles</button>
      <button aria-pressed={endTime === null} disabled={endTime === null} onClick={() => setAnchor({scope, time: null})}>Latest candles</button>
      <label>Visible candles<input type="range" min="8" max="500" step="1" value={visibleCount} onChange={event => setVisibleCount(Number(event.target.value))} /></label>
      <span className="trading-muted" aria-live="polite">{geometry.count} visible · {geometry.total} returned</span>
    </div>
    {(overlayStudy.loading || paneStudy.loading) && <p role="status">Calculating chart studies...</p>}
    {(overlayStudy.error || paneStudy.error) && <p role="status">{overlayStudy.error || paneStudy.error}</p>}

    <svg viewBox="0 0 920 300" role="img" aria-labelledby={`${title} ${description}`}>

      <title id={title}>{symbol} broker candle history</title>

      <desc id={description}>Prices plotted against returned broker seconds. Green candles close at or above their open; red candles close below. Exact OHLC values are in the accompanying table. Candle closure and freshness are not established.</desc>

      {[50,100,150,200,250].map(y => <line key={y} className="local-candle-grid" x1="50" x2="790" y1={y} y2={y} />)}

      {geometry.positions.map(position => <g key={position.bar.server_seconds} className={position.bar.close >= position.bar.open ? 'local-candle-up' : 'local-candle-down'}>

        <title>{`Broker time ${position.bar.server_seconds}; open ${position.bar.open}; high ${position.bar.high}; low ${position.bar.low}; close ${position.bar.close}`}</title>

        <line x1={position.x} x2={position.x} y1={position.high} y2={position.low} />

        <rect x={position.x - geometry.width / 2} y={Math.min(position.open, position.close)} width={geometry.width} height={Math.max(1, Math.abs(position.open - position.close))} />

      </g>)}

      {overlayStudy.results.map((study, index) => <StudyLines key={index} study={study} loadedBars={loadedBars} bars={visibleBars} x={geometry.x} y={geometry.y} color={index === 0 ? '#e4bc70' : '#8cb9ff'} />)}

      <text x="802" y="54">{geometry.high.toPrecision(6)}</text><text x="802" y="254">{geometry.low.toPrecision(6)}</text>

      <text x="50" y="285">{geometry.first}</text><text x="790" y="285" textAnchor="end">{geometry.last}</text>

    </svg>

    {paneStudy.results.map((study, index) => <StudyPane key={index} study={study} loadedBars={loadedBars} bars={visibleBars} x={geometry.x} width={920} />)}

    {pane === 'volume' && (volume.kind === 'ready' ? <VolumePane bars={volume.bars} x={geometry.x} width={920} /> : <p role="status">Broker volume cannot be plotted exactly. Review the original returned values.</p>)}

    <p className="local-candle-note">Broker time · returned history</p>

  </figure>;

}

function localVolumeBars(candles: readonly Bar[]) {

  const bars: {time: number; open: number; close: number; volume: number}[] = [];

  for (const bar of candles) {

    const raw = 'tick_volume' in bar ? bar.tick_volume : bar.volume_units;

    if (!/^(0|[1-9]\d*)$/.test(raw) || raw.length > 20 || BigInt(raw) > BigInt(Number.MAX_SAFE_INTEGER)) return {kind: 'unavailable'} satisfies {kind: 'unavailable'};

    bars.push({time: Number(bar.server_seconds), open: bar.open, close: bar.close, volume: Number(raw)});

  }

  return {kind: 'ready', bars} satisfies {kind: 'ready'; bars: typeof bars};

}

