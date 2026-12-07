// Colours for profit and loss: green and red (the standard), or the
// colour-blind friendly blue and orange. The choice is kept in this browser
// and shared by every window of the site, so a popped-out chart follows it.

import { useCallback, useSyncExternalStore } from "react";

import { chartColours, chartCssVars, withAlpha, type ChartPalette } from "../chart/chartColours";

export type PaletteChoice = ChartPalette;

const KEY = "gd.palette";
const CHANGED = "gd:palette";

export const PALETTE_LABEL: Record<PaletteChoice, string> = {
  standard: "Green and red",
  colourBlind: "Blue and orange (colour-blind friendly)",
};

export function parsePaletteChoice(v: string | null | undefined): PaletteChoice {
  return v === "colourBlind" ? "colourBlind" : "standard";
}

export function readPaletteChoice(): PaletteChoice {
  try {
    return parsePaletteChoice(window.localStorage.getItem(KEY));
  } catch {
    return "standard";
  }
}

export function writePaletteChoice(choice: PaletteChoice): void {
  try {
    window.localStorage.setItem(KEY, choice);
  } catch {
    // Not remembered; still applied to this page.
  }
  window.dispatchEvent(new Event(CHANGED));
}

/** The site's own profit and loss variables, which the colour-blind pair replaces. */
const SITE_DIRECTION_VARS = ["--good", "--bad", "--good-bg", "--bad-bg"] as const;

/**
 * Puts the chart's colours on the page as CSS variables (through the style
 * object, which the site's content policy allows), and in the colour-blind
 * palette swaps the site's profit and loss colours to match.
 */
export function applyPalette(
  choice: PaletteChoice,
  dark: boolean,
  root: HTMLElement = document.documentElement,
): void {
  root.setAttribute("data-palette", choice);
  const colours = chartColours(dark, choice);
  for (const [name, value] of Object.entries(chartCssVars(colours))) {
    root.style.setProperty(name, value);
  }
  if (choice === "colourBlind") {
    root.style.setProperty("--good", colours.up);
    root.style.setProperty("--bad", colours.down);
    root.style.setProperty("--good-bg", withAlpha(colours.up, 0.16));
    root.style.setProperty("--bad-bg", withAlpha(colours.down, 0.16));
  } else {
    for (const name of SITE_DIRECTION_VARS) root.style.removeProperty(name);
  }
}

function subscribe(onChange: () => void): () => void {
  window.addEventListener(CHANGED, onChange);
  window.addEventListener("storage", onChange);
  return () => {
    window.removeEventListener(CHANGED, onChange);
    window.removeEventListener("storage", onChange);
  };
}

/** The member's palette and a setter; every chart on every open window follows it. */
export function usePalette(): [PaletteChoice, (c: PaletteChoice) => void] {
  const choice = useSyncExternalStore(subscribe, readPaletteChoice, () => "standard" as const);
  const set = useCallback((c: PaletteChoice) => writePaletteChoice(c), []);
  return [choice, set];
}
