import { beforeEach, describe, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";
import {
  askTalyonAi,
  classifyAiIntent,
  computeLocalMarginGuard,
  detectSymbolInText,
  isCoherentLmReply,
  looksLikeHeadline,
  normalizeTfAndTrack,
  publishActiveChartContext,
} from "./talyon-ai";

vi.mock("../wasm/edge-ai", () => ({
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
      time: 1730000000 + i * 900,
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

  it("classifies 5 intents, rejects TradeLM v9.2 gibberish, and emits chart_actions for draw_entry and clear_drawings", async () => {
    expect(isCoherentLmReply("al zero exit")).toBe(false);
    expect(isCoherentLmReply("Wait wait wait wait wait wait")).toBe(false);
    expect(isCoherentLmReply("Price sits below EMA20 with tight spread; wait for a clean breakout.")).toBe(true);
    expect(classifyAiIntent("Can we draw a line where you think I should go into on the trade?")).toBe("draw_entry");
    expect(classifyAiIntent("Mark support and resistance zones")).toBe("support_resistance");
    expect(classifyAiIntent("Clear all AI lines")).toBe("clear_drawings");
    expect(classifyAiIntent("What lot size fits my margin?")).toBe("sizing_risk");

    const hub = new Hub("tfg");
    const bars = Array.from({ length: 70 }, (_, i) => ({
      time: 1730000000 + i * 900,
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
      time: 1730000000 + i * 900,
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
      time: 1730000000 + i * 900,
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
});
