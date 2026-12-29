// Typed Hub API client for the AI Trading, Scalping, Ask-AI & Discipline Desk (`/v1/ai/*`).

import type { Hub } from "./hub";

export interface DisciplineConfig {
  max_daily_loss_pct: number;
  max_consecutive_losses: number;
  max_spread_r: number;
  min_rr: number;
  risk_per_trade_pct: number;
  current_daily_loss_pct: number;
  current_consecutive_losses: number;
}

export interface DisciplineAudit {
  allow_execution: boolean;
  score: number;
  daily_loss_ok: boolean;
  consecutive_loss_ok: boolean;
  spread_ok: boolean;
  rr_ok: boolean;
  sl_tp_ok: boolean;
  blocks: string[];
  checklist: string[];
}

export interface FeatureDriver {
  feature: string;
  value: number;
  contribution: number;
  note: string;
}

export interface StructureExitPlan {
  sl: number;
  sl_reason: string;
  tp1: number;
  tp1_rr: number;
  tp1_reason: string;
  tp2: number;
  tp2_rr: number;
  tp2_reason: string;
  breakeven_trigger: string;
  trailing_rule: string;
}

export interface DeterministicStrategyCode {
  symbol: string;
  side: string;
  horizon: string;
  unseen_pf: number;
  unseen_net_r: number;
  plain_english: string;
  pine_script: string;
  rust_code: string;
}

export interface AiTradeDecision {
  symbol: string;
  mode: string;
  action: "BUY" | "SELL" | "WAIT" | string;
  raw_signal: string;
  confidence: number;
  p_buy: number;
  p_sell: number;
  p_flat: number;
  model_used: string;
  model_params: number;
  model_unseen_pf: number;
  model_unseen_net_r: number;
  matched_rule: string | null;
  entry: number;
  stop_loss: number;
  take_profit: number;
  risk_distance: number;
  rr: number;
  spread_r: number;
  recommended_risk_pct: number;
  exit_plan?: StructureExitPlan | null;
  timeframe_summary: Record<string, number>;
  top_drivers: FeatureDriver[];
  discipline: DisciplineAudit;
  explanation: string;
  /** How long the model behind it was trained to hold. Hubs before the track record leave it out. */
  hold_minutes?: number;
}

export interface ModelCatalogueEntry {
  /** How it did in the test that lets it make calls. */
  tested?: string;
  id: string;
  symbol: string;
  kind: string;
  horizon: string;
  params: number;
  active_features: number;
  unseen_calls: number;
  unseen_win_rate: number;
  unseen_net_r: number;
  unseen_pf: number;
  unseen_max_dd: number;
  unseen_months_pos: number[];
  status: string;
}

export interface DiscoveredRule {
  /** How it did in the test that lets it make calls. */
  tested?: string;
  symbol: string;
  horizon_tag: string;
  decision_tf_min: number;
  side: string;
  rule_text: string;
  val_calls: number;
  val_wr: number;
  val_net_r: number;
  val_pf: number;
  unseen_calls: number;
  unseen_wr: number;
  unseen_net_r: number;
  unseen_pf: number;
  unseen_max_dd: number;
  unseen_months_pos: number[];
  unseen_weeks_pos: number[];
}

export interface AiAnswer {
  question: string;
  intent: string;
  symbol: string | null;
  answer: string;
  bullets: string[];
  decision: AiTradeDecision | null;
  discipline_tip: string;
}

export interface AiModelsResponse {
  models: ModelCatalogueEntry[];
  rules: DiscoveredRule[];
  teachings?: DeterministicStrategyCode[];
  supported_symbols: string[];
}

export interface AiDecideResponse {
  decision: AiTradeDecision;
  bars_used: number;
  tf: string;
  server_ms: number;
}

export interface AiAskResponse {
  answer: AiAnswer;
  server_ms: number;
}

export interface AiScanResponse {
  decisions: AiTradeDecision[];
  rules_count: number;
  server_ms: number;
}

export interface AiPaperExecuteResponse {
  executed: boolean;
  reason?: string;
  decision: AiTradeDecision;
}

/** One call the AI made on the hub, and how it ended. */
export interface AiCall {
  symbol: string;
  mode: string;
  side: "buy" | "sell";
  made_by: string;
  rule: string;
  confidence: number;
  entry: number;
  stop: number;
  target: number;
  scheduled: boolean;
  state: "open" | "target" | "stop" | "time" | "unknown";
  opened_ms: number;
  expires_ms: number;
  closed_ms: number | null;
  exit_price: number | null;
  r: number | null;
  /** What made it may no longer make calls. */
  withdrawn?: boolean;
}

export interface AiTally {
  calls: number;
  open: number;
  finished: number;
  won: number;
  lost: number;
  at_target: number;
  at_stop: number;
  out_of_time: number;
  unknown: number;
  win_rate: number | null;
  net_r: number;
  average_r: number | null;
  profit_factor: number | null;
  max_drawdown_r: number;
  worst_losing_run: number;
  enough: boolean;
  verdict: string;
}

export interface AiRecord {
  since_ms: number | null;
  enough_calls: number;
  total: AiTally;
  groups: (AiTally & { symbol: string; made_by: string; withdrawn?: boolean })[];
  open: AiCall[];
  finished: AiCall[];
  sweep_minutes: number;
  swept_markets: string[];
}

export interface MarginGuardStatus {
  status: "PASS" | "CAUTION" | "BLOCKED";
  headroom_pct: number | null;
  max_safe_risk_pct: number;
  note: string;
}

export interface AiRouteRequest {
  symbol?: string;
  timeframe?: string;
  prompt?: string;
  headline?: string;
  account_equity?: number;
  free_margin?: number;
  used_margin?: number;
  risk_pct?: number;
  discipline?: DisciplineConfig;
}

export type AiPromptIntent =
  | "draw_entry"
  | "support_resistance"
  | "why_signal"
  | "sizing_risk"
  | "clear_drawings"
  | "price"
  | "trend"
  | "my_trades"
  | "info"
  | "unclear";

export type AiChartAction =
  | {
      type: "draw_hline";
      id: string;
      price: number;
      label: string;
      color: string;
      style?: "solid" | "dashed";
    }
  | {
      type: "draw_zone";
      id: string;
      low: number;
      high: number;
      label: string;
      color: string;
    }
  | {
      type: "draw_trade_plan";
      side: "BUY" | "SELL" | "WAIT_TRIGGERS";
      entry: number;
      sl: number;
      tp1: number;
      tp2?: number;
      alt_entry?: number;
      alt_sl?: number;
      alt_tp1?: number;
      label: string;
    }
  | { type: "clear_ai_drawings" };

export interface RoutedAiResponse {
  source: "on-device-wasm" | "hub-route" | "hybrid";
  latency_ms: number;
  model_version: string;
  symbol: string;
  timeframe: string;
  track: "intraday" | "daily";
  bars_used: number;
  action: "BUY" | "SELL" | "WAIT" | string;
  confidence: number;
  probs: [number, number, number];
  primary_expert: string;
  regime_label: string;
  recommended_exit_mode: string;
  risk_multiplier: number;
  abstain_weight: number;
  news_held: boolean;
  news_note: string | null;
  margin_guard: MarginGuardStatus;
  non_decision: {
    macro_regime?: MacroRegimeOutput | null;
    tilt_guard?: TiltGuardOutput | null;
    tail_risk?: TailRiskOutput | null;
    exec_cost?: ExecCostOutput | null;
    news_pulse?: NewsPulseOutput | null;
  };
  specialists: RoutedSpecialistVote[];
  explanation: string;
  answer: string;
  bullets: string[];
  levels?: {
    entry: number;
    stop_loss: number;
    take_profit: number;
    rr: number;
  } | null;
  intent?: AiPromptIntent;
  chart_actions?: AiChartAction[];
  disclaimer: string;
  server_ms?: number;
}

const passthrough = <T,>(v: unknown): T => v as T;

export class AiDeskApi {
  constructor(private readonly hub: Hub) {}

  models(): Promise<AiModelsResponse> {
    return this.hub.call("/v1/ai/models", passthrough<AiModelsResponse>);
  }

  scan(): Promise<AiScanResponse> {
    return this.hub.call("/v1/ai/scan", passthrough<AiScanResponse>);
  }

  /** Every call the AI made and how each turned out, losses included. */
  record(): Promise<AiRecord> {
    return this.hub.call("/v1/ai/record", passthrough<AiRecord>);
  }

  decide(body: {
    symbol: string;
    mode: "auto" | "scalp" | "swing";
    discipline?: DisciplineConfig;
  }): Promise<AiDecideResponse> {
    return this.hub.call("/v1/ai/decide", passthrough<AiDecideResponse>, {
      method: "POST",
      body,
    });
  }

  ask(body: {
    question: string;
    symbol?: string;
    mode?: "auto" | "scalp" | "swing";
    discipline?: DisciplineConfig;
  }): Promise<AiAskResponse> {
    return this.hub.call("/v1/ai/ask", passthrough<AiAskResponse>, {
      method: "POST",
      body,
    });
  }

  /** Unified read-only router: NexusRouter + Nexus v9.2 + 5 Non-Decision AI + Margin Shield + TradeLM. */
  route(body: AiRouteRequest): Promise<RoutedAiResponse> {
    return this.hub.call("/v1/ai/route", passthrough<RoutedAiResponse>, {
      method: "POST",
      body,
    });
  }

  paperExecute(body: {
    account_id: number;
    symbol: string;
    mode: "auto" | "scalp" | "swing";
    lots?: number;
    discipline?: DisciplineConfig;
  }): Promise<AiPaperExecuteResponse> {
    return this.hub.call("/v1/ai/paper-execute", passthrough<AiPaperExecuteResponse>, {
      method: "POST",
      body,
    });
  }
}

// ---------------------------------------------------------------------------
// Nexus v9.2 Core Engine, Non-Decision AI Suite & TradeLM v9.2 Client (`/v1/trading/core/*`)
// ---------------------------------------------------------------------------

export interface NexusV9Decision {
  symbol: string;
  track: string;
  version: string;
  model_name: string;
  action: "BUY" | "SELL" | "WAIT" | string;
  probs: [number, number, number];
  logits: [number, number, number];
  confidence: number;
  entry_thr: number;
  entry_gap: number;
  atr14: number;
  spr_atr: number;
  features: number[];
}

export interface MacroRegimeOutput {
  regime: string;
  probs: [number, number, number, number];
  heat_multiplier: number;
  model_name: string;
}

export interface TiltGuardOutput {
  tilt_prob: number;
  level: string;
  recommended_cooldown_mins: number;
  size_cap_mult: number;
  reason: string;
}

export interface TailRiskOutput {
  tail_stress_prob: number;
  predicted_5d_worst_drop_pct: number;
  correlation_uplift: number;
  portfolio_heat_scale: number;
}

export interface ExecCostOutput {
  style: string;
  probs: [number, number, number];
}

export interface NewsPulseOutput {
  sentiment: string;
  p_bullish: number;
  p_bearish: number;
  p_neutral: number;
  vol_shock_prob: number;
  half_life_hours: number;
}

export interface NonDecisionSuiteResponse {
  macro_regime?: MacroRegimeOutput | null;
  tilt_guard?: TiltGuardOutput | null;
  tail_risk?: TailRiskOutput | null;
  exec_cost?: ExecCostOutput | null;
  news_pulse?: NewsPulseOutput | null;
}

export interface TradeLmChatResponse {
  model: string;
  reply: string;
  vocab: number;
  loss: number;
}

export interface FredMacroSnapshot {
  yield_curve_10y2y?: number | null;
  fed_funds_rate?: number | null;
  unemployment_rate?: number | null;
  hy_credit_spread?: number | null;
  source: string;
}

export interface LiveResearchBrief {
  symbol: string;
  asset_class: string;
  last_close: number;
  atr20?: number;
  model_loaded?: boolean;
  model_name?: string;
  evidence_pass?: boolean;
  evidence_status?: string;
  evidence_reason?: string;
  /** [p_up, p_down, p_flat] calibrated 5d/10d probabilities from Rust LiveResearchBrief */
  probs?: [number, number, number];
  verdict?: string;
  forecast_vol_ratio: number;
  vix_level?: number | null;
  tnx_level?: number | null;
  fred_macro?: FredMacroSnapshot | null;
  levy_lead_lag_vs_bench?: number;
  fracdiff_trend?: number;
  lm_context?: string;
  lm_briefing?: string;
  // Optional legacy compatibility fields
  display_name?: string;
  action?: string;
  regime?: string;
  p_buy?: number;
  p_sell?: number;
  p_flat?: number;
  fundamentals_source?: string;
  analyst_summary?: string;
  bullets?: string[];
}

export type KeyResolutionSource =
  | { source: "brand"; brand_id: string }
  | { source: "user_byok" }
  | { source: "free_public_fallback" }
  | string;

export interface ProviderKeyStatus {
  id?: string;
  key_name?: string;
  provider?: string;
  display_name: string;
  free_tier_available?: boolean;
  free_tier_summary?: string;
  free_tier?: string;
  signup_url: string;
  active_source: KeyResolutionSource;
  has_brand_key?: boolean;
  has_byok_key?: boolean;
  brand_configured?: boolean;
  byok_configured?: boolean;
  masked_active_key?: string | null;
  masked_key?: string | null;
}

export interface ProviderKeysStatusResponse {
  brand_id: string | null;
  prefer_brand_over_byok: boolean;
  providers: ProviderKeyStatus[];
}

export interface PortfolioAllocResponse {
  allocation: {
    allowed: boolean;
    approved_risk_pct?: number;
    allocated_risk_pct?: number;
    heat_before_pct?: number;
    heat_after_pct?: number;
    portfolio_heat_pct?: number;
    max_heat_pct?: number;
    vol_multiplier?: number;
    vol_scale?: number;
    reason: string;
  };
  recommended_exit_mode: string;
}

export interface DriftGuardSymbolStatus {
  symbol: string;
  status?: "healthy" | "caution_half_size" | "demoted_wait" | string;
  window_trades: number;
  rolling_pf: number;
  rolling_net_r: number;
  risk_multiplier: number;
  paused: boolean;
  reason: string;
}

export interface CrossSectionalRankerYear {
  year: number;
  rebalances: number;
  long_top5_pct: number;
  bench_pct: number;
  active_pct: number;
  ls_neutral_pct: number;
  sharpe_lo: number;
  sharpe_ls: number;
}

export interface CrossSectionalRankerSnapshot {
  available?: boolean;
  as_of?: string;
  universe_size?: number;
  rebalance_days?: number;
  rt_cost_bps?: number;
  total_rebalances?: number;
  unseen_period?: string;
  long_top5_total_pct?: number;
  long_top5_sharpe?: number;
  long_top5_max_dd_pct?: number;
  ew_benchmark_total_pct?: number;
  ls_neutral_total_pct?: number;
  ls_neutral_sharpe?: number;
  ls_neutral_max_dd_pct?: number;
  years?: CrossSectionalRankerYear[];
  // Optional alias fields
  top5_return_pct?: number;
  top5_sharpe?: number;
  benchmark_return_pct?: number;
  ls_return_pct?: number;
  ls_sharpe?: number;
  latest_top_longs?: Array<{ symbol: string; score: number; mom_20d?: number }>;
  latest_top_shorts?: Array<{ symbol: string; score: number; mom_20d?: number }>;
}

export interface RoutedSpecialistVote {
  expert: string;
  expert_name: string;
  model_id: string;
  gate_weight: number;
  available: boolean;
  evidence_pass: boolean;
  probs: [number, number, number];
  pred_vol: number;
  note: string;
}

export interface RoutedDecision {
  symbol: string;
  asset_class: string;
  action: string;
  probs: [number, number, number];
  confidence: number;
  abstain_weight: number;
  primary_expert: string;
  pred_vol: number;
  regime_label: string;
  recommended_exit_mode: string;
  risk_multiplier: number;
  router_version: string;
  specialists: RoutedSpecialistVote[];
  rationale: string;
}

export interface RouteDecisionResponse {
  routed: RoutedDecision;
  trade_lm_summary?: string | null;
}

export class NexusCoreApi {
  constructor(private readonly hub: Hub) {}

  chatLm(prompt: string, context = ""): Promise<TradeLmChatResponse> {
    return this.hub.call("/v1/trading/core/decision/lm/chat", passthrough<TradeLmChatResponse>, {
      method: "POST",
      body: { prompt, context },
    });
  }

  analyzeResearch(body: {
    symbol: string;
    question?: string;
  }): Promise<LiveResearchBrief> {
    return this.hub.call(
      "/v1/trading/core/decision/research/analyze",
      passthrough<LiveResearchBrief>,
      { method: "POST", body },
    );
  }

  crossSectionalRanker(): Promise<CrossSectionalRankerSnapshot> {
    return this.hub.call(
      "/v1/trading/core/decision/research/ranker",
      passthrough<CrossSectionalRankerSnapshot>,
    );
  }

  driftStatus(): Promise<{ guards: DriftGuardSymbolStatus[] }> {
    return this.hub.call(
      "/v1/trading/core/decision/drift/status",
      passthrough<{ guards: DriftGuardSymbolStatus[] }>,
    );
  }

  allocatePortfolio(body: {
    equity: number;
    symbol: string;
    is_long: boolean;
    base_risk_pct: number;
    forecast_vol_ratio?: number;
    lots?: number;
    lot_step?: number;
    open_legs?: Array<{ symbol: string; is_long: boolean; risk_pct: number }>;
  }): Promise<PortfolioAllocResponse> {
    return this.hub.call(
      "/v1/trading/core/decision/portfolio/allocate",
      passthrough<PortfolioAllocResponse>,
      { method: "POST", body },
    );
  }

  providerKeysStatus(): Promise<ProviderKeysStatusResponse> {
    return this.hub.call(
      "/v1/trading/core/settings/providers/status",
      passthrough<ProviderKeysStatusResponse>,
    );
  }

  updateProviderKeys(body: {
    brand_id?: string;
    prefer_brand_over_byok?: boolean;
    brand_keys?: Record<string, string>;
    byok_keys?: Record<string, string>;
  }): Promise<{ providers: ProviderKeyStatus[] }> {
    return this.hub.call(
      "/v1/trading/core/settings/providers/keys",
      passthrough<{ providers: ProviderKeyStatus[] }>,
      { method: "POST", body },
    );
  }

  routeDecision(body: {
    symbol: string;
    tf?: string;
    context?: Record<string, unknown>;
    include_lm_summary?: boolean;
  }): Promise<RouteDecisionResponse> {
    return this.hub.call(
      "/v1/trading/core/decision/route",
      passthrough<RouteDecisionResponse>,
      { method: "POST", body },
    );
  }

  decideV9(body: {
    symbol: string;
    tf?: string;
    track?: "intraday" | "daily";
  }): Promise<NexusV9Decision> {
    return this.hub.call(
      "/v1/trading/core/decision/v9/decide",
      passthrough<NexusV9Decision>,
      { method: "POST", body },
    );
  }

  evaluateNonDecision(body: {
    macro_input?: Record<string, number>;
    tilt_input?: Record<string, number | boolean>;
    tail_input?: Record<string, number>;
    exec_input?: Record<string, number>;
    headline?: string;
  }): Promise<NonDecisionSuiteResponse> {
    return this.hub.call(
      "/v1/trading/core/decision/non-decision/evaluate",
      passthrough<NonDecisionSuiteResponse>,
      { method: "POST", body },
    );
  }

  scoreNews(headline: string): Promise<NewsPulseOutput> {
    return this.hub.call(
      "/v1/trading/core/decision/news/score",
      passthrough<NewsPulseOutput>,
      { method: "POST", body: { headline } },
    );
  }

  evaluateTilt(body: {
    loss_streak: number;
    mins_since_last_loss: number;
    lot_escalation_ratio: number;
    sl_widened_count: number;
    trades_last_2h: number;
    daily_dd_pct: number;
    off_session: boolean;
    recent_wr_10: number;
  }): Promise<TiltGuardOutput> {
    return this.hub.call(
      "/v1/trading/core/decision/tilt/evaluate",
      passthrough<TiltGuardOutput>,
      { method: "POST", body },
    );
  }
}
