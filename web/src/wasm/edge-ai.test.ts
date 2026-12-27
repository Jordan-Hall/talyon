// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  allocateRiskOnDevice,
  bootEdgeAi,
  chatTradeLmOnDevice,
  decideBarsOnDevice,
  decideV9BarsOnDevice,
  edgeAiStatus,
  ensureEdgeMarketModel,
  evaluateExecCostOnDevice,
  evaluateMacroRegimeOnDevice,
  evaluateTailRiskOnDevice,
  evaluateTiltOnDevice,
  resetEdgeAiLoaderState,
  routeDecideOnDevice,
  scoreNewsPulseOnDevice,
  type EdgeAiBar,
} from './edge-ai';
import { loadExecutionPolicy } from './policy';

const MODELS_DIR = new URL('../../public/models/', import.meta.url);

function makeBars(count = 72, start = 90_000): EdgeAiBar[] {
  return Array.from({ length: count }, (_, i) => {
    const close = start + i * 115 + Math.sin(i * 0.25) * 40;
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

describe('actual shared Rust Edge AI v9.2 WASM + auto-boot loader', () => {
  it('auto-boots manifest, Nexus v9.2 intraday/daily, 5 Non-Decision AI models, Nexus-MoE router, TradeLM v9.2, and market models', async () => {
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
      expect(report.loadedV9Tracks).toEqual(expect.arrayContaining(['intraday', 'daily']));
      expect(report.loadedAuxModels).toEqual(
        expect.arrayContaining(['exec_cost', 'macro_regime', 'news_pulse', 'tail_risk', 'tilt_guard']),
      );

      const status = await edgeAiStatus();
      expect(status.trade_lm.loaded).toBe(true);
      expect(status.trade_lm.version).toBe(9);
      expect(status.trade_lm.bpe).toBe(true);
      expect(status.router?.loaded).toBe(true);
      expect(status.loaded_markets).toContain('BTCUSD');
      expect(status.v9_tracks).toEqual(expect.arrayContaining(['intraday', 'daily']));
      expect(status.aux_models?.length).toBe(5);

      const bars = makeBars(72, 90_000);

      // v9.2 intraday makes no call anywhere, its four currency pairs included; daily still answers.
      const refused = 'No tested model covers this market or timeframe.';
      for (const symbol of ['EURUSD', 'BTCUSD', 'XAUUSD']) {
        await expect(decideV9BarsOnDevice({ symbol, bars, track: 'intraday' })).rejects.toThrow(refused);
      }
      // Bitcoin's own model was tested on hourly candles and answers on no others.
      const quarterHours = bars.map((b, i) => ({ ...b, time: 1_730_000_000 + i * 900 }));
      await expect(decideBarsOnDevice({ symbol: 'BTCUSD', bars: quarterHours })).rejects.toThrow(refused);

      const v9Daily = await decideV9BarsOnDevice({ symbol: 'SPX500', bars, track: 'daily' });
      expect(v9Daily.track).toBe('daily');
      expect(v9Daily.model_name).toBe('Talyon Nexus v9.2 daily');
      expect(['BUY', 'SELL', 'WAIT']).toContain(v9Daily.action);

      // Evaluate all 5 Non-Decision AI models natively in WASM
      const macro = await evaluateMacroRegimeOnDevice({
        vix_level: 16.5,
        vix_z60: -0.2,
        vix_chg5: -0.8,
        yield_curve_10y2y: 0.35,
        dgs10_chg20: 0.05,
        dgs2_chg20: 0.02,
        fed_minus_10y: 0.1,
        unemp_chg60: 0.0,
      });
      expect(macro.regime.length).toBeGreaterThan(0);
      expect(macro.heat_multiplier).toBeGreaterThan(0.4);
      expect(macro.heat_multiplier).toBeLessThanOrEqual(1.1);

      const tilt = await evaluateTiltOnDevice({
        loss_streak: 4,
        mins_since_last_loss: 2,
        lot_escalation_ratio: 2.5,
        sl_widened_count: 1,
        trades_last_2h: 6,
        daily_dd_pct: 3.2,
        off_session: true,
        recent_wr_10: 0.2,
      });
      expect(tilt.tilt_prob).toBeGreaterThan(0.5);
      expect(tilt.size_cap_mult).toBeLessThan(1.0);

      const tail = await evaluateTailRiskOnDevice({
        rv5: 0.22,
        rv20: 0.18,
        rv60: 0.15,
        corr_spy_qqq: 0.92,
        corr_spy_gld: -0.1,
        vix_level: 28.0,
        vix_chg5: 5.0,
        yield_curve_10y2y: -0.2,
        dd20_pct: -0.06,
      });
      expect(tail.portfolio_heat_scale).toBeGreaterThanOrEqual(0.45);
      expect(tail.portfolio_heat_scale).toBeLessThanOrEqual(1.0);

      const execCost = await evaluateExecCostOnDevice({
        hour_utc: 14,
        spread_to_atr: 0.08,
        bar_range_z: 0.2,
        vol_z: 0.3,
        tick_rate_z: 0.4,
        spread_z: -0.2,
        h1_range_z: 0.1,
      });
      expect(['maker_limit', 'taker_market', 'wait_liquidity']).toContain(execCost.style);

      const news = await scoreNewsPulseOnDevice(
        'Company beats quarterly EPS by 8% but slashes full-year revenue guidance and CFO resigns',
      );
      expect(['bullish', 'bearish', 'neutral']).toContain(news.sentiment);
      expect(news.half_life_hours).toBeGreaterThan(0);

      // Score BTCUSD bars natively via compiled Nexus v6 SIMD path
      const dec = await decideBarsOnDevice({ symbol: 'BTCUSD', bars, peer1_bars: bars });
      expect(dec.symbol).toBe('BTCUSD');
      expect(dec.evidence_pass).toBe(true);
      expect(['BUY', 'SELL', 'WAIT']).toContain(dec.action);

      // Microsoft's model reads 28 daily stock features that are not built here. An older build
      // fed it currency features and took the answer as a tested vote.
      const days = bars.map((b, i) => ({ ...b, time: 1_730_000_000 + i * 86_400 }));
      await expect(decideBarsOnDevice({ symbol: 'MSFT', bars: days })).rejects.toThrow('daily stock features');

      // Route through Nexus-MoE Router natively in WASM
      const routed = await routeDecideOnDevice({
        symbol: 'BTCUSD',
        bars,
        peer1_bars: bars,
        context: { equity: 2500 },
      });
      expect(routed.symbol).toBe('BTCUSD');
      expect(typeof routed.primary_expert).toBe('string');

      // Chat locally with TradeLM v9.2 INT8 BPE (zero network!)
      const reply = await chatTradeLmOnDevice(
        'analyze future',
        'future mnq curve backwardation oi rising price up cvd bullish roll active session rth',
        36,
      );
      expect(reply.version).toBe(9);
      expect(reply.bpe).toBe(true);
      expect(reply.int8_quantized).toBe(true);
      expect(reply.reply.trim().length).toBeGreaterThan(0);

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
