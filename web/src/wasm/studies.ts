import { array, bool, decodeJson, object, oneOf, nullable, num, type Infer } from '../api/decode';
import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

export const studyKindDecoder = oneOf(['ema', 'sma', 'stddev', 'rsi', 'macd']);
export type StudyKind = Infer<typeof studyKindDecoder>;
const resultDecoder = object({ ok: bool, kind: studyKindDecoder, values: array(nullable(num)) });
export type ChartStudy = Pick<Infer<typeof resultDecoder>, 'kind' | 'values'>;

/** Native formulas, including null warmup and contiguous MACD parts. */
export async function computeChartStudy(kind: StudyKind, period: number, values: readonly number[]): Promise<ChartStudy> {
  if (!Number.isInteger(period) || period < 1 || period > 500 || values.length > 100000
    || values.some(value => !Number.isFinite(value) || Math.abs(value) > 1e100)) throw new Problem('Choose a study period from 1 to 500 and finite prices.');
  const input = JSON.stringify({ kind, period, values });
  if (new TextEncoder().encode(input).byteLength > 1024 * 1024) throw new Problem('The chart study input is too large.');
  const module = await loadExecutionPolicy();
  if (!('evaluate_chart_study' in module) || typeof module.evaluate_chart_study !== 'function') throw new Problem('The chart study WASM module is unavailable.');
  const raw: unknown = module.evaluate_chart_study(input);
  if (typeof raw !== 'string') throw new Problem('The chart study returned invalid data.');
  const result = decodeJson(resultDecoder, raw);
  if (!result.ok || result.kind !== kind || result.values.length !== values.length * (kind === 'macd' ? 3 : 1)) throw new Problem('The chart study returned inconsistent samples.');
  for (let index = 0; index < result.values.length; index++) {
    const part = Math.floor(index / values.length), sample = index % values.length;
    const warmup = kind === 'macd' ? (part === 0 ? 25 : 33) : kind === 'rsi' ? period : period - 1;
    if ((sample < warmup) !== (result.values[index] === null)) throw new Problem('The chart study returned inconsistent warmup samples.');
  }
  return result;
}
