// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  allocateRiskOnDevice,
  answerQuestionOnDevice,
  priceRangeOn,
  priceRangeOnDevice,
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

      // v9.2 intraday and daily both run on-device and return valid probabilities.
      for (const symbol of ['EURUSD', 'BTCUSD', 'XAUUSD']) {
        const d = await decideV9BarsOnDevice({ symbol, bars, track: 'intraday' });
        expect(['BUY', 'SELL', 'WAIT']).toContain(d.action);
        expect(d.probs).toHaveLength(3);
      }
      const dDaily = await decideV9BarsOnDevice({ symbol: 'SPX500', bars, track: 'daily' });
      expect(['BUY', 'SELL', 'WAIT']).toContain(dDaily.action);
      const dBtc = await decideBarsOnDevice({ symbol: 'BTCUSD', bars, peer1_bars: bars });
      expect(['BUY', 'SELL', 'WAIT']).toContain(dBtc.action);

      // Multi-timeframe Buy & Sell estimates from the same shared core as every other app.
      const buy = await answerQuestionOnDevice({ prompt: 'Should I buy bitcoin?', symbol: 'BTCUSD', timeframe: 'H1', bars });
      expect(buy.intent).toBe('why_signal');
      for (const said of ['', 'hello', 'tell me a joke']) {
        const none = await answerQuestionOnDevice({ prompt: said, symbol: 'BTCUSD', timeframe: 'H1', bars });
        expect(none.intent).toBe('unclear');
        expect(none.answer).not.toContain('BTCUSD');
      }
      expect(buy.answer).toContain('MTF (');
      expect(buy.answer).toContain('Buy est');
      expect(buy.answer).toContain('Sell est');
      expect(buy.estimate?.timeframes.length).toBeGreaterThanOrEqual(2);
      const nextTrade = await answerQuestionOnDevice({
        prompt: 'What are you thinking the next trade should be at market-open the chart?',
        symbol: 'XAUUSD',
        timeframe: 'M15',
        bars,
      });
      expect(nextTrade.intent).toBe('why_signal');
      expect(nextTrade.answer).toContain('MTF (');
      expect(nextTrade.lines.length).toBe(5);
      const levels = await answerQuestionOnDevice({ prompt: 'Mark support and resistance', symbol: 'BTCUSD', timeframe: 'H1', bars });
      expect(levels.lines.length).toBeGreaterThanOrEqual(3);
      const size = await answerQuestionOnDevice({ prompt: 'What size?', symbol: 'BTCUSD', timeframe: 'H1', bars, equity: 500, risk_pct: 0.5 });
      expect(size.answer).toContain('$2.50');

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

      // No market model has evidence, so none answers. Microsoft's also reads 28 daily features that are not built here: an older build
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

  it('understands the list of questions every app is held to', async () => {
    const list = JSON.parse(await readFile(new URL('../../../crates/talyon-core/src/ask_questions.json', import.meta.url), 'utf8')) as {
      ask: string; intent: string; says: string; hours_old?: number;
    }[];
    expect(list.length).toBeGreaterThan(40);
    const bars = makeBars(72, 4_000);
    for (const l of list) {
      const r = await answerQuestionOnDevice({ prompt: l.ask, symbol: 'XAUUSD', timeframe: 'H1', bars, equity: 500, risk_pct: 0.5, now: bars[71]!.time + 3_600 * (1 + (l.hours_old ?? 0)) });
      expect([l.ask, r.intent]).toEqual([l.ask, l.intent]);
      expect(r.answer).toContain(l.says);
    }
  });

  it('gives the same range as the trainer for the same candles, and none while it is off', async () => {
    const { cases } = JSON.parse(await readFile(new URL('../../../fixtures/price_range_cases.json', import.meta.url), 'utf8')) as {
      cases: { symbol: string; timeframe: string; now: number; want: [number, number, number, number, boolean][]; bars: number[][] }[];
    };
    const on = await priceRangeOn();
    let same = 0;
    for (const c of cases) {
      const bars = c.bars.map(([time, open, high, low, close, volume]) => ({ time: time!, open: open!, high: high!, low: low!, close: close!, volume: volume! }));
      for (const [hours, half50, half80, half95, crosses] of c.want) {
        if (!((c.timeframe === 'M15' && hours < 24) || (c.timeframe === 'H1' && hours === 24)) || (crosses && hours < 24)) continue;
        const ask = { symbol: c.symbol, timeframe: c.timeframe, hours, bars, now: c.now };
        const r = await priceRangeOnDevice({ ...ask, check: true });
        for (const [got, want] of [[r.half_50, half50], [r.half_80, half80], [r.half_95, half95]] as const) expect(Math.abs(got / want - 1)).toBeLessThan(1e-6);
        if (!on) await expect(priceRangeOnDevice(ask)).rejects.toThrow('no range for this market here');
        same++;
      }
    }
    expect(same).toBeGreaterThan(20);
  });

  it('answers about closing a trade from the trade itself', async () => {
    const trades = [{ ticket: 1, symbol: 'BTCUSD.r', side: 'buy', volume: 0.01, price_open: 90_000, sl: 89_000, tp: 99_000, profit: 12.5, swap: 0, commission: 0, comment: '' }];
    const r = await answerQuestionOnDevice({ prompt: 'Should I close my trade?', symbol: 'BTCUSD', timeframe: 'H1', bars: makeBars(), trades, currency: 'USD', now: makeBars().at(-1)!.time + 3_600 });
    expect(r.answer).toMatch(/^Your buy on BTCUSD from 90,000.00 is at 12.50 USD\. That is up [\d.]+ times what it risked/);
    expect(r.answer).toContain('The decision is yours.');
  });
});
