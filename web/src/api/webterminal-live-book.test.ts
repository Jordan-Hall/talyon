// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll, expect, it} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {WebTerminalLiveBook, webTerminalLiveBookDecoder} from './webterminal-live-book';
beforeAll(async () => {
  const bytes = await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm', import.meta.url));
  await loadWebTerminalCodec(Uint8Array.from(bytes));
});
function seed(): Uint8Array {
  const body = new Uint8Array(8 + 356);
  const view = new DataView(body.buffer);
  view.setUint32(4, 1, true);
  view.setBigUint64(8, 18446744073709551615n, true);
  view.setUint16(8 + 72, 88, true);
  view.setUint32(8 + 148, 2, true);
  view.setBigUint64(8 + 212, 18446744073709551615n, true);
  return body;
}
function removal(): Uint8Array {
  const body = new Uint8Array(12 + 356);
  const view = new DataView(body.buffer);
  view.setUint32(8, 2, true);
  view.setBigUint64(12, 18446744073709551615n, true);
  return body;
}
it('replays a pre-seed removal through actual WASM without resurrecting the login order', async () => {
  const book = await WebTerminalLiveBook.create();
  try {
    expect(book.push(removal())).toEqual({state: 'awaiting-seed', schema_version: 1, queued_observations: 1});
    expect(book.seed(seed())).toMatchObject({state: 'seeded', source: 'login-seed-and-pushes', completeness: 'unknown', freshness: 'not-established', orders: []});
    expect(() => book.seed(seed())).toThrow();
    expect(() => book.read()).toThrow();
  } finally { book.close(); }
});
it('preserves exact live order units, rejects a partial suffix and permanently closes', async () => {
  const book = await WebTerminalLiveBook.create();
  try {
    const state = book.seed(seed());
    expect(state.state).toBe('seeded');
    if (state.state === 'seeded') expect(state.orders[0]).toMatchObject({ticket: '18446744073709551615', volume_units: '18446744073709551615'});
    const closeBy = removal(); const view = new DataView(closeBy.buffer);
    view.setUint32(8, 0, true); view.setUint16(12 + 72, 88, true); view.setUint32(12 + 148, 8, true);
    const observed = book.push(closeBy);
    if (observed.state === 'seeded') expect(observed.orders[0]?.kind).toBe(8);
    expect(() => book.push(Uint8Array.from([...removal(), 0]))).toThrow();
    expect(() => book.read()).toThrow();
    expect(() => book.push(removal())).toThrow();
  } finally { book.close(); }
  expect(() => webTerminalLiveBookDecoder({state: 'seeded', schema_version: 1, source: 'login-seed-and-pushes', completeness: 'complete', freshness: 'fresh', positions: [], orders: [], observed_balance: null}, '')).toThrow();
});
