import {array, DecodeError, num, object, oneOf, type Decoder, type Infer} from './decode';
import {nativeOrderDecoder, nativePositionDecoder, nativeSymbolDecoder} from './native-snapshot';

function records<T>(decoder: Decoder<T>): Decoder<T[]> {
  return (value, path) => {
    if (!Array.isArray(value) || value.length > 5000) throw new DecodeError(path, 'bounded native observed records');
    return array(decoder)(value, path);
  };
}
const balance = object({balance: num, credit: num});
const optionalBalance: Decoder<Infer<typeof balance> | null> = (value, path) => value === null ? null : balance(value, path);
const schema: Decoder<1> = (value, path) => { if (value !== 1) throw new DecodeError(path, 'schema version one'); return 1; };
const shape = object({schema_version: schema, source: oneOf(['native_sync_and_pushes']), completeness: oneOf(['unknown']),
  live_freshness: oneOf(['not_established']), symbols: records(nativeSymbolDecoder), orders: records(nativeOrderDecoder),
  positions: records(nativePositionDecoder), observed_balance: optionalBalance});
export type NativeLiveBook = Infer<typeof shape>;
function name(value: string, path: string): void {
  if (!value || value.length > 32 || /[\u0000-\u001f\u007f-\u009f]/.test(value) || /[\uD800-\uDFFF]/u.test(value)) throw new DecodeError(path, 'bounded native symbol');
}
export const nativeLiveBook: Decoder<NativeLiveBook> = (value, path) => {
  const book = shape(value, path);
  if (new Set(book.symbols.map(row => row.id)).size !== book.symbols.length || new Set(book.symbols.map(row => row.name)).size !== book.symbols.length ||
      new Set(book.orders.map(row => row.ticket)).size !== book.orders.length || new Set(book.positions.map(row => row.ticket)).size !== book.positions.length) throw new DecodeError(path, 'unique native observed identities');
  for (const row of book.symbols) name(row.name, path);
  for (const row of book.orders) {
    name(row.symbol, path);
    if (row.ticket === '0' || row.kind < 0 || row.kind > 8) throw new DecodeError(path, 'valid native observed order');
  }
  for (const row of book.positions) {
    name(row.symbol, path);
    if (row.ticket === '0' || row.position === '0' || row.kind < 0 || row.kind > 1) throw new DecodeError(path, 'valid native observed position');
  }
  return book;
};
