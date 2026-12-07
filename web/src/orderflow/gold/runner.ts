// Gold order flow from the member's own data, into the same store, alignment
// and views the hub's order flow uses. One runner per page; the key is held
// by the connector only while it runs.

import { Aligner } from "../align";
import type { ChartMid } from "../feed";
import { decodeFrame } from "../frames";
import { OrderflowStore } from "../store";
import { DxLinkConnector, type ConnectorDeps, type ConnectorState, type OpenSocket } from "./connector";
import type { GoldCredentials } from "./credentials";
import { loadGoldEngine, type Contract, type GoldEngine } from "./engine";
import { capital, GOLD, rootFor, type CmeMarket } from "./markets";
import type { Timers } from "../stream";

export interface RunnerDeps {
  /** Loads the WASM engine; tests pass the real one or their own. */
  engine: () => Promise<GoldEngine>;
  open?: OpenSocket;
  timers?: Timers;
  now?: () => number;
}

export class GoldRunner {
  readonly store = new OrderflowStore();
  readonly aligner = new Aligner();
  state: ConnectorState = { kind: "stopped" };
  contract: Contract | null = null;
  /** The market this runner shows. Data from another market never reaches its store. */
  market: CmeMarket = GOLD;
  /** What the provider last said, cleared of the key. */
  notice = "";
  broken = 0;
  private connector: DxLinkConnector | null = null;
  private readonly listeners = new Set<() => void>();
  private lastSample = 0;
  private runId = 0;
  private readonly now: () => number;

  constructor(private readonly deps: RunnerDeps, private chartMid: ChartMid = () => null) {
    this.now = deps.now ?? (() => Date.now());
  }

  get running(): boolean { return this.connector !== null; }

  /** Show another market: stop, and clear everything that belonged to the last one. */
  select(market: CmeMarket): void {
    if (market.sym === this.market.sym) return;
    this.disconnect();
    this.market = market;
    this.contract = null;
    this.notice = "";
    this.store.reset();
    this.aligner.clear();
    this.changed();
  }

  async connect(creds: GoldCredentials, market: CmeMarket = this.market): Promise<void> {
    this.disconnect();
    this.select(market);
    const run = ++this.runId;
    this.state = { kind: "connecting" };
    this.notice = "";
    this.changed();
    let engine: GoldEngine;
    try {
      engine = await this.deps.engine();
    } catch {
      if (run === this.runId) { this.state = { kind: "blocked", words: "Order flow needs the latest engine update on this site. Reload the page." }; this.changed(); }
      return;
    }
    if (run !== this.runId) return;
    const deps: ConnectorDeps = { engine, now: this.now, ...(this.deps.open ? { open: this.deps.open } : {}), ...(this.deps.timers ? { timers: this.deps.timers } : {}) };
    const connector = new DxLinkConnector({ ...creds, root: rootFor(market, creds.root) }, {
      contract: (c, meta) => {
        this.contract = c;
        this.store.reset();
        this.aligner.clear();
        this.push([meta]);
      },
      frames: (frames) => this.push(frames),
      state: (s) => {
        this.state = s;
        if (s.kind === "refused" || s.kind === "blocked") this.connector = null;
        this.changed();
      },
      notice: (w) => { this.notice = w; this.changed(); },
      broken: () => { this.broken++; },
    }, deps);
    this.connector = connector;
    connector.start();
  }

  disconnect(): void {
    this.runId++;
    const c = this.connector;
    this.connector = null;
    c?.stop();
    this.state = { kind: "stopped" };
    this.changed();
  }

  setChartMid(fn: ChartMid): void { this.chartMid = fn; }

  offset(): number | null { return this.aligner.offset(this.now()); }

  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private changed(): void { for (const fn of this.listeners) fn(); }

  private push(frames: readonly unknown[]): void {
    let any = false;
    for (const raw of frames) {
      let f;
      try { f = decodeFrame(raw); } catch { this.broken++; continue; }
      if (!f) { this.broken++; continue; }
      this.store.push(f);
      if (f.k === "meta") this.store.push({ k: "backlog_end", sym: f.sym });
      if (f.k === "heat" || f.k === "dom") this.sample();
      any = true;
    }
    if (any) this.changed();
  }

  /** Pair the spot chart's mid with the futures mid, at most once a second. */
  private sample(): void {
    const now = this.now();
    if (now - this.lastSample < 1000) return;
    const meta = this.store.meta, of = this.store.mid(), chart = this.chartMid();
    if (!meta || of === null || !chart || chart.ageMs > 10_000) return;
    this.lastSample = now;
    this.aligner.add(now, chart.mid, of / 10 ** meta.pd);
  }
}

// ---- test connection -----------------------------------------------------------

export type TestResult =
  | { ok: true; contract: Contract; words: string }
  | { ok: false; words: string };

export const TEST_WAIT_MS = 20_000;

/**
 * Connect, wait up to 20 s for the first quote or book, then close. The
 * answer is in plain words and never repeats the key or the address.
 */
export async function testConnection(creds: GoldCredentials, deps: RunnerDeps, contractWords: (c: Contract) => string, market: CmeMarket = GOLD): Promise<TestResult> {
  let engine: GoldEngine;
  try { engine = await deps.engine(); } catch { return { ok: false, words: "Order flow needs the latest engine update on this site. Reload the page." }; }
  const timers = deps.timers ?? { set: (fn: () => void, ms: number) => setTimeout(fn, ms), clear: (h: unknown) => clearTimeout(h as ReturnType<typeof setTimeout>) };
  return new Promise<TestResult>((resolve) => {
    let done = false;
    let contract: Contract | null = null;
    let signedIn = false;
    let reached = false;
    let lastNotice = "";
    const end = (r: TestResult) => {
      if (done) return;
      done = true;
      timers.clear(timer);
      connector.stop();
      resolve(r);
    };
    const connector = new DxLinkConnector({ ...creds, root: rootFor(market, creds.root) }, {
      contract: (c) => { contract = c; },
      frames: (frames) => {
        const book = frames.some((f) => typeof f === "object" && f !== null && (f as { k?: unknown }).k === "dom" && ((f as { bb?: number }).bb ?? 0) > 0);
        if (book && contract) end({ ok: true, contract, words: `Connected. ${capital(market.name)} prices are arriving for ${contractWords(contract)}.` });
      },
      data: () => { if (contract) end({ ok: true, contract, words: `Connected. ${capital(market.name)} prices are arriving for ${contractWords(contract)}.` }); },
      state: (s) => {
        if (s.kind === "signing_in") reached = true;
        if (s.kind === "live") signedIn = true;
        if (s.kind === "refused" || s.kind === "blocked") end({ ok: false, words: s.words });
      },
      notice: (w) => { lastNotice = w; },
    }, { engine, timers, ...(deps.open ? { open: deps.open } : {}), ...(deps.now ? { now: deps.now } : {}) });
    const timer = timers.set(() => {
      if (signedIn) end({ ok: false, words: `Your key was accepted, but no ${market.name} prices arrived within 20 seconds. Check that your subscription includes real-time ${market.sym === GOLD.sym ? "CME" : market.exchange} ${market.name} futures${market.sym === GOLD.sym ? "." : ": each exchange (CME, CBOT, NYMEX, COMEX) is billed separately."}${lastNotice ? ` Your provider said: ${lastNotice}` : ""}` });
      else if (reached) end({ ok: false, words: "Connected to the address, but your provider did not accept the key within 20 seconds. Check the key." });
      else end({ ok: false, words: "Could not reach that address within 20 seconds. Check the address and your internet connection." });
    }, TEST_WAIT_MS);
    connector.start();
  });
}

let shared: GoldRunner | null = null;

/** The one gold runner for this page, so the connection survives moving between screens. */
export function sharedGoldRunner(): GoldRunner {
  shared ??= new GoldRunner({ engine: loadGoldEngine });
  return shared;
}
