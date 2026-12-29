import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";

const { mockUseApp, mockAsk, mockStartVoice } = vi.hoisted(() => ({
  mockUseApp: vi.fn(),
  mockAsk: vi.fn(),
  mockStartVoice: vi.fn(),
}));

vi.mock("../ai/voice", () => ({
  voiceCaptureSupported: () => true,
  voiceReplySupported: () => true,
  startVoiceCapture: mockStartVoice,
  speakVoiceReply: vi.fn(),
  stopVoiceReply: vi.fn(),
}));

vi.mock("../app/context", () => ({ useApp: mockUseApp }));
vi.mock("../trading/desk", () => ({
  useDeskLive: () => ({
    state: {
      equity: 10000,
      free_margin: 9200,
      margin: 800,
      positions: [{ symbol: "XAUUSD" }],
    },
  }),
}));
vi.mock("../ai/talyon-ai", () => {
  let ctx: { symbol: string; timeframe: string; bars: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }> } | null = null;
  const ctxListeners = new Set<(c: typeof ctx) => void>();
  const openListeners = new Set<(req: { autoRoute?: boolean; prompt?: string }) => void>();
  return {
    AI_DISCLAIMER: "Educational only.",
    isTradeCall: (intent?: string) => intent === "why_signal" || intent === "draw_entry",
    prewarmTalyonAi: vi.fn(async () => ({
      manifest: { version: "talyon-ai-v9.2-open-2026-12" },
      routerLoaded: true,
      tradeLmLoaded: true,
    })),
    askTalyonAi: mockAsk,
    dispatchAiChartActions: vi.fn(),
    getActiveChartContext: () => ctx,
    publishActiveChartContext: (next: typeof ctx) => {
      ctx = next;
      for (const fn of ctxListeners) fn(ctx);
    },
    subscribeActiveChartContext: (fn: (c: typeof ctx) => void) => {
      ctxListeners.add(fn);
      return () => ctxListeners.delete(fn);
    },
    requestOpenFloatingAi: (req: { autoRoute?: boolean; prompt?: string } = {}) => {
      for (const fn of openListeners) fn(req);
    },
    subscribeOpenFloatingAi: (fn: (req: { autoRoute?: boolean; prompt?: string }) => void) => {
      openListeners.add(fn);
      return () => openListeners.delete(fn);
    },
  };
});

import { publishActiveChartContext, requestOpenFloatingAi } from "../ai/talyon-ai";
import { FloatingAiDock } from "./FloatingAiDock";

describe("FloatingAiDock", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockUseApp.mockReturnValue({
      hub: new Hub("tfg"),
      user: { id: 1, name: "Trader", email: "t@example.invalid" },
      brand: { id: "tfg", name: "Talyon" },
    });
    mockAsk.mockResolvedValue({
      source: "on-device-wasm",
      latency_ms: 5,
      model_version: "talyon-ai-v9.2-open-2026-12",
      symbol: "XAUUSD",
      timeframe: "M15",
      track: "intraday",
      bars_used: 65,
      action: "BUY",
      confidence: 0.67,
      probs: [0.67, 0.13, 0.2],
      primary_expert: "nexus_v92_intraday",
      regime_label: "goldilocks",
      recommended_exit_mode: "hybrid_structure",
      risk_multiplier: 1.0,
      abstain_weight: 0.1,
      news_held: false,
      news_note: null,
      margin_guard: { status: "PASS", headroom_pct: 92, max_safe_risk_pct: 1.0, note: "Healthy" },
      non_decision: {
        macro_regime: { regime: "goldilocks", probs: [0.7, 0.1, 0.1, 0.1], heat_multiplier: 1.0, model_name: "macro_regime" },
        tilt_guard: { tilt_prob: 0.05, level: "low", recommended_cooldown_mins: 0, size_cap_mult: 1.0, reason: "calm" },
        tail_risk: { tail_stress_prob: 0.1, predicted_5d_worst_drop_pct: 1.8, correlation_uplift: 0.02, portfolio_heat_scale: 1.0 },
        exec_cost: { style: "maker_limit", probs: [0.7, 0.2, 0.1] },
      },
      specialists: [],
      explanation: "Clean uptrend with low spread.",
      answer: "Clean uptrend with low spread.",
      bullets: ["Router verdict: BUY on XAUUSD"],
      levels: null,
      intent: "why_signal",
      disclaimer: "Educational only.",
    });
  });

  afterEach(() => {
    publishActiveChartContext(null);
    cleanup();
  });

  it("auto-routes live chart candles immediately when opened from the Chart page Fast AI trigger", async () => {
    const liveBars = Array.from({ length: 65 }, (_, i) => ({
      time: 1730000000 + i * 900,
      open: 100 + i,
      high: 102 + i,
      low: 99 + i,
      close: 101 + i,
      volume: 100,
    }));
    publishActiveChartContext({ symbol: "XAUUSD", timeframe: "M15", bars: liveBars });
    render(<FloatingAiDock route={{ page: "chart" }} />);

    // Opened with nothing asked: nothing is answered.
    requestOpenFloatingAi({ autoRoute: true });
    await screen.findByText(/Ask about the trend, the price/);
    expect(mockAsk).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "XAUUSD now" }));
    await waitFor(() => expect(mockAsk).toHaveBeenCalledTimes(1));
    expect(mockAsk.mock.calls[0]?.[0]?.bars).toHaveLength(65);
    expect(screen.getByText(/Live chart · 65 bars/)).toBeTruthy();
  });

  it("is hidden on the full /ai page and visible on other screens", () => {
    const { rerender } = render(<FloatingAiDock route={{ page: "ai" }} />);
    expect(screen.queryByRole("button", { name: "Open Talyon AI assistant" })).toBeNull();

    rerender(<FloatingAiDock route={{ page: "chart" }} />);
    expect(screen.getByRole("button", { name: "Open Talyon AI assistant" })).toBeTruthy();
  });

  it("opens via button or Alt+A, routes a query, renders verdict + Margin Shield, and closes on Escape", async () => {
    render(<FloatingAiDock route={{ page: "trading", tab: "Trades" }} />);
    fireEvent.keyDown(document, { key: "a", altKey: true });
    expect(screen.getByRole("dialog", { name: "Talyon AI Router" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "XAUUSD now" }));
    await waitFor(() => expect(screen.getByText(/▲ BUY · 67%/)).toBeTruthy());
    expect(screen.getByText(/Margin Shield: PASS/)).toBeTruthy();
    expect(screen.getByText(/nexus_v92_intraday/)).toBeTruthy();
    expect(screen.getByText(/Clean uptrend with low spread/)).toBeTruthy();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Talyon AI Router" })).toBeNull();
  });

  it("supports press-and-talk directly on the chart and routes spoken prompt in place", async () => {
    mockStartVoice.mockImplementation((handlers: { onFinal: (t: string) => void; onEnd: () => void }) => {
      queueMicrotask(() => {
        handlers.onFinal("Should I buy gold right now?");
        handlers.onEnd();
      });
      return { stop: vi.fn(), cancel: vi.fn() };
    });

    const liveBars = Array.from({ length: 65 }, (_, i) => ({
      time: 1730000000 + i * 900,
      open: 2600 + i,
      high: 2602 + i,
      low: 2599 + i,
      close: 2601 + i,
      volume: 100,
    }));
    publishActiveChartContext({ symbol: "XAUUSD", timeframe: "M15", bars: liveBars });
    render(<FloatingAiDock route={{ page: "chart" }} />);

    fireEvent.pointerDown(screen.getByRole("button", { name: "Hold or tap to talk to Talyon AI" }));

    await waitFor(() => expect(mockAsk).toHaveBeenCalledTimes(1));
    expect(mockAsk.mock.calls[0]?.[0]?.prompt).toBe("Should I buy gold right now?");
    expect(mockAsk.mock.calls[0]?.[0]?.bars).toHaveLength(65);
    expect(screen.getByRole("dialog", { name: "Talyon AI Router" })).toBeTruthy();
  });
});
