// The time axis, by the same rule as the Android chart: labels on round clock
// times, dated where a day starts, plus the time left in the bar.

const DAY = 86_400;

export const TIME_STEPS: readonly number[] = [
  60, 300, 900, 1800, 3600, 7200, 14_400, 21_600, 43_200,
  DAY, 2 * DAY, 7 * DAY, 14 * DAY, 30 * DAY, 90 * DAY, 180 * DAY, 365 * DAY,
];

export function niceTimeStep(wantedSeconds: number, barSeconds: number): number {
  const floor = Math.max(1, barSeconds);
  const step = TIME_STEPS.find((s) => s >= wantedSeconds && s >= floor);
  return step ?? Math.max(365 * DAY, floor);
}

/** The bar at or before `t`; -1 when `t` is before the first bar. */
function barAtOrBefore(times: readonly number[], t: number): number {
  let lo = 0;
  let hi = times.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (times[mid]! <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

/** When the market is open at or after `t`: the next bar when `t` is in a gap. */
export function openAt(times: readonly number[], barSeconds: number, t: number): number {
  const k = barAtOrBefore(times, t);
  if (k < 0 || k >= times.length - 1 || t < times[k]! + barSeconds) return t;
  return times[k + 1]!;
}

export function timeOfIndex(times: readonly number[], barSeconds: number, i: number): number {
  const n = times.length;
  if (n === 0) return 0;
  if (i < 0) return times[0]! + i * barSeconds;
  if (i >= n - 1) return times[n - 1]! + (i - (n - 1)) * barSeconds;
  const k = Math.floor(i);
  return times[k]! + (times[k + 1]! - times[k]!) * (i - k);
}

export function indexOfTime(times: readonly number[], barSeconds: number, t: number): number {
  const n = times.length;
  if (n === 0) return 0;
  const k = barAtOrBefore(times, t);
  if (k < 0) return (t - times[0]!) / barSeconds;
  if (k >= n - 1) return n - 1 + (t - times[n - 1]!) / barSeconds;
  return k + (t - times[k]!) / (times[k + 1]! - times[k]!);
}

export interface TimeTick {
  time: number;
  startsDay: boolean;
}

export function timeAxisTicks(
  from: number,
  to: number,
  step: number,
  maxLabels: number,
  open: (t: number) => number = (t) => t,
): TimeTick[] {
  if (step <= 0 || to <= from) return [];
  const out: TimeTick[] = [];
  let t = Math.ceil(from / step) * step;
  let prev = t - step;
  for (let guard = 0; t <= to && out.length < maxLabels && guard < 10_000; guard++) {
    // A closed market has no bars: carry on at the first whole step after it.
    const o = open(t);
    if (o > t) {
      t = Math.ceil(o / step) * step;
      continue;
    }
    out.push({ time: t, startsDay: Math.floor(t / DAY) !== Math.floor(prev / DAY) });
    prev = t;
    t += step;
  }
  return out;
}

/** Time left in the bar as M:SS, H:MM:SS or Nd Nh. */
export function barCountdown(open: number, barSeconds: number, now: number): string {
  const s = Math.floor(Math.min(barSeconds, Math.max(0, open + barSeconds - now)));
  const two = (n: number) => String(n).padStart(2, "0");
  if (s >= DAY) return `${Math.floor(s / DAY)}d ${Math.floor((s % DAY) / 3600)}h`;
  if (s >= 3600) return `${Math.floor(s / 3600)}:${two(Math.floor((s % 3600) / 60))}:${two(s % 60)}`;
  return `${Math.floor(s / 60)}:${two(s % 60)}`;
}
