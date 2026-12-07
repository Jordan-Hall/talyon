import {expect, it} from 'vitest';
import {candleWindow, mergeCandles, moveCandleWindow, MAX_STORED_CANDLES} from './chart-window';
const candle = (time: number, close = 10) => ({time, open: 10, high: 11, low: 9, close, volume: 1});

it('retains loaded history and reconciles overlapping live candles in timestamp order', () => {
  const history = mergeCandles([candle(20), candle(30)], [candle(10), candle(20), candle(5)]);
  expect(history.map(value => value.time)).toEqual([5, 10, 20, 30]);
  const live = mergeCandles(history, [candle(30, 10.5), candle(40)]);
  expect(live.map(value => value.time)).toEqual([5, 10, 20, 30, 40]);
  expect(live.find(value => value.time === 30)?.close).toBe(10.5);
  const bounded = mergeCandles([], Array.from({length: MAX_STORED_CANDLES + 1}, (_, index) => candle(index)));
  expect(bounded).toHaveLength(MAX_STORED_CANDLES);
  expect(bounded[0]?.time).toBe(1);
});

it('keeps a historical viewport anchored while live candles arrive and bounds zoom', () => {
  const candles = Array.from({length: 700}, (_, index) => candle(index));
  const live = candleWindow(candles, 100, null);
  const anchor = moveCandleWindow(candles, live, 'older');
  const historical = candleWindow(candles, 100, anchor);
  expect(historical.at(-1)?.time).toBe(649);
  expect(candleWindow([...candles, candle(700)], 100, anchor)).toEqual(historical);
  expect(candleWindow(candles, 1, null)).toHaveLength(8);
  expect(candleWindow(candles, 1000, null)).toHaveLength(500);
  expect(moveCandleWindow(candles, historical, 'newer')).toBeNull();
});
