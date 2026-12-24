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
  groups: (AiTally & { symbol: string; made_by: string })[];
  open: AiCall[];
  finished: AiCall[];
  sweep_minutes: number;
  swept_markets: string[];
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
