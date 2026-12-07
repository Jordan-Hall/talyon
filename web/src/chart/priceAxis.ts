// The price axis rule, shared by every web chart so it reads the same as the
// Android chart. A line-for-line port of niceStep / priceAxisTicks / decimalsFor
// in android/shared/.../chart/ChartState.kt and of the label count in
// ChartCanvas.drawGrid. priceAxis.test.ts pins the same inputs and outputs as
// the Android unit tests: change the two together or not at all.

/** One tick on the axis: the price it sits at and the text to draw. */
export interface AxisTick {
  value: number;
  text: string;
}

/** A label every line and a half of text, as Android (and MT5) space them. */
export const AXIS_LINE_HEIGHT = 1.5;

const MIN_LABELS = 3;
const MAX_LABELS = 24;

/**
 * A round price step that divides `range` into roughly `targetLines` gaps.
 *
 * The step is rounded *up*, so the axis never asks for more lines than fit, on
 * a fine ladder (1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10) rather than 1/2/5.
 * Callers pass the whole range, not one already divided.
 */
export function niceStep(range: number, targetLines = 6): number {
  if (!(range > 0)) return 1;
  const raw = range / Math.max(1, targetLines);
  const mag = Math.pow(10, Math.floor(Math.log10(raw)));
  const norm = raw / mag;
  const nice =
    norm <= 1.0 ? 1.0
    : norm <= 1.5 ? 1.5
    : norm <= 2.0 ? 2.0
    : norm <= 2.5 ? 2.5
    : norm <= 3.0 ? 3.0
    : norm <= 4.0 ? 4.0
    : norm <= 5.0 ? 5.0
    : norm <= 6.0 ? 6.0
    : norm <= 8.0 ? 8.0
    : 10.0;
  return nice * mag;
}

/**
 * Decimals a step needs: a 0.01 step wants 2, a 50 step wants 0, and a 1.5
 * step wants 1, or every other label rounds onto its neighbour.
 */
export function decimalsFor(step: number): number {
  let decimals = 0;
  let v = step;
  while (decimals < 6 && Math.abs(v - Math.round(v)) > 1e-9) {
    v *= 10;
    decimals++;
  }
  return decimals;
}

/**
 * The price labels for a [min, max] window, at most `maxLabels` of them (one
 * more when the grid lands exactly on both ends).
 *
 * `digits` is the instrument's own precision, a floor on the decimals so a
 * whole-number step never renders 4293.19 as "4293".
 */
export function priceAxisTicks(min: number, max: number, maxLabels: number, digits = 0): AxisTick[] {
  if (!Number.isFinite(min) || !Number.isFinite(max) || !(max > min) || !(maxLabels >= 1)) return [];
  const step = niceStep(max - min, maxLabels);
  const decimals = Math.max(digits, decimalsFor(step));
  const out: AxisTick[] = [];
  let p = Math.ceil(min / step) * step;
  let guard = 0;
  const cap = maxLabels * 3;
  // A hair of tolerance for a tick that lands on `max` but for float error.
  const top = max + step * 1e-6;
  while (p <= top && guard < cap) {
    // Snap p to the step grid so 3 * 0.1 prints 0.3, not 0.30000000000000004.
    const v = Math.round(p / step) * step;
    out.push({ value: v, text: v.toFixed(decimals) });
    p += step;
    guard++;
  }
  return out;
}

/** How many labels a plot of this height has room for: Android's 3 to 24. */
export function wantedLabels(plotHeightPx: number, lineHeightPx: number): number {
  const fit = lineHeightPx > 0 ? Math.trunc(plotHeightPx / lineHeightPx) : 0;
  return Math.min(MAX_LABELS, Math.max(MIN_LABELS, Number.isFinite(fit) ? fit : 0));
}

export interface PriceAxis {
  /** Round-step prices inside the window, lowest first. */
  ticks: AxisTick[];
  /** The step between ticks; 0 when the window is empty. */
  step: number;
  /** Decimals the tick labels are printed with: never fewer than `digits`. */
  decimals: number;
}

/**
 * The whole axis for a chart: tick prices on round steps and the decimals to
 * print, from the visible price window, the plot height, the height of one
 * line of axis text (font size x AXIS_LINE_HEIGHT) and the symbol's digits.
 */
export function priceAxis(input: {
  min: number;
  max: number;
  plotHeightPx: number;
  lineHeightPx: number;
  digits: number;
}): PriceAxis {
  const { min, max, digits } = input;
  const wanted = wantedLabels(input.plotHeightPx, input.lineHeightPx);
  const ticks = priceAxisTicks(min, max, wanted, digits);
  if (ticks.length === 0) return { ticks, step: 0, decimals: digits };
  const step = niceStep(max - min, wanted);
  return { ticks, step, decimals: Math.max(digits, decimalsFor(step)) };
}

/** A price tag, printed with exactly the symbol's digits as Android does. */
export function formatPrice(value: number, digits: number): string {
  if (!Number.isFinite(value)) return "—";
  return value.toFixed(Math.max(0, Math.min(12, Math.trunc(digits))));
}

/**
 * The digits to print when the broker's symbol spec is NOT available: the
 * public demo feed, a secondary pane or a training chart, none of which carry
 * a spec. Anything that has the spec must pass its `digits` and never call
 * this.
 *
 * It reads the decimals the feed's own prices arrive with (the most any of
 * them needs, at most 5), which is the feed's tick size in all but name. Only
 * when no price can be read that way (none yet, or computed prices full of
 * float dust) does it guess from the size of the price.
 */
export function fallbackDigits(prices: readonly number[]): number {
  let seen = -1;
  let sample = Number.NaN;
  for (const p of prices) {
    if (!Number.isFinite(p)) continue;
    sample = p;
    for (let d = 0; d <= 8; d++) {
      if (Number(p.toFixed(d)) === p) {
        if (d > seen) seen = d;
        break;
      }
    }
  }
  if (seen >= 0) return Math.min(seen, 5);
  if (!Number.isFinite(sample)) return 2;
  const size = Math.abs(sample);
  return size >= 1000 ? 2 : size >= 10 ? 3 : 5;
}
