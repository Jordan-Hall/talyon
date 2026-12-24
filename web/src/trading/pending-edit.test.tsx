import {cleanup, fireEvent, render, screen, waitFor} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {TradeBook} from '../pages/trading';
import {Hub} from '../api/hub';
import {Trading, stateDecoder} from '../api/trading';
import {intentKey, settleIntent} from './intent';

const key = intentKey('pending-edit-test', 1, 7);
afterEach(() => {cleanup(); settleIntent(key); vi.restoreAllMocks(); vi.unstubAllGlobals();});

it('reviews stop-limit pending edits and preserves exact stop-limit and expiry in the immutable request', async () => {
  const hub = new Hub('pending-edit-test');
  hub.session.accept({access_token: 'acc', access_expires_in: 900, refresh_token: 'ref', refresh_expires_in: 86400, user: {id: 1, tenant_id: 'pending-edit-test', email: 'test@example.com', name: 'Test', role: 'customer', provider: false, must_change_password: false}});
  const state = stateDecoder({login: 17, server: 'Demo', currency: 'USD', balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [], orders: [{ticket: 88, symbol: 'XAUUSD', kind: 'buy_stop_limit', volume: 0.1, price: 4400, stop_limit: 4395, sl: 4380, tp: 4420, expiry: 1790900000, comment: 'original'}], specs: {XAUUSD: {digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, point: 0.01}}, quotes: {}, engine: {armed: true, transport_up: true, lease_mine: true, uncertain: [], find_only: false}}, 'state');
  const fetcher = vi.fn(async (_input: RequestInfo | URL, _options?: RequestInit) => new Response(JSON.stringify({ok: true})));
  vi.stubGlobal('fetch', fetcher);
  const report = vi.fn(); const refresh = vi.fn(async () => state);
  render(<TradeBook identityKey={key} api={new Trading(hub)} state={state} ready refresh={refresh} report={report} onPending={() => {}} />);
  fireEvent.click(screen.getByRole('button', {name: 'Edit order'}));
  expect(screen.getByText(/Stop-limit and expiry are preserved/).textContent).toContain('4,395.00');
  expect(screen.getByText(/Stop-limit and expiry are preserved/).textContent).toContain('1790900000');
  fireEvent.change(screen.getByLabelText('Entry'), {target: {value: '4405'}});
  fireEvent.click(screen.getByRole('button', {name: 'Save order'}));
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));
  const sent = JSON.parse(String(fetcher.mock.calls[0]?.[1]?.body));
  expect(fetcher.mock.calls[0]?.[0]).toBe('/v1/trading/core/execution/trade-action');
  expect(sent).toMatchObject({ticket: 88, expected: {stop_limit: 4395, expiry: 1790900000}, operation: {action: 'edit', entry: 4405, sl: 4380, tp: 4420}});
  expect(report).not.toHaveBeenCalled();
});

it('gives a trade placed with neither just a stop, and does not ask for a target', async () => {
  const hub = new Hub('pending-edit-test');
  hub.session.accept({access_token: 'acc', access_expires_in: 900, refresh_token: 'ref', refresh_expires_in: 86400, user: {id: 1, tenant_id: 'pending-edit-test', email: 'test@example.com', name: 'Test', role: 'customer', provider: false, must_change_password: false}});
  const state = stateDecoder({login: 17, server: 'Demo', currency: 'USD', balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [{ticket: 89, symbol: 'XAUUSD', side: 'buy', volume: 0.1, price_open: 4400, sl: 0, tp: 0}], orders: [], specs: {XAUUSD: {digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, point: 0.01}}, quotes: {}, engine: {armed: true, transport_up: true, lease_mine: true, uncertain: [], find_only: false}}, 'state');
  const fetcher = vi.fn(async (_input: RequestInfo | URL, _options?: RequestInit) => new Response(JSON.stringify({ok: true})));
  vi.stubGlobal('fetch', fetcher);
  const report = vi.fn(); const refresh = vi.fn(async () => state);
  render(<TradeBook identityKey={key} api={new Trading(hub)} state={state} ready refresh={refresh} report={report} onPending={() => {}} />);
  fireEvent.click(screen.getByRole('button', {name: 'Set stop'}));
  const target = screen.getByLabelText('Target (optional)') as HTMLInputElement;
  expect([target.value, target.required]).toEqual(['', false]);
  fireEvent.change(screen.getByLabelText('Stop (optional)'), {target: {value: '4380'}});
  fireEvent.click(screen.getByRole('button', {name: 'Save stop and target'}));
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));
  expect(JSON.parse(String(fetcher.mock.calls[0]?.[1]?.body))).toMatchObject({ticket: 89, operation: {action: 'edit', sl: 4380, tp: 0}});
  expect(report).not.toHaveBeenCalled();
});
