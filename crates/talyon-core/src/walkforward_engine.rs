//! The walk-forward test on the engine: the strategy's stored candles go
//! through the research walk-forward (`research::validation`), and what comes
//! out is saved on the strategy as its evidence, which is what the Quality
//! gate reads.
//!
//! The research walk-forward replays bid/ask ticks, and the engine keeps
//! candles, so each candle is turned into four ticks (open, then the extreme
//! the candle visited first, the other extreme, close) with the market's
//! assumed spread on top. That is an approximation and it is not hidden: the
//! test is honest about the candles, not a tick-by-tick history.
//!
//! The split is fixed: the last 30% of the candles is a holdout nothing is
//! chosen on, and the 70% before it is three expanding train/test folds. Only
//! the holdout is judged by the gate.
use super::*;
use crate::research::evidence::{WalkForwardEvidence, evidence_from_trades};
use crate::research::validation::{self, Candidate, CompareRequest, Comparison, Window};

/// The fewest candles a walk-forward test will run on.
pub const MIN_BARS: usize = 1_000;
/// How many candles it asks the store for (the most recent ones).
pub const WANT_BARS: usize = 2_000;
/// Closed trades a training window needs before the strategy counts as chosen.
const MIN_TRAINING_TRADES: usize = 5;
/// Slippage as a share of the assumed spread, as the plain replay uses.
const SLIPPAGE_OF_SPREAD: f64 = 0.25;

/// What the research run is given and returns; a plain function so a test can
/// stand in for it.
pub type Runner = fn(&CompareRequest) -> Result<Comparison, String>;

fn too_little(symbol: &str, have: usize, tf: Timeframe) -> String {
    let days = (MIN_BARS as i64 * tf.seconds()) as f64 / 86_400.0;
    format!(
        "Not enough history for a walk-forward test: {symbol} has {have} {} candles stored and the test needs at least {MIN_BARS} (about {days:.0} days of {}). Leave the app connected so it can load more history, then try again.",
        tf.name(),
        tf.name()
    )
}

/// The four ticks one candle stands for, bid and ask.
fn candle_ticks(symbol: &str, spec: &SymbolSpec, tf: Timeframe, bar: &Bar, out: &mut Vec<Tick>) {
    let step = tf.seconds() * 1000 / 4;
    let t0 = bar.time * 1000;
    let path = if bar.close >= bar.open {
        [bar.open, bar.low, bar.high, bar.close]
    } else {
        [bar.open, bar.high, bar.low, bar.close]
    };
    for (k, bid) in path.into_iter().enumerate() {
        let spread = crate::rules::strategy::assumed_spread(spec, bid);
        out.push(Tick {
            symbol: symbol.into(),
            time_ms: t0 + step * k as i64,
            bid,
            ask: bid + spread,
        });
    }
}

/// The research request for `st` on its candles (one set per market).
/// `house` is the account's Trade management, replayed when the strategy is
/// set to it (and only then: every older walk-forward is unchanged).
fn build_request(
    st: &rules::strategy::Strategy,
    tf: Timeframe,
    data: &[(SymbolSpec, Vec<Bar>)],
    balance: f64,
    currency: &str,
    offset: i64,
    house: Option<crate::settings::SymbolRules>,
) -> Result<CompareRequest, String> {
    let mut ticks = Vec::new();
    let mut contracts = Vec::new();
    for (spec, bars) in data {
        if bars.len() < MIN_BARS {
            return Err(too_little(&spec.symbol, bars.len(), tf));
        }
        let price = bars.last().map(|b| b.close).unwrap_or(0.0);
        let mut spec = spec.clone();
        if !(spec.margin_per_lot > 0.0) {
            spec.margin_per_lot = (price * spec.contract_size / 100.0).max(1.0);
        }
        let spread = crate::rules::strategy::assumed_spread(&spec, price);
        contracts.push(crate::research::portfolio::Contract {
            tick_value_profit: spec.tick_value,
            commission_per_lot_per_side: 0.0,
            slippage_ticks: SLIPPAGE_OF_SPREAD * spread / spec.tick_size,
            carry_long_per_day: 0.0,
            carry_short_per_day: 0.0,
            rollover_hour_utc: 0,
            triple_weekday: -1,
            spec: spec.clone(),
        });
        for bar in bars {
            candle_ticks(&spec.symbol, &spec, tf, bar, &mut ticks);
        }
    }
    ticks.sort_by_key(|t| t.time_ms);
    let start = ticks.first().ok_or("no candles")?.time_ms;
    let end = ticks.last().ok_or("no candles")?.time_ms + 1;
    let holdout_start_ms = start + (end - start) * 70 / 100;
    let dev = holdout_start_ms - start;
    let folds = (1..=3)
        .map(|k| Window {
            train_start_ms: start,
            train_end_ms: start + dev * k / 4,
            test_end_ms: start + dev * (k + 1) / 4,
        })
        .collect();
    let mut one = st.clone();
    one.enabled = true;
    let portfolio = crate::research::portfolio::Request {
        currency: currency.into(),
        initial_balance: balance,
        risk_cap_pct: 10.0,
        stop_out_pct: 20.0,
        max_quote_age_ms: 7 * 86_400_000,
        execution_delay_ms: 0,
        server_offset_seconds: offset,
        trade_from_ms: 0,
        house: house.filter(|_| st.account_managed(false)),
        account_management_for_all: false,
        contracts,
        strategies: vec![one.clone()],
        ticks,
    };
    Ok(CompareRequest {
        portfolio,
        candidates: vec![Candidate {
            id: st.id.clone(),
            strategies: vec![one],
        }],
        folds,
        holdout_start_ms,
        minimum_closed_trades: MIN_TRAINING_TRADES,
        stress_multiplier: 2.0,
    })
}

/// Run the walk-forward and make evidence from it. When the strategy was not
/// chosen in training (too few trades or no profit) nothing was left to judge
/// on the holdout, and the evidence says so with an empty holdout, which the
/// gate refuses.
fn evidence_from_candles(
    st: &rules::strategy::Strategy,
    tf: Timeframe,
    data: &[(SymbolSpec, Vec<Bar>)],
    balance: f64,
    currency: &str,
    offset: i64,
    house: Option<crate::settings::SymbolRules>,
    run: Runner,
) -> Result<WalkForwardEvidence, String> {
    let req = build_request(st, tf, data, balance, currency, offset, house)?;
    let out = run(&req)?;
    Ok(out.evidence.unwrap_or_else(|| {
        let training: Vec<f64> = out
            .folds
            .iter()
            .filter_map(|f| f.test.as_ref())
            .flat_map(|r| r.trades.iter().map(|t| t.net))
            .collect();
        evidence_from_trades(&training, &[], 1, 0.0, balance, now_ms())
    }))
}

impl Engine {
    /// Walk-forward test the strategy on its stored candles and save the
    /// evidence on it. Not a plain replay: the choice is made on earlier
    /// candles and judged on later ones.
    pub async fn walk_forward(
        &self,
        strategy_id: &str,
    ) -> Result<WalkForwardEvidence, EngineError> {
        self.walk_forward_with(strategy_id, WANT_BARS, validation::run)
            .await
    }

    pub(crate) async fn walk_forward_with(
        &self,
        strategy_id: &str,
        want: usize,
        run: Runner,
    ) -> Result<WalkForwardEvidence, EngineError> {
        let settings = self.settings();
        let st = settings
            .strategies
            .iter()
            .find(|s| s.id == strategy_id)
            .cloned()
            .ok_or_else(|| EngineError::Invalid(format!("no strategy {strategy_id}")))?;
        if matches!(&st.entry, rules::strategy::Entry::Deterministic { .. }) {
            return Err(EngineError::Invalid("This kind of strategy needs real bid/ask ticks to test, which the app does not keep, so it cannot be walk-forward tested here.".into()));
        }
        st.validate_plan().map_err(EngineError::Invalid)?;
        let tf = Timeframe::parse(&st.timeframe)
            .ok_or_else(|| EngineError::Invalid("bad timeframe".into()))?;
        let mut symbols = st.symbols.clone();
        if symbols.is_empty() {
            symbols = settings.symbols.first().cloned().into_iter().collect();
        }
        if symbols.is_empty() {
            return Err(EngineError::Invalid("the strategy trades no market".into()));
        }
        let mut one = st.clone();
        one.symbols = symbols.clone();
        // "Use the account's Trade management for all strategies" is replayed
        // as this strategy set to the account's, with its first market's rules.
        if settings.strategies_use_account_management {
            one.management = rules::strategy::Management::Account;
        }
        let house = Some(settings.rules_for(&symbols[0]).clone());
        let before = now_ms() / 1000 / tf.seconds() * tf.seconds();
        let mut data = Vec::new();
        for symbol in &symbols {
            let bars = self.get_bars(symbol, tf, want, Some(before)).await?;
            if bars.len() < MIN_BARS {
                return Err(EngineError::Invalid(too_little(symbol, bars.len(), tf)));
            }
            data.push((self.spec_for(symbol), bars));
        }
        let snap = self.snapshot();
        let balance = snap.as_ref().map(|s| s.effective_balance()).filter(|b| *b > 0.0)
            .ok_or_else(|| EngineError::Invalid("The test is sized from your balance, which has not arrived yet. Connect your account and try again.".into()))?;
        let currency = snap
            .as_ref()
            .map(|s| s.currency.clone())
            .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
            .unwrap_or_else(|| "USD".into());
        let offset = snap
            .as_ref()
            .and_then(|s| s.server_utc_offset_seconds)
            .unwrap_or(0);
        let evidence = tokio::task::spawn_blocking(move || {
            evidence_from_candles(&one, tf, &data, balance, &currency, offset, house, run)
        })
        .await
        .map_err(|e| EngineError::Invalid(format!("the walk-forward test stopped: {e}")))?
        .map_err(EngineError::Invalid)?;
        // Save on the strategy as it is now, so an edit made while the test ran is kept.
        let mut now = self.settings();
        let slot = now
            .strategies
            .iter_mut()
            .find(|s| s.id == strategy_id)
            .ok_or_else(|| EngineError::Invalid(format!("no strategy {strategy_id}")))?;
        slot.evidence = Some(evidence.clone());
        self.update_settings(now)?;
        Ok(evidence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::evidence::{Admission, admits};
    use crate::transport::sim::SimTransport;

    fn engine_with(st: rules::strategy::Strategy, gate: bool) -> Arc<Engine> {
        let mut s = Settings::default();
        s.transport = crate::settings::TransportConfig::Sim;
        s.admission.require_walkforward = gate;
        s.strategies.push(st);
        let ledger = Arc::new(Ledger::open_memory().unwrap());
        ledger.activate_account(1, "Sim").unwrap();
        Engine::new(
            "wf",
            s,
            ledger,
            Arc::new(BarStore::open_memory().unwrap()),
            Arc::new(SimTransport::new(10_000.0)),
        )
    }

    fn strategy(session: rules::strategy::Session) -> rules::strategy::Strategy {
        rules::strategy::Strategy {
            id: "wf1".into(),
            name: "wf".into(),
            enabled: true,
            symbols: vec!["XAUUSD".into()],
            timeframe: "M15".into(),
            session,
            ..Default::default()
        }
    }

    fn passing(_: &CompareRequest) -> Result<Comparison, String> {
        let training: Vec<f64> = (0..200)
            .map(|i| if i % 3 == 0 { -25.0 } else { 20.0 })
            .collect();
        let holdout: Vec<f64> = (0..60)
            .map(|i| if i % 3 == 0 { -25.0 } else { 20.0 })
            .collect();
        Ok(Comparison {
            version: "test".into(),
            candidates: vec![],
            folds: vec![],
            final_trials: vec![],
            selected: Some("wf1".into()),
            holdout: None,
            stressed_holdout: None,
            initial_balance: 10_000.0,
            walk_forward_balance: 10_000.0,
            final_balance: 10_000.0,
            evidence: Some(evidence_from_trades(
                &training,
                &holdout,
                1,
                0.0,
                10_000.0,
                now_ms(),
            )),
            limitations: vec![],
        })
    }

    #[tokio::test]
    async fn evidence_that_passes_is_saved_and_the_gate_then_admits_the_strategy() {
        let e = engine_with(strategy(Default::default()), true);
        let s = e.settings();
        assert!(
            !admits(s.strategies[0].evidence.as_ref(), &s.admission, now_ms()).is_admitted(),
            "unproven first"
        );
        assert!(
            e.walk_forward_with("wf1", MIN_BARS, passing).await.is_err(),
            "no balance is made up before the account is known"
        );
        e.refresh_snapshot().await.unwrap();
        let ev = e.walk_forward_with("wf1", MIN_BARS, passing).await.unwrap();
        let s = e.settings();
        assert_eq!(
            s.strategies[0].evidence.as_ref(),
            Some(&ev),
            "saved on the strategy"
        );
        assert_eq!(
            admits(s.strategies[0].evidence.as_ref(), &s.admission, now_ms()),
            Admission::Admitted
        );
    }

    #[test]
    fn too_little_history_is_a_plain_error_that_says_how_much_is_needed() {
        let bars: Vec<Bar> = (0..300)
            .map(|i| Bar {
                time: 1_700_000_000 + i * 900,
                open: 2000.0,
                high: 2001.0,
                low: 1999.0,
                close: 2000.0,
                volume: 1.0,
            })
            .collect();
        let err = evidence_from_candles(
            &strategy(Default::default()),
            Timeframe::M15,
            &[(SymbolSpec::xauusd(), bars)],
            10_000.0,
            "USD",
            0,
            None,
            passing,
        )
        .unwrap_err();
        assert!(
            err.contains("300")
                && err.contains("at least 1000")
                && err.contains("M15")
                && !err.contains("Invalid"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn the_route_saves_failing_evidence_and_the_gate_still_refuses() {
        // Trading hours of one minute a day: the walk-forward cannot find ten out-of-sample trades.
        let session = rules::strategy::Session {
            start_minute: 0,
            end_minute: 1,
            ..Default::default()
        };
        let e = engine_with(strategy(session), true);
        e.refresh_snapshot().await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = crate::api::router(e.clone(), "wf-token".into());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::new();
        let url = format!("http://{addr}/strategies/wf1/walkforward");
        assert_eq!(
            client.post(&url).send().await.unwrap().status(),
            401,
            "same auth as the rest"
        );
        let resp = client
            .post(&url)
            .bearer_auth("wf-token")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["passed"], false, "{body}");
        assert!(
            body["reason"].as_str().unwrap().contains("out-of-sample"),
            "{body}"
        );
        assert!(body["holdout"]["closed"].is_number());
        let s = e.settings();
        assert!(
            s.strategies[0].evidence.is_some(),
            "the failing result is on record"
        );
        assert!(!admits(s.strategies[0].evidence.as_ref(), &s.admission, now_ms()).is_admitted());
        let missing = client
            .post(format!("http://{addr}/strategies/nope/walkforward"))
            .bearer_auth("wf-token")
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 400);
    }
}
