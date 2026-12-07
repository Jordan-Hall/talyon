import {array, DecodeError, decodeJson, num, object, oneOf, str, type Decoder, type Infer} from './decode';
import {loadNativeCodec} from '../wasm/engines';

const decimal = (min: bigint, max: bigint): Decoder<string> => (value, path) => {
  if (typeof value !== 'string' || value.length > 20 || !/^(0|[1-9]\d*|-[1-9]\d*)$/.test(value) || BigInt(value) < min || BigInt(value) > max) throw new DecodeError(path, 'exact broker history integer');
  return value;
};
const i64 = decimal(-9223372036854775808n, 9223372036854775807n);
const u64 = decimal(0n, 18446744073709551615n);
const integer = (min: number, max: number): Decoder<number> => (value, path) => {
  const result = num(value, path);
  if (!Number.isInteger(result) || result < min || result > max) throw new DecodeError(path, 'bounded history integer');
  return result;
};
const candle = object({server_seconds: i64, open: num, high: num, low: num, close: num, tick_volume: u64, real_volume: u64, spread: integer(-2147483648, 2147483647)});
const shape = object({schema_version: integer(1, 1), source: oneOf(['native-history']), symbol: str, timeframe: oneOf(['M1']), closure: oneOf(['not-established']), freshness: oneOf(['not-established']), candles: array(candle)});
export type NativeCandleHistory = Infer<typeof shape>;

function symbol(value: string): void {
  if (!value || value.length > 32 || /[\u0000-\u001f\u007f-\u009f]/.test(value) || /[\uD800-\uDFFF]/u.test(value)) throw new DecodeError('', 'bounded native symbol');
}
export const nativeCandleHistory: Decoder<NativeCandleHistory> = (value, path) => {
  const result = shape(value, path);
  symbol(result.symbol);
  if (result.candles.length > 50000) throw new DecodeError(path, 'bounded candle history');
  let previous: bigint | undefined;
  for (const row of result.candles) {
    const time = BigInt(row.server_seconds);
    if (previous !== undefined && time <= previous || row.low > Math.min(row.open, row.close) || row.high < Math.max(row.open, row.close)) throw new DecodeError(path, 'ordered valid candle prices');
    previous = time;
  }
  return result;
};

export async function nativeBarRequest(name: string, year: number, month: number, day: number): Promise<Uint8Array> {
  symbol(name);
  integer(1970, 2097)(year, 'year'); integer(1, 12)(month, 'month'); integer(1, 31)(day, 'day');
  const module = await loadNativeCodec();
  return module.native_bar_month_request(name, year, month, day);
}
export async function decodeNativeHistory(body: Uint8Array, name: string): Promise<NativeCandleHistory> {
  symbol(name);
  if (body.byteLength > 4 * 1024 * 1024) throw new DecodeError('', 'bounded history packet');
  const bytes = body.slice();
  const module = await loadNativeCodec();
  const result = decodeJson(nativeCandleHistory, module.native_bar_history_json(bytes, name));
  if (result.symbol !== name) throw new DecodeError('', 'history matching requested symbol');
  return result;
}
