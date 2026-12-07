import {array, DecodeError, decodeJson, num, object, oneOf, str, type Decoder, type Infer} from './decode';
import {loadWebTerminalCodec} from '../wasm/engines';

const timeframe = oneOf(['M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1']);
export type WebTerminalTimeframe = Infer<typeof timeframe>;
const integer = (min: number, max: number): Decoder<number> => (value, path) => {
  const result = num(value, path);
  if (!Number.isInteger(result) || result < min || result > max) throw new DecodeError(path, 'bounded candle request integer');
  return result;
};
const decimal = (min: bigint, max: bigint): Decoder<string> => (value, path) => {
  if (typeof value !== 'string' || value.length > 20 || !/^(0|[1-9]\d*|-[1-9]\d*)$/.test(value) || BigInt(value) < min || BigInt(value) > max) throw new DecodeError(path, 'exact candle integer');
  return value;
};
const candle = object({server_seconds: decimal(-2147483648n, 2147483647n), open: num, high: num, low: num, close: num, volume_units: decimal(0n, 9223372036854775807n)});
const shape = object({schema_version: integer(1, 1), source: oneOf(['webterminal-history']), requested_symbol: str, requested_timeframe: timeframe, closure: oneOf(['not-established']), freshness: oneOf(['not-established']), candles: array(candle)});
export type WebTerminalCandleHistory = Infer<typeof shape>;

function symbol(value: string): void {
  if (!value || value.length > 32 || /[\u0000-\u001f\u007f-\u009f]/.test(value) || /[\uD800-\uDFFF]/u.test(value)) throw new DecodeError('', 'bounded history symbol');
}
export const webTerminalCandleHistory: Decoder<WebTerminalCandleHistory> = (value, path) => {
  const result = shape(value, path);
  symbol(result.requested_symbol);
  if (result.candles.length > 50000) throw new DecodeError(path, 'bounded history candles');
  let previous: bigint | undefined;
  for (const row of result.candles) {
    const time = BigInt(row.server_seconds);
    if (previous !== undefined && time <= previous || row.low > Math.min(row.open, row.close) || row.high < Math.max(row.open, row.close)) throw new DecodeError(path, 'ordered valid candle prices');
    previous = time;
  }
  return result;
};

export async function webTerminalCandleRequest(name: string, tf: WebTerminalTimeframe, fromServerSeconds: number, toServerSeconds: number): Promise<Uint8Array> {
  symbol(name); timeframe(tf, 'timeframe');
  integer(0, 2147483647)(fromServerSeconds, 'from'); integer(0, 2147483647)(toServerSeconds, 'to');
  if (fromServerSeconds >= toServerSeconds) throw new DecodeError('', 'ordered history interval');
  const module = await loadWebTerminalCodec();
  return module.webterm_candle_request(name, tf, fromServerSeconds, toServerSeconds);
}
export async function decodeWebTerminalHistory(body: Uint8Array, name: string, tf: WebTerminalTimeframe): Promise<WebTerminalCandleHistory> {
  symbol(name); timeframe(tf, 'timeframe');
  if (body.byteLength > 48 * 50000 || body.byteLength % 48 !== 0) throw new DecodeError('', 'bounded complete candle records');
  const bytes = body.slice();
  const module = await loadWebTerminalCodec();
  const result = decodeJson(webTerminalCandleHistory, module.webterm_candle_history_json(bytes, name, tf));
  if (result.requested_symbol !== name || result.requested_timeframe !== tf) throw new DecodeError('', 'matching candle request context');
  return result;
}
