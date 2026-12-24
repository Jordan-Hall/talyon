// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, describe, expect, it } from 'vitest';
import { loadExecutionPolicy } from './policy';
import { decodeStep, priceAlertEvaluator, resetPriceAlertEvaluator, stepPriceAlert } from './alerts';
import type { AlertRule } from '../trading/alert-rules';

const rule: AlertRule = {
  id: 'a1', symbol: 'XAUUSD', trigger: { type: 'cross', level: 2400, direction: 'either' }, side: 'mid',
  repeat: 'once', cooldown_ms: 60_000, expires_ms: null, note: 'London', sound: 'default', paused: false,
  version: 3, created_ms: 1, updated_ms: 1,
};

beforeAll(async () => {
  const bytes = await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm', import.meta.url));
  await loadExecutionPolicy(Uint8Array.from(bytes));
  resetPriceAlertEvaluator();
});

describe('the shared price-alert rule through WASM', () => {
  it('learns the side, fires on the cross once, with the apps\' words and trigger id', async () => {
    const fn = await priceAlertEvaluator();
    expect(fn).not.toBeNull();
    const first = stepPriceAlert(fn!, rule, null, 2399, 1_000)!;
    expect(first.fired).toBeNull();
    const second = stepPriceAlert(fn!, rule, first.state, 2401.5, 2_000)!;
    expect(second.fired).toMatchObject({ price: 2401.5, at_ms: 2_000, upward: true });
    expect(second.triggerId).toBe('a1:3:2000');
    expect(second.text).toEqual(['Gold price alert', 'Price crossed above 2400. Now 2401.5. London']);
    const third = stepPriceAlert(fn!, rule, second.state, 2399, 3_000)!;
    expect(third.fired).toBeNull();
  });

  it('measures a % move within its window and honours expiry', async () => {
    const fn = (await priceAlertEvaluator())!;
    const pct: AlertRule = { ...rule, trigger: { type: 'pct_move', pct: 1, window_ms: 3_600_000, direction: 'down' }, expires_ms: 500_000 };
    let state: unknown = null;
    for (const [t, p] of [[1_000, 100], [60_000, 99.5]] as const) state = stepPriceAlert(fn, pct, state, p, t)!.state;
    expect(stepPriceAlert(fn, pct, state, 98.9, 120_000)!.fired?.change_pct).toBeCloseTo(-1.1, 5);
    expect(stepPriceAlert(fn, pct, null, 50, 600_000)!.expired).toBe(true);
  });
});

it('treats an invalid or failed answer as no firing', () => {
  expect(decodeStep('{"ok":false,"error":"bad"}')).toBeNull();
  expect(decodeStep('{"ok":true,"state":{},"fired":{"price":"x"}}')?.fired).toBeNull();
});

it('falls back to the hub backstop when the WASM build has no alert rule', async () => {
  resetPriceAlertEvaluator();
  await expect(priceAlertEvaluator(async () => ({}))).resolves.toBeNull();
  resetPriceAlertEvaluator();
});
