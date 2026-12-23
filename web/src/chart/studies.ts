// The engine's own studies, worked out here by the same Rust as every app.
import { useEffect, useMemo, useRef, useState } from "react";

import { loadExecutionPolicy } from "../wasm/policy";
import type { CandleBar } from "./chart-math";
import { specWith, type StudySettings } from "./studySettings";

export interface StudyInfo {
  key: string;
  name: string;
  about: string;
  group: string;
  pane: "price" | "sub";
  volume: boolean;
  listed: boolean;
  /** Its kind and its usual settings. */
  spec?: Record<string, unknown>;
}

export interface StudyBox { name: string; start_time: number; end_time: number; high: number; low: number }

export interface DrawnStudy {
  key: string;
  name: string;
  pane: "price" | "sub";
  lines: { name: string; values: (number | null)[] }[];
  boxes: StudyBox[];
  flags: (boolean | null)[];
  roles: string[];
  levels: number[];
  range?: [number, number];
  volume: boolean;
}

export interface StudyEngine {
  catalogue: StudyInfo[];
  draw: (bars: readonly CandleBar[], keys: readonly string[], settings?: StudySettings) => { drawn: DrawnStudy[]; failed: string[] };
}

/** Drawn by this chart already, under its own buttons. */
export const OWN_STUDIES = ["supertrend", "atr"];

let engine: StudyEngine | null = null;

/** Null until something has loaded it. */
export const loadedStudies = (): StudyEngine | null => engine;

/** For tests, which have no browser to fetch the module with. */
export function setStudyEngineForTest(e: StudyEngine | null) {
  engine = e;
}

export async function loadStudies(input?: BufferSource): Promise<StudyEngine> {
  if (engine) return engine;
  const module = await loadExecutionPolicy(input);
  const { studies } = JSON.parse(module.study_catalogue()) as { studies: StudyInfo[] };
  engine = {
    catalogue: studies,
    draw(bars, keys, settings = {}) {
      const answer = JSON.parse(
        module.chart_studies(
          JSON.stringify({
            bars: bars.map((b) => ({ time: Math.trunc(b.time), open: b.open, high: b.high, low: b.low, close: b.close, volume: b.volume ?? 0 })),
            specs: keys.map((key) => {
              const spec = settings[key] && studies.find((s) => s.key === key)?.spec;
              return spec ? specWith(spec, settings[key]) : { key };
            }),
          }),
        ),
      ) as { studies?: DrawnStudy[]; failed?: { index: number }[] };
      if (!answer.studies) return { drawn: [], failed: [...keys] };
      return {
        drawn: answer.studies.map((s) => ({ ...s, boxes: s.boxes ?? [], flags: s.flags ?? [] })),
        failed: (answer.failed ?? []).flatMap((f) => keys[f.index] ?? []),
      };
    },
  };
  return engine;
}

export function useStudyEngine(wanted: boolean): { engine: StudyEngine | null; unavailable: boolean } {
  const [state, setState] = useState<{ engine: StudyEngine | null; unavailable: boolean }>({ engine, unavailable: false });
  useEffect(() => {
    if (!wanted || state.engine) return;
    let alive = true;
    loadStudies().then(
      (e) => alive && setState({ engine: e, unavailable: false }),
      () => alive && setState({ engine: null, unavailable: true }),
    );
    return () => {
      alive = false;
    };
  }, [wanted, state.engine]);
  return state;
}

/** One history growing at its end: the last candle may have moved, the first has not. */
export function continues(was: readonly CandleBar[], now: readonly CandleBar[]): boolean {
  const [a, b] = [was[0], now[0]];
  const end = was[was.length - 1];
  return Boolean(a && b && end) && a!.time === b!.time && a!.open === b!.open && (was.length === 1 || a!.close === b!.close) && now[was.length - 1]?.time === end!.time;
}

const NO_SETTINGS: StudySettings = {};
const NOTHING: { drawn: DrawnStudy[]; failed: string[] } = { drawn: [], failed: [] };

/**
 * The studies for exactly these candles in a replay, which must never know a
 * later one. Live, at most every half second, and never another market's.
 */
export function useDrawnStudies(e: StudyEngine | null, keys: readonly string[], bars: readonly CandleBar[], tag: string, exact: boolean, settings: StudySettings = NO_SETTINGS) {
  const [held, setHeld] = useState({ tag, bars });
  const usable = held.tag === tag && continues(held.bars, bars);
  const stale = !exact && keys.length > 0 && (!usable || held.bars !== bars);
  const latest = useRef({ tag, bars });
  latest.current = { tag, bars };
  useEffect(() => {
    if (!stale) return;
    if (!usable) {
      setHeld(latest.current);
      return;
    }
    // Prices arriving meanwhile do not put it off.
    const id = window.setTimeout(() => setHeld(latest.current), 500);
    return () => window.clearTimeout(id);
  }, [stale, usable, held, tag]);
  const use = exact ? bars : usable ? held.bars : null;
  const list = keys.join(",");
  return useMemo(() => {
    if (!e || !list || !use || use.length === 0) return NOTHING;
    const asked = list.split(",");
    try {
      return e.draw(use, asked, settings);
    } catch {
      return { drawn: [], failed: asked };
    }
  }, [e, list, use, settings]);
}
