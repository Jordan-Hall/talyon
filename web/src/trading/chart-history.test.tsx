import {act, cleanup, fireEvent, render, screen, waitFor} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {BrokerChart} from './chart';
import {Hub} from '../api/hub';
import {Trading, stateDecoder} from '../api/trading';
vi.mock('./cloud-layers', () => ({CloudLayers: () => null}));
afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
const candle = (time: number) => ({time, open: 10, high: 11, low: 9, close: 10, volume: 1});

it('ignores an old-market history reply after switching market', async () => {
  const hub = new Hub('history-test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const state = stateDecoder({login: 17, server: 'Demo', currency: 'USD', balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [], orders: [], specs: Object.fromEntries(['XAUUSD', 'BTCUSD'].map(symbol => [symbol, {digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, point: 0.01}])), quotes: {}}, 'state');
  let resolveOlder: (reply: Response) => void = () => {};
  const fetcher = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input), 'http://test.local');
    if (url.searchParams.has('before')) return new Promise<Response>(resolve => {resolveOlder = resolve;});
    const body = url.pathname.endsWith('/bars') ? Array.from({length: 10}, (_, index) => candle(index + (url.searchParams.get('symbol') === 'BTCUSD' ? 100 : 10))) : url.pathname.endsWith('/drawings') ? [] : {};
    return new Response(JSON.stringify(body));
  });
  vi.stubGlobal('fetch', fetcher);
  render(<BrokerChart api={new Trading(hub)} state={state} report={vi.fn()} />);
  await screen.findByText(/10 visible · 10 loaded/);
  fireEvent.click(screen.getByRole('button', {name: 'Load older candles'}));
  await waitFor(() => expect(fetcher.mock.calls.some(([input]) => String(input).includes('before=10'))).toBe(true));
  fireEvent.change(screen.getByLabelText('Market'), {target: {value: 'BTCUSD'}});
  await screen.findByRole('img', {name: 'BTCUSD M15 broker candles, trading levels and drawings'});
  await act(async () => {resolveOlder(new Response(JSON.stringify([candle(1), candle(2)])));});
  expect(screen.getByText(/10 visible · 10 loaded/)).toBeTruthy();
  expect(screen.queryByText(/12 loaded/)).toBeNull();
});
