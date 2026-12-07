import type {barDecoder} from '../api/trading';
type Candle = ReturnType<typeof barDecoder>;
export const MAX_STORED_CANDLES = 5000;

export function mergeCandles(existing: readonly Candle[], incoming: readonly Candle[]): Candle[] {
  const candles = new Map(existing.map(candle => [candle.time, candle]));
  for (const candle of incoming) candles.set(candle.time, candle);
  return [...candles.values()].sort((left, right) => left.time - right.time).slice(-MAX_STORED_CANDLES);
}

export function candleWindow<T extends {time: number}>(candles: readonly T[], count: number, endTime: number | null): T[] {
  const size = Math.min(500, Math.max(8, Math.round(count)));
  const end = endTime === null ? candles.length : candles.findLastIndex(candle => candle.time <= endTime) + 1;
  return candles.slice(Math.max(0, end - size), end);
}

export function moveCandleWindow<T extends {time: number}>(candles: readonly T[], visible: readonly T[], direction: 'older' | 'newer'): number | null {
  const last = visible.at(-1);
  if (!last) return null;
  const current = candles.findIndex(candle => candle.time === last.time);
  const step = Math.max(1, Math.floor(visible.length / 2));
  const target = Math.max(Math.min(visible.length - 1, candles.length - 1), Math.min(candles.length - 1, current + (direction === 'older' ? -step : step)));
  return target >= candles.length - 1 ? null : candles[target]?.time ?? null;
}
