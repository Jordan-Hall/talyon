// Light, dark, or whatever the device uses. The choice is kept in this
// browser; the page follows the device until the member picks one.

import { createContext, useContext, useEffect, useState } from "react";

export type ThemeChoice = "system" | "light" | "dark";

const KEY = "gd.theme";

export function readThemeChoice(): ThemeChoice {
  try {
    const v = window.localStorage.getItem(KEY);
    if (v === "light" || v === "dark" || v === "system") return v;
    return "dark";
  } catch {
    return "dark";
  }
}

function systemDark(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function applyTheme(choice: ThemeChoice, root: HTMLElement = document.documentElement): void {
  if (choice === "system") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", choice);
}

/** The member's choice, a setter, and whether the page is dark now. */
export function useTheme(): [ThemeChoice, (c: ThemeChoice) => void, boolean] {
  const [choice, setChoice] = useState<ThemeChoice>(readThemeChoice);
  const [deviceDark, setDeviceDark] = useState(systemDark);

  useEffect(() => {
    if (typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const on = () => setDeviceDark(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);

  useEffect(() => {
    applyTheme(choice);
    try {
      window.localStorage.setItem(KEY, choice);
    } catch {
      // Not remembered; still applied.
    }
  }, [choice]);

  return [choice, setChoice, choice === "dark" || (choice === "system" && deviceDark)];
}

/** Whether the page is dark now, for parts drawn in code such as charts. */
export const DarkContext = createContext(false);

export function useDark(): boolean {
  return useContext(DarkContext);
}
