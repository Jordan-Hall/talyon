/** Pure charting math shared by UnifiedChart and tests (zero DOM dependencies). */

export interface CandleBar {
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume?: number;
}

export type ChartStyle =
  | "candles"
  | "hollow"
  | "heikin_ashi"
  | "bars"
  | "line"
  | "area"
  | "renko"
  | "range"
  | "tpo";

export type ScaleMode = "linear" | "log" | "percent" | "indexed100" | "inverted";

export type DrawingTool =
  | "move"
  | "trend_line"
  | "hline"
  | "ray"
  | "rect"
  | "fib"
  | "long_position"
  | "short_position"
  | "measure"
  | "hray"
  | "vline"
  | "channel"
  | "arrow"
  | "ellipse"
  | "path"
  | "text"
  | "price_range"
  | "fib_ext"
  | "anchored_vwap"
  | "frvp";

export interface ChartDrawing {
  id: string;
  tool: Exclude<DrawingTool, "move">;
  points: { time: number; price: number }[];
  color: string;
  /** The words of a text note. */
  text?: string;
}

export interface RiskRewardCalc {
  isLong: boolean;
  entry: number;
  stop: number;
  target: number;
  riskPrice: number;
  rewardPrice: number;
  rrRatio: number;
  suggestedLots: number;
}

export function computeHeikinAshi(bars: CandleBar[]): CandleBar[] {
  const first = bars[0];
  if (!first) return [];
  const out: CandleBar[] = [];
  let prevOpen = (first.open + first.close) * 0.5;
  let prevClose = (first.open + first.high + first.low + first.close) * 0.25;
  for (let i = 0; i < bars.length; i++) {
    const b = bars[i]!;
    const close = (b.open + b.high + b.low + b.close) * 0.25;
    const open = i === 0 ? prevOpen : (prevOpen + prevClose) * 0.5;
    const high = Math.max(b.high, open, close);
    const low = Math.min(b.low, open, close);
    out.push({ time: b.time, open, high, low, close, volume: b.volume ?? 0 });
    prevOpen = open;
    prevClose = close;
  }
  return out;
}

function autoBrickSize(bars: CandleBar[]): number {
  const slice = bars.slice(-100);
  const ranges = slice.map((b) => Math.max(0, b.high - b.low)).sort((a, b) => a - b);
  const med = ranges[Math.floor(ranges.length / 2)] ?? 1;
  return Math.max(1e-6, med * 0.75);
}

export function computeRenko(bars: CandleBar[], brickSize = 0): CandleBar[] {
  const first = bars[0];
  if (!first) return [];
  const brick = brickSize > 0 && Number.isFinite(brickSize) ? brickSize : autoBrickSize(bars);
  const out: CandleBar[] = [];
  let ref = Math.floor(first.close / brick) * brick;
  for (const b of bars) {
    let guard = 0;
    while (b.close >= ref + brick && guard < 200) {
      const next = ref + brick;
      out.push({ time: b.time, open: ref, high: next, low: ref, close: next, volume: b.volume ?? 0 });
      ref = next;
      guard++;
    }
    while (b.close <= ref - brick && guard < 200) {
      const next = ref - brick;
      out.push({ time: b.time, open: ref, high: ref, low: next, close: next, volume: b.volume ?? 0 });
      ref = next;
      guard++;
    }
  }
  return out;
}

export function computeRangeBars(bars: CandleBar[], rangeSize = 0): CandleBar[] {
  const first = bars[0];
  if (!first) return [];
  const span = rangeSize > 0 && Number.isFinite(rangeSize) ? rangeSize : autoBrickSize(bars) * 1.5;
  const out: CandleBar[] = [];
  let o = first.open, h = first.high, l = first.low, t = first.time, v = 0;
  for (const b of bars) {
    h = Math.max(h, b.high);
    l = Math.min(l, b.low);
    v += b.volume ?? 0;
    if (h - l >= span) {
      out.push({ time: t, open: o, high: h, low: l, close: b.close, volume: v });
      o = b.close; h = o; l = o; t = b.time; v = 0;
    }
  }
  const last = bars[bars.length - 1]!;
  if (out.length === 0 || h > l) {
    out.push({ time: t, open: o, high: h, low: l, close: last.close, volume: v });
  }
  return out;
}

export function priceToY(
  price: number,
  minP: number,
  maxP: number,
  height: number,
  scaleMode: ScaleMode,
): number {
  if (scaleMode === "log" && price > 0 && minP > 0 && maxP > minP) {
    const lMin = Math.log(minP);
    const lMax = Math.log(maxP);
    return height - ((Math.log(price) - lMin) / (lMax - lMin)) * height;
  }
  const span = maxP > minP ? maxP - minP : 1;
  if (scaleMode === "inverted") {
    return ((price - minP) / span) * height;
  }
  return height - ((price - minP) / span) * height;
}

export function yToPrice(
  y: number,
  minP: number,
  maxP: number,
  height: number,
  scaleMode: ScaleMode,
): number {
  if (scaleMode === "log" && minP > 0 && maxP > minP) {
    const lMin = Math.log(minP);
    const lMax = Math.log(maxP);
    return Math.exp(lMin + ((height - y) / height) * (lMax - lMin));
  }
  if (scaleMode === "inverted") {
    return minP + (y / height) * (maxP - minP);
  }
  return minP + ((height - y) / height) * (maxP - minP);
}

/** Format an axis label for the active ScaleMode (Percent %, Indexed 100, or standard price). */
export function formatScaleLabel(
  price: number,
  basePrice: number,
  scaleMode: ScaleMode,
  fallbackText: string,
): string {
  const anchor = Math.abs(basePrice) > 1e-12 ? basePrice : 1;
  if (scaleMode === "percent") {
    const pct = ((price - anchor) / anchor) * 100;
    return `${pct >= 0 ? "+" : ""}${pct.toFixed(2)}%`;
  }
  if (scaleMode === "indexed100") {
    return ((price / anchor) * 100).toFixed(2);
  }
  return fallbackText;
}

export function computeRiskReward(
  isLong: boolean,
  entry: number,
  stop: number,
  target: number,
  balance = 10_000,
  riskPct = 1.0,
  tickSize = 0.01,
  tickValue = 1.0,
): RiskRewardCalc {
  const riskPrice = Math.abs(entry - stop);
  const rewardPrice = Math.abs(target - entry);
  const rrRatio = riskPrice > 1e-9 ? rewardPrice / riskPrice : 0;
  const lossPerLot = tickSize > 0 ? (riskPrice / tickSize) * tickValue : 0;
  const riskCash = Math.max(0, (balance * riskPct) / 100);
  const rawLots = lossPerLot > 1e-9 ? riskCash / lossPerLot : 0.01;
  const suggestedLots = Math.max(0.01, Math.floor(rawLots * 100) / 100);
  return { isLong, entry, stop, target, riskPrice, rewardPrice, rrRatio, suggestedLots };
}

export function computeSMA(bars: readonly CandleBar[], period: number): (number | null)[] {
  const out: (number | null)[] = new Array(bars.length).fill(null);
  if (period < 1) return out;
  let sum = 0;
  for (let i = 0; i < bars.length; i++) {
    sum += bars[i]!.close;
    if (i >= period) sum -= bars[i - period]!.close;
    if (i >= period - 1) out[i] = sum / period;
  }
  return out;
}

export function computeEMA(bars: readonly CandleBar[], period: number): (number | null)[] {
  const out: (number | null)[] = new Array(bars.length).fill(null);
  if (period < 1 || bars.length === 0) return out;
  const k = 2 / (period + 1);
  let ema: number | null = null;
  let seedSum = 0;
  for (let i = 0; i < bars.length; i++) {
    const c = bars[i]!.close;
    if (ema === null) {
      seedSum += c;
      if (i === period - 1) {
        ema = seedSum / period;
        out[i] = ema;
      }
    } else {
      ema = c * k + ema * (1 - k);
      out[i] = ema;
    }
  }
  return out;
}

export function computeBollinger(
  bars: readonly CandleBar[],
  period = 20,
  mult = 2,
): { mid: (number | null)[]; upper: (number | null)[]; lower: (number | null)[] } {
  const mid = computeSMA(bars, period);
  const upper: (number | null)[] = new Array(bars.length).fill(null);
  const lower: (number | null)[] = new Array(bars.length).fill(null);
  for (let i = period - 1; i < bars.length; i++) {
    const m = mid[i];
    if (m === null || m === undefined) continue;
    let sq = 0;
    for (let j = i - period + 1; j <= i; j++) {
      const d = bars[j]!.close - m;
      sq += d * d;
    }
    const sd = Math.sqrt(sq / period);
    upper[i] = m + mult * sd;
    lower[i] = m - mult * sd;
  }
  return { mid, upper, lower };
}

export function computeVWAP(bars: readonly CandleBar[]): (number | null)[] {
  const out: (number | null)[] = new Array(bars.length).fill(null);
  let curDay = -1;
  let cumPV = 0;
  let cumV = 0;
  for (let i = 0; i < bars.length; i++) {
    const b = bars[i]!;
    const day = Math.floor(b.time / 86400);
    if (day !== curDay) {
      curDay = day;
      cumPV = 0;
      cumV = 0;
    }
    const typical = (b.high + b.low + b.close) / 3;
    const vol = b.volume ?? 0;
    cumPV += typical * vol;
    cumV += vol;
    out[i] = cumV > 0 ? cumPV / cumV : null;
  }
  return out;
}

export function computeATR(bars: readonly CandleBar[], period = 14): (number | null)[] {
  const out: (number | null)[] = new Array(bars.length).fill(null);
  if (period < 1 || bars.length === 0) return out;
  let atr: number | null = null;
  let trSum = 0;
  for (let i = 0; i < bars.length; i++) {
    const b = bars[i]!;
    const prevClose = i > 0 ? bars[i - 1]!.close : b.open;
    const tr = Math.max(b.high - b.low, Math.abs(b.high - prevClose), Math.abs(b.low - prevClose));
    if (atr === null) {
      trSum += tr;
      if (i === period - 1) {
        atr = trSum / period;
        out[i] = atr;
      }
    } else {
      atr = (atr * (period - 1) + tr) / period;
      out[i] = atr;
    }
  }
  return out;
}

export function computeSuperTrend(
  bars: readonly CandleBar[],
  period = 10,
  mult = 3,
): { value: number | null; dir: 1 | -1 }[] {
  const atr = computeATR(bars, period);
  const out: { value: number | null; dir: 1 | -1 }[] = new Array(bars.length);
  let upperBand = 0;
  let lowerBand = 0;
  let dir: 1 | -1 = 1;
  for (let i = 0; i < bars.length; i++) {
    const a = atr[i];
    const b = bars[i]!;
    if (a === null || a === undefined) {
      out[i] = { value: null, dir: 1 };
      continue;
    }
    const hl2 = (b.high + b.low) / 2;
    const basicUpper = hl2 + mult * a;
    const basicLower = hl2 - mult * a;
    if (i === period - 1 || out[i - 1]?.value === null) {
      upperBand = basicUpper;
      lowerBand = basicLower;
      dir = b.close >= hl2 ? 1 : -1;
    } else {
      const prevClose = bars[i - 1]!.close;
      upperBand = basicUpper < upperBand || prevClose > upperBand ? basicUpper : upperBand;
      lowerBand = basicLower > lowerBand || prevClose < lowerBand ? basicLower : lowerBand;
      if (dir === 1 && b.close < lowerBand) dir = -1;
      else if (dir === -1 && b.close > upperBand) dir = 1;
    }
    out[i] = { value: dir === 1 ? lowerBand : upperBand, dir };
  }
  return out;
}

export function computeRSI(bars: readonly CandleBar[], period = 14): (number | null)[] {
  const out: (number | null)[] = new Array(bars.length).fill(null);
  if (period < 1 || bars.length <= period) return out;
  let gainSum = 0;
  let lossSum = 0;
  for (let i = 1; i <= period; i++) {
    const d = bars[i]!.close - bars[i - 1]!.close;
    if (d > 0) gainSum += d;
    else lossSum -= d;
  }
  let avgGain = gainSum / period;
  let avgLoss = lossSum / period;
  out[period] = avgLoss === 0 ? 100 : 100 - 100 / (1 + avgGain / avgLoss);
  for (let i = period + 1; i < bars.length; i++) {
    const d = bars[i]!.close - bars[i - 1]!.close;
    const gain = d > 0 ? d : 0;
    const loss = d < 0 ? -d : 0;
    avgGain = (avgGain * (period - 1) + gain) / period;
    avgLoss = (avgLoss * (period - 1) + loss) / period;
    out[i] = avgLoss === 0 ? 100 : 100 - 100 / (1 + avgGain / avgLoss);
  }
  return out;
}

export function computeMACD(
  bars: readonly CandleBar[],
  fast = 12,
  slow = 26,
  signalPeriod = 9,
): { line: (number | null)[]; signal: (number | null)[]; hist: (number | null)[] } {
  const emaFast = computeEMA(bars, fast);
  const emaSlow = computeEMA(bars, slow);
  const line: (number | null)[] = bars.map((_, i) => {
    const f = emaFast[i];
    const s = emaSlow[i];
    return f !== null && f !== undefined && s !== null && s !== undefined ? f - s : null;
  });
  const signal: (number | null)[] = new Array(bars.length).fill(null);
  const hist: (number | null)[] = new Array(bars.length).fill(null);
  const k = 2 / (signalPeriod + 1);
  let seedSum = 0;
  let seedCount = 0;
  let sig: number | null = null;
  for (let i = 0; i < bars.length; i++) {
    const v = line[i];
    if (v === null || v === undefined) continue;
    if (sig === null) {
      seedSum += v;
      seedCount++;
      if (seedCount === signalPeriod) {
        sig = seedSum / signalPeriod;
        signal[i] = sig;
        hist[i] = v - sig;
      }
    } else {
      sig = v * k + sig * (1 - k);
      signal[i] = sig;
      hist[i] = v - sig;
    }
  }
  return { line, signal, hist };
}

export interface SessionLevels {
  pdh: number | null;
  pdl: number | null;
  dayOpen: number | null;
  dayHigh: number | null;
  dayLow: number | null;
}

export function computeSessionLevels(bars: readonly CandleBar[]): SessionLevels {
  if (bars.length === 0) return { pdh: null, pdl: null, dayOpen: null, dayHigh: null, dayLow: null };
  const lastDay = Math.floor(bars[bars.length - 1]!.time / 86400);
  let pdh = -Infinity, pdl = Infinity, hasPrev = false;
  let dayOpen: number | null = null, dayHigh = -Infinity, dayLow = Infinity;
  let prevDay = -1;
  for (let i = bars.length - 1; i >= 0; i--) {
    const d = Math.floor(bars[i]!.time / 86400);
    if (d < lastDay) { prevDay = d; break; }
  }
  for (const b of bars) {
    const d = Math.floor(b.time / 86400);
    if (d === lastDay) {
      if (dayOpen === null) dayOpen = b.open;
      if (b.high > dayHigh) dayHigh = b.high;
      if (b.low < dayLow) dayLow = b.low;
    } else if (prevDay >= 0 && d === prevDay) {
      hasPrev = true;
      if (b.high > pdh) pdh = b.high;
      if (b.low < pdl) pdl = b.low;
    }
  }
  return {
    pdh: hasPrev ? pdh : null,
    pdl: hasPrev ? pdl : null,
    dayOpen,
    dayHigh: Number.isFinite(dayHigh) ? dayHigh : null,
    dayLow: Number.isFinite(dayLow) ? dayLow : null,
  };
}
