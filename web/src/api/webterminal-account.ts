import { DecodeError, decodeJson, num, object, oneOf, str, type Decoder, type Infer } from './decode';
import { loadWebTerminalCodec } from '../wasm/engines';

const login: Decoder<string> = (value, path) => {
  if (typeof value !== 'string' || !/^[1-9]\d{0,19}$/.test(value) || BigInt(value) > 18446744073709551615n) throw new DecodeError(path, 'exact positive broker login');
  return value;
};
const boundedInteger = (minimum: number, maximum: number): Decoder<number> => (value, path) => {
  const result = num(value, path);
  if (!Number.isInteger(result) || result < minimum || result > maximum) throw new DecodeError(path, 'bounded account integer');
  return result;
};
const text: Decoder<string> = (value, path) => {
  const result = str(value, path);
  if (!result || result.length > 256 || /[\u0000-\u001f\u007f]/.test(result)) throw new DecodeError(path, 'bounded account text');
  return result;
};
export const webTerminalAccountDecoder = object({
  schema_version: boundedInteger(1, 1), login,
  configured_server: text, observed_server: text,
  balance: num, reported_equity: num, currency: text,
  leverage: boundedInteger(0, 65535), timezone_shift_seconds: boundedInteger(-50400, 50400),
  daylight_mode: boundedInteger(0, 255),
  freshness: oneOf(['not-established']), book_completeness: oneOf(['unknown']),
});
export type WebTerminalAccountRead = Infer<typeof webTerminalAccountDecoder>;

export async function decodeWebTerminalAccount(body: Uint8Array, accountLogin: string, configuredServer: string): Promise<WebTerminalAccountRead> {
  const module = await loadWebTerminalCodec();
  const result = decodeJson(webTerminalAccountDecoder, module.webterm_account_read_json(body, accountLogin, configuredServer));
  if (result.login !== accountLogin || result.configured_server !== configuredServer) throw new DecodeError('', 'matching account read identity');
  return result;
}
