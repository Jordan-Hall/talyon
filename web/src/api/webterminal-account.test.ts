// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, expect, it } from 'vitest';
import { loadWebTerminalCodec } from '../wasm/engines';
import { decodeWebTerminalAccount, webTerminalAccountDecoder } from './webterminal-account';

beforeAll(async () => {
  const bytes = await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm', import.meta.url));
  await loadWebTerminalCodec(Uint8Array.from(bytes));
});
function frame(): Uint8Array {
  const body = new Uint8Array(744);
  const view = new DataView(body.buffer);
  view.setFloat64(9, 125.5, true);
  view.setFloat64(17, 0, true);
  for (const [offset, text] of [[25, 'USD'], [355, 'Observed-Demo']] satisfies [number, string][]) {
    for (let index = 0; index < text.length; index++) view.setUint16(offset + index * 2, text.charCodeAt(index), true);
  }
  view.setInt32(739, 10800, true);
  return body;
}
it('decodes the actual WASM account DTO without rounding identity or replacing zero equity', async () => {
  const result = await decodeWebTerminalAccount(frame(), '18446744073709551615', 'Configured-Demo');
  expect(result).toMatchObject({ login: '18446744073709551615', configured_server: 'Configured-Demo', observed_server: 'Observed-Demo', reported_equity: 0, balance: 125.5, freshness: 'not-established', book_completeness: 'unknown' });
  expect(() => webTerminalAccountDecoder({...result, freshness: 'fresh'}, '')).toThrow();
  expect(() => webTerminalAccountDecoder({...result, login: 42}, '')).toThrow();
});
it('refuses truncated, nonfinite and invalid-identity reads through actual WASM', async () => {
  await expect(decodeWebTerminalAccount(frame().subarray(0, 743), '42', 'Demo')).rejects.toBeDefined();
  const body = frame(); new DataView(body.buffer).setFloat64(17, Number.NaN, true);
  await expect(decodeWebTerminalAccount(body, '42', 'Demo')).rejects.toBeDefined();
  await expect(decodeWebTerminalAccount(frame(), '042', 'Demo')).rejects.toBeDefined();
});
