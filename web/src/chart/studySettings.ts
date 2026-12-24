// What each study is set to: its lengths and multiples. The engine's studies
// say what they take in the catalogue; the ones this chart draws itself are
// listed here. Only what differs from the usual setting is kept.

export type StudyValue = number | string | boolean;
export type StudyValues = Record<string, StudyValue>;
export type StudySettings = Record<string, StudyValues>;

/** Drawn by this chart itself, with their usual settings. */
export const OWN_SPECS: Record<string, Record<string, number>> = {
  ema20: { period: 20 },
  ema50: { period: 50 },
  ema200: { period: 200 },
  sma20: { period: 20 },
  bollinger: { period: 20, deviations: 2 },
  supertrend: { period: 10, multiplier: 3 },
  rsi: { period: 14 },
  macd: { fast: 12, slow: 26, signal: 9 },
  atr: { period: 14 },
};

const WORDS: Record<string, string> = {
  period: "Length, in candles", multiplier: "Distance, in ATRs", deviations: "Width, in deviations", step: "Step", max_step: "Largest step",
  fast: "Fast length", slow: "Slow length", signal: "Signal length", tenkan: "Conversion line", kijun: "Base line", senkou_b: "Second cloud line",
  bb_period: "Bollinger length", bb_mult: "Bollinger width", kc_period: "Keltner length", kc_mult: "Keltner width",
  k_period: "Length, in candles", d_period: "Signal length", smooth: "Smoothing", rsi_period: "RSI length", stoch_period: "Stochastic length",
  k_smooth: "Smoothing", d_smooth: "Signal smoothing", width: "Candles each side of a turn", tolerance: "How close counts as equal, in ATRs",
  mode: "How they are worked out", weekly: "Weekly instead of daily",
};
const MODES: Record<string, string[]> = { mode: ["classic", "fibonacci", "camarilla"] };
/** Fractions; every other number counts candles. */
const FRACTIONS = new Set(["multiplier", "deviations", "step", "max_step", "bb_mult", "kc_mult", "tolerance"]);

export interface StudyField { name: string; label: string; kind: "int" | "float" | "bool" | "string"; value: StudyValue; options?: string[] }

const isValue = (v: unknown): v is StudyValue => typeof v === "number" || typeof v === "string" || typeof v === "boolean";
const isName = (k: string) => /^\w+$/.test(k) && k !== "__proto__";

/** `value` if this setting can take it, or null. */
function usable(name: string, usual: StudyValue, value: unknown): StudyValue | null {
  if (typeof value !== typeof usual || !isValue(value)) return null;
  if (typeof value === "string") return MODES[name]?.includes(value) ? value : null;
  if (typeof value === "boolean") return value;
  if (!Number.isFinite(value) || value <= 0) return null;
  if (FRACTIONS.has(name)) return value <= 100 ? value : null;
  return Number.isInteger(value) && value <= 500 ? value : null;
}

/** A spec with the member's own numbers in it; one that cannot be used stays at its usual. */
export function specWith<T extends Record<string, unknown>>(spec: T, own: StudyValues | undefined): T {
  if (!own) return spec;
  const next: Record<string, unknown> = { ...spec };
  for (const [name, usual] of Object.entries(spec)) {
    if (name === "kind" || !isValue(usual) || !Object.hasOwn(own, name)) continue;
    const value = usable(name, usual, own[name]);
    if (value !== null) next[name] = value;
  }
  return next as T;
}

/** What can be set on a study, as it is set now. */
export function fieldsOf(spec: Record<string, unknown>, own: StudyValues | undefined): StudyField[] {
  return Object.entries(specWith(spec, own)).flatMap(([name, value]) => {
    if (name === "kind" || !isValue(value)) return [];
    const kind = typeof value === "boolean" ? "bool" : typeof value === "string" ? "string" : FRACTIONS.has(name) ? "float" : "int";
    return [{ name, label: WORDS[name] ?? name.replace(/_/g, " "), kind, value, ...(MODES[name] ? { options: MODES[name] } : {}) } satisfies StudyField];
  });
}

/** `all` with one study's setting changed. Null when that value cannot be used. */
export function withSetting(all: StudySettings, key: string, spec: Record<string, unknown>, name: string, value: unknown): StudySettings | null {
  const usual = spec[name];
  if (!isValue(usual)) return null;
  const good = usable(name, usual, value);
  if (good === null) return null;
  const { [name]: _, ...rest } = all[key] ?? {};
  const own = good === usual ? rest : { ...rest, [name]: good };
  const { [key]: _was, ...others } = all;
  return Object.keys(own).length > 0 ? { ...others, [key]: own } : others;
}

export function parseStudySettings(raw: unknown): StudySettings {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
  const out: StudySettings = {};
  for (const [key, values] of Object.entries(raw)) {
    if (!isName(key) || !values || typeof values !== "object" || Array.isArray(values)) continue;
    const own = Object.fromEntries(Object.entries(values).filter(([k, v]) => isName(k) && isValue(v))) as StudyValues;
    if (Object.keys(own).length > 0) out[key] = own;
  }
  return out;
}

/** The numbers of one of this chart's own studies. */
export const ownSpec = (all: StudySettings, key: string): Record<string, number> => specWith(OWN_SPECS[key] ?? {}, all[key]);

/** Its name with the length it has now: EMA 34. */
export function ownName(all: StudySettings, key: string): string {
  const s = ownSpec(all, key);
  switch (key) {
    case "ema20": case "ema50": case "ema200": return `EMA ${s.period}`;
    case "sma20": return `SMA ${s.period}`;
    case "bollinger": return `Bollinger ${s.period}, ${s.deviations}`;
    case "supertrend": return `SuperTrend ${s.period}, ${s.multiplier}`;
    case "rsi": return `RSI ${s.period}`;
    case "atr": return `ATR ${s.period}`;
    case "macd": return `MACD ${s.fast}, ${s.slow}, ${s.signal}`;
    default: return key;
  }
}
