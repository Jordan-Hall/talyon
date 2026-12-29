//! On-Device Edge AI Runtime for Browser WASM, Android JNI, iOS C-FFI & Desktop.
//!
//! Runs BOTH of Talyon's owned from-scratch AI engines **100% locally on the user's device**
//! (zero external API keys, zero server roundtrips, offline-capable):
//!
//! 1. **System-1 Decision AI (`CompiledNexusKernel` `f32` zero-alloc SIMD + `NexusExitPolicy`
//!    + `PortfolioRiskAllocator`)**: scores 38-feat v5 or 50-feat v6 cross-asset candle windows
//!    in `~30 µs` on desktop / `< 0.3 ms` in Browser WASM & mobile phones!
//! 2. **On-Device Chat LLM (`TradeLM v5` — `1.54 MB` Subword BPE + Per-Row INT8 + `O(T)` KV-Cache)**:
//!    instant grounded company, futures, orderflow, and trading desk Q&A natively on-device!

use crate::market_models::{
    CrossAssetContext, MTF_FEATURES, MTF_V6_FEATURES, PerMarketModel, TickSnapshot, extract_mtf_features,
    extract_mtf_v6_features, normalize_symbol,
};
use crate::model::Bar;
use crate::learner_memory::{LearnerEpisode, LearnerMemoryGraph};
use crate::nexus_exit::{NexusExitPolicy, OpenPositionState};
use crate::nexus_fast::{CompiledNexusKernel, NexusScratch};
use crate::nexus_kernel::extract_bar_sequence;
use crate::nexus_router::{
    NexusRouterWeights, RouterContext, SpecialistPool, verified_zero_shot_peer,
};
use crate::nexus_v10::NexusV10EdgeModel;
use crate::nexus_v11::{GlobalMacroSnapshot, NexusV11EdgeProModel};
use crate::nexus_v9::NexusV9EdgeModel;
use crate::non_decision_ai::{
    CompactMlpModel, ExecCostInput, MacroRegimeInput, TailRiskInput, TiltGuardInput,
    evaluate_exec_cost, evaluate_macro_regime, evaluate_tail_risk, evaluate_tilt_guard,
    score_news_pulse,
};
use crate::portfolio_risk::{OpenRiskLeg, PortfolioRiskAllocator, select_hybrid_exit_mode};
use crate::trade_lm::TradeLm;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

struct CachedMarketAi {
    model: PerMarketModel,
    compiled: Option<CompiledNexusKernel>,
    scratch: Option<NexusScratch>,
}

#[derive(Default)]
struct EdgeAiState {
    markets: HashMap<String, CachedMarketAi>,
    trade_lm: Option<TradeLm>,
    router: Option<NexusRouterWeights>,
    aux_models: HashMap<String, CompactMlpModel>,
    v9_models: HashMap<String, NexusV9EdgeModel>,
    v10_model: Option<NexusV10EdgeModel>,
    v11_model: Option<NexusV11EdgeProModel>,
    learner_memory: LearnerMemoryGraph,
}

fn state() -> &'static Mutex<EdgeAiState> {
    static STATE: OnceLock<Mutex<EdgeAiState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(EdgeAiState::default()))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum EdgeAiRequest {
    Status,
    LoadMarketModel {
        #[serde(default)]
        symbol: String,
        model_json: String,
    },
    LoadTradeLm {
        model_json: String,
    },
    LoadRouter {
        router_json: String,
    },
    LoadV9Model {
        #[serde(default)]
        track: String,
        model_json: String,
    },
    DecideV9Bars {
        symbol: String,
        #[serde(default)]
        track: String,
        bars: Vec<Bar>,
        #[serde(default)]
        cost_atr: Option<f64>,
        #[serde(default)]
        spread: Option<f64>,
    },
    LoadV10Model {
        model_json: String,
    },
    DecideV10Bars {
        symbol: String,
        #[serde(default = "default_v10_tier")]
        tier: String,
        bars: Vec<Bar>,
        #[serde(default)]
        m15_bars: Option<Vec<Bar>>,
        #[serde(default)]
        h4_bars: Option<Vec<Bar>>,
        #[serde(default)]
        d1_bars: Option<Vec<Bar>>,
        #[serde(default)]
        peer1_bars: Option<Vec<Bar>>,
        #[serde(default = "default_peer_sign")]
        peer1_sign: f64,
        #[serde(default)]
        peer2_bars: Option<Vec<Bar>>,
        #[serde(default = "default_peer_sign")]
        peer2_sign: f64,
        #[serde(default)]
        spread: Option<f64>,
        #[serde(default = "default_true")]
        use_learner_memory: bool,
    },
    LoadV11Model {
        model_json: String,
    },
    DecideV11Bars {
        symbol: String,
        #[serde(default = "default_v10_tier")]
        tier: String,
        bars: Vec<Bar>,
        #[serde(default)]
        m15_bars: Option<Vec<Bar>>,
        #[serde(default)]
        h4_bars: Option<Vec<Bar>>,
        #[serde(default)]
        d1_bars: Option<Vec<Bar>>,
        #[serde(default)]
        peer1_bars: Option<Vec<Bar>>,
        #[serde(default = "default_peer_sign")]
        peer1_sign: f64,
        #[serde(default)]
        peer2_bars: Option<Vec<Bar>>,
        #[serde(default = "default_peer_sign")]
        peer2_sign: f64,
        #[serde(default)]
        macro_snapshot: Option<GlobalMacroSnapshot>,
        #[serde(default)]
        spread: Option<f64>,
        #[serde(default)]
        spread_baseline: Option<f64>,
        #[serde(default = "default_true")]
        use_learner_memory: bool,
    },
    IngestLearnerEpisode {
        episode: LearnerEpisode,
        now_ts: i64,
    },
    DreamLearnerMemory {
        now_ts: i64,
    },
    LoadAuxModel {
        kind: String,
        model_json: String,
    },
    EvaluateMacroRegime {
        input: MacroRegimeInput,
    },
    EvaluateTilt {
        input: TiltGuardInput,
    },
    EvaluateTailRisk {
        input: TailRiskInput,
    },
    EvaluateExecCost {
        input: ExecCostInput,
    },
    ScoreNewsPulse {
        headline: String,
    },
    RouteDecide {
        symbol: String,
        bars: Vec<Bar>,
        #[serde(default)]
        peer1_bars: Option<Vec<Bar>>,
        #[serde(default)]
        peer2_bars: Option<Vec<Bar>>,
        #[serde(default)]
        context: RouterContext,
    },
    DecideBars {
        symbol: String,
        bars: Vec<Bar>,
        #[serde(default)]
        peer1_bars: Option<Vec<Bar>>,
        #[serde(default)]
        peer2_bars: Option<Vec<Bar>>,
        #[serde(default)]
        vix_z_lag1: f64,
        #[serde(default)]
        tnx_ret5_lag1: f64,
        #[serde(default)]
        tick: Option<TickSnapshot>,
    },
    EvaluateExit {
        symbol: String,
        bars: Vec<Bar>,
        #[serde(default)]
        tick: Option<TickSnapshot>,
        position: OpenPositionState,
    },
    AllocateRisk {
        equity: f64,
        symbol: String,
        is_long: bool,
        base_risk_pct: f64,
        #[serde(default = "default_one")]
        forecast_vol_ratio: f64,
        #[serde(default)]
        open_legs: Vec<OpenRiskLeg>,
        #[serde(default)]
        lots: f64,
        #[serde(default = "default_step")]
        lot_step: f64,
    },
    /// The answer every app gives to a question (see [`crate::ask`]).
    AnswerQuestion {
        #[serde(flatten)]
        question: crate::ask::Question,
        #[serde(default)]
        bars: Vec<Bar>,
    },
    /// Where price is likely to end up (see [`crate::price_range`]). `check` answers while the switch is off, for
    /// tests that every app gives the same numbers; no app sends it.
    PriceRange {
        symbol: String,
        timeframe: String,
        hours: i64,
        bars: Vec<Bar>,
        now: i64,
        #[serde(default)]
        price_age_secs: Option<f64>,
        #[serde(default)]
        price_now: Option<f64>,
        #[serde(default)]
        check: bool,
    },
    /// Whether the range may be shown at all.
    PriceRangeOn,
    /// The labelled boxes for a kind of question ("size", "room", "swap", "stop_out",
    /// "price_check", "partial"). See [`crate::adviser::boxes`].
    AdviserBoxes {
        kind: String,
    },
    /// The boxes a typed question opens, filled in only where code is certain. Null opens the
    /// list of kinds. A draft for the trader to check, never an answer.
    AdviserPrefill {
        text: String,
    },
    /// The answer from app figures and filled-in boxes. No language model.
    AdviserAnswer {
        form: crate::adviser::Form,
        #[serde(default)]
        held: Option<String>,
    },
    ChatLm {
        prompt: String,
        #[serde(default)]
        context: String,
        #[serde(default = "default_max_toks")]
        max_tokens: usize,
    },
}

fn default_one() -> f64 {
    1.0
}
fn default_step() -> f64 {
    0.01
}
fn default_max_toks() -> usize {
    48
}
fn default_v10_tier() -> String {
    "hft_active".to_string()
}
fn default_peer_sign() -> f64 {
    1.0
}
fn default_true() -> bool {
    true
}

#[derive(Serialize)]
struct EdgeResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn ok_val(v: serde_json::Value) -> String {
    serde_json::to_string(&EdgeResponse {
        ok: true,
        result: Some(v),
        error: None,
    })
    .unwrap_or_else(|_| r#"{"ok":false,"error":"serialize_failed"}"#.into())
}

fn err_msg(msg: impl Into<String>) -> String {
    serde_json::to_string(&EdgeResponse {
        ok: false,
        result: None,
        error: Some(msg.into()),
    })
    .unwrap_or_else(|_| r#"{"ok":false,"error":"serialize_failed"}"#.into())
}

/// The model for this track. The daily and intraday ones never stand in for each other.
fn v9_for<'a>(state: &'a EdgeAiState, track: &str) -> Result<&'a NexusV9EdgeModel, String> {
    let key = match track.trim().to_ascii_lowercase().as_str() {
        "daily" | "d1" | "track1a" => "daily",
        _ => "intraday",
    };
    state.v9_models.get(key).ok_or_else(|| {
        format!("nexus v9.2 '{key}' model not loaded in edge AI — call load_v9_model first")
    })
}

fn handle(req: EdgeAiRequest) -> Result<serde_json::Value, String> {
    match req {
        EdgeAiRequest::Status => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let mut syms: Vec<String> = guard.markets.keys().cloned().collect();
            syms.sort();
            let lm_info = guard.trade_lm.as_ref().map(|lm| {
                json!({
                    "loaded": true,
                    "version": lm.version,
                    "vocab": lm.vocab.len(),
                    "bpe": lm.is_bpe(),
                    "loops": lm.loops,
                    "engram_size": lm.engram_size,
                    "controller_accuracy": lm.controller_accuracy,
                    "domain_accuracy": lm.domain_accuracy,
                })
            });
            let router_info = guard.router.as_ref().map(|r| {
                json!({
                    "loaded": true,
                    "version": r.version,
                    "num_experts": r.num_experts,
                    "hidden_dim": r.hidden_dim,
                })
            });
            let mut aux_keys: Vec<String> = guard.aux_models.keys().cloned().collect();
            aux_keys.sort();
            let mut v9_tracks: Vec<String> = guard.v9_models.keys().cloned().collect();
            v9_tracks.sort();
            let v10_info = guard.v10_model.as_ref().map(|m| {
                json!({
                    "loaded": true,
                    "version": m.version,
                    "model_name": m.model_name,
                    "feat_dim": m.feat_dim,
                    "student_params": m.student_params,
                })
            });
            Ok(json!({
                "loaded_markets": syms,
                "trade_lm": lm_info.unwrap_or_else(|| json!({"loaded": false})),
                "router": router_info.unwrap_or_else(|| json!({"loaded": false})),
                "aux_models": aux_keys,
                "v9_tracks": v9_tracks,
                "v10_model": v10_info.unwrap_or_else(|| json!({"loaded": false})),
                "v11_model": guard.v11_model.as_ref().map(|m| json!({
                    "loaded": true,
                    "version": m.version,
                    "model_name": m.model_name,
                    "feat_dim": m.feat_dim,
                    "student_params": m.student_params,
                    "teacher_params": m.teacher_params,
                })).unwrap_or_else(|| json!({"loaded": false})),
                "learner_nodes": guard.learner_memory.nodes.len(),
                "learner_dreams": guard.learner_memory.total_dreams,
            }))
        }
        EdgeAiRequest::LoadMarketModel { symbol, model_json } => {
            let mm: PerMarketModel =
                serde_json::from_str(&model_json).map_err(|e| format!("invalid market model json: {e}"))?;
            let sym = if symbol.trim().is_empty() {
                normalize_symbol(&mm.symbol)
            } else {
                normalize_symbol(&symbol)
            };
            let gate = mm.gate();
            let compiled = mm.nexus.as_ref().and_then(CompiledNexusKernel::compile);
            let scratch = compiled.as_ref().map(CompiledNexusKernel::new_scratch);
            let fast_compiled = compiled.is_some();
            let feat_dim = mm.mean.len();
            let model_name = mm.model_name.clone();
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.markets.insert(
                sym.clone(),
                CachedMarketAi {
                    model: mm,
                    compiled,
                    scratch,
                },
            );
            Ok(json!({
                "symbol": sym,
                "model_name": model_name,
                "feat_dim": feat_dim,
                "simd_f32_compiled": fast_compiled,
                "evidence_pass": gate.pass,
                "evidence_status": gate.status,
                "evidence_reason": gate.reason,
            }))
        }
        EdgeAiRequest::LoadTradeLm { model_json } => {
            let lm = TradeLm::from_json_str(&model_json)?;
            let info = json!({
                "version": lm.version,
                "vocab": lm.vocab.len(),
                "bpe": lm.is_bpe(),
                "int8_quantized": lm.q_wo.is_some(),
                "loops": lm.loops,
                "engram_size": lm.engram_size,
                "controller_accuracy": lm.controller_accuracy,
                "domain_accuracy": lm.domain_accuracy,
            });
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.trade_lm = Some(lm);
            Ok(info)
        }
        EdgeAiRequest::LoadRouter { router_json } => {
            let rw: NexusRouterWeights = serde_json::from_str(&router_json)
                .map_err(|e| format!("invalid router json: {e}"))?;
            let info = json!({
                "version": rw.version,
                "num_experts": rw.num_experts,
                "hidden_dim": rw.hidden_dim,
            });
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.router = Some(rw);
            Ok(info)
        }
        EdgeAiRequest::LoadV9Model { track, model_json } => {
            let m = NexusV9EdgeModel::from_json_str(&model_json)?;
            let key = if track.trim().is_empty() {
                m.track.trim().to_ascii_lowercase()
            } else {
                track.trim().to_ascii_lowercase()
            };
            let key = if key.is_empty() { "intraday".to_string() } else { key };
            let info = json!({
                "track": key,
                "version": m.version,
                "model_name": m.model_name,
                "feat_dim": m.feat_dim,
                "hidden_dim": m.hidden_dim,
                "student_params": m.student_params,
                "entry_thr": m.entry_thr,
                "entry_gap": m.entry_gap,
            });
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.v9_models.insert(key, m);
            Ok(info)
        }
        EdgeAiRequest::DecideV9Bars {
            symbol,
            track,
            bars,
            cost_atr,
            spread,
        } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let m = v9_for(&guard, &track)?;
            let dec = crate::nexus_v9_use::decide(m, &symbol, &bars, cost_atr, spread)?;
            serde_json::to_value(dec).map_err(|e| e.to_string())
        }
        EdgeAiRequest::LoadV10Model { model_json } => {
            let m = NexusV10EdgeModel::from_json_str(&model_json)?;
            let info = json!({
                "version": m.version,
                "model_name": m.model_name,
                "feat_dim": m.feat_dim,
                "d_model": m.d_model,
                "n_loops": m.n_loops,
                "student_params": m.student_params,
            });
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.v10_model = Some(m);
            Ok(info)
        }
        EdgeAiRequest::DecideV10Bars {
            symbol,
            tier,
            bars,
            m15_bars,
            h4_bars: _,
            d1_bars: _,
            peer1_bars,
            peer1_sign,
            peer2_bars,
            peer2_sign,
            spread,
            use_learner_memory,
        } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let m = guard
                .v10_model
                .as_ref()
                .ok_or_else(|| "nexus v10 model not loaded in edge AI — call load_v10_model first".to_string())?;
            let p1 = peer1_bars.as_deref().map(|b| (b, peer1_sign));
            let p2 = peer2_bars.as_deref().map(|b| (b, peer2_sign));
            let mem = if use_learner_memory { Some(&guard.learner_memory) } else { None };
            let dec = m.decide_with_memory(&symbol, &tier, &bars, m15_bars.as_deref(), p1, p2, spread, mem)?;
            serde_json::to_value(dec).map_err(|e| e.to_string())
        }
        EdgeAiRequest::LoadV11Model { model_json } => {
            let m = NexusV11EdgeProModel::from_json_str(&model_json)?;
            let info = json!({
                "version": m.version,
                "model_name": m.model_name,
                "feat_dim": m.feat_dim,
                "d_model": m.d_model,
                "n_loops": m.n_loops,
                "student_params": m.student_params,
                "teacher_params": m.teacher_params,
            });
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.v11_model = Some(m);
            Ok(info)
        }
        EdgeAiRequest::DecideV11Bars {
            symbol,
            tier,
            bars,
            m15_bars,
            h4_bars,
            d1_bars,
            peer1_bars,
            peer1_sign,
            peer2_bars,
            peer2_sign,
            macro_snapshot,
            spread,
            spread_baseline,
            use_learner_memory,
        } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let m = guard
                .v11_model
                .as_ref()
                .ok_or_else(|| "nexus v11 model not loaded in edge AI — call load_v11_model first".to_string())?;
            let p1 = peer1_bars.as_deref().map(|b| (b, peer1_sign));
            let p2 = peer2_bars.as_deref().map(|b| (b, peer2_sign));
            let mem = if use_learner_memory { Some(&guard.learner_memory) } else { None };
            let dec = m.decide_with_mtf_memory(
                &symbol,
                &tier,
                &bars,
                m15_bars.as_deref(),
                h4_bars.as_deref(),
                d1_bars.as_deref(),
                p1,
                p2,
                macro_snapshot.as_ref(),
                spread,
                spread_baseline,
                mem,
            )?;
            serde_json::to_value(dec).map_err(|e| e.to_string())
        }
        EdgeAiRequest::IngestLearnerEpisode { episode, now_ts } => {
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let accepted = guard.learner_memory.ingest_settled_trade(episode, now_ts);
            Ok(json!({
                "accepted": accepted,
                "pending_episodes": guard.learner_memory.episodes.len(),
            }))
        }
        EdgeAiRequest::DreamLearnerMemory { now_ts } => {
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let consolidated = guard.learner_memory.dream(now_ts);
            Ok(json!({
                "consolidated": consolidated,
                "nodes": guard.learner_memory.nodes.len(),
                "total_dreams": guard.learner_memory.total_dreams,
            }))
        }
        EdgeAiRequest::LoadAuxModel { kind, model_json } => {
            let m: CompactMlpModel = serde_json::from_str(&model_json)
                .map_err(|e| format!("invalid aux model json: {e}"))?;
            let k = kind.trim().to_ascii_lowercase();
            let name = m.model_name.clone();
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            guard.aux_models.insert(k.clone(), m);
            Ok(json!({ "kind": k, "model_name": name }))
        }
        EdgeAiRequest::EvaluateMacroRegime { input } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let out = evaluate_macro_regime(guard.aux_models.get("macro_regime"), &input);
            serde_json::to_value(out).map_err(|e| e.to_string())
        }
        EdgeAiRequest::EvaluateTilt { input } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let out = evaluate_tilt_guard(guard.aux_models.get("tilt_guard"), &input);
            serde_json::to_value(out).map_err(|e| e.to_string())
        }
        EdgeAiRequest::EvaluateTailRisk { input } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let out = evaluate_tail_risk(guard.aux_models.get("tail_risk"), &input);
            serde_json::to_value(out).map_err(|e| e.to_string())
        }
        EdgeAiRequest::EvaluateExecCost { input } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let out = evaluate_exec_cost(guard.aux_models.get("exec_cost"), &input);
            serde_json::to_value(out).map_err(|e| e.to_string())
        }
        EdgeAiRequest::ScoreNewsPulse { headline } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let out = score_news_pulse(guard.aux_models.get("news_pulse"), &headline);
            serde_json::to_value(out).map_err(|e| e.to_string())
        }
        EdgeAiRequest::RouteDecide {
            symbol,
            bars,
            peer1_bars,
            peer2_bars,
            context,
        } => {
            let sym = normalize_symbol(&symbol);
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let router = guard.router.clone().unwrap_or_default();
            let native_model = guard.markets.get(&sym).map(|e| &e.model);
            let peer_model = verified_zero_shot_peer(&sym)
                .and_then(|ps| guard.markets.get(ps))
                .map(|e| &e.model);
            let pool = SpecialistPool {
                native_model,
                peer_model,
                macro_model: None,
                peer1_bars: peer1_bars.as_deref(),
                peer2_bars: peer2_bars.as_deref(),
                drift_report: None,
            };
            let routed = router.route(&sym, &bars, &context, &pool);
            serde_json::to_value(routed).map_err(|e| e.to_string())
        }
        EdgeAiRequest::DecideBars {
            symbol,
            bars,
            peer1_bars,
            peer2_bars,
            vix_z_lag1,
            tnx_ret5_lag1,
            tick,
        } => {
            let sym = normalize_symbol(&symbol);
            let mut guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let entry = guard
                .markets
                .get_mut(&sym)
                .ok_or_else(|| format!("market model '{sym}' not loaded in edge AI"))?;
            let mm = &entry.model;
            if !mm.may_call(&bars) {
                return Err(crate::nexus_v9_use::NOT_COVERED.into());
            }
            let fdim = mm.mean.len();
            let cross = CrossAssetContext {
                peer1_bars: peer1_bars.as_deref(),
                peer2_bars: peer2_bars.as_deref(),
                vix_z_lag1,
                tnx_ret5_lag1,
            };
            let (raw_vec, scale_base) = if fdim == MTF_V6_FEATURES {
                let (v50, sc) = extract_mtf_v6_features(&bars, tick, mm.decision_tf_min, Some(&cross))
                    .ok_or_else(|| "need at least 25 bars for Nexus v6".to_string())?;
                (v50.to_vec(), sc)
            } else if fdim != MTF_FEATURES {
                return Err(format!("the {sym} model needs daily stock features that are not available here"));
            } else {
                let (v38, sc) = extract_mtf_features(&bars, tick)
                    .ok_or_else(|| "need at least 25 bars for Nexus v5".to_string())?;
                (v38.to_vec(), sc)
            };
            let spread_in_scale = tick
                .filter(|t| t.ask > t.bid && scale_base > 0.0)
                .map(|t| (t.ask - t.bid) / scale_base);
            let seq = extract_bar_sequence(&bars, mm.decision_tf_min, 8);

            let out = if let (Some(ck), Some(sc)) = (&entry.compiled, &mut entry.scratch) {
                let mut xn = vec![0.0; fdim];
                for j in 0..fdim {
                    xn[j] = ((raw_vec[j] - mm.mean[j]) / mm.std[j].max(1e-3)).clamp(-8.0, 8.0);
                }
                ck.predict_fast(&xn, Some(&seq), spread_in_scale, sc)
            } else {
                mm.predict_slice_with_seq_and_spread(&raw_vec, Some(&seq), spread_in_scale).2
            };
            let gate = mm.gate();
            let action = if !gate.pass {
                "WAIT"
            } else if out.probs[0] >= mm.gate_prob && (out.probs[0] - out.probs[1]) >= mm.gate_gap {
                "BUY"
            } else if out.probs[1] >= mm.gate_prob && (out.probs[1] - out.probs[0]) >= mm.gate_gap {
                "SELL"
            } else {
                "WAIT"
            };
            Ok(json!({
                "symbol": sym,
                "model_name": mm.model_name,
                "action": action,
                "probs": out.probs,
                "pred_vol": out.pred_vol,
                "loops_used": out.loops_used,
                "control_state": out.state,
                "evidence_pass": gate.pass,
                "evidence_status": gate.status,
                "evidence_reason": gate.reason,
            }))
        }
        EdgeAiRequest::EvaluateExit {
            symbol,
            bars,
            tick,
            position,
        } => {
            let sym = normalize_symbol(&symbol);
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let dec = if let Some(entry) = guard.markets.get(&sym).filter(|e| e.model.may_call(&bars)) {
                entry
                    .model
                    .evaluate_open_trade(&bars, tick, &position)
                    .ok_or_else(|| "need at least 25 bars for AI exit evaluation".to_string())?
            } else {
                let neutral = crate::nexus_kernel::NexusOutput {
                    probs: [1.0 / 3.0; 3],
                    pred_vol: 0.0,
                    loops_used: 0,
                    engram_gate_mean: 0.0,
                    state: crate::nexus_kernel::ControlState::FastExitK1,
                };
                NexusExitPolicy::default().evaluate(&position, &neutral)
            };
            serde_json::to_value(dec).map_err(|e| e.to_string())
        }
        EdgeAiRequest::AllocateRisk {
            equity,
            symbol,
            is_long,
            base_risk_pct,
            forecast_vol_ratio,
            open_legs,
            lots,
            lot_step,
        } => {
            let alloc = PortfolioRiskAllocator::for_account_equity(equity);
            let res = alloc.allocate_risk_pct(
                &open_legs,
                &symbol,
                is_long,
                base_risk_pct,
                forecast_vol_ratio,
            );
            let mode = select_hybrid_exit_mode(equity, lots, lot_step, &symbol);
            Ok(json!({
                "allocation": res,
                "recommended_exit_mode": mode,
            }))
        }
        EdgeAiRequest::AnswerQuestion { question, bars } => {
            serde_json::to_value(crate::ask::answer(&question, &bars)).map_err(|e| e.to_string())
        }
        EdgeAiRequest::PriceRange { symbol, timeframe, hours, bars, now, price_age_secs, price_now, check } => {
            if !check && !crate::price_range::on() {
                return Err(crate::price_range::NOT_HERE.into());
            }
            crate::price_range::range(&symbol, &timeframe, hours, &bars, now, price_age_secs, price_now).and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
        }
        EdgeAiRequest::PriceRangeOn => Ok(json!(crate::price_range::on())),
        EdgeAiRequest::AdviserBoxes { kind } => Ok(json!({ "kind": kind, "boxes": crate::adviser::boxes(&kind) })),
        EdgeAiRequest::AdviserPrefill { text } => Ok(json!({ "draft": crate::adviser::prefill(&text).map(|f| json!({
            "kind": f.kind, "n": f.n, "side": f.side, "day": f.day,
            "parts": f.parts.iter().map(|p| json!({ "pct": p.pct, "price": p.price })).collect::<Vec<_>>(),
            "empty": crate::adviser::empty_boxes(&f),
        })) })),
        EdgeAiRequest::AdviserAnswer { form, held } => {
            let empty = crate::adviser::empty_boxes(&form);
            let d = crate::adviser::answer_boxes(&form, held.as_deref());
            Ok(json!({ "decision": d, "empty": empty }))
        }
        EdgeAiRequest::ChatLm {
            prompt,
            context,
            max_tokens,
        } => {
            let guard = state().lock().map_err(|_| "edge_ai_lock_poisoned".to_string())?;
            let lm = guard
                .trade_lm
                .as_ref()
                .ok_or_else(|| "trade_lm not loaded in edge AI — call load_trade_lm first".to_string())?;
            let max_n = max_tokens.clamp(1, 96);
            let reply = if context.trim().is_empty() {
                lm.ask(&prompt, max_n)
            } else {
                lm.ask_with_context(&context, &prompt, max_n)
            };
            Ok(json!({
                "reply": reply,
                "version": lm.version,
                "vocab": lm.vocab.len(),
                "bpe": lm.is_bpe(),
                "int8_quantized": lm.q_wo.is_some(),
            }))
        }
    }
}

/// Unified pure-Rust on-device AI entrypoint for Browser WASM, Android JNI, iOS C-FFI & Desktop.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_edge_ai(input_json: &str) -> String {
    match serde_json::from_str::<EdgeAiRequest>(input_json) {
        Ok(req) => match handle(req) {
            Ok(v) => ok_val(v),
            Err(e) => err_msg(e),
        },
        Err(e) => err_msg(format!("invalid_edge_ai_request: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MSFT's model learned from 28 daily stock features. Given the first 28 of the 38
    /// candle features it still answered, and the router took that as a tested vote.
    #[test]
    fn a_model_is_never_fed_another_models_features() {
        let base = crate::market_models::resolve_models_dir();
        let raw = std::fs::read_to_string(base.join("futures/MSFT.json")).expect("MSFT.json");
        let model: PerMarketModel = serde_json::from_str(&raw).unwrap();
        assert_eq!(model.mean.len(), 28);
        let mut model = model;
        model.evidence = Some(crate::evidence::passing());
        let bars: Vec<Bar> = (0..120)
            .map(|i| {
                let c = 400.0 + f64::from(i);
                Bar { time: 1_730_000_000 + i64::from(i) * 900, open: c - 0.5, high: c + 1.0, low: c - 1.0, close: c, volume: 100.0 }
            })
            .collect();
        assert!(model.predict_bars_with_cross_context(&bars, None, None).is_none());
        let pool = SpecialistPool { native_model: Some(&model), ..Default::default() };
        let routed = NexusRouterWeights::default().route("MSFT", &bars, &RouterContext::default(), &pool);
        assert_eq!((routed.action.as_str(), routed.primary_expert.as_str()), ("WAIT", "abstain_cash"));
    }

    #[test]
    fn a_missing_track_is_an_error_not_the_other_tracks_answer() {
        let state = EdgeAiState::default();
        assert!(v9_for(&state, "D1").is_err());
        let mut state = state;
        let raw = std::fs::read_to_string(crate::market_models::resolve_models_dir().join("nexus_v92_daily.json")).unwrap();
        state.v9_models.insert("daily".into(), NexusV9EdgeModel::from_json_str(&raw).unwrap());
        assert!(v9_for(&state, "D1").is_ok());
        assert!(v9_for(&state, "intraday").is_err());
    }

    #[test]
    fn the_adviser_answers_from_boxes_without_any_model_loaded() {
        let call = |v: serde_json::Value| serde_json::from_str::<serde_json::Value>(&evaluate_edge_ai(&v.to_string())).unwrap()["result"].clone();
        assert_eq!(call(json!({"op": "adviser_boxes", "kind": "size"}))["boxes"].as_array().unwrap().len(), 10);
        let form = json!({"kind": "size", "n": {"equity": 5000, "risk_pct": 1, "stop_pips": 20, "pip_value": 10}});
        let a = call(json!({"op": "adviser_answer", "form": form}));
        assert_eq!((a["decision"]["verdict"].as_str(), a["decision"]["numbers"]["lots"].as_f64()), (Some("ALLOW"), Some(0.25)));
        let a = call(json!({"op": "adviser_answer", "form": {"kind": "size", "n": {"equity": 5000}}}));
        assert_eq!((a["decision"]["verdict"].as_str(), a["empty"].clone()), (Some("MISSING"), json!(["risk_pct", "stop_pips", "pip_value"])));
        assert!(call(json!({"op": "adviser_prefill", "text": "how big should I go"}))["draft"].is_null());
    }

    #[test]
    fn edge_ai_runs_nexus_v6_decision_and_tradelm_v5_locally() {
        let base = crate::market_models::resolve_models_dir();
        // 1. Load Nexus v6 BTCUSD (50-feat Cross-Asset + ChebyKAN + ObliviousGBDT!)
        let btc_json = std::fs::read_to_string(base.join("markets/BTCUSD.json")).expect("BTCUSD.json");
        let load_m = evaluate_edge_ai(
            &json!({"op": "load_market_model", "symbol": "BTCUSD", "model_json": btc_json}).to_string(),
        );
        let lv: serde_json::Value = serde_json::from_str(&load_m).unwrap();
        assert_eq!(lv["ok"], true, "{load_m}");
        assert_eq!(lv["result"]["feat_dim"], 50);
        assert_eq!(lv["result"]["simd_f32_compiled"], true);
        assert_eq!(lv["result"]["evidence_pass"], true);

        // 2. Score 60 synthetic bars natively via compiled f32 SIMD path
        let bars: Vec<Bar> = (0..60)
            .map(|i| {
                let c = 90_000.0 + i as f64 * 120.0;
                Bar {
                    time: 1_730_000_000 + i * 3600,
                    open: c - 40.0,
                    high: c + 90.0,
                    low: c - 80.0,
                    close: c,
                    volume: 1000.0 + (i % 5) as f64 * 100.0,
                }
            })
            .collect();
        let dec_raw = evaluate_edge_ai(
            &json!({"op": "decide_bars", "symbol": "BTCUSD", "bars": bars, "peer1_bars": bars}).to_string(),
        );
        let dv: serde_json::Value = serde_json::from_str(&dec_raw).unwrap();
        assert_eq!(dv["ok"], true, "{dec_raw}");
        assert!(matches!(dv["result"]["action"].as_str(), Some("BUY" | "SELL" | "WAIT")), "{dec_raw}");
        let answer = evaluate_edge_ai(
            &json!({"op": "answer_question", "prompt": "Mark the levels", "symbol": "BTCUSD", "timeframe": "H1", "bars": bars}).to_string(),
        );
        let av: serde_json::Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(av["result"]["intent"], "support_resistance", "{answer}");
        assert!(av["result"]["lines"].as_array().unwrap().len() >= 3);

        // 3. Load TradeLM v5 INT8 BPE & chat locally on unseen ticker PLTR!
        let lm_json = std::fs::read_to_string(base.join("trade_lm.json")).expect("trade_lm.json");
        let load_l = evaluate_edge_ai(&json!({"op": "load_trade_lm", "model_json": lm_json}).to_string());
        let llv: serde_json::Value = serde_json::from_str(&load_l).unwrap();
        assert_eq!(llv["ok"], true, "{load_l}");
        assert_eq!(llv["result"]["bpe"], true);
        assert_eq!(llv["result"]["int8_quantized"], true);

        let chat_raw = evaluate_edge_ai(
            &json!({
                "op": "chat_lm",
                "context": "future mnq curve backwardation oi rising price up cvd bullish roll active session rth",
                "prompt": "analyze future",
                "max_tokens": 36
            })
            .to_string(),
        );
        let cv: serde_json::Value = serde_json::from_str(&chat_raw).unwrap();
        assert_eq!(cv["ok"], true, "{chat_raw}");
        let reply = cv["result"]["reply"].as_str().unwrap();
        assert!(!reply.trim().is_empty(), "unexpected empty TradeLM reply");

        // 4. Load & score Nexus v9.2 Standalone Edge (both intraday & daily tracks)
        for track in ["intraday", "daily"] {
            let v9_json = std::fs::read_to_string(base.join(format!("nexus_v92_{track}.json")))
                .expect("nexus_v92 json");
            let load_v9 = evaluate_edge_ai(
                &json!({"op": "load_v9_model", "track": track, "model_json": v9_json}).to_string(),
            );
            let v9v: serde_json::Value = serde_json::from_str(&load_v9).unwrap();
            assert_eq!(v9v["ok"], true, "{load_v9}");
            assert_eq!(v9v["result"]["feat_dim"], 16);

            let dec_v9 = evaluate_edge_ai(
                &json!({"op": "decide_v9_bars", "symbol": "EURUSD", "track": track, "bars": bars})
                    .to_string(),
            );
            let d9v: serde_json::Value = serde_json::from_str(&dec_v9).unwrap();
            assert_eq!(d9v["ok"], true, "{dec_v9}");
            assert!(matches!(d9v["result"]["action"].as_str(), Some("BUY" | "SELL" | "WAIT")), "{dec_v9}");
        }

        // 5. Verify status reports loaded v9_tracks & aux_models
        let st_raw = evaluate_edge_ai(&json!({"op": "status"}).to_string());
        let stv: serde_json::Value = serde_json::from_str(&st_raw).unwrap();
        assert_eq!(stv["ok"], true);
        let tracks = stv["result"]["v9_tracks"].as_array().unwrap();
        assert!(tracks.iter().any(|v| v == "intraday"));
        assert!(tracks.iter().any(|v| v == "daily"));

        // 6. Verify Learner-1 continual memory ops (strictly causal ingest + dream)
        let last_ts = bars.last().unwrap().time;
        let ing = evaluate_edge_ai(
            &json!({
                "op": "ingest_learner_episode",
                "now_ts": last_ts,
                "episode": {
                    "symbol": "EURUSD",
                    "session_bucket": 1,
                    "vol_bucket": 1,
                    "side": 1,
                    "realized_r": -0.75,
                    "slippage_r": 0.04,
                    "exit_ts": last_ts - 3600,
                    "fingerprint": [0.2, 0.1, 0.3, 0.0, 0.1, 0.0, 0.0, 0.02]
                }
            })
            .to_string(),
        );
        let iv: serde_json::Value = serde_json::from_str(&ing).unwrap();
        assert_eq!(iv["ok"], true, "{ing}");
        assert_eq!(iv["result"]["accepted"], true);
        let drm = evaluate_edge_ai(&json!({"op": "dream_learner_memory", "now_ts": last_ts}).to_string());
        let drv: serde_json::Value = serde_json::from_str(&drm).unwrap();
        assert_eq!(drv["ok"], true, "{drm}");
        assert!(drv["result"]["nodes"].as_u64().unwrap() >= 1);

        // 7. Load & score real Kaggle-distilled Nexus v10 Wave 8 Edge Student + Learner-1 Dual-Loop
        let v10_path = base.join("nexus_v10_wave8_edge.json");
        if v10_path.is_file() {
            let v10_json = std::fs::read_to_string(&v10_path).expect("nexus_v10_wave8_edge.json");
            let lv10 = evaluate_edge_ai(&json!({"op": "load_v10_model", "model_json": v10_json}).to_string());
            let lv10v: serde_json::Value = serde_json::from_str(&lv10).unwrap();
            assert_eq!(lv10v["ok"], true, "{lv10}");
            assert_eq!(lv10v["result"]["feat_dim"], 58);

            let dv10 = evaluate_edge_ai(
                &json!({
                    "op": "decide_v10_bars",
                    "symbol": "EURUSD",
                    "tier": "hft_active",
                    "bars": bars,
                    "peer1_bars": bars,
                    "spread": 0.00015,
                    "use_learner_memory": true
                })
                .to_string(),
            );
            let dv10v: serde_json::Value = serde_json::from_str(&dv10).unwrap();
            assert_eq!(dv10v["ok"], true, "{dv10}");
            assert!(matches!(dv10v["result"]["action"].as_str(), Some("BUY" | "SELL" | "WAIT")), "{dv10}");
        }

        // 8. Load & score Nexus v11 Wave 9 XL EdgePro Student when present
        let v11_path = base.join("nexus_v11_edge_pro.json");
        if v11_path.is_file() {
            let v11_json = std::fs::read_to_string(&v11_path).expect("nexus_v11_edge_pro.json");
            let lv11 = evaluate_edge_ai(&json!({"op": "load_v11_model", "model_json": v11_json}).to_string());
            let lv11v: serde_json::Value = serde_json::from_str(&lv11).unwrap();
            assert_eq!(lv11v["ok"], true, "{lv11}");
            assert_eq!(lv11v["result"]["feat_dim"], 72);

            let dv11 = evaluate_edge_ai(
                &json!({
                    "op": "decide_v11_bars",
                    "symbol": "USDJPY",
                    "tier": "hft_active",
                    "bars": bars,
                    "spread": 0.015,
                    "spread_baseline": 0.012,
                    "use_learner_memory": true
                })
                .to_string(),
            );
            let dv11v: serde_json::Value = serde_json::from_str(&dv11).unwrap();
            assert_eq!(dv11v["ok"], true, "{dv11}");
            assert!(matches!(dv11v["result"]["action"].as_str(), Some("BUY" | "SELL" | "WAIT")), "{dv11}");
        }
    }
}
