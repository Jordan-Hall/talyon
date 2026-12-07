import {afterEach, expect, it, vi} from 'vitest';
import {cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {TradingSettings} from './panels';
import {Trading} from '../api/trading';
import {Hub} from '../api/hub';
import {friendlyError} from '../api/http';
import {SweepGrid} from './sweep-panel';

vi.setConfig({testTimeout: 30000});
afterEach(() => {cleanup(); vi.unstubAllGlobals();});

const GOLD = {id: 'g', name: 'Gold', enabled: true, symbols: ['XAUUSD'], timeframe: 'H1', max_positions: 1};
const LONDON = {...GOLD, id: 'g-london', name: 'Gold · London', enabled: false, split_from: 'g'};
const BTC = {...GOLD, id: 'b', name: 'Bitcoin', symbols: ['BTCUSD']};
const GROUP = {
  combined: {trades: 3, wins: 2, losses: 1, total_r: 2, data_quality: 'm1', sample: [
    {strategy: 'g-london', side: 'Buy', entry: 10, stop: 9, target: 12, exit: 12, r: 2, outcome: 'target', profit: 20},
  ]},
  parts: [{id: 'g-london', trades: 3, total_r: 2}],
  max_positions: 1,
  peak_open: 1,
};

function setup(strategies: object[], refuseSave = false) {
  const hub = new Hub('sessions-test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const live = JSON.stringify({symbols: ['XAUUSD', 'BTCUSD'], strategies, tick_store: 'D:/ticks', record_ticks: true});
  const calls: string[] = [];
  const sent: string[] = [];
  const fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://synthetic.local');
    calls.push(`${init?.method ?? 'GET'} ${url.pathname}${url.search}`);
    if (url.pathname.endsWith('/state')) return new Response('{}', {status: 503});
    if (url.pathname.endsWith('/strategies/b/split')) return new Response(JSON.stringify({
      copies: [{...BTC, id: 'b-asia', name: 'Bitcoin · Asia', enabled: false, split_from: 'b'}],
      notes: ['Bitcoin trades only in Asia, so it has one copy.'],
    }));
    if (url.pathname.endsWith('/group_backtest')) return new Response(JSON.stringify(GROUP));
    if (init?.method === 'PUT') {
      sent.push(String(init.body));
      return refuseSave
        ? new Response(JSON.stringify({error: 'invalid', detail: 'Turn off Gold first: its session copies trade the same hours.'}), {status: 400})
        : new Response(String(init.body));
    }
    return new Response(live);
  });
  vi.stubGlobal('fetch', fetch);
  const report = vi.fn();
  render(<TradingSettings api={new Trading(hub)} strategies={true} ready={true} report={report} />);
  return {calls, sent, report};
}
const card = (name: string) => screen.getByRole('group', {name});

it('lists a copy under its original and tests the sessions together', async () => {
  const {calls} = setup([LONDON, BTC, GOLD]);
  await screen.findByText('Gold · London');
  const legends = [...document.querySelectorAll('fieldset.trading-card > legend')].map((l) => l.textContent);
  expect(legends).toEqual(['Bitcoin', 'Gold', 'Gold · London']);
  expect(card('Gold · London').className).toContain('strategy-copy');
  expect(within(card('Gold')).queryByRole('button', {name: 'Split by session'})).toBeNull();
  expect(within(card('Gold · London')).queryByRole('button', {name: 'Split by session'})).toBeNull();
  expect(within(card('Bitcoin')).queryByRole('button', {name: 'Test the sessions together'})).toBeNull();

  fireEvent.click(within(card('Gold')).getByRole('button', {name: 'Test the sessions together'}));
  expect(await screen.findByText('Gold · London: 3 trades · ▲ +2.00R')).toBeTruthy();
  expect(screen.getByText('At most 1 trade open at once across the copies (limit 1).')).toBeTruthy();
  expect(screen.getByText('M1 path')).toBeTruthy();
  expect(calls).toContain('POST /v1/trading/core/strategies/g/group_backtest?symbol=XAUUSD&bars=1500');
});

it('splits an original after asking, shows the notes and keeps the copies on the next save', async () => {
  const {calls, sent} = setup([BTC]);
  await screen.findByText('Bitcoin');
  fireEvent.click(within(card('Bitcoin')).getByRole('button', {name: 'Split by session'}));
  expect(screen.getByText('Make one copy for each session this strategy trades in. Each copy starts off, and you can change its hours, stop, target and risk.')).toBeTruthy();
  fireEvent.click(screen.getByRole('button', {name: 'Split into session copies'}));
  expect(await screen.findByText('Bitcoin trades only in Asia, so it has one copy.')).toBeTruthy();
  expect(calls).toContain('POST /v1/trading/core/strategies/b/split');
  expect(card('Bitcoin · Asia').className).toContain('strategy-copy');
  expect(within(card('Bitcoin')).queryByRole('button', {name: 'Split by session'})).toBeNull();

  fireEvent.click(within(card('Bitcoin · Asia')).getByRole('radio', {name: /^Off/}));
  fireEvent.click(within(card('Bitcoin · Asia')).getByRole('radio', {name: /^Auto/}));
  fireEvent.click(screen.getByRole('button', {name: 'Save strategies'}));
  await waitFor(() => expect(sent).toHaveLength(1));
  const body = JSON.parse(sent[0]!);
  expect(body.strategies.map((s: {id: string}) => s.id)).toEqual(['b', 'b-asia']);
  expect(body.strategies[1].split_from).toBe('b');
  expect(body.tick_store).toBe('D:/ticks');
  expect(body.record_ticks).toBe(true);
});

it("shows the engine's words when a copy cannot be turned on beside its original", async () => {
  const {report} = setup([GOLD, LONDON], true);
  await screen.findByText('Gold · London');
  fireEvent.click(within(card('Gold · London')).getByRole('radio', {name: /^Auto/}));
  fireEvent.click(screen.getByRole('button', {name: 'Save strategies'}));
  await waitFor(() => expect(report).toHaveBeenCalled());
  expect(friendlyError(report.mock.calls[0]![0])).toBe('Turn off Gold first: its session copies trade the same hours.');
});

it('draws the settings grid with the best pair marked and a dash for a pair that could not be tried', () => {
  render(<SweepGrid grid={{
    x: {key: 'stop_atr', values: [1, 2]}, x_label: 'Stop (× ATR)', y: {key: 'target_r', values: [1.5, 3]}, y_label: 'Target (R)',
    cells: [{total_r: 1}, {total_r: -2}, {total_r: 0, invalid: 'The target is inside the stop.'}, {total_r: 4}],
    best: 3, data_quality: 'bars', symbol: 'XAUUSD', timeframe: 'H1', words: ['Chance this result is luck: 20%.'],
  }} />);
  expect(screen.getByRole('row', {name: '1.5 ▲ +1.0 ▼ −2.0'})).toBeTruthy();
  expect(screen.getByRole('row', {name: '3 — ★ ▲ +4.0'})).toBeTruthy();
  expect(screen.getByText('Chance this result is luck: 20%.')).toBeTruthy();
  expect(screen.getByText('Target (R) going down, Stop (× ATR) going across')).toBeTruthy();
});
