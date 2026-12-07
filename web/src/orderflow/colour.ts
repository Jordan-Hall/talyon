// Colours for the order-flow views. The heatmap uses a colour-blind-safe
// sequential ramp (dark blue → grey-teal → yellow, cividis), never red and
// green. Direction uses the design's up/down tokens and always comes with a
// shape or a word as well (docs/DESIGN.md, "Colour is never the only signal").

/** Cividis stops, 0 to 1. */
const STOPS: readonly [number, number, number, number][] = [
  [0.0, 0x00, 0x20, 0x4d],
  [0.125, 0x00, 0x33, 0x6f],
  [0.25, 0x2b, 0x4a, 0x6c],
  [0.375, 0x4f, 0x5e, 0x6d],
  [0.5, 0x6b, 0x72, 0x73],
  [0.625, 0x88, 0x86, 0x78],
  [0.75, 0xa6, 0x9d, 0x75],
  [0.875, 0xc9, 0xb5, 0x67],
  [1.0, 0xfe, 0xe8, 0x38],
];

export function ramp(v: number): [number, number, number] {
  const x = Math.min(1, Math.max(0, v));
  for (let i = 1; i < STOPS.length; i++) {
    const b = STOPS[i]!;
    if (x <= b[0]) {
      const a = STOPS[i - 1]!;
      const f = (x - a[0]) / (b[0] - a[0]);
      return [Math.round(a[1] + (b[1] - a[1]) * f), Math.round(a[2] + (b[2] - a[2]) * f), Math.round(a[3] + (b[3] - a[3]) * f)];
    }
  }
  const last = STOPS[STOPS.length - 1]!;
  return [last[1], last[2], last[3]];
}

/**
 * 256 colours packed for a Uint32 view of ImageData (bytes R, G, B, A in
 * memory, so little-endian 0xAABBGGRR). Entry 0 is transparent (no size);
 * entries 1–255 run up the ramp with alpha rising so thin size stays faint.
 */
export function buildLut(littleEndian = true): Uint32Array {
  const lut = new Uint32Array(256);
  for (let i = 1; i < 256; i++) {
    const v = (i - 1) / 254;
    const [r, g, b] = ramp(v);
    const a = Math.round(110 + 145 * Math.min(1, v * 1.6));
    lut[i] = littleEndian ? ((a << 24) | (b << 16) | (g << 8) | r) >>> 0 : ((r << 24) | (g << 16) | (b << 8) | a) >>> 0;
  }
  return lut;
}

export const IS_LITTLE_ENDIAN = new Uint8Array(new Uint32Array([1]).buffer)[0] === 1;

/** The heat level of `q` lots: 0 at or below `lo`, 1 at or above `hi`, log between. */
export function heatLevel(q: number, lo: number, hi: number): number {
  if (q <= lo) return 0;
  if (q >= hi) return 1;
  return Math.log(q / lo) / Math.log(hi / lo);
}

/** The LUT entry for `q`: 0 means nothing there. */
export function heatIndex(q: number, lo: number, hi: number): number {
  if (q <= 0) return 0;
  return 1 + Math.round(heatLevel(q, lo, hi) * 254);
}

export interface Scale { lo: number; hi: number }

/**
 * The colour scale for one column. A usable `lo`/`hi` from the frame wins in
 * automatic mode; a fixed scale from settings wins otherwise. A frame without
 * a scale yet (the first seconds after a start, `lo` = `hi` = 0) falls back to
 * a scale from its own sizes.
 */
export function columnScale(frame: { lo: number; hi: number; q: ArrayLike<number> }, fixed: Scale | null): Scale {
  if (fixed && fixed.lo > 0 && fixed.hi > fixed.lo) return fixed;
  if (frame.lo > 0 && frame.hi > frame.lo) return { lo: frame.lo, hi: frame.hi };
  let max = 0;
  for (let i = 0; i < frame.q.length; i++) if (frame.q[i]! > max) max = frame.q[i]!;
  if (max <= 1) return { lo: 0.5, hi: 1 };
  return { lo: Math.max(1, max * 0.02), hi: max * 0.9 };
}

export interface DirectionColours { up: string; down: string; text: string; muted: string; grid: string; bg: string; caution: string }

/** The design's direction tokens (docs/DESIGN.md "Direction, profit and loss"). */
export function directionColours(dark: boolean, colourBlind: boolean): DirectionColours {
  const up = colourBlind ? (dark ? "#4C92F2" : "#1D5FC1") : dark ? "#3FBF7F" : "#087C59";
  const down = colourBlind ? (dark ? "#F0902F" : "#A84B00") : dark ? "#E0524F" : "#B93838";
  return dark
    ? { up, down, text: "#E8ECF1", muted: "#8A97A8", grid: "#22303D", bg: "#0B0F14", caution: colourBlind ? "#F4DC5A" : "#E0A106" }
    : { up, down, text: "#10151B", muted: "#5C6673", grid: "#D5DAE1", bg: "#FAFBFC", caution: colourBlind ? "#F4DC5A" : "#E0A106" };
}

/** `#RRGGBB` with an alpha, for canvas fills. */
export function withAlpha(hex: string, alpha: number): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${Math.min(1, Math.max(0, alpha))})`;
}
