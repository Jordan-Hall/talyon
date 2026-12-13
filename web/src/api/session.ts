// A member's session, exactly as the hub issues it: a short-lived access
// token kept only in memory, and a refresh token kept in this browser so a
// reload stays signed in.
//
// The hub rotates the refresh token on every use and ends the whole session
// if a spent one is shown again. So refreshing is single-flight inside a tab,
// serialised across tabs with a Web Lock, and the stored token is read again
// inside the lock: a second tab never sends the token the first just spent.

import { HubError, Problem } from "./http";
import type { Tokens, User } from "./types";

export interface TokenStore {
  get(): string | null;
  set(token: string): void;
  clear(): void;
}

/** The refresh token in localStorage, one per brand; nothing when storage is off. */
export function localTokenStore(brand: string): TokenStore {
  const key = `gd.session.${brand}`;
  return {
    get() {
      try {
        return window.localStorage.getItem(key);
      } catch {
        return null;
      }
    },
    set(token) {
      try {
        window.localStorage.setItem(key, token);
      } catch {
        // Private mode: the session lasts for this page only.
      }
    },
    clear() {
      try {
        window.localStorage.removeItem(key);
      } catch {
        // Nothing stored.
      }
    },
  };
}

export type Lock = <T>(name: string, run: () => Promise<T>) => Promise<T>;

/** A Web Lock across this browser's tabs, where the browser has them. */
export const browserLock: Lock = (name, run) => {
  const locks = typeof navigator !== "undefined" ? navigator.locks : undefined;
  return locks ? locks.request(name, run) : run();
};

export class SignedOutError extends Error {
  constructor() {
    super("Please sign in.");
    this.name = "SignedOutError";
  }
}

type Listener = (user: User | null) => void;

/** Refresh a little before the hub's expiry, not at it. */
const EARLY_MS = 30_000;

export interface SessionDeps {
  brand: string;
  /** True on the shared platform domain where members of any active brand can sign in. */
  allowAnyBrand?: boolean;
  store: TokenStore;
  lock: Lock;
  refresh: (refreshToken: string) => Promise<Tokens>;
  logout: (refreshToken: string) => Promise<void>;
  now?: () => number;
}

export class Session {
  private access: { token: string; expiresAt: number } | null = null;
  private inflight: Promise<string> | null = null;
  private user: User | null = null;
  private context: object = {};
  private readonly listeners = new Set<Listener>();
  private readonly now: () => number;

  constructor(private readonly deps: SessionDeps) {
    this.now = deps.now ?? Date.now;
  }

  /** A refresh token is stored: the member was signed in on this browser. */
  get remembered(): boolean {
    return this.deps.store.get() !== null;
  }

  get currentUser(): User | null {
    return this.user;
  }
  get reviewContext(): object { return this.context; }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private emit(): void {
    for (const l of this.listeners) l(this.user);
  }

  /** Take tokens the hub just issued (sign-in, sign-up, second step). */
  accept(tokens: Tokens): void {
    this.apply(tokens, false);
  }
  private apply(tokens: Tokens, refreshing: boolean): void {
    if (!this.deps.allowAnyBrand && tokens.user.tenant_id !== this.deps.brand) {
      // A login for another brand never works on a dedicated brand's site.
      throw new HubError(403, "this account belongs to a different brand");
    }
    if (!refreshing || this.user?.id !== tokens.user.id || this.user?.tenant_id !== tokens.user.tenant_id) this.context = {};
    this.deps.store.set(tokens.refresh_token);
    this.access = { token: tokens.access_token, expiresAt: this.now() + tokens.access_expires_in * 1000 };
    this.user = tokens.user;
    this.emit();
  }

  /** The one-time password was replaced: the hub opens everything again. */
  passwordChosen(): void {
    if (!this.user?.must_change_password) return;
    this.user = { ...this.user, must_change_password: false };
    this.emit();
  }

  /** A valid access token, refreshing when needed. */
  async accessToken(): Promise<string> {
    if (this.access && this.access.expiresAt - EARLY_MS > this.now()) return this.access.token;
    return this.refresh();
  }

  /** Swap the stored refresh token for new tokens; one at a time. */
  refresh(): Promise<string> {
    const context = this.context;
    this.inflight ??= this.deps
      .lock(`gd-refresh-${this.deps.brand}`, async () => {
        if (this.context !== context) throw new Problem('Your sign-in changed. Refresh and review the action again.');
        const stored = this.deps.store.get();
        if (!stored) throw new SignedOutError();
        let tokens: Tokens;
        try {
          tokens = await this.deps.refresh(stored);
        } catch (e) {
          if (this.context === context && e instanceof HubError && (e.status === 401 || e.status === 403)) this.forget();
          throw e instanceof HubError && e.status === 401 ? new SignedOutError() : e;
        }
        if (this.context !== context) throw new Problem('Your sign-in changed. Refresh and review the action again.');
        try {
          this.apply(tokens, true);
        } catch (e) {
          this.forget();
          throw e;
        }
        return tokens.access_token;
      })
      .finally(() => {
        this.inflight = null;
      });
    return this.inflight;
  }

  /** Refresh before dispatch if needed; a reviewed upload is never replayed. */
  async authedOnce<T>(call: (token: string) => Promise<T>, context: object): Promise<T> {
    const guard = () => { if (this.context !== context) throw new Problem('Your sign-in changed. Refresh and review the action again.'); };
    guard();
    const token = await this.accessToken();
    guard();
    const result = await call(token);
    guard();
    return result;
  }

  /** Run a signed-in call; on a 401, refresh once and try again. */
  async authed<T>(call: (token: string) => Promise<T>): Promise<T> {
    const context = this.user === null ? null : this.context;
    const guard = () => { if (context !== null && this.context !== context) throw new Problem('Your sign-in changed. Refresh and review the action again.'); };
    const token = await this.accessToken();
    guard();
    try {
      const result = await call(token); guard(); return result;
    } catch (e) {
      if (!(e instanceof HubError) || e.status !== 401) throw e;
      guard();
      if (this.access?.token === token) this.access = null;
      const refreshed = await this.refresh(); guard(); const result = await call(refreshed); guard(); return result;
    }
  }

  /** Forget this browser's session without telling the hub. */
  forget(): void {
    this.context = {};
    this.deps.store.clear();
    this.access = null;
    if (this.user !== null) {
      this.user = null;
      this.emit();
    }
  }

  /** Sign out: the hub ends the session, and this browser forgets it. */
  async signOut(): Promise<void> {
    const stored = this.deps.store.get();
    this.forget();
    if (stored) {
      try {
        await this.deps.logout(stored);
      } catch {
        // Signed out here either way; the session lapses on the hub.
      }
    }
  }

  /** Another tab signed out: follow it. */
  signedOutElsewhere(): void {
    if (this.deps.store.get() === null) this.forget();
  }
}
