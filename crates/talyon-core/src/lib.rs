//! gd-core — gold-desk's trade-management core.
//!
//! One crate, one behaviour, three hosts: a daemon on the desk/VPS, a foreground
//! service on the phone, and the test harness. It is the single process allowed
//! to mutate the broker; everything else (the Android app, the Python strategy
//! runtime) is a client of its HTTP/SSE API.
//!
//! Broker execution uses the native MT5 or MetaQuotes web-terminal transport.
//! The retired terminal bridge cannot be constructed by the host.

pub mod admission_cap;
#[cfg(not(target_arch = "wasm32"))]
pub mod ai_provider;
pub mod alert_rules;
#[cfg(not(target_arch = "wasm32"))]
pub mod alerts;
#[cfg(not(target_arch = "wasm32"))]
pub mod android;
#[cfg(not(target_arch = "wasm32"))]
pub mod api;
pub mod assistant;
#[cfg(not(target_arch = "wasm32"))]
pub mod broker_depth;
pub mod broker_words;
#[cfg(not(target_arch = "wasm32"))]
pub mod calendar;
#[cfg(not(target_arch = "wasm32"))]
pub mod calendar_feed;
pub mod candles;
pub mod chart_frame;
pub mod chart_studies;
pub mod clarify;
#[cfg(not(target_arch = "wasm32"))]
pub mod decision;
#[cfg(not(target_arch = "wasm32"))]
pub mod deterministic;
#[cfg(not(target_arch = "wasm32"))]
pub mod engine;
pub mod entry_preflight;
pub mod execution;
#[cfg(not(target_arch = "wasm32"))]
pub mod file_cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod host;
#[cfg(not(target_arch = "wasm32"))]
pub mod ios;
#[cfg(not(target_arch = "wasm32"))]
pub mod ledger;
pub mod legacy_rules;
pub mod market_models;
#[cfg(not(target_arch = "wasm32"))]
pub mod market_read;
pub mod market_review;
pub mod market_structure;
pub mod markup;
pub mod model;
pub mod edge_ai;
pub mod nexus_exit;
pub mod nexus_fast;
pub mod nexus_router;
pub mod portfolio_risk;
#[cfg(not(target_arch = "wasm32"))]
pub mod data_providers;
#[cfg(not(target_arch = "wasm32"))]
pub mod live_research;
#[cfg(not(target_arch = "wasm32"))]
pub mod modular;
#[cfg(not(target_arch = "wasm32"))]
pub mod modular_api;
#[cfg(not(target_arch = "wasm32"))]
pub mod multi_host;
pub mod nexus_kernel;
pub mod partials;
#[cfg(not(target_arch = "wasm32"))]
pub mod pine_import;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod price_alert_api_tests;
#[cfg(not(target_arch = "wasm32"))]
pub mod price_alerts;
pub mod receipt_policy;
#[cfg(not(target_arch = "wasm32"))]
pub mod research;
pub mod rule_facts;
pub mod rulebook;
#[cfg(not(target_arch = "wasm32"))]
pub mod rules;
pub mod rules_english;
pub mod rules_grammar;
pub mod scripts;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings;
#[cfg(not(target_arch = "wasm32"))]
pub mod signals;
pub mod speech_text;
#[cfg(not(target_arch = "wasm32"))]
pub mod strategy_english;
#[cfg(not(target_arch = "wasm32"))]
pub mod supervision;
#[cfg(not(target_arch = "wasm32"))]
pub mod telegram;
pub mod timeframe;
pub mod trade_change;
pub mod trade_lm;
#[cfg(not(target_arch = "wasm32"))]
pub mod trade_model;
#[cfg(not(target_arch = "wasm32"))]
pub mod transport;
#[cfg(not(target_arch = "wasm32"))]
pub mod transport_switch;

pub use model::*;
#[cfg(not(target_arch = "wasm32"))]
pub use settings::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod api_fixtures;
#[cfg(not(target_arch = "wasm32"))]
pub mod lifecycle;

#[cfg(any(test, target_arch = "wasm32"))]
pub mod wasm_policy;
