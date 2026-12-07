import {array, DecodeError, decodeJson, num, object, oneOf, type Decoder, type Infer} from './decode';
import {loadNativeCodec} from '../wasm/engines';

const integer = (min: number, max: number): Decoder<number> => (value, path) => {
  const result = num(value, path);
  if (!Number.isInteger(result) || result < min || result > max) throw new DecodeError(path, 'bounded native quote integer');
  return result;
};
const decimal = (min: bigint, max: bigint): Decoder<string> => (value, path) => {
  if (typeof value !== 'string' || value.length > 20 || !/^(0|[1-9]\d*|-[1-9]\d*)$/.test(value)) throw new DecodeError(path, 'exact quote decimal');
  const number = BigInt(value);
  if (number < min || number > max) throw new DecodeError(path, 'bounded quote decimal');
  return value;
};
const u64 = decimal(0n, 18446744073709551615n);
const i64 = decimal(-9223372036854775808n, 9223372036854775807n);
const field = object({bit: integer(0, 63), value: decimal(-9223372036854775808n, 18446744073709551615n)});
const nullableFields: Decoder<Infer<typeof field>[] | null> = (value, path) => value === null ? null : array(field)(value, path);
const observation = object({symbol_id: integer(-2147483648, 2147483647), server_seconds: i64, mask: u64,
  fields: array(field), extensions: array(field), additional_masks: nullableFields});
const shape = object({schema_version: integer(1, 1), command: integer(50, 51), freshness: oneOf(['not-established']), observations: array(observation)});
export type NativeQuoteObservations = Infer<typeof shape>;

export const nativeQuoteObservations: Decoder<NativeQuoteObservations> = (value, path) => {
  const packet = shape(value, path);
  if (packet.observations.length > 5000) throw new DecodeError(path, 'bounded quote observations');
  for (const row of packet.observations) {
    const mask = BigInt(row.mask);
    const boundary = packet.command === 50 ? 9 : 41;
    const expected = Array.from({length: 64}, (_, bit) => bit).filter(bit => (mask & (1n << BigInt(bit))) !== 0n);
    const actual = [...row.fields, ...row.extensions];
    if (actual.length !== expected.length || new Set(actual.map(item => item.bit)).size !== actual.length ||
        actual.some(item => !expected.includes(item.bit)) || row.fields.some(item => item.bit >= boundary) || row.extensions.some(item => item.bit < boundary)) throw new DecodeError(path, 'sparse fields matching broker mask');
    for (const item of actual) {
      const unsigned = item.bit >= boundary || packet.command === 50 && (item.bit === 3 || item.bit === 8) || packet.command === 51 && (item.bit >= 9 && item.bit <= 15 || item.bit === 17);
      (unsigned ? u64 : i64)(item.value, path);
      if (packet.command === 50 && item.bit === 5 && (BigInt(item.value) < -32768n || BigInt(item.value) > 32767n)) throw new DecodeError(path, 'signed 16-bit quote field');
    }
    const additional = expected.filter(bit => bit >= 62);
    if (packet.command === 50 ? row.additional_masks !== null : row.additional_masks === null ||
        row.additional_masks.length !== additional.length || row.additional_masks.some((item, index) => item.bit !== additional[index] || u64(item.value, path) !== item.value)) throw new DecodeError(path, 'additional snapshot masks');
  }
  return packet;
};

export async function decodeNativeQuotes(body: Uint8Array, command: 50 | 51): Promise<NativeQuoteObservations> {
  if (body.byteLength > 65536) throw new DecodeError('', 'bounded native quote bytes');
  const bytes = body.slice();
  const module = await loadNativeCodec();
  const result = decodeJson(nativeQuoteObservations, module.native_quote_observations_json(bytes, command));
  if (result.command !== command) throw new DecodeError('', 'matching native quote command');
  return result;
}
