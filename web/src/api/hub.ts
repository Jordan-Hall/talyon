// Every hub endpoint the site uses. They are the ones the apps already call
// (android/.../hub/HubClient.kt), plus `GET /v1/site` and the history form of
// `GET /v1/signals` (`before`, `channel`).

import { array, object, str, unknownValue, type Decoder } from "./decode";
import { HubError, imageDataUrl, request, requestText, seg, upload } from "./http";
import { browserLock, localTokenStore, Session } from "./session";
import { mt5SearchDecoder, nativeProfileDecoder, type Mt5Search, type NativeProfileBundle } from "../trading/mt5-accounts";
import {
  accountDecoder,
  appReleaseDecoder,
  barDecoder,
  brandDecoder,
  channelDecoder,
  meDecoder,
  recordsDecoder,
  signalPageDecoder,
  signInDecoder,
  tokensDecoder,
  type Account,
  type AppRelease,
  type Bar,
  type Brand,
  type Channel,
  type Me,
  type MfaMethod,
  type Records,
  type Signal,
  type SignInResult,
  type Tokens,
} from "./types";

const ok: Decoder<unknown> = unknownValue;

type Method = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";

/** Shown to staff beside each session: which kind of device signed in. */
const DEVICE = "Website";

export interface NewAccount {
  login: number;
  server: string;
  mode: "real" | "demo";
}

export class Hub {
  readonly session: Session;

  constructor(
    readonly brand: string,
    session?: Session,
    opts?: { allowAnyBrand?: boolean },
  ) {
    this.session =
      session ??
      new Session({
        brand,
        allowAnyBrand: opts?.allowAnyBrand === true,
        store: localTokenStore(brand),
        lock: browserLock,
        refresh: (refresh_token) =>
          request("/v1/auth/refresh", tokensDecoder, {
            method: "POST",
            body: { refresh_token },
          }),
        logout: async (refresh_token) => {
          await request("/v1/auth/logout", ok, {
            method: "POST",
            body: { refresh_token },
          });
        },
      });
  }

  /** Fetch public brand metadata for a tenant slug (e.g. after cross-brand sign-in on a shared domain). */
  brandInfo(tenant: string): Promise<Brand> {
    return request(`/v1/tenants/${seg(tenant)}`, brandDecoder);
  }

  private authed<T>(
    path: string,
    decoder: Decoder<T>,
    opts: { method?: Method; body?: unknown; tenant?: string } = {},
  ): Promise<T> {
    return this.session.authed((token) =>
      request(path, decoder, { ...opts, token }),
    );
  }

  /** A signed-in call, for the section APIs (api/community.ts). */
  call<T>(
    path: string,
    decoder: Decoder<T>,
    opts: { method?: Method; body?: unknown; tenant?: string } = {},
  ): Promise<T> {
    return this.authed(path, decoder, opts);
  }

  /** Upload exact bytes. Reviewed CSV uploads use one attempt and captured identity. */
  upload<T>(
    path: string,
    decoder: Decoder<T>,
    file: Blob,
    method: "POST" | "PUT" = "POST",
    tenant?: string,
    reviewed?: {singleAttempt: true; context: object; onDispatch: () => void},
  ): Promise<T> {
    const send = (token: string) => {
      reviewed?.onDispatch();
      return upload(path, decoder, file, {
        method, token, contentType: file.type,
        ...(tenant ? {tenant} : {}),
        ...(reviewed ? {redirect: 'error' as const} : {}),
      });
    };
    return reviewed ? this.session.authedOnce(send, reviewed.context) : this.session.authed(send);
  }

  /** A signed-in text download (a CSV report). */
  text(path: string, accept = "text/csv", tenant?: string): Promise<string> {
    return this.session.authed((token) => requestText(path, { token, accept, ...(tenant ? { tenant } : {}) }));
  }

  /** A signed-in image (a screenshot, an avatar) as a `data:` URL for an `<img>`. */
  image(path: string): Promise<string> {
    return this.session.authed((token) => imageDataUrl(path, token));
  }

  // Signing in. Each answer that carries tokens goes to the session.

  async signIn(email: string, password: string): Promise<SignInResult> {
    const result = await request("/v1/auth/login", signInDecoder, {
      method: "POST",
      body: {
        tenant: this.brand,
        email: email.trim(),
        password,
        device: DEVICE,
      },
    });
    if (result.kind === "signed-in") this.session.accept(result.tokens);
    return result;
  }

  async answerSecondStep(
    mfaToken: string,
    method: MfaMethod,
    code: string,
  ): Promise<void> {
    const tokens = await request("/v1/auth/mfa", tokensDecoder, {
      method: "POST",
      body: { mfa_token: mfaToken, method, code: code.trim() },
    });
    this.session.accept(tokens);
  }

  /** The provider's own sign-in page, for this browser. */
  async socialStart(provider: string): Promise<string> {
    return (await request(`/v1/auth/social/${encodeURIComponent(provider)}/start`, object({ url: str }), { method: "POST" })).url;
  }

  /** Back from the provider: signed in, or on to the second step. */
  async socialFinish(): Promise<SignInResult> {
    const result = await request("/v1/auth/social/finish", signInDecoder, { method: "POST" });
    if (result.kind === "signed-in") this.session.accept(result.tokens);
    return result;
  }

  async emailSignInCode(mfaToken: string): Promise<void> {
    await request("/v1/auth/mfa/email", ok, {
      method: "POST",
      body: { mfa_token: mfaToken },
    });
  }

  async createAccount(
    name: string,
    email: string,
    password: string,
  ): Promise<void> {
    const tokens: Tokens = await request("/v1/auth/register", tokensDecoder, {
      method: "POST",
      body: {
        tenant: this.brand,
        name: name.trim(),
        email: email.trim(),
        password,
        device: DEVICE,
      },
    });
    this.session.accept(tokens);
  }

  async forgotPassword(email: string): Promise<void> {
    await request("/v1/auth/forgot", ok, {
      method: "POST",
      body: { tenant: this.brand, email: email.trim() },
    });
  }

  async resetPassword(
    email: string,
    code: string,
    password: string,
  ): Promise<void> {
    await request("/v1/auth/reset", ok, {
      method: "POST",
      body: {
        tenant: this.brand,
        email: email.trim(),
        code: code.trim(),
        password,
      },
    });
  }

  async signOut(): Promise<void> {
    try {
      await this.authed("/v1/trading/disconnect", ok, { method: "POST" });
    } catch {
      // Ignore if not connected to web MT5 trading host.
    }
    await this.session.signOut();
  }

  /** Full logout across all browsers, subdomains, and phones. */
  async signOutEverywhere(): Promise<void> {
    try {
      await this.authed("/v1/trading/disconnect", ok, { method: "POST" });
    } catch {
      // Best-effort disconnect of any live web MT5 session.
    }
    try {
      await this.authed("/v1/me/logout-all", ok, { method: "POST" });
    } finally {
      await this.session.signOut();
    }
  }

  /**
   * Silently exchange the brand-scoped HttpOnly cross-subdomain SSO cookie
   * for a local session on this subdomain (e.g. moving from root -> live.* ->
   * monitoring.*). Returns true if a valid unified session was restored.
   */
  async exchangeSso(): Promise<boolean> {
    try {
      const tokens = await request("/v1/auth/sso/exchange", tokensDecoder, {
        method: "POST",
        body: { tenant: this.brand, device: DEVICE },
      });
      this.session.accept(tokens);
      return true;
    } catch {
      return false;
    }
  }

  // The member's own things.

  me(): Promise<Me> {
    return this.authed("/v1/me", meDecoder);
  }

  async accounts(): Promise<Account[]> {
    return (
      await this.authed(
        "/v1/accounts",
        object({ accounts: array(accountDecoder) }),
      )
    ).accounts;
  }

  /** Login, server, optional protocol/broker tag and type only. Never a password. */
  async addAccount(account: NewAccount & { broker?: string }): Promise<Account> {
    const body: Record<string, unknown> = {
      login: account.login,
      server: account.server.trim(),
      mode: account.mode,
    };
    if (account.broker?.trim()) body.broker = account.broker.trim();
    return (
      await this.authed("/v1/accounts", object({ account: accountDecoder }), {
        method: "POST",
        body,
      })
    ).account;
  }

  /**
   * Where the broker is and how to speak to it, for one of the member's own
   * accounts: what the Android app fetches too. The request carries the
   * account's id and nothing else; the MT5 password never comes here.
   */
  nativeProfile(id: number): Promise<NativeProfileBundle> {
    return this.authed(`/v1/accounts/${seg(id)}/native-profile`, nativeProfileDecoder);
  }

  /**
   * MT5 brokers and the servers each one runs, by broker or server name.
   * Nothing typed: only `suggested`, the brokers to offer first.
   */
  searchMt5Servers(query: string): Promise<Mt5Search> {
    return this.authed(
      `/v1/mt5/servers?q=${encodeURIComponent(query.trim())}`,
      mt5SearchDecoder,
    );
  }

  async removeAccount(id: number): Promise<void> {
    await this.authed(`/v1/accounts/${seg(id)}`, ok, { method: "DELETE" });
  }

  async channels(): Promise<Channel[]> {
    return (
      await this.authed(
        "/v1/channels",
        object({ channels: array(channelDecoder) }),
      )
    ).channels;
  }

  channelRecords(days = 30): Promise<Records> {
    return this.authed(
      `/v1/channels/records?days=${seg(days)}`,
      recordsDecoder,
    );
  }

  /** Newest first: signals before `before` (from the newest when 0). */
  async signalHistory(
    before: number,
    limit: number,
    channel?: number,
  ): Promise<Signal[]> {
    const query =
      `before=${seg(before)}&limit=${seg(limit)}` +
      (channel === undefined ? "" : `&channel=${seg(channel)}`);
    return (await this.authed(`/v1/signals?${query}`, signalPageDecoder))
      .events;
  }

  /** `before`: only bars that open strictly before this unix second. */
  bars(symbol: string, timeframe: string, count: number, before?: number): Promise<Bar[]> {
    return this.authed(
      `/v1/market/bars?symbol=${seg(symbol)}&tf=${seg(timeframe)}&count=${seg(count)}` +
        (before === undefined ? "" : `&before=${seg(before)}`),
      array(barDecoder),
    );
  }

  /** Public read-only live reference bars (no sign-in required; supports XAUUSD, BTCUSD, EURUSD, GBPUSD, USDJPY, NAS100, SP500, GER40). */
  publicBars(symbol: string, timeframe: string, count: number, before?: number): Promise<Bar[]> {
    return request(
      `/v1/public/market/bars?symbol=${seg(symbol)}&tf=${seg(timeframe)}&count=${seg(Math.min(500, count))}` +
        (before === undefined ? "" : `&before=${seg(before)}`),
      array(barDecoder),
    );
  }

  // Public.

  /** The brand's Android app, or null when none is published here. */
  async latestApp(app: string = this.brand): Promise<AppRelease | null> {
    try {
      return await request(
        `/v1/app/${seg(app)}/latest.json`,
        appReleaseDecoder,
      );
    } catch (e) {
      if (e instanceof HubError && e.status === 404) return null;
      throw e;
    }
  }

  /** Same origin as the site, not the address the feed names. */
  get appDownloadPath(): string {
    return `/v1/app/${seg(this.brand)}/app.apk`;
  }
}
