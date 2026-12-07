import { array, bool, decodeJson, nullable, num, object, oneOf, str, withDefault, type Infer } from '../api/decode';
import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

/** The candle fields the study reads; volume and anything else stay out of the request. */
export interface StructureCandle { time: number; open: number; high: number; low: number; close: number }
export interface StructureConfig { left: number; right: number; order_blocks: boolean }
export const DEFAULT_STRUCTURE: StructureConfig = { left: 2, right: 2, order_blocks: true };

const eventDecoder = object({
  kind: oneOf(['swing_high', 'swing_low', 'bos', 'choch', 'order_block']),
  direction: oneOf(['bullish', 'bearish']),
  index: num,
  time: num,
  known_at: num,
  known_time: num,
  price: num,
  bottom: num,
});
export type StructureEvent = Infer<typeof eventDecoder>;
const responseDecoder = object({
  ok: bool,
  events: withDefault(array(eventDecoder), []),
  error: withDefault(nullable(str), null),
});

const MAX_BARS = 5000;

/**
 * Swings, BOS, CHoCH and order blocks from the shared gd-core study (the same
 * Rust the Android app runs). Each event carries `known_at`, the candle whose
 * close made it known: reveal it only once that candle has been shown.
 */
export async function computeMarketStructure(
  bars: readonly StructureCandle[], config: StructureConfig = DEFAULT_STRUCTURE,
): Promise<StructureEvent[]> {
  if (bars.length > MAX_BARS) throw new Problem('Market structure reads at most 5000 candles.');
  for (const k of ['left', 'right'] as const) {
    if (!Number.isInteger(config[k]) || config[k] < 1 || config[k] > 20) throw new Problem('Choose swing lengths from 1 to 20.');
  }
  const input = JSON.stringify({
    bars: bars.map(({ time, open, high, low, close }) => ({ time, open, high, low, close })),
    config: { left: config.left, right: config.right, order_blocks: config.order_blocks },
  });
  if (new TextEncoder().encode(input).byteLength > 1024 * 1024) throw new Problem('Too many candles for market structure.');
  const module = await loadExecutionPolicy();
  if (!('evaluate_market_structure' in module) || typeof module.evaluate_market_structure !== 'function') {
    throw new Problem('The market structure WASM module is unavailable.');
  }
  const raw: unknown = module.evaluate_market_structure(input);
  if (typeof raw !== 'string') throw new Problem('Market structure returned invalid data.');
  const result = decodeJson(responseDecoder, raw);
  if (!result.ok) throw new Problem(`Market structure refused these candles (${result.error ?? 'unknown'}).`);
  for (const e of result.events) {
    const ok = Number.isInteger(e.index) && Number.isInteger(e.known_at) && e.index >= 0 && e.known_at >= e.index
      && e.known_at < bars.length && bars[e.index]?.time === e.time && bars[e.known_at]?.time === e.known_time;
    if (!ok) throw new Problem('Market structure returned an event outside the candles.');
  }
  return result.events;
}
