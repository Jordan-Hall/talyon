import {afterEach, expect, it, vi} from 'vitest';
import {cleanup, fireEvent, render, screen, waitFor, within} from '@testing-library/react';
import {TradingSettings} from './panels';
import {Trading} from '../api/trading';
import {Hub} from '../api/hub';
import {FULL_STRATEGY, OLD_STRATEGY} from './strategy-builder.fixtures';

// Each test walks the whole builder in jsdom: slow when the full suite runs in parallel.
vi.setConfig({testTimeout: 30000});
afterEach(() => {cleanup(); vi.unstubAllGlobals();});

// The engine's shape (rules::strategy::Backtest), trimmed to what the page reads.
const BACKTEST = {trades: 12, wins: 6, losses: 6, total_r: 4.5, data_quality: 'bars', by_session: {
  sessions: [
    {key: 'asia', label: 'Asia (22:00-07:00)', trades: 5, wins: 1, losses: 4, total_r: -3, average_r: -0.6},
    {key: 'london', label: 'London (07:00-16:30)', trades: 7, wins: 5, losses: 2, total_r: 7.5, average_r: 1.0714},
  ],
  blocks: [{key: 'block_0', label: '00:00-07:00', trades: 5, total_r: -3}, {key: 'block_1', label: '07:00-12:00', trades: 7, total_r: 7.5}],
  days: [{key: 'mon', label: 'Monday', trades: 12, wins: 6, losses: 6, total_r: 4.5}],
  suggested_uk_hours: [2, 2, 2, 2, 2, 0, 0],
}};

function setup(state?: Record<string, unknown>) {
  const hub = new Hub('stepper-test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const live = `{"symbols":["XAUUSD","BTCUSD"],"strategies":[${FULL_STRATEGY},${OLD_STRATEGY}],"other_setting":42}`;
  const sent: string[] = [];
  const tests: string[] = [];
  const fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = new URL(String(input), 'http://synthetic.local').pathname;
    if (path.endsWith('/backtest')) { tests.push(String(init?.body)); return new Response(JSON.stringify(BACKTEST)); }
    if (path.endsWith('/state')) return state ? new Response(JSON.stringify(state)) : new Response('{}', {status: 503});
    if (init?.method === 'PUT') { sent.push(String(init.body)); return new Response(String(init.body)); }
    return new Response(live);
  });
  vi.stubGlobal('fetch', fetch);
  render(<TradingSettings api={new Trading(hub)} strategies={true} ready={true} report={vi.fn()} />);
  return {sent, fetch, tests};
}
const card = (name: string) => screen.getByRole('group', {name});
const next = () => fireEvent.click(screen.getByRole('button', {name: 'Next'}));

it('walks all seven steps and saves untouched strategies byte for byte', async () => {
  const {sent} = setup();
  await screen.findByText('Gold full');
  fireEvent.click(within(card('Gold full')).getByRole('button', {name: 'Edit'}));
  expect(screen.getByText('Step 1 of 7')).toBeTruthy();
  for (const box of ['SP500', 'NAS100', 'GER40', 'BTCUSD']) expect(screen.getByRole('checkbox', {name: box})).toBeTruthy();
  for (let step = 2; step <= 7; step++) { next(); expect(screen.getByText(`Step ${step} of 7`)).toBeTruthy(); }
  expect(screen.getByText(/^Enters on any of/)).toBeTruthy();
  fireEvent.click(screen.getByRole('button', {name: 'Test on recent candles'}));
  expect(await screen.findByText('Replay complete: 12 trades · ▲ +4.50R · Won 50%')).toBeTruthy();
  expect(screen.getByText('Bars only')).toBeTruthy();
  expect(screen.getByText('▲ Lost in Asia.')).toBeTruthy();
  expect(screen.getByRole('row', {name: /Asia \(22:00-07:00\) 5 20% ▼ −0.60R ▼ −3.00R/})).toBeTruthy();
  fireEvent.click(screen.getByRole('button', {name: 'Done'}));
  const top = within(card('Gold full'));
  fireEvent.click(top.getByRole('radio', {name: /^Off/}));
  fireEvent.click(top.getByRole('radio', {name: /^Alert/}));
  fireEvent.click(within(card('Old one')).getByRole('radio', {name: /^Auto/}));
  fireEvent.click(within(card('Old one')).getByRole('radio', {name: /^Off/}));
  fireEvent.click(screen.getByRole('button', {name: 'Save strategies'}));
  await waitFor(() => expect(sent).toHaveLength(1));
  const body = JSON.parse(sent[0]!);
  expect(JSON.stringify(body.strategies[0])).toBe(FULL_STRATEGY);
  expect(JSON.stringify(body.strategies[1])).toBe(OLD_STRATEGY);
  expect(body.strategies).toEqual([JSON.parse(FULL_STRATEGY), JSON.parse(OLD_STRATEGY)]);
  expect(body.other_setting).toBe(42);
});

it('builds triggers, confirmations and exits on an old strategy, and Cancel puts it back', async () => {
  const {sent} = setup();
  await screen.findByText('Old one');
  fireEvent.click(within(card('Old one')).getByRole('button', {name: 'Edit'}));
  fireEvent.change(screen.getByRole('textbox', {name: 'Name'}), {target: {value: 'Renamed'}});
  fireEvent.click(screen.getByRole('button', {name: '✕ Cancel'}));
  expect(screen.getByText('Old one')).toBeTruthy();
  expect(screen.queryByText('Renamed')).toBeNull();

  fireEvent.click(within(card('Old one')).getByRole('button', {name: 'Edit'}));
  fireEvent.click(screen.getByRole('checkbox', {name: 'GER40'}));
  next();
  fireEvent.click(screen.getByRole('button', {name: 'Add another trigger'}));
  fireEvent.change(screen.getByRole('spinbutton', {name: 'Candles'}), {target: {value: '3'}});
  next();
  fireEvent.click(screen.getByRole('button', {name: 'Add confirmation'}));
  expect(screen.getByText('Trend agrees (EMA 20 over 50 on H1)')).toBeTruthy();
  next(); next();
  expect(screen.getByText(/replace the account's break-even and trailing/)).toBeTruthy();
  fireEvent.click(screen.getByRole('switch', {name: 'Move stop to break-even'}));
  fireEvent.click(screen.getByRole('switch', {name: 'Add with the trade'}));
  fireEvent.change(screen.getByRole('spinbutton', {name: 'Lock in (R beyond the entry)'}), {target: {value: '1'}});
  expect(screen.getByRole('alert').textContent).toMatch(/lock in less/);
  expect(screen.getByRole('button', {name: 'Next'}).hasAttribute('disabled')).toBe(true);
  fireEvent.change(screen.getByRole('spinbutton', {name: 'Lock in (R beyond the entry)'}), {target: {value: '0.1'}});
  next(); next();
  fireEvent.click(screen.getByRole('button', {name: 'Done'}));
  fireEvent.click(screen.getByRole('button', {name: 'Save strategies'}));
  await waitFor(() => expect(sent).toHaveLength(1));
  const saved = JSON.parse(sent[0]!).strategies[1];
  expect(saved).toMatchObject({
    symbols: ['XAUUSD', 'GER40'],
    also: [{kind: 'structure_break', kinds: ['bos', 'choch']}], within_bars: 3,
    confirmations: [{kind: 'ema_trend', fast: 20, slow: 50, timeframe: ''}],
    exits: {breakeven_r: 1, lock_r: 0.1, trail_after_r: 0, trail_atr: 1, target_at_level: false, level_min_r: 0.5, level_buffer_atr: 0.1,
      pyramid: {step_r: 1, max_adds: 2, require_protected: true, lot_rule: {rule: 'same'}}},
  });
  expect(saved).not.toHaveProperty('combine');
  expect(JSON.parse(sent[0]!).symbols).toEqual(['XAUUSD', 'BTCUSD']);
});

it('opens a new strategy in the builder and Cancel takes it away again', async () => {
  setup();
  await screen.findByText('Old one');
  fireEvent.click(screen.getByRole('button', {name: 'Add strategy'}));
  expect(screen.getByText('Step 1 of 7')).toBeTruthy();
  expect((screen.getByRole('checkbox', {name: 'SP500'}) as HTMLInputElement).checked).toBe(false);
  fireEvent.click(screen.getByRole('button', {name: '✕ Cancel'}));
  expect(screen.queryByText('New strategy')).toBeNull();
  expect(screen.queryByText('Step 1 of 7')).toBeNull();
});

it('switches stops and targets at structure in the stop and target step', async () => {
  const {sent} = setup();
  await screen.findByText('Old one');
  fireEvent.click(within(card('Old one')).getByRole('button', {name: 'Edit'}));
  next(); next(); next();
  expect(screen.getByText('Step 4 of 7')).toBeTruthy();
  expect(screen.queryByText(/trusted after entry/)).toBeNull();
  fireEvent.change(screen.getByRole('combobox', {name: 'Stop'}), {target: {value: 'level'}});
  expect(screen.getByText(/^Stops and targets at structure are trusted after entry/)).toBeTruthy();
  fireEvent.click(screen.getByRole('checkbox', {name: 'Fair value gaps'}));
  fireEvent.click(screen.getByRole('radio', {name: /^Next level/}));
  fireEvent.change(screen.getByRole('spinbutton', {name: 'At least (R away)'}), {target: {value: '1.5'}});
  expect(screen.getByText('0 skips the trade; more places the target this many times the risk instead.')).toBeTruthy();
  fireEvent.change(screen.getByRole('spinbutton', {name: 'Longest stop (ATR)'}), {target: {value: '0.1'}});
  expect(screen.getByRole('alert').textContent).toMatch(/shortest stop/);
  fireEvent.change(screen.getByRole('spinbutton', {name: 'Longest stop (ATR)'}), {target: {value: '8'}});
  next(); next(); next();
  expect(screen.getByText(/^Stop beyond the nearest support or resistance, day\/week\/month level, session high or low, fair value gap/)).toBeTruthy();
  fireEvent.click(screen.getByRole('button', {name: 'Done'}));
  fireEvent.click(screen.getByRole('button', {name: 'Save strategies'}));
  await waitFor(() => expect(sent).toHaveLength(1));
  const saved = JSON.parse(sent[0]!).strategies[1];
  expect(saved.stop).toEqual({mode: 'level', kinds: ['sr', 'period', 'session', 'fvg'], pad_atr: 0.1, pad_pips: 0, min_stop_atr: 0.25, max_stop_atr: 8});
  expect(saved.target).toEqual({mode: 'next_level', kinds: ['sr', 'period', 'session', 'swing'], min_r: 1.5, buffer_atr: 0.1, buffer_pips: 0, fallback_r: 0});
  expect(saved.tp_r).toBe(1.5);
});

it('Trade only these hours adds a switched-off copy with the hours that made money', async () => {
  const {sent} = setup();
  await screen.findByText('Gold full');
  fireEvent.click(within(card('Gold full')).getByRole('button', {name: 'Edit'}));
  for (let step = 2; step <= 7; step++) next();
  fireEvent.click(screen.getByRole('button', {name: 'Test on recent candles'}));
  fireEvent.click(await screen.findByRole('button', {name: 'Trade only these hours'}));
  expect(screen.getByText(/Added a copy that trades only these hours/)).toBeTruthy();
  fireEvent.click(screen.getByRole('button', {name: 'Done'}));
  fireEvent.click(screen.getByRole('button', {name: 'Save strategies'}));
  await waitFor(() => expect(sent).toHaveLength(1));
  const body = JSON.parse(sent[0]!);
  expect(body.strategies).toHaveLength(3);
  const copy = body.strategies[2];
  expect(copy.name).toBe('Gold full, best hours');
  expect(copy.enabled).toBe(false);
  expect(copy.alert).toBe(false);
  expect(copy.evidence).toBeUndefined();
  expect(copy.session.uk_hours).toEqual([2, 2, 2, 2, 2, 0, 0]);
  expect(copy.session.days).toEqual([true, true, true, true, true, false, false]);
  expect(copy.id).not.toBe(body.strategies[0].id);
});

it('tests from the start balance and compounding the owner sets, and sends both', async () => {
  const {tests} = setup();
  await screen.findByText('Gold full');
  fireEvent.click(within(card('Gold full')).getByRole('button', {name: 'Edit'}));
  for (let step = 2; step <= 7; step++) next();
  // No connected account: 10,000, not compounding.
  const start = screen.getByRole('textbox', {name: 'Start balance'}) as HTMLInputElement;
  expect(start.value).toBe('10000');
  fireEvent.click(screen.getByRole('button', {name: 'Test on recent candles'}));
  await waitFor(() => expect(tests).toHaveLength(1));
  expect(JSON.parse(tests[0]!)).toEqual({start_balance: 10000, compounding: false});
  fireEvent.change(start, {target: {value: 'abc'}});
  expect(screen.getByText(/Start balance: type a number/)).toBeTruthy();
  expect(screen.getByRole('button', {name: 'Test on recent candles'}).hasAttribute('disabled')).toBe(true);
  fireEvent.change(start, {target: {value: '2,500'}});
  fireEvent.click(screen.getByRole('switch', {name: 'Compounding'}));
  fireEvent.click(screen.getByRole('button', {name: 'Test on recent candles'}));
  await waitFor(() => expect(tests).toHaveLength(2));
  expect(JSON.parse(tests[1]!)).toEqual({start_balance: 2500, compounding: true});
});

it('starts a test from the connected account balance, in its currency', async () => {
  setup({login: 1, server: 'Demo', currency: 'GBP', balance: 4321.5, equity: 4321.5, timestamp_ms: 0, positions: [], orders: [], specs: {}, quotes: {}});
  await screen.findByText('Gold full');
  fireEvent.click(within(card('Gold full')).getByRole('button', {name: 'Edit'}));
  for (let step = 2; step <= 7; step++) next();
  const start = await screen.findByRole('textbox', {name: 'Start balance (GBP)'}) as HTMLInputElement;
  expect(start.value).toBe('4321.5');
});
