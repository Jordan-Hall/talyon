/**
 * On-Device Browser WASM & Mobile WebView Runtime for Talyon Edge AI v9.2:
 *   1. System-1 Decision AI (`Nexus v9.2 Standalone Edge` intraday/daily + `Nexus v6` SIMD + `Nexus-MoE Router` + AI Dynamic Exit + Portfolio Heat)
 *   2. 5 Non-Decision AI Models (`MacroRegime`, `TiltGuard`, `TailRisk`, `ExecCost`, `NewsPulse v2`)
 *   3. Local Chat LLM (`TradeLM v9.2 RLVR` — Subword BPE + Per-Row INT8 + O(T) KV-Cache, CTX=256)
 *
 * Features automatic lazy loading of `/models/manifest.json`, `/models/nexus_router.json`,
 * `/models/nexus_v92_{intraday,daily}.json`, `/models/trade_lm.json`, `/models/{macro_regime,tilt_guard,tail_risk,exec_cost,news_pulse}.json`,
 * and verified `/models/markets/<SYM>.json` with persistent CacheStorage + IndexedDB offline caching
 * so Browser & Mobile WebView users get instant offline Edge AI with ZERO external API keys.
 */
import type { PriceRange } from '../chart/priceRange';
import type { AiPromptIntent } from '../api/ai';
import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

export type EdgeV9Track = 'intraday' | 'daily';

export type EdgeAuxModelKind =
  | 'macro_regime'
  | 'tilt_guard'
  | 'tail_risk'
  | 'exec_cost'
  | 'news_pulse';

export interface EdgeModelDescriptor {
  url: string;
  format?: string;
  feat_dim?: number;
  seq_len?: number;
}

export interface EdgeAiManifest {
  version: string;
  router: string;
  trade_lm: string;
  nexus_v92?: {
    intraday?: string;
    daily?: string;
  };
  nexus_edge?: {
    intraday?: EdgeModelDescriptor;
    daily?: EdgeModelDescriptor;
  };
  non_decision_ai?: Partial<Record<EdgeAuxModelKind, string>> & Record<string, string | undefined>;
  ranker?: string;
  l2_hft?: string;
  verified_markets: string[];
  verified_futures_equities?: string[];
}

export interface EdgeAiStatus {
  loaded_markets: string[];
  v9_tracks?: string[];
  aux_models?: string[];
  trade_lm: {
    loaded: boolean;
    version?: number;
    vocab?: number;
    bpe?: boolean;
    loops?: number;
    engram_size?: number;
    controller_accuracy?: number;
    domain_accuracy?: number;
  };
  router?: {
    loaded: boolean;
    version?: string;
    num_experts?: number;
    hidden_dim?: number;
  };
}

export interface EdgeAiBar {
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

export interface EdgeAiDecision {
  symbol: string;
  model_name: string;
  action: 'BUY' | 'SELL' | 'WAIT';
  probs: [number, number, number];
  pred_vol: number;
  loops_used: number;
  control_state: string;
  evidence_pass: boolean;
  evidence_status: string;
  evidence_reason: string;
}

export interface EdgeV9Decision {
  symbol: string;
  track: string;
  version: string;
  model_name: string;
  action: 'BUY' | 'SELL' | 'WAIT';
  probs: [number, number, number];
  logits: [number, number, number];
  confidence: number;
  entry_thr: number;
  entry_gap: number;
  atr14: number;
  spr_atr: number;
  features: number[];
}

export interface EdgeMacroRegimeInput {
  vix_level: number;
  vix_z60: number;
  vix_chg5: number;
  yield_curve_10y2y: number;
  dgs10_chg20: number;
  dgs2_chg20: number;
  fed_minus_10y: number;
  unemp_chg60: number;
}

export interface EdgeMacroRegimeOutput {
  regime: string;
  probs: [number, number, number, number];
  heat_multiplier: number;
  model_name: string;
}

export interface EdgeTiltGuardInput {
  loss_streak: number;
  mins_since_last_loss: number;
  lot_escalation_ratio: number;
  sl_widened_count: number;
  trades_last_2h: number;
  daily_dd_pct: number;
  off_session: boolean;
  recent_wr_10: number;
}

export interface EdgeTiltGuardOutput {
  tilt_prob: number;
  level: string;
  recommended_cooldown_mins: number;
  size_cap_mult: number;
  reason: string;
}

export interface EdgeTailRiskInput {
  rv5: number;
  rv20: number;
  rv60: number;
  corr_spy_qqq: number;
  corr_spy_gld: number;
  vix_level: number;
  vix_chg5: number;
  yield_curve_10y2y: number;
  dd20_pct: number;
}

export interface EdgeTailRiskOutput {
  tail_stress_prob: number;
  predicted_5d_worst_drop_pct: number;
  correlation_uplift: number;
  portfolio_heat_scale: number;
}

export interface EdgeExecCostInput {
  hour_utc: number;
  spread_to_atr: number;
  bar_range_z: number;
  vol_z: number;
  tick_rate_z: number;
  spread_z: number;
  h1_range_z: number;
}

export interface EdgeExecCostOutput {
  style: string;
  probs: [number, number, number];
}

export interface EdgeNewsPulseOutput {
  sentiment: 'bullish' | 'bearish' | 'neutral' | string;
  p_bullish: number;
  p_bearish: number;
  p_neutral: number;
  vol_shock_prob: number;
  half_life_hours: number;
}

export interface EdgeLmReply {
  reply: string;
  version: number;
  vocab: number;
  bpe: boolean;
  int8_quantized: boolean;
}

export interface EdgeAiBootReport {
  manifest: EdgeAiManifest;
  routerLoaded: boolean;
  tradeLmLoaded: boolean;
  loadedMarkets: string[];
  loadedV9Tracks: string[];
  loadedAuxModels: string[];
  cacheBackend: 'cache-storage' | 'indexeddb' | 'memory';
}

export interface EdgeAiOpenPosition {
  is_long: boolean;
  entry_price: number;
  current_price: number;
  stop_loss: number;
  take_profit: number;
  initial_risk: number;
  bar_scale: number;
  bars_held: number;
  max_horizon_bars: number;
  max_favorable_r: number;
  max_adverse_r: number;
  entry_prob: number;
  current_spread?: number;
  l2_toxicity?: number;
  l2_lean?: number;
  lots?: number;
  lot_step?: number;
  partial_taken?: boolean;
}

export interface EdgeAiOpenRiskLeg {
  symbol: string;
  is_long: boolean;
  risk_pct: number;
}

const CACHE_PREFIX = 'talyon-edge-models-';
const IDB_NAME = 'talyon-edge-models-db';
const IDB_STORE = 'assets';
const MANIFEST_URL = '/models/manifest.json';

const memoryCache = new Map<string, string>();
let manifestPromise: Promise<EdgeAiManifest> | null = null;
let bootPromise: Promise<EdgeAiBootReport> | null = null;
let routerPromise: Promise<void> | null = null;
let tradeLmPromise: Promise<void> | null = null;
const marketPromises = new Map<string, Promise<boolean>>();
const v9Promises = new Map<string, Promise<boolean>>();
const auxPromises = new Map<string, Promise<boolean>>();
let lastCacheBackend: 'cache-storage' | 'indexeddb' | 'memory' = 'memory';

export function normalizeEdgeSymbol(symbol: string): string {
  return symbol.trim().toUpperCase().replace(/=/g, '_');
}

function hasCacheStorage(): boolean {
  return typeof globalThis.caches !== 'undefined' && typeof globalThis.caches.open === 'function';
}

function hasIndexedDb(): boolean {
  return typeof globalThis.indexedDB !== 'undefined' && typeof globalThis.indexedDB.open === 'function';
}

function openIdb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = globalThis.indexedDB.open(IDB_NAME, 1);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(IDB_STORE)) {
        db.createObjectStore(IDB_STORE);
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error('IndexedDB open failed'));
  });
}

async function idbGet(key: string): Promise<string | null> {
  if (!hasIndexedDb()) return null;
  try {
    const db = await openIdb();
    return await new Promise<string | null>((resolve) => {
      const tx = db.transaction(IDB_STORE, 'readonly');
      const req = tx.objectStore(IDB_STORE).get(key);
      req.onsuccess = () => resolve(typeof req.result === 'string' ? req.result : null);
      req.onerror = () => resolve(null);
    });
  } catch {
    return null;
  }
}

async function idbPut(key: string, value: string): Promise<boolean> {
  if (!hasIndexedDb()) return false;
  try {
    const db = await openIdb();
    return await new Promise<boolean>((resolve) => {
      const tx = db.transaction(IDB_STORE, 'readwrite');
      tx.objectStore(IDB_STORE).put(value, key);
      tx.oncomplete = () => resolve(true);
      tx.onerror = () => resolve(false);
    });
  } catch {
    return false;
  }
}

async function readCachedAsset(version: string, url: string): Promise<string | null> {
  const key = `${version}::${url}`;
  const mem = memoryCache.get(key);
  if (mem !== undefined) return mem;

  if (hasCacheStorage()) {
    try {
      const cache = await globalThis.caches.open(`${CACHE_PREFIX}${version}`);
      const hit = await cache.match(url);
      if (hit) {
        const text = await hit.text();
        memoryCache.set(key, text);
        lastCacheBackend = 'cache-storage';
        return text;
      }
    } catch {
      // Fall through to IndexedDB / network in restricted WebViews.
    }
  }

  const idbHit = await idbGet(key);
  if (idbHit !== null) {
    memoryCache.set(key, idbHit);
    lastCacheBackend = 'indexeddb';
    return idbHit;
  }
  return null;
}

async function writeCachedAsset(version: string, url: string, text: string): Promise<void> {
  const key = `${version}::${url}`;
  memoryCache.set(key, text);

  if (hasCacheStorage()) {
    try {
      const cache = await globalThis.caches.open(`${CACHE_PREFIX}${version}`);
      await cache.put(
        url,
        new Response(text, {
          headers: { 'content-type': 'application/json; charset=utf-8' },
        }),
      );
      lastCacheBackend = 'cache-storage';
      return;
    } catch {
      // Fall through to IndexedDB.
    }
  }

  if (await idbPut(key, text)) {
    lastCacheBackend = 'indexeddb';
  }
}

async function fetchModelAsset(version: string, url: string): Promise<string> {
  const cached = await readCachedAsset(version, url);
  if (cached !== null) return cached;

  const res = await fetch(url, { cache: 'force-cache' });
  if (!res.ok) {
    throw new Problem(`Could not load Edge AI model asset ${url} (HTTP ${res.status}).`);
  }
  const text = await res.text();
  await writeCachedAsset(version, url, text);
  return text;
}

async function callEdgeAi<T>(payload: Record<string, unknown>): Promise<T> {
  const mod = await loadExecutionPolicy();
  const fn = (mod as Record<string, unknown>).evaluate_edge_ai;
  if (typeof fn !== 'function') {
    throw new Problem('On-device Edge AI WASM export (evaluate_edge_ai) is not available in this build.');
  }
  const raw = (fn as (input: string) => string)(JSON.stringify(payload));
  const parsed = JSON.parse(raw) as { ok: boolean; result?: T; error?: string };
  if (!parsed.ok || parsed.result === undefined) {
    throw new Problem(parsed.error ?? 'On-device Edge AI call failed.');
  }
  return parsed.result;
}

export function edgeAiStatus(): Promise<EdgeAiStatus> {
  return callEdgeAi<EdgeAiStatus>({ op: 'status' });
}

export function loadEdgeMarketModel(symbol: string, modelJson: string) {
  return callEdgeAi<{
    symbol: string;
    model_name: string;
    feat_dim: number;
    simd_f32_compiled: boolean;
    evidence_pass: boolean;
    evidence_status: string;
    evidence_reason: string;
  }>({ op: 'load_market_model', symbol, model_json: modelJson });
}

export function loadEdgeTradeLm(modelJson: string) {
  return callEdgeAi<{
    version: number;
    vocab: number;
    bpe: boolean;
    int8_quantized: boolean;
  }>({ op: 'load_trade_lm', model_json: modelJson });
}

export function loadEdgeRouter(routerJson: string) {
  return callEdgeAi<{ version: string; num_experts: number; hidden_dim?: number }>({
    op: 'load_router',
    router_json: routerJson,
  });
}

export function loadEdgeV9Model(track: EdgeV9Track, modelJson: string) {
  return callEdgeAi<{
    track: string;
    version: string;
    model_name: string;
    feat_dim: number;
    hidden_dim: number;
    student_params: number;
    entry_thr: number;
    entry_gap: number;
  }>({
    op: 'load_v9_model',
    track,
    model_json: modelJson,
  });
}

export function loadEdgeAuxModel(kind: EdgeAuxModelKind | string, modelJson: string) {
  return callEdgeAi<{ kind: string; model_name: string }>({
    op: 'load_aux_model',
    kind,
    model_json: modelJson,
  });
}

/**
 * Fetch `/models/manifest.json` (with offline cache fallback if the device is offline).
 */
export function fetchEdgeManifest(basePath = ''): Promise<EdgeAiManifest> {
  if (!manifestPromise) {
    const url = `${basePath}${MANIFEST_URL}`;
    manifestPromise = (async () => {
      try {
        const res = await fetch(url, { cache: 'no-cache' });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const text = await res.text();
        const parsed = JSON.parse(text) as EdgeAiManifest;
        await writeCachedAsset('manifest', url, text);
        return parsed;
      } catch (err) {
        const cached = await readCachedAsset('manifest', url);
        if (cached) return JSON.parse(cached) as EdgeAiManifest;
        manifestPromise = null;
        throw new Problem(
          err instanceof Error ? `Edge AI manifest unavailable: ${err.message}` : 'Edge AI manifest unavailable.',
        );
      }
    })();
  }
  return manifestPromise;
}

/** Ensure `nexus_router.json` is fetched/cached and loaded into WASM. */
export async function ensureEdgeRouter(basePath = ''): Promise<void> {
  const st = await edgeAiStatus();
  if (st.router?.loaded) return;
  if (!routerPromise) {
    routerPromise = (async () => {
      const manifest = await fetchEdgeManifest(basePath);
      const raw = await fetchModelAsset(manifest.version, `${basePath}${manifest.router}`);
      await loadEdgeRouter(raw);
    })().catch((err) => {
      routerPromise = null;
      throw err;
    });
  }
  await routerPromise;
}

/** Ensure `trade_lm.json` (1.54 MB INT8 BPE) is fetched/cached and loaded into WASM. */
export async function ensureEdgeTradeLm(basePath = ''): Promise<void> {
  const st = await edgeAiStatus();
  if (st.trade_lm.loaded) return;
  if (!tradeLmPromise) {
    tradeLmPromise = (async () => {
      const manifest = await fetchEdgeManifest(basePath);
      const raw = await fetchModelAsset(manifest.version, `${basePath}${manifest.trade_lm}`);
      await loadEdgeTradeLm(raw);
    })().catch((err) => {
      tradeLmPromise = null;
      throw err;
    });
  }
  await tradeLmPromise;
}

/**
 * Lazy-load a verified per-market or daily futures/equity model into WASM if present in `manifest.json`.
 * Returns `true` when loaded (or already loaded), `false` if the symbol has no bundled model asset.
 */
export async function ensureEdgeMarketModel(symbol: string, basePath = ''): Promise<boolean> {
  const norm = normalizeEdgeSymbol(symbol);
  const st = await edgeAiStatus();
  if (st.loaded_markets.includes(norm)) return true;

  const existing = marketPromises.get(norm);
  if (existing) return existing;

  const task = (async () => {
    const manifest = await fetchEdgeManifest(basePath);
    let relPath: string | null = null;
    if (manifest.verified_markets.includes(norm)) {
      relPath = `/models/markets/${norm}.json`;
    } else if (manifest.verified_futures_equities?.includes(norm)) {
      relPath = `/models/futures/${norm}.json`;
    }
    if (!relPath) return false;
    const raw = await fetchModelAsset(manifest.version, `${basePath}${relPath}`);
    await loadEdgeMarketModel(norm, raw);
    return true;
  })().catch((err) => {
    marketPromises.delete(norm);
    throw err;
  });

  marketPromises.set(norm, task);
  return task;
}

/** Ensure Nexus v9.2 Standalone Edge weights (`intraday` or `daily`) are cached and loaded into WASM. */
export async function ensureEdgeV9Model(track: EdgeV9Track = 'intraday', basePath = ''): Promise<boolean> {
  const key: EdgeV9Track = track === 'daily' ? 'daily' : 'intraday';
  const st = await edgeAiStatus();
  if (st.v9_tracks?.includes(key)) return true;

  const existing = v9Promises.get(key);
  if (existing) return existing;

  const task = (async () => {
    const manifest = await fetchEdgeManifest(basePath);
    const relPath =
      manifest.nexus_edge?.[key]?.url ??
      manifest.nexus_v92?.[key] ??
      (key === 'daily' ? '/models/nexus_v92_daily.json' : '/models/nexus_v92_intraday.json');
    const raw = await fetchModelAsset(manifest.version, `${basePath}${relPath}`);
    await loadEdgeV9Model(key, raw);
    return true;
  })().catch((err) => {
    v9Promises.delete(key);
    throw err;
  });

  v9Promises.set(key, task);
  return task;
}

/** Ensure one of Talyon's 5 Non-Decision AI models (`macro_regime`, `tilt_guard`, `tail_risk`, `exec_cost`, `news_pulse`) is loaded into WASM. */
export async function ensureEdgeAuxModel(kind: EdgeAuxModelKind, basePath = ''): Promise<boolean> {
  const st = await edgeAiStatus();
  if (st.aux_models?.includes(kind)) return true;

  const existing = auxPromises.get(kind);
  if (existing) return existing;

  const task = (async () => {
    const manifest = await fetchEdgeManifest(basePath);
    const relPath = manifest.non_decision_ai?.[kind];
    if (!relPath) return false;
    const raw = await fetchModelAsset(manifest.version, `${basePath}${relPath}`);
    await loadEdgeAuxModel(kind, raw);
    return true;
  })().catch((err) => {
    auxPromises.delete(kind);
    throw err;
  });

  auxPromises.set(kind, task);
  return task;
}

/** Ensure all Non-Decision AI models listed in `manifest.non_decision_ai` are cached and loaded into WASM. */
export async function ensureEdgeAuxModels(basePath = ''): Promise<string[]> {
  const manifest = await fetchEdgeManifest(basePath);
  const kinds = Object.keys(manifest.non_decision_ai ?? {}) as EdgeAuxModelKind[];
  await Promise.all(kinds.map((k) => ensureEdgeAuxModel(k, basePath).catch(() => false)));
  const st = await edgeAiStatus();
  return st.aux_models ?? [];
}

/**
 * Automatic Edge AI PWA/WASM boot: lazily loads manifest, `Nexus-MoE Router`, `TradeLM v9.2`,
 * `Nexus v9.2 Standalone Edge` (`intraday` + `daily`), and the 5 Non-Decision AI models
 * (plus any optional `preloadMarkets`) with CacheStorage / IndexedDB offline caching.
 */
export async function bootEdgeAi(options?: {
  preloadMarkets?: string[];
  basePath?: string;
}): Promise<EdgeAiBootReport> {
  const basePath = options?.basePath ?? '';
  if (!bootPromise) {
    bootPromise = (async () => {
      const manifest = await fetchEdgeManifest(basePath);
      await Promise.all([
        ensureEdgeRouter(basePath),
        ensureEdgeTradeLm(basePath),
        ensureEdgeV9Model('intraday', basePath).catch(() => false),
        ensureEdgeV9Model('daily', basePath).catch(() => false),
        ensureEdgeAuxModels(basePath).catch(() => []),
      ]);
      const st = await edgeAiStatus();
      return {
        manifest,
        routerLoaded: Boolean(st.router?.loaded),
        tradeLmLoaded: Boolean(st.trade_lm.loaded),
        loadedMarkets: st.loaded_markets,
        loadedV9Tracks: st.v9_tracks ?? [],
        loadedAuxModels: st.aux_models ?? [],
        cacheBackend: lastCacheBackend,
      };
    })().catch((err) => {
      bootPromise = null;
      throw err;
    });
  }
  const baseReport = await bootPromise;
  if (options?.preloadMarkets?.length) {
    await Promise.all(options.preloadMarkets.map((s) => ensureEdgeMarketModel(s, basePath).catch(() => false)));
    const st = await edgeAiStatus();
    return {
      ...baseReport,
      loadedMarkets: st.loaded_markets,
      loadedV9Tracks: st.v9_tracks ?? baseReport.loadedV9Tracks,
      loadedAuxModels: st.aux_models ?? baseReport.loadedAuxModels,
      cacheBackend: lastCacheBackend,
    };
  }
  return baseReport;
}

/** Reset lazy-loader memoization (intended for unit tests). */
export function resetEdgeAiLoaderState(): void {
  memoryCache.clear();
  manifestPromise = null;
  bootPromise = null;
  routerPromise = null;
  tradeLmPromise = null;
  marketPromises.clear();
  v9Promises.clear();
  auxPromises.clear();
  lastCacheBackend = 'memory';
}

/** Score >= 60 closed OHLCV bars locally on-device with Nexus v9.2 Standalone Edge (`intraday` or `daily`). */
export async function decideV9BarsOnDevice(params: {
  symbol: string;
  bars: EdgeAiBar[];
  track?: EdgeV9Track;
  cost_atr?: number;
  spread?: number;
  autoLoad?: boolean;
}): Promise<EdgeV9Decision> {
  const { autoLoad = true, track = 'intraday', ...rest } = params;
  if (autoLoad) {
    await ensureEdgeV9Model(track);
  }
  return callEdgeAi<EdgeV9Decision>({ op: 'decide_v9_bars', track, ...rest });
}

export async function evaluateMacroRegimeOnDevice(
  input: EdgeMacroRegimeInput,
  autoLoad = true,
): Promise<EdgeMacroRegimeOutput> {
  if (autoLoad) await ensureEdgeAuxModel('macro_regime').catch(() => false);
  return callEdgeAi<EdgeMacroRegimeOutput>({ op: 'evaluate_macro_regime', input });
}

export async function evaluateTiltOnDevice(
  input: EdgeTiltGuardInput,
  autoLoad = true,
): Promise<EdgeTiltGuardOutput> {
  if (autoLoad) await ensureEdgeAuxModel('tilt_guard').catch(() => false);
  return callEdgeAi<EdgeTiltGuardOutput>({ op: 'evaluate_tilt', input });
}

export async function evaluateTailRiskOnDevice(
  input: EdgeTailRiskInput,
  autoLoad = true,
): Promise<EdgeTailRiskOutput> {
  if (autoLoad) await ensureEdgeAuxModel('tail_risk').catch(() => false);
  return callEdgeAi<EdgeTailRiskOutput>({ op: 'evaluate_tail_risk', input });
}

export async function evaluateExecCostOnDevice(
  input: EdgeExecCostInput,
  autoLoad = true,
): Promise<EdgeExecCostOutput> {
  if (autoLoad) await ensureEdgeAuxModel('exec_cost').catch(() => false);
  return callEdgeAi<EdgeExecCostOutput>({ op: 'evaluate_exec_cost', input });
}

export async function scoreNewsPulseOnDevice(
  headline: string,
  autoLoad = true,
): Promise<EdgeNewsPulseOutput> {
  if (autoLoad) await ensureEdgeAuxModel('news_pulse').catch(() => false);
  return callEdgeAi<EdgeNewsPulseOutput>({ op: 'score_news_pulse', headline });
}

export async function decideBarsOnDevice(params: {
  symbol: string;
  bars: EdgeAiBar[];
  peer1_bars?: EdgeAiBar[];
  peer2_bars?: EdgeAiBar[];
  vix_z_lag1?: number;
  tnx_ret5_lag1?: number;
  autoLoad?: boolean;
}): Promise<EdgeAiDecision> {
  const { autoLoad = true, ...rest } = params;
  if (autoLoad) {
    await ensureEdgeMarketModel(rest.symbol).catch(() => false);
  }
  return callEdgeAi<EdgeAiDecision>({ op: 'decide_bars', ...rest });
}

export interface EdgeTfSnapshot {
  timeframe: string;
  bias: 'up' | 'down' | 'flat';
  ema: number;
  rsi: number;
  high: number;
  low: number;
}

export interface EdgeSideEstimate {
  side: 'BUY' | 'SELL';
  entry: number;
  stop_loss: number;
  take_profit: number;
  rr: number;
  aligned: boolean;
  kind: 'with_trend' | 'counter_trend' | 'breakout';
}

export interface EdgeMtfEstimate {
  timeframes: EdgeTfSnapshot[];
  bias: 'BUY' | 'SELL' | 'MIXED';
  aligned_count: number;
  total_timeframes: number;
  buy: EdgeSideEstimate;
  sell: EdgeSideEstimate;
}

export interface EdgeAnswer {
  intent: AiPromptIntent;
  topic: string;
  answer: string;
  /** How old the prices are, "about 12 hours ago". Null when they are live. */
  as_of?: string | null;
  lines: { id: string; price: number; label: string; color: string; dashed: boolean }[];
  estimate?: EdgeMtfEstimate | null;
}

/** Whether the range may be shown at all. */
export function priceRangeOn(): Promise<boolean> {
  return callEdgeAi<boolean>({ op: 'price_range_on' });
}

/** The range from candles given here. `check` answers while it is off, for the test that every app gives the same numbers. */
export function priceRangeOnDevice(ask: {
  symbol: string; timeframe: string; hours: number; bars: EdgeAiBar[]; now: number; price_age_secs?: number | null; check?: boolean;
}): Promise<PriceRange> {
  return callEdgeAi<PriceRange>({ op: 'price_range', ...ask });
}

/** The answer every app gives to a question, from the shared core. It never says buy or sell. */
export function answerQuestionOnDevice(question: {
  prompt: string;
  symbol: string;
  timeframe: string;
  bars: EdgeAiBar[];
  equity?: number | null;
  risk_pct?: number | null;
  held?: string | null;
  /** Open trades as the account lists them. Leave out when they cannot be seen. */
  trades?: readonly { symbol: string; side: string; price_open: number; sl: number; tp: number; profit: number }[] | null;
  currency?: string | null;
  /** The time now in seconds, and how long ago the last price came when that is known. */
  now?: number;
  price_age_secs?: number | null;
  utc_offset_mins?: number | null;
  /** Where price is likely to end up, and the times there is no range for. */
  ranges?: PriceRange[];
  missing?: { hours: number; why: string }[];
}): Promise<EdgeAnswer> {
  return callEdgeAi<EdgeAnswer>({ op: 'answer_question', now: Math.floor(Date.now() / 1000), ...question });
}

export async function chatTradeLmOnDevice(
  prompt: string,
  context = '',
  maxTokens = 48,
): Promise<EdgeLmReply> {
  await ensureEdgeTradeLm();
  return callEdgeAi<EdgeLmReply>({ op: 'chat_lm', prompt, context, max_tokens: maxTokens });
}

export async function routeDecideOnDevice(params: {
  symbol: string;
  bars: EdgeAiBar[];
  peer1_bars?: EdgeAiBar[];
  peer2_bars?: EdgeAiBar[];
  context?: Record<string, unknown>;
  autoLoad?: boolean;
}) {
  const { autoLoad = true, ...rest } = params;
  if (autoLoad) {
    await ensureEdgeRouter();
    await ensureEdgeMarketModel(rest.symbol).catch(() => false);
  }
  return callEdgeAi<Record<string, unknown>>({ op: 'route_decide', ...rest });
}

export async function evaluateExitOnDevice(params: {
  symbol: string;
  bars: EdgeAiBar[];
  position: EdgeAiOpenPosition;
  autoLoad?: boolean;
}) {
  const { autoLoad = true, ...rest } = params;
  if (autoLoad) {
    await ensureEdgeMarketModel(rest.symbol).catch(() => false);
  }
  return callEdgeAi<Record<string, unknown>>({ op: 'evaluate_exit', ...rest });
}

export function allocateRiskOnDevice(params: {
  equity: number;
  symbol: string;
  is_long: boolean;
  base_risk_pct: number;
  forecast_vol_ratio?: number;
  open_legs?: EdgeAiOpenRiskLeg[];
  lots?: number;
  lot_step?: number;
}) {
  return callEdgeAi<Record<string, unknown>>({ op: 'allocate_risk', ...params });
}
