// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {deflateSync} from 'node:zlib';
import {beforeAll, expect, it} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {WebTerminalSpecRead, webTerminalSpecs} from './webterminal-specs';
beforeAll(async () => { await loadWebTerminalCodec(Uint8Array.from(await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm', import.meta.url)))); });
function catalog(): Uint8Array<ArrayBuffer> {
  const raw = new Uint8Array(530); const view = new DataView(raw.buffer);
  view.setUint32(0, 1, true); view.setUint16(4, 88, true); view.setUint32(196, 2, true); view.setUint32(200, 7, true);
  return Uint8Array.from([0,0,0,0,...deflateSync(raw)]);
}
function packet(): Uint8Array<ArrayBuffer> {
  const raw = new Uint8Array(3072); const view = new DataView(raw.buffer);
  view.setUint32(0, 1, true); view.setUint16(4, 88, true); view.setUint32(1396, 2, true); view.setUint32(1416, 7, true);
  for (const [offset, value] of [[1400, 0.01], [1444, 2], [1452, 0.01], [1460, 100]] as const) view.setFloat64(offset, value, true);
  view.setBigUint64(1876, 1n, true); view.setBigUint64(1884, 18446744073709551615n, true); view.setBigUint64(1892, 1n, true);
  return raw;
}
it('binds actual WASM request and full specs to the captured catalog with exact u64 volume units', async () => {
  const names = ['X']; const read = await WebTerminalSpecRead.create(catalog(), names); names[0] = 'CHANGED';
  expect([...read.request()]).toEqual([1,0,0,0,7,0,0,0]);
  const value = read.decode(packet());
  expect(value).toMatchObject({tick_value_context: 'broker-reported', freshness: 'not-established', symbols: [{name: 'X', full_spec: true, max_volume_units: '18446744073709551615'}]});
  expect(() => webTerminalSpecs({...value, tick_value_context: 'account-currency'}, '')).toThrow();
  read.close(); read.close(); expect(() => read.request()).toThrow(/closed/);
});
it('refuses unknown or duplicate selections, incomplete records and changed catalog identity', async () => {
  for (const names of [[], ['X','X'], ['UNKNOWN']]) await expect(WebTerminalSpecRead.create(catalog(), names)).rejects.toThrow();
  const read = await WebTerminalSpecRead.create(catalog(), ['X']);
  expect(() => read.decode(packet().subarray(0, 1899))).toThrow();
  const changed = packet(); new DataView(changed.buffer).setUint32(1416, 8, true);
  expect(() => read.decode(changed)).toThrow();
  const malformed = packet(); new DataView(malformed.buffer).setFloat64(1444, NaN, true);
  expect(() => read.decode(malformed)).toThrow(); read.close();
});
