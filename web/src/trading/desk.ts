// Everything the site knows about the member's accounts, once: the list, the
// one in use, and how it stands right now. Every page reads it from here.
import { useEffect, useSyncExternalStore } from "react";

import { friendlyError } from "../api/http";
import type { Hub } from "../api/hub";
import { PaperApi } from "../api/paper";
import { paperAsAccount, type DeskAccount } from "../api/paper-desk";
import { executionDecoder, jsonObjectDecoder, newestState, quoteDecoder, stateDecoder, statusDecoder, type CoreState, type Trading } from "../api/trading";
import { useApp } from "../app/context";
import { DeskStore, type DeskLink } from "./desk-store";
import { intentKey, pendingIntent } from "./intent";

/** The Accounts sheet and what it is open at. */
export type AccountsView =
  | { at: "list" }
  | { at: "add" }
  | { at: "mt5" }
  | { at: "other" }
  | { at: "paper"; edit?: number }
  | { at: "manage"; id: number }
  | { at: "login"; id: number }
  | { at: "arm" };
export type Execution = ReturnType<typeof executionDecoder>;
export interface DeskView {
  /** Null while they load. */
  accounts: DeskAccount[] | null;
  /** Why the list did not load, or loaded only in part. */
  problem: string;
  link: DeskLink;
  trading: Trading;
  /** The account behind `trading`, connected or being reconnected. */
  account: DeskAccount | null;
  sheet: AccountsView | null;
}
/** What changes from second to second. Apart, so a price does not redraw every page. */
export interface DeskLive {
  state: CoreState | null;
  execution: Execution | null;
  /** The account's own events are arriving. */
  streaming: boolean;
  /** Why the account could not be read just now. */
  problem: string;
}
const QUIET: DeskLive = { state: null, execution: null, streaming: false, problem: "" };
const REFRESH_MS = 5_000;
type Listener = (event: string, value: unknown) => void;

export class Desk {
  private store: DeskStore;
  private view: DeskView;
  private live: DeskLive = QUIET;
  private readonly viewers = new Set<() => void>();
  private readonly watchers = new Set<() => void>();
  private readonly listeners = new Set<Listener>();
  private member: object | null = null;
  private loading = 0;
  private loop: { trading: Trading; stop: AbortController } | null = null;

  constructor(private readonly hub: Hub, private readonly makeStore: () => DeskStore = () => new DeskStore(hub)) {
    this.store = this.adopt();
    this.view = { accounts: null, problem: "", ...this.store.getView(), account: null, sheet: null };
    hub.session.subscribe(() => this.follow());
  }

  private adopt(): DeskStore {
    const store = this.makeStore();
    store.subscribe(() => { if (this.store === store) this.linked(); });
    return store;
  }

  /** The sign-in this belongs to. A new one starts with nothing of the last one's. */
  private follow(): void {
    if (this.member === null || this.member === this.hub.session.reviewContext) return;
    this.member = null;
    this.loading++;
    this.store.abandon();
    this.store = this.adopt();
    this.stop();
    this.live = QUIET;
    this.set({ accounts: null, problem: "", sheet: null, account: null, ...this.store.getView() });
    this.tell(this.watchers);
    if (this.hub.session.currentUser) this.begin();
  }

  /** Loads the accounts once for this sign-in, and picks up the one last used. */
  begin(): void {
    const member = this.hub.session.reviewContext;
    if (this.member === member) return;
    this.member = member;
    void this.reload().then(() => {
      if (this.member === member && this.view.accounts) return this.store.start(this.view.accounts);
    });
  }

  readonly getView = (): DeskView => this.view;
  readonly getLive = (): DeskLive => this.live;
  readonly subscribe = (changed: () => void) => this.enter(this.viewers, changed);
  readonly watch = (changed: () => void) => this.enter(this.watchers, changed);
  private enter(set: Set<() => void>, changed: () => void): () => void {
    set.add(changed);
    this.run();
    return () => { set.delete(changed); if (!this.viewers.size && !this.watchers.size) this.stop(); };
  }
  private tell(set: Set<() => void>): void { for (const changed of [...set]) changed(); }
  private set(next: Partial<DeskView>): void { this.view = { ...this.view, ...next }; this.tell(this.viewers); }
  private setLive(next: Partial<DeskLive>): void { this.live = { ...this.live, ...next }; this.tell(this.watchers); }

  private linked(): void {
    const { link, trading } = this.store.getView();
    const changed = trading !== this.view.trading;
    if (changed) { this.stop(); this.live = QUIET; }
    this.set({ link, trading, account: link.state === "on" || link.state === "reconnecting" ? link.account : null });
    if (changed) this.tell(this.watchers);
    this.run();
  }

  /** The accounts again, after one was added, changed or removed. */
  async reload(): Promise<DeskAccount[]> {
    const turn = ++this.loading;
    const [mt5, paper] = await Promise.allSettled([this.hub.accounts(), new PaperApi(this.hub).list()]);
    if (turn !== this.loading) return this.view.accounts ?? [];
    const accounts = mt5.status === "fulfilled" || paper.status === "fulfilled"
      ? [...(mt5.status === "fulfilled" ? mt5.value : []), ...(paper.status === "fulfilled" ? paper.value.accounts.map(paperAsAccount) : [])]
      : null;
    const problem = mt5.status === "rejected" ? `Your MT5 accounts did not load: ${friendlyError(mt5.reason)}`
      : paper.status === "rejected" ? `Your paper accounts did not load: ${friendlyError(paper.reason)}` : "";
    this.set({ accounts: accounts ?? this.view.accounts, problem });
    if (accounts && !problem) this.store.refreshed(accounts);
    return this.view.accounts ?? [];
  }

  open(sheet: AccountsView = { at: "list" }): void { this.set({ sheet }); }
  shut(): void { this.set({ sheet: null }); }

  connect(account: DeskAccount, password: string, otp?: string): Promise<void> { return this.store.connect(account, password, otp); }
  usePaper(account: DeskAccount): Promise<void> { return this.store.usePaper(account); }
  disconnect(): void { this.store.disconnect(); }

  /** The account whose order was sent and never answered: the one to log in to first. */
  unanswered(): DeskAccount | null {
    const user = this.hub.session.currentUser?.id ?? 0;
    return this.view.accounts?.find((a) => pendingIntent(intentKey(this.hub.brand, user, a.id))) ?? null;
  }

  /** The account's own events as they come, for a page that draws them. */
  listen(receive: Listener): () => void { this.listeners.add(receive); return () => this.listeners.delete(receive); }

  /** Reads the account now. Fails when it cannot be read, so nothing acts on an old answer. */
  readonly refresh = async (): Promise<CoreState> => {
    const { trading } = this.view;
    const state = await trading.core("/state", stateDecoder);
    if (this.view.trading !== trading) throw new DOMException("Another account was chosen.", "AbortError");
    this.setLive({ state: newestState(this.live.state, state), problem: "" });
    void trading.core("/execution", executionDecoder).catch(() => null)
      .then((execution) => { if (this.view.trading === trading) this.setLive({ execution }); });
    return state;
  };

  /** Arm, disarm, pause and resume all go through here, so every page sees the result. */
  async control(path: "/arm" | "/disarm" | "/execution/pause" | "/execution/resume", body: unknown = {}): Promise<void> {
    await this.view.trading.core(path, jsonObjectDecoder, "POST", body);
    await this.refresh();
  }

  private stop(): void { this.loop?.stop.abort(); this.loop = null; }
  private run(): void {
    const { link, trading } = this.view;
    if (this.loop || link.state !== "on" || (!this.viewers.size && !this.watchers.size)) return;
    const stop = new AbortController(), { signal } = stop;
    this.loop = { trading, stop };
    const failed = (e: unknown) => { if (!signal.aborted) this.setLive({ problem: friendlyError(e) }); };
    const look = () => void this.refresh().catch(failed);
    const timer = setInterval(look, REFRESH_MS);
    let retry: ReturnType<typeof setTimeout> | undefined;
    signal.addEventListener("abort", () => { clearInterval(timer); clearTimeout(retry); }, { once: true });
    let failures = 0;
    const listen = async () => {
      try {
        await this.refresh();
        await trading.events(signal, (name, value) => {
          if (signal.aborted) return;
          failures = 0;
          if (!this.live.streaming) this.setLive({ streaming: true });
          if (name === "tick") {
            const quote = quoteDecoder(value, "tick"), state = this.live.state;
            if (state && (state.quotes[quote.symbol]?.time_ms ?? 0) <= quote.time_ms)
              this.setLive({ state: { ...state, quotes: { ...state.quotes, [quote.symbol]: quote } } });
          } else if (["snapshot", "mutation", "lease", "transport"].includes(name)) look();
          for (const receive of [...this.listeners]) receive(name, value);
        });
      } catch (e) {
        failed(e);
        failures++;
        // Only a login the hub keeps can end without this page knowing.
        if (!signal.aborted && link.hosted)
          void trading.call("/status", statusDecoder).then((s) => { if (!s.connected && !signal.aborted) this.store.ended(); }, () => undefined);
      }
      if (signal.aborted) return;
      this.setLive({ streaming: false });
      retry = setTimeout(() => void listen(), Math.min(15_000, 1_000 * 2 ** failures));
    };
    void listen();
  }
}

const desks = new WeakMap<Hub, Desk>();
export function deskFor(hub: Hub): Desk {
  let desk = desks.get(hub);
  if (!desk) desks.set(hub, (desk = new Desk(hub)));
  return desk;
}

/** The member's accounts and the one in use. Signed out, there are none. */
export function useDesk(): DeskView & { desk: Desk } {
  const { hub, user } = useApp();
  const desk = deskFor(hub), member = user ? hub.session.reviewContext : null;
  useEffect(() => { if (member) desk.begin(); }, [desk, member]);
  const view = useSyncExternalStore(desk.subscribe, desk.getView);
  return { ...view, desk };
}
/** How the account in use stands, moment to moment. */
export function useDeskLive(): DeskLive {
  const desk = deskFor(useApp().hub);
  return useSyncExternalStore(desk.watch, desk.getLive);
}
