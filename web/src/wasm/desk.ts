import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

/** The shared rules engine, answering one question at a time (crates/talyon-core/src/wasm_policy/desk.rs). */
export type DeskRules = (request: Record<string, unknown>) => unknown;

/** Loads the rules once; the answers that follow are immediate. A refusal of the question itself is an error in its own words. */
export async function loadDeskRules(input?: BufferSource): Promise<DeskRules> {
  const module = await loadExecutionPolicy(input);
  return request => {
    const answer: unknown = JSON.parse(module.evaluate_desk(JSON.stringify(request)));
    const { ok, value, error } = answer as { ok?: unknown; value?: unknown; error?: unknown };
    if (ok === true) return value;
    throw new Problem(typeof error === 'string' && !/^[a-z_]+(:|$)/.test(error) ? error : 'Your rules could not be checked.');
  };
}
