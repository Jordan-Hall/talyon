import {cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {addMarket, loadMarketEdits, marketAccountKey, marketList, NO_EDITS, removeMarket, saveMarketEdits, searchMarkets, whyKeepMarket} from './my-markets';
import {BrokerChart} from './chart';
import {Hub} from '../api/hub';
import {Trading, stateDecoder} from '../api/trading';
vi.mock('./cloud-layers', () => ({CloudLayers: () => null}));
afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); window.localStorage.clear();});

const defaults = ['XAUUSD', 'BTCUSD'];

it('adds, removes and adds back on top of the defaults', () => {
  expect(marketList(defaults, NO_EDITS)).toEqual(defaults);
  let e = addMarket(NO_EDITS, defaults, 'EURUSD');
  e = addMarket(e, defaults, 'EURUSD');
  expect(marketList(defaults, e)).toEqual(['XAUUSD', 'BTCUSD', 'EURUSD']);
  e = removeMarket(removeMarket(e, defaults, 'BTCUSD'), defaults, 'EURUSD');
  expect(marketList(defaults, e)).toEqual(['XAUUSD']);
  e = addMarket(e, defaults, 'BTCUSD');
  expect(e).toEqual(NO_EDITS);
  expect(marketList([...defaults, 'DXY'], removeMarket(NO_EDITS, defaults, 'BTCUSD'))).toEqual(['XAUUSD', 'DXY']);
});

it('keeps each account its own list across visits', () => {
  const a = marketAccountKey(10000001, 'Demo'), b = marketAccountKey(10000002, 'Live');
  saveMarketEdits(a, {added: ['EURUSD'], removed: ['BTCUSD']});
  expect(loadMarketEdits(a)).toEqual({added: ['EURUSD'], removed: ['BTCUSD']});
  expect(loadMarketEdits(b)).toEqual(NO_EDITS);
  expect(marketAccountKey(0, '')).toBe('none');
  window.localStorage.setItem('gd.chart.markets.v1.' + a, 'not json');
  expect(loadMarketEdits(a)).toEqual(NO_EDITS);
});

it('searches what the broker offers that is not on the list', () => {
  const all = ['XAUUSD', 'BTCUSD', 'EURUSD', 'EURGBP', 'GBPUSD', 'USOUSD'];
  expect(searchMarkets(all, defaults, 'eur')).toEqual(['EURGBP', 'EURUSD']);
  expect(searchMarkets(all, defaults, 'us')).toEqual(['USOUSD', 'EURUSD', 'GBPUSD']);
  expect(searchMarkets(all, defaults, 'xau')).toEqual([]);
});

it('refuses to remove a market in use, in plain words', () => {
  const list = ['XAUUSD', 'BTCUSD', 'EURUSD'];
  const settings = {symbols: ['XAUUSD', 'BTCUSD'], strategies: [{name: 'Gold breakout', enabled: true, symbols: ['XAUUSD']}, {name: 'All', enabled: false, symbols: []}]};
  expect(whyKeepMarket('EURUSD', list, [], [], settings)).toBeNull();
  expect(whyKeepMarket('XAUUSD', list, [], [], settings)).toBe('Your strategy Gold breakout is on for XAUUSD. Turn it off first, then remove the market.');
  expect(whyKeepMarket('EURUSD', list, [{symbol: 'EURUSD'}], [], settings)).toBe('EURUSD has an open trade. Close it first, then remove the market.');
  expect(whyKeepMarket('EURUSD', list, [], [{symbol: 'EURUSD'}], settings)).toBe('EURUSD has a pending order. Cancel it first, then remove the market.');
  expect(whyKeepMarket('EURUSD', ['EURUSD'], [], [], settings)).toBe('Keep at least one market on your list.');
  expect(whyKeepMarket('BTCUSD', list, [], [], {symbols: ['BTCUSD'], strategies: [{name: 'Every market', enabled: true, symbols: []}]})).toContain('Every market');
});

it('adds a market from the chart and removes it after asking; one with a trade stays', async () => {
  const hub = new Hub('markets-test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const spec = {digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, point: 0.01};
  const position = {ticket: 1, symbol: 'BTCUSD', side: 'buy', volume: 0.01, price_open: 10, sl: 0, tp: 0, profit: 0, time_ms: 0, magic: 0, comment: ''};
  const state = stateDecoder({login: 10000001, server: 'Demo', currency: 'USD', balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [position], orders: [],
    specs: {XAUUSD: spec, BTCUSD: spec, EURUSD: spec}, quotes: {}}, 'state');
  const candle = (time: number) => ({time, open: 10, high: 11, low: 9, close: 10, volume: 1});
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input), 'http://test.local');
    const body = url.pathname.endsWith('/bars') ? Array.from({length: 10}, (_, i) => candle(i + 10)) : url.pathname.endsWith('/drawings') ? [] : url.pathname.endsWith('/settings') ? {symbols: ['XAUUSD'], strategies: []} : {};
    return new Response(JSON.stringify(body));
  }));
  const key = marketAccountKey(10000001, 'Demo');
  saveMarketEdits(key, {added: [], removed: ['EURUSD']});
  render(<BrokerChart api={new Trading(hub)} state={state} report={vi.fn()} />);
  const select = screen.getByLabelText('Market') as HTMLSelectElement;
  expect(Array.from(select.options).map(o => o.value)).not.toContain('EURUSD');
  fireEvent.change(screen.getByPlaceholderText('Search, e.g. EURUSD'), {target: {value: 'eur'}});
  fireEvent.click(screen.getByRole('button', {name: 'Add EURUSD'}));
  expect(Array.from(select.options).map(o => o.value)).toContain('EURUSD');
  expect(select.value).toBe('EURUSD');
  expect(loadMarketEdits(key)).toEqual(NO_EDITS);
  // A market with an open trade stays.
  fireEvent.click(screen.getByRole('button', {name: 'Remove BTCUSD'}));
  expect((await screen.findByRole('alert')).textContent).toBe('BTCUSD has an open trade. Close it first, then remove the market.');
  // Removing asks first.
  fireEvent.click(screen.getByRole('button', {name: 'Remove EURUSD'}));
  const confirm = await screen.findByRole('group', {name: 'Remove EURUSD?'});
  fireEvent.click(within(confirm).getByRole('button', {name: 'Remove market'}));
  await waitFor(() => expect(Array.from(select.options).map(o => o.value)).not.toContain('EURUSD'));
  expect(loadMarketEdits(key).removed).toEqual(['EURUSD']);
});
