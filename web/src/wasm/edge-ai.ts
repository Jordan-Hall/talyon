/**
 * On-Device Browser WASM & Mobile WebView Runtime for Talyon Edge AI:
 *   1. System-1 Decision AI (`Nexus v6` compiled f32 SIMD + AI Dynamic Exit + Portfolio Risk Allocator)
 *   2. Local Chat LLM (`TradeLM v5` — 1.54 MB Subword BPE + Per-Row INT8 + O(T) KV-Cache)
 *
 * Runs 100% locally in WebAssembly with ZERO external API keys and ZERO server roundtrips.
 */
import { Problem } from '../api/http';
import { loadExecutionPolicy } from './policy';

export interface EdgeAiStatus {
  loaded_markets: string[];
  trade_lm: {
    loaded: boolean;
    version?: number;
    vocab?: number;
    bpe?: boolean;
    loops?: number;
    engram_size?: number;
    controller_accuracy?: number;
    domain_accuracy?: number;
  };
}

export interface EdgeAiDecision {
  symbol: string;
  model_name: string;
  action: 'BUY' | 'SELL' | 'WAIT';
  probs: [number, number, number];
  pred_vol: number;
  loops_used: number;
  control_state: string;
  evidence_pass: boolean;
  evidence_status: string;
  evidence_reason: string;
}

export interface EdgeLmReply {
  reply: string;
  version: number;
  vocab: number;
  bpe: boolean;
  int8_quantized: boolean;
}

async function callEdgeAi<T>(payload: Record<string, unknown>): Promise<T> {
  const mod = await loadExecutionPolicy();
  const fn = (mod as Record<string, unknown>).evaluate_edge_ai;
  if (typeof fn !== 'function') {
    throw new Problem('On-device Edge AI WASM export (evaluate_edge_ai) is not available in this build.');
  }
  const raw = (fn as (input: string) => string)(JSON.stringify(payload));
  const parsed = JSON.parse(raw) as { ok: boolean; result?: T; error?: string };
  if (!parsed.ok || parsed.result === undefined) {
    throw new Problem(parsed.error ?? 'On-device Edge AI call failed.');
  }
  return parsed.result;
}

export function edgeAiStatus(): Promise<EdgeAiStatus> {
  return callEdgeAi<EdgeAiStatus>({ op: 'status' });
}

export function loadEdgeMarketModel(symbol: string, modelJson: string) {
  return callEdgeAi<{
    symbol: string;
    model_name: string;
    feat_dim: number;
    simd_f32_compiled: boolean;
    evidence_pass: boolean;
    evidence_status: string;
    evidence_reason: string;
  }>({ op: 'load_market_model', symbol, model_json: modelJson });
}

export function loadEdgeTradeLm(modelJson: string) {
  return callEdgeAi<{
    version: number;
    vocab: number;
    bpe: boolean;
    int8_quantized: boolean;
  }>({ op: 'load_trade_lm', model_json: modelJson });
}

export function decideBarsOnDevice(params: {
  symbol: string;
  bars: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }>;
  peer1_bars?: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }>;
  peer2_bars?: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }>;
  vix_z_lag1?: number;
  tnx_ret5_lag1?: number;
}): Promise<EdgeAiDecision> {
  return callEdgeAi<EdgeAiDecision>({ op: 'decide_bars', ...params });
}

export function chatTradeLmOnDevice(
  prompt: string,
  context = '',
  maxTokens = 48,
): Promise<EdgeLmReply> {
  return callEdgeAi<EdgeLmReply>({ op: 'chat_lm', prompt, context, max_tokens: maxTokens });
}

export function loadEdgeRouter(routerJson: string) {
  return callEdgeAi<{ version: string; num_experts: number }>({
    op: 'load_router',
    router_json: routerJson,
  });
}

export function routeDecideOnDevice(params: {
  symbol: string;
  bars: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }>;
  peer1_bars?: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }>;
  peer2_bars?: Array<{ time: number; open: number; high: number; low: number; close: number; volume: number }>;
  context?: Record<string, unknown>;
}) {
  return callEdgeAi<Record<string, unknown>>({ op: 'route_decide', ...params });
}
