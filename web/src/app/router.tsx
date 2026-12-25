// A small router over the History API: the site has a handful of pages, and
// the hub answers every page path with the same index.html.

import {
  useEffect,
  useState,
  type AnchorHTMLAttributes,
  type MouseEvent,
} from "react";
import {currentNavigationPath, navigationHref} from './navigation-path';

export type Route =
  | { page: "home" }
  | { page: "sign-in" }
  | { page: "create-account" }
  | { page: "welcome" }
  | { page: "reset-password" }
  | { page: "signals"; view: "inbox" | "performance" | "settings" }
  | { page: "channel"; id: number }
  | { page: "chart" }
  | { page: "markets" }
  | { page: "benchmarks" }
  | { page: "app" }
  | { page: "security" }
  | { page: "profile" }
  | { page: "licences" }
  | { page: "terms" }
  | { page: "partners" }
  | { page: "affiliates" }
  | { page: "training"; tab?: "curriculum" | "drills" | "pine" | "tools"; slug?: string }
  | { page: "ai" }
  | { page: "paper" }
  | { page: "crm"; section?: string }
  | { page: "monitor" }
  | { page: "shared-charts" }
  | { page: "scripts" }
  | {
      page: "trading";
      tab:
        | "Trades"
        | "New order"
        | "Strategies"
        | "Calendar"
        | "Alerts";
    }
  | { page: "history"; view: "journal" | "account" }
  | { page: "rules"; view: "non-negotiables" | "management" | "guardian" }
  /** `null` is the list of settings pages. */
  | { page: "settings"; view: "accounts" | "appearance" | "ai" | "data" | "about" | null }
  /** An address that moved: the page that now holds what it showed. */
  | { page: "redirect"; to: string }
  | { page: "journal-new" }
  | { page: "journal-settings" }
  | { page: "journal-entry"; id: number }
  | { page: "shared-journal"; id: number }
  | { page: "live-calls" }
  | { page: "live-call"; id: number }
  | { page: "events" }
  | { page: "my-rsvps" }
  | { page: "event"; id: number }
  | { page: "place"; id: number }
  | { page: "traders" }
  | { page: "trader"; id: number }
  | { page: "my-profile" }
  | { page: "not-found" };

/** Pages with a number in their address: `/journal/41` and the like. */
export const NUMBERED: [RegExp, (id: number) => Route][] = [
  [/^\/channels\/(-?\d{1,20})$/, (id) => ({ page: "channel", id })],
  [/^\/journal\/(\d{1,18})$/, (id) => ({ page: "journal-entry", id })],
  [/^\/journals\/(\d{1,18})$/, (id) => ({ page: "shared-journal", id })],
  [/^\/live-calls\/(\d{1,18})$/, (id) => ({ page: "live-call", id })],
  [/^\/events\/(\d{1,18})$/, (id) => ({ page: "event", id })],
  [/^\/hubs\/(\d{1,18})$/, (id) => ({ page: "place", id })],
  [/^\/traders\/(\d{1,18})$/, (id) => ({ page: "trader", id })],
];

export const FIXED: Record<string, Route> = {
  "/": { page: "home" },
  "/sign-in": { page: "sign-in" },
  "/welcome": { page: "welcome" },
  "/create-account": { page: "create-account" },
  "/reset-password": { page: "reset-password" },
  "/signals": { page: "signals", view: "inbox" },
  "/signals/performance": { page: "signals", view: "performance" },
  "/signals/settings": { page: "signals", view: "settings" },
  "/channels": { page: "redirect", to: "/signals/performance" },
  "/chart": { page: "chart" },
  "/markets": { page: "markets" },
  "/benchmarks": { page: "benchmarks" },
  "/app": { page: "app" },
  "/account": { page: "redirect", to: "/settings/accounts" },
  "/account/security": { page: "security" },
  "/account/details": { page: "profile" },
  "/licences": { page: "licences" },
  "/terms": { page: "terms" },
  "/partners": { page: "partners" },
  "/affiliates": { page: "affiliates" },
  "/training": { page: "training", tab: "curriculum" },
  "/training/tools": { page: "training", tab: "tools" },
  "/training/drills": { page: "training", tab: "drills" },
  "/training/pine": { page: "training", tab: "pine" },
  "/ai": { page: "ai" },
  "/paper": { page: "paper" },
  "/admin": { page: "crm" },
  "/crm": { page: "redirect", to: "/admin" },
  "/monitor": { page: "monitor" },
  "/shared-charts": { page: "shared-charts" },
  "/scripts": { page: "scripts" },
  "/trade": { page: "trading", tab: "Trades" },
  "/trade/local": { page: "redirect", to: "/settings/accounts" },
  "/positions": { page: "redirect", to: "/trade" },
  "/orders/new": { page: "trading", tab: "New order" },
  "/history": { page: "history", view: "journal" },
  "/history/account": { page: "history", view: "account" },
  "/strategies": { page: "trading", tab: "Strategies" },
  "/rules": { page: "rules", view: "non-negotiables" },
  "/rules/management": { page: "rules", view: "management" },
  "/rules/guardian": { page: "rules", view: "guardian" },
  "/trade-management": { page: "redirect", to: "/rules/management" },
  "/settings": { page: "settings", view: null },
  "/settings/accounts": { page: "settings", view: "accounts" },
  "/settings/appearance": { page: "settings", view: "appearance" },
  "/settings/ai": { page: "settings", view: "ai" },
  "/settings/data": { page: "settings", view: "data" },
  "/settings/about": { page: "settings", view: "about" },
  "/preferences": { page: "redirect", to: "/settings" },
  "/calendar": { page: "trading", tab: "Calendar" },
  "/alerts": { page: "trading", tab: "Alerts" },
  "/journal": { page: "redirect", to: "/history" },
  "/journal/new": { page: "journal-new" },
  "/journal/settings": { page: "journal-settings" },
  "/live-calls": { page: "live-calls" },
  "/events": { page: "events" },
  "/events/mine": { page: "my-rsvps" },
  "/traders": { page: "traders" },
  "/traders/me": { page: "my-profile" },
};

export function parseRoute(pathname: string): Route {
  const queryIndex = pathname.indexOf('?');
  const rawPath = queryIndex < 0 ? pathname : pathname.slice(0, queryIndex);
  const path = rawPath.length > 1 ? rawPath.replace(/\/+$/, "") : rawPath;
  const fixed = FIXED[path];
  if (fixed) return fixed;
  const courseMatch = /^\/training\/course\/([a-z0-9-_]+)$/i.exec(path);
  if (courseMatch?.[1]) {
    return { page: "training", tab: "curriculum", slug: courseMatch[1].toLowerCase() };
  }
  const admin = /^\/admin\/([a-z-]{1,40})$/.exec(path);
  if (admin?.[1]) return { page: "crm", section: admin[1] };
  for (const [pattern, route] of NUMBERED) {
    const m = pattern.exec(path);
    if (m?.[1]) {
      const id = Number(m[1]);
      if (Number.isSafeInteger(id)) return route(id);
    }
  }
  return { page: "not-found" };
}

const NAVIGATE = "gd:navigate";

export function navigate(to: string, replace = false): void {
  const href = navigationHref(to, window.location.protocol);
  if (replace) {
    window.history.replaceState(null, "", href);
  } else {
    window.history.pushState(null, "", href);
    window.scrollTo(0, 0);
  }
  window.dispatchEvent(new Event(NAVIGATE));
}

export function usePath(): string {
  const [path, setPath] = useState(() => currentNavigationPath(window.location));
  useEffect(() => {
    const update = () => setPath(currentNavigationPath(window.location));
    window.addEventListener("popstate", update);
    window.addEventListener("hashchange", update);
    window.addEventListener(NAVIGATE, update);
    // A child may have navigated before this listener was attached.
    update();
    return () => {
      window.removeEventListener("popstate", update);
      window.removeEventListener("hashchange", update);
      window.removeEventListener(NAVIGATE, update);
    };
  }, []);
  return path;
}

type LinkProps = Omit<AnchorHTMLAttributes<HTMLAnchorElement>, "href"> & {
  to: string;
};

/** An in-site link: a real href for new tabs, handled here for a plain click. */
export function Link({ to, onClick, ...rest }: LinkProps) {
  const click = (e: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(e);
    if (
      e.defaultPrevented ||
      e.button !== 0 ||
      e.metaKey ||
      e.ctrlKey ||
      e.shiftKey ||
      e.altKey
    )
      return;
    e.preventDefault();
    navigate(to);
  };
  return <a href={navigationHref(to, window.location.protocol)} onClick={click} {...rest} />;
}
