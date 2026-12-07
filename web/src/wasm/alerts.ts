// The shared price-alert rule (gd-core `alert_rules`, through WASM): the same
// decision the phone engine and the hub backstop make for one quote.
import { loadExecutionPolicy } from './policy';
import type { AlertRule } from '../trading/alert-rules';

export interface AlertFire { price: number; at_ms: number; upward: boolean; reference: number | null; change_pct: number | null }
export interface AlertStep {
  state: unknown;
  fired: AlertFire | null;
  expired: boolean;
  triggerId: string | null;
  text: [string, string] | null;
}

type Evaluate = (input: string) => string;
let evaluate: Promise<Evaluate | null> | null = null;

/** The WASM entry point, or null on a build without it (the hub backstop still watches). */
export function priceAlertEvaluator(load: () => Promise<unknown> = loadExecutionPolicy): Promise<Evaluate | null> {
  evaluate ??= load().then(module => {
    const fn = (module as { evaluate_price_alert?: unknown }).evaluate_price_alert;
    return typeof fn === 'function' ? (fn as Evaluate) : null;
  }).catch(() => null);
  return evaluate;
}

export function resetPriceAlertEvaluator() { evaluate = null; }

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** Decode the rule's answer; anything unexpected is no firing. */
export function decodeStep(raw: string): AlertStep | null {
  const value: unknown = JSON.parse(raw);
  if (!record(value) || value.ok !== true) return null;
  const fired = record(value.fired) && typeof value.fired.price === 'number' && typeof value.fired.at_ms === 'number'
    ? {
      price: value.fired.price, at_ms: value.fired.at_ms, upward: value.fired.upward === true,
      reference: typeof value.fired.reference === 'number' ? value.fired.reference : null,
      change_pct: typeof value.fired.change_pct === 'number' ? value.fired.change_pct : null,
    }
    : null;
  const text = Array.isArray(value.text) && value.text.length === 2 && value.text.every(t => typeof t === 'string')
    ? [value.text[0] as string, value.text[1] as string] as [string, string] : null;
  return { state: value.state ?? null, fired, expired: value.expired === true, triggerId: typeof value.trigger_id === 'string' ? value.trigger_id : null, text };
}

export function stepPriceAlert(fn: Evaluate, rule: AlertRule, state: unknown, price: number, timeMs: number): AlertStep | null {
  return decodeStep(fn(JSON.stringify({ rule, state, price, time_ms: timeMs })));
}
