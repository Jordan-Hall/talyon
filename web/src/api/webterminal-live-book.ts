import {DecodeError, decodeJson, nullable, num, object, oneOf, type Decoder, type Infer} from './decode';
import {Problem} from './http';
import {loadWebTerminalCodec} from '../wasm/engines';
import {webTerminalBookRecords, webTerminalOrderDecoder, webTerminalPositionDecoder} from './webterminal-login-book';

const schema: Decoder<1> = (value, path) => {
  if (value !== 1) throw new DecodeError(path, 'schema version one');
  return 1;
};
const queued: Decoder<number> = (value, path) => {
  const count = num(value, path);
  if (!Number.isInteger(count) || count < 0 || count > 5000) throw new DecodeError(path, 'bounded queued observations');
  return count;
};
const waiting = object({state: oneOf(['awaiting-seed']), schema_version: schema, queued_observations: queued});
const seeded = object({state: oneOf(['seeded']), schema_version: schema, source: oneOf(['login-seed-and-pushes']),
  completeness: oneOf(['unknown']), freshness: oneOf(['not-established']),
  positions: webTerminalBookRecords(webTerminalPositionDecoder), orders: webTerminalBookRecords(webTerminalOrderDecoder(false)),
  observed_balance: nullable(object({balance: num, credit: num}))});
export type WebTerminalLiveBookState = Infer<typeof waiting> | Infer<typeof seeded>;
export const webTerminalLiveBookDecoder: Decoder<WebTerminalLiveBookState> = (value, path) => {
  if (typeof value !== 'object' || value === null || !('state' in value)) throw new DecodeError(path, 'live book state');
  switch (value.state) {
    case 'awaiting-seed': return waiting(value, path);
    case 'seeded': return seeded(value, path);
    default: throw new DecodeError(path, 'known live book state');
  }
};

/** Rust owns every transition; an invalid packet irreversibly closes this mirror. */
export class WebTerminalLiveBook {
  private closed = false;
  private constructor(private readonly codec: Pick<InstanceType<Awaited<ReturnType<typeof loadWebTerminalCodec>>['WebTermLiveBook']>, 'seed' | 'push' | 'book_json' | 'close' | 'free'>) {}
  static async create(): Promise<WebTerminalLiveBook> {
    const module = await loadWebTerminalCodec();
    return new WebTerminalLiveBook(new module.WebTermLiveBook());
  }
  seed(body: Uint8Array): WebTerminalLiveBookState { return this.transition('seed', body); }
  push(body: Uint8Array): WebTerminalLiveBookState { return this.transition('push', body); }
  private transition(operation: 'seed' | 'push', body: Uint8Array): WebTerminalLiveBookState {
    if (this.closed) throw new Problem('The local WebTerminal book is closed.');
    try {
      if (body.byteLength > 4194304) throw new DecodeError('', 'bounded book packet');
      this.codec[operation](body);
      return this.read();
    } catch (error) { this.close(); throw error; }
  }
  read(): WebTerminalLiveBookState {
    if (this.closed) throw new Problem('The local WebTerminal book is closed.');
    try { return decodeJson(webTerminalLiveBookDecoder, this.codec.book_json()); }
    catch (error) { this.close(); throw error; }
  }
  close(): void {
    if (this.closed) return;
    this.closed = true;
    try { this.codec.close(); } finally { this.codec.free(); }
  }
}
