// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll, expect, it} from 'vitest';
import {loadNativeCodec} from '../wasm/engines';
import {decodeNativeHistory, nativeBarRequest, nativeCandleHistory} from './native-history';

beforeAll(async () => { await loadNativeCodec(Uint8Array.from(await readFile(new URL('../wasm/generated/mt5_native/mt5_native_bg.wasm', import.meta.url)))); });
const fixture = '09580000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001008100580000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000f0000000000000074000000020000000200000000020000000100000000000000000000000000000000000000000000000000000000000000d462f981388752bb19ab54b258dd0c';

it('decodes packed candle history with actual WASM and binds the original request symbol', async () => {
  const bytes = Uint8Array.from(Buffer.from(fixture, 'hex'));
  const value = await decodeNativeHistory(bytes, 'X');
  expect(value).toMatchObject({symbol: 'X', timeframe: 'M1', closure: 'not-established', freshness: 'not-established', candles: [
    {server_seconds: '600', open: 100, high: 100.2, low: 99.9, close: 99.97, tick_volume: '9', spread: 2},
    {server_seconds: '660', open: 100.02, close: 100, tick_volume: '11', spread: 3},
  ]});
  await expect(decodeNativeHistory(bytes, 'OTHER')).rejects.toThrow();
  await expect(decodeNativeHistory(bytes.subarray(0, bytes.length - 1), 'X')).rejects.toThrow();
  const excessive = bytes.slice(); new DataView(excessive.buffer).setInt32(155, 50001, true);
  await expect(decodeNativeHistory(excessive, 'X')).rejects.toThrow();
});

it('builds strict dated requests and preserves exact signed clocks and u64 volume', async () => {
  const request = await nativeBarRequest('EURUSD', 2026, 9, 16);
  expect(request.length).toBe(69); expect(request[0]).toBe(9);
  expect(new DataView(request.buffer, request.byteOffset).getUint16(67, true)).toBe(((2026 - 1970) << 9) | (9 << 5) | 16);
  await expect(nativeBarRequest('X', 2026, 2, 30)).rejects.toThrow();
  await expect(nativeBarRequest('X', 2026.5, 2, 1)).rejects.toThrow();
  for (const name of ['X\0Y', '\uD800', 'X'.repeat(33)]) await expect(nativeBarRequest(name, 2026, 2, 1)).rejects.toThrow();
  const value = {schema_version: 1, source: 'native-history', symbol: 'X', timeframe: 'M1', closure: 'not-established', freshness: 'not-established', candles: [
    {server_seconds: '9223372036854775807', open: -3, high: -1, low: -4, close: -2, tick_volume: '18446744073709551615', real_volume: '0', spread: -1},
  ]};
  expect(nativeCandleHistory(value, '').candles[0]?.tick_volume).toBe('18446744073709551615');
  expect(() => nativeCandleHistory({...value, candles: [...value.candles, ...value.candles]}, '')).toThrow();
  expect(() => nativeCandleHistory({...value, closure: 'closed'}, '')).toThrow();
});
