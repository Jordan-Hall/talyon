import {array, bool, decodeJson, num, object, str} from '../api/decode';
import {barDecoder, jsonObjectDecoder} from '../api/trading';
import {Problem} from '../api/http';
import {loadExecutionPolicy} from './policy';

export const markupRankerDecoder = object({weights:array(num),bias:num,samples:num});
const responseDecoder = object({ok:bool,markup:jsonObjectDecoder});
const identityDecoder = object({symbol:str,timeframe:str,atr:num});

/** Computes the native annotation pipeline locally using the current ranker and settings. */
export async function computeChartMarkup(options: {
  symbol:string; timeframe:string; bars:readonly ReturnType<typeof barDecoder>[];
  spec:ReturnType<typeof jsonObjectDecoder>; config:ReturnType<typeof jsonObjectDecoder>;
  ranker:ReturnType<typeof markupRankerDecoder>;
  /** Daily candles, oldest first, the newest the day still forming: the day/week/month levels come from them. */
  daily?:readonly ReturnType<typeof barDecoder>[];
}) {
  if (!options.symbol || options.symbol.length > 128 || !['M1','M5','M15','M30','H1','H4','D1'].includes(options.timeframe)
    || options.bars.length > 5000) throw new Problem('Choose a supported chart and at most 5000 candles.');
  if (options.daily && !validDaily(options.daily)) throw new Problem('The daily candles for the day, week and month levels are not usable.');
  const input = JSON.stringify(options);
  if (new TextEncoder().encode(input).byteLength > 1024*1024) throw new Problem('The chart analysis input is too large.');
  const module = await loadExecutionPolicy();
  if (!('evaluate_chart_markup' in module) || typeof module.evaluate_chart_markup !== 'function') throw new Problem('The chart analysis WASM module is unavailable.');
  const raw: unknown = module.evaluate_chart_markup(input);
  if (typeof raw !== 'string') throw new Problem('The local chart analysis returned invalid data.');
  const response = decodeJson(responseDecoder,raw);
  const identity = identityDecoder(response.markup,'markup');
  if (!response.ok || identity.symbol !== options.symbol || identity.timeframe !== options.timeframe || identity.atr < 0) throw new Problem('The local chart analysis returned inconsistent data.');
  return response.markup;
}

/** The same checks gd-core makes on `daily` (wasm_policy/markup.rs): at most 400, in time order, finite prices, low at or under high. */
export function validDaily(daily: readonly ReturnType<typeof barDecoder>[]): boolean {
  return daily.length <= 400
    && daily.every(b => Number.isInteger(b.time) && b.time >= 0 && b.time <= 253402300799
      && [b.open,b.high,b.low,b.close,b.volume].every(n => Number.isFinite(n) && Math.abs(n) <= 1e12) && b.low <= b.high)
    && daily.every((b,i) => i === 0 || daily[i-1]!.time < b.time);
}
