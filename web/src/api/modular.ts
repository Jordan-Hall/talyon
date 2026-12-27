import { jsonDecoder, type Json, type Trading } from "./trading";

/** Limits typed in by the trader, in money. 0 or null: no such limit. */
export interface CustomLimits {
  daily_loss: number;
  total_loss: number;
  /** The lowest the account may go moves up with the highest balance a day has ended on. */
  trail_day_end: boolean;
  lock_at: number | null;
  highest_day_end: number;
}

export type DayReset = "utc" | "chicago" | "prague" | "broker";

export interface BestDay {
  best: number;
  total: number;
  share_pct: number | null;
  cap_pct: number;
  within: boolean;
  needed: number;
}

export interface PropRuleSet {
  enabled: boolean;
  preset_name: string;
  initial_balance: number;
  max_daily_loss_pct: number;
  max_total_drawdown_pct: number;
  drawdown_kind: "static_initial" | "trailing_balance" | "trailing_equity";
  max_trade_risk_pct: number;
  max_open_risk_pct: number;
  consistency_cap_pct: number;
  blocked_utc_hours: number[];
  news_blackout_minutes: number;
  hard_block: boolean;
  day_reset?: DayReset;
  custom?: CustomLimits;
}

export interface PropGuardStatus {
  level: "off" | "clear" | "caution" | "blocked";
  daily_loss_used_pct: number;
  /** Null when that limit is off. */
  daily_buffer_cash: number | null;
  total_dd_used_pct: number;
  total_buffer_cash: number | null;
  blocked_reasons: string[];
  /** The lowest the account may go today. */
  floor?: number | null;
  /** This engine keeps limits in money. Older ones would ignore them, so they are not offered there. */
  custom_limits?: boolean;
}

export interface ScanCell {
  symbol: string;
  timeframe: string;
  price: number;
  bias: "bullish" | "bearish" | "neutral";
  rsi: number | null;
  supertrend_bullish: boolean;
  squeeze_on: boolean;
  atr: number | null;
  score: number;
  summary: string;
}

export interface ScannerMatrix {
  symbols: string[];
  timeframes: string[];
  cells: ScanCell[];
}

export interface BrokerScorecard {
  broker: string;
  symbol: string;
  total_orders: number;
  filled_orders: number;
  /** Fills whose slippage is known. Missing from an older engine. */
  priced_fills?: number;
  reject_rate_pct: number;
  median_fill_ms: number;
  p95_fill_ms: number;
  avg_slippage_pips: number;
  total_slippage_cash: number;
  positive_slippage_pct: number;
}

export interface ExcursionSummary {
  rows: Array<{
    trade_id: string;
    mae_pips: number;
    mfe_pips: number;
    mae_r: number;
    mfe_r: number;
    realized_r: number;
    capture_pct: number;
    left_on_table_pips: number;
  }>;
  avg_mae_r: number;
  avg_mfe_r: number;
  avg_capture_pct: number;
  winners_avg_left_pips: number;
}

export interface PerformanceHeatmap {
  by_session: Array<{ key: string; trades: number; wins: number; win_rate_pct: number; net_pnl: number; profit_factor: number }>;
  by_weekday: Array<{ key: string; trades: number; wins: number; win_rate_pct: number; net_pnl: number; profit_factor: number }>;
  by_utc_hour: Array<{ key: string; trades: number; wins: number; win_rate_pct: number; net_pnl: number; profit_factor: number }>;
  losing_utc_hours: number[];
}

export interface ModularCoreClient {
  getPropGuard(): Promise<{ rules: PropRuleSet; status: PropGuardStatus }>;
  getPropGuardPresets(): Promise<{ presets: PropRuleSet[] }>;
  savePropGuard(rules: PropRuleSet): Promise<{ ok: boolean; rules?: PropRuleSet; status: PropGuardStatus }>;
  getBestDay(): Promise<BestDay | null>;
  runBatch(kind: string, symbol?: string): Promise<Json>;
  getScannerMatrix(symbols?: string[]): Promise<ScannerMatrix>;
  getExcursion(days?: number): Promise<{ excursion: ExcursionSummary }>;
  getHeatmap(days?: number): Promise<{ heatmap: PerformanceHeatmap }>;
  getExecutionQuality(): Promise<{ scorecards: BrokerScorecard[]; sample_count: number }>;
  flipPosition(ticket: number): Promise<Json>;
  createOco(symbol: string, legA: number, legB: number): Promise<Json>;
  getCopierRules(): Promise<{ rules: Array<Record<string, unknown>> }>;
  chartStudies(bars: Array<Record<string, number>>, specs: Array<Record<string, unknown>>): Promise<Json>;
  chartProfile(bars: Array<Record<string, number>>, includeTpo?: boolean, includeCvd?: boolean): Promise<Json>;
}

/** What came of a batch, in words: "ok: false" means the broker refused at least one part, and saying "sent" would hide it. */
export function batchWords(label: string, reply: Json): string {
  const r = (reply ?? {}) as { ok?: unknown; executed?: unknown };
  const done = Array.isArray(r.executed) ? (r.executed as Array<Record<string, unknown>>) : [];
  const failed = done.filter((x) => x?.ok !== true);
  if (r.ok !== false && failed.length === 0) return done.length === 0 ? `${label}: nothing to do.` : `${label}: ${done.length} done.`;
  const list = failed.map((x) => `${x.ticket != null ? `#${String(x.ticket)}` : "one"}${typeof x.error === "string" && x.error ? ` (${x.error})` : ""}`);
  return `${label}: ${done.length - failed.length} done, ${failed.length} did not go through: ${list.join(", ")}.`;
}

/**
 * Thin JSON client over `gd-core`'s modular endpoints (`/propguard`, `/orders/batch`,
 * `/scanner/matrix`, `/analytics/excursion`, `/analytics/heatmap`, `/diagnostics/execution-quality`,
 * `/positions/:ticket/flip`, `/orders/oco`, `/copier/rules`, `/chart/studies`, `/chart/profile`).
 */
export function createModularClient(api: Pick<Trading, "core">): ModularCoreClient {
  return {
    getPropGuard: async () =>
      (await api.core("/propguard", jsonDecoder)) as unknown as { rules: PropRuleSet; status: PropGuardStatus },
    getPropGuardPresets: async () =>
      (await api.core("/propguard/presets", jsonDecoder)) as unknown as { presets: PropRuleSet[] },
    savePropGuard: async (rules) =>
      (await api.core("/propguard", jsonDecoder, "PUT", rules as unknown as Json)) as unknown as {
        ok: boolean;
        rules?: PropRuleSet;
        status: PropGuardStatus;
      },
    getBestDay: async () =>
      ((await api.core("/propguard/best-day", jsonDecoder)) as unknown as { best_day: BestDay | null }).best_day,
    runBatch: async (kind, symbol) =>
      api.core("/orders/batch", jsonDecoder, "POST", {
        kind,
        ...(symbol ? { symbol } : {}),
        // The engine refuses this one without a distance past the entry: none, so the stop goes to the entry itself.
        ...(kind === "move_winners_to_be" ? { cushion_price: 0 } : {}),
      }),
    getScannerMatrix: async (symbols) => {
      const qs = symbols && symbols.length > 0 ? `?symbols=${encodeURIComponent(symbols.join(","))}` : "";
      return (await api.core(`/scanner/matrix${qs}`, jsonDecoder)) as unknown as ScannerMatrix;
    },
    getExcursion: async (days = 30) =>
      (await api.core(`/analytics/excursion?days=${days}`, jsonDecoder)) as unknown as { excursion: ExcursionSummary },
    getHeatmap: async (days = 30) =>
      (await api.core(`/analytics/heatmap?days=${days}`, jsonDecoder)) as unknown as { heatmap: PerformanceHeatmap },
    getExecutionQuality: async () =>
      (await api.core("/diagnostics/execution-quality", jsonDecoder)) as unknown as {
        scorecards: BrokerScorecard[];
        sample_count: number;
      },
    flipPosition: async (ticket) =>
      api.core(`/positions/${ticket}/flip`, jsonDecoder, "POST", {}),
    createOco: async (symbol, legA, legB) =>
      api.core("/orders/oco", jsonDecoder, "POST", {
        id: `oco-${Date.now()}`,
        symbol,
        leg_a_ticket: legA,
        leg_b_ticket: legB,
      }),
    getCopierRules: async () =>
      (await api.core("/copier/rules", jsonDecoder)) as unknown as { rules: Array<Record<string, unknown>> },
    chartStudies: async (bars, specs) =>
      api.core("/chart/studies", jsonDecoder, "POST", { bars, specs } as unknown as Json),
    chartProfile: async (bars, includeTpo = true, includeCvd = true) =>
      api.core("/chart/profile", jsonDecoder, "POST", {
        bars,
        include_tpo: includeTpo,
        include_cvd: includeCvd,
      } as unknown as Json),
  };
}
