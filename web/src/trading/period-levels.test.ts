import {describe, expect, it} from 'vitest';
import {DEFAULT_COLOURS, DEFAULT_PERIOD_PREFS, anyPeriodOn, colourOf, defaultPeriodPrefs, loadPeriodPrefs, parsePeriods, periodLabel, periodLineText, periodLineTitle, periodLines, savePeriodPrefs, type PeriodPrefs} from './period-levels';

const level = (period: string, current: boolean, high: number, low: number, taken: [boolean, boolean] = [false, false]) =>
  ({period, current, start: 1, end: 2, high, low, mid: (high + low) / 2, high_taken: taken[0], low_taken: taken[1]});
const markup = {periods: [
  level('day', false, 110, 100, [true, false]), level('day', true, 112, 104),
  level('week', false, 120, 90, [false, true]), level('week', true, 115, 95),
  level('month', false, 130, 80), level('month', true, 125, 85),
]};
const prefs = (patch: Partial<PeriodPrefs>): PeriodPrefs => ({...defaultPeriodPrefs(), ...patch});

describe('day / week / month levels', () => {
  it('parses the periods of a markup result and leaves malformed ones out', () => {
    const parsed = parsePeriods({...markup, periods: [...markup.periods, {period: 'year', high: 1, low: 0, mid: 0.5},
      {period: 'day', high: 1, low: 2, mid: 1.5}, {period: 'day', high: 'x', low: 0, mid: 0}, 7, null]});
    expect(parsed).toHaveLength(6);
    expect(parsed[0]).toEqual({period: 'day', current: false, start: 1, end: 2, high: 110, low: 100, mid: 105, high_taken: true, low_taken: false});
    expect(parsePeriods({})).toEqual([]);
    expect(parsePeriods(null)).toEqual([]);
  });
  it('names each line short, in words, with an own name, or not at all', () => {
    expect(periodLabel('day', 'H')).toBe('PDH');
    expect(periodLabel('week', 'L')).toBe('PWL');
    expect(periodLabel('month', 'M')).toBe('PMM');
    expect(periodLabel('day', 'H', prefs({labels: 'words'}))).toBe('Prev day high');
    expect(periodLabel('week', 'M', prefs({labels: 'words'}))).toBe('Prev week 50%');
    expect(periodLabel('day', 'L', prefs({names: {day: ' Yesterday ', week: '', month: ''}}))).toBe('Yesterday low');
    expect(periodLabel('day', 'L', prefs({labels: 'none', names: {day: 'Yesterday', week: '', month: ''}}))).toBe('');
  });
  it('shows the previous day, week and month by default and never a running period', () => {
    const lines = periodLines(parsePeriods(markup), DEFAULT_PERIOD_PREFS);
    expect(lines.map(l => l.label)).toEqual(['PDH', 'PDL', 'PDM', 'PWH', 'PWL', 'PWM', 'PMH', 'PML', 'PMM']);
    expect(lines.some(l => [112, 104, 115, 95, 125, 85].includes(l.price))).toBe(false);
    expect(anyPeriodOn(DEFAULT_PERIOD_PREFS)).toBe(true);
  });
  it('follows every switch combination, mids included', () => {
    const levels = parsePeriods(markup);
    for (let mask = 0; mask < 16; mask++) {
      const p = prefs({day: !!(mask & 1), week: !!(mask & 2), month: !!(mask & 4), mids: !!(mask & 8)});
      const lines = periodLines(levels, p);
      const shown = (['day', 'week', 'month'] as const).filter(k => p[k]);
      expect(new Set(lines.map(l => l.period))).toEqual(new Set(shown));
      expect(lines).toHaveLength(shown.length * (p.mids ? 3 : 2));
      expect(lines.some(l => l.which === 'M')).toBe(p.mids && shown.length > 0);
      expect(anyPeriodOn(p)).toBe(shown.length > 0);
    }
  });
  it('colours each period blue, orange and purple unless the owner picked their own', () => {
    expect(DEFAULT_COLOURS).toEqual({day: '#3B82F6', week: '#F59E0B', month: '#A855F7'});
    const own = prefs({colours: {day: null, week: '#22C55E', month: null}});
    const lines = periodLines(parsePeriods(markup), own);
    expect(lines.find(l => l.key === 'PDH')!.colour).toBe('#3B82F6');
    expect(lines.find(l => l.key === 'PWL')!.colour).toBe('#22C55E');
    expect(colourOf('month', own)).toBe('#A855F7');
  });
  it('draws mids dashed and taken extremes dimmer, said in words too', () => {
    const lines = periodLines(parsePeriods(markup), DEFAULT_PERIOD_PREFS);
    const by = (key: string) => lines.find(l => l.key === key)!;
    expect(by('PDM').dashed).toBe(true);
    expect(by('PDH').dashed).toBe(false);
    expect(by('PDH').taken).toBe(true);
    expect(by('PDL').taken).toBe(false);
    expect(by('PWL').taken).toBe(true);
    expect(periodLineText(by('PDH'), '110.00')).toBe('PDH 110.00 · taken');
    expect(periodLineText(by('PDL'), '100.00')).toBe('PDL 100.00');
    expect(periodLineTitle(by('PDH'), '110.00')).toBe('Previous day high 110.00, traded beyond since');
    expect(periodLineTitle(by('PDM'), '105.00')).toBe('Previous day middle 105.00');
    const bare = periodLines(parsePeriods(markup), prefs({labels: 'none'}));
    expect(periodLineText(bare[1]!, '100.00')).toBe('100.00');
  });
  it('keeps the choices in storage, ignores anything malformed and falls back to the defaults', () => {
    const store = new Map<string, string>();
    const storage = {getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v)};
    expect(loadPeriodPrefs(storage)).toEqual(DEFAULT_PERIOD_PREFS);
    const mine = prefs({day: false, mids: false, labels: 'words', colours: {day: '#EF4444', week: null, month: null}, names: {day: '', week: 'Last week', month: ''}});
    savePeriodPrefs(mine, storage);
    expect(loadPeriodPrefs(storage)).toEqual(mine);
    store.set('gd.chart.period-levels.v2', '{"month":false,"day":"yes","labels":"huge","colours":{"day":"red","week":"#14b8a6"},"names":{"day":7}}');
    expect(loadPeriodPrefs(storage)).toEqual(prefs({month: false, colours: {day: null, week: '#14B8A6', month: null}}));
    store.set('gd.chart.period-levels.v2', 'not json');
    expect(loadPeriodPrefs(storage)).toEqual(DEFAULT_PERIOD_PREFS);
    expect(loadPeriodPrefs(null)).toEqual(DEFAULT_PERIOD_PREFS);
    // the defaults are never shared, so editing one copy leaves them alone
    const a = loadPeriodPrefs(null); a.colours.day = '#000000';
    expect(DEFAULT_PERIOD_PREFS.colours.day).toBeNull();
  });
});
