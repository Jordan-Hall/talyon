// Which brand this site is. In production the domain decides (`GET /v1/site`,
// from the hub's own domain list), so a member only ever sees the brand whose
// address they typed. In development `?brand=slug` picks one; that code is
// compiled out of production builds.

import { decodeJson } from "../api/decode";
import { siteOf } from "../api/types";
import { request, seg } from "../api/http";
import { brandDecoder, type Brand } from "../api/types";

const SLUG = /^[a-z0-9]{2,40}$/;
const DEV_KEY = "gd.dev-brand";

export type BrandSource = { kind: "domain" } | { kind: "slug"; slug: string };

/** Where to learn the brand from. `dev` is true only in development builds. */
export function brandSource(search: string, dev: boolean, remembered: string | null = null): BrandSource {
  if (!dev) return { kind: "domain" };
  const asked = new URLSearchParams(search).get("brand");
  const slug = asked !== null ? asked : remembered;
  return slug !== null && SLUG.test(slug) ? { kind: "slug", slug } : { kind: "domain" };
}

/**
 * The `GET /v1/site` answer the hub wrote into the page, which saves asking
 * for it before anything can show. Null when it is missing (an older hub) or
 * does not read.
 */
export function pageBrand(doc: Document = document): Brand | null {
  const text = doc.querySelector('meta[name="hub-site"]')?.getAttribute("content");
  if (!text) return null;
  try {
    return decodeJson(brandDecoder, text);
  } catch {
    return null;
  }
}

export async function loadBrand(): Promise<Brand> {
  let remembered: string | null = null;
  if (import.meta.env.DEV) {
    try {
      remembered = window.sessionStorage.getItem(DEV_KEY);
    } catch {
      remembered = null;
    }
  }
  const source = brandSource(window.location.search, import.meta.env.DEV, remembered);
  if (source.kind === "slug") {
    try {
      window.sessionStorage.setItem(DEV_KEY, source.slug);
    } catch {
      // Development convenience only.
    }
    return request(`/v1/tenants/${seg(source.slug)}`, brandDecoder);
  }
  return pageBrand() ?? request("/v1/site", brandDecoder);
}

const HEX = /^#[0-9a-fA-F]{6}$/;

/** The brand colour, or null when the hub has none that is safe to use. */
export function accentColour(accent: string): string | null {
  return HEX.test(accent) ? accent.toLowerCase() : null;
}

function channel(hex: string, at: number): number {
  const c = parseInt(hex.slice(at, at + 2), 16) / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

/** WCAG relative luminance of a #rrggbb colour. */
export function luminance(hex: string): number {
  return 0.2126 * channel(hex, 1) + 0.7152 * channel(hex, 3) + 0.0722 * channel(hex, 5);
}

export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

/** Text on the brand colour: black or white, whichever reads better. */
export function textOn(accent: string): "#000000" | "#ffffff" {
  return contrast(accent, "#000000") >= contrast(accent, "#ffffff") ? "#000000" : "#ffffff";
}

/** Put the brand's colour and name on the page. */
export function applyBrand(brand: Brand, root: HTMLElement = document.documentElement): void {
  const accent = accentColour(brand.accent);
  if (accent) {
    root.style.setProperty("--brand", accent);
    root.style.setProperty("--on-brand", textOn(accent));
  }
  document.title = siteOf(brand).name;
}
