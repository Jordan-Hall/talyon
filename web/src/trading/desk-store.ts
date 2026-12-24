// The one account in use on this site. The connection lives here, above the
// pages, so Home, Chart and Trades all show the same account and moving
// between them never logs anyone out.
import type { BrowserDesk, DeskConfigStore } from "../api/browser-desk";
import { array, bool, nullable, num, object, str, unknownValue } from "../api/decode";
import type { Hub } from "../api/hub";
import { HubError, Problem } from "../api/http";
import { BrowserNativeSession, loginFailure } from "../api/native-session";
import { PaperApi } from "../api/paper";
import { paperParts, PaperSession, type DeskAccount } from "../api/paper-desk";
import { jsonObjectDecoder, statusDecoder, Trading } from "../api/trading";
import type { TradingMethod, TradingRuntime } from "../api/trading-worker";
import type { Decoder } from "../api/decode";
import { buildLocalRelayWsUrl, readLocalRelayUrl } from "./local-relay";
import { nativeConnections, type NativeEndpoint } from "./mt5-accounts";

export type DeskLink =
  /** `last` is the account used here before, to offer first. */
  | { state: "off"; last?: number }
  | { state: "connecting"; account: DeskAccount }
  /** `hosted`: the hub itself keeps this login, on sites whose owner has switched that on. */
  | { state: "on"; account: DeskAccount; hosted?: boolean }
  | { state: "reconnecting"; account: DeskAccount }
  /** The connection ended and was not brought back; `words` say why. */
  | { state: "lost"; account: DeskAccount; words: string };
/** Whether what holds this login also runs strategies, Auto signals and trade management. The browser only sends what the member sends. */
export const automates = (link: DeskLink): boolean => link.state === "on" && link.hosted === true;
export type DeskView = { link: DeskLink; trading: Trading };
export type Login = { host: string; port: number; login: string; password: string; profileJson: string; otp?: string; signal: AbortSignal };
/** Opens one login and the engine on top of it. */
export type OpenDesk = (login: Login, account: DeskAccount, armed: boolean) => Promise<BrowserDesk>;
export type OpenPaper = (account: DeskAccount) => Promise<BrowserDesk>;

const configAnswer = object({ config: object({ version: num, settings: jsonObjectDecoder, rulebook: array(unknownValue) }), defaults: (v, p) => (v == null ? {} : jsonObjectDecoder(v, p)) });
const ticketAnswer = object({ ticket: str, path: str });
const RETRY_MS = [1_000, 3_000, 8_000, 20_000, 60_000];

export function accountConfig(hub: Hub, accountId: number): DeskConfigStore {
  const path = accountId < 0 ? `/v1/paper/accounts/${-accountId}/config` : `/v1/accounts/${accountId}/config`;
  return {
    async read() {
      const { config, defaults } = await hub.call(path, configAnswer);
      return { ...config, settings: { ...defaults, ...config.settings } };
    },
    async write(base_version, settings, rulebook) {
      await hub.call(path, unknownValue, { method: "PUT", body: { base_version, settings, rulebook, source: "web" } });
    },
  };
}

const newsAnswer = object({ ok: bool, nearest: nullable(object({ high: nullable(num), any: nullable(num) })) });
/** How near the news is, from the calendar the hub keeps. */
const newsFor = (hub: Hub) => async (symbol: string) => {
  const { ok, nearest } = await hub.call(`/v1/market/calendar?symbol=${encodeURIComponent(symbol)}`, newsAnswer);
  return ok ? nearest : null;
};

/** The real thing: the trader's own encrypted MT5 connection, carried by the hub, which cannot read it. */
export function openNativeDesk(hub: Hub): OpenDesk {
  return async (login, account, armed) => {
    const [{ loadNativeCodec, nativeReadCodec }, { loadDeskRules }, { BrowserDesk }] = await Promise.all([import("../wasm/engines"), import("../wasm/desk"), import("../api/browser-desk")]);
    const [module, rules] = await Promise.all([loadNativeCodec(), loadDeskRules()]);
    const session = await BrowserNativeSession.connect({
      ...login,
      createCodec: (l, p, profile) => nativeReadCodec(module, l, p, profile),
      createDecoder: () => new module.NativeFrameDecoder(),
      tunnelConnect: async (host, port) => {
        const localRelay = readLocalRelayUrl();
        if (localRelay) return buildLocalRelayWsUrl(localRelay, host, port);
        const { path } = await hub.call("/v1/trading/tunnel-ticket", ticketAnswer, { method: "POST", body: { host, port } });
        return `${window.location.protocol === "https:" ? "wss:" : "ws:"}//${window.location.host}${path}`;
      },
    });
    return new BrowserDesk({
      session, rules, armed, news: newsFor(hub), accountId: account.id, config: accountConfig(hub, account.id),
      storageKey: `gd.desk.${hub.brand}.${account.id}`,
      codec: {
        barRequest: (symbol, y, m, d) => module.native_bar_month_request(symbol, y, m, d),
        bars: (body, symbol, frame, offset) => JSON.parse(module.native_chart_bars_json(body, symbol, frame, offset)),
        dealRequest: (from, to) => module.native_deal_history_request(from, to),
        deals: (body) => module.native_deal_history_json(body),
      },
    });
  };
}

/** A paper account, kept and filled by the hub, behind the same engine. Pretend money needs no arming. */
export function openPaperDesk(hub: Hub): OpenPaper {
  return async (account) => {
    const [{ loadDeskRules }, { BrowserDesk }] = await Promise.all([import("../wasm/desk"), import("../api/browser-desk")]);
    const rules = await loadDeskRules();
    const session = await PaperSession.open(-account.id, { api: new PaperApi(hub) });
    return new BrowserDesk({ ...paperParts(session, hub), rules, armed: true, paper: true, news: newsFor(hub), accountId: account.id, config: accountConfig(hub, account.id), storageKey: `gd.desk.${hub.brand}.${account.id}` });
  };
}

/** Why a login failed, without blaming the password for what it did not do. */
export function loginProblem(error: unknown, server: string): string {
  if (error instanceof HubError)
    return error.status === 404
      ? `No MT5 server called ${server} was found. Remove this account and add it again, picking its server from the list.`
      : `Could not reach ${server}: ${error.message}`;
  switch (loginFailure(error)) {
    case "unreachable": return `${server} did not answer. The broker may be down for maintenance. Try again in a few minutes.`;
    case "account": return `${server} accepted the login, but the account could not be opened here. Try the app, or log in again later.`;
    case "refused": return "Could not log in. Check the MT5 password and try again.";
    default: return error instanceof Problem ? error.message : "Could not log in. Try again in a moment.";
  }
}

export class DeskStore implements TradingRuntime {
  private view: DeskView;
  private readonly observers = new Set<() => void>();
  private desk: BrowserDesk | null = null;
  /** Everything belonging to the login in hand; ended by logging out or switching. */
  private life: AbortController | null = null;
  private hubLogins = false;
  /** The hub ending a login it kept; the next one waits for it. */
  private leaving: Promise<unknown> = Promise.resolve();
  constructor(private readonly hub: Hub, private readonly open: OpenDesk = openNativeDesk(hub), private readonly wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms)), private readonly paper: OpenPaper = openPaperDesk(hub)) {
    this.view = { link: { state: "off" }, trading: new Trading(hub) };
  }

  // Which account was used last on this device, for each member.
  private get lastKey(): string { return `gd.desk.last.${this.hub.brand}.${this.hub.session.currentUser?.id ?? 0}`; }
  private note(id: number): void { try { localStorage.setItem(this.lastKey, String(id)); } catch { /* It is only a convenience. */ } }

  /** Picks up where this device left off: a login the hub keeps, or a paper account. MT5 always asks for its password. */
  async start(accounts: DeskAccount[]): Promise<void> {
    const untouched = () => this.view.link.state === "off";
    const status = await new Trading(this.hub).call("/status", statusDecoder).catch(() => null);
    this.hubLogins = !!status && status.server_trading_enabled !== false;
    if (!untouched()) return;
    const kept = status?.connected ? accounts.find((a) => a.id === status.account_id) : undefined;
    if (kept) { this.show({ state: "on", account: kept, hosted: true }); return; }
    const last = accounts.find((a) => String(a.id) === localStorage.getItem(this.lastKey));
    if (last?.paper) await this.usePaper(last).catch(() => undefined);
    else if (last) this.show({ state: "off", last: last.id });
  }

  /** Opens a paper account, leaving the one in use. */
  async usePaper(account: DeskAccount): Promise<void> {
    this.disconnect();
    const life = (this.life = new AbortController());
    this.show({ state: "connecting", account });
    try {
      const desk = await this.paper(account);
      if (life.signal.aborted) { desk.close(); throw new DOMException("Another account was chosen.", "AbortError"); }
      this.desk = desk;
      this.note(account.id);
      this.show({ state: "on", account });
    } catch (error) {
      if (this.life === life) { this.life = null; this.show({ state: "off" }); }
      throw error;
    }
  }

  /** Paper accounts were changed: the one in use takes its new name and limits. */
  refreshed(accounts: DeskAccount[]): void {
    const { link } = this.view;
    if (link.state !== "on") return;
    const now = accounts.find((a) => a.id === link.account.id);
    if (now) this.show({ ...link, account: now });
    else if (link.account.paper) this.disconnect();
  }

  /** The hub says the login it kept has ended. */
  ended(): void {
    const { link } = this.view;
    if (link.state === "on" && link.hosted) this.lose(link.account, "The connection to your broker ended. Log in again.");
  }
  readonly getView = (): DeskView => this.view;
  readonly subscribe = (changed: () => void): (() => void) => { this.observers.add(changed); return () => this.observers.delete(changed); };
  private show(link: DeskLink): void {
    const own = (l: DeskLink) => (l.state === "on" || l.state === "reconnecting" ? l.account.id : 0);
    // A new client only when the account behind it changes: a dropped line does not restart the pages.
    const trading = own(link) === own(this.view.link) ? this.view.trading : own(link) && !(link.state === "on" && link.hosted) ? new Trading(this.hub, this) : new Trading(this.hub);
    this.view = { link, trading };
    for (const changed of [...this.observers]) changed();
  }

  /** The broker's access points in turn. Only one that never got as far as the password is passed over. */
  private async dial(points: NativeEndpoint[], account: DeskAccount, secret: { password: string; otp?: string }, signal: AbortSignal, armed: boolean): Promise<BrowserDesk> {
    let last: unknown;
    for (const point of points) {
      try { return await this.open({ ...point, ...secret, login: String(account.login), signal }, account, armed); }
      catch (error) { last = error; if (signal.aborted || loginFailure(error) !== "unreachable") throw error; }
    }
    throw last;
  }

  /** Logs in to one account, leaving the one in use. The password is held in this tab's memory only, to pick up a dropped line. */
  async connect(account: DeskAccount, password: string, otp?: string): Promise<void> {
    this.disconnect();
    const life = (this.life = new AbortController()), { signal } = life;
    this.show({ state: "connecting", account });
    try {
      if (this.hubLogins && !otp) {
        const client = new Trading(this.hub);
        await this.leaving;
        await client.call("/connect", jsonObjectDecoder, "POST", { account_id: account.id, password, transport: "native" });
        if (signal.aborted) return;
        this.note(account.id);
        this.show({ state: "on", account, hosted: true });
        void client.ensureRecommendedChannels().catch(() => undefined);
        return;
      }
      const points = nativeConnections(await this.hub.nativeProfile(account.id));
      const desk = await this.dial(points, account, { password, ...(otp ? { otp } : {}) }, signal, false);
      if (signal.aborted) { desk.close(); throw new DOMException("The login was cancelled.", "AbortError"); }
      this.use(desk, account, points, otp ? null : password, signal);
    } catch (error) {
      if (this.life === life) { this.life = null; life.abort(); this.show({ state: "off" }); }
      throw error;
    }
  }

  private use(desk: BrowserDesk, account: DeskAccount, points: NativeEndpoint[], password: string | null, signal: AbortSignal): void {
    this.desk = desk;
    this.note(account.id);
    desk.onClosed = () => {
      if (this.desk !== desk || signal.aborted) return;
      this.desk = null;
      if (password === null) { this.lose(account, "The connection to your broker dropped. Log in again."); return; }
      this.show({ state: "reconnecting", account });
      void this.reconnect(account, points, password, signal, desk.isArmed);
    };
    this.show({ state: "on", account });
  }
  private lose(account: DeskAccount, words: string): void {
    this.life?.abort(); this.life = null;
    this.show({ state: "lost", account, words });
  }
  private async reconnect(account: DeskAccount, points: NativeEndpoint[], password: string, signal: AbortSignal, armed: boolean): Promise<void> {
    for (const ms of RETRY_MS) {
      await this.wait(ms);
      if (signal.aborted) return;
      try {
        const desk = await this.dial(points, account, { password }, signal, armed);
        if (signal.aborted) { desk.close(); return; }
        this.use(desk, account, points, password, signal);
        return;
      } catch (error) {
        if (signal.aborted) return;
        // A refused login is never tried twice: that can lock the account.
        if (loginFailure(error) === "refused") { this.lose(account, "Your broker refused to log you back in. Check the MT5 password and log in again."); return; }
      }
    }
    this.lose(account, "The connection to your broker dropped and could not be brought back. Log in again.");
  }

  disconnect(): void {
    const { link } = this.view;
    if (link.state === "on" && link.hosted) this.leaving = new Trading(this.hub).call("/disconnect", jsonObjectDecoder, "POST", {}).catch(() => undefined);
    const desk = this.desk;
    this.desk = null;
    this.life?.abort(); this.life = null;
    desk?.close();
    if (this.view.link.state !== "off") this.show({ state: "off" });
  }

  /** The sign-in has ended: close what this page holds, and ask the hub for nothing in the next member's name. */
  abandon(): void {
    this.observers.clear();
    this.life?.abort(); this.life = null;
    this.desk?.close(); this.desk = null;
  }

  // The pages' requests, for whichever connection is up now.
  async request<T>(path: string, decoder: Decoder<T>, method: TradingMethod, body?: unknown): Promise<T> {
    if (path === "/disconnect") { this.disconnect(); return decoder({ ok: true }, "$"); }
    if (this.desk) return this.desk.request(path, decoder, method, body);
    const { link } = this.view;
    if (path === "/status") return decoder({ connected: link.state === "reconnecting", account_id: link.state === "reconnecting" ? link.account.id : null, transport: "mt5-native", server_trading_enabled: true }, "$");
    throw new Problem(link.state === "reconnecting" ? "Reconnecting to your broker…" : "Your broker is not connected. Log in again.");
  }
  events(signal: AbortSignal, receive: (event: string, value: unknown) => void): Promise<void> {
    return this.desk ? this.desk.events(signal, receive) : Promise.reject(new Problem("Reconnecting to your broker…"));
  }
}
