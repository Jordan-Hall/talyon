import {useEffect, useState} from 'react';
import {computeChartStudy, studyKindDecoder, type ChartStudy} from '../wasm/studies';

type StudyBars = readonly {time: number}[];
function studySegments(study: ChartStudy, loadedBars: StudyBars, bars: StudyBars, part: number, x: (time: number) => number, y: (value: number) => number): string[] {
  const samples = new Map(loadedBars.map((bar, index) => [bar.time, study.values[part * loadedBars.length + index]]));
  const paths: string[] = []; let path = '';
  for (const bar of bars) {
    const value = samples.get(bar.time);
    if (value === null || value === undefined) { if (path) paths.push(path); path = ''; continue; }
    path += `${path ? ' L' : 'M'}${x(bar.time)},${y(value)}`;
  }
  if (path) paths.push(path);
  return paths;
}
export function StudyLines({study, loadedBars, bars, x, y, color}: {study: ChartStudy; loadedBars: StudyBars; bars: StudyBars; x: (time: number) => number; y: (value: number) => number; color?: string}) {
  return <g aria-label={`${study.kind.toUpperCase()} study`}>
    {Array.from({length: study.kind === 'macd' ? 2 : 1}, (_, part) => studySegments(study, loadedBars, bars, part, x, y).map((path, index) => <path key={`${part}:${index}`} d={path} fill="none" stroke={color ?? ['var(--chart-accent)', 'var(--chart-ema50)'][part]} strokeWidth="1.5" />))}
  </g>;
}
export function StudyPane({study, loadedBars, bars, x, width}: {study: ChartStudy; loadedBars: StudyBars; bars: StudyBars; x: (time: number) => number; width: number}) {
  const visibleTimes = new Set(bars.map(bar => bar.time));
  const values = study.values.filter((value, index): value is number => value !== null && visibleTimes.has(loadedBars[index % loadedBars.length]?.time ?? -1));
  const low = study.kind === 'rsi' ? 0 : Math.min(0, ...values);
  const high = study.kind === 'rsi' ? 100 : Math.max(0, ...values);
  const y = (value: number) => 15 + (high - value) / (high - low || 1) * 90;
  return <svg viewBox={`0 0 ${width} 120`} className="trading-chart" role="img" aria-label={`${study.kind.toUpperCase()} study pane`}>
    <text x="5" y="12" fill="currentColor" fontSize="11">{study.kind.toUpperCase()}{study.kind === 'macd' ? ' · line / signal / histogram' : ''}</text>
    {(study.kind === 'rsi' ? [30, 70] : [0]).map(level => <g key={level}><line x1="0" x2={width} y1={y(level)} y2={y(level)} stroke="var(--chart-axis-text)" strokeDasharray="3 5" /><text x="5" y={y(level) - 2} fill="currentColor" fontSize="10">{level}</text></g>)}
    {study.kind === 'macd' && loadedBars.map((bar, index) => {
      const value = study.values[2 * loadedBars.length + index];
      return visibleTimes.has(bar.time) && value !== null && value !== undefined
        ? <rect key={bar.time} x={x(bar.time) - width / Math.max(1, bars.length) * 0.3} width={width / Math.max(1, bars.length) * 0.6} y={Math.min(y(0), y(value))} height={Math.abs(y(value) - y(0))} fill={value >= 0 ? 'var(--chart-up)' : 'var(--chart-down)'} opacity=".6" /> : null;
    })}
    <StudyLines study={study} loadedBars={loadedBars} bars={bars} x={x} y={y} />
  </svg>;
}

export function useChartStudies(selection: string, periodText: string, scope: string, bars: readonly {close: number}[]) {
  const key = `${scope}:${selection}:${periodText}`;
  const [state, setState] = useState<{key: string; results: ChartStudy[]; error: string} | null>(null);
  useEffect(() => {
    let active = true;
    if (selection === 'none' || selection === 'volume' || !bars.length) return;
    const period = selection === 'macd' ? 14 : Number(periodText);
    if (!Number.isInteger(period) || period < 1 || period > 500) {
      setState({key, results: [], error: 'Choose a whole study period from 1 to 500.'});
      return;
    }
    const closes = bars.map(bar => bar.close);
    const calculate = async (): Promise<ChartStudy[]> => {
      if (selection !== 'bollinger') return [await computeChartStudy(studyKindDecoder(selection, 'study'), period, closes)];
      const [mean, deviation] = await Promise.all([computeChartStudy('sma', period, closes), computeChartStudy('stddev', period, closes)]);
      return [mean, ...[-2, 2].map(multiplier => ({kind: mean.kind, values: mean.values.map((value, index) => {
        const spread = deviation.values[index];
        return value === null || spread === null || spread === undefined ? null : value + multiplier * spread;
      })}))];
    };
    void calculate().then(results => {if (active) setState({key, results, error: ''});})
      .catch(() => {if (active) setState({key, results: [], error: 'The local chart study could not be calculated.'});});
    return () => {active = false;};
  }, [key, bars]);
  const requested = selection !== 'none' && selection !== 'volume' && bars.length > 0;
  return state?.key === key && requested ? {...state, loading: false} : {results: [], error: '', loading: requested};
}
export function VolumePane({bars, x, width}: {bars: readonly {time: number; open: number; close: number; volume: number}[]; x: (time: number) => number; width: number}) {
  const maximum = Math.max(1, ...bars.map(bar => bar.volume));
  const columnWidth = width / Math.max(1, bars.length) * 0.6;
  return <svg viewBox={`0 0 ${width} 120`} className="trading-chart" role="img" aria-label="Volume study pane">
    <text x="5" y="12" fill="currentColor" fontSize="11">Broker volume</text>
    {bars.map(bar => <rect key={bar.time} x={x(bar.time) - columnWidth / 2} y={105 - bar.volume / maximum * 90} width={columnWidth} height={bar.volume / maximum * 90} fill={bar.close >= bar.open ? 'var(--chart-up)' : 'var(--chart-down)'} opacity=".7"><title>{bar.volume}</title></rect>)}
  </svg>;
}

export function ChartStudyControls({overlay, pane, overlayPeriod, studyPeriod, setOverlay, setPane, setOverlayPeriod, setStudyPeriod}: {
  overlay: string; pane: string; overlayPeriod: string; studyPeriod: string;
  setOverlay: (value: string) => void; setPane: (value: string) => void;
  setOverlayPeriod: (value: string) => void; setStudyPeriod: (value: string) => void;
}) {
  return <>
        <label>Price overlay<select value={overlay} onChange={event => setOverlay(event.target.value)}>
          <option value="none">None</option><option value="ema">EMA</option><option value="sma">SMA</option><option value="bollinger">Bollinger bands</option>
        </select></label>
        <label>Study pane<select value={pane} onChange={event => setPane(event.target.value)}>
          <option value="none">None</option><option value="rsi">RSI</option><option value="macd">MACD</option><option value="stddev">Standard deviation</option><option value="volume">Volume</option>
        </select></label>
        {overlay !== 'none' && <label>Overlay period<input type="number" min="1" max="500" step="1" value={overlayPeriod} onChange={event => setOverlayPeriod(event.target.value)} /></label>}
        {(pane === 'rsi' || pane === 'stddev') && <label>Study period<input type="number" min="1" max="500" step="1" value={studyPeriod} onChange={event => setStudyPeriod(event.target.value)} /></label>}
        {overlay === 'bollinger' && <span>Band width 2 standard deviations</span>}
        {pane === 'macd' && <span>MACD 12 / 26 / 9</span>}
  </>;
}
