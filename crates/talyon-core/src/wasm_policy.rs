//! Pure execution calculations, not broker admission or account verification.
//!
//! Pass original JSON text directly: parsing and re-serializing Int64 literals
//! through JavaScript Number can lose precision before Rust receives them.
//! No result authorizes dispatch, reserves risk, or proves snapshot freshness.
use crate::{
    execution,
    model::{AccountSnapshot, BrokerCommand, SymbolSpec},
};
use serde::{Deserialize, Serialize};

const MAX_INPUT_BYTES: usize = 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    ProtectedEntryRisk {
        command: BrokerCommand,
        snapshot: AccountSnapshot,
    },
    SizeForBudget {
        spec: SymbolSpec,
        budget: f64,
        per_lot: f64,
        allow_minimum: bool,
    },
    PartialCloseVolume {
        spec: SymbolSpec,
        volume: f64,
        fraction: f64,
    },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Calculation {
    ProtectedEntryRisk { risk_cash: f64 },
    SizeForBudget { volume: f64 },
    PartialCloseVolume { volume: Option<f64> },
}

#[derive(Serialize)]
#[serde(untagged)]
enum Response {
    Success { ok: bool, result: Calculation },
    Failure { ok: bool, error: String },
}

fn calculate(request: Request) -> Result<Calculation, String> {
    match request {
        Request::ProtectedEntryRisk { command, snapshot } => {
            if !command.is_entry() {
                return Err("entry_command_required".into());
            }
            let risk_cash = execution::entry_risk(&command, &snapshot)?
                .ok_or_else(|| "entry_command_required".to_owned())?;
            Ok(Calculation::ProtectedEntryRisk { risk_cash })
        }
        Request::SizeForBudget {
            spec,
            budget,
            per_lot,
            allow_minimum,
        } => {
            let volume = execution::size_for_budget(&spec, budget, per_lot, allow_minimum)?;
            Ok(Calculation::SizeForBudget { volume })
        }
        Request::PartialCloseVolume {
            spec,
            volume,
            fraction,
        } => {
            let volume = execution::partial_close_volume(volume, fraction, &spec)?;
            Ok(Calculation::PartialCloseVolume { volume })
        }
    }
}

/// Bounded, synchronous preview using the same formulas as native gd-core.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_execution_policy(input_json: &str) -> String {
    let result = if input_json.len() > MAX_INPUT_BYTES {
        Err("input_too_large".to_owned())
    } else {
        serde_json::from_str::<Request>(input_json)
            .map_err(|_| "invalid_request".to_owned())
            .and_then(calculate)
    };
    let result = result.and_then(|calculation| {
        let finite = match &calculation {
            Calculation::ProtectedEntryRisk { risk_cash } => risk_cash.is_finite(),
            Calculation::SizeForBudget { volume } => volume.is_finite(),
            Calculation::PartialCloseVolume { volume } => volume.is_none_or(f64::is_finite),
        };
        if finite {
            Ok(calculation)
        } else {
            Err("non_finite_calculation".into())
        }
    });
    let response = match result {
        Ok(result) => Response::Success { ok: true, result },
        Err(error) => Response::Failure { ok: false, error },
    };
    serde_json::to_string(&response).expect("finite execution calculation response")
}

#[cfg(test)]
mod tests;

/// Pure receipt decision: the caller must atomically persist Fresh before any
/// dispatch. Replay (including corrupt-result refusal) never releases risk.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_receipt_start(input_json: &str) -> String {
    receipt::evaluate(input_json)
}
mod receipt;

/// Pre-reservation checks only. Hosts must establish authority and book
/// completeness and enforce the shared cap before atomic reservation/dispatch.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_entry_preflight(input_json: &str) -> String {
    preflight::evaluate(input_json)
}
mod preflight;

/// Pure cap preview using host-trusted strategy settings. The host still owns
/// provider authority, current committed exposure and atomic reservation.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_admission_cap(input_json: &str) -> String {
    cap::evaluate(input_json)
}
mod cap;

/// The trader's own rules and the checks on a new order, for a broker session the browser
/// holds itself. One operation in, one answer out; see `desk`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_desk(input_json: &str) -> String {
    desk::evaluate(input_json)
}
mod desk;

/// Native chart formulas only, with explicit null warmup samples.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_chart_study(input_json: &str) -> String {
    chart::evaluate(input_json)
}
mod chart;

/// Pure native chart annotations over caller-supplied candles and settings.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_chart_markup(input_json: &str) -> String {
    markup::evaluate(input_json)
}
mod markup;

/// One quote or order-flow mark against one price alert (`crate::alert_rules`):
/// the same rule the phone engine and the hub backstop use.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_price_alert(input_json: &str) -> String {
    crate::alert_rules::evaluate_json(input_json)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_chart_script(input_json: &str) -> String {
    script::evaluate(input_json)
}
mod script;

/// Pure Pine Script v4/v5/v6 evaluation in WASM (no I/O, deterministic).
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_pine_run(input_json: &str) -> String {
    let out = match serde_json::from_str::<talyon_pine::RunRequest>(input_json) {
        Ok(req) => talyon_pine::run(&req, &talyon_pine::Limits::default()),
        Err(e) => talyon_pine::RunOutput {
            error: Some(talyon_pine::PineError::plain(format!(
                "invalid request: {e}"
            ))),
            ..Default::default()
        },
    };
    serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
}

/// Pure Pine Script dual-mode strategy backtester in WASM.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_pine_backtest(input_json: &str) -> String {
    let out = match serde_json::from_str::<talyon_pine::BacktestRequest>(input_json) {
        Ok(req) => talyon_pine::backtest(&req, &talyon_pine::Limits::default()),
        Err(e) => talyon_pine::BacktestOutput {
            chart: talyon_pine::RunOutput {
                error: Some(talyon_pine::PineError::plain(format!(
                    "invalid request: {e}"
                ))),
                ..Default::default()
            },
            ..Default::default()
        },
    };
    serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
}

/// Pure Pine Script Grid / Genetic optimizer in WASM.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_pine_optimize(input_json: &str) -> String {
    let out = match serde_json::from_str::<talyon_pine::OptimizeRequest>(input_json) {
        Ok(req) => talyon_pine::optimize(&req, &talyon_pine::Limits::default()),
        Err(e) => talyon_pine::OptimizeOutput {
            error: Some(talyon_pine::PineError::plain(format!(
                "invalid request: {e}"
            ))),
            ..Default::default()
        },
    };
    serde_json::to_string(&out).unwrap_or_else(|_| "{}".into())
}

/// Built-in 34+ study catalog JSON for web & mobile charts.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn study_catalog_json() -> String {
    serde_json::to_string(&talyon_pine::ta::study_catalog()).unwrap_or_else(|_| "[]".into())
}

/// Compute any built-in chart study in WASM.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_study_compute(input_json: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Req {
        id: String,
        #[serde(default = "def_p")]
        period: usize,
        param2: Option<f64>,
        bars: Vec<talyon_pine::Bar>,
    }
    fn def_p() -> usize {
        14
    }
    match serde_json::from_str::<Req>(input_json)
        .map_err(|e| format!("study request: {e}"))
        .and_then(|req| talyon_pine::ta::compute_study(&req.bars, &req.id, req.period, req.param2))
    {
        Ok(res) => serde_json::to_string(&res).unwrap_or_else(|_| "{}".into()),
        Err(e) => serde_json::json!({"error": e}).to_string(),
    }
}

/// Market structure (swings, BOS, CHoCH, order blocks), each event stamped
/// with the candle at which it became known. Same code as the Android host.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_market_structure(input_json: &str) -> String {
    crate::market_structure::evaluate_json(input_json)
}

/// Order-flow studies over bar frames: `{"op":"footprint"|"profile"|"merge",...}`.
/// Same code as the Android host and the hub.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn evaluate_orderflow(input_json: &str) -> String {
    talyon_orderflow::json_api::evaluate_json(input_json)
}

/// The order-flow engine running in the browser, for data that must stay on
/// the member's device (their own futures subscription). It returns the same
/// frames the hub streams.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub struct OrderflowSession(talyon_orderflow::json_api::Session);

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
impl OrderflowSession {
    /// `config_json` is a gd-orderflow engine config. Throws on a bad config.
    #[cfg_attr(
        target_arch = "wasm32",
        wasm_bindgen::prelude::wasm_bindgen(constructor)
    )]
    pub fn new(config_json: &str) -> Result<OrderflowSession, String> {
        talyon_orderflow::json_api::Session::new(config_json).map(OrderflowSession)
    }
    pub fn meta(&self) -> String {
        self.0.meta()
    }
    /// Venue bits and kind bits (heat 1, trades 2, bar 4, dom 8, tape 16, mark 32, status 64).
    pub fn set_view(&mut self, mask: u8, kinds: u8) {
        self.0.set_view(mask, talyon_orderflow::frame::Kinds(kinds));
    }
    pub fn push(&mut self, msg_json: &str) -> String {
        self.0.push_json(msg_json)
    }
    /// `now_ms` as f64: JavaScript numbers.
    pub fn advance(&mut self, now_ms: f64) -> String {
        self.0.advance(now_ms as i64)
    }
    /// One dxLink message from the member's own futures feed; `reset` after
    /// a reconnect. The result adds `notice` (authorized / unauthorized / error).
    pub fn push_dxlink(&mut self, text: &str, now_ms: f64, reset: bool) -> String {
        self.0.push_dxlink(text, now_ms as i64, reset)
    }
}

/// The dxLink messages to send after connecting, as a JSON array of strings.
/// The token stays in the browser: it is only put into the AUTH message.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn dxlink_handshake(token: &str, symbol: &str, order_source: &str) -> String {
    let t = (!token.is_empty()).then_some(token);
    serde_json::to_string(&talyon_orderflow::dxlink::handshake(
        t,
        symbol,
        order_source,
    ))
    .unwrap_or_else(|_| "[]".into())
}

/// Re-request the book after a gap: the remove then add messages.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn dxlink_resubscribe(symbol: &str, order_source: &str) -> String {
    serde_json::to_string(&[
        talyon_orderflow::dxlink::subscription("remove", symbol, order_source),
        talyon_orderflow::dxlink::subscription("add", symbol, order_source),
    ])
    .unwrap_or_else(|_| "[]".into())
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn dxlink_keepalive() -> String {
    talyon_orderflow::dxlink::keepalive()
}

/// The COMEX gold contract to follow now (`root` "GC" or "MGC"):
/// `{"short":"GCZ6","dxlink":"/GCZ26:XCEC","roll_ms":...}`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn gold_front_contract(now_ms: f64, root: &str) -> String {
    let c = talyon_orderflow::roll::front(now_ms as i64);
    serde_json::json!({"short": c.short(root), "dxlink": c.dxlink(root), "roll_ms": c.roll_ms})
        .to_string()
}

/// Every market a customer's own CME data covers, for lists and symbol matching.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn cme_markets() -> String {
    talyon_orderflow::markets::list_json()
}

/// The market a broker's symbol is, as in [`cme_markets`], or "null".
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn cme_market(symbol: &str) -> String {
    talyon_orderflow::markets::chart_json(symbol)
}

/// The contract of `root` ("ES", "MES") to follow now, as [`gold_front_contract`], or "null".
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn cme_front_contract(now_ms: f64, root: &str) -> String {
    talyon_orderflow::markets::front_json(now_ms as i64, root)
}

/// Every chart study, what it shows and how each of its lines is drawn.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn study_catalogue() -> String {
    serde_json::json!({"studies": talyon_studies::catalogue::catalogue()}).to_string()
}

/// `{"bars": [...], "specs": [{"key": "mfi"}]}` drawn: `{"studies", "failed"}`, or `{"error"}`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn chart_studies(request: &str) -> String {
    #[derive(Deserialize)]
    struct Ask {
        bars: Vec<talyon_studies::Bar>,
        specs: Vec<serde_json::Value>,
    }
    let drawn = serde_json::from_str::<Ask>(request)
        .map_err(|e| e.to_string())
        .and_then(|a| talyon_studies::catalogue::draw(&a.bars, &a.specs).map_err(str::to_string));
    match drawn {
        Ok((studies, failed)) => serde_json::json!({"studies": studies, "failed": failed}),
        Err(error) => serde_json::json!({"error": error}),
    }
    .to_string()
}

#[cfg(test)]
mod orderflow_tests {
    #[test]
    fn studies_and_session_are_reachable() {
        assert!(
            super::evaluate_orderflow(
                "{\"op\":\"merge\",\"bars\":[],\"dur_ms\":60000,\"tick\":100}"
            )
            .contains("\"ok\":true")
        );
        assert!(super::OrderflowSession::new("{}").is_err());
    }
}
