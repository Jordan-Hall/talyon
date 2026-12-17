import {describe, expect, it} from 'vitest';
import type {Json} from '../api/trading';
import {
  EXIT_DEFAULTS, MAX_ALSO, MAX_CONFIRMATIONS, addConfirmation, addTrigger, confirmationLabel, confirmationProblem, defaultConfirmation,
  defaultEntry, entryLabel, exitOn, exitsProblem, removeConfirmation, removeTrigger, runMode, setCombine, setExitField, setPyramidField,
  setRunMode, setTrigger, setWithinBars, stepProblems, strategyMarkets, strategySummary, toggleExit, type Doc,
  NEXT_LEVEL_DEFAULTS, atStructure, chooseStop, chooseTarget, defaultStop, setStopField, setTargetField, setTargetR, stopProblem, stopWords,
  targetChoice, targetProblem, targetR, targetWords, maCrossProblem,
  backtestBody, chooseSetup, parseStartBalance, setModelField, setupProblem, startBalanceFor, startBalanceProblem,
  setupChoices, setGuardField, guardsChanged,
} from './strategy-builder';

import {FULL_STRATEGY, OLD_STRATEGY} from './strategy-builder.fixtures';

const base = (): Doc => JSON.parse(OLD_STRATEGY);
const obj = (v: Json | undefined): Doc => (typeof v === 'object' && v !== null && !Array.isArray(v) ? v as Doc : {});

describe('strategy builder rules', () => {
  it('passes every step for a strategy with every new field and changes nothing by looking', () => {
    const doc: Doc = JSON.parse(FULL_STRATEGY);
    for (let step = 1; step <= 7; step++) expect(stepProblems(doc, step)).toEqual([]);
    strategySummary(doc); runMode(doc); exitOn(doc, 'pyramid');
    expect(doc).toEqual(JSON.parse(FULL_STRATEGY));
    expect(JSON.stringify(doc)).toBe(FULL_STRATEGY);
    expect(JSON.stringify(setRunMode(setRunMode(doc, 'off'), 'alert'))).toBe(FULL_STRATEGY);
  });
  it('leaves an old strategy byte-identical and valid', () => {
    const doc = base();
    for (let step = 1; step <= 7; step++) expect(stepProblems(doc, step)).toEqual([]);
    expect(JSON.stringify(setRunMode(setRunMode(doc, 'auto'), 'off'))).toBe(OLD_STRATEGY);
    expect(JSON.stringify(removeTrigger(doc, 0))).toBe(OLD_STRATEGY);
    expect(JSON.stringify(toggleExit(toggleExit(doc, 'breakeven', true), 'breakeven', false))).toBe(OLD_STRATEGY);
    expect(JSON.stringify(removeConfirmation(addConfirmation(doc), 0))).toBe(OLD_STRATEGY);
    expect(JSON.stringify(removeTrigger(setWithinBars(setCombine(addTrigger(doc), 'any'), 5), 1))).toBe(OLD_STRATEGY);
  });
  it('offers the default markets and gold without touching the strategy', () => {
    const offered = strategyMarkets(['XAUUSD', 'EURUSD'], {symbols: ['US30']});
    expect(offered.slice(0, 2)).toEqual(['XAUUSD', 'EURUSD']);
    for (const m of ['USDJPY', 'SP500', 'NAS100', 'GER40', 'BTCUSD', 'ETHUSD', 'US30']) expect(offered).toContain(m);
    expect(new Set(offered).size).toBe(offered.length);
  });
});

describe('entry triggers', () => {
  it('adds up to four more, omitting also, combine and within_bars as gd-core does', () => {
    let doc = base();
    for (let i = 0; i < 6; i++) doc = addTrigger(doc);
    expect((doc.also as Doc[]).length).toBe(MAX_ALSO);
    doc = setWithinBars(doc, 3);
    expect(doc.within_bars).toBe(3);
    expect(setWithinBars(doc, 0)).not.toHaveProperty('within_bars');
    doc = setCombine(doc, 'any');
    expect(doc.combine).toBe('any');
    expect(setCombine(doc, 'all')).not.toHaveProperty('combine');
    for (let i = 0; i < 4; i++) doc = removeTrigger(doc, 1);
    expect(doc).not.toHaveProperty('also');
    expect(doc).not.toHaveProperty('combine');
    expect(doc).not.toHaveProperty('within_bars');
  });
  it('builds a fresh shape when the kind changes and keeps the fixed model main-only', () => {
    expect(defaultEntry('research')).toEqual({kind: 'research', model: {setup: 'trend_pullback'}});
    expect(defaultEntry('level_bounce')).toEqual({kind: 'level_bounce', min_touches: 2});
    expect(defaultEntry('trend_line_break')).toEqual({kind: 'trend_line_break', min_score: 0.5});
    const doc = setTrigger(addTrigger(base()), 1, defaultEntry('deterministic'));
    expect(stepProblems(doc, 2)).toContain('A fixed model can only be the main trigger.');
    expect(stepProblems(setTrigger(base(), 0, defaultEntry('deterministic')), 2)).toEqual([]);
    expect(stepProblems({...addTrigger(base()), within_bars: 51}, 2)).toContain('Use 1 to 50 candles.');
    expect(entryLabel({kind: 'structure_break', kinds: ['bos', 'choch']})).toBe('Structure break (BOS or CHoCH)');
    expect(entryLabel({kind: 'research', model: {setup: 'fvg_retest'}})).toBe('Chart setup: Fair value gap retest');
  });
});

describe('confirmations', () => {
  it('labels each kind in plain words', () => {
    const tf = 'M15';
    const label = (kind: string) => confirmationLabel(defaultConfirmation(kind, tf), tf);
    expect(confirmationLabel({kind: 'ema_trend', fast: 20, slow: 50, timeframe: 'H1'}, tf)).toBe('Trend agrees (EMA 20 over 50 on H1)');
    expect(label('ema_trend')).toBe('Trend agrees (EMA 20 over 50 on M15)');
    expect(label('rsi')).toBe('Momentum agrees (RSI 14 between 50 and 80, mirrored for sells)');
    expect(label('atr_band')).toBe('Market moving enough (ATR 14 at least 10 pips)');
    expect(confirmationLabel({kind: 'atr_band', period: 14, min_pips: 10, max_pips: 40}, tf)).toBe('Market moving enough (ATR 14 between 10 and 40 pips)');
    expect(confirmationLabel({kind: 'atr_band', period: 14, min_pips: 0, max_pips: 40}, tf)).toBe('Market calm enough (ATR 14 at most 40 pips)');
    expect(label('htf_bias')).toBe('Bigger picture agrees (H1 bias)');
    expect(label('near_level')).toBe('Near a level (a day/week/month level within 0.5 ATR)');
    expect(label('away_from_level')).toBe('Room to run (no day/week/month level within 1 ATR ahead)');
    expect(confirmationLabel(defaultConfirmation('away_from_opposing_fvg', 'H4'), 'H4')).toContain('Clear of opposing FVG');
    expect(label('candle')).toBe('Candle pattern (engulfing)');
    expect(confirmationLabel({kind: 'candle', pattern: 'strong_close'}, tf)).toBe('Candle pattern (strong close)');
    expect(confirmationLabel({kind: 'candle', pattern: 'full_engulfing'}, tf)).toBe('Candle pattern (full engulfing (body + wick))');
    expect(entryLabel(defaultEntry('smt'))).toContain('SMT divergence vs inverse USDJPY');
    expect(confirmationLabel({kind: 'near_level', levels: 'fvg', max_atr: 0.5}, tf)).toBe('Near a level (a fair value gap (FVG) within 0.5 ATR)');
    expect(label('when_near')).toContain('Confirm when near');
    expect(label('when_near')).toContain('fair value gap (FVG)');
    expect(label('any_of')).toContain('Any 1 of 2');
  });
  it('mirrors the engine limits', () => {
    const tf = 'M15';
    const bad = (c: Doc) => confirmationProblem(c, tf);
    for (const kind of ['ema_trend', 'rsi', 'atr_band', 'htf_bias', 'near_level', 'away_from_level', 'candle']) expect(bad(defaultConfirmation(kind, tf))).toBeNull();
    expect(bad({kind: 'ema_trend', fast: 50, slow: 50, timeframe: ''})).not.toBeNull();
    expect(bad({kind: 'ema_trend', fast: 0, slow: 50, timeframe: ''})).not.toBeNull();
    expect(bad({kind: 'ema_trend', fast: 20, slow: 501, timeframe: ''})).not.toBeNull();
    expect(bad({kind: 'ema_trend', fast: 20, slow: 50, timeframe: 'M5'})).toMatch(/M15 or a higher/);
    expect(confirmationProblem({kind: 'ema_trend', fast: 20, slow: 50, timeframe: 'H4'}, 'M30')).toBeNull();
    expect(bad({kind: 'rsi', period: 1, min: 50, max: 80})).not.toBeNull();
    expect(bad({kind: 'rsi', period: 14, min: 80, max: 80})).not.toBeNull();
    expect(bad({kind: 'rsi', period: 14, min: 0, max: 101})).not.toBeNull();
    expect(bad({kind: 'atr_band', period: 14, min_pips: 10, max_pips: 10})).not.toBeNull();
    expect(bad({kind: 'atr_band', period: 201, min_pips: 0, max_pips: 0})).not.toBeNull();
    expect(bad({kind: 'atr_band', period: 14, min_pips: -1, max_pips: 0})).not.toBeNull();
    expect(bad({kind: 'htf_bias', timeframe: ''})).toBe('Choose the bigger timeframe.');
    expect(bad({kind: 'near_level', levels: 'session', max_atr: 0})).not.toBeNull();
    expect(bad({kind: 'away_from_level', max_atr: 20.5})).not.toBeNull();
    expect(bad({kind: 'away_from_level', max_atr: 20})).toBeNull();
  });
  it('rechecks timeframes when the strategy timeframe moves up', () => {
    const doc = {...base(), timeframe: 'M15', confirmations: [{kind: 'htf_bias', timeframe: 'H1'}]};
    expect(stepProblems(doc, 3)).toEqual([]);
    expect(stepProblems({...doc, timeframe: 'H4'}, 3)[0]).toMatch(/Confirmation 1/);
    expect(stepProblems({...doc, timeframe: 'H4'}, 7).length).toBeGreaterThan(0);
  });
  it('adds at most ten and drops the key when the last goes', () => {
    let doc = base();
    for (let i = 0; i < 12; i++) doc = addConfirmation(doc);
    expect((doc.confirmations as Doc[]).length).toBe(MAX_CONFIRMATIONS);
    for (let i = 0; i < 10; i++) doc = removeConfirmation(doc, 0);
    expect(doc).not.toHaveProperty('confirmations');
  });
});

describe('exits', () => {
  it('creates exits with the engine defaults on the first switch and removes them with the last', () => {
    let doc = toggleExit(base(), 'breakeven', true);
    expect(doc.exits).toEqual({...EXIT_DEFAULTS, breakeven_r: 1});
    doc = toggleExit(doc, 'trail', true);
    expect((doc.exits as Doc).trail_after_r).toBe(1.5);
    doc = toggleExit(doc, 'pyramid', true);
    expect((doc.exits as Doc).pyramid).toEqual({step_r: 1, max_adds: 2, require_protected: true, lot_rule: {rule: 'same'}});
    doc = toggleExit(doc, 'level', true);
    expect((doc.exits as Doc).target_at_level).toBe(true);
    expect(['breakeven', 'trail', 'level', 'pyramid'].every(p => exitOn(doc, p as never))).toBe(true);
    doc = toggleExit(doc, 'breakeven', false);
    doc = toggleExit(doc, 'trail', false);
    doc = toggleExit(doc, 'pyramid', false);
    expect(doc.exits).toEqual({...EXIT_DEFAULTS, target_at_level: true});
    doc = toggleExit(doc, 'level', false);
    expect(doc).not.toHaveProperty('exits');
    expect(toggleExit(base(), 'trail', true).exits).toEqual({...EXIT_DEFAULTS, trail_after_r: 1.5});
  });
  it('mirrors exits.validate', () => {
    const on = toggleExit(base(), 'breakeven', true);
    expect(exitsProblem(on.exits)).toBeNull();
    expect(exitsProblem(undefined)).toBeNull();
    expect(exitsProblem(setExitField(on, 'lock_r', 1).exits)).toMatch(/lock in less/);
    expect(exitsProblem(setExitField(on, 'breakeven_r', 21).exits)).toMatch(/at most 20R/);
    expect(exitsProblem(setExitField(on, 'level_buffer_atr', 6).exits)).toMatch(/5 ATR/);
    expect(exitsProblem(setExitField(on, 'lock_r', -1).exits)).toMatch(/0 or more/);
    const adds = toggleExit(base(), 'pyramid', true);
    expect(exitsProblem(setPyramidField(adds, 'lock_r', 0.5).exits)).toBeNull();
    expect(exitsProblem(setPyramidField(adds, 'lock_r', null).exits)).toBeNull();
    expect(exitsProblem(setPyramidField(adds, 'lock_r', 11).exits)).toMatch(/Lock profit/);
    const trail = toggleExit(base(), 'trail', true);
    expect(exitsProblem(setExitField(trail, 'trail_atr', 0).exits)).toMatch(/trailing distance/);
    expect(exitsProblem(setExitField(base(), 'trail_atr', 0).exits)).toBeNull();
    const add = toggleExit(base(), 'pyramid', true);
    expect(exitsProblem(setPyramidField(add, 'max_adds', 11).exits)).not.toBeNull();
    expect(exitsProblem(setPyramidField(add, 'step_r', 0).exits)).not.toBeNull();
    expect(exitsProblem(setPyramidField(add, 'step_r', 20).exits)).toBeNull();
  });
});

describe('run mode', () => {
  it('maps Auto, Alert and Off onto enabled and alert', () => {
    expect(setRunMode(base(), 'alert')).toMatchObject({enabled: true, alert: true});
    expect(setRunMode(base(), 'auto')).toMatchObject({enabled: true});
    expect(setRunMode(base(), 'auto')).not.toHaveProperty('alert');
    expect(setRunMode({...base(), enabled: true, alert: true}, 'auto')).toMatchObject({enabled: true, alert: false});
    expect(setRunMode({...base(), enabled: true, alert: true}, 'off')).toMatchObject({enabled: false});
    expect(runMode({enabled: true, alert: true})).toBe('alert');
    expect(runMode({enabled: true})).toBe('auto');
    expect(runMode({enabled: false, alert: true})).toBe('off');
  });
});

describe('review', () => {
  it('summarises the strategy in plain lines', () => {
    const lines = strategySummary(JSON.parse(FULL_STRATEGY));
    expect(lines[0]).toBe('XAUUSD, NAS100 · M15');
    expect(lines[1]).toMatch(/^Enters on any of: Structure break \(BOS or CHoCH\); Bounce off a level/);
    expect(lines[3]).toBe('Stop 1.5 ATR away · target 2R');
    expect(lines[4]).toBe('Exits: break-even at 1R, trail after 1.5R by 1 ATR, target stops short of a day/week/month level, add every 1R, up to 2 adds');
    expect(lines[5]).toBe('Mon Tue Wed Thu Fri · 07:00 to 20:00 broker time');
    expect(strategySummary(base())[4]).toBe("Exits: the account's break-even and trailing");
  });

  it('asks for at least one market, so a strategy never trades every market by accident', () => {
    expect(stepProblems({...(JSON.parse(OLD_STRATEGY) as Doc), symbols: []}, 1)).toContain('Choose at least one market.');
    expect(stepProblems(JSON.parse(OLD_STRATEGY) as Doc, 1)).toEqual([]);
  });
});

describe('stops and targets at structure', () => {
  const stops = [
    {mode: 'swing', pad_atr: 0.1, pad_pips: 0, lookback: 48, min_stop_atr: 0.25, max_stop_atr: 6},
    {mode: 'level', kinds: ['sr', 'fvg'], pad_atr: 0.2, pad_pips: 3, min_stop_atr: 0.5, max_stop_atr: 8},
    {mode: 'structure_break', pad_atr: 0.1, pad_pips: 0, lookback: 120, min_stop_atr: 0.25, max_stop_atr: 6},
    {mode: 'swing'},
    {mode: 'a_future_mode', extra: 1},
  ];
  const targets = [undefined, {mode: 'r_multiple', r: 3}, {mode: 'next_level', kinds: ['period', 'swing'], min_r: 1.5, buffer_atr: 0.2, buffer_pips: 1, fallback_r: 2}, {mode: 'next_level'}];
  it('keeps every stop and target untouched through the steps', () => {
    for (const stop of stops) for (const target of targets) {
      const doc: Doc = {...JSON.parse(OLD_STRATEGY), stop, ...(target ? {target} : {})};
      const json = JSON.stringify(doc);
      for (let step = 1; step <= 7; step++) expect(stepProblems(doc, step)).toEqual([]);
      strategySummary(doc);
      expect(JSON.stringify(chooseStop(doc, String(stop.mode)))).toBe(json);
      expect(JSON.stringify(chooseTarget(doc, targetChoice(doc)))).toBe(json);
      expect(JSON.stringify(setRunMode(setRunMode(doc, 'auto'), 'off'))).toBe(json);
    }
  });
  it('writes only the chosen mode\'s fields with gd-core\'s defaults', () => {
    const doc: Doc = {...JSON.parse(OLD_STRATEGY), stop: stops[1]};
    expect(chooseStop(doc, 'swing').stop).toEqual({mode: 'swing', pad_atr: 0.1, pad_pips: 0, lookback: 48, min_stop_atr: 0.25, max_stop_atr: 6});
    expect(chooseStop(doc, 'level').stop).toEqual(stops[1]);
    expect(chooseStop(doc, 'structure_break').stop).toEqual({mode: 'structure_break', pad_atr: 0.1, pad_pips: 0, lookback: 120, min_stop_atr: 0.25, max_stop_atr: 6});
    expect(chooseStop(doc, 'atr').stop).toEqual({mode: 'atr', multiple: 1.5});
    expect(chooseStop(doc, 'pips').stop).toEqual({mode: 'pips', pips: 20});
    expect(chooseStop(doc, 'last_swing').stop).toEqual({mode: 'last_swing', pad_atr: 0.25});
    expect(defaultStop('level')).toEqual({mode: 'level', kinds: ['sr', 'period', 'session'], pad_atr: 0.1, pad_pips: 0, min_stop_atr: 0.25, max_stop_atr: 6});
    const old: Doc = JSON.parse(OLD_STRATEGY);
    const next = chooseTarget(old, 'next_level');
    expect(next.target).toEqual(NEXT_LEVEL_DEFAULTS);
    expect(next.target).toEqual({mode: 'next_level', kinds: ['sr', 'period', 'session', 'swing'], min_r: 1, buffer_atr: 0.1, buffer_pips: 0, fallback_r: 0});
    expect(JSON.stringify(chooseTarget(next, 'r_multiple'))).toBe(OLD_STRATEGY);
    expect(chooseTarget({...old, target: {mode: 'r_multiple', r: 3}}, 'r_multiple').target).toEqual({mode: 'r_multiple', r: 3});
    const explicit = setTargetR({...old, target: {mode: 'r_multiple', r: 3}}, 4);
    expect(explicit.target).toEqual({mode: 'r_multiple', r: 4});
    expect(explicit.tp_r).toBe(1.5);
    expect(targetR(explicit)).toBe(4);
    expect(setTargetR(old, 2.5)).toMatchObject({tp_r: 2.5});
    expect(setTargetR(old, 2.5)).not.toHaveProperty('target');
    expect(atStructure(old)).toBe(false);
    expect(atStructure(next)).toBe(true);
    expect(atStructure(chooseStop(old, 'swing'))).toBe(true);
  });
  it('mirrors StopMode::validate and TargetMode::validate', () => {
    const swing: Doc = {stop: defaultStop('swing')};
    const bad = (field: string, value: number, stop = swing) => stopProblem(setStopField(stop, field, value).stop);
    expect(stopProblem(defaultStop('swing'))).toBeNull();
    expect(bad('pad_atr', -0.1)).not.toBeNull();
    expect(bad('pad_pips', -1)).not.toBeNull();
    expect(bad('pad_atr', 5.5)).toMatch(/5 ATR/);
    expect(bad('pad_atr', 5)).toBeNull();
    expect(bad('min_stop_atr', 6)).not.toBeNull();
    expect(bad('max_stop_atr', 51)).not.toBeNull();
    expect(bad('max_stop_atr', 50)).toBeNull();
    expect(bad('min_stop_atr', -1)).not.toBeNull();
    expect(bad('lookback', 0)).toMatch(/1,000/);
    expect(bad('lookback', 1001)).not.toBeNull();
    expect(bad('lookback', 1000)).toBeNull();
    expect(stopProblem(setStopField({stop: defaultStop('level')}, 'kinds', []).stop)).toMatch(/kind of level/);
    expect(stopProblem({mode: 'a_future_mode'})).toBeNull();
    const nl: Doc = {target: {...NEXT_LEVEL_DEFAULTS}};
    const badT = (field: string, value: Json) => targetProblem(setTargetField(nl, field, value).target);
    expect(targetProblem(nl.target)).toBeNull();
    expect(badT('kinds', [])).toMatch(/kind of level/);
    expect(badT('min_r', -1)).not.toBeNull();
    expect(badT('buffer_pips', -1)).not.toBeNull();
    expect(badT('min_r', 21)).toMatch(/20R/);
    expect(badT('fallback_r', 21)).toMatch(/20R/);
    expect(badT('fallback_r', 20)).toBeNull();
    expect(badT('buffer_atr', 5.1)).toMatch(/5 ATR/);
    expect(targetProblem({mode: 'r_multiple', r: 0})).not.toBeNull();
    expect(targetProblem({mode: 'r_multiple', r: 20.5})).not.toBeNull();
    expect(targetProblem({mode: 'r_multiple', r: 20})).toBeNull();
    expect(targetProblem(undefined)).toBeNull();
    const fixed: Doc = {...JSON.parse(OLD_STRATEGY), entry: {kind: 'deterministic'}};
    expect(stepProblems(fixed, 4)).toEqual([]);
    expect(stepProblems(chooseStop(fixed, 'swing'), 4)[0]).toMatch(/fixed model/);
    expect(stepProblems(chooseTarget(fixed, 'next_level'), 4)[0]).toMatch(/fixed model/);
    expect(stepProblems(setStopField(JSON.parse(OLD_STRATEGY), 'mode', 'swing'), 4)).toEqual([]);
  });
  it('says the stop and target in words in the review', () => {
    expect(stopWords(defaultStop('swing'))).toBe('Stop beyond the last swing (48 candles back), 0.1 ATR pad');
    expect(stopWords(stops[1])).toBe('Stop beyond the nearest support or resistance, fair value gap, 0.2 ATR + 3 pips pad');
    expect(stopWords(defaultStop('structure_break'))).toBe('Stop beyond the swing before the break (120 candles back), 0.1 ATR pad');
    expect(stopWords(defaultStop('last_swing'))).toBe('Stop behind the signal candle, 0.25 ATR pad');
    const old: Doc = JSON.parse(OLD_STRATEGY);
    expect(targetWords(chooseTarget(old, 'next_level'))).toBe('target at the next support or resistance, day/week/month level, session high or low, swing at least 1R away, else no trade');
    expect(targetWords({target: {mode: 'next_level', kinds: ['period'], min_r: 1.5, fallback_r: 2}})).toBe('target at the next day/week/month level at least 1.5R away, else 2R');
    expect(targetWords({...old, target: {mode: 'r_multiple', r: 3}})).toBe('target 3R');
    // Every strategy aims somewhere: at its own price, or where the engine would put it.
    expect(targetWords({tp_r: 0, entry: {kind: 'vwap', mode: 'fade'}})).toBe('target VWAP');
    expect(targetWords({tp_r: 0, entry: {kind: 'breakout'}})).toBe('target 6R');
    const none = (s: Doc) => stepProblems(s, 4).some(p => p.startsWith('Every strategy needs a target'));
    expect(none({...old, entry: {kind: 'breakout'}, tp_r: 0})).toBe(true);
    expect(none({...old, entry: {kind: 'breakout'}, tp_r: 2})).toBe(false);
    expect(none({...old, entry: {kind: 'failed_break'}, tp_r: 0})).toBe(false);
    expect(none({...old, entry: {kind: 'failed_break'}, combine: 'any', also: [{kind: 'breakout'}], tp_r: 0})).toBe(true);
    expect(strategySummary(chooseStop(chooseTarget(old, 'next_level'), 'swing'))[3])
      .toBe('Stop beyond the last swing (48 candles back), 0.1 ATR pad · target at the next support or resistance, day/week/month level, session high or low, swing at least 1R away, else no trade');
  });
});

describe('VWAP, order flow and order blocks', () => {
  it('offers them with the engine defaults and refuses what the engine refuses', async () => {
    const b = await import('./strategy-builder');
    expect(b.defaultEntry('vwap')).toEqual({kind: 'vwap', anchor: 'day', band: 2, mode: 'fade'});
    expect(b.defaultEntry('order_block')).toEqual({kind: 'order_block', pivot: 2, max_age: 120, fresh: true});
    expect(b.entryLabel({kind: 'vwap', anchor: 'day', band: 0, mode: 'pullback'})).toBe('Pullback to VWAP (daily), with the trend');
    const base = {timeframe: 'H1', symbols: ['XAUUSD'], entry: {kind: 'vwap', anchor: 'day', band: 0.5, mode: 'fade'}};
    expect(b.stepProblems(base, 2)).toContain('A VWAP fade needs a band at least 1 deviation from VWAP.');
    expect(b.stepProblems({...base, entry: {kind: 'vwap', band: 2, mode: 'fade'}}, 2)).toEqual([]);
    for (const k of ['vwap_side', 'flow', 'volume', 'in_order_block', 'rsi_divergence']) {
      const c = b.defaultConfirmation(k, 'H1');
      expect(b.confirmationProblem(c, 'H1')).toBeNull();
      expect(b.confirmationLabel(c, 'H1')).not.toBe(k);
    }
    expect(b.confirmationProblem({kind: 'in_order_block', pivot: 0, max_age: 120}, 'H1')).not.toBeNull();
  });
});

describe('order flow agrees', () => {
  it('is for Bitcoin alone and at most a day of live order flow, as the engine refuses', async () => {
    const b = await import('./strategy-builder');
    const flow = {kind: 'flow', bars: 3};
    const gold = {timeframe: 'H1', symbols: ['XAUUSD'], confirmations: [flow]};
    expect(b.stepProblems(gold, 3)).toEqual(['Order flow agrees needs live exchange order flow. Only Bitcoin has it: pick Bitcoin as the only market, or remove this check.']);
    expect(b.stepProblems({...gold, symbols: ['BTCUSD', 'XAUUSD']}, 3)).toHaveLength(1);
    expect(b.stepProblems({...gold, symbols: []}, 3)).toHaveLength(1);
    expect(b.stepProblems({...gold, symbols: ['BTCUSDm']}, 3)).toEqual([]);
    expect(b.stepProblems({...gold, symbols: ['BTCUSD'], timeframe: 'H4', confirmations: [{kind: 'flow', bars: 7}]}, 3))
      .toEqual(['Order flow agrees: at most 6 candles on H4 (a day of live order flow).']);
    expect(b.stepProblems({...gold, symbols: ['BTCUSD']}, 7)).not.toContain(expect.stringContaining('Order flow'));
    // The choice is not offered where it cannot run; VWAP, volume and order blocks stay.
    const kinds = (s: Doc) => b.confirmationKinds(s, '').map(([k]) => k);
    expect(kinds(gold)).not.toContain('flow');
    expect(kinds(gold)).toEqual(expect.arrayContaining(['vwap_side', 'volume', 'in_order_block']));
    expect(kinds({...gold, symbols: ['BTCUSD']})).toContain('flow');
    expect(b.confirmationKinds(gold, 'flow').map(([k]) => k)).toContain('flow');
    expect(b.maxFlowBars('M1')).toBe(50);
    expect(b.maxFlowBars('D1')).toBe(1);
    expect(b.confirmationLabel(flow, 'H1')).toBe('Order flow agrees (last 3 candles of live Bitcoin order flow)');
  });
  it('says why a strategy is off or waiting for live order flow', async () => {
    const b = await import('./strategy-builder');
    expect(b.liveFlowLine({id: 'a'})).toBe('');
    expect(b.liveFlowLine({id: 'a', notice: 'X was switched off: it reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on again when it is back.'}))
      .toBe('▲ X was switched off: it reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on again when it is back.');
    expect(b.liveFlowLine({id: 'a', live_flow: 'starting'})).toBe('▲ Waiting for live order flow.');
    expect(b.liveFlowLine({id: 'a', live_flow: 'live', blocked: 'Waiting for enough live order flow to cover its check.'})).toBe('▲ Waiting for enough live order flow to cover its check.');
    expect(b.liveFlowLine({id: 'a', live_flow: 'live', blocked: 'Outside the session.'})).toBe('');
  });
});

describe('M and W', () => {
  it('offers the three ways in with the engine defaults', async () => {
    const b = await import('./strategy-builder');
    expect(b.defaultEntry('double_pattern')).toEqual({kind: 'double_pattern', way: 'break', tolerance_atr: 0.3, depth_atr: 1, lookback: 60, pivot: 3});
    expect(b.entryLabel({kind: 'double_pattern', way: 'retest'})).toBe('M and W, in on the retest of the middle line');
    expect(b.ENTRY_KINDS.find(k => k.kind === 'double_pattern')?.mainOnly).toBe(true);
  });
});

describe('moving averages cross', () => {
  it('starts from gd-core defaults and reads plainly', () => {
    const e = defaultEntry('ma_cross');
    expect(e).toEqual({kind: 'ma_cross', fast: 9, fast_ma: 'ema', slow: 21, slow_ma: 'ema', buy: true, sell: true});
    expect(entryLabel(e)).toBe('Moving averages cross: exponential 9 over exponential 21, buys and sells');
    expect(entryLabel({...e, fast_ma: 'sma', sell: false})).toBe('Moving averages cross: simple 9 over exponential 21, buys only');
  });
  it('refuses what gd-core refuses, in its words', () => {
    const e = defaultEntry('ma_cross');
    expect(maCrossProblem(e)).toBeNull();
    expect(maCrossProblem({...e, fast: 21})).toBe('The slow average needs more candles than the fast one.');
    expect(maCrossProblem({...e, slow: 501})).toBe('Each moving average is 1 to 500 candles.');
    expect(maCrossProblem({...e, buy: false, sell: false})).toBe('Take buys, sells or both on the moving averages cross.');
    const strategy: Doc = {timeframe: 'H1', symbols: ['XAUUSD'], entry: {...e, fast: 50, slow: 20}};
    expect(stepProblems(strategy, 2)).toContain('The slow average needs more candles than the fast one.');
  });
});

// The named systems as gd-core's library holds them (rules/strategy_library.json), with the
// per-timeframe changes the desk serves (`on_timeframe`), on every timeframe each offers.
const NAMED: {id: string; tfs: Record<string, Doc>; exits?: Doc}[] = [
  {id: 'lib_connors_rsi2', tfs: {H4: {setup: 'rsi_pullback', slow: 200}, D1: {setup: 'rsi_pullback', slow: 200}}, exits: {close_past_average: 5}},
  {id: 'lib_bollinger_squeeze', tfs: Object.fromEntries(['M15', 'M30', 'H1', 'H4', 'D1'].map(tf => [tf, {setup: 'bollinger_squeeze', lookback: 20}]))},
  {id: 'lib_orb_us', tfs: {
    M5: {setup: 'session_breakout', session_start_utc: 570, session_range_minutes: 15, session_zone: 'new_york'},
    M15: {setup: 'session_breakout', session_start_utc: 570, session_range_minutes: 30, session_zone: 'new_york'}}},
  {id: 'lib_orb_dax', tfs: {
    M5: {setup: 'session_breakout', session_start_utc: 480, session_range_minutes: 15, session_zone: 'london'},
    M15: {setup: 'session_breakout', session_start_utc: 480, session_range_minutes: 30, session_zone: 'london'}}},
  {id: 'lib_inside_bar', tfs: {H4: {setup: 'inside_bar_breakout', fast: 30, slow: 120}, D1: {setup: 'inside_bar_breakout', fast: 20, slow: 50}}},
];

describe('named systems', () => {
  it('open in the builder on every timeframe they offer, pass every step and save byte for byte', () => {
    for (const n of NAMED) for (const [tf, model] of Object.entries(n.tfs)) {
      const doc: Doc = {...base(), id: n.id, timeframe: tf, entry: {kind: 'research', model}, ...(n.exits ? {exits: n.exits} : {})};
      const json = JSON.stringify(doc);
      for (let step = 1; step <= 7; step++) expect(stepProblems(doc, step), `${n.id} on ${tf}, step ${step}`).toEqual([]);
      strategySummary(doc);
      // Touching each setting and putting it back leaves the document as it came.
      const entry = doc.entry as Doc;
      let edited = chooseSetup(entry, String((model as Doc).setup));
      for (const [k, v] of Object.entries(model)) if (k !== 'setup') edited = setModelField(setModelField(edited, k, 7), k, v);
      expect(JSON.stringify({...doc, entry: edited}), `${n.id} on ${tf}`).toBe(json);
    }
    expect(entryLabel({kind: 'research', model: {setup: 'session_breakout'}})).toBe('Chart setup: Opening range breakout');
  });
  it('start from the library settings and leave out what gd-core leaves out', () => {
    const e = {kind: 'research', model: {setup: 'trend_pullback'}};
    expect(chooseSetup(e, 'rsi_pullback').model).toEqual({setup: 'rsi_pullback', slow: 200});
    expect(chooseSetup(e, 'inside_bar_breakout').model).toEqual({setup: 'inside_bar_breakout', fast: 20, slow: 50});
    expect(chooseSetup(e, 'session_breakout').model).toEqual({setup: 'session_breakout', session_start_utc: 480, session_range_minutes: 60, session_zone: 'london'});
    const sq = chooseSetup(e, 'bollinger_squeeze');
    expect(setModelField(sq, 'band_sd', 2.5).model).toEqual({setup: 'bollinger_squeeze', lookback: 20, band_sd: 2.5});
    expect(setModelField(setModelField(sq, 'band_sd', 2.5), 'band_sd', 2).model).toEqual({setup: 'bollinger_squeeze', lookback: 20});
    expect(setModelField(chooseSetup(e, 'session_breakout'), 'session_zone', 'fixed').model).not.toHaveProperty('session_zone');
  });
  it('refuse what gd-core refuses, and an opening range that would never fire', () => {
    expect(setupProblem({setup: 'rsi_pullback', slow: 12}, 'D1')).toBe('Trend average: 13 to 250.');
    expect(setupProblem({setup: 'rsi_pullback', slow: 200, rsi_level: 50}, 'D1')).toMatch(/^Buy when RSI is under/);
    expect(setupProblem({setup: 'bollinger_squeeze', lookback: 200, squeeze_bars: 98}, 'H1')).toBeNull();
    expect(setupProblem({setup: 'bollinger_squeeze', lookback: 200, squeeze_bars: 99}, 'H1')).toBe('Band length plus "Narrowest of the last": at most 298 candles together.');
    expect(setupProblem({setup: 'inside_bar_breakout', fast: 50, slow: 50}, 'D1')).toBe('The slow average needs more candles than the fast one.');
    const orb = {setup: 'session_breakout', session_start_utc: 480, session_range_minutes: 60, session_zone: 'london'};
    expect(setupProblem(orb, 'H4')).toBe('An opening range needs candles of an hour or shorter (M1 to H1).');
    expect(setupProblem({...orb, session_range_minutes: 20}, 'M15')).toBe('Range length: a whole number of M15 candles (15 minutes each).');
    expect(setupProblem({...orb, session_start_utc: 510}, 'H1')).toBe('The range must start where a H1 candle starts.');
    expect(setupProblem({...orb, session_start_utc: 1425, session_range_minutes: 30}, 'M15')).toBe('The range must end by midnight.');
    expect(setupProblem({...orb, session_zone: 'tokyo'}, 'M15')).toBe('Choose UTC, London or New York for the clock.');
    const strategy: Doc = {...base(), timeframe: 'H4', entry: {kind: 'research', model: orb}};
    expect(stepProblems(strategy, 2)).toEqual(['An opening range needs candles of an hour or shorter (M1 to H1).']);
    // No raw engine words: nothing with an underscore reaches the screen.
    for (const p of stepProblems(strategy, 7)) expect(p).not.toMatch(/_/);
  });
});

describe('candle exits', () => {
  it('switch on at a sensible count, leave the key out when off, and are checked', () => {
    const on = toggleExit(base(), 'candles', true);
    expect(exitOn(on, 'candles')).toBe(true);
    expect((on.exits as Doc).trail_bars).toBe(20);
    const both = toggleExit(on, 'average', true);
    expect((both.exits as Doc).close_past_average).toBe(5);
    expect(toggleExit(both, 'candles', false).exits).not.toHaveProperty('trail_bars');
    expect(JSON.stringify(toggleExit(toggleExit(both, 'candles', false), 'average', false))).toBe(OLD_STRATEGY);
    expect(exitsProblem({close_past_average: 5})).toBeNull();
    expect(exitsProblem({trail_bars: 1})).toBe('Stop behind recent candles: 2 to 250 candles.');
    expect(exitsProblem({close_past_average: 251})).toBe('Close past an average: 2 to 250 candles.');
    expect(strategySummary(both).join(' ')).toMatch(/stop follows the last 20 candles' low.*close once a candle closes past the 5-candle average/);
  });
});

describe('backtest money', () => {
  it('starts from the account balance when known, else 10,000, and sends both settings', () => {
    expect(startBalanceFor(2345.67)).toBe(2345.67);
    expect(startBalanceFor(null)).toBe(10000);
    expect(startBalanceFor(0)).toBe(10000);
    expect(parseStartBalance('12,500')).toBe(12500);
    expect(parseStartBalance('0')).toBeNull();
    expect(startBalanceProblem('')).toBe('Start balance: type a number.');
    expect(startBalanceProblem('-1')).toBe('Start balance: more than 0.');
    expect(startBalanceProblem('2000000000')).toBe('Start balance: at most 1,000,000,000.');
    expect(startBalanceProblem('10,000')).toBeNull();
    expect(backtestBody({start_balance: 2500, compounding: true})).toEqual({start_balance: 2500, compounding: true});
    expect(JSON.stringify(backtestBody({start_balance: 10000, compounding: false}))).toBe('{"start_balance":10000,"compounding":false}');
  });
});

describe('daily index setups, time exit and entry guards', () => {
  const daily = (over: Doc = {}): Doc => ({...base(), timeframe: 'D1', symbols: ['SP500', 'NAS100'], entry: {kind: 'research', model: {setup: 'turn_of_month', slow: 200, long_only: true}}, ...over});
  it('offers turn of the month and IBS only on daily index strategies', () => {
    const ids = (tf: string, syms: string[]) => setupChoices(tf, syms, 'trend_pullback').map(([v]) => v);
    expect(ids('D1', ['SP500', 'GER40.cash'])).toEqual(expect.arrayContaining(['turn_of_month', 'ibs_reversion']));
    expect(ids('H4', ['SP500'])).not.toContain('turn_of_month');
    expect(ids('D1', ['SP500', 'EURUSD'])).not.toContain('ibs_reversion');
    expect(ids('D1', [])).not.toContain('turn_of_month');
  });
  it('starts them buying only and refuses any other timeframe, side or market', () => {
    expect(chooseSetup({kind: 'research', model: {}}, 'ibs_reversion').model).toEqual({setup: 'ibs_reversion', slow: 200, long_only: true});
    expect(stepProblems(daily(), 2)).toEqual([]);
    expect(stepProblems(daily({timeframe: 'H4'}), 2)[0]).toMatch(/D1/);
    expect(stepProblems(daily({symbols: ['SP500', 'XAUUSD']}), 2)[0]).toMatch(/index markets/);
    expect(stepProblems(daily({entry: {kind: 'research', model: {setup: 'ibs_reversion', slow: 200}}}), 2)[0]).toMatch(/buys only/);
  });
  it('closes after a number of candles, left out when off', () => {
    let s = toggleExit(base(), 'after', true);
    expect(obj(s.exits).exit_after_bars).toBe(5);
    expect(exitOn(s, 'after')).toBe(true);
    expect(exitsProblem({exit_after_bars: 1})).toBeNull();
    expect(exitsProblem({exit_after_bars: 251})).toMatch(/Close after/);
    s = toggleExit(s, 'after', false);
    expect(s).not.toHaveProperty('exits');
  });
  it('keeps guards out at 0, counts the ones on and refuses out-of-range values', () => {
    let s = setGuardField(base(), 'spread_guard_k', 3);
    s = setGuardField(s, 'rollover_guard', true);
    expect(guardsChanged(s)).toBe(2);
    expect(stepProblems(s, 6)).toEqual([]);
    expect(setGuardField(s, 'spread_guard_k', 0)).not.toHaveProperty('spread_guard_k');
    expect(setGuardField(s, 'rollover_guard', false)).not.toHaveProperty('rollover_guard');
    expect(stepProblems(setGuardField(s, 'spread_guard_k', 0.5), 6).join()).toMatch(/0 \(off\) or 1 to 20/);
    expect(stepProblems(setGuardField(s, 'open_guard_minutes', 2.5), 6).length).toBe(1);
  });
  it('keeps fields it does not know when editing', () => {
    const s = setGuardField({...base(), future_field: {x: 1}}, 'vol_target_pct', 10);
    expect(s.future_field).toEqual({x: 1});
  });
});
