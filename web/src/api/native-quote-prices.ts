import {array, DecodeError, num, object, oneOf, str, type Decoder, type Infer} from './decode';
import {nativeSigned64} from './native-snapshot';

const integer = (min: number, max: number): Decoder<number> => (value, path) => {
  const result = num(value, path);
  if (!Number.isInteger(result) || result < min || result > max) throw new DecodeError(path, 'bounded integer');
  return result;
};
const strictNull = <T>(decode: Decoder<T>): Decoder<T | null> => (value, path) => value === null ? null : decode(value, path);
const observation = object({raw_integer: nativeSigned64, server_seconds: nativeSigned64, raw_millisecond_component: strictNull(nativeSigned64)});
type Price = {state: 'awaiting-both-sides' | 'precision-unavailable'} | {state: 'nonpositive' | 'crossed' | 'quoted'; bid: number; ask: number};
const price: Decoder<Price> = (value, path) => {
  const {state} = object({state: oneOf(['awaiting-both-sides', 'precision-unavailable', 'nonpositive', 'crossed', 'quoted'])})(value, path);
  if (state === 'awaiting-both-sides' || state === 'precision-unavailable') return {state};
  return {...object({bid: num, ask: num})(value, path), state};
};
const quote = object({symbol_id: integer(-2147483648, 2147483647), symbol: str, digits: integer(0, 12),
  bid_observation: strictNull(observation), ask_observation: strictNull(observation), last_server_seconds: nativeSigned64,
  last_raw_millisecond_component: strictNull(nativeSigned64), last_command: integer(50, 51), price});
const quotes: Decoder<Infer<typeof quote>[]> = (value, path) => {
  if (!Array.isArray(value) || value.length > 5000) throw new DecodeError(path, 'at most 5000 quote identities');
  return array(quote)(value, path);
};
const version: Decoder<1> = (value, path) => {if (value !== 1) throw new DecodeError(path, 'schema version one'); return 1;};
const shape = object({schema_version: version, source: oneOf(['native-catalog-and-quotes']), freshness: oneOf(['not-established']),
  clock: oneOf(['broker-reported-not-normalized']), catalog_identities_count: integer(0, 5000), quotes});
export type NativeQuotePrices = Infer<typeof shape>;
export const nativeQuotePrices: Decoder<NativeQuotePrices> = (value, path) => {
  const packet = shape(value, path);
  if (packet.quotes.length > packet.catalog_identities_count || new Set(packet.quotes.map(row => row.symbol_id)).size !== packet.quotes.length ||
      new Set(packet.quotes.map(row => row.symbol)).size !== packet.quotes.length) throw new DecodeError(path, 'unique observed catalog identities');
  for (const row of packet.quotes) {
    if (!row.symbol || row.symbol.length > 32 || /[\u0000-\u001f\u007f-\u009f]/.test(row.symbol) || /[\uD800-\uDFFF]/u.test(row.symbol)) throw new DecodeError(path, 'bounded native symbol');
    const bid = row.bid_observation, ask = row.ask_observation;
    if (!bid || !ask) {
      if (row.price.state !== 'awaiting-both-sides') throw new DecodeError(path, 'prices awaiting both observed sides');
      continue;
    }
    const bidRaw = BigInt(bid.raw_integer), askRaw = BigInt(ask.raw_integer), limit = 9007199254740991n;
    if (bidRaw < -limit || bidRaw > limit || askRaw < -limit || askRaw > limit) {
      if (row.price.state !== 'precision-unavailable') throw new DecodeError(path, 'exact price precision unavailable');
      continue;
    }
    const bidPrice = Number(bidRaw) / 10 ** row.digits, askPrice = Number(askRaw) / 10 ** row.digits;
    const state = bidPrice <= 0 || askPrice <= 0 ? 'nonpositive' : bidPrice > askPrice ? 'crossed' : 'quoted';
    if (row.price.state !== state || !('bid' in row.price) || row.price.bid !== bidPrice || row.price.ask !== askPrice) throw new DecodeError(path, 'prices matching exact observed integers and catalog precision');
  }
  return packet;
};
