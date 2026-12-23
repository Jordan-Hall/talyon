// Every setting a member can search for, by the words on the screen it is on.
// The settings screens and the main search both read this list. `label` must be
// the setting's own wording: opening a result finds it on its page by that text.

import type { Found, Place } from "./navigation";

export interface Setting {
  label: string;
  to: string;
  /** The page it is on. */
  on: string;
  /** Other words people look for it by. */
  words?: string | undefined;
}

const on = (page: string, to: string, list: [label: string, words?: string][]): Setting[] => list.map(([label, words]) => ({ label, to, on: page, words }));

export const SETTINGS: Setting[] = [
  ...on("Accounts and arming", "/settings/accounts", [
    ["Add an account", "mt5 broker login paper demo real new connect"],
    ["Switch or arm", "disarm account trading on off"],
    ["Trading now", "armed devices computer phone"],
  ]),
  ...on("Your details", "/account/details", [
    ["Name", "display profile"], ["WhatsApp number", "phone mobile"], ["Telegram username", "handle"], ["Link Telegram", "connect bot"],
  ]),
  ...on("Sign-in and security", "/account/security", [
    ["Password", "change new"], ["Two-step sign-in", "authenticator 2fa mfa code recovery"], ["Sign out", "log out leave everywhere"],
  ]),
  ...on("Appearance", "/settings/appearance", [
    ["Theme", "dark light system night"],
    ["Colours for profit and loss", "colour blind green red blue orange palette colors"],
    ["What is on the bar", "tabs bottom menu navigation layout"],
  ]),
  ...on("AI and access", "/settings/ai", [
    ["Your computers’ AI", "local assistant claude"], ["AI assistants", "access token api mcp connect"],
  ]),
  ...on("Your data", "/settings/data", [
    ["Anonymised platform statistics", "privacy share usage"], ["Delete my account", "remove close gdpr"],
  ]),
  ...on("Trade management", "/rules/management", [
    ["Account limits", "risk cap daily loss stop currency exposure leverage"],
    ["Strategy checks", "drift pause backtest"],
    ["Auto breakeven", "break even stop entry lock"],
    ["Trailing stop", "trail distance step"],
    ["Layering", "adds scale in pyramid pullback spacing"],
    ["Close all when in profit", "target cash basket"],
    ["Daily target", "goal stop for today bank"],
  ]),
  ...on("Account Guardian", "/rules/guardian", [
    ["Prop firm limits", "ftmo fundednext drawdown daily loss the5ers"], ["Close everything", "emergency flatten panic"],
  ]),
  ...on("Channel settings", "/signals/settings", [
    ["Brand channels and recommended setups", "auto ask me signals risk copy"],
  ]),
];

/** The screens with settings on them outside Settings itself, which carry the same search. */
export const SETTING_SCREENS: readonly string[] = ["/rules/management", "/rules/guardian", "/signals/settings"];

/** Settings and settings pages open to this member. Every typed word must be found; a name that starts with it comes first. */
export function findSettings(query: string, places: Place[]): Found[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const open = new Set(places.flatMap((p) => p.views.map((v) => v.to)));
  const pages = places.filter((p) => p.key === "settings").flatMap((p) => p.views.map((v) => ({ label: v.label, where: p.label, to: v.to, words: v.words ?? "" })));
  const each = SETTINGS.filter((s) => open.has(s.to)).map((s) => ({ label: s.label, where: s.on, to: s.to, words: s.words ?? "", setting: s.label }));
  const has = (text: string) => words.every((w) => text.toLowerCase().includes(w));
  const rank = (f: { label: string }) => (f.label.toLowerCase().startsWith(words[0]!) ? 0 : has(f.label) ? 1 : 2);
  return [...each, ...pages]
    .filter((f) => has(`${f.label} ${f.where} ${f.words}`))
    .sort((a, b) => rank(a) - rank(b))
    .map(({ words: _, ...f }) => f);
}

/** The words of a setting as they are on the page, wherever they are: a heading, a label, a button. */
export function settingOnPage(label: string, root: ParentNode = document): HTMLElement | null {
  const plain = (t: string | null) => (t ?? "").replace(/[’']/g, "'").replace(/\s+/g, " ").trim().toLowerCase();
  const wanted = plain(label);
  for (const kind of ["h2, h3, h4, legend, summary", "label, label > span", "button, a"])
    for (const e of root.querySelectorAll<HTMLElement>(kind)) if (plain(e.textContent).startsWith(wanted)) return e;
  return null;
}

/** Brings a setting into view and marks it for a moment. Its page may still be loading, so it is looked for a few times. */
export function showSetting(label: string): () => void {
  let tries = 0;
  const look = () => {
    const main = document.getElementById("main");
    const found = main && settingOnPage(label, main);
    if (!found) { if (++tries < 40) timer = window.setTimeout(look, 150); return; }
    for (let d = found.closest("details"); d; d = d.parentElement?.closest("details") ?? null) d.open = true;
    const calm = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    found.scrollIntoView?.({ block: "center", behavior: calm ? "auto" : "smooth" });
    found.classList.add("setting-found");
    timer = window.setTimeout(() => found.classList.remove("setting-found"), 2600);
  };
  let timer = window.setTimeout(look, 50);
  return () => window.clearTimeout(timer);
}
