import { Problem } from './problem';

export function resolveHubPath(path: string, environment: { protocol: string; configuredOrigin?: string | undefined }): string {
  if (environment.protocol !== 'isolated-app:') return path;
  if (!/^\/v1(?:\/|$)/.test(path) || path.includes('#') || /[\u0000-\u0020\u007f\\]/.test(path)) {
    throw new Problem('The installed app refused an invalid Hub request.');
  }
  let target: URL;
  let decoded: URL;
  try {
    target = new URL(path, 'https://hub-request.invalid');
    decoded = new URL(decodeURIComponent(target.pathname), 'https://hub-request.invalid');
  } catch { throw new Problem('The installed app refused an invalid Hub request.'); }
  if (target.origin !== 'https://hub-request.invalid' || decoded.origin !== target.origin || !/^\/v1(?:\/|$)/.test(decoded.pathname)) {
    throw new Problem('The installed app refused an invalid Hub request.');
  }
  if (decoded.pathname === '/v1/trading' || decoded.pathname.startsWith('/v1/trading/')) {
    throw new Problem('The installed app requires a local broker runtime for trading.');
  }
  let origin: URL;
  try { origin = new URL(environment.configuredOrigin ?? ''); }
  catch { throw new Problem('The installed app has no configured Hub address.'); }
  if (origin.protocol !== 'https:' || !/^[a-zA-Z0-9.:[\]-]+$/.test(origin.hostname) || origin.port === '0' || origin.username || origin.password || origin.search || origin.hash
      || origin.pathname !== '/' || origin.origin !== environment.configuredOrigin) {
    throw new Problem('The installed app requires an exact secure Hub origin.');
  }
  return origin.origin + target.pathname + target.search;
}

/** The hub every brand uses; VITE_HUB_ORIGIN points a build at another, such as staging. */
export const DEFAULT_HUB_ORIGIN = 'https://api.talyon.example';

export function hubPath(path: string): string {
  return resolveHubPath(path, {protocol: globalThis.location?.protocol ?? '', configuredOrigin: import.meta.env.VITE_HUB_ORIGIN || DEFAULT_HUB_ORIGIN});
}
