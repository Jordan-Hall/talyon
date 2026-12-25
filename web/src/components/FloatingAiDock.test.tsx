import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";

const { mockUseApp, mockAsk } = vi.hoisted(() => ({
  mockUseApp: vi.fn(),
  mockAsk: vi.fn(),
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
vi.mock("../ai/talyon-ai", () => ({
  AI_DISCLAIMER: "Educational only.",
  prewarmTalyonAi: vi.fn(async () => ({
    manifest: { version: "talyon-ai-v9.2-open-2026-12" },
    routerLoaded: true,
    tradeLmLoaded: true,
  })),
  askTalyonAi: mockAsk,
}));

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
      disclaimer: "Educational only.",
    });
  });

  afterEach(() => {
    cleanup();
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

    fireEvent.click(screen.getByRole("button", { name: "Route XAUUSD" }));
    await waitFor(() => expect(screen.getByText(/▲ BUY · 67%/)).toBeTruthy());
    expect(screen.getByText(/Margin Shield: PASS/)).toBeTruthy();
    expect(screen.getByText(/nexus_v92_intraday/)).toBeTruthy();
    expect(screen.getByText(/Clean uptrend with low spread/)).toBeTruthy();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Talyon AI Router" })).toBeNull();
  });
});
