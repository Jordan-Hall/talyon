import type { StructureEvent } from '../wasm/structure';
import type { TradeReview } from './trade-replay';

export interface ReplayBarLike {
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume?: number;
}

export interface PointValue {
  time: number;
  value: number;
}

export interface MissedSetup {
  index: number;
  time: number;
  kind: string;
  direction: 'bullish' | 'bearish';
  price: number;
  followThroughPts: number;
  label: string;
}

export interface ReplayLearningSummary {
  /** Worst move against entry while trade was open (price points >= 0). */
  maePts: number;
  /** Best move in trade direction while trade was open (price points >= 0). */
  mfePts: number;
  /** Fraction of MFE actually captured at exit (0..100%). */
  exitCapturePct: number;
  /** Extra move in trade direction AFTER exit (positive = left on table). */
  leftOnTablePts: number;
  /** Move against trade direction AFTER exit (positive = exit avoided reversal). */
  avoidedReversalPts: number;
  /** True when trade lost near stop and price then reversed strongly in original direction. */
  possibleStopHunt: boolean;
  stopHuntReversalPts: number;
  /** Plain-English takeaway tailored to this trade. */
  lesson: string;
  /** High-follow-through structural setups in the same window outside the open trade. */
  missedSetups: MissedSetup[];
}

/** Point-in-time Exponential Moving Average computed strictly up to `bars.length` (no lookahead). */
export function computeEma(bars: readonly ReplayBarLike[], period: number): PointValue[] {
  if (bars.length < period || period < 1) return [];
  const k = 2 / (period + 1);
  let sum = 0;
  for (let i = 0; i < period; i++) sum += bars[i]!.close;
  let ema = sum / period;
  const out: PointValue[] = [{ time: bars[period - 1]!.time, value: ema }];
  for (let i = period; i < bars.length; i++) {
    ema = bars[i]!.close * k + ema * (1 - k);
    out.push({ time: bars[i]!.time, value: ema });
  }
  return out;
}

/** Point-in-time daily-anchored VWAP (falls back to equal weight when broker bars lack tick volume). */
export function computeSessionVwap(bars: readonly ReplayBarLike[]): PointValue[] {
  if (bars.length === 0) return [];
  const out: PointValue[] = [];
  let curDay = -1;
  let pvSum = 0;
  let vSum = 0;
  for (const b of bars) {
    const day = Math.floor(b.time / 86_400);
    if (day !== curDay) {
      curDay = day;
      pvSum = 0;
      vSum = 0;
    }
    const typical = (b.high + b.low + b.close) / 3;
    const vol = b.volume && b.volume > 0 ? b.volume : Math.max(1e-6, b.high - b.low);
    pvSum += typical * vol;
    vSum += vol;
    out.push({ time: b.time, value: vSum > 0 ? pvSum / vSum : typical });
  }
  return out;
}

function estimateAtr(bars: readonly ReplayBarLike[], period = 14): number {
  if (bars.length === 0) return 0;
  const n = Math.min(bars.length, period);
  let sum = 0;
  for (let i = Math.max(0, bars.length - n); i < bars.length; i++) {
    const b = bars[i]!;
    const prevClose = i > 0 ? bars[i - 1]!.close : b.open;
    const tr = Math.max(b.high - b.low, Math.abs(b.high - prevClose), Math.abs(b.low - prevClose));
    sum += tr;
  }
  return sum / n;
}

/**
 * Post-trade replay analysis:
 *   - Adverse heat (MAE) & peak gain (MFE) during the trade
 *   - What happened after exit ("left on table" vs "good exit before reversal")
 *   - Stop-hunt detection (stopped out then reversed in trade direction)
 *   - Missed high-follow-through structural setups in the same chart window
 */
export function analyzeTradeReplay(
  bars: readonly ReplayBarLike[],
  review: TradeReview,
  entryIndex: number | null,
  exitIndex: number | null,
  events: readonly StructureEvent[],
  /** The market's own decimals; guessed from its price when they are not known. */
  digits: number = distanceDecimals(review.entry),
): ReplayLearningSummary | null {
  if (bars.length === 0 || entryIndex === null || entryIndex < 0 || entryIndex >= bars.length) {
    return null;
  }
  const endIdx = exitIndex !== null && exitIndex >= entryIndex ? Math.min(exitIndex, bars.length - 1) : bars.length - 1;
  const dir = review.isBuy ? 1 : -1;
  const entry = review.entry;
  const exitPx = review.exit ?? bars[endIdx]!.close;

  let maePts = 0;
  let mfePts = 0;
  for (let i = entryIndex; i <= endIdx; i++) {
    const b = bars[i]!;
    if (review.isBuy) {
      maePts = Math.max(maePts, Math.max(0, entry - b.low));
      mfePts = Math.max(mfePts, Math.max(0, b.high - entry));
    } else {
      maePts = Math.max(maePts, Math.max(0, b.high - entry));
      mfePts = Math.max(mfePts, Math.max(0, entry - b.low));
    }
  }
  const realizedPts = (exitPx - entry) * dir;
  const exitCapturePct = mfePts > 1e-9 ? Math.max(0, Math.min(100, (realizedPts / mfePts) * 100)) : 0;

  // Inspect up to 30 bars after exit for continuation or reversal
  let leftOnTablePts = 0;
  let avoidedReversalPts = 0;
  let postBestFromEntry = 0;
  const postEnd = Math.min(bars.length - 1, endIdx + 30);
  for (let i = endIdx + 1; i <= postEnd; i++) {
    const b = bars[i]!;
    if (review.isBuy) {
      leftOnTablePts = Math.max(leftOnTablePts, Math.max(0, b.high - exitPx));
      avoidedReversalPts = Math.max(avoidedReversalPts, Math.max(0, exitPx - b.low));
      postBestFromEntry = Math.max(postBestFromEntry, Math.max(0, b.high - entry));
    } else {
      leftOnTablePts = Math.max(leftOnTablePts, Math.max(0, exitPx - b.low));
      avoidedReversalPts = Math.max(avoidedReversalPts, Math.max(0, b.high - exitPx));
      postBestFromEntry = Math.max(postBestFromEntry, Math.max(0, entry - b.low));
    }
  }

  const atr = Math.max(1e-6, estimateAtr(bars.slice(0, endIdx + 1)));
  const lostTrade = (review.net !== null ? review.net < 0 : realizedPts < 0);
  const possibleStopHunt = lostTrade && postBestFromEntry >= Math.max(atr * 1.2, maePts * 1.25);

  // Scan structural setups (BOS / CHoCH / Order Block) outside the active trade that ran >= 1.5 ATR
  const missedSetups: MissedSetup[] = [];
  for (const ev of events) {
    if (ev.kind !== 'bos' && ev.kind !== 'choch' && ev.kind !== 'order_block') continue;
    const idx = ev.known_at;
    if (idx < 0 || idx >= bars.length - 4) continue;
    // Skip events right inside the user's own open trade window
    if (idx >= Math.max(0, entryIndex - 2) && idx <= endIdx + 1) continue;
    const startPx = bars[idx]!.close;
    const lookEnd = Math.min(bars.length - 1, idx + 15);
    let bestMove = 0;
    for (let j = idx + 1; j <= lookEnd; j++) {
      const b = bars[j]!;
      const move = ev.direction === 'bullish' ? b.high - startPx : startPx - b.low;
      if (move > bestMove) bestMove = move;
    }
    if (bestMove >= atr * 1.5) {
      const kindLabel = ev.kind === 'bos' ? 'Break of structure' : ev.kind === 'choch' ? 'Change of character' : 'Order block';
      const dirLabel = ev.direction === 'bullish' ? '▲ Buy' : '▼ Sell';
      missedSetups.push({
        index: idx,
        time: bars[idx]!.time,
        kind: ev.kind,
        direction: ev.direction,
        price: startPx,
        followThroughPts: bestMove,
        label: `${dirLabel} ${kindLabel}`,
      });
    }
  }
  missedSetups.sort((a, b) => b.followThroughPts - a.followThroughPts);
  const topMissed = missedSetups.slice(0, 3);

  const far = (v: number) => v.toFixed(digits);
  const kept = `${exitCapturePct.toFixed(0)}%`;
  let lesson: string;
  if (possibleStopHunt) {
    lesson = `You were taken out at a loss, then price went ${far(postBestFromEntry)} your way. A wider stop, or waiting for the sweep first, could have kept you in.`;
  } else if (!lostTrade && leftOnTablePts > Math.max(atr * 1.2, Math.abs(realizedPts) * 0.6)) {
    lesson = `Price ran ${far(leftOnTablePts)} further your way after you got out. Leaving part of the trade on with a trailing stop would have caught some of it.`;
  } else if (!lostTrade && avoidedReversalPts > atr) {
    lesson = `Good exit. You kept ${kept} of the best move, then price turned ${far(avoidedReversalPts)} against you.`;
  } else if (lostTrade && mfePts >= atr * 1.2) {
    lesson = `This trade was ${far(mfePts)} in profit before it lost. Moving the stop to breakeven on the way would have protected it.`;
  } else {
    const went = `It went ${far(mfePts)} your way at best and ${far(maePts)} against you.`;
    lesson = lostTrade ? went : `${went} You kept ${kept} of the best move.`;
  }

  return {
    maePts,
    mfePts,
    exitCapturePct,
    leftOnTablePts,
    avoidedReversalPts,
    possibleStopHunt,
    stopHuntReversalPts: postBestFromEntry,
    lesson,
    missedSetups: topMissed,
  };
}

/** Decimals that keep a distance readable: 0.00025 on EURUSD, 1.250 on USDJPY, 12.40 on gold. */
export function distanceDecimals(price: number): number {
  return price < 20 ? 5 : price < 500 ? 3 : 2;
}
