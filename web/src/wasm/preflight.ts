import { bool, DecodeError, decodeJson, object, oneOf, str, num, type Decoder } from '../api/decode';
import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

const age: Decoder<string> = (value, path) => {
  const text = str(value, path);
  if (!/^(0|[1-9]\d*|-[1-9]\d*)$/.test(text) || text.length > 20
      || BigInt(text) < -9223372036854775808n || BigInt(text) > 9223372036854775807n) {
    throw new DecodeError(path, 'exact signed 64-bit age');
  }
  return text;
};
const risk: Decoder<number> = (value, path) => {
  const cash = num(value, path);
  if (cash < 0) throw new DecodeError(path, 'nonnegative finite risk');
  return cash;
};
export type EntryPreflightDecision =
  | { kind: 'non_entry' }
  | { kind: 'entry'; risk_cash: number; unprotected: boolean }
  | { kind: 'refused'; refusal: { kind: 'invalid' | 'uncertain'; reason: string }
      | { kind: 'stale' | 'stale_quote'; reason: string } };
export type EntryPreflightResult =
  | { ok: true; decision: EntryPreflightDecision }
  | { ok: false; error: 'invalid_request' | 'input_too_large' };

const decodeResult: Decoder<EntryPreflightResult> = (value, path) => {
  if (!object({ok: bool})(value, path).ok) {
    return {ok: false, error: object({error: oneOf(['invalid_request', 'input_too_large'])})(value, path).error};
  }
  const raw = object({decision: (input: unknown) => input})(value, path).decision;
  const kind = object({kind: oneOf(['non_entry', 'entry', 'refused'])})(raw, path).kind;
  if (kind === 'non_entry') return {ok: true, decision: {kind}};
  if (kind === 'entry') {
    const result = object({risk_cash: risk, unprotected: bool})(raw, path);
    return {ok: true, decision: {kind, ...result}};
  }
  const refusal = object({refusal: (input: unknown) => input})(raw, path).refusal;
  const refusalKind = object({kind: oneOf(['invalid', 'uncertain', 'stale', 'stale_quote'])})(refusal, path).kind;
  const reason = object({reason: refusalKind === 'stale' || refusalKind === 'stale_quote' ? age : str})(refusal, path).reason;
  return {ok: true, decision: {kind, refusal: {kind: refusalKind, reason}}};
};

/** Native entry checks only. Hosts still need verified authority, complete books,
 * the shared cap policy and a durable reservation before any broker dispatch. */
export async function evaluateEntryPreflight(inputJson: string): Promise<EntryPreflightResult> {
  const limit = 1024 * 1024;
  if (inputJson.length > limit || new TextEncoder().encode(inputJson).byteLength > limit) {
    return {ok: false, error: 'input_too_large'};
  }
  const module = await loadExecutionPolicy();
  if (!('evaluate_entry_preflight' in module) || typeof module.evaluate_entry_preflight !== 'function') {
    throw new Problem('The shared entry preflight WASM module is unavailable.');
  }
  const output: unknown = module.evaluate_entry_preflight(inputJson);
  if (typeof output !== 'string') throw new Problem('The shared entry preflight returned an invalid result.');
  return decodeJson(decodeResult, output);
}

export type AdmissionCapResult = {ok: true; cap_cash: number} | {ok: false; error: string};
const decodeCap: Decoder<AdmissionCapResult> = (value, path) => {
  if (object({ok: bool})(value, path).ok) {
    return {ok: true, cap_cash: object({cap_cash: risk})(value, path).cap_cash};
  }
  return {ok: false, error: object({error: str})(value, path).error};
};

/** Strategy records must be a projection of trusted host settings. This shares
 * native minimum-lot cap rules; it cannot reserve cash or grant an override. */
export async function evaluateAdmissionCap(inputJson: string): Promise<AdmissionCapResult> {
  const limit = 1024 * 1024;
  if (inputJson.length > limit || new TextEncoder().encode(inputJson).byteLength > limit) {
    return {ok: false, error: 'input_too_large'};
  }
  const module = await loadExecutionPolicy();
  if (!('evaluate_admission_cap' in module) || typeof module.evaluate_admission_cap !== 'function') {
    throw new Problem('The shared admission cap WASM module is unavailable.');
  }
  const output: unknown = module.evaluate_admission_cap(inputJson);
  if (typeof output !== 'string') throw new Problem('The shared admission cap returned an invalid result.');
  return decodeJson(decodeCap, output);
}
