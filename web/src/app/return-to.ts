// Where a signed-out visitor was going, so signing in takes them there.
const KEY = "gd:return-to";

export function rememberReturn(path: string): void {
  try {
    sessionStorage.setItem(KEY, path);
  } catch {
    // Storage is blocked: signing in opens Home.
  }
}

/** That page, once. Only ever a page of this site. */
export function takeReturn(): string {
  try {
    const path = sessionStorage.getItem(KEY) ?? "/";
    sessionStorage.removeItem(KEY);
    return /^\/(?![/\\])/.test(path) ? path : "/";
  } catch {
    return "/";
  }
}
