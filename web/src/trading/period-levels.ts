// Day, week and month levels on the web chart: what the markup returns
// (gd-core markup/periods.rs), which of them the chart settings show, and
// how each line is drawn. Always the PREVIOUS day, week and month: a running
// period is never drawn. Matches the native app (chart/PeriodLevels.kt):
// blue day, orange week, purple month by default, own colours and names,
// short (PDH), word or no labels. Pure, so it can be tested without a chart.
import type {Json} from '../api/trading';

export type Period = 'day' | 'week' | 'month';
export type Which = 'H' | 'L' | 'M';
export type LabelStyle = 'short' | 'words' | 'none';
export interface PeriodLevel {
  period: Period; current: boolean; start: number; end: number;
  high: number; low: number; mid: number; high_taken: boolean; low_taken: boolean;
}
export interface PeriodPrefs {
  day: boolean; week: boolean; month: boolean;
  /** The middle (50%) of each range, drawn dashed. */
  mids: boolean;
  labels: LabelStyle;
  /** Own colours (#rrggbb); null is the default. */
  colours: Record<Period, string | null>;
  /** Own names, e.g. "Yesterday"; blank uses the label style's name. */
  names: Record<Period, string>;
}
export interface PeriodLine {
  key: string; label: string; price: number; period: Period; which: Which;
  /** The middle of the range: drawn dashed. */
  dashed: boolean;
  /** Price has traded beyond this high or low since: drawn dimmer, and said in words. */
  taken: boolean;
  colour: string;
}

export const PERIODS: readonly Period[] = ['day', 'week', 'month'];
export const PERIOD_WORD: Record<Period, string> = {day: 'Day', week: 'Week', month: 'Month'};
export const DEFAULT_COLOURS: Record<Period, string> = {day: '#3B82F6', week: '#F59E0B', month: '#A855F7'};
export const SWATCHES: readonly (readonly [string, string])[] = [
  ['#3B82F6', 'Blue'], ['#F59E0B', 'Orange'], ['#A855F7', 'Purple'], ['#22C55E', 'Green'],
  ['#EF4444', 'Red'], ['#14B8A6', 'Teal'], ['#EC4899', 'Pink'], ['#94A3B8', 'Grey'],
];
export const LABEL_STYLES: readonly (readonly [LabelStyle, string])[] = [['short', 'Short: PDH'], ['words', 'Words: Prev day high'], ['none', 'None']];
export const DEFAULT_PERIOD_PREFS: PeriodPrefs = {
  day: true, week: true, month: true, mids: true, labels: 'short',
  colours: {day: null, week: null, month: null}, names: {day: '', week: '', month: ''},
};
const LETTER: Record<Period, string> = {day: 'D', week: 'W', month: 'M'};
const NAME_MAX = 24;

function finite(value: Json | undefined): value is number { return typeof value === 'number' && Number.isFinite(value); }
function isColour(value: unknown): value is string { return typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value); }

/** The `periods` of a markup result; anything malformed is left out. */
export function parsePeriods(markup: {[key: string]: Json} | null | undefined): PeriodLevel[] {
  const raw = markup?.periods;
  if (!Array.isArray(raw)) return [];
  return raw.flatMap(item => {
    if (typeof item !== 'object' || item === null || Array.isArray(item)) return [];
    const {period, current, start, end, high, low, mid, high_taken, low_taken} = item;
    if (typeof period !== 'string' || !PERIODS.includes(period as Period)) return [];
    if (!finite(high) || !finite(low) || !finite(mid) || low > high) return [];
    return [{period: period as Period, current: current === true, start: finite(start) ? start : 0, end: finite(end) ? end : 0,
      high, low, mid, high_taken: high_taken === true, low_taken: low_taken === true}];
  });
}

/** The line's name: "PDH", "Prev week low", the owner's own "Yesterday 50%", or nothing. */
export function periodLabel(period: Period, which: Which, prefs: PeriodPrefs = DEFAULT_PERIOD_PREFS): string {
  const own = prefs.names[period]?.trim() ?? '';
  const part = which === 'H' ? 'high' : which === 'L' ? 'low' : '50%';
  if (prefs.labels === 'none') return '';
  if (own) return `${own} ${part}`;
  if (prefs.labels === 'words') return `Prev ${period} ${part}`;
  return `P${LETTER[period]}${which}`;
}

/** The colour for a period: the owner's own, else the default. */
export function colourOf(period: Period, prefs: PeriodPrefs = DEFAULT_PERIOD_PREFS): string {
  return prefs.colours[period] ?? DEFAULT_COLOURS[period];
}

/** True when any level switch is on, so the chart must ask for the levels even with the other analysis off. */
export function anyPeriodOn(prefs: PeriodPrefs): boolean { return prefs.day || prefs.week || prefs.month; }

/** The lines to draw: high, low, then middle of each shown previous period. A running period is never drawn. */
export function periodLines(levels: readonly PeriodLevel[], prefs: PeriodPrefs): PeriodLine[] {
  return levels
    .filter(level => !level.current && prefs[level.period])
    .flatMap(level => ([['H', level.high], ['L', level.low], ['M', level.mid]] as const)
      .filter(([which]) => which !== 'M' || prefs.mids)
      .map(([which, price]) => ({
        key: `P${LETTER[level.period]}${which}`, label: periodLabel(level.period, which, prefs), price, period: level.period, which,
        dashed: which === 'M', taken: which === 'H' ? level.high_taken : which === 'L' ? level.low_taken : false,
        colour: colourOf(level.period, prefs),
      })));
}

/** What the line's right-edge tag reads: its name and price, or the price alone with labels off. */
export function periodLineText(line: PeriodLine, price: string): string {
  return `${line.label ? `${line.label} ` : ''}${price}${line.taken ? ' · taken' : ''}`;
}

/** The line in words, for its tooltip and screen readers: "Previous day high 110.00, traded beyond since". */
export function periodLineTitle(line: PeriodLine, price: string): string {
  const which = line.which === 'H' ? 'high' : line.which === 'L' ? 'low' : 'middle';
  return `Previous ${line.period} ${which} ${price}${line.taken ? ', traded beyond since' : ''}`;
}

const STORAGE_KEY = 'gd.chart.period-levels.v2';
function safeStorage(): Storage | null {
  try { return typeof window === 'undefined' ? null : window.localStorage; } catch { return null; }
}
function fresh(): PeriodPrefs {
  return {...DEFAULT_PERIOD_PREFS, colours: {...DEFAULT_PERIOD_PREFS.colours}, names: {...DEFAULT_PERIOD_PREFS.names}};
}
/** The saved choices, or the defaults (all three periods, mids, short labels, default colours). */
export function loadPeriodPrefs(storage: Pick<Storage, 'getItem'> | null = safeStorage()): PeriodPrefs {
  const out = fresh();
  try {
    const raw: unknown = JSON.parse(storage?.getItem(STORAGE_KEY) ?? 'null');
    if (typeof raw !== 'object' || raw === null) return out;
    const saved = raw as Record<string, unknown>;
    for (const key of ['day', 'week', 'month', 'mids'] as const) if (typeof saved[key] === 'boolean') out[key] = saved[key] as boolean;
    if (LABEL_STYLES.some(([style]) => style === saved.labels)) out.labels = saved.labels as LabelStyle;
    const colours = saved.colours as Record<string, unknown> | undefined;
    const names = saved.names as Record<string, unknown> | undefined;
    for (const p of PERIODS) {
      if (colours && isColour(colours[p])) out.colours[p] = (colours[p] as string).toUpperCase();
      if (names && typeof names[p] === 'string') out.names[p] = (names[p] as string).slice(0, NAME_MAX);
    }
    return out;
  } catch { return fresh(); }
}
export function savePeriodPrefs(prefs: PeriodPrefs, storage: Pick<Storage, 'setItem'> | null = safeStorage()): void {
  try { storage?.setItem(STORAGE_KEY, JSON.stringify(prefs)); } catch { /* storage off: the choices last for this visit */ }
}
/** The defaults again (Reset). */
export function defaultPeriodPrefs(): PeriodPrefs { return fresh(); }
export {NAME_MAX as PERIOD_NAME_MAX};
