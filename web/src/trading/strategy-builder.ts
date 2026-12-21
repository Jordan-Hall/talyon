// The Strategy lab's step-by-step builder, without the screen: labels,
// defaults, the engine's limits and the edits. Every edit spreads the
// strategy document, so fields this screen does not know survive, and the
// optional fields are left out exactly when gd-core leaves them out
// (rules/strategy.rs, rules/confirm.rs, rules/exits.rs, rules/layering.rs).
import type {Json} from '../api/trading';
import {STRATEGY_MARKETS, indexSymbol, marketChoices} from './markets';

export type Doc = {[key: string]: Json};
function obj(value: Json | undefined): Doc {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? value : {};
}
function docs(value: Json | undefined): Doc[] { return Array.isArray(value) ? value.map(obj) : []; }
function num(value: Json | undefined, fallback = 0): number { return typeof value === 'number' && Number.isFinite(value) ? value : fallback; }
function str(value: Json | undefined): string { return typeof value === 'string' ? value : ''; }
/** A copy without `key`, other keys in their places. */
function without(doc: Doc, key: string): Doc {
  const {[key]: _dropped, ...rest} = doc;
  return rest;
}

export const STEPS = ['Markets and timeframe', 'Entry triggers', 'Confirmations', 'Stop and target', 'Exits', 'Session and risk', 'Review'] as const;
export const TIMEFRAMES = ['M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1'] as const;
const SECONDS: Record<string, number> = {M1: 60, M5: 300, M15: 900, M30: 1800, H1: 3600, H4: 14400, D1: 86400};
export const MAX_ALSO = 4;
export const MAX_WITHIN_BARS = 50;
export const MAX_CONFIRMATIONS = 10;

/** The markets step: the account's watched markets, gold, bitcoin and the index CFDs, and whatever the strategy already trades. */
export function strategyMarkets(watched: readonly string[], strategy: Doc): string[] {
  const own = Array.isArray(strategy.symbols) ? strategy.symbols.filter((s): s is string => typeof s === 'string') : [];
  return marketChoices(watched, STRATEGY_MARKETS, own);
}

// ---- Entry triggers -------------------------------------------------------

export const ENTRY_KINDS: {kind: string; label: string; mainOnly?: boolean}[] = [
  {kind: 'structure_break', label: 'Structure break'},
  {kind: 'level_bounce', label: 'Bounce off a level'},
  {kind: 'trend_line_break', label: 'Trend line break'},
  {kind: 'research', label: 'Chart setup'},
  {kind: 'vwap', label: 'VWAP'},
  {kind: 'order_block', label: 'Order block retest'},
  {kind: 'ma_cross', label: 'Moving averages cross'},
  {kind: 'smt', label: 'SMT divergence (FX & Gold)'},
  {kind: 'double_pattern', label: 'M and W (double top or bottom)', mainOnly: true},
  {kind: 'deterministic', label: 'Fixed model', mainOnly: true},
];
/**
 * Choices that held up on no market and timeframe they were tested on
 * (docs/research/strategy-library.md): shown only to a strategy already using one.
 */
const NOT_OFFERED: readonly string[] = ['deterministic', 'liquidity_sweep', 'pullback'];
export function offered<T extends readonly [string, string]>(choices: readonly T[], current: string): T[] {
  return choices.filter(([value]) => value === current || !NOT_OFFERED.includes(value));
}
export const SMT_PEERS = [
  ['USDJPY', 'USD/JPY'],
  ['GBPUSD', 'GBP/USD'],
  ['USDCAD', 'USD/CAD'],
  ['GBPJPY', 'GBP/JPY'],
  ['DXY', 'US Dollar Index (DXY)'],
] as const;
export const VWAP_ANCHORS = [['day', 'Daily VWAP'], ['week', 'Weekly VWAP']] as const;
export const MW_WAYS = [['second_top', 'At the second top'], ['break', 'On the break of the middle line'], ['retest', 'On the retest of the middle line']] as const;
export const VWAP_MODES = [['pullback', 'Pullback to VWAP, with the trend'], ['fade', 'Fade a band, back to VWAP']] as const;
export const STRUCTURE_KINDS = [['bos', 'Break of structure (BOS)'], ['choch', 'Change of character (CHoCH)'], ['mss', 'Market structure shift (MSS)']] as const;
export const RESEARCH_SETUPS = [
  ['trend_pullback', 'Pullback in a trend'], ['donchian_breakout', 'Breakout of the recent range'], ['range_reversion', 'Back into the range'],
  ['liquidity_sweep', 'Liquidity sweep'], ['session_retest', 'Session high or low retest'], ['fvg_retest', 'Fair value gap retest'], ['ifvg_retest', 'Inverse fair value gap retest'],
  ['rsi_pullback', 'Sharp dip in a trend'], ['bollinger_squeeze', 'Squeeze breakout'], ['inside_bar_breakout', 'Inside bar breakout'],
  ['session_breakout', 'Opening range breakout'],
  ['turn_of_month', 'Turn of the month (daily indices)'], ['ibs_reversion', 'Close near the low (daily indices)'],
] as const;
/**
 * Setups proven only on daily index candles, buying (research/setups.rs
 * TurnOfMonth, IbsReversion; Strategy::validate_plan refuses anything else).
 */
export const DAILY_INDEX_SETUPS: readonly string[] = ['turn_of_month', 'ibs_reversion'];
/** True when every market is an index CFD (SP500, NAS100, GER40 by any broker name). */
export function allIndices(symbols: readonly string[]): boolean {
  return symbols.length > 0 && symbols.every(m => indexSymbol(m) !== null);
}
/** The setups a strategy on this timeframe and these markets may pick; the current one always stays listed. */
export function setupChoices(timeframe: string, symbols: readonly string[], current: string) {
  const daily = timeframe === 'D1' && allIndices(symbols);
  return offered(RESEARCH_SETUPS, current).filter(([v]) => v === current || daily || !DAILY_INDEX_SETUPS.includes(v));
}

/**
 * The named systems' settings (research/setups.rs `Model`). gd-core leaves a
 * setting out of the JSON at its own default, and so does the builder, so a
 * ready-made strategy saves exactly as it came.
 */
export type SetupField = {key: string; label: string; min: number; max: number; step: number; engine: number; omitAtDefault?: boolean};
export const SETUP_FIELDS: Record<string, SetupField[]> = {
  // The engine's fast average is 12; the trend average must be longer.
  rsi_pullback: [
    {key: 'slow', label: 'Trend average (candles)', min: 13, max: 250, step: 1, engine: 48},
    {key: 'rsi_period', label: 'RSI length (candles)', min: 2, max: 50, step: 1, engine: 2, omitAtDefault: true},
    {key: 'rsi_level', label: 'Buy when RSI is under (sells over 100 minus this)', min: 1, max: 49, step: 1, engine: 10, omitAtDefault: true},
  ],
  bollinger_squeeze: [
    {key: 'lookback', label: 'Band length (candles)', min: 3, max: 200, step: 1, engine: 20},
    {key: 'band_sd', label: 'Band width (deviations)', min: 0.5, max: 4, step: 0.1, engine: 2, omitAtDefault: true},
    {key: 'squeeze_bars', label: 'Narrowest of the last (candles)', min: 10, max: 250, step: 1, engine: 120, omitAtDefault: true},
  ],
  inside_bar_breakout: [
    {key: 'fast', label: 'Fast average (candles)', min: 2, max: 100, step: 1, engine: 12},
    {key: 'slow', label: 'Slow average (candles)', min: 3, max: 250, step: 1, engine: 48},
  ],
  session_breakout: [
    {key: 'session_range_minutes', label: 'Range length (minutes)', min: 5, max: 240, step: 1, engine: 60},
  ],
  turn_of_month: [
    {key: 'slow', label: 'Buy only above the average of (days)', min: 13, max: 250, step: 1, engine: 48},
  ],
  ibs_reversion: [
    {key: 'slow', label: 'Buy only above the average of (days)', min: 13, max: 250, step: 1, engine: 48},
  ],
};
/** A fresh model for each named system: the library's settings. */
const SETUP_DEFAULTS: Record<string, Doc> = {
  rsi_pullback: {slow: 200},
  bollinger_squeeze: {lookback: 20},
  inside_bar_breakout: {fast: 20, slow: 50},
  session_breakout: {session_start_utc: 480, session_range_minutes: 60, session_zone: 'london'},
  turn_of_month: {slow: 200, long_only: true},
  ibs_reversion: {slow: 200, long_only: true},
};
/** The clocks an opening range may follow (rulebook.rs `Zone`); "fixed" (UTC) is the engine's default and left out. */
export const SESSION_ZONES = [['fixed', 'UTC'], ['london', 'London'], ['new_york', 'New York']] as const;
export const OPEN_MINUTES = [['0', ':00'], ['15', ':15'], ['30', ':30'], ['45', ':45']] as const;
/** The most the squeeze's band length and narrowest-of count add up to (setups.rs `bars_needed` at most 300, less the 2 it adds). */
export const SQUEEZE_CANDLES = 298;

/** Picking a setup: a named system starts from its library settings; picking the current one changes nothing. */
export function chooseSetup(entry: Doc, setup: string): Doc {
  const model = obj(entry.model);
  if ((str(model.setup) || 'trend_pullback') === setup) return entry;
  return {...entry, model: {setup, ...(SETUP_DEFAULTS[setup] ?? {})}};
}
/** One setting of the setup's model, left out at the engine's default where gd-core leaves it out. */
export function setModelField(entry: Doc, key: string, value: Json): Doc {
  const model = obj(entry.model);
  const field = (SETUP_FIELDS[str(model.setup)] ?? []).find(f => f.key === key);
  const omit = (field?.omitAtDefault === true && value === field.engine) || (key === 'session_zone' && value === 'fixed');
  return {...entry, model: omit ? without(model, key) : {...model, [key]: value}};
}
/** The opening range's start: minutes after midnight on its clock (the engine's default is 07:00). */
export function openMinute(model: Doc): number { return num(model.session_start_utc, 420); }

/**
 * Why gd-core would refuse a named system's settings (setups.rs
 * `Model::validate`), or why an opening range would never fire: it needs
 * whole candles from its start to its end. Null when fine.
 */
export function setupProblem(modelValue: Json | undefined, timeframe: string, symbols?: readonly string[]): string | null {
  const model = obj(modelValue);
  const setup = str(model.setup);
  if (DAILY_INDEX_SETUPS.includes(setup)) {
    if (timeframe !== 'D1') return 'This setup runs on daily (D1) candles only.';
    if (model.long_only !== true) return 'This setup buys only.';
    if (symbols && !allIndices(symbols)) return 'This setup trades the index markets only (SP500, NAS100, GER40).';
  }
  const fields = SETUP_FIELDS[setup];
  if (!fields) return null;
  for (const f of fields) {
    const v = num(model[f.key], f.engine);
    if (!(v >= f.min && v <= f.max) || (f.step === 1 && !Number.isInteger(v))) return `${f.label.replace(/ \(.*\)$/, '')}: ${f.min} to ${f.max}.`;
  }
  const v = (key: string) => num(model[key], fields.find(f => f.key === key)?.engine ?? 0);
  if (setup === 'inside_bar_breakout' && v('slow') <= v('fast')) return 'The slow average needs more candles than the fast one.';
  if (setup === 'bollinger_squeeze' && v('lookback') + v('squeeze_bars') > SQUEEZE_CANDLES)
    return `Band length plus "Narrowest of the last": at most ${SQUEEZE_CANDLES} candles together.`;
  if (setup === 'session_breakout') {
    const start = openMinute(model), range = v('session_range_minutes');
    if (!Number.isInteger(start) || start < 0 || start >= 1440) return 'The range opens between 00:00 and 23:59.';
    if (model.session_zone !== undefined && !SESSION_ZONES.some(([z]) => z === model.session_zone)) return 'Choose UTC, London or New York for the clock.';
    if (range > 1440 - start) return 'The range must end by midnight.';
    const candle = (SECONDS[timeframe] ?? 0) / 60;
    if (!(candle > 0 && candle <= 60)) return 'An opening range needs candles of an hour or shorter (M1 to H1).';
    if (range % candle !== 0) return `Range length: a whole number of ${timeframe} candles (${candle} minutes each).`;
    if (start % candle !== 0) return `The range must start where a ${timeframe} candle starts.`;
  }
  return null;
}

/** A fresh trigger of this kind, with gd-core's defaults. */
export function defaultEntry(kind: string): Doc {
  switch (kind) {
    case 'level_bounce': return {kind, min_touches: 2};
    case 'trend_line_break': return {kind, min_score: 0.5};
    case 'research': return {kind, model: {setup: 'trend_pullback'}};
    case 'deterministic': return {kind};
    case 'vwap': return {kind, anchor: 'day', band: 2, mode: 'fade'};
    case 'order_block': return {kind, pivot: 2, max_age: 120, fresh: true};
    case 'ma_cross': return {kind, fast: 9, fast_ma: 'ema', slow: 21, slow_ma: 'ema', buy: true, sell: true};
    case 'smt': return {kind, peer: 'USDJPY', inverted: true, lookback: 20, require_full_engulfing: true, two_swing_stop: true, require_htf_irl: true};
    case 'double_pattern': return {kind, way: 'break', tolerance_atr: 0.3, depth_atr: 1, lookback: 60, pivot: 3};
    default: return {kind: 'structure_break', kinds: ['bos', 'choch']};
  }
}

export function entryLabel(entry: Doc): string {
  const kind = str(entry.kind);
  switch (kind) {
    case 'structure_break': {
      const kinds = Array.isArray(entry.kinds) ? entry.kinds.filter((k): k is string => typeof k === 'string') : [];
      return `Structure break (${kinds.length ? kinds.map(k => k.toLowerCase() === 'choch' ? 'CHoCH' : k.toUpperCase()).join(' or ') : 'any'})`;
    }
    case 'level_bounce': return `Bounce off a level touched ${num(entry.min_touches, 2)} times or more`;
    case 'trend_line_break': return `Trend line break (score ${num(entry.min_score, 0.5)} or more)`;
    case 'research': {
      const setup = str(obj(entry.model).setup) || 'trend_pullback';
      return `Chart setup: ${RESEARCH_SETUPS.find(([v]) => v === setup)?.[1] ?? setup}`;
    }
    case 'deterministic': return 'Fixed model';
    case 'h1_breakout': return 'Hourly breakout';
    case 'vwap': {
      const anchor = entry.anchor === 'week' ? 'weekly' : 'daily', band = num(entry.band, 0);
      return entry.mode === 'fade'
        ? `VWAP fade from the ${band} deviation band (${anchor}), back to VWAP`
        : `Pullback to ${band > 0 ? `the ${band} deviation band` : 'VWAP'} (${anchor}), with the trend`;
    }
    case 'order_block': return `Order block retest (blocks up to ${num(entry.max_age, 120)} candles old${entry.fresh === false ? '' : ', first return only'})`;
    case 'double_pattern': return `M and W, in ${MW_WAYS.find(([v]) => v === entry.way)?.[1].toLowerCase() ?? 'on the break of the middle line'}`;
    case 'ma_cross': {
      const ma = (v: Json | undefined) => v === 'sma' ? 'simple' : 'exponential';
      const sides = entry.buy === false ? 'sells only' : entry.sell === false ? 'buys only' : 'buys and sells';
      return `Moving averages cross: ${ma(entry.fast_ma)} ${num(entry.fast, 9)} over ${ma(entry.slow_ma)} ${num(entry.slow, 21)}, ${sides}`;
    }
    case 'failed_break': return 'Failed break of a previous high or low';
    case 'level_cluster': return 'Level cluster reversal';
    case 'smt': return `SMT divergence vs ${entry.inverted ? 'inverse ' : ''}${str(entry.peer) || 'USDJPY'} (${num(entry.lookback, 20)} bars)`;
    case 'pine': return 'Custom Pine Script strategy';
    default: return kind || 'No trigger';
  }
}

export const MA_TYPES: readonly (readonly [string, string])[] = [['sma', 'Simple'], ['ema', 'Exponential']];

/** gd-core's own refusals for a moving averages cross, in its words. */
export function maCrossProblem(e: Doc): string | null {
  const fast = num(e.fast, 9), slow = num(e.slow, 21);
  if (![fast, slow].every(n => Number.isInteger(n) && n >= 1 && n <= 500)) return 'Each moving average is 1 to 500 candles.';
  if (slow <= fast) return 'The slow average needs more candles than the fast one.';
  if (e.buy === false && e.sell === false) return 'Take buys, sells or both on the moving averages cross.';
  return null;
}

export function triggers(strategy: Doc): Doc[] { return [obj(strategy.entry), ...docs(strategy.also)]; }

/** Replaces trigger `index` (0 = the main `entry`). */
export function setTrigger(strategy: Doc, index: number, entry: Doc): Doc {
  if (index === 0) return {...strategy, entry};
  const also = docs(strategy.also);
  return withAlso(strategy, also.map((e, i) => (i === index - 1 ? entry : e)));
}
export function addTrigger(strategy: Doc): Doc {
  const also = docs(strategy.also);
  if (also.length >= MAX_ALSO) return strategy;
  return withAlso(strategy, [...also, defaultEntry('structure_break')]);
}
export function removeTrigger(strategy: Doc, index: number): Doc {
  if (index === 0) return strategy;
  return withAlso(strategy, docs(strategy.also).filter((_, i) => i !== index - 1));
}
/** `also`, left out when empty, and with it the way they combine. */
function withAlso(strategy: Doc, also: Doc[]): Doc {
  if (also.length) return {...strategy, also};
  return without(without(without(strategy, 'also'), 'combine'), 'within_bars');
}
export function combineMode(strategy: Doc): 'all' | 'any' { return strategy.combine === 'any' ? 'any' : 'all'; }
/** "All of these" leaves `combine` out; "Any of these" writes `combine: "any"`. */
export function setCombine(strategy: Doc, mode: 'all' | 'any'): Doc {
  return mode === 'any' ? {...strategy, combine: 'any'} : without(strategy, 'combine');
}
/** `within_bars`, left out at 0. */
export function setWithinBars(strategy: Doc, bars: number): Doc {
  return bars === 0 ? without(strategy, 'within_bars') : {...strategy, within_bars: bars};
}

// ---- Confirmations -------------------------------------------------------

export const CONFIRMATION_KINDS = [
  ['ema_trend', 'Trend agrees'], ['rsi', 'Momentum agrees'], ['atr_band', 'Market moving enough'], ['htf_bias', 'Bigger picture agrees'],
  ['near_level', 'Near a zone'], ['away_from_level', 'Room to run'], ['away_from_opposing_fvg', 'Clear of opposing FVG'], ['candle', 'Candle pattern'],
  ['vwap_side', 'Right side of VWAP'], ['flow', 'Order flow agrees'], ['volume', 'Volume spike'], ['in_order_block', 'In an order block'],
  ['rsi_divergence', 'RSI divergence'],
  ['when_near', 'Confirm when near zone'],
  ['any_of', 'Any of these (OR group)'],
] as const;
export const LEVEL_KINDS = [
  ['period_levels', 'day/week/month level'],
  ['fvg', 'fair value gap (FVG)'],
  ['sr_levels', 'support or resistance zone'],
  ['session', 'session high or low'],
] as const;
export const CANDLE_PATTERNS = [
  ['engulfing', 'engulfing'],
  ['full_engulfing', 'full engulfing (body + wick)'],
  ['pin_bar', 'pin bar'],
  ['inside_bar_break', 'inside bar break'],
  ['strong_close', 'strong close'],
] as const;

/** The next timeframe up from the strategy's, for a new "bigger picture" check. */
export function higherTimeframe(timeframe: string): string {
  const i = TIMEFRAMES.indexOf(timeframe as typeof TIMEFRAMES[number]);
  return i < 0 ? 'H4' : TIMEFRAMES[Math.min(i + 2, TIMEFRAMES.length - 1)] ?? 'D1';
}

export function defaultConfirmation(kind: string, strategyTimeframe: string): Doc {
  switch (kind) {
    case 'rsi': return {kind, period: 14, min: 50, max: 80, mirror: true};
    case 'atr_band': return {kind, period: 14, min_pips: 10, max_pips: 0};
    case 'htf_bias': return {kind, timeframe: higherTimeframe(strategyTimeframe)};
    case 'near_level': return {kind, levels: 'period_levels', max_atr: 0.5};
    case 'away_from_level': return {kind, max_atr: 1};
    case 'away_from_opposing_fvg': return {kind, max_atr: 1.5, timeframe: higherTimeframe(strategyTimeframe)};
    case 'candle': return {kind, pattern: 'engulfing'};
    case 'vwap_side': return {kind, anchor: 'day'};
    case 'flow': return {kind, bars: 3};
    case 'volume': return {kind, lookback: 20, min: 1.5};
    case 'in_order_block': return {kind, pivot: 2, max_age: 120};
    case 'rsi_divergence': return {kind, period: 14, lookback: 40, recent: 10};
    case 'when_near': return {kind, zones: ['period_levels', 'fvg'], max_atr: 0.75, require: {kind: 'candle', pattern: 'strong_close'}};
    case 'any_of': return {kind, min_pass: 1, checks: [{kind: 'candle', pattern: 'strong_close'}, {kind: 'candle', pattern: 'engulfing'}]};
    default: return {kind: 'ema_trend', fast: 20, slow: 50, timeframe: ''};
  }
}

export function confirmationLabel(c: Doc, strategyTimeframe: string): string {
  switch (str(c.kind)) {
    case 'ema_trend': return `Trend agrees (EMA ${num(c.fast)} over ${num(c.slow)} on ${str(c.timeframe) || strategyTimeframe})`;
    case 'rsi': return `Momentum agrees (RSI ${num(c.period, 14)} between ${num(c.min)} and ${num(c.max)}${c.mirror === false ? '' : ', mirrored for sells'})`;
    case 'atr_band': {
      const period = num(c.period, 14), min = num(c.min_pips), max = num(c.max_pips);
      if (max > 0 && min > 0) return `Market moving enough (ATR ${period} between ${min} and ${max} pips)`;
      if (max > 0) return `Market calm enough (ATR ${period} at most ${max} pips)`;
      if (min > 0) return `Market moving enough (ATR ${period} at least ${min} pips)`;
      return `Market moving (ATR ${period}, no limits set)`;
    }
    case 'htf_bias': return `Bigger picture agrees (${str(c.timeframe) || 'no timeframe'} bias)`;
    case 'near_level': {
      const kind = LEVEL_KINDS.find(([v]) => v === c.levels)?.[1] ?? 'level';
      return `Near a level (a ${kind} within ${num(c.max_atr)} ATR)`;
    }
    case 'away_from_level': return `Room to run (no day/week/month level within ${num(c.max_atr)} ATR ahead)`;
    case 'away_from_opposing_fvg': {
      const tf = str(c.timeframe);
      return `Clear of opposing FVG (no unmitigated opposing FVG within ${num(c.max_atr, 1.5)} ATR${tf ? ` incl. ${tf}` : ''})`;
    }
    case 'candle': return `Candle pattern (${CANDLE_PATTERNS.find(([v]) => v === c.pattern)?.[1] ?? str(c.pattern)})`;
    case 'vwap_side': return `Right side of VWAP (${c.anchor === 'week' ? 'weekly' : 'daily'})`;
    case 'flow': return `Order flow agrees (last ${num(c.bars, 3)} candles of live Bitcoin order flow)`;
    case 'volume': return `Volume spike (${num(c.min, 1.5)}× the ${num(c.lookback, 20)}-candle average)`;
    case 'in_order_block': return `In an order block (up to ${num(c.max_age, 120)} candles old)`;
    case 'rsi_divergence': return `RSI divergence (RSI ${num(c.period, 14)}, last ${num(c.recent, 10)} candles against the ${num(c.lookback, 40)} before)`;
    case 'when_near': {
      const zones = Array.isArray(c.zones) ? c.zones.map(z => LEVEL_KINDS.find(([v]) => v === z)?.[1] ?? String(z)).join(' / ') : 'zone';
      return `Confirm when near ${zones} (${num(c.max_atr, 0.75)} ATR → ${confirmationLabel(obj(c.require), strategyTimeframe)})`;
    }
    case 'any_of': {
      const checks = docs(c.checks);
      return `Any ${num(c.min_pass, 1)} of ${checks.length}: ${checks.map(ch => confirmationLabel(ch, strategyTimeframe)).join(' or ')}`;
    }
    default: return str(c.kind) || 'Unknown check';
  }
}

// ---- Order flow ------------------------------------------------------------
//
// "Order flow agrees" reads the live exchange buying and selling (gd-core
// rules::live_flow), which only Bitcoin has. VWAP, volume and order blocks
// are not order flow: they read the candles' prices and tick counts, which
// carry no buyer or seller side, so they run on every market.

function symbolsOf(strategy: Doc): string[] {
  return Array.isArray(strategy.symbols) ? strategy.symbols.filter((v): v is string => typeof v === 'string') : [];
}
/** The only market with live exchange order flow. */
export function liveFlowMarket(symbol: string): boolean { return symbol.trim().toUpperCase().startsWith('BTC'); }
/** Bitcoin as the only market(s): no markets means every market, gold included. */
export function flowAllowed(strategy: Doc): boolean { const m = symbolsOf(strategy); return m.length > 0 && m.every(liveFlowMarket); }
export const FLOW_BITCOIN_ONLY = 'Order flow agrees is for Bitcoin only: other markets have no live exchange order flow.';
export const FLOW_HINT = 'Reads live Bitcoin order flow. Without it the strategy is switched off and you are told; tests estimate it from volume.';
/** The most candles one order-flow check may add up on `tf`: a day of live order flow, at most 50. */
export function maxFlowBars(tf: string): number { return Math.min(50, Math.max(1, Math.floor(86_400 / (SECONDS[tf] ?? 3600)))); }
/** Why the strategy's order-flow checks cannot run, in the engine's words; null when they can. */
export function flowProblem(strategy: Doc): string | null {
  const flows = docs(strategy.confirmations).filter(c => c.kind === 'flow');
  if (!flows.length) return null;
  if (!flowAllowed(strategy)) return 'Order flow agrees needs live exchange order flow. Only Bitcoin has it: pick Bitcoin as the only market, or remove this check.';
  const tf = str(strategy.timeframe), max = maxFlowBars(tf);
  return flows.some(c => num(c.bars, 3) > max) ? `Order flow agrees: at most ${max} candles on ${tf} (a day of live order flow).` : null;
}
/** The checks to offer: order flow only where it can run (or the one already chosen, so it can be changed). */
export function confirmationKinds(strategy: Doc, current: string): (typeof CONFIRMATION_KINDS)[number][] {
  return CONFIRMATION_KINDS.filter(([k]) => k !== 'flow' || current === 'flow' || flowAllowed(strategy));
}
const LIVE_FLOW_WAITING = 'Waiting for enough live order flow to cover its check.';
/** One line on a strategy from the engine's stats: switched off, back, or waiting for live order flow; empty otherwise. */
export function liveFlowLine(stats: Doc): string {
  const notice = str(stats.notice);
  if (notice) return `▲ ${notice}`;
  if (stats.live_flow === 'starting') return '▲ Waiting for live order flow.';
  if (str(stats.blocked) === LIVE_FLOW_WAITING) return `▲ ${LIVE_FLOW_WAITING}`;
  return '';
}

/** True when `tf` is empty, the strategy's own or a higher one it divides into (confirm.rs `higher`). */
function higherOrSame(tf: string, strategyTimeframe: string): boolean {
  if (!tf) return true;
  const t = SECONDS[tf], s = SECONDS[strategyTimeframe];
  return t !== undefined && s !== undefined && t >= s && t % s === 0;
}

/** Why gd-core would refuse this check, or null. */
export function confirmationProblem(c: Doc, strategyTimeframe: string): string | null {
  const tfProblem = (tf: string) => higherOrSame(tf, strategyTimeframe) ? null : `${tf} must be ${strategyTimeframe} or a higher timeframe it divides into.`;
  switch (str(c.kind)) {
    case 'ema_trend': {
      const fast = num(c.fast, NaN), slow = num(c.slow, NaN);
      if (!Number.isInteger(fast) || !Number.isInteger(slow) || fast < 1 || slow <= fast || slow > 500) return 'Use a fast EMA of 1 or more, below the slow one, and a slow EMA of at most 500.';
      return tfProblem(str(c.timeframe));
    }
    case 'rsi': {
      const period = num(c.period, 14), min = num(c.min, NaN), max = num(c.max, NaN);
      if (!Number.isInteger(period) || period < 2 || period > 200 || !(min >= 0) || !(max <= 100) || !(min < max)) return 'Use an RSI period of 2 to 200 and a band from 0 to 100, its low below its high.';
      return null;
    }
    case 'atr_band': {
      const period = num(c.period, 14), min = num(c.min_pips, NaN), max = num(c.max_pips, NaN);
      if (!Number.isInteger(period) || period < 1 || period > 200 || !(min >= 0) || !(max >= 0) || (max > 0 && max <= min)) return 'Use an ATR period of 1 to 200, pips of 0 or more, and a most above the least (0 means no limit).';
      return null;
    }
    case 'htf_bias': return str(c.timeframe) ? tfProblem(str(c.timeframe)) : 'Choose the bigger timeframe.';
    case 'near_level': case 'away_from_level': {
      const max = num(c.max_atr, NaN);
      return max > 0 && max <= 20 ? null : 'Use a distance above 0 and at most 20 ATR.';
    }
    case 'away_from_opposing_fvg': {
      const max = num(c.max_atr, NaN);
      if (!(max > 0 && max <= 20)) return 'Use a distance above 0 and at most 20 ATR.';
      return tfProblem(str(c.timeframe));
    }
    case 'candle': case 'vwap_side': return null;
    case 'flow': { const n = num(c.bars, 3); return Number.isInteger(n) && n >= 1 && n <= 50 ? null : 'Add up 1 to 50 candles.'; }
    case 'volume': {
      const n = num(c.lookback, 20), m = num(c.min, 1.5);
      return Number.isInteger(n) && n >= 5 && n <= 200 && m >= 1 && m <= 10 ? null : 'Use an average of 5 to 200 candles and 1 to 10 times it.';
    }
    case 'in_order_block': return blockProblem(c);
    case 'rsi_divergence': {
      const p = num(c.period, 14), l = num(c.lookback, 40), r = num(c.recent, 10);
      return p >= 2 && p <= 100 && l >= 10 && l <= 300 && r >= 1 && r + 3 < l ? null : 'Use RSI of 2 to 100 candles and a look back of 10 to 300, longer than the recent window.';
    }
    default: return null;
  }
}

/** An order block's swing size and age, as gd-core checks them. */
function blockProblem(e: Doc): string | null {
  const pivot = num(e.pivot, 2), age = num(e.max_age, 120);
  return Number.isInteger(pivot) && pivot >= 1 && pivot <= 20 && Number.isInteger(age) && age >= 5 && age <= 2000
    ? null : 'Use swings of 1 to 20 candles and blocks 5 to 2,000 candles old.';
}

/** `confirmations`, left out when empty. */
export function setConfirmations(strategy: Doc, list: Doc[]): Doc {
  return list.length ? {...strategy, confirmations: list} : without(strategy, 'confirmations');
}
export function addConfirmation(strategy: Doc, kind = 'ema_trend'): Doc {
  const list = docs(strategy.confirmations);
  if (list.length >= MAX_CONFIRMATIONS) return strategy;
  return setConfirmations(strategy, [...list, defaultConfirmation(kind, str(strategy.timeframe))]);
}
export function removeConfirmation(strategy: Doc, index: number): Doc {
  return setConfirmations(strategy, docs(strategy.confirmations).filter((_, i) => i !== index));
}
export function updateConfirmation(strategy: Doc, index: number, c: Doc): Doc {
  return setConfirmations(strategy, docs(strategy.confirmations).map((v, i) => (i === index ? c : v)));
}

// ---- Exits -----------------------------------------------------------------

/** gd-core's StrategyExits::default(). */
export const EXIT_DEFAULTS: Doc = {breakeven_r: 0, lock_r: 0.05, trail_after_r: 0, trail_atr: 1, target_at_level: false, level_min_r: 0.5, level_buffer_atr: 0.1};
export const PYRAMID_DEFAULTS: Doc = {step_r: 1, max_adds: 2, require_protected: true, lot_rule: {rule: 'same'}};
export type ExitPart = 'breakeven' | 'trail' | 'level' | 'pyramid' | 'candles' | 'average' | 'after';
const EXIT_PARTS_ALL: readonly ExitPart[] = ['breakeven', 'trail', 'level', 'pyramid', 'candles', 'average', 'after'];
/** "Close after a number of candles" (exits.rs `exit_after_bars`): 1 is out at the next close. */
export const MIN_EXIT_AFTER = 1;
/** Fewest and most candles the two candle exits read (exits.rs MAX_EXIT_BARS); 0 is off. */
export const MIN_EXIT_CANDLES = 2;
export const MAX_EXIT_CANDLES = 250;
export const EXITS_NOTE = "Exits set here replace the account's break-even and trailing for this strategy.";

export function exitOn(strategy: Doc, part: ExitPart): boolean {
  if (strategy.exits === undefined) return false;
  const e = {...EXIT_DEFAULTS, ...obj(strategy.exits)};
  switch (part) {
    case 'breakeven': return num(e.breakeven_r) > 0;
    case 'trail': return num(e.trail_after_r) > 0;
    case 'level': return e.target_at_level === true;
    case 'pyramid': return obj(strategy.exits).pyramid !== undefined && obj(strategy.exits).pyramid !== null;
    case 'candles': return num(e.trail_bars) > 0;
    case 'average': return num(e.close_past_average) > 0;
    case 'after': return num(e.exit_after_bars) > 0;
  }
}

/**
 * Turns one exit on or off. The first one on creates `exits` with gd-core's
 * defaults; the last one off removes `exits`, handing the trades back to the
 * account's rules.
 */
export function toggleExit(strategy: Doc, part: ExitPart, on: boolean): Doc {
  const exits = strategy.exits === undefined ? {...EXIT_DEFAULTS} : obj(strategy.exits);
  let next: Doc;
  switch (part) {
    case 'breakeven': next = {...exits, breakeven_r: on ? 1 : 0}; break;
    case 'trail': next = {...exits, trail_after_r: on ? 1.5 : 0}; break;
    case 'level': next = {...exits, target_at_level: on}; break;
    case 'pyramid': next = on ? {...exits, pyramid: {...PYRAMID_DEFAULTS}} : without(exits, 'pyramid'); break;
    // gd-core leaves the candle exits out at 0 (off), and so does the builder.
    case 'candles': next = on ? {...exits, trail_bars: 20} : without(exits, 'trail_bars'); break;
    case 'average': next = on ? {...exits, close_past_average: 5} : without(exits, 'close_past_average'); break;
    case 'after': next = on ? {...exits, exit_after_bars: 5} : without(exits, 'exit_after_bars'); break;
  }
  const candidate = {...strategy, exits: next};
  if (!on && !EXIT_PARTS_ALL.some(p => exitOn(candidate, p))) return without(strategy, 'exits');
  return candidate;
}
export function setExitField(strategy: Doc, field: string, value: Json): Doc {
  return {...strategy, exits: {...obj(strategy.exits), [field]: value}};
}
export function setPyramidField(strategy: Doc, field: string, value: Json): Doc {
  const exits = obj(strategy.exits);
  return {...strategy, exits: {...exits, pyramid: {...obj(exits.pyramid), [field]: value}}};
}

/** Why gd-core would refuse this exit plan (exits.rs `validate`), or null. */
export function exitsProblem(exitsValue: Json | undefined): string | null {
  if (exitsValue === undefined) return null;
  const e = {...EXIT_DEFAULTS, ...obj(exitsValue)};
  const n = (k: string) => num(e[k], NaN);
  const [be, lock, after, trail, minR, buffer] = ['breakeven_r', 'lock_r', 'trail_after_r', 'trail_atr', 'level_min_r', 'level_buffer_atr'].map(n) as [number, number, number, number, number, number];
  if ([be, lock, after, trail, minR, buffer].some(v => !Number.isFinite(v) || v < 0)) return 'Every exit number must be 0 or more.';
  if (be > 20 || after > 20 || minR > 20) return 'Break-even, trailing start and the level distance are at most 20R.';
  if (be > 0 && lock >= be) return 'The stop must lock in less than the break-even distance, or it would sit beyond the price.';
  if (after > 0 && !(trail > 0 && trail <= 20)) return 'Use a trailing distance above 0 and at most 20 ATR.';
  if (buffer > 5) return 'Stop the target at most 5 ATR short of the level.';
  const candles = (key: string) => { const v = num(e[key], NaN); return v === 0 || (Number.isInteger(v) && v >= MIN_EXIT_CANDLES && v <= MAX_EXIT_CANDLES); };
  if (e.trail_bars !== undefined && !candles('trail_bars')) return `Stop behind recent candles: ${MIN_EXIT_CANDLES} to ${MAX_EXIT_CANDLES} candles.`;
  if (e.close_past_average !== undefined && !candles('close_past_average')) return `Close past an average: ${MIN_EXIT_CANDLES} to ${MAX_EXIT_CANDLES} candles.`;
  if (e.exit_after_bars !== undefined) {
    const v = num(e.exit_after_bars, NaN);
    if (!(v === 0 || (Number.isInteger(v) && v >= MIN_EXIT_AFTER && v <= MAX_EXIT_CANDLES))) return `Close after: ${MIN_EXIT_AFTER} to ${MAX_EXIT_CANDLES} candles.`;
  }
  const p = obj(e.pyramid);
  if (e.pyramid !== undefined && e.pyramid !== null) {
    const step = num(p.step_r, 1), adds = num(p.max_adds, 2);
    if (!(step > 0 && step <= 20) || !Number.isInteger(adds) || adds < 1 || adds > 10) return 'Use a step above 0 and at most 20R, and 1 to 10 adds.';
    const lot = obj(p.lot_rule);
    if (lot.rule === 'scale' && !(num(lot.factor, NaN) > 0 && num(lot.factor, NaN) <= 10)) return 'Scale each add by more than 0 and at most 10 times.';
    if (p.lock_r !== undefined && p.lock_r !== null && !(num(p.lock_r, NaN) >= 0 && num(p.lock_r, NaN) <= 10)) return 'Lock profit on every add: keep 0 to 10R.';
  }
  return null;
}

// ---- Run mode ----------------------------------------------------------------

export type RunMode = 'auto' | 'alert' | 'off';
export function runMode(strategy: Doc): RunMode {
  return strategy.enabled !== true ? 'off' : strategy.alert === true ? 'alert' : 'auto';
}
/** Off = not enabled; Alert = enabled and alert; Auto = enabled, no alert (an older document without `alert` keeps none). */
export function setRunMode(strategy: Doc, mode: RunMode): Doc {
  if (mode === 'off') return {...strategy, enabled: false};
  if (mode === 'alert') return {...strategy, enabled: true, alert: true};
  return strategy.alert === undefined ? {...strategy, enabled: true} : {...strategy, enabled: true, alert: false};
}
export const RUN_MODES: [RunMode, string, string][] = [
  ['auto', 'Auto', 'Places the trade by itself when the setup appears.'],
  ['alert', 'Alert', 'Tells you when the setup appears, with one tap to place it; places nothing by itself.'],
  ['off', 'Off', 'Not watched.'],
];

// ---- Stop and target ---------------------------------------------------------

export const STOP_MODES = [
  ['atr', 'ATR distance'], ['pips', 'Fixed pips'], ['last_swing', 'Behind the signal candle'],
  ['swing', 'Beyond the last swing'], ['level', 'Beyond the nearest level'], ['structure_break', 'Beyond the swing before the break'],
] as const;
/** Where gd-core can place a stop or target at structure (structure_exits.rs LevelKind). */
export const STRUCTURE_LEVEL_KINDS = [['sr', 'Support and resistance'], ['period', 'Day/week/month levels'], ['session', 'Session highs and lows'],
  ['swing', 'Swing highs and lows'], ['fvg', 'Fair value gaps']] as const;
export const STRUCTURAL_STOPS: readonly string[] = ['swing', 'level', 'structure_break'];
export const STRUCTURE_NOTE = 'Stops and targets at structure are trusted after entry: no break-even or trailing moves them unless you set them in Exits.';

/** A fresh stop of this mode with gd-core's defaults: only that mode's fields. */
export function defaultStop(mode: string): Doc {
  const band = {min_stop_atr: 0.25, max_stop_atr: 6};
  switch (mode) {
    case 'atr': return {mode, multiple: 1.5};
    case 'pips': return {mode, pips: 20};
    case 'swing': return {mode, pad_atr: 0.1, pad_pips: 0, lookback: 48, ...band};
    case 'level': return {mode, kinds: ['sr', 'period', 'session'], pad_atr: 0.1, pad_pips: 0, ...band};
    case 'structure_break': return {mode, pad_atr: 0.1, pad_pips: 0, lookback: 120, ...band};
    default: return {mode: 'last_swing', pad_atr: 0.25};
  }
}
/** Changing the stop's mode. Picking the mode it already has keeps the stop exactly as it is. */
export function chooseStop(strategy: Doc, mode: string): Doc {
  return str(obj(strategy.stop).mode) === mode ? strategy : {...strategy, stop: defaultStop(mode)};
}

export const NEXT_LEVEL_DEFAULTS: Doc = {mode: 'next_level', kinds: ['sr', 'period', 'session', 'swing'], min_r: 1, buffer_atr: 0.1, buffer_pips: 0, fallback_r: 0};
export type TargetChoice = 'r_multiple' | 'next_level';
/** No `target` (tp_r) and an explicit `{mode: "r_multiple"}` are both "R multiple". */
export function targetChoice(strategy: Doc): TargetChoice {
  return obj(strategy.target).mode === 'next_level' ? 'next_level' : 'r_multiple';
}
/** R multiple removes `target` (back to tp_r); next level writes gd-core's defaults. Picking the current choice changes nothing. */
export function chooseTarget(strategy: Doc, choice: TargetChoice): Doc {
  if (targetChoice(strategy) === choice) return strategy;
  return choice === 'next_level' ? {...strategy, target: {...NEXT_LEVEL_DEFAULTS}} : without(strategy, 'target');
}
/** The R multiple shown and edited: an explicit target's `r`, else `tp_r`. */
export function targetR(strategy: Doc): number {
  const t = obj(strategy.target);
  return t.mode === 'r_multiple' ? num(t.r, 2) : num(strategy.tp_r);
}
export function setTargetR(strategy: Doc, r: number): Doc {
  const t = obj(strategy.target);
  return t.mode === 'r_multiple' ? {...strategy, target: {...t, r}} : {...strategy, tp_r: r};
}
export function setTargetField(strategy: Doc, field: string, value: Json): Doc {
  return {...strategy, target: {...obj(strategy.target), [field]: value}};
}
export function setStopField(strategy: Doc, field: string, value: Json): Doc {
  return {...strategy, stop: {...obj(strategy.stop), [field]: value}};
}
/** True when the stop or the target sits at market structure. */
export function atStructure(strategy: Doc): boolean {
  return STRUCTURAL_STOPS.includes(str(obj(strategy.stop).mode)) || targetChoice(strategy) === 'next_level';
}

/** Why gd-core would refuse this stop (StopMode::validate), or null. Unknown modes are the engine's to judge. */
export function stopProblem(stopValue: Json | undefined): string | null {
  const stop = obj(stopValue);
  const mode = str(stop.mode);
  if (mode === 'atr') return num(stop.multiple, NaN) > 0 ? null : 'Use an ATR multiple above 0.';
  if (mode === 'pips') return num(stop.pips, NaN) > 0 ? null : 'Use a stop above 0 pips.';
  if (mode === 'last_swing') return stop.pad_atr === undefined || num(stop.pad_atr, NaN) >= 0 ? null : 'Use a pad of 0 ATR or more.';
  if (!STRUCTURAL_STOPS.includes(mode)) return null;
  const value = (key: string, fallback: number) => stop[key] === undefined ? fallback : num(stop[key], NaN);
  const padAtr = value('pad_atr', 0.1), padPips = value('pad_pips', 0);
  if (!(padAtr >= 0) || !(padPips >= 0)) return 'Use pads of 0 or more.';
  if (padAtr > 5) return 'Use a pad of at most 5 ATR.';
  const lo = value('min_stop_atr', 0.25), hi = value('max_stop_atr', 6);
  if (!(lo >= 0 && hi > lo && hi <= 50)) return 'The shortest stop must be 0 ATR or more and below the longest, at most 50 ATR.';
  if (mode !== 'level') {
    const lookback = value('lookback', mode === 'swing' ? 48 : 120);
    if (!Number.isInteger(lookback) || lookback < 1 || lookback > 1000) return 'Look back 1 to 1,000 candles.';
  } else if (stop.kinds !== undefined && !(Array.isArray(stop.kinds) && stop.kinds.length > 0)) return 'Choose at least one kind of level.';
  return null;
}
/** Why gd-core would refuse this target (TargetMode::validate), or null. */
export function targetProblem(targetValue: Json | undefined): string | null {
  if (targetValue === undefined || targetValue === null) return null;
  const t = obj(targetValue);
  const value = (key: string, fallback: number) => t[key] === undefined ? fallback : num(t[key], NaN);
  if (t.mode === 'r_multiple') { const r = value('r', 2); return r > 0 && r <= 20 ? null : 'Use a target above 0 and at most 20 times the risk.'; }
  if (t.mode !== 'next_level') return null;
  if (t.kinds !== undefined && !(Array.isArray(t.kinds) && t.kinds.length > 0)) return 'Choose at least one kind of level for the target.';
  const minR = value('min_r', 1), buffer = value('buffer_atr', 0.1), pips = value('buffer_pips', 0), fallback = value('fallback_r', 0);
  if (![minR, buffer, pips, fallback].every(v => v >= 0)) return 'Every target number must be 0 or more.';
  if (minR > 20 || fallback > 20) return 'The least reward and the fallback are at most 20R.';
  if (buffer > 5) return 'Stop the target at most 5 ATR short of the level.';
  return null;
}

const KIND_WORDS: Record<string, string> = {sr: 'support or resistance', period: 'day/week/month level', session: 'session high or low', swing: 'swing', fvg: 'fair value gap'};
function kindsWords(kinds: Json | undefined, fallback: string[]): string {
  const list = Array.isArray(kinds) ? kinds.filter((k): k is string => typeof k === 'string') : fallback;
  return list.map(k => KIND_WORDS[k] ?? k).join(', ');
}
/** The stop in words, for the review. */
export function stopWords(stopValue: Json | undefined): string {
  const stop = obj(stopValue);
  const pad = (fallback: number) => { const a = num(stop.pad_atr, fallback), p = num(stop.pad_pips); return `${a} ATR${p > 0 ? ` + ${p} pips` : ''} pad`; };
  switch (str(stop.mode)) {
    case 'atr': return `Stop ${num(stop.multiple)} ATR away`;
    case 'pips': return `Stop ${num(stop.pips)} pips away`;
    case 'last_swing': case '': return `Stop behind the signal candle, ${num(stop.pad_atr, 0.25)} ATR pad`;
    case 'swing': return `Stop beyond the last swing (${num(stop.lookback, 48)} candles back), ${pad(0.1)}`;
    case 'level': return `Stop beyond the nearest ${kindsWords(stop.kinds, ['sr', 'period', 'session'])}, ${pad(0.1)}`;
    case 'structure_break': return `Stop beyond the swing before the break (${num(stop.lookback, 120)} candles back), ${pad(0.1)}`;
    default: return `Stop: ${str(stop.mode)}`;
  }
}
/** The engine's target for a strategy saved without one: no trade goes out targetless. */
export const FALLBACK_TARGET_R = 6;
/** Where an entry aims by itself when no target is set; null when it needs one. */
export function ownAim(strategy: Doc): string | null {
  const entry = obj(strategy.entry);
  if (strategy.target !== undefined && strategy.target !== null) return null;
  if (strategy.combine === 'any' && docs(strategy.also).length) return null;
  switch (entry.kind) {
    case 'failed_break': return entry.aim === 'mid' ? 'the middle of the broken range' : 'the other end of the broken range';
    case 'level_cluster': return entry.aim === 'next_line' ? 'the next line' : 'the next cluster, else the next line';
    case 'double_pattern': return entry.way === 'second_top' ? 'the middle line' : "the pattern's height";
    case 'vwap': return entry.mode === 'fade' ? 'VWAP' : null;
    default: return null;
  }
}
/** The target in words, for the review. */
export function targetWords(strategy: Doc): string {
  const t = obj(strategy.target);
  if (t.mode === 'next_level') {
    const fallback = num(t.fallback_r);
    return `target at the next ${kindsWords(t.kinds, ['sr', 'period', 'session', 'swing'])} at least ${num(t.min_r, 1)}R away${fallback > 0 ? `, else ${fallback}R` : ', else no trade'}`;
  }
  const r = targetR(strategy);
  const own = ownAim(strategy);
  return r <= 0 && own ? `target ${own}` : `target ${r > 0 ? r : FALLBACK_TARGET_R}R`;
}

// ---- Entry guards ----------------------------------------------------------------

/**
 * The strategy's entry guards and volatility sizing (strategy.rs; all off at
 * 0 and left out of the JSON there, as gd-core leaves them out). `lo` is the
 * smallest value other than 0 (off) the engine accepts.
 */
export type GuardField = {key: string; label: string; line: string; lo: number; max: number; step: number; whole?: boolean};
export const GUARD_FIELDS: GuardField[] = [
  {key: 'spread_guard_k', label: 'Skip when the spread is over (times usual)', line: 'Skips an entry while the spread is this many times its usual size at that hour. 0 is off.', lo: 1, max: 20, step: 0.5},
  {key: 'open_guard_minutes', label: 'Wait after the market reopens (minutes)', line: 'No entries this soon after a weekend or holiday reopening. 0 is off.', lo: 1, max: 1440, step: 1, whole: true},
  {key: 'gap_guard_atr', label: 'Skip after a reopening gap over (ATR)', line: 'No entries soon after the market reopens with a gap this wide. 0 is off.', lo: 0.1, max: 20, step: 0.1},
  {key: 'vol_target_pct', label: 'Size to a yearly swing of (% of equity)', line: "Sizes trades from the market's recent swings instead of the risk percent. 0 is off.", lo: 0.1, max: 100, step: 0.5},
  {key: 'vol_max_leverage', label: 'Largest trade (times equity)', line: 'Caps one trade at this many times your equity. 0 is off.', lo: 0.1, max: 100, step: 0.5},
  {key: 'tick_vol_guard_k', label: 'Skip a tick burst over (times usual swing)', line: 'Skips an entry while the last half hour of ticks moves this many times the usual. 0 is off.', lo: 1, max: 20, step: 0.5},
];
export const ROLLOVER_LINE = 'No entries from 16:55 to 17:10 New York time, when spreads widen at the daily rollover.';
/** One guard: 0 (or the rollover switch off) is left out, as gd-core leaves it out. */
export function setGuardField(strategy: Doc, key: string, value: Json): Doc {
  return value === 0 || value === false ? without(strategy, key) : {...strategy, [key]: value};
}
/** How many guards differ from off, for the collapsed "More options" line. */
export function guardsChanged(strategy: Doc): number {
  return GUARD_FIELDS.filter(f => num(strategy[f.key], 0) !== 0).length + (strategy.rollover_guard === true ? 1 : 0);
}
/** Why gd-core would refuse the guards (strategy.rs `guards_problem`), or null. */
export function guardsProblem(strategy: Doc): string | null {
  for (const f of GUARD_FIELDS) {
    const v = num(strategy[f.key], 0);
    if (!(Number.isFinite(v) && (v === 0 || (v >= f.lo && v <= f.max))) || (f.whole && !Number.isInteger(v))) return `${f.label.replace(/ \(.*\)$/, '')}: 0 (off) or ${f.lo} to ${f.max}.`;
  }
  return null;
}

// ---- Validation per step ------------------------------------------------------

function strategySymbols(strategy: Doc): string[] {
  return Array.isArray(strategy.symbols) ? strategy.symbols.filter((v): v is string => typeof v === 'string') : [];
}
export function stepProblems(strategy: Doc, step: number): string[] {
  const out: string[] = [];
  const tf = str(strategy.timeframe);
  if (step === 1) {
    if (!(TIMEFRAMES as readonly string[]).includes(tf)) out.push('Choose a timeframe.');
    const symbols = Array.isArray(strategy.symbols) ? strategy.symbols.filter((v): v is string => typeof v === 'string') : [];
    if (!symbols.length) out.push('Choose at least one market.');
  }
  if (step === 2) {
    const also = docs(strategy.also);
    if (also.length > MAX_ALSO) out.push(`Use at most ${MAX_ALSO} more triggers.`);
    if (also.some(e => e.kind === 'deterministic')) out.push('A fixed model can only be the main trigger.');
    const within = strategy.within_bars === undefined ? 0 : num(strategy.within_bars, NaN);
    if (!Number.isInteger(within) || within < 0 || within > MAX_WITHIN_BARS) out.push(`Use 1 to ${MAX_WITHIN_BARS} candles.`);
    for (const e of triggers(strategy)) {
      if (e.kind === 'level_bounce' && !(Number.isInteger(num(e.min_touches, NaN)) && num(e.min_touches) >= 1)) out.push('A level needs 1 touch or more.');
      if (e.kind === 'trend_line_break' && !(num(e.min_score, NaN) >= 0)) out.push('Use a trend line score of 0 or more.');
      if (e.kind === 'vwap') {
        const band = num(e.band, 0);
        if (!(band >= 0 && band <= 4)) out.push('Use a VWAP band of 0 to 4 deviations.');
        else if (e.mode === 'fade' && band < 1) out.push('A VWAP fade needs a band at least 1 deviation from VWAP.');
      }
      if (e.kind === 'order_block') { const p = blockProblem(e); if (p) out.push(p); }
      if (e.kind === 'ma_cross') { const p = maCrossProblem(e); if (p) out.push(p); }
      if (e.kind === 'research') { const p = setupProblem(e.model, tf, strategySymbols(strategy)); if (p) out.push(p); }
    }
  }
  if (step === 3) {
    const list = docs(strategy.confirmations);
    if (list.length > MAX_CONFIRMATIONS) out.push(`Use at most ${MAX_CONFIRMATIONS} confirmations.`);
    list.forEach((c, i) => { const p = confirmationProblem(c, tf); if (p) out.push(`Confirmation ${i + 1}: ${p}`); });
    const flow = flowProblem(strategy); if (flow) out.push(flow);
  }
  if (step === 4) {
    const stop = stopProblem(strategy.stop); if (stop) out.push(stop);
    const target = targetProblem(strategy.target); if (target) out.push(target);
    const tp = num(strategy.tp_r, NaN);
    if (!(tp >= 0 && tp <= 20)) out.push('Use a target of up to 20 times the risk.');
    else if (tp === 0 && targetChoice(strategy) === 'r_multiple' && obj(strategy.target).mode !== 'r_multiple' && !ownAim(strategy)) out.push('Every strategy needs a target: set how many times the risk.');
    if (obj(strategy.entry).kind === 'deterministic' && (STRUCTURAL_STOPS.includes(str(obj(strategy.stop).mode)) || strategy.target !== undefined))
      out.push('A fixed model keeps its own stop and target: choose another stop or the R multiple.');
  }
  if (step === 5) { const p = exitsProblem(strategy.exits); if (p) out.push(p); }
  if (step === 6) {
    const session = obj(strategy.session);
    const minute = (v: Json | undefined) => { const m = num(v, NaN); return Number.isInteger(m) && m >= 0 && m <= 1440; };
    if (!minute(session.start_minute) || !minute(session.end_minute)) out.push('Session times are minutes of the broker day, 0 to 1440.');
    const risk = num(strategy.risk_pct, NaN);
    if (!(risk >= 0 && risk <= 100)) out.push('Use a risk of 0 to 100% per trade.');
    if (!(Number.isInteger(num(strategy.max_positions, NaN)) && num(strategy.max_positions) >= 1)) out.push('Allow at least 1 open trade.');
    if (!(Number.isInteger(num(strategy.cooldown_bars, NaN)) && num(strategy.cooldown_bars) >= 0)) out.push('Use a pause of 0 candles or more.');
    if (!(num(strategy.daily_loss_stop, NaN) >= 0)) out.push('Use a daily loss stop of 0 or more.');
    const g = guardsProblem(strategy); if (g) out.push(g);
  }
  if (step === 7) for (let s = 1; s <= 6; s++) out.push(...stepProblems(strategy, s));
  return out;
}

// ---- Review --------------------------------------------------------------------

const DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
function clock(minute: number): string { return `${String(Math.floor(minute / 60) % 24).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}`; }

/** The review step's plain summary, one line per part. */
export function strategySummary(strategy: Doc): string[] {
  const tf = str(strategy.timeframe);
  const symbols = Array.isArray(strategy.symbols) ? strategy.symbols.filter((s): s is string => typeof s === 'string') : [];
  const all = triggers(strategy);
  const lines = [`${symbols.join(', ') || 'All markets'} · ${tf || 'no timeframe'}`];
  lines.push(all.length === 1 ? `Enters on: ${entryLabel(all[0]!)}` : combineMode(strategy) === 'any'
    ? `Enters on any of: ${all.map(entryLabel).join('; ')}`
    : `Enters when all of these happen within ${Math.max(1, num(strategy.within_bars))} candles: ${all.map(entryLabel).join('; ')}`);
  const checks = docs(strategy.confirmations);
  lines.push(checks.length ? `Only when: ${checks.map(c => confirmationLabel(c, tf)).join('; ')}` : 'No confirmations');
  lines.push(`${stopWords(strategy.stop)} · ${targetWords(strategy)}`);
  if (strategy.exits === undefined) lines.push("Exits: the account's break-even and trailing");
  else {
    const e = {...EXIT_DEFAULTS, ...obj(strategy.exits)};
    const parts: string[] = [];
    if (exitOn(strategy, 'breakeven')) parts.push(`break-even at ${num(e.breakeven_r)}R`);
    if (exitOn(strategy, 'trail')) parts.push(`trail after ${num(e.trail_after_r)}R by ${num(e.trail_atr)} ATR`);
    if (exitOn(strategy, 'level')) parts.push('target stops short of a day/week/month level');
    if (exitOn(strategy, 'pyramid')) { const p = obj(e.pyramid); parts.push(`add every ${num(p.step_r, 1)}R, up to ${num(p.max_adds, 2)} adds`); }
    if (exitOn(strategy, 'candles')) parts.push(`stop follows the last ${num(e.trail_bars)} candles' low (high for a sell)`);
    if (exitOn(strategy, 'average')) parts.push(`close once a candle closes past the ${num(e.close_past_average)}-candle average`);
    if (exitOn(strategy, 'after')) parts.push(`close after ${num(e.exit_after_bars)} candle${num(e.exit_after_bars) === 1 ? '' : 's'}`);
    lines.push(`Exits: ${parts.join(', ') || 'none'}`);
  }
  const session = obj(strategy.session);
  const days = Array.isArray(session.days) ? DAYS.filter((_, i) => (session.days as Json[])[i] === true) : [];
  const start = num(session.start_minute), end = num(session.end_minute);
  lines.push(`${days.length ? days.join(' ') : 'Every day'} · ${start === end ? 'all day' : `${clock(start)} to ${clock(end)} broker time`}`);
  lines.push(`Risk ${num(strategy.risk_pct)}% a trade · up to ${num(strategy.max_positions)} open · ${num(strategy.cooldown_bars)} candles between trades${num(strategy.daily_loss_stop) > 0 ? ` · stops for the day after losing ${num(strategy.daily_loss_stop)}` : ''}`);
  return lines;
}

// ---- Backtest money --------------------------------------------------------------

/** How a test turns R into money (backtest_money.rs `MoneySettings`), sent with every test. */
export type BacktestMoney = {start_balance: number; compounding: boolean};
/** The engine's start when told none. */
export const DEFAULT_START_BALANCE = 10_000;
export const MAX_START_BALANCE = 1_000_000_000;

/** The start balance a test begins with: the connected account's balance when known, else 10,000. */
export function startBalanceFor(balance: number | null | undefined): number {
  return typeof balance === 'number' && Number.isFinite(balance) && balance > 0 && balance <= MAX_START_BALANCE ? balance : DEFAULT_START_BALANCE;
}
function typedNumber(typed: string): number { const t = typed.replace(/[,\s]/g, ''); return t === '' ? NaN : Number(t); }
/** A typed start balance ("12,500" reads 12500), or null when the engine would not use it. */
export function parseStartBalance(typed: string): number | null {
  const v = typedNumber(typed);
  return Number.isFinite(v) && v > 0 && v <= MAX_START_BALANCE ? v : null;
}
/** Why a typed start balance cannot be used, in plain words; null when it can. */
export function startBalanceProblem(typed: string): string | null {
  const v = typedNumber(typed);
  if (!Number.isFinite(v)) return 'Start balance: type a number.';
  if (v <= 0) return 'Start balance: more than 0.';
  if (v > MAX_START_BALANCE) return 'Start balance: at most 1,000,000,000.';
  return null;
}
/** The body of `POST /strategies/{id}/backtest`: the start balance and compounding, always both. */
export function backtestBody(money: BacktestMoney): Doc {
  return {start_balance: money.start_balance, compounding: money.compounding};
}
