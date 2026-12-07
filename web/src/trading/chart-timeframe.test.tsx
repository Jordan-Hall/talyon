import {cleanup, fireEvent, render, screen, waitFor} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {BrokerChart} from './chart';
import {Hub} from '../api/hub';
import {Trading, stateDecoder} from '../api/trading';
vi.mock('./cloud-layers', () => ({CloudLayers: () => null}));
afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
const candle = (time: number) => ({time, open: 10, high: 11, low: 9, close: 10, volume: 1});

// The phone's redesign squeezed its timeframe drop-down off the chart toolbar;
// this keeps the web chart's from going the same way.
it('offers every MT5 timeframe on the chart and loads the one picked', async () => {
  const hub = new Hub('timeframe-test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const state = stateDecoder({login: 17, server: 'Demo', currency: 'USD', balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [], orders: [], specs: {XAUUSD: {digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, point: 0.01}}, quotes: {}}, 'state');
  const fetcher = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input), 'http://test.local');
    const body = url.pathname.endsWith('/bars') ? Array.from({length: 10}, (_, index) => candle(index + 10)) : url.pathname.endsWith('/drawings') ? [] : {};
    return new Response(JSON.stringify(body));
  });
  vi.stubGlobal('fetch', fetcher);
  render(<BrokerChart api={new Trading(hub)} state={state} report={vi.fn()} />);
  const select = screen.getByLabelText('Timeframe') as HTMLSelectElement;
  expect(select.tagName).toBe('SELECT');
  expect(Array.from(select.options).map(o => o.value)).toEqual([
    'M1', 'M2', 'M3', 'M4', 'M5', 'M6', 'M10', 'M12', 'M15', 'M20', 'M30',
    'H1', 'H2', 'H3', 'H4', 'H6', 'H8', 'H12', 'D1', 'W1', 'MN1',
  ]);
  expect(select.value).toBe('M15');
  fireEvent.change(select, {target: {value: 'H2'}});
  await screen.findByRole('img', {name: 'XAUUSD H2 broker candles, trading levels and drawings'});
  await waitFor(() => expect(fetcher.mock.calls.some(([input]) => String(input).includes('tf=H2'))).toBe(true));
});
