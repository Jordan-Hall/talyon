// Dynamic per-route & per-brand SEO metadata manager.
// Keeps <title>, meta description, robots, canonical URL, Open Graph, and
// Twitter/X Card tags accurate across the apex landing page, live.*, and white-label brands.

import type { Route } from "./router";
import { brandUrls } from "../brand/urls";

export interface RouteSeo {
  title: string;
  description: string;
  canonicalPath: string;
  indexable: boolean;
}

export function resolveRouteSeo(route: Route, brandName: string, hostname: string): RouteSeo {
  const host = hostname.trim().toLowerCase();
  const isMonitoringHost = host.startsWith("monitoring.");
  const isLiveHost = host.startsWith("live.");
  const isTrainingHost = host.startsWith("training.");

  if (isMonitoringHost) {
    return {
      title: `Platform Monitoring · ${brandName}`,
      description: `Real-time platform monitoring, broker diagnostics, and anonymised performance telemetry for ${brandName}.`,
      canonicalPath: "/monitor",
      indexable: false,
    };
  }

  switch (route.page) {
    case "home":
      if (isTrainingHost) {
        return {
          title: `Structured Risk-First Trading Training & Free Risk Calculators · ${brandName}`,
          description:
            `Master risk management, position sizing, market structure, order flow, PropGuard discipline, and Pine Script v6 with interactive chart drills, bar-by-bar replay, and free risk calculators on ${brandName}.`,
          canonicalPath: "/",
          indexable: true,
        };
      }
      return {
        title: isLiveHost
          ? `Live Trading Terminal · ${brandName}`
          : `${brandName} — Live charts, signals and MT5 trading`,
        description:
          `Trade your own MT5 account with ${brandName}: live charts, your signal channels, tested strategies and stops that always sit with your broker. Web and Android, with native desktop apps on the way.`,
        canonicalPath: "/",
        indexable: !isLiveHost,
      };
    case "training":
      if (route.tab === "tools") {
        return {
          title: `Free Gold & Forex Position Size Calculator & Risk-of-Ruin Simulator · ${brandName}`,
          description:
            `Free interactive XAU/USD & Forex position size calculator, seeded Monte Carlo Risk-of-Ruin drawdown simulator, R-Multiple expectancy calculator, and live London/NY Gold session clock.`,
          canonicalPath: "/training/tools",
          indexable: true,
        };
      }
      return {
        title: route.slug
          ? `${route.slug.replaceAll("-", " ")} Training Track · ${brandName}`
          : `Unified Trading Training — 9 Risk-First Tracks, Chart Drills & Replay · ${brandName}`,
        description:
          `Complete Step 0 Risk & Vulnerability safeguarding, 9 structured trading tracks, interactive chart & bar-by-bar replay drills, Pine Script v6 lab, and journal-driven coaching on ${brandName}.`,
        canonicalPath: route.slug ? `/training/course/${route.slug}` : "/training",
        indexable: true,
      };
    case "app":
      return {
        title: `Download Mobile & Native Desktop Apps · ${brandName}`,
        description:
          `Install ${brandName} natively on Android (direct APK with 6 MB delta updates), Windows (WinUI 3 Direct3D), macOS (SwiftUI Metal), and Linux (GTK4), or launch the zero-install Web Trading Terminal.`,
        canonicalPath: "/app",
        indexable: true,
      };
    case "partners":
      return {
        title: `White-label trading platform · ${brandName}`,
        description: `Run the ${brandName} platform under your own name, logo and colour. Plans, prices and how to apply.`,
        canonicalPath: "/partners",
        indexable: true,
      };
    case "affiliates":
      return {
        title: `Partners · ${brandName}`,
        description: `Introduce white-label brands to ${brandName} and earn commission on what they pay.`,
        canonicalPath: "/affiliates",
        indexable: true,
      };
    case "terms":
      return {
        title: `Terms, Risk Disclosure & Anonymised Statistics · ${brandName}`,
        description:
          `Risk disclosure, UK GDPR privacy controls, and how ${brandName} aggregates strictly anonymised, currency- and lot-normalised platform statistics with 1-click opt-out.`,
        canonicalPath: "/terms",
        indexable: true,
      };
    case "licences":
      return {
        title: `Licences & Open Attribution · ${brandName}`,
        description: `Software and font licences used by the ${brandName} native charting and execution platform.`,
        canonicalPath: "/licences",
        indexable: true,
      };
    case "sign-in":
      return {
        title: `Sign In · ${brandName}`,
        description: `Sign in to your ${brandName} trading workspace, charts, alerts, and trade journal.`,
        canonicalPath: "/sign-in",
        indexable: false,
      };
    case "create-account":
      return {
        title: `Create Account · ${brandName}`,
        description: `Create your ${brandName} account for web, Android, and native desktop trading and training.`,
        canonicalPath: "/create-account",
        indexable: false,
      };
    case "chart":
      return {
        title: `Chart Terminal · ${brandName}`,
        description: `Full-screen charts with drawing tools, indicators, custom scripts and your broker's own trades.`,
        canonicalPath: "/chart",
        indexable: false,
      };
    case "monitor":
      return {
        title: `Platform Monitoring · ${brandName}`,
        description: `Super-admin platform health, broker diagnostics, and anonymised performance monitoring.`,
        canonicalPath: "/monitor",
        indexable: false,
      };
    default:
      return {
        title: `${brandName} · Trading Platform`,
        description: `${brandName} multi-platform trading desk, native charts, and structured trader training.`,
        canonicalPath: "/",
        indexable: false,
      };
  }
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

export function applyRouteSeo(route: Route, brandName: string) {
  if (typeof window === "undefined" || typeof document === "undefined") return;
  const host = window.location.hostname;
  const seo = resolveRouteSeo(route, brandName, host);
  const urls = brandUrls(host);
  const canonicalBase = urls.root.replace(/\/$/, "");
  const canonicalUrl = `${canonicalBase}${seo.canonicalPath === "/" ? "/" : seo.canonicalPath}`;

  document.title = seo.title;
  upsertMeta("name", "description", seo.description);
  upsertMeta(
    "name",
    "robots",
    seo.indexable
      ? "index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1"
      : "noindex, nofollow",
  );
  upsertLink("canonical", canonicalUrl);

  upsertMeta("property", "og:site_name", brandName);
  upsertMeta("property", "og:type", "website");
  upsertMeta("property", "og:title", seo.title);
  upsertMeta("property", "og:description", seo.description);
  upsertMeta("property", "og:url", canonicalUrl);

  // The preview picture and card are the brand's own, written by the hub.
  upsertMeta("name", "twitter:title", seo.title);
  upsertMeta("name", "twitter:description", seo.description);
}
