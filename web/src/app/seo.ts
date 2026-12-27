// What each page calls itself: <title>, description, robots, canonical address
// and link-preview tags. The hub writes the same ones into the page it serves,
// from its own copy of pages.json (crates/talyon-hub/src/api/pages.json),
// because link previews run no scripts. A test keeps the copies equal. This
// side keeps them right as a visitor moves between pages.

import type { siteOf } from "../api/types";
import { brandUrls } from "../brand/urls";
import table from "./pages.json";

export interface SitePage {
  path: string;
  title: string;
  description: string;
  index: boolean;
  needs?: string;
}
export const PAGES: readonly SitePage[] = table.pages;
export const SECTIONS: readonly string[] = table.sections;

const clean = (pathname: string) => pathname.replace(/[?#].*$/, "").replace(/\/+$/, "") || "/";

/** Whether search engines list this address, under its own title. */
export const isListed = (pathname: string) => PAGES.some((p) => p.index && p.path === clean(pathname));

export interface RouteSeo {
  title: string;
  description: string;
  canonicalPath: string;
  indexable: boolean;
}

export function resolveRouteSeo(pathname: string, site: Pick<ReturnType<typeof siteOf>, "name" | "training" | "partners">, hostname: string): RouteSeo {
  const host = hostname.trim().toLowerCase();
  let path = clean(pathname);
  if (path === "/" && host.startsWith("training.")) path = "/training";
  const has: Record<string, boolean> = { training: site.training, partners: site.partners, house: site.name === "Talyon" };
  const page = PAGES.find((p) => p.path === path && (!p.needs || has[p.needs]));
  const shown = page ?? PAGES[0]!;
  const text = (s: string) => s.replaceAll("{name}", site.name);
  return {
    title: page ? text(page.title) : site.name,
    description: text(shown.description),
    canonicalPath: shown.path,
    indexable: (page?.index ?? false) && !/^(live|monitoring|api)\./.test(host),
  };
}

function upsertMeta(attr: "name" | "property", key: string, content: string) {
  if (typeof document === "undefined") return;
  let el = document.head.querySelector(`meta[${attr}="${key}"]`) as HTMLMetaElement | null;
  if (!el) {
    el = document.createElement("meta");
    el.setAttribute(attr, key);
    document.head.appendChild(el);
  }
  el.setAttribute("content", content);
}

function upsertLink(rel: string, href: string) {
  if (typeof document === "undefined") return;
  let el = document.head.querySelector(`link[rel="${rel}"]`) as HTMLLinkElement | null;
  if (!el) {
    el = document.createElement("link");
    el.setAttribute("rel", rel);
    document.head.appendChild(el);
  }
  el.setAttribute("href", href);
}

export function applyRouteSeo(pathname: string, site: Pick<ReturnType<typeof siteOf>, "name" | "training" | "partners">) {
  if (typeof window === "undefined" || typeof document === "undefined") return;
  const host = window.location.hostname;
  const seo = resolveRouteSeo(pathname, site, host);
  // The hub knows which address is the brand's main one; without it, guess.
  const served = document.head.querySelector<HTMLLinkElement>('link[rel="canonical"]')?.href;
  const url = new URL(seo.canonicalPath, served ?? brandUrls(host).root).href;

  document.title = seo.title;
  upsertMeta("name", "description", seo.description);
  upsertMeta(
    "name",
    "robots",
    seo.indexable
      ? "index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1"
      : "noindex, nofollow",
  );
  upsertLink("canonical", url);

  // The preview picture is the hub's: nothing that reads it runs this.
  upsertMeta("property", "og:site_name", site.name);
  upsertMeta("property", "og:title", seo.title);
  upsertMeta("property", "og:description", seo.description);
  upsertMeta("property", "og:url", url);
  upsertMeta("name", "twitter:title", seo.title);
  upsertMeta("name", "twitter:description", seo.description);
}
