type NavigationLocation = {protocol: string; pathname: string; hash: string; search?: string};

export function currentNavigationPath(location: NavigationLocation): string {
  if (location.protocol !== 'isolated-app:') return location.pathname + (location.search ?? '');
  const path = location.hash.slice(1);
  return validLocalPath(path) ? path : '/';
}

export function navigationHref(to: string, protocol: string): string {
  if (protocol !== 'isolated-app:') return to;
  if (!validLocalPath(to)) throw new Error('Invalid installed app navigation path.');
  return '/#' + to;
}

function validLocalPath(path: string): boolean {
  return /^\/(?!\/)/.test(path) && !/[#\\\u0000-\u0020\u007f]/.test(path);
}
