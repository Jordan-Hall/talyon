// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll, expect, it} from 'vitest';
import {loadNativeCodec} from '../wasm/engines';
import {decodeNativeQuotes, nativeQuoteObservations} from './native-quotes';

beforeAll(async () => { await loadNativeCodec(Uint8Array.from(await readFile(new URL('../wasm/generated/mt5_native/mt5_native_bg.wasm', import.meta.url)))); });

it('decodes the independent market-watch wire fixture with actual WASM without invented prices or clock', async () => {
  const bytes = Uint8Array.from(Buffer.from('9bfe25fd1f40fc54d98f8e783f44e2fdfc8807', 'hex'));
  const packet = await decodeNativeQuotes(bytes, 51);
  expect(packet).toMatchObject({command: 51, freshness: 'not-established', observations: [{server_seconds: '1700000000', mask: '73',
    fields: [{bit: 0, value: '123450'}, {bit: 3, value: '123460'}, {bit: 6, value: '123455'}], additional_masks: []}]});
  expect(packet.observations[0]).not.toHaveProperty('time_ms');
  await expect(decodeNativeQuotes(bytes.subarray(0, bytes.length - 2), 51)).rejects.toThrow();
  await expect(decodeNativeQuotes(new Uint8Array(65537), 50)).rejects.toThrow();
});

it('keeps explicit zero separate from absent fields and refuses inconsistent masks or rounded integers', () => {
  const row = {symbol_id: 7, server_seconds: '9223372036854775807', mask: '9223372036854775809',
    fields: [{bit: 0, value: '0'}], extensions: [{bit: 63, value: '18446744073709551615'}], additional_masks: null};
  const packet = {schema_version: 1, command: 50, freshness: 'not-established', observations: [row]};
  expect(nativeQuoteObservations(packet, '').observations[0]?.fields).toEqual([{bit: 0, value: '0'}]);
  for (const change of [
    {fields: []}, {fields: [{bit: 0, value: 0}]}, {fields: [{bit: 0, value: '9223372036854775808'}]},
    {extensions: [{bit: 63, value: '-1'}]}, {additional_masks: []}, {server_seconds: '01'},
    {fields: [{bit: 0, value: '0'}, {bit: 0, value: '0'}]},
  ]) expect(() => nativeQuoteObservations({...packet, observations: [{...row, ...change}]}, '')).toThrow();
});
