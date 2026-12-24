// What is published for each desktop system, from that system's own release file.
// They are not all rebuilt, or renamed, at once.

import { useLoad } from "../ui/ui";

export type Desktop = "windows" | "macos" | "linux";

export interface DesktopManifest {
  brand?: string;
  version: string;
  size?: number;
  url: string;
  /** Set by whoever publishes an app that can place real trades. Without it the site says view only. */
  trading?: boolean;
}

export interface IwaManifest {
  brand?: string;
  version: string;
  size?: number;
  url: string;
  origin?: string;
  sha256?: string;
}

export function useDesktop(system: Desktop | null, app: string | null): DesktopManifest | null {
  const [release] = useLoad(async () => {
    if (!system) return null;
    try {
      const r = await fetch(`/pkg/${system}/latest.json`, { cache: "no-store" });
      const found = r.ok ? ((await r.json()) as DesktopManifest) : null;
      // Another brand's package is not this site's to offer.
      if (found?.url && (!found.brand || found.brand === app)) return { system, found: { ...found, trading: found.trading === true } };
    } catch {
      // The downloads have fixed addresses too.
    }
    return null;
  }, [system, app]);
  return release.state === "ready" && release.value?.system === system ? release.value.found : null;
}

export function useIwa(enabled: boolean, app: string | null): IwaManifest | null {
  const [release] = useLoad(async () => {
    if (!enabled) return null;
    try {
      const r = await fetch("/pkg/iwa/latest.json", { cache: "no-store" });
      const found = r.ok ? ((await r.json()) as IwaManifest) : null;
      if (found?.url && (!found.brand || found.brand === app)) return found;
    } catch {
      // Optional release feed.
    }
    return null;
  }, [enabled, app]);
  return release.state === "ready" ? release.value : null;
}

/** "TradingFieldGuide" from ".../TradingFieldGuide-macOS.zip". */
export const fileStem = (url: string) => url.slice(url.lastIndexOf("/") + 1).split("-")[0] ?? "";

/** Linux packages before 1.3 only open the website. From 1.3 they are the app itself. */
export function isLinuxApp(found: DesktopManifest | null): found is DesktopManifest {
  const [major = 0, minor = 0] = (found?.version ?? "").split(".").map(Number);
  return major > 1 || (major === 1 && minor >= 3);
}
