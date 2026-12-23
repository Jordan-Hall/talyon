// A non-negotiable while it is being written, and the packs of ready-made ones.
// The engine checks and words every rule; this only builds one it accepts.

export type RuleJson = { [key: string]: unknown };

export interface Kind {
  key: string;
  label: string;
  group: "Risk and size" | "Trades and timing" | "Results and losses" | "Market conditions" | "Stops" | "Holding";
  op: "max" | "min" | "is";
  /** What the number counts; without one the rule simply applies. */
  unit?: string;
  most?: number;
  quick?: number[];
  event?: "stop_change" | "holding";
  window: "trade" | "day" | "week" | "peak" | "now";
  /** Typed as a loss ("3" is down 3%), sent as a result below zero. */
  loss?: true;
  /** Later steps may follow it. */
  chain?: true;
  /** What the engine wants for a rule without a number. */
  flag?: 0;
}

export const KINDS: Kind[] = [
  { key: "risk_pct", label: "Most to risk on one trade", group: "Risk and size", op: "max", unit: "% of the account", most: 20, quick: [0.25, 0.5, 1, 2], window: "trade" },
  { key: "open_risk_pct", label: "Most all open trades risk together", group: "Risk and size", op: "max", unit: "% of the account", most: 100, quick: [1, 2, 3, 5], window: "now" },
  { key: "lots", label: "Largest trade size", group: "Risk and size", op: "max", unit: "lots", most: 100, quick: [0.05, 0.1, 0.5, 1], window: "trade" },
  { key: "reward_risk", label: "Least reward for the risk taken", group: "Risk and size", op: "min", unit: "times the risk", most: 10, quick: [1, 1.5, 2, 3], window: "trade" },
  { key: "open_trades", label: "Most trades open at once", group: "Trades and timing", op: "max", unit: "trades", most: 100, quick: [1, 2, 3, 5], window: "now" },
  { key: "open_trades_symbol", label: "Most trades open on one market", group: "Trades and timing", op: "max", unit: "trades", most: 100, quick: [1, 2, 3], window: "now" },
  { key: "trades_day", label: "Most trades in a day", group: "Trades and timing", op: "max", unit: "trades", most: 100, quick: [3, 5, 8, 10], window: "day" },
  { key: "trades_day_symbol", label: "Most trades in a day on one market", group: "Trades and timing", op: "max", unit: "trades", most: 100, quick: [2, 3, 5], window: "day" },
  { key: "minutes_since_loss", label: "Wait after a losing trade", group: "Trades and timing", op: "min", unit: "minutes", most: 1440, quick: [15, 30, 60, 180], window: "now" },
  { key: "minutes_since_loss_symbol", label: "Wait after a losing trade on that market", group: "Trades and timing", op: "min", unit: "minutes", most: 1440, quick: [15, 30, 60, 180], window: "now" },
  { key: "session_open_wait", label: "Wait after a session opens", group: "Trades and timing", op: "min", unit: "minutes", most: 180, quick: [15, 30, 45, 60], window: "now" },
  { key: "outside_hours", label: "Only trade on the days and hours below", group: "Trades and timing", op: "is", window: "now" },
  { key: "add_to_loser", label: "Never add to a losing trade", group: "Trades and timing", op: "is", window: "trade" },
  { key: "losses_day", label: "After this many losses in a day", group: "Results and losses", op: "max", unit: "losses", most: 100, quick: [2, 3, 4], window: "day", chain: true },
  { key: "loss_streak", label: "After this many losses in a row", group: "Results and losses", op: "max", unit: "losses", most: 100, quick: [2, 3, 4], window: "day", chain: true },
  { key: "win_streak", label: "After this many wins in a row", group: "Results and losses", op: "max", unit: "wins", most: 100, quick: [3, 5], window: "day" },
  { key: "day_pnl_pct", label: "Once the day is down by", group: "Results and losses", op: "min", unit: "% of the account", most: 100, quick: [1, 2, 3, 5], window: "day", loss: true, chain: true },
  { key: "week_pnl_pct", label: "Once the week is down by", group: "Results and losses", op: "min", unit: "% of the account", most: 100, quick: [3, 5, 8, 10], window: "week", loss: true, chain: true },
  { key: "drawdown_pct", label: "Once the account is this far below its peak", group: "Results and losses", op: "max", unit: "% of the account", most: 100, quick: [5, 8, 10], window: "peak", chain: true },
  { key: "spread_pips", label: "No entries when the spread is over", group: "Market conditions", op: "max", unit: "pips", most: 1000, quick: [3, 5, 8], window: "now" },
  { key: "minutes_to_news", label: "No entries near high-impact (red) news", group: "Market conditions", op: "min", unit: "minutes either side", most: 1440, quick: [15, 30, 60], window: "now" },
  { key: "minutes_to_all_news", label: "No entries near any scheduled news", group: "Market conditions", op: "min", unit: "minutes either side", most: 1440, quick: [10, 15, 30], window: "now" },
  { key: "with_trend", label: "Only trade with the trend on a chart", group: "Market conditions", op: "is", unit: "hour chart: 1, 4 or 24", most: 24, quick: [1, 4, 24], window: "now" },
  { key: "has_stop", label: "Every trade must carry a stop", group: "Stops", op: "is", window: "trade", flag: 0 },
  { key: "stop_further", label: "Never move a stop further away", group: "Stops", op: "is", event: "stop_change", window: "trade" },
  { key: "stop_removed", label: "Never remove a stop", group: "Stops", op: "is", event: "stop_change", window: "trade" },
  { key: "holding_overnight", label: "Do not hold trades overnight", group: "Holding", op: "is", event: "holding", window: "now" },
  { key: "holding_weekend", label: "Do not hold trades over the weekend", group: "Holding", op: "is", event: "holding", window: "now" },
];
const BY_KEY = new Map(KINDS.map((k) => [k.key, k]));
export const kindOf = (key: string): Kind => BY_KEY.get(key)!;

export type Does = "refuse" | "stop_for_day" | "pause_minutes" | "close_trades";
export const DOES: Record<Does, string> = { refuse: "Refuse the order", stop_for_day: "Stop for the day", pause_minutes: "Pause", close_trades: "Close trades" };
export type Trigger = "losses" | "down" | "at_once";
export interface Step { on: Trigger; value: string; does: Does; minutes: string; sameDay: boolean }
export type Zone = "london" | "new_york" | "fixed";

export interface Draft {
  kind: string;
  value: string;
  markets: string;
  /** 1 is Monday. */
  days: number[];
  from: string;
  to: string;
  zone: Zone;
  who: "all" | "own" | "auto";
  does: Does;
  minutes: string;
  steps: Step[];
  /** The rule being edited: what the form does not show is kept. */
  base: RuleJson | null;
}
export const MOST_LINKS = 5;

/** What the form may do for this kind: closing trades is for ones being held. */
export const doesFor = (kind: string): Does[] => (kindOf(kind).event === "holding" ? ["close_trades"] : ["refuse", "stop_for_day", "pause_minutes"]);

export function draft(kind: string, more: Partial<Draft> = {}): Draft {
  const night = kind === "holding_overnight" ? { from: "00:00", to: "21:00" } : {};
  return { kind, value: "", markets: "", days: [], from: "", to: "", zone: "london", who: "all", does: doesFor(kind)[0]!, minutes: "30", steps: [], base: null, ...night, ...more };
}
/** The same rule watching something else: what still fits is kept. */
export function withKind(d: Draft, kind: string): Draft {
  const does = doesFor(kind);
  const next = draft(kind, { markets: d.markets, days: d.days, zone: d.zone, who: d.who, minutes: d.minutes, base: d.base, does: does.includes(d.does) ? d.does : does[0]!, steps: kindOf(kind).chain ? d.steps : [] });
  return kind === "holding_overnight" ? next : { ...next, from: d.from, to: d.to };
}

/** What may set off the step after one that does `above`: after stopping for the day only closing is left. */
export const triggersAfter = (above: Does): Trigger[] => (above === "close_trades" ? [] : above === "stop_for_day" ? ["at_once"] : ["losses", "down", "at_once"]);
export const doesAfter = (above: Does, on: Trigger): Does[] => (on === "at_once" || above === "stop_for_day" ? ["close_trades"] : ["pause_minutes", "stop_for_day", "close_trades"]);
export const above = (d: Draft, i: number): Does => (i === 0 ? d.does : d.steps[i - 1]!.does);
export const canAddStep = (d: Draft): boolean => kindOf(d.kind).chain === true && d.steps.length + 1 < MOST_LINKS && triggersAfter(above(d, d.steps.length)).length > 0;
export function nextStep(d: Draft): Step {
  const before = above(d, d.steps.length), on = triggersAfter(before)[0]!, can = doesAfter(before, on);
  return { on, value: "1", does: can.includes("stop_for_day") ? "stop_for_day" : can[0]!, minutes: "30", sameDay: true };
}

const number = (text: string): number | null => { const t = text.trim().replace(",", "."); return /^\d*\.?\d+$/.test(t) ? Number(t) : null; };
const whole = (text: string, most: number) => { const n = number(text); return n !== null && Number.isInteger(n) && n >= 1 && n <= most; };
export function minutesOf(clock: string): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(clock.trim());
  return m && Number(m[1]) < 24 && Number(m[2]) < 60 ? Number(m[1]) * 60 + Number(m[2]) : null;
}
const clockOf = (m: number) => `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
const marketsOf = (text: string) => text.split(/[\s,;]+/).map((s) => s.toUpperCase()).filter(Boolean);

/** What is missing or wrong, in words; null once it can be saved. */
export function problemWith(d: Draft): string | null {
  const k = kindOf(d.kind);
  if (k.unit) {
    const v = number(d.value), least = d.kind === "session_open_wait" ? 1 : 0;
    if (v === null || v <= 0) return "Type a number above 0.";
    if (v < least || v > k.most!) return `Type a number up to ${k.most}.`;
    if (d.kind === "with_trend" && ![1, 4, 24].includes(v)) return "The trend chart must be 1, 4 or 24 hours.";
  }
  if (marketsOf(d.markets).length > 10) return "A rule can name at most 10 markets.";
  const hours = !!(d.from || d.to);
  if (hours) {
    const from = minutesOf(d.from), to = minutesOf(d.to);
    if (from === null || to === null) return "Set both a from and a to time.";
    if (from === to) return "The hours must start and end at different times.";
  }
  if (d.kind === "outside_hours" && !d.days.length && !hours) return "Pick the days or the hours you may trade.";
  if (d.kind === "holding_overnight" && !hours) return "Set the hours trades may be held, such as 00:00 to 21:00.";
  if (d.does === "pause_minutes" && !whole(d.minutes, 1440)) return "A pause is 1 to 1,440 minutes.";
  let deepest = d.kind === "day_pnl_pct" ? number(d.value) : null;
  for (const [i, s] of d.steps.entries()) {
    const n = `Step ${i + 2}: `, before = above(d, i);
    if (!triggersAfter(before).includes(s.on) || !doesAfter(before, s.on).includes(s.does)) return `${n}this cannot come after the step above.`;
    if (s.on === "losses" && !whole(s.value, 10)) return `${n}type how many more losses, from 1 to 10.`;
    if (s.on === "down") {
      const v = number(s.value);
      if (v === null || v <= 0 || v > 100) return `${n}type how far down the day is, in %.`;
      if (deepest !== null && v <= deepest) return `${n}the day must be down more than ${deepest}% for this step to happen.`;
      deepest = v;
    }
    if (s.does === "pause_minutes" && !whole(s.minutes, 1440)) return `${n}a pause is 1 to 1,440 minutes.`;
  }
  return null;
}

const action = (does: Does, minutes: string) => (does === "pause_minutes" ? { pause_minutes: Number(minutes) } : does);
/** The rule as the engine takes it. Only for a draft with no problem. */
export function ruleFrom(d: Draft): RuleJson {
  const k = kindOf(d.kind), typed = k.unit ? number(d.value)! : (k.flag ?? 1);
  const oldLimit = d.base?.limit as RuleJson | undefined, oldHours = (d.base?.when as RuleJson | undefined)?.hours as RuleJson | undefined;
  const { then: _, ...kept } = d.base ?? {};
  return {
    ...kept,
    when: {
      event: k.event ?? "entry", who: d.who, symbols: marketsOf(d.markets), days: [...d.days].sort((a, b) => a - b),
      ...(d.from ? { hours: { from_min: minutesOf(d.from), to_min: minutesOf(d.to), zone: d.zone, utc_offset_min: d.zone === "fixed" ? Number(oldHours?.utc_offset_min ?? 0) : d.zone === "london" ? 0 : -300 } } : {}),
    },
    limit: { metric: k.key, op: k.op, value: k.loss ? -typed : typed, window: oldLimit?.metric === k.key ? (oldLimit.window ?? k.window) : k.window },
    action: action(d.does, d.minutes),
    ...(d.steps.length ? { then: d.steps.map((s) => ({
      ...(s.on === "losses" ? { after: { metric: "losses_day", op: "max", value: Number(s.value), window: "day" } }
        : s.on === "down" ? { after: { metric: "day_pnl_pct", op: "min", value: -number(s.value)!, window: "day" } } : {}),
      same_day: s.on === "losses" && s.sameDay,
      action: action(s.does, s.minutes),
    })) } : {}),
  };
}

const obj = (v: unknown): RuleJson => (v && typeof v === "object" && !Array.isArray(v) ? (v as RuleJson) : {});
function doesOf(v: unknown): { does: Does; minutes: string } | null {
  const pause = obj(v).pause_minutes;
  if (typeof pause === "number") return { does: "pause_minutes", minutes: String(pause) };
  return typeof v === "string" && v in DOES && v !== "pause_minutes" ? { does: v as Does, minutes: "30" } : null;
}
/** The form for a saved rule; null for one it could not show in full, so nothing is lost by saving. */
export function draftFrom(rule: RuleJson): Draft | null {
  const limit = obj(rule.limit), when = obj(rule.when), k = BY_KEY.get(String(limit.metric)), does = doesOf(rule.action);
  if (!k || !does || typeof limit.value !== "number") return null;
  const steps: Step[] = [];
  for (const raw of Array.isArray(rule.then) ? rule.then : []) {
    const s = obj(raw), after = obj(s.after), what = doesOf(s.action);
    const on: Trigger | null = !s.after ? "at_once" : after.metric === "losses_day" ? "losses" : after.metric === "day_pnl_pct" ? "down" : null;
    if (!what || !on) return null;
    steps.push({ on, value: on === "at_once" ? "" : String(Math.abs(Number(after.value))), ...what, sameDay: s.same_day === true });
  }
  const hours = when.hours ? obj(when.hours) : null;
  // Hours on a clock the form cannot name would be changed by saving it.
  if (hours && !["london", "new_york", "fixed", undefined].includes(hours.zone as string | undefined)) return null;
  const list = (v: unknown) => (Array.isArray(v) ? v : []);
  return {
    kind: k.key, value: k.unit ? String(Math.abs(limit.value)) : "", markets: list(when.symbols).join(", "), days: list(when.days).map(Number),
    from: hours ? clockOf(Number(hours.from_min)) : "", to: hours ? clockOf(Number(hours.to_min)) : "", zone: hours ? ((hours.zone as Zone | undefined) ?? "fixed") : "london",
    who: when.who === "own" || when.who === "auto" ? when.who : "all", ...does, steps, base: rule,
  };
}

/** The same promise, whatever its number and age: adding it again would only show it twice. */
export function sameRule(a: RuleJson, b: RuleJson): boolean {
  const plain = (r: RuleJson) => { const d = draftFrom(r); return d && JSON.stringify(ruleFrom({ ...d, base: null })); };
  const x = plain(a);
  return x !== null && x === plain(b);
}

// ---- in words, while it is written -------------------------------------------

const DAY = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
export const DAYS = DAY;
const ZONES: Record<Zone, string> = { london: "London", new_york: "New York", fixed: "UTC" };
const doing = (does: Does, minutes: string) =>
  does === "refuse" ? "the order is refused" : does === "stop_for_day" ? "no more trading today" : does === "close_trades" ? "trades are closed" : `pause for ${minutes || "…"} minutes`;
const stepWords = (s: Step) => `${s.on === "at_once" ? "Straight after" : s.on === "down" ? `The day is down by ${s.value || "…"}%` : `${s.value || "…"} more ${s.value === "1" ? "loss" : "losses"}${s.sameDay ? " today" : ""}`}: ${doing(s.does, s.minutes)}`;
/** One line for the rule and one for each later step. The engine's own words replace these once it is saved. */
export function words(d: Draft): string[] {
  const k = kindOf(d.kind), extra: string[] = [];
  if (d.from && d.to) extra.push(`${d.from} to ${d.to} ${ZONES[d.zone]}`);
  if (d.days.length) extra.push([...d.days].sort((a, b) => a - b).map((n) => DAY[n - 1]).join(", "));
  const value = d.value.trim() || "…";
  const main = d.kind === "with_trend" ? `Only trade with the ${value === "24" ? "daily" : `${value}-hour`} trend`
    : d.kind === "outside_hours" ? "Only trade on set days and hours"
    : k.unit ? `${k.label}: ${value}${k.unit.startsWith("%") ? "" : " "}${k.unit}` : k.label;
  return [
    `${main}${extra.length ? ` (${extra.join("; ")})` : ""}${d.markets.trim() ? ` on ${marketsOf(d.markets).join(", ")}` : ""}${d.who === "own" ? ", your own trades only" : d.who === "auto" ? ", automatic trades only" : ""}: ${doing(d.does, d.minutes)}`,
    ...d.steps.map(stepWords),
  ];
}

export interface Pack { name: string; about: string; rules: Draft[] }
const weekdays = [1, 2, 3, 4, 5];
export const PACKS: Pack[] = [
  { name: "Red-folder news shield", about: "No entries for 30 minutes either side of high-impact news.", rules: [draft("minutes_to_news", { value: "30" })] },
  { name: "All-news shield", about: "No entries for 15 minutes either side of any scheduled news.", rules: [draft("minutes_to_all_news", { value: "15" })] },
  { name: "Skip session-open noise", about: "Wait 15 minutes after each session opens, and trade only in London and New York hours.", rules: [
    draft("session_open_wait", { value: "15" }), draft("outside_hours", { days: weekdays, from: "08:00", to: "17:00" })] },
  { name: "3-step loss chain", about: "2 losses in a row pauses you for an hour. One more stops the day and closes what is open.", rules: [
    draft("loss_streak", { value: "2", does: "pause_minutes", minutes: "60", steps: [
      { on: "losses", value: "1", does: "stop_for_day", minutes: "30", sameDay: true }, { on: "at_once", value: "", does: "close_trades", minutes: "30", sameDay: false }] })] },
  { name: "Daily drawdown ladder", about: "Down 2% pauses you for an hour. Down 3% stops the day.", rules: [
    draft("day_pnl_pct", { value: "2", does: "pause_minutes", minutes: "60", steps: [{ on: "down", value: "3", does: "stop_for_day", minutes: "30", sameDay: false }] })] },
  { name: "Core capital protection", about: "Every trade carries a stop, stops never widen, never add to a loser, 1% at most on a trade.", rules: [
    draft("has_stop"), draft("stop_further"), draft("add_to_loser"), draft("risk_pct", { value: "1" })] },
  { name: "No overnight or weekend risk", about: "Trades are closed by 21:00 London, and before the weekend.", rules: [
    draft("holding_overnight"), draft("holding_weekend", { from: "00:00", to: "20:30" })] },
];
