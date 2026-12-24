/**
 * On-Device Browser WASM & Mobile WebView Runtime for Talyon Edge AI:
 *   1. System-1 Decision AI (`Nexus v6` compiled f32 SIMD + `Nexus-MoE Router` + AI Dynamic Exit + Portfolio Heat)
 *   2. Local Chat LLM (`TradeLM v5` — 1.54 MB Subword BPE + Per-Row INT8 + O(T) KV-Cache)
 *
 * Features automatic lazy loading of `/models/manifest.json`, `/models/nexus_router.json`,
 * `/models/trade_lm.json`, and verified `/models/markets/<SYM>.json` with persistent
 * CacheStorage + IndexedDB offline caching so Browser & Mobile WebView users get
 * instant offline System-1 routing & TradeLM v5 chat with ZERO external API keys.
 */
import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

export interface EdgeAiManifest {
  version: string;
  router: string;
  trade_lm: string;
  ranker?: string;
  l2_hft?: string;
  verified_markets: string[];
  verified_futures_equities?: string[];
}

export interface EdgeAiStatus {
  loaded_markets: string[];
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

/**
 * Automatic Edge AI PWA/WASM boot: lazily loads manifest, `Nexus-MoE Router`, and `TradeLM v5`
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
      await Promise.all([ensureEdgeRouter(basePath), ensureEdgeTradeLm(basePath)]);
      const st = await edgeAiStatus();
      return {
        manifest,
        routerLoaded: Boolean(st.router?.loaded),
        tradeLmLoaded: Boolean(st.trade_lm.loaded),
        loadedMarkets: st.loaded_markets,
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
  lastCacheBackend = 'memory';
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
