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
  resetEdgeAiLoaderState,
  routeDecideOnDevice,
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
  it('auto-boots manifest, Nexus v9.2 intraday/daily, Nexus-MoE router, TradeLM v9.2, and market models', async () => {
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
      // Two models trained on data that does not allow it, and three on made-up inputs, are gone from every app.
      expect(report.manifest).not.toHaveProperty('non_decision_ai');

      const status = await edgeAiStatus();
      expect(status.trade_lm.loaded).toBe(true);
      expect(status.trade_lm.version).toBe(9);
      expect(status.trade_lm.bpe).toBe(true);
      expect(status.router?.loaded).toBe(true);
      expect(status.loaded_markets).toContain('BTCUSD');
      expect(status.v9_tracks).toEqual(expect.arrayContaining(['intraday', 'daily']));

      const bars = makeBars(72, 90_000);

      // v9.2 intraday makes no call anywhere, its four currency pairs included; daily still answers.
      const refused = 'No tested model covers this market or timeframe.';
      for (const symbol of ['EURUSD', 'BTCUSD', 'XAUUSD']) {
        await expect(decideV9BarsOnDevice({ symbol, bars, track: 'intraday' })).rejects.toThrow(refused);
      }
      await expect(decideV9BarsOnDevice({ symbol: 'SPX500', bars, track: 'daily' })).rejects.toThrow(refused);
      // No market's own model has evidence, so none gives a view even on its own candles.
      await expect(decideBarsOnDevice({ symbol: 'BTCUSD', bars, peer1_bars: bars })).rejects.toThrow(refused);

      // What people get instead, from the same shared core as every other app.
      const buy = await answerQuestionOnDevice({ prompt: 'Should I buy bitcoin?', symbol: 'BTCUSD', timeframe: 'H1', bars });
      expect(buy.intent).toBe('why_signal');
      for (const said of ['', 'hello', 'tell me a joke']) {
        const none = await answerQuestionOnDevice({ prompt: said, symbol: 'BTCUSD', timeframe: 'H1', bars });
        expect(none.intent).toBe('unclear');
        expect(none.answer).not.toContain('BTCUSD');
      }
      expect(buy.answer).toContain('none of our models has proven');
      expect(buy.answer).toContain('20-candle average');
      const levels = await answerQuestionOnDevice({ prompt: 'Mark support and resistance', symbol: 'BTCUSD', timeframe: 'H1', bars });
      expect(levels.lines.length).toBeGreaterThanOrEqual(3);
      const size = await answerQuestionOnDevice({ prompt: 'What size?', symbol: 'BTCUSD', timeframe: 'H1', bars, equity: 500, risk_pct: 0.5 });
      expect(size.answer).toContain('$2.50');

      // No market model has evidence, so none answers. Microsoft's also reads 28 daily features that are not built here: an older build
      // fed it currency features and took the answer as a tested vote.
      const days = bars.map((b, i) => ({ ...b, time: 1_730_000_000 + i * 86_400 }));
      await expect(decideBarsOnDevice({ symbol: 'MSFT', bars: days })).rejects.toThrow('No tested model covers');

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
