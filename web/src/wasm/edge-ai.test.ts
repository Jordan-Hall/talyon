// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  allocateRiskOnDevice,
  bootEdgeAi,
  chatTradeLmOnDevice,
  decideBarsOnDevice,
  edgeAiStatus,
  ensureEdgeMarketModel,
  resetEdgeAiLoaderState,
  routeDecideOnDevice,
  type EdgeAiBar,
} from './edge-ai';
import { loadExecutionPolicy } from './policy';

const MODELS_DIR = new URL('../../public/models/', import.meta.url);

function makeBars(count = 60, start = 90_000): EdgeAiBar[] {
  return Array.from({ length: count }, (_, i) => {
    const close = start + i * 115;
    return {
      time: 1_730_000_000 + i * 3600,
      open: close - 35,
      high: close + 85,
      low: close - 75,
      close,
      volume: 1000 + (i % 5) * 120,
    };
  });
}

beforeAll(async () => {
  const bytes = await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm', import.meta.url));
  await loadExecutionPolicy(Uint8Array.from(bytes));
});

beforeEach(() => {
  resetEdgeAiLoaderState();
});

describe('actual shared Rust Edge AI WASM + auto-boot loader', () => {
  it('auto-boots manifest, Nexus-MoE router, TradeLM v5, and lazy market models with caching', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.pathname : input.url;
      const rel = url.replace(/^\/?models\//, '');
      const text = await readFile(new URL(rel, MODELS_DIR), 'utf8');
      return new Response(text, {
        status: 200,
        headers: { 'content-type': 'application/json' },
      });
    });

    try {
      const report = await bootEdgeAi({ preloadMarkets: ['BTCUSD'] });
      expect(report.manifest.verified_markets).toContain('BTCUSD');
      expect(report.routerLoaded).toBe(true);
      expect(report.tradeLmLoaded).toBe(true);
      expect(report.loadedMarkets).toContain('BTCUSD');

      const status = await edgeAiStatus();
      expect(status.trade_lm.loaded).toBe(true);
      expect(status.trade_lm.bpe).toBe(true);
      expect(status.router?.loaded).toBe(true);
      expect(status.loaded_markets).toContain('BTCUSD');

      // Score BTCUSD bars natively via compiled Nexus v6 SIMD path
      const bars = makeBars(60, 90_000);
      const dec = await decideBarsOnDevice({ symbol: 'BTCUSD', bars, peer1_bars: bars });
      expect(dec.symbol).toBe('BTCUSD');
      expect(dec.evidence_pass).toBe(true);
      expect(['BUY', 'SELL', 'WAIT']).toContain(dec.action);

      // Route through Nexus-MoE Router natively in WASM
      const routed = await routeDecideOnDevice({
        symbol: 'BTCUSD',
        bars,
        peer1_bars: bars,
        context: { equity: 2500 },
      });
      expect(routed.symbol).toBe('BTCUSD');
      expect(typeof routed.primary_expert).toBe('string');

      // Chat locally with TradeLM v8 INT8 BPE (zero network!)
      const reply = await chatTradeLmOnDevice(
        'analyze future',
        'future mnq curve backwardation oi rising price up cvd bullish roll active session rth',
        36,
      );
      expect(reply.bpe).toBe(true);
      expect(reply.int8_quantized).toBe(true);
      expect(reply.reply).toMatch(/accumulation|backwardation|new longs entering/i);

      // Lazy-load ETHUSD on demand and verify portfolio heat allocator
      const ethLoaded = await ensureEdgeMarketModel('ETHUSD');
      expect(ethLoaded).toBe(true);

      const alloc = await allocateRiskOnDevice({
        equity: 2000,
        symbol: 'ETHUSD',
        is_long: true,
        base_risk_pct: 2.0,
        open_legs: [{ symbol: 'BTCUSD', is_long: true, risk_pct: 2.0 }],
      });
      expect(alloc.allocation).toBeDefined();
      expect(alloc.recommended_exit_mode).toBe('crypto_clean_tp_and_regime_flip');
    } finally {
      fetchSpy.mockRestore();
    }
  });
});
