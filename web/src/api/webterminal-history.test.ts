// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll, expect, it} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {decodeWebTerminalHistory, webTerminalCandleRequest, webTerminalCandleHistory} from './webterminal-history';

beforeAll(async () => { await loadWebTerminalCodec(Uint8Array.from(await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm', import.meta.url)))); });
function row(time: number): Uint8Array<ArrayBuffer> {
  const bytes = new Uint8Array(48); const view = new DataView(bytes.buffer);
  view.setInt32(0, time, true);
  for (const [offset, value] of [[4, 100], [12, 102], [20, 99], [28, 101]] as const) view.setFloat64(offset, value, true);
  view.setBigInt64(36, 9223372036854775807n, true);
  return bytes;
}

it('decodes actual WASM records preserving exact counters and requested timeframe without claiming closure', async () => {
  const bytes = Uint8Array.from([...row(2147483647), ...row(1)]);
  const value = await decodeWebTerminalHistory(bytes, 'X', 'H4');
  expect(value).toMatchObject({requested_symbol: 'X', requested_timeframe: 'H4', closure: 'not-established', candles: [
    {server_seconds: '1', volume_units: '9223372036854775807'}, {server_seconds: '2147483647', close: 101},
  ]});
  await expect(decodeWebTerminalHistory(bytes.subarray(0, 47), 'X', 'M1')).rejects.toThrow();
  await expect(decodeWebTerminalHistory(Uint8Array.from([...row(1), ...row(1)]), 'X', 'M1')).rejects.toThrow();
  const malformed = row(1); new DataView(malformed.buffer).setBigInt64(36, -1n, true);
  await expect(decodeWebTerminalHistory(malformed, 'X', 'M1')).rejects.toThrow();
  expect(() => webTerminalCandleHistory({...value, closure: 'closed'}, '')).toThrow();
});

it('builds the exact supported request without time coercion or fallback timeframe', async () => {
  const request = await webTerminalCandleRequest('X', 'H4', 1, 2147483647);
  const view = new DataView(request.buffer, request.byteOffset);
  expect(request.length).toBe(74); expect(view.getUint16(64, true)).toBe(16388);
  expect(view.getInt32(66, true)).toBe(1); expect(view.getInt32(70, true)).toBe(2147483647);
  for (const [from, to] of [[1.5, 2], [2, 1], [-1, 2], [0, 2147483648]] as const) await expect(webTerminalCandleRequest('X', 'M1', from, to)).rejects.toThrow();
  await expect(webTerminalCandleRequest('\uD800', 'M1', 1, 2)).rejects.toThrow();
});
