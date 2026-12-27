import { beforeEach, describe, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";
import {
  askTalyonAi,
  isTradeCall,
  closedBars,
  fmtPrice,
  oldPrices,
  computeLocalMarginGuard,
  detectSymbolInText,
  looksLikeHeadline,
  normalizeTfAndTrack,
  publishActiveChartContext,
} from "./talyon-ai";

/** The open of the 15-minute candle being drawn now. */
const openNow = () => Math.floor(Date.now() / 900_000) * 900;

vi.mock("../wasm/edge-ai", () => ({
  priceRangeOn: vi.fn(async () => true),
  priceRangeOnDevice: vi.fn(async ({ hours }: { hours: number }) => ({ symbol: "BTCUSD", hours, price: 1, at: 1, half_50: 1, half_80: 2, half_95: 3 })),
  bootEdgeAi: vi.fn(async () => ({
    manifest: { version: "talyon-ai-v9.2-test", router: "/models/nexus_router.json", trade_lm: "/models/trade_lm.json", verified_markets: ["BTCUSD"] },
    routerLoaded: true,
    tradeLmLoaded: true,
    loadedMarkets: ["BTCUSD"],
    loadedV9Tracks: ["intraday", "daily"],
    loadedAuxModels: ["macro_regime", "tilt_guard", "tail_risk", "exec_cost", "news_pulse"],
    cacheBackend: "memory",
  })),
  edgeAiStatus: vi.fn(async () => ({
    loaded_markets: ["BTCUSD"],
    v9_tracks: ["intraday", "daily"],
    aux_models: ["macro_regime", "tilt_guard", "tail_risk", "exec_cost", "news_pulse"],
    trade_lm: { loaded: true, version: 5 },
    router: { loaded: true, version: "v1", num_experts: 6, hidden_dim: 16 },
  })),
  decideV9BarsOnDevice: vi.fn(async ({ symbol, track }: { symbol: string; track: string }) => ({
    symbol,
    track,
    version: "v9.2",
    model_name: `nexus_v92_${track}`,
    action: "BUY",
    probs: [0.64, 0.14, 0.22],
    logits: [1.1, -0.4, 0.1],
    confidence: 0.64,
    entry_thr: 0.36,
    entry_gap: 0.07,
    atr14: 120,
    spr_atr: 0.04,
    features: [],
  })),
  routeDecideOnDevice: vi.fn(async () => ({
    action: "BUY",
    probs: [0.6, 0.15, 0.25],
    confidence: 0.6,
    abstain_weight: 0.1,
    primary_expert: "native_market_v6",
    regime_label: "trend_expansion",
    recommended_exit_mode: "hybrid_structure",
    risk_multiplier: 1.0,
    specialists: [],
  })),
  evaluateMacroRegimeOnDevice: vi.fn(async () => ({
    regime: "goldilocks",
    probs: [0.7, 0.1, 0.1, 0.1],
    heat_multiplier: 1.0,
    model_name: "macro_regime",
  })),
  evaluateTiltOnDevice: vi.fn(async () => ({
    tilt_prob: 0.08,
    level: "low",
    recommended_cooldown_mins: 0,
    size_cap_mult: 1.0,
    reason: "calm",
  })),
  evaluateTailRiskOnDevice: vi.fn(async () => ({
    tail_stress_prob: 0.12,
    predicted_5d_worst_drop_pct: 2.1,
    correlation_uplift: 0.05,
    portfolio_heat_scale: 1.0,
  })),
  evaluateExecCostOnDevice: vi.fn(async () => ({
    style: "maker_limit",
    probs: [0.7, 0.2, 0.1],
  })),
  scoreNewsPulseOnDevice: vi.fn(async () => ({
    sentiment: "bearish",
    p_bullish: 0.12,
    p_bearish: 0.74,
    p_neutral: 0.14,
    vol_shock_prob: 0.68,
    half_life_hours: 4.5,
  })),
  // Stands in for the shared core; src/wasm/edge-ai.test.ts asks the real one.
  answerQuestionOnDevice: vi.fn(async ({ prompt, held }: { prompt: string; held?: string | null }) => ({
    intent: /clear/i.test(prompt) ? "clear_drawings" : /mark/i.test(prompt) ? "support_resistance" : /draw/i.test(prompt) ? "draw_entry" : prompt.trim() ? "why_signal" : "unclear",
    topic: "why_signal",
    answer: `${held ?? ""} Shared answer.`.trim(),
    lines: /mark/i.test(prompt) ? [{ id: "ai-res-1", price: 101, label: "20-candle high 101.000", color: "#EC635E", dashed: false }] : [],
  })),
  chatTradeLmOnDevice: vi.fn(async () => ({
    reply: "Momentum aligns with low spread; keep stops disciplined.",
    version: 5,
    vocab: 2048,
    bpe: true,
    int8_quantized: true,
  })),
}));

describe("talyon-ai unified facade", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    publishActiveChartContext(null);
  });

  it("reuses published active chart candles with zero network fetch on the Chart page", async () => {
    const hub = new Hub("tfg");
    const barsSpy = vi.spyOn(hub, "bars");
    const pubSpy = vi.spyOn(hub, "publicBars");
    const chartBars = Array.from({ length: 70 }, (_, i) => ({
      time: openNow() - (69 - i) * 900,
      open: 2600 + i * 0.5,
      high: 2602 + i * 0.5,
      low: 2599 + i * 0.5,
      close: 2601 + i * 0.5,
      volume: 500,
    }));
    publishActiveChartContext({ symbol: "XAUUSD", timeframe: "M15", bars: chartBars });

    const res = await askTalyonAi({
      hub,
      signedIn: true,
      symbol: "XAUUSD",
      timeframe: "M15",
    });

    expect(res.source).toBe("on-device-wasm");
    expect(res.bars_used).toBe(70);
    expect(barsSpy).not.toHaveBeenCalled();
    expect(pubSpy).not.toHaveBeenCalled();
  });

  it("classifies 5 intents and emits chart_actions for draw_entry and clear_drawings", async () => {

    const hub = new Hub("tfg");
    const bars = Array.from({ length: 70 }, (_, i) => ({
      time: openNow() - (69 - i) * 900,
      open: 49200 + i * 5,
      high: 49260 + i * 5,
      low: 49160 + i * 5,
      close: 49230 + i * 5,
      volume: 100,
    }));

    const drawRes = await askTalyonAi({
      hub,
      signedIn: true,
      symbol: "BTCUSD",
      timeframe: "M15",
      bars,
      prompt: "Can we draw a line where you think I should go into on the trade?",
    });
    expect(drawRes.intent).toBe("draw_entry");
    expect(drawRes.chart_actions?.some((a) => a.type === "draw_hline")).toBe(true);
    expect(drawRes.answer).not.toContain("al zero exit");
    expect(drawRes.answer).toMatch(/Drawn/i);

    const clearRes = await askTalyonAi({
      hub,
      signedIn: true,
      symbol: "BTCUSD",
      timeframe: "M15",
      bars,
      prompt: "Clear all AI lines",
    });
    expect(clearRes.intent).toBe("clear_drawings");
    expect(clearRes.chart_actions).toEqual([{ type: "clear_ai_drawings" }]);
  });

  it("detects symbols and maps M1-H4 to intraday and D1/W1 to daily", () => {
    expect(detectSymbolInText("Should I scalp gold right now?")).toBe("XAUUSD");
    expect(detectSymbolInText("Check Bitcoin D1 trend")).toBe("BTCUSD");
    expect(detectSymbolInText("No market here", "EURUSD")).toBe("EURUSD");

    expect(normalizeTfAndTrack("M15", "")).toEqual({ tf: "M15", track: "intraday" });
    expect(normalizeTfAndTrack("H4", "")).toEqual({ tf: "H4", track: "intraday" });
    expect(normalizeTfAndTrack("D1", "")).toEqual({ tf: "D1", track: "daily" });
    expect(normalizeTfAndTrack(undefined, "Analyze BTCUSD daily setup")).toEqual({ tf: "D1", track: "daily" });
    expect(looksLikeHeadline("Fed cuts rates by 25 bps as core CPI cools")).toBe(true);
  });

  it("enforces symmetric pre-trade Margin Shield on low headroom", () => {
    const blocked = computeLocalMarginGuard({ equity: 500, freeMargin: 110, usedMargin: 390, requestedRiskPct: 0.5 });
    expect(blocked.status).toBe("BLOCKED");
    expect(blocked.max_safe_risk_pct).toBe(0);

    const safe = computeLocalMarginGuard({ equity: 500, freeMargin: 460, usedMargin: 40, requestedRiskPct: 0.5 });
    expect(safe.status).toBe("PASS");
    expect(safe.max_safe_risk_pct).toBeLessThanOrEqual(0.5);
  });

  it("runs on-device WASM first when local bars are present and overrides action to WAIT when Margin Shield blocks", async () => {
    const hub = new Hub("tfg");
    const callSpy = vi.spyOn(hub, "call");
    const bars = Array.from({ length: 65 }, (_, i) => ({
      time: openNow() - (64 - i) * 900,
      open: 100 + i,
      high: 102 + i,
      low: 99 + i,
      close: 101 + i,
      volume: 1000,
    }));

    const ok = await askTalyonAi({
      hub,
      signedIn: true,
      symbol: "BTCUSD",
      timeframe: "M15",
      bars,
      account: { equity: 10000, freeMargin: 9000, usedMargin: 1000 },
    });
    expect(ok.source).toBe("on-device-wasm");
    expect(ok.action).toBe("BUY");
    expect(ok.margin_guard.status).toBe("PASS");
    expect(callSpy).not.toHaveBeenCalled();

    const blocked = await askTalyonAi({
      hub,
      signedIn: true,
      symbol: "BTCUSD",
      timeframe: "M15",
      bars,
      account: { equity: 500, freeMargin: 100, usedMargin: 400 },
    });
    expect(blocked.margin_guard.status).toBe("BLOCKED");
    expect(blocked.action).toBe("WAIT");
  });

  it("defaults to 100% on-device local WASM by hydrating OHLCV bars and calls Hub /v1/ai/route only when preferLocal is false", async () => {
    const hub = new Hub("tfg");
    const sampleBars = Array.from({ length: 65 }, (_, i) => ({
      time: openNow() - (64 - i) * 900,
      open: 2600 + i,
      high: 2605 + i,
      low: 2595 + i,
      close: 2602 + i,
      volume: 100,
    }));
    const barsSpy = vi.spyOn(hub, "bars").mockResolvedValue(sampleBars as never);
    const localRes = await askTalyonAi({
      hub,
      signedIn: true,
      prompt: "Check gold setup",
      account: { equity: 10000, freeMargin: 9200 },
    });
    expect(barsSpy).toHaveBeenCalledWith("XAUUSD", "M15", 240);
    expect(localRes.source).toBe("on-device-wasm");
    expect(localRes.symbol).toBe("XAUUSD");
    expect(localRes.levels?.entry).toBeGreaterThan(2600);

    const stubResponse = {
      source: "hub-route" as const,
      latency_ms: 28,
      model_version: "talyon-ai-v9.2-open-2026-12",
      symbol: "XAUUSD",
      timeframe: "M15",
      track: "intraday" as const,
      bars_used: 300,
      action: "WAIT",
      confidence: 0.58,
      probs: [0.22, 0.2, 0.58] as [number, number, number],
      primary_expert: "nexus_v92_intraday",
      regime_label: "balanced",
      recommended_exit_mode: "hybrid_structure",
      risk_multiplier: 1.0,
      abstain_weight: 0.15,
      news_held: false,
      news_note: null,
      margin_guard: { status: "PASS" as const, headroom_pct: 92, max_safe_risk_pct: 1.0, note: "Healthy" },
      non_decision: {},
      specialists: [],
      explanation: "Wait for clean break.",
      answer: "Wait for clean break.",
      bullets: ["Router verdict: WAIT on XAUUSD"],
      levels: null,
      disclaimer: "Educational only.",
    };
    const callSpy = vi.spyOn(hub, "call").mockResolvedValue(stubResponse as never);

    const res = await askTalyonAi({
      hub,
      signedIn: true,
      preferLocal: false,
      prompt: "Check gold setup",
      account: { equity: 10000, freeMargin: 9200 },
    });
    expect(callSpy).toHaveBeenCalledWith(
      "/v1/ai/route",
      expect.any(Function),
      expect.objectContaining({
        method: "POST",
        body: expect.objectContaining({ symbol: "XAUUSD", timeframe: "M15", prompt: "Check gold setup" }),
      }),
    );
    expect(res.source).toBe("hub-route");
    expect(res.symbol).toBe("XAUUSD");
  });

  const candles = (n: number, lastOpen: number) =>
    Array.from({ length: n }, (_, i) => ({ time: lastOpen - (n - 1 - i) * 900, open: 100, high: 101, low: 99, close: 100, volume: 5 }));

  it("gives the models finished candles only, with the chart's own volume", async () => {
    const edge = await import("../wasm/edge-ai");
    await askTalyonAi({ hub: new Hub("tfg"), signedIn: true, symbol: "BTCUSD", timeframe: "M15", bars: candles(70, openNow()) });
    const sent = vi.mocked(edge.decideV9BarsOnDevice).mock.calls[0]![0].bars;
    expect(sent).toHaveLength(69);
    expect(sent.at(-1)!.volume).toBe(5);
    expect(closedBars(candles(70, 900_000), "M15", 900_900_000)).toHaveLength(70);
  });

  it("takes the range from the account's own broker, and from public prices only for Bitcoin and Ether", async () => {
    const edge = await import("../wasm/edge-ai");
    const told = async (symbol: string) => {
      vi.mocked(edge.answerQuestionOnDevice).mockClear();
      await askTalyonAi({ hub: new Hub("tfg"), signedIn: false, symbol, timeframe: "M15", bars: candles(70, openNow()), prompt: "How far could it move today?" });
      return vi.mocked(edge.answerQuestionOnDevice).mock.calls[0]![0].ranges?.map((r) => r.hours);
    };
    expect(await told("BTCUSD")).toEqual([1, 4, 24]);
    // Nobody's broker here: the free gold prices are a token's, so there is no range.
    expect(await told("XAUUSD")).toBeUndefined();
    const own = { symbol: "XAUUSD", timeframe: "M15", hours: 24, price: 1, at: 1, half_50: 1, half_80: 2, half_95: 3, crosses_close: false };
    publishActiveChartContext({ symbol: "XAUUSD", timeframe: "M15", bars: [], ranges: () => ({ on: true, ranges: [own], missing: [] }) });
    expect(await told("XAUUSD")).toEqual([24]);
    publishActiveChartContext(null);
  });

  it("calls no trade and draws no entry on old candles", async () => {
    const bars = candles(70, openNow() - 86_400);
    const res = await askTalyonAi({ hub: new Hub("tfg"), signedIn: true, symbol: "BTCUSD", timeframe: "M15", bars, prompt: "Draw my entry" });
    expect(res.action).toBe("WAIT");
    expect(res.levels).toBeNull();
    expect(res.chart_actions).toEqual([]);
    expect(res.answer).toContain("market is closed or its prices have stopped");
    expect(oldPrices(candles(70, openNow()), "M15")).toBeNull();
  });

  it("stops at a revenge-trading lock", async () => {
    const edge = await import("../wasm/edge-ai");
    vi.mocked(edge.evaluateTiltOnDevice).mockResolvedValueOnce({
      tilt_prob: 0.81, level: "high_tilt_lock", recommended_cooldown_mins: 45, size_cap_mult: 0, reason: "",
    });
    const res = await askTalyonAi({
      hub: new Hub("tfg"), signedIn: true, symbol: "BTCUSD", timeframe: "M15", bars: candles(70, openNow()),
      account: { equity: 10000, freeMargin: 9900, consecutiveLosses: 5, dailyDdPct: 5 },
    });
    expect([res.action, res.margin_guard.status, res.margin_guard.max_safe_risk_pct]).toEqual(["WAIT", "BLOCKED", 0]);
  });

  it("says plainly when it has no tested model or no history, and shows no invented readings", async () => {
    const edge = await import("../wasm/edge-ai");
    vi.mocked(edge.routeDecideOnDevice).mockResolvedValueOnce({ action: "WAIT", probs: [0, 0, 1], confidence: 0, abstain_weight: 1, primary_expert: "abstain_cash", specialists: [] });
    // What the shared core answers for v9.2 on any intraday chart.
    vi.mocked(edge.decideV9BarsOnDevice).mockRejectedValueOnce(new Error("No tested model covers this market or timeframe."));
    const ask = { hub: new Hub("tfg"), signedIn: true, symbol: "XAUUSD", timeframe: "M15" };
    const none = await askTalyonAi({ ...ask, bars: candles(70, openNow()) });
    expect(none.answer).toBe("Shared answer.");
    expect(none.bullets.join()).not.toContain("Buy ");
    expect(none.answer).not.toMatch(/\d+%|Macro|ExecCost/);
    expect(none.non_decision.macro_regime).toBeNull();
    expect(none.non_decision.tilt_guard).toBeNull();
    vi.spyOn(ask.hub, "bars").mockResolvedValue([] as never);
    vi.spyOn(ask.hub, "publicBars").mockResolvedValue([] as never);
    const empty = await askTalyonAi({ ...ask, symbol: "GBPUSD" });
    expect([empty.action, empty.confidence]).toEqual(["WAIT", 0]);
    expect(empty.answer).toBe("Shared answer.");
  });

  it("keeps the 30-minute chart and the figures of a very small price", () => {
    expect(normalizeTfAndTrack("M30", "")).toEqual({ tf: "M30", track: "intraday" });
    expect(fmtPrice(0.00001234)).toBe("0.00001234");
  });

  it("never adds the small language model's words to an answer about a headline", async () => {
    const edge = await import("../wasm/edge-ai");
    vi.mocked(edge.chatTradeLmOnDevice).mockResolvedValue({
      reply: "ons and eng5 eng and engers and daily and tech using tr sell tom", version: 5, vocab: 2048, bpe: true, int8_quantized: true,
    });
    const res = await askTalyonAi({
      hub: new Hub("tfg"), signedIn: true, symbol: "XAUUSD", timeframe: "M15", bars: candles(70, openNow()),
      prompt: "Why did gold drop after the inflation rate news today?",
    });
    expect(res.non_decision.news_pulse).not.toBeNull();
    expect(res.answer).not.toContain("engers");
  });

  it("with no call to make, passes the question on and draws the levels it gets back", async () => {
    const edge = await import("../wasm/edge-ai");
    vi.mocked(edge.decideV9BarsOnDevice).mockRejectedValueOnce(new Error("No tested model covers this market or timeframe."));
    vi.mocked(edge.routeDecideOnDevice).mockResolvedValueOnce({ action: "WAIT", probs: [0, 0, 1], confidence: 0, abstain_weight: 1, primary_expert: "abstain_cash", specialists: [] });
    const res = await askTalyonAi({
      hub: new Hub("tfg"), signedIn: true, symbol: "XAUUSD", timeframe: "M15", bars: candles(70, openNow()),
      prompt: "Mark support and resistance", account: { equity: 500, freeMargin: 480 },
    });
    expect(vi.mocked(edge.answerQuestionOnDevice).mock.calls[0]![0]).toMatchObject({ symbol: "XAUUSD", timeframe: "M15", equity: 500, held: null });
    expect(res.chart_actions).toEqual([
      { type: "clear_ai_drawings" },
      { type: "draw_hline", id: "ai-res-1", price: 101, label: "20-candle high 101.000", color: "#EC635E", style: "solid" },
    ]);
    expect(res.levels).toBeNull();
  });

  it("gives a blank question no trade heading, no bullets and no lines", async () => {
    const res = await askTalyonAi({ hub: new Hub("tfg"), signedIn: true, symbol: "XAUUSD", timeframe: "M15", bars: candles(70, openNow()), prompt: " " });
    expect(res.intent).toBe("unclear");
    expect(isTradeCall(res.intent)).toBe(false);
    expect([res.bullets, res.chart_actions]).toEqual([[], []]);
    expect(isTradeCall("why_signal") && !isTradeCall("price") && !isTradeCall(undefined)).toBe(true);
  });
});
