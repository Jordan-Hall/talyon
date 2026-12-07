// White-label ecosystem URLs derived dynamically from the active brand's host.
// Any white-label client on `brand.com` (or `live.brand.com`, `monitoring.brand.com`)
// automatically links to its own root site, trading desk, training subdomain,
// monitoring dashboard, and telemetry UI with zero hardcoded brand domains.

const KNOWN_SUBDOMAINS = new Set([
  "www",
  "live",
  "app",
  "trade",
  "training",
  "monitoring",
  "telemetry",
  "api",
]);

export interface BrandUrls {
  apex: string;
  root: string;
  trading: string;
  training: string;
  monitoring: string;
  telemetry: string;
  api: string;
}

export function apexDomain(hostname: string): string {
  const clean = hostname.trim().toLowerCase().replace(/\.$/, "");
  if (!clean || clean === "localhost" || /^[\d.]+$/.test(clean) || clean.includes(":")) {
    return clean || "localhost";
  }
  const parts = clean.split(".");
  if (parts.length >= 3 && KNOWN_SUBDOMAINS.has(parts[0]!)) {
    return parts.slice(1).join(".");
  }
  return clean;
}

export function brandUrls(hostname?: string): BrandUrls {
  const host =
    hostname ?? (typeof window !== "undefined" ? window.location.hostname : "localhost");
  const apex = apexDomain(host);
  return {
    apex,
    root: `https://${apex}/`,
    trading: `https://live.${apex}/`,
    training: `https://training.${apex}/`,
    monitoring: `https://monitoring.${apex}/`,
    telemetry: `https://monitoring.${apex}/telemetry/`,
    api: `https://api.${apex}`,
  };
}
