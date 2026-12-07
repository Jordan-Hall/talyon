import {array, DecodeError, decodeJson, num, object, oneOf, str, type Decoder, type Infer} from './decode';
import {Problem} from './http';
import {loadWebTerminalCodec} from '../wasm/engines';

const integer = (max: number): Decoder<number> => (value, path) => {
  const result = num(value, path);
  if (!Number.isInteger(result) || result < 0 || result > max) throw new DecodeError(path, 'unsigned specification integer');
  return result;
};
const units: Decoder<string> = (value, path) => {
  if (typeof value !== 'string' || value.length > 20 || !/^(0|[1-9]\d*)$/.test(value) || BigInt(value) > 18446744073709551615n) throw new DecodeError(path, 'exact unsigned volume units');
  return value;
};
const text = (maximum: number): Decoder<string> => (value, path) => {
  const result = str(value, path);
  if (result.length > maximum || /[\u0000-\u001f\u007f-\u009f]/.test(result) || /[\uD800-\uDFFF]/u.test(result)) throw new DecodeError(path, 'bounded specification text');
  return result;
};
const full: Decoder<true> = (value, path) => { if (value !== true) throw new DecodeError(path, 'full broker specification'); return true; };
const spec = object({name: text(32), id: integer(4294967295), digits: integer(12), point: num,
  base_currency: text(16), profit_currency: text(16), margin_currency: text(16), broker_tick_value: num,
  tick_size: num, contract_size: num, calc_mode: integer(4294967295), trade_mode: integer(4294967295),
  stops_level: integer(4294967295), freeze_level: integer(4294967295), execution_mode: integer(4294967295), filling_flags: integer(4294967295),
  min_volume_units: units, max_volume_units: units, volume_step_units: units, full_spec: full});
const shape = object({schema_version: (value: unknown, path: string) => { if (value !== 1) throw new DecodeError(path, 'schema version one'); return 1; },
  source: oneOf(['symbol-info']), freshness: oneOf(['not-established']), tick_value_context: oneOf(['broker-reported']), symbols: array(spec)});
export type WebTerminalSpecs = Infer<typeof shape>;
export const webTerminalSpecs: Decoder<WebTerminalSpecs> = (value, path) => {
  const result = shape(value, path);
  if (!result.symbols.length || result.symbols.length > 64 || new Set(result.symbols.map(row => row.id)).size !== result.symbols.length || new Set(result.symbols.map(row => row.name)).size !== result.symbols.length) throw new DecodeError(path, 'unique bounded specifications');
  for (const row of result.symbols) {
    const point = 10 ** -row.digits;
    if (!row.name || row.point <= 0 || Math.abs(row.point - point) > point * 1e-10 || row.broker_tick_value < 0 || row.tick_size < 0 || row.contract_size < 0 ||
        BigInt(row.min_volume_units) > BigInt(row.max_volume_units) || row.volume_step_units === '0') throw new DecodeError(path, 'valid broker specification values');
  }
  return result;
};

/** The opaque Rust reader binds every response to the original catalog selection. */
export class WebTerminalSpecRead {
  private closed = false;
  private constructor(private readonly codec: Pick<InstanceType<Awaited<ReturnType<typeof loadWebTerminalCodec>>['WebTermSpecRead']>, 'request' | 'specs_json' | 'free'>,
    private readonly names: readonly string[]) {}
  static async create(catalog: Uint8Array, names: readonly string[]): Promise<WebTerminalSpecRead> {
    if (catalog.byteLength < 5 || catalog.byteLength > 2630004 || !names.length || names.length > 64) throw new DecodeError('', 'bounded catalog specification selection');
    const bytes = catalog.slice(); const selected = [...names];
    for (const name of selected) { if (!text(32)(name, 'symbol')) throw new DecodeError('', 'nonempty selected symbol'); }
    const encoded = JSON.stringify(selected);
    const module = await loadWebTerminalCodec();
    return new WebTerminalSpecRead(new module.WebTermSpecRead(bytes, encoded), selected);
  }
  request(): Uint8Array {
    if (this.closed) throw new Problem('The local symbol specification reader is closed.');
    return this.codec.request();
  }
  decode(body: Uint8Array): WebTerminalSpecs {
    if (this.closed) throw new Problem('The local symbol specification reader is closed.');
    if (body.byteLength > 4 + 64 * 8192) throw new DecodeError('', 'bounded specification packet');
    const result = decodeJson(webTerminalSpecs, this.codec.specs_json(body.slice()));
    if (result.symbols.length !== this.names.length || result.symbols.some(row => !this.names.includes(row.name))) throw new DecodeError('', 'specifications matching selection');
    return result;
  }
  close(): void { if (!this.closed) { this.closed = true; this.codec.free(); } }
}
