// A chart in a browser window of its own. The address carries what the window
// shows (/chart?symbol=XAUUSD&tf=M15&popout=1), so each window is independent
// and survives a reload. Where the browser blocks pop-ups the page falls back
// to the in-window layouts.

import { navigationHref } from "../app/navigation-path";
import { isTimeframe, type Timeframe } from "./bars";

export interface PopoutChart {
  symbol: string;
  timeframe: Timeframe;
  /** The broker's digits for the symbol, when the opening page knew them. */
  digits?: number;
}

export interface PopoutParams {
  popout: boolean;
  symbol?: string;
  timeframe?: Timeframe;
  digits?: number;
}

export interface PopoutBounds {
  width: number;
  height: number;
  left: number;
  top: number;
}

export const DEFAULT_POPOUT_BOUNDS: PopoutBounds = { width: 980, height: 640, left: 80, top: 80 };

const SYMBOL = /^[A-Z0-9][A-Z0-9._#-]{1,19}$/i;

export function buildPopoutUrl(chart: PopoutChart): string {
  const q = new URLSearchParams();
  q.set("symbol", chart.symbol);
  q.set("tf", chart.timeframe);
  if (chart.digits !== undefined) q.set("digits", String(chart.digits));
  q.set("popout", "1");
  return `/chart?${q.toString()}`;
}

/** Reads a page address's query. Anything not understood is left out, never guessed. */
export function parsePopoutParams(search: string): PopoutParams {
  let q: URLSearchParams;
  try {
    q = new URLSearchParams(search);
  } catch {
    return { popout: false };
  }
  const out: PopoutParams = { popout: q.get("popout") === "1" };
  if (!out.popout) return out;
  const symbol = cleanSymbol(q.get("symbol"));
  if (symbol) out.symbol = symbol;
  const tf = (q.get("tf") ?? "").trim().toUpperCase();
  if (isTimeframe(tf)) out.timeframe = tf;
  const digits = q.get("digits");
  if (digits !== null && /^[0-8]$/.test(digits)) out.digits = Number(digits);
  return out;
}

/** A remembered window size and place, or null when it is not one worth reusing. */
export function cleanPopoutBounds(v: unknown): PopoutBounds | null {
  if (!v || typeof v !== "object") return null;
  const o = v as Record<string, unknown>;
  const nums = [o.width, o.height, o.left, o.top];
  if (!nums.every((n): n is number => typeof n === "number" && Number.isFinite(n))) return null;
  const [width, height, left, top] = nums.map((n) => Math.round(n)) as [number, number, number, number];
  if (width < 320 || height < 240 || width > 10_000 || height > 10_000) return null;
  return { width, height, left, top };
}

/** The window.open features: a pop-up, where it was last left or stepped from the default. */
export function popoutFeatures(saved: PopoutBounds | null, slot: number): string {
  const step = Math.max(0, slot) * 32;
  const b = saved ?? {
    ...DEFAULT_POPOUT_BOUNDS,
    left: DEFAULT_POPOUT_BOUNDS.left + step,
    top: DEFAULT_POPOUT_BOUNDS.top + step,
  };
  return `popup=yes,width=${b.width},height=${b.height},left=${b.left},top=${b.top}`;
}

export function popoutWindowName(slot: number): string {
  return `gd-chart-popout-${slot}`;
}

/**
 * Whether window.open gave a usable window. A blocker returns nothing, and
 * some hand back a window they have already shut.
 */
export function popoutOutcome(handle: { closed: boolean } | null | undefined): "opened" | "blocked" {
  return handle && !handle.closed ? "opened" : "blocked";
}

const BOUNDS_KEY = "gd.chart.popout.bounds.";

export function readPopoutBounds(windowName: string): PopoutBounds | null {
  try {
    const raw = window.localStorage.getItem(BOUNDS_KEY + windowName);
    return raw ? cleanPopoutBounds(JSON.parse(raw)) : null;
  } catch {
    return null;
  }
}

/** Called by the pop-out itself as it is moved, resized and closed. */
export function savePopoutBounds(windowName: string, bounds: PopoutBounds): void {
  const clean = cleanPopoutBounds(bounds);
  if (!clean || !windowName) return;
  try {
    window.localStorage.setItem(BOUNDS_KEY + windowName, JSON.stringify(clean));
  } catch {
    // Not remembered; the window opens at the default next time.
  }
}

// The windows this page has opened, by slot, so a second pop-out gets a
// window of its own rather than replacing the first.
const opened = new Map<number, { closed: boolean }>();

/** Opens the chart in its own window. "blocked" means the browser refused. */
export function openChartPopout(chart: PopoutChart, win: Window = window): "opened" | "blocked" {
  let slot = 0;
  while (opened.has(slot) && !opened.get(slot)!.closed) slot++;
  const name = popoutWindowName(slot);
  let handle: Window | null = null;
  try {
    // The installed app keeps its pages behind "/#"; a browser tab uses the path as it is.
    const href = navigationHref(buildPopoutUrl(chart), win.location.protocol);
    handle = win.open(href, name, popoutFeatures(readPopoutBounds(name), slot));
  } catch {
    handle = null;
  }
  const outcome = popoutOutcome(handle);
  if (outcome === "opened" && handle) opened.set(slot, handle);
  return outcome;
}

/** A market name from an address, or null when it is not one. */
function cleanSymbol(raw: string | null): string | null {
  const symbol = raw?.trim() ?? "";
  if (!SYMBOL.test(symbol)) return null;
  // Brokers' suffixes keep their case (US30.cash); the market's letters are capitals.
  const cut = symbol.search(/[._#-]/);
  return cut < 0 ? symbol.toUpperCase() : symbol.slice(0, cut).toUpperCase() + symbol.slice(cut);
}

/** The market a link to the chart asked for (/chart?symbol=XAUUSD), so Trades can open the chart on a trade's market. */
export function symbolFromAddress(path: string): string | null {
  const at = path.indexOf("?");
  if (at < 0) return null;
  try {
    return cleanSymbol(new URLSearchParams(path.slice(at)).get("symbol"));
  } catch {
    return null;
  }
}
