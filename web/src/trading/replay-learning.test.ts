import { describe, expect, it } from 'vitest';
import { analyzeTradeReplay, computeEma, computeSessionVwap, type ReplayBarLike } from './replay-learning';
import type { TradeReview } from './trade-replay';

function makeBars(): ReplayBarLike[] {
  const out: ReplayBarLike[] = [];
  const base = 1_700_000_000;
  // 20 flat lead-in bars at 100
  for (let i = 0; i < 20; i++) {
    out.push({ time: base + i * 300, open: 100, high: 101, low: 99, close: 100, volume: 10 });
  }
  // Entry at 20: dips to 97 (hits stop at 97.5 on bar 22), then rips to 112 on bar 30!
  out.push({ time: base + 20 * 300, open: 100, high: 100.5, low: 99, close: 99.2, volume: 12 });
  out.push({ time: base + 21 * 300, open: 99.2, high: 99.5, low: 97.2, close: 97.5, volume: 20 }); // exit
  for (let i = 22; i < 35; i++) {
    const px = 98 + (i - 21) * 1.4;
    out.push({ time: base + i * 300, open: px - 0.5, high: px + 1.0, low: px - 0.8, close: px, volume: 15 });
  }
  return out;
}

describe('replay-learning', () => {
  it('computes point-in-time EMA and VWAP without lookahead', () => {
    const bars = makeBars();
    const ema5 = computeEma(bars.slice(0, 22), 5);
    const vwap = computeSessionVwap(bars.slice(0, 22));
    expect(ema5.length).toBe(18);
    expect(vwap.length).toBe(22);
  });

  it('detects stop-hunt reversal and missed structural setups', () => {
    const bars = makeBars();
    const review: TradeReview = {
      symbol: 'XAUUSD',
      isBuy: true,
      openTime: bars[20]!.time,
      closeTime: bars[21]!.time,
      entry: 100,
      exit: 97.5,
      stop: 97.5,
      targets: [106],
      marks: [],
      net: -50,
    };
    const events = [
      { kind: 'bos', direction: 'bullish', index: 22, known_at: 24, price: 102, bottom: 100 },
    ] as unknown as Parameters<typeof analyzeTradeReplay>[4];

    const summary = analyzeTradeReplay(bars, review, 20, 21, events);
    expect(summary).not.toBeNull();
    expect(summary!.possibleStopHunt).toBe(true);
    expect(summary!.leftOnTablePts).toBeGreaterThan(10);
    expect(summary!.missedSetups.length).toBe(1);
    expect(summary!.missedSetups[0]!.index).toBe(24);
  });
});
