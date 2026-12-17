// Where everything lives for a signed-in member, the same as the Android app
// (android/.../ui/DeskApp.kt): five tabs, and one menu in three groups that
// never repeats a tab.

import type { Switches } from "../api/types";
import type { IconName } from "../ui/sections";
import type { Route } from "./router";

export interface Destination {
  label: string;
  to: string;
  icon: IconName;
  /** The brand switch that opens it; without one it is always there. */
  needs?: keyof Switches;
}

export interface MenuGroup {
  title: string;
  items: Destination[];
}

export const PRIMARY: Destination[] = [
  { label: "Home", to: "/", icon: "home" },
  { label: "Signals", to: "/signals", icon: "signals" },
  { label: "Chart", to: "/chart", icon: "chart" },
  { label: "Trades", to: "/trade", icon: "trades" },
  { label: "History", to: "/history", icon: "history" },
];

export const MENU: MenuGroup[] = [
  {
    title: "Trading tools",
    items: [
      { label: "AI Trading Desk", to: "/ai", icon: "signals" },
      { label: "Trade management", to: "/trade-management", icon: "tune" },
      { label: "Price alerts", to: "/alerts", icon: "signals" },
      { label: "Calendar & news", to: "/calendar", icon: "events" },
      { label: "Strategy lab", to: "/strategies", icon: "journal" },
      { label: "Markets", to: "/markets", icon: "channels" },
    ],
  },
  {
    title: "Learn and connect",
    items: [
      { label: "Training", to: "/training", icon: "journal" },
      { label: "Paper practice", to: "/paper", icon: "trades" },
      { label: "Live calls", to: "/live-calls", icon: "calls", needs: "live_calls" },
      { label: "Hubs & events", to: "/events", icon: "events", needs: "hubs_and_events" },
      { label: "Traders", to: "/traders", icon: "traders", needs: "trader_profiles" },
    ],
  },
  {
    title: "Account and app",
    items: [
      { label: "Account", to: "/account", icon: "traders" },
      { label: "Settings", to: "/preferences", icon: "settings" },
    ],
  },
];

/** The menu for one brand: a section the brand has not opened is left out. */
export function menuFor(switches: Switches | null): MenuGroup[] {
  return MENU.map((g) => ({ ...g, items: g.items.filter((i) => !i.needs || switches?.[i.needs] === true) }));
}

/** The tab or menu entry to mark as the current page; null for a page outside both (sign-in, terms). */
export function destinationOf(route: Route): string | null {
  switch (route.page) {
    case "home":
      return "/";
    case "signals":
    case "channel":
      return "/signals";
    case "chart":
      return "/chart";
    case "local-trading":
      return "/trade";
    case "trading":
      switch (route.tab) {
        case "Trades":
        case "New order":
          return "/trade";
        case "Trade management":
          return "/trade-management";
        case "Strategies":
          return "/strategies";
        case "Calendar":
          return "/calendar";
        case "Alerts":
          return "/alerts";
      }
      return "/trade";
    case "history":
    case "journal-new":
    case "journal-settings":
    case "journal-entry":
    case "shared-journal":
      return "/history";
    // Scripts and shared charts are opened from the Strategy lab.
    case "scripts":
    case "shared-charts":
      return "/strategies";
    case "markets":
      return "/markets";
    case "training":
      return "/training";
    case "ai":
      return "/ai";
    case "paper":
      return "/paper";
    case "live-calls":
    case "live-call":
      return "/live-calls";
    case "events":
    case "my-rsvps":
    case "event":
    case "place":
      return "/events";
    case "traders":
    case "trader":
    case "my-profile":
      return "/traders";
    case "account":
    case "security":
    case "profile":
      return "/account";
    // Get the app is a row in Settings.
    case "settings":
    case "app":
      return "/preferences";
    case "crm":
      return "/crm";
    case "monitor":
      return "/monitor";
    default:
      return null;
  }
}

/** The name of the page's destination, for the header. */
export function destinationLabel(route: Route): string | null {
  const to = destinationOf(route);
  return [...PRIMARY, ...MENU.flatMap((g) => g.items)].find((d) => d.to === to)?.label ?? null;
}
