import { Problem } from '../api/http';
import { moduleOnce } from './module-once';

type WasmInput = BufferSource | WebAssembly.Module;
export type ExecutionCalculation =
  | { kind: 'protected_entry_risk'; risk_cash: number }
  | { kind: 'size_for_budget'; volume: number }
  | { kind: 'partial_close_volume'; volume: number | null };
export type ExecutionPolicyResult =
  | { ok: true; result: ExecutionCalculation }
  | { ok: false; error: string };

/** Shared Rust arithmetic only; it does not verify accounts or authorize orders. */
export const loadExecutionPolicy = moduleOnce(async (input?: WasmInput) => {
  try {
    const module = await import('./generated/talyon_core/talyon_core.js');
    await module.default(input === undefined ? undefined : { module_or_path: input });
    return module;
  } catch {
    throw new Problem('The shared execution policy WASM module could not load.');
  }
});

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
function positive(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0;
}
function decode(raw: string): ExecutionPolicyResult {
  const value: unknown = JSON.parse(raw);
  if (record(value)) {
    if (value.ok === false && typeof value.error === 'string' && /^[a-z_]+$/.test(value.error)) {
      return { ok: false, error: value.error };
    }
    if (value.ok === true && record(value.result)) {
      const result = value.result;
      if (result.kind === 'protected_entry_risk' && positive(result.risk_cash)) {
        return { ok: true, result: { kind: result.kind, risk_cash: result.risk_cash } };
      }
      if (result.kind === 'size_for_budget' && positive(result.volume)) {
        return { ok: true, result: { kind: result.kind, volume: result.volume } };
      }
      if (result.kind === 'partial_close_volume' && (result.volume === null || positive(result.volume))) {
        return { ok: true, result: { kind: result.kind, volume: result.volume } };
      }
    }
  }
  throw new Problem('The shared execution policy returned an invalid calculation.');
}

/** Keep original JSON text: JavaScript Number cannot preserve every Int64 literal. */
export async function evaluateExecutionPolicy(inputJson: string): Promise<ExecutionPolicyResult> {
  const limit = 1024 * 1024;
  if (inputJson.length > limit || new TextEncoder().encode(inputJson).byteLength > limit) {
    return { ok: false, error: 'input_too_large' };
  }
  const module = await loadExecutionPolicy();
  return decode(module.evaluate_execution_policy(inputJson));
}


export type ReceiptStartResult =
  | { ok: true; decision: { kind: 'fresh' } | { kind: 'replay'; result_json: string } | { kind: 'uncertain'; reason: string } }
  | { ok: false; error: 'input_too_large' | 'invalid_request' };

/** Raw JSON strings preserve receipt identity. Fresh requires an atomic durable
 * host commit before dispatch; this calculator never authorizes or releases risk. */
export async function evaluateReceiptStart(inputJson: string): Promise<ReceiptStartResult> {
  const limit = 1024 * 1024;
  if (inputJson.length > limit || new TextEncoder().encode(inputJson).byteLength > limit) {
    return { ok:false, error:'input_too_large' };
  }
  const module = await loadExecutionPolicy();
  if (!('evaluate_receipt_start' in module) || typeof module.evaluate_receipt_start !== 'function') {
    throw new Problem('The shared receipt policy WASM module is unavailable.');
  }
  const raw: unknown = module.evaluate_receipt_start(inputJson);
  if (typeof raw !== 'string') throw new Problem('The shared receipt policy returned an invalid decision.');
  const value: unknown = JSON.parse(raw);
  if (record(value)) {
    if (value.ok === false && (value.error === 'input_too_large' || value.error === 'invalid_request')) return {ok:false,error:value.error};
    if (value.ok === true && record(value.decision)) {
      const decision = value.decision;
      if (decision.kind === 'fresh') return {ok:true,decision:{kind:'fresh'}};
      if (decision.kind === 'replay' && typeof decision.result_json === 'string') return {ok:true,decision:{kind:'replay',result_json:decision.result_json}};
      if (decision.kind === 'uncertain' && typeof decision.reason === 'string') return {ok:true,decision:{kind:'uncertain',reason:decision.reason}};
    }
  }
  throw new Problem('The shared receipt policy returned an invalid decision.');
}
