// Where everything lives for a signed-in member, the same as in the Android app:
// a few places on the bar (the member picks which), the rest in one menu, and
// the views inside each place. The menu, the views and the search all read this
// list, so a page cannot be in one and lost from the others.

import type { Switches } from "../api/types";
import type { IconName } from "../ui/sections";
import type { Route } from "./router";
import { findSettings } from "./settings-index";

export type PlaceKey = "home" | "signals" | "chart" | "trades" | "history" | "rules" | "strategies" | "scripts" | "learn" | "settings" | "admin";

export interface View {
  label: string;
  to: string;
  /** The brand switch that opens it; without one it is always there. */
  needs?: keyof Switches;
  /** Any one of these permissions opens it; without them everyone may. */
  staff?: readonly string[];
  /** Other words people look for it by. */
  words?: string;
}

export interface Place {
  key: PlaceKey;
  label: string;
  /** Its full name in the menu, where there is room for it. */
  long?: string;
  to: string;
  icon: IconName;
  views: View[];
}

const CRM = [
  "profiles.manage", "channels.manage", "channels.label", "channels.trailing", "audit.view_all", "users.view", "roles.manage", "accounts.view",
  "channels.grant", "branding.manage", "audit.view", "tenants.manage", "live.manage", "events.manage", "traders.manage",
] as const;
const MONITOR = ["channels.manage", "tenants.manage", "audit.view_all"] as const;

export const PLACES: Place[] = [
  { key: "home", label: "Home", to: "/", icon: "home", views: [
    { label: "Today", to: "/", words: "home overview equity balance" },
    { label: "Calendar and news", to: "/calendar", words: "economic releases events nfp cpi fomc" },
  ] },
  { key: "signals", label: "Signals", to: "/signals", icon: "signals", views: [
    { label: "Inbox", to: "/signals", words: "calls waiting" },
    { label: "Channels", to: "/signals/performance", words: "performance record win rate" },
    { label: "Channel settings", to: "/signals/settings", words: "auto ask me trading rules pending links" },
  ] },
  { key: "chart", label: "Chart", to: "/chart", icon: "chart", views: [
    { label: "Chart", to: "/chart", words: "candles drawings studies indicators replay order flow" },
    { label: "Markets", to: "/markets", words: "prices watchlist heatmap quotes" },
    { label: "Price alerts", to: "/alerts", words: "notify alarm level" },
    { label: "Ask AI", to: "/ai", words: "assistant ai trading desk analysis" },
    { label: "Shared charts", to: "/shared-charts", words: "community drawings follow" },
  ] },
  { key: "trades", label: "Trades", to: "/trade", icon: "trades", views: [{ label: "Trades", to: "/trade", words: "positions pending orders close breakeven partial" }] },
  { key: "history", label: "History", to: "/history", icon: "history", views: [
    { label: "Trades and notes", to: "/history", needs: "journal", words: "journal performance equity" },
    { label: "Account history", to: "/history/account", words: "closed trades replay review" },
  ] },
  { key: "rules", label: "Rules", long: "Rules and non-negotiables", to: "/rules", icon: "rules", views: [
    { label: "Non-negotiables", to: "/rules", words: "rulebook discipline limits loss" },
    { label: "Trade management", to: "/rules/management", words: "breakeven trailing layering take profit protections risk" },
    { label: "Account Guardian", to: "/rules/guardian", words: "prop firm drawdown daily loss" },
  ] },
  { key: "strategies", label: "Strategies", to: "/strategies", icon: "strategies", views: [{ label: "Strategies", to: "/strategies", words: "strategy lab backtest builder automatic portfolio" }] },
  { key: "scripts", label: "Scripts", long: "Scripts and marketplace", to: "/scripts", icon: "scripts", views: [
    { label: "My scripts", to: "/scripts", words: "indicators installed" },
    { label: "Pine Studio", to: "/chart?scripts=studio", words: "pine script editor write code" },
    { label: "Marketplace", to: "/chart?scripts=marketplace", words: "install community indicators" },
  ] },
  { key: "learn", label: "Learn", long: "Learn and community", to: "/training", icon: "learn", views: [
    { label: "Training", to: "/training", words: "course lessons drills quiz calculator" },
    { label: "Live calls", to: "/live-calls", needs: "live_calls", words: "webinar recording" },
    { label: "Events", to: "/events", needs: "hubs_and_events", words: "hubs meet-ups bookings" },
    { label: "Traders", to: "/traders", needs: "trader_profiles", words: "mentors profiles follow" },
  ] },
  { key: "settings", label: "Settings", to: "/settings", icon: "settings", views: [
    { label: "Accounts and arming", to: "/settings/accounts", words: "mt5 paper broker connect log in demo real arm" },
    { label: "Your details", to: "/account/details", words: "profile name telegram whatsapp" },
    { label: "Sign-in and security", to: "/account/security", words: "password authenticator two-step recovery" },
    { label: "Appearance", to: "/settings/appearance", words: "theme dark light colours colour-blind bar tabs" },
    { label: "AI and access", to: "/settings/ai", words: "computers tokens assistants" },
    { label: "Your data", to: "/settings/data", words: "download delete account privacy statistics" },
    { label: "Get the app", to: "/app", words: "download android windows mac linux" },
    { label: "About", to: "/settings/about", words: "licences terms privacy partners" },
  ] },
  { key: "admin", label: "Admin", to: "/admin", icon: "admin", views: [
    { label: "Brand admin", to: "/admin", staff: CRM, words: "crm members users roles branding telegram audit brokers" },
    { label: "Monitoring", to: "/monitor", staff: MONITOR, words: "service health platform" },
  ] },
];

/** Who is looking: the brand's switches (null while they load) and the member's permissions. */
export interface Viewer { switches: Switches | null; capabilities: readonly string[] }

/** The places open to this member, each with the views open to them. */
export function placesFor({ switches, capabilities }: Viewer): Place[] {
  return PLACES.map((p) => ({
    ...p,
    views: p.views.filter((v) => (!v.needs || switches?.[v.needs] === true) && (!v.staff || v.staff.some((c) => capabilities.includes(c)))),
  })).filter((p) => p.views.length > 0);
}

// ---- which places are on the bar ---------------------------------------------

export const DEFAULT_TABS: PlaceKey[] = ["home", "signals", "chart", "trades", "history"];
export const MOST_TABS = 5;
/** Settings and Admin stay in the menu, so there is always a way back to this choice. */
export const canBeTab = (key: PlaceKey): boolean => key !== "settings" && key !== "admin";

/** The bar as saved, or the usual five. */
export function readTabs(saved: string | null): PlaceKey[] {
  try {
    const list: unknown = JSON.parse(saved ?? "null");
    if (Array.isArray(list)) {
      const tabs = PLACES.map((p) => p.key).filter((k) => canBeTab(k) && list.includes(k)).slice(0, MOST_TABS);
      if (tabs.length > 0) return tabs;
    }
  } catch { /* The usual five. */ }
  return DEFAULT_TABS;
}

// ---- where a page belongs ------------------------------------------------------

/** The view a page is part of; null for a page outside every place (sign-in, terms). */
export function viewOf(route: Route): string | null {
  switch (route.page) {
    case "home": return "/";
    case "signals": return route.view === "inbox" ? "/signals" : `/signals/${route.view}`;
    case "channel": return "/signals/performance";
    case "chart": return "/chart";
    case "markets": return "/markets";
    case "ai": return "/ai";
    case "shared-charts": return "/shared-charts";
    case "trading":
      return route.tab === "Calendar" ? "/calendar" : route.tab === "Alerts" ? "/alerts" : route.tab === "Strategies" ? "/strategies" : "/trade";
    case "rules": return route.view === "non-negotiables" ? "/rules" : `/rules/${route.view}`;
    case "history": return route.view === "journal" ? "/history" : "/history/account";
    case "journal-new": case "journal-settings": case "journal-entry": case "shared-journal": return "/history";
    case "scripts": return "/scripts";
    case "training": return "/training";
    case "live-calls": case "live-call": return "/live-calls";
    case "events": case "my-rsvps": case "event": case "place": return "/events";
    case "traders": case "trader": case "my-profile": return "/traders";
    case "settings": return route.view === null ? "/settings" : `/settings/${route.view}`;
    case "profile": return "/account/details";
    case "security": return "/account/security";
    case "app": return "/app";
    case "crm": return "/admin";
    case "monitor": return "/monitor";
    default: return null;
  }
}

export function placeOf(route: Route): Place | null {
  const at = viewOf(route);
  return at === null ? null : (PLACES.find((p) => p.to === at || p.views.some((v) => v.to === at)) ?? null);
}

// ---- search ----------------------------------------------------------------------

export interface Found {
  label: string;
  where: string;
  to: string;
  /** A setting on that page, to bring into view. */
  setting?: string;
}

/** Pages by name or by the words people use for them, then markets. Every typed word must be found. */
export function searchFor(query: string, places: Place[], markets: readonly string[]): Found[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const pages = places.flatMap((p) => p.views.map((v) => ({ label: v.label, where: p.views.length > 1 || v.label !== p.label ? p.label : "", to: v.to, hay: `${v.label} ${p.long ?? p.label} ${v.words ?? ""}`.toLowerCase() })));
  if (words.length === 0) return pages.map(({ hay: _, ...f }) => f);
  const rank = (f: { label: string }) => (f.label.toLowerCase().startsWith(words[0]!) ? 0 : 1);
  const found = pages.filter((f) => words.every((w) => f.hay.includes(w))).sort((a, b) => rank(a) - rank(b)).map(({ hay: _, ...f }) => f);
  const settings = findSettings(query, places).filter((s) => s.setting && !found.some((f) => f.to === s.to && f.label === s.label));
  const typed = words.join("").toUpperCase();
  const symbols = markets.filter((s) => s.toUpperCase().includes(typed)).slice(0, 8).map((s) => ({ label: s, where: "Open on the chart", to: `/chart?symbol=${encodeURIComponent(s)}` }));
  return [...(symbols[0]?.label.toUpperCase() === typed ? symbols : []), ...found, ...settings, ...(symbols[0]?.label.toUpperCase() === typed ? [] : symbols)];
}
