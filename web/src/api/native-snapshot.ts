import { array, bool, DecodeError, num, object, oneOf, type Decoder, type Infer } from './decode';

const text: Decoder<string> = (value, path) => {
  if (typeof value !== 'string' || value.length > 4096) throw new DecodeError(path, 'bounded text');
  return value;
};
const int32: Decoder<number> = (value, path) => {
  const number = num(value, path);
  if (!Number.isInteger(number) || number < -2147483648 || number > 2147483647) throw new DecodeError(path, 'signed 32-bit integer');
  return number;
};
const uint32: Decoder<number> = (value, path) => {
  const number = num(value, path);
  if (!Number.isInteger(number) || number < 0 || number > 4294967295) throw new DecodeError(path, 'unsigned 32-bit integer');
  return number;
};
function decimal(signed: boolean): Decoder<string> {
  return (value, path) => {
    if (typeof value !== 'string' || !(signed ? /^(0|[1-9]\d*|-[1-9]\d*)$/ : /^(0|[1-9]\d*)$/).test(value) || value.length > 20) throw new DecodeError(path, 'canonical 64-bit decimal string');
    const number = BigInt(value);
    if (number < (signed ? -9223372036854775808n : 0n) || number > (signed ? 9223372036854775807n : 18446744073709551615n)) throw new DecodeError(path, '64-bit decimal string');
    return value;
  };
}
const u64 = decimal(false);
export const nativeSigned64 = decimal(true);
const i64 = nativeSigned64;
const login: Decoder<string> = (value, path) => {
  const result = u64(value, path);
  if (result === '0') throw new DecodeError(path, 'positive account login');
  return result;
};
const digits: Decoder<number> = (value, path) => {
  const result = int32(value, path);
  if (result < 0 || result > 12) throw new DecodeError(path, 'symbol precision between 0 and 12');
  return result;
};
const rates: Decoder<number[]> = (value, path) => {
  const result = array(num)(value, path);
  if (result.length !== 8) throw new DecodeError(path, 'eight finite margin rates');
  return result;
};
const strictNull = <T>(decode: Decoder<T>): Decoder<T | null> => (value, path) => value === null ? null : decode(value, path);
const timezone: Decoder<number> = (value, path) => {
  const result = int32(value, path);
  if (result < -840 || result > 840) throw new DecodeError(path, 'broker timezone offset in minutes');
  return result;
};
function exactLots(units: string): string {
  const raw = BigInt(units);
  const fraction = String(raw % 100000000n).padStart(8, '0').replace(/0+$/, '');
  return String(raw / 100000000n) + (fraction ? `.${fraction}` : '');
}
function volumes<T extends object>(decode: Decoder<T>, names: readonly string[]): Decoder<T> {
  return (value, path) => {
    const result = decode(value, path);
    const fields = result as Record<string, unknown>;
    for (const name of names) {
      const units = fields[`${name}_units`];
      if (typeof units !== 'string' || fields[`${name}_lots`] !== exactLots(units)) throw new DecodeError(`${path}.${name}_lots`, 'exact decimal lots matching raw volume units');
    }
    return result;
  };
}

const account = object({
  login,
  profile_server: text,
  profile_mode: oneOf(['demo', 'contest', 'real']),
  read_only: bool,
  balance: num,
  credit: num,
  blocked: num,
  leverage: int32,
  trade_flags: int32,
});

const terms = object({
  currency: text,
  currency_digits: int32,
  accounting_method: int32,
  margin_mode: int32,
});

export const nativeSymbolDecoder = volumes(object({
  id: int32,
  name: text,
  digits,
  point: num,
  contract_size: num,
  tick_size: num,
  broker_tick_value: num,
  profit_currency: text,
  base_currency: text,
  margin_currency: text,
  calculation_mode: int32,
  execution_mode: int32,
  trade_mode: int32,
  filling_flags: int32,
  order_flags: int32,
  volume_min_units: u64,
  volume_min_lots: text,
  volume_max_units: u64,
  volume_max_lots: text,
  volume_step_units: u64,
  volume_step_lots: text,
  stops_level: int32,
  freeze_level: int32,
  initial_margin: num,
  maintenance_margin: num,
  margin_rates: rates,
  maintenance_margin_rates: rates,
  expiration_flags: int32,
  margin_flags: uint32,
  hedged_margin: num,
}), ['volume_min', 'volume_max', 'volume_step']);

export const nativeOrderDecoder = volumes(object({
  ticket: u64,
  symbol: text,
  kind: int32,
  state: int32,
  time: i64,
  history_stamp: u64,
  time_done: i64,
  expiration: i64,
  price: num,
  stop_limit: num,
  sl: num,
  tp: num,
  volume_units: u64,
  volume_lots: text,
  volume_initial_units: u64,
  volume_initial_lots: text,
  magic: i64,
  comment: text,
}), ['volume', 'volume_initial']);

export const nativePositionDecoder = volumes(object({
  ticket: u64,
  order: u64,
  position: u64,
  symbol: text,
  kind: int32,
  entry: int32,
  time: i64,
  time_ms: i64,
  price_open: num,
  price: num,
  sl: num,
  tp: num,
  volume_units: u64,
  volume_lots: text,
  profit: num,
  commission: num,
  swap: num,
  magic: i64,
  comment: text,
  profit_rate: num,
  margin_rate: num,
  contract_size: num,
  money_digits: int32,
}), ['volume']);

const version: Decoder<1> = (value, path) => {
  if (value !== 1) throw new DecodeError(path, 'snapshot schema version 1');
  return 1;
};
/** Initial broker sync records. Configured profile fields never confer trading authority. */
const snapshot = object({
  schema_version: version,
  source: oneOf(['native_sync_baseline']),
  completeness: oneOf(['unknown']),
  live_freshness: oneOf(['not_established']),
  sections: object({
    account: oneOf(['provided']),
    terms: oneOf(['absent','provided']),
    symbols: oneOf(['absent','provided','unchanged']),
    orders: oneOf(['absent','provided']),
    positions: oneOf(['absent','provided']),
    routing: oneOf(['absent','provided']),
  }),
  account,
  terms: strictNull(terms),
  server_timezone_minutes: strictNull(timezone),
  symbols: array(nativeSymbolDecoder),
  orders: array(nativeOrderDecoder),
  positions: array(nativePositionDecoder),
});
export type NativeReadSnapshot = Infer<typeof snapshot>;
/** Provided means a wire payload exists, never book completeness or live freshness. */
export const nativeReadSnapshot: Decoder<NativeReadSnapshot> = (value, path) => {
  const result = snapshot(value, path);
  for (const section of ['symbols','orders','positions'] as const) {
    if (result.sections[section] !== 'provided' && result[section].length !== 0) throw new DecodeError(`${path}.${section}`, 'no records for absent or unchanged sections');
  }
  if ((result.sections.terms === 'provided') !== (result.terms !== null)) throw new DecodeError(`${path}.terms`, 'terms matching section presence');
  if ((result.sections.routing === 'provided') !== (result.server_timezone_minutes !== null)) throw new DecodeError(`${path}.server_timezone_minutes`, 'timezone matching routing presence');
  return result;
};
