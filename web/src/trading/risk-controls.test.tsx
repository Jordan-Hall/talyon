import {cleanup, fireEvent, render, screen, waitFor} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import {TradingSettings} from './panels';
import {chooseLayerMode, layerMode, riskPatch, validateRiskSettings} from './risk-controls';
import {Trading, type Json} from '../api/trading';
import {Hub} from '../api/hub';

afterEach(() => {cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals();});
const settings = {
  account_risk_cap_pct: 6, signal_daily_loss_pct: 3,
  default_rules: {breakeven: {enabled: true, trigger: {unit: 'pips', value: 20}, lock_pips: 0}, trailing: {enabled: true, activate_after: {unit: 'pips', value: 30}, distance_pips: 20, step_pips: 5}, layering: {enabled: true, count: 3}},
  daily_target: {enabled: false, target_pct: 2, mode: 'stop', reduced_risk_pct: 0.25, trail_pct: 0.25, step_pct: 0.05, lock_target: true},
  signal_channels: [{id: 'source', mode: 'notify'}], symbols: ['XAUUSD'], rules: {XAUUSD: {custom: true}},
};

it('saves daily target and protection edits while retaining fresh unrelated settings', async () => {
  const hub = new Hub('risk-test');
  hub.session.accept({access_token: 'acc', access_expires_in: 900, refresh_token: 'ref', refresh_expires_in: 86400, user: {id: 1, tenant_id: 'risk-test', email: 'test@example.com', name: 'Test', role: 'customer', provider: false, must_change_password: false}});
  const api = new Trading(hub);
  let reads = 0;
  let sent: {[key: string]: Json} | null = null;
  const fresh = {...settings, signal_channels: [{id: 'source', mode: 'auto'}], default_rules: {...settings.default_rules, layering: {enabled: true, count: 5}, trailing: {...settings.default_rules.trailing, step_pips: 7}}};
  const fetcher = vi.fn(async (_input: RequestInfo | URL, options?: RequestInit) => {
    if (options?.method === 'PUT') { sent = JSON.parse(String(options.body)); return new Response(JSON.stringify(sent)); }
    return new Response(JSON.stringify(++reads === 1 ? settings : fresh));
  });
  vi.stubGlobal('fetch', fetcher);
  const report = vi.fn();
  render(<TradingSettings api={api} strategies={false} ready report={report} />);
  await waitFor(() => expect(screen.getByLabelText('Daily target %')).toHaveProperty('value', '2'));
  fireEvent.click(screen.getByLabelText('Daily target on'));
  fireEvent.change(screen.getByLabelText('Daily target %'), {target: {value: '4'}});
  fireEvent.change(screen.getByLabelText('Once the target is reached'), {target: {value: 'reduce'}});
  fireEvent.change(screen.getByLabelText('Move stop to entry after: measured in'), {target: {value: 'cash'}});
  fireEvent.change(screen.getByLabelText('Move stop to entry after'), {target: {value: '25'}});
  fireEvent.click(screen.getByRole('button', {name: 'Save protections'}));
  await screen.findByText('Saved.');
  expect(sent).toMatchObject({daily_target: {...settings.daily_target, enabled: true, target_pct: 4, mode: 'reduce'}, default_rules: {breakeven: {enabled: true, trigger: {unit: 'cash', value: 25}, lock_pips: 0}, trailing: {...settings.default_rules.trailing, step_pips: 7}, layering: {count: 5}}, signal_channels: [{mode: 'auto'}], rules: settings.rules});
  expect(report).not.toHaveBeenCalled();
  expect(fetcher.mock.calls.filter(([, options]) => options?.method === 'PUT')).toHaveLength(1);
});

it('rejects invalid protection and target limits without modifying the source', () => {
  for (const [field, value] of [['daily_target.target_pct', 101], ['daily_target.trail_pct', 51], ['default_rules.breakeven.trigger.value', NaN], ['default_rules.trailing.distance_pips', 0]] as const) {
    const draft = riskPatch(settings, field, value);
    expect(() => validateRiskSettings(draft)).toThrow();
  }
  expect(settings.default_rules.trailing.distance_pips).toBe(20);
  expect(() => validateRiskSettings(settings)).not.toThrow();
});

it('names the two ways of layering and saves add with the trade with its own fields', async () => {
  const hub = new Hub('layer-test');
  hub.session.accept({access_token: 'acc', access_expires_in: 900, refresh_token: 'ref', refresh_expires_in: 86400, user: {id: 1, tenant_id: 'layer-test', email: 'test@example.com', name: 'Test', role: 'customer', provider: false, must_change_password: false}});
  let sent: {[key: string]: Json} | null = null;
  const live = {...settings, default_rules: {...settings.default_rules, layering: {enabled: true, count: 3, lot_rule: {rule: 'same'}, sl_mode: 'shared', tp_pips: null, mode: {mode: 'pips', spacing_pips: 15}}}};
  vi.stubGlobal('fetch', vi.fn(async (_input: RequestInfo | URL, options?: RequestInit) => {
    if (options?.method === 'PUT') { sent = JSON.parse(String(options.body)); return new Response(JSON.stringify(sent)); }
    return new Response(JSON.stringify(live));
  }));
  render(<TradingSettings api={new Trading(hub)} strategies={false} ready report={vi.fn()} />);
  await waitFor(() => expect(screen.getByLabelText('Spacing (pips)')).toHaveProperty('value', '15'));
  expect((screen.getByRole('radio', {name: /^Add on pullbacks \(against the move\)/}) as HTMLInputElement).checked).toBe(true);
  fireEvent.change(screen.getByLabelText('Where'), {target: {value: 'levels'}});
  expect(screen.getByLabelText('Least gap between layers (pips)')).toHaveProperty('value', '10');
  fireEvent.click(screen.getByRole('radio', {name: /^Add with the trade/}));
  expect(screen.getByLabelText('Add every (R)')).toHaveProperty('value', '1');
  expect(screen.getByLabelText('Most adds')).toHaveProperty('value', '2');
  fireEvent.change(screen.getByLabelText('Add every (R)'), {target: {value: '1.5'}});
  fireEvent.click(screen.getByLabelText('Only after break-even'));
  fireEvent.click(screen.getByRole('button', {name: 'Save protections'}));
  await screen.findByText('Saved.');
  expect(sent!.default_rules).toMatchObject({layering: {enabled: true, count: 3, lot_rule: {rule: 'same'}, sl_mode: 'shared', tp_pips: null,
    mode: {mode: 'with_trade', step_r: 1.5, max_adds: 2, require_protected: false}}});
  // profit-locked adds: on, the break-even choice gives way to how much to keep
  fireEvent.click(screen.getByLabelText(/^Lock profit on every add/));
  expect(screen.queryByLabelText('Only after break-even')).toBeNull();
  fireEvent.change(screen.getByLabelText('Keep at least (R, 0 = break-even)'), {target: {value: '0.5'}});
  fireEvent.click(screen.getByRole('button', {name: 'Save protections'}));
  await waitFor(() => expect((sent!.default_rules as {[k: string]: Json} & {layering: {mode: {lock_r?: number}}}).layering.mode.lock_r).toBe(0.5));
  fireEvent.click(screen.getByLabelText(/^Lock profit on every add/));
  expect(screen.getByLabelText('Only after break-even')).toBeTruthy();
});

it('checks layering the way gd-core does', () => {
  const withMode = (mode: Json, enabled = true) => ({...settings, default_rules: {...settings.default_rules, layering: {enabled, count: 3, mode}}});
  expect(layerMode(settings)).toEqual({mode: 'pips', spacing_pips: 20});
  expect(chooseLayerMode({mode: 'with_trade', step_r: 3, max_adds: 4, require_protected: false}, 'with_trade')).toEqual({mode: 'with_trade', step_r: 3, max_adds: 4, require_protected: false});
  expect(chooseLayerMode({mode: 'pips', spacing_pips: 15}, 'with_trade')).toEqual({mode: 'with_trade', step_r: 1, max_adds: 2, require_protected: true});
  expect(() => validateRiskSettings(withMode({mode: 'with_trade', step_r: 1, max_adds: 2, require_protected: true}))).not.toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'with_trade', step_r: 0, max_adds: 2}))).toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'with_trade', step_r: 1, max_adds: 11}))).toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'with_trade', step_r: 1, max_adds: 2, lock_r: 0.5}))).not.toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'with_trade', step_r: 1, max_adds: 2, lock_r: null}))).not.toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'with_trade', step_r: 1, max_adds: 2, lock_r: 11}))).toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'pips', spacing_pips: 0}))).toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'pips', spacing_pips: 0}, false))).not.toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'levels', min_gap_pips: -1}))).toThrow();
  expect(() => validateRiskSettings(withMode({mode: 'levels', min_gap_pips: 0}))).not.toThrow();
});

it('turns the drift monitor on without touching its other keys', () => {
  const before = {drift_monitor: {enabled: false, min_trades: 30}} as {[key: string]: Json};
  const after = riskPatch(before, 'drift_monitor.enabled', true);
  expect(after.drift_monitor).toEqual({enabled: true, min_trades: 30});
  expect(before.drift_monitor).toEqual({enabled: false, min_trades: 30});
});

it('writes the currency and leverage caps at the top level and refuses out-of-range values', () => {
  const s = riskPatch(riskPatch({other: 1}, 'currency_exposure_cap_pct', 4), 'account_max_leverage', 10);
  expect(s).toEqual({other: 1, currency_exposure_cap_pct: 4, account_max_leverage: 10});
  expect(() => validateRiskSettings(s)).not.toThrow();
  expect(() => validateRiskSettings({...s, account_max_leverage: 900})).toThrow();
  expect(() => validateRiskSettings({...s, currency_exposure_cap_pct: -1})).toThrow();
});
