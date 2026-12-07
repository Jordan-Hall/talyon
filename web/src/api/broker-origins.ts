import { array, DecodeError, object, type Decoder } from './decode';
import { Problem, request } from './http';

export const brokerOriginDecoder: Decoder<string> = (value, path) => {
  if (typeof value !== 'string' || value.length > 512) throw new DecodeError(path, 'exact secure broker origin');
  let url: URL;
  try { url = new URL(value); } catch { throw new DecodeError(path, 'exact secure broker origin'); }
  if (url.protocol !== 'wss:' || !url.hostname || !/^[a-zA-Z0-9.:[\]-]+$/.test(url.hostname)
      || url.username || url.password || url.search || url.hash || url.pathname !== '/' || url.port === '0'
      || url.origin !== value) throw new DecodeError(path, 'canonical secure broker origin');
  return value;
};
const originsDecoder: Decoder<string[]> = (value, path) => {
  const origins = array(brokerOriginDecoder)(value, path);
  if (origins.length > 32 || new Set(origins).size !== origins.length) throw new DecodeError(path, 'at most 32 unique broker origins');
  return origins;
};
const policyDecoder = object({ broker_websocket_origins: originsDecoder });

export async function loadBrokerOrigins(signal?: AbortSignal): Promise<readonly string[]> {
  return (await request('/v1/site', policyDecoder, signal ? {signal} : {})).broker_websocket_origins;
}

/** Check before constructing a socket. CSP remains the browser's enforcement. */
export function permittedBrokerEndpoint(endpoint: string, configured: readonly string[]): string {
  const origins = originsDecoder(configured, 'broker_websocket_origins');
  let url: URL;
  try { url = new URL(endpoint); } catch { throw new Problem('Choose a valid secure broker endpoint.'); }
  if (url.protocol !== 'wss:' || url.username || url.password || url.hash || !origins.includes(url.origin)) {
    throw new Problem('This broker endpoint is not configured for this website.');
  }
  return url.href;
}
