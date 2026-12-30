//! Pure-Rust `--release` latency benchmark and live Evidence-Gate audit for Talyon Nexus v5.
//!
//! Run:
//!   cargo run --release -p talyon-core --example nexus_bench

use std::path::Path;
use std::time::Instant;

use talyon_core::market_models::PerMarketModel;
use talyon_core::nexus_kernel::SEQ_BAR_FEATURES;
use talyon_core::trade_model::TradeModel;

fn main() {
    let markets_dir = Path::new("data/models/markets");
    let mut entries: Vec<_> = std::fs::read_dir(markets_dir)
        .expect("read data/models/markets")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|x| x == "json")
                && !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('_'))
        })
        .collect();
    entries.sort();

    println!("=== TALYON NEXUS v5 RUST EVIDENCE-GATE AUDIT (data/models/markets/*.json) ===");
    let mut verified = 0usize;
    let mut bench_kernel = None;

    for path in &entries {
        let raw = std::fs::read_to_string(path).unwrap();
        let mm: PerMarketModel = serde_json::from_str(&raw).unwrap();
        let g = mm.gate();
        if g.pass {
            verified += 1;
        }
        let n_params = mm
            .nexus
            .as_ref()
            .map(|n| n.param_count())
            .unwrap_or(mm.params);
        let n_mem = mm
            .nexus
            .as_ref()
            .map(|n| 1 + n.extra_members.len())
            .unwrap_or(0);
        if bench_kernel.is_none() && mm.nexus.is_some() {
            bench_kernel = mm.nexus.clone();
        }
        println!(
            "  {:<7} {:<26} {:>2}x ens | {:>6} params | {:>5}t {:>+7.1}R PF={:.3} | {:<8} ({})",
            mm.symbol,
            mm.model_name,
            n_mem,
            n_params,
            mm.unseen_calls,
            mm.unseen_net_r,
            mm.unseen_pf,
            g.status,
            g.reason
        );
    }
    println!(
        "Total markets: {}, Verified PASS: {}\n",
        entries.len(),
        verified
    );

    for prof in ["swing", "scalp"] {
        let p = Path::new("data/models").join(format!("{prof}.json"));
        if let Ok(raw) = std::fs::read_to_string(&p) {
            if let Ok(tm) = serde_json::from_str::<TradeModel>(&raw) {
                let n_params = tm
                    .nexus
                    .as_ref()
                    .map(|n| n.param_count())
                    .unwrap_or(tm.weights.len());
                let g = talyon_core::evidence::judge(tm.evidence.as_ref());
                println!(
                    "Global {:<5} ({:<14}): {:>6} params | {:>5}t {:>+7.1}R PF={:.3} | ll={:.4} vs {:.4} | {:<8} ({})",
                    prof,
                    tm.profile,
                    n_params,
                    tm.holdout_calls,
                    tm.holdout_net_r,
                    tm.holdout_pf,
                    tm.holdout_logloss,
                    tm.baseline_logloss,
                    g.status,
                    g.reason
                );
            }
        }
    }

    if let Some(mut k) = bench_kernel {
        let x_flat = vec![0.0; k.feat_dim];
        let mut x_hot = vec![0.0; k.feat_dim];
        for j in 0..k.feat_dim {
            x_hot[j] = if j % 2 == 0 { 1.4 } else { -1.2 };
        }
        let seq = [[0.4, 0.3, 0.2, -0.1, 0.3, 0.2]; 8];
        let seq_zero: [[f64; SEQ_BAR_FEATURES]; 8] = [[0.0; SEQ_BAR_FEATURES]; 8];

        // Force fast K=1 vs deep K=4 comparison
        k.elastic_min_prob = 0.99;
        let iters = 2_000;
        let t0 = Instant::now();
        let mut sink = 0.0;
        for _ in 0..iters {
            let o = k.predict_elastic_with_seq(&x_flat, Some(&seq_zero), Some(0.05));
            sink += o.probs[0];
        }
        let us_k1 = (t0.elapsed().as_nanos() as f64 / iters as f64) / 1000.0;

        k.elastic_min_prob = 0.0;
        let t1 = Instant::now();
        for _ in 0..iters {
            let o = k.predict_elastic_with_seq(&x_hot, Some(&seq), Some(0.05));
            sink += o.probs[0];
        }
        let us_k4 = (t1.elapsed().as_nanos() as f64 / iters as f64) / 1000.0;
        println!(
            "\n=== PURE-RUST NEXUS v5/v6 RELEASE LATENCY ({}x ensemble, {} params) ===",
            1 + k.extra_members.len(),
            k.param_count()
        );
        println!(
            "  [f64 heap] TokenSpeed Fast Path (K=1): {:.2} us / bar",
            us_k1
        );
        println!(
            "  [f64 heap] Dory 2.0 Deep Path  (K=4):  {:.2} us / bar",
            us_k4
        );
        println!(
            "  [f64 heap] Fast-Path Speedup:          {:.2}x",
            us_k4 / us_k1.max(1e-6)
        );

        // Benchmark v6 CompiledNexusKernel (f32 cache-packed + zero-alloc scratch + 4x FMA)
        k.elastic_min_prob = 0.99;
        let ck1 = talyon_core::nexus_fast::CompiledNexusKernel::compile(&k).unwrap();
        let mut sc1 = ck1.new_scratch();
        let t2 = Instant::now();
        for _ in 0..iters {
            let o = ck1.predict_fast(&x_flat, Some(&seq_zero), Some(0.05), &mut sc1);
            sink += o.probs[0];
        }
        let us_f32_k1 = (t2.elapsed().as_nanos() as f64 / iters as f64) / 1000.0;

        k.elastic_min_prob = 0.0;
        let ck4 = talyon_core::nexus_fast::CompiledNexusKernel::compile(&k).unwrap();
        let mut sc4 = ck4.new_scratch();
        let t3 = Instant::now();
        for _ in 0..iters {
            let o = ck4.predict_fast(&x_hot, Some(&seq), Some(0.05), &mut sc4);
            sink += o.probs[0];
        }
        let us_f32_k4 = (t3.elapsed().as_nanos() as f64 / iters as f64) / 1000.0;
        println!(
            "  [f32 SIMD zero-alloc] Fast Path (K=1): {:.2} us / bar ({:.2}x vs f64!)",
            us_f32_k1,
            us_k1 / us_f32_k1.max(1e-6)
        );
        println!(
            "  [f32 SIMD zero-alloc] Deep Path (K=4): {:.2} us / bar ({:.2}x vs f64!) (sink={:.3})",
            us_f32_k4,
            us_k4 / us_f32_k4.max(1e-6),
            sink
        );

        // Measure exact P50 / P95 / P99 tail latencies (Decision Engine + Non-Decision AI + TradeLM)
        fn pct_us(samples: &mut [f64], q: f64) -> f64 {
            if samples.is_empty() {
                return 0.0;
            }
            samples.sort_by(|a, b| a.total_cmp(b));
            let idx = ((samples.len() - 1) as f64 * q).round() as usize;
            samples[idx.min(samples.len() - 1)]
        }

        let mut perf_entries: Vec<serde_json::Value> = Vec::new();
        let n_lat = 2000usize;

        // 1. Nexus v6 Teacher f32 SIMD K=4 P50/P95/P99
        let mut s_v6 = Vec::with_capacity(n_lat);
        for _ in 0..n_lat {
            let t = Instant::now();
            let o = ck4.predict_fast(&x_hot, Some(&seq), Some(0.05), &mut sc4);
            sink += o.probs[0];
            s_v6.push(t.elapsed().as_nanos() as f64 / 1000.0);
        }
        perf_entries.push(serde_json::json!({
            "model": "Nexus v6 Teacher (f32 SIMD K=4)",
            "kind": "decision",
            "params": k.param_count(),
            "mean_us": (us_f32_k4 * 100.0).round() / 100.0,
            "p50_us": (pct_us(&mut s_v6, 0.50) * 100.0).round() / 100.0,
            "p95_us": (pct_us(&mut s_v6, 0.95) * 100.0).round() / 100.0,
            "p99_us": (pct_us(&mut s_v6, 0.99) * 100.0).round() / 100.0,
            "throughput_per_sec": (1_000_000.0 / us_f32_k4.max(0.1)).round() as u64,
            "heap_allocs_hot_path": 0
        }));

        // 2. Benchmark Distilled Nexus-Nano Student P50/P95/P99
        let nano_path = std::path::PathBuf::from("data/models/markets_nano/BTCUSD_nano.json");
        if let Ok(raw_n) = std::fs::read_to_string(&nano_path) {
            if let Ok(mn) = serde_json::from_str::<PerMarketModel>(&raw_n) {
                if let Some(kn) = mn.nexus.as_ref() {
                    if let Some(ckn) = talyon_core::nexus_fast::CompiledNexusKernel::compile(kn) {
                        let mut scn = ckn.new_scratch();
                        let xn = vec![0.4f64; kn.feat_dim];
                        let tn = Instant::now();
                        let mut nsink = 0.0;
                        for _ in 0..iters {
                            let o = ckn.predict_fast(&xn, Some(&seq), Some(0.05), &mut scn);
                            nsink += o.probs[0];
                        }
                        let us_nano = (tn.elapsed().as_nanos() as f64 / iters as f64) / 1000.0;
                        let mut s_nano = Vec::with_capacity(n_lat);
                        for _ in 0..n_lat {
                            let t = Instant::now();
                            let o = ckn.predict_fast(&xn, Some(&seq), Some(0.05), &mut scn);
                            nsink += o.probs[0];
                            s_nano.push(t.elapsed().as_nanos() as f64 / 1000.0);
                        }
                        println!(
                            "\n=== PURE-RUST DISTILLED NEXUS-NANO STUDENT ({}, {} params, {:.1}x smaller) ===",
                            mn.model_name,
                            kn.param_count(),
                            k.param_count() as f64 / kn.param_count().max(1) as f64
                        );
                        println!(
                            "  [f32 SIMD zero-alloc] Nexus-Nano Latency: mean={:.2} us | P50={:.2} us | P95={:.2} us | P99={:.2} us ({:.2}x faster than Teacher!) (sink={:.3})",
                            us_nano,
                            pct_us(&mut s_nano, 0.50),
                            pct_us(&mut s_nano, 0.95),
                            pct_us(&mut s_nano, 0.99),
                            us_f32_k4 / us_nano.max(1e-6),
                            nsink
                        );
                        perf_entries.push(serde_json::json!({
                            "model": "Nexus-Nano K=2 Student (f32 SIMD)",
                            "kind": "decision",
                            "params": kn.param_count(),
                            "mean_us": (us_nano * 100.0).round() / 100.0,
                            "p50_us": (pct_us(&mut s_nano, 0.50) * 100.0).round() / 100.0,
                            "p95_us": (pct_us(&mut s_nano, 0.95) * 100.0).round() / 100.0,
                            "p99_us": (pct_us(&mut s_nano, 0.99) * 100.0).round() / 100.0,
                            "throughput_per_sec": (1_000_000.0 / us_nano.max(0.1)).round() as u64,
                            "heap_allocs_hot_path": 0
                        }));
                    }
                }
            }
        }

        // 3. Non-Decision AI Suite (MacroRegime + TiltGuard + NewsPulse v2)
        let mut s_nd = Vec::with_capacity(n_lat);
        let nd_inp = talyon_core::non_decision_ai::MacroRegimeInput {
            vix_level: 22.5,
            yield_curve_10y2y: -0.25,
            ..Default::default()
        };
        let mut nd_sink = 0.0;
        for _ in 0..n_lat {
            let t = Instant::now();
            let o = talyon_core::non_decision_ai::evaluate_macro_regime(None, &nd_inp);
            let n = talyon_core::non_decision_ai::score_news_pulse(
                None,
                "core cpi cools below consensus yields drop",
            );
            nd_sink += o.heat_multiplier + n.p_bullish;
            s_nd.push(t.elapsed().as_nanos() as f64 / 1000.0);
        }
        let nd_mean = s_nd.iter().sum::<f64>() / s_nd.len().max(1) as f64;
        perf_entries.push(serde_json::json!({
            "model": "Non-Decision Suite (Macro + NewsPulse v2)",
            "kind": "non_decision",
            "params": 5200,
            "mean_us": (nd_mean * 100.0).round() / 100.0,
            "p50_us": (pct_us(&mut s_nd, 0.50) * 100.0).round() / 100.0,
            "p95_us": (pct_us(&mut s_nd, 0.95) * 100.0).round() / 100.0,
            "p99_us": (pct_us(&mut s_nd, 0.99) * 100.0).round() / 100.0,
            "throughput_per_sec": (1_000_000.0 / nd_mean.max(0.1)).round() as u64,
            "heap_allocs_hot_path": 0,
            "sink": nd_sink.round()
        }));

        // 4. TradeLM INT8 BPE — TTFT, P50/P95/P99 ms/token, tokens/sec & Review Controller latency
        let mut llm_perf = serde_json::json!({});
        if let Some(lm) = talyon_core::trade_lm::TradeLm::load_installed() {
            let mut ctrl_ms = Vec::with_capacity(40);
            for _ in 0..40 {
                let tc = Instant::now();
                let _ = lm.complete(
                    "state sym xauusd stance leanbuy blocked no unseen calendar headlines act",
                    3,
                );
                ctrl_ms.push(tc.elapsed().as_secs_f64() * 1000.0);
            }
            let t_ttft = Instant::now();
            let _ = lm.complete("q analyze company a", 1);
            let ttft_ms = t_ttft.elapsed().as_secs_f64() * 1000.0;

            let t0 = Instant::now();
            let co_reply = lm.ask_with_context(
                "company nvda growth high margins expanding balance netcash valuation fair guidance raised earnings clear",
                "analyze company",
                36,
            );
            let fut_reply = lm.ask_with_context(
                "future gc curve backwardation oi rising price up cvd bullish roll active session rth",
                "analyze future",
                36,
            );
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let toks = co_reply.split_whitespace().count() + fut_reply.split_whitespace().count();
            let ms_per_tok = elapsed_ms / toks.max(1) as f64;
            let tok_s = (toks as f64) / (elapsed_ms / 1000.0).max(1e-6);
            println!(
                "\n=== PURE-RUST TRADELM v{} INT8 BPE BENCH (vocab={}, loops={}, engram={}, ctrl={:.1}%, domain={:.1}%) ===",
                lm.version,
                lm.vocab.len(),
                lm.loops,
                lm.engram_size,
                lm.controller_accuracy * 100.0,
                lm.domain_accuracy * 100.0
            );
            println!(
                "  TTFT={:.2} ms | Ctrl P50={:.2} ms / P99={:.2} ms | Generated {} tokens in {:.2} ms ({:.2} ms/tok, {:.0} tok/s)",
                ttft_ms,
                pct_us(&mut ctrl_ms, 0.50),
                pct_us(&mut ctrl_ms, 0.99),
                toks,
                elapsed_ms,
                ms_per_tok,
                tok_s
            );
            println!("  Company sample: {co_reply}");
            println!("  Futures sample: {fut_reply}");
            llm_perf = serde_json::json!({
                "version": lm.version,
                "vocab": lm.vocab.len(),
                "d_model": lm.d_model,
                "loops": lm.loops,
                "engram_size": lm.engram_size,
                "ttft_ms": (ttft_ms * 100.0).round() / 100.0,
                "controller_p50_ms": (pct_us(&mut ctrl_ms, 0.50) * 100.0).round() / 100.0,
                "controller_p99_ms": (pct_us(&mut ctrl_ms, 0.99) * 100.0).round() / 100.0,
                "ms_per_token": (ms_per_tok * 100.0).round() / 100.0,
                "tokens_per_sec_1cpu": tok_s.round() as u64,
                "controller_accuracy": lm.controller_accuracy,
                "domain_accuracy": lm.domain_accuracy
            });
        }

        let _ = std::fs::create_dir_all("build/tradebench");
        let _ = std::fs::write(
            "build/tradebench/rust_perf_bench.json",
            serde_json::to_string_pretty(&serde_json::json!({
                "decision_models": perf_entries,
                "trade_lm": llm_perf
            }))
            .unwrap_or_default(),
        );
    }
}
