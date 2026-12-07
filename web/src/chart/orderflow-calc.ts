// Pure chart studies: the TPO market profile and the price ladder rows.

import type { Bar } from "../api/types";

export interface TpoLevel {
  price: number;
  tpoCount: number;
  letters: string;
}

export interface TpoProfile {
  poc: number;
  vah: number;
  val: number;
  ibHigh: number;
  ibLow: number;
  maxTpo: number;
  levels: TpoLevel[];
}

export interface LadderRow {
  price: number;
  /** The row nearest the current bid or ask. */
  bid: boolean;
  ask: boolean;
}

/** Choose a clean price step for footprint/TPO buckets based on instrument price range. */
export function chooseClusterStep(bars: Bar[], bucketsPerBar = 6): number {
  if (bars.length === 0) return 0.5;
  const recent = bars.slice(-40);
  const avgRange = recent.reduce((sum, b) => sum + Math.max(0, b.high - b.low), 0) / recent.length;
  const raw = Math.max(1e-5, avgRange / Math.max(3, bucketsPerBar));
  const mag = 10 ** Math.floor(Math.log10(raw));
  const norm = raw / mag;
  const nice = norm <= 1.2 ? 1 : norm <= 2.5 ? 2 : norm <= 6 ? 5 : 10;
  return Number((nice * mag).toPrecision(6));
}

/** Build a TPO Market Profile (POC, 70% Value Area VAH/VAL, Initial Balance IBH/IBL). */
export function buildTpoProfile(bars: Bar[], step?: number): TpoProfile | null {
  if (bars.length === 0) return null;
  const tick = step && step > 0 ? step : chooseClusterStep(bars, 4);
  const map = new Map<number, string[]>();
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

  const slice = bars.slice(-48);
  slice.forEach((b, idx) => {
    const ch = alphabet[idx % alphabet.length] ?? "A";
    const lo = Math.floor(b.low / tick);
    const hi = Math.max(lo, Math.ceil(b.high / tick));
    const cappedHi = Math.min(hi, lo + 40);
    for (let k = lo; k <= cappedHi; k++) {
      const arr = map.get(k) ?? [];
      arr.push(ch);
      map.set(k, arr);
    }
  });

  const sortedKeys = [...map.keys()].sort((a, b) => a - b);
  if (sortedKeys.length === 0) return null;

  const levels: TpoLevel[] = sortedKeys.map((k) => {
    const letters = map.get(k) ?? [];
    return { price: Number((k * tick).toFixed(6)), tpoCount: letters.length, letters: letters.join("") };
  });

  let pocIdx = 0;
  let totalTpos = 0;
  for (let i = 0; i < levels.length; i++) {
    totalTpos += levels[i]!.tpoCount;
    if (levels[i]!.tpoCount > levels[pocIdx]!.tpoCount) pocIdx = i;
  }

  // Expand symmetrically from POC until 70% of TPOs are covered (standard Value Area)
  const target = totalTpos * 0.7;
  let covered = levels[pocIdx]!.tpoCount;
  let loIdx = pocIdx;
  let hiIdx = pocIdx;
  while (covered < target && (loIdx > 0 || hiIdx < levels.length - 1)) {
    const below = loIdx > 0 ? levels[loIdx - 1]!.tpoCount : -1;
    const above = hiIdx < levels.length - 1 ? levels[hiIdx + 1]!.tpoCount : -1;
    if (above >= below && hiIdx < levels.length - 1) {
      hiIdx++;
      covered += levels[hiIdx]!.tpoCount;
    } else if (loIdx > 0) {
      loIdx--;
      covered += levels[loIdx]!.tpoCount;
    } else {
      break;
    }
  }

  const ibBars = slice.slice(0, Math.min(2, slice.length));
  const ibHigh = Math.max(...ibBars.map((b) => b.high));
  const ibLow = Math.min(...ibBars.map((b) => b.low));

  return {
    poc: levels[pocIdx]!.price,
    vah: levels[hiIdx]!.price,
    val: levels[loIdx]!.price,
    ibHigh,
    ibLow,
    maxTpo: levels[pocIdx]!.tpoCount,
    levels,
  };
}

/** Price rows around the current bid and ask, highest first. */
export function buildPriceLadder(bid: number, ask: number, step: number, halfLevels = 10): LadderRow[] {
  if (!(bid > 0) || !(ask >= bid) || !(step > 0)) return [];
  const centre = Math.round((bid + ask) / 2 / step);
  const rows: LadderRow[] = [];
  for (let offset = halfLevels; offset >= -halfLevels; offset--) {
    rows.push({ price: Number(((centre + offset) * step).toFixed(6)), bid: false, ask: false });
  }
  const nearest = (price: number) =>
    rows.reduce((best, r) => (Math.abs(r.price - price) < Math.abs(best.price - price) ? r : best));
  nearest(bid).bid = true;
  nearest(ask).ask = true;
  return rows;
}
