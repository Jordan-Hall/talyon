# Talyon-TradeBench v1.1 — Cross-Lab Adversarial Audit Log

This document tracks the multi-lab adversarial audit history of **Talyon-TradeBench** across independent models from multiple labs (**OpenAI `gpt-6-luna`**, **Google `gemini-4-carbon`**, **Google `gemini-4-hydrogen`**, and **Google `gemini-helium`**).

## Audit History
1. **v1.0.0 Rounds 1–3 (Gemini 4 Carbon + Gemini Helium):** Caught and fixed Track 1 weekend-drop PnL conservation, ONNX IR-9 parity, Track 2 window synchronization, and Track 3 constant-button neutrality.
2. **v1.0.1 User & Cross-Lab Audit (OpenAI GPT-6 Luna + Google Gemini 4 Carbon + Google Gemini 4 Hydrogen):**
   - **Round-1 Verdict: REJECT** (`6 P0`, `9 P1`) — flagged Track 3 mixed 200T scoring, temporal calibration overlap, Track 4/6 `.npz` non-blind teacher asymmetry, Track 6 future `mae_cash` peek inside Margin Guard, `hold_sec`/crypto swap/taker fee understatements, `416×`/`1,000×` API extrapolations, and stale hardcoded Rust speeds on the site.
   - **Round-2 Verdict: REJECT** (`2 P0`, `4 P1`) — verified all core blind firewalls, causal margin guard, and unmixed Track 3A/3B/3C scoring; flagged remaining un-executed Track 2 `10 bps` rebuild + `0.5 * ATR` spread-clipping bug, missing strictly pre-2024 / per-year purged walk-forward edge weights, `ISO-8601` Mon–Sun week clustering, `GPT-4o mini` pricing lookup, `comparison_table` site chart schema mismatch, Track 6 non-blind segregation, and stale v1.0 `SPEC.md`.
3. **v1.1.0 Round-3 Remediation (Current):**
   - Trained & exported strictly purged per-year walk-forward 5.5K `NexusEdge16f` folds (`2021..2026`, including `nexus_v92_pre2024_edge.safetensors` trained `< 2023-01-01`, calibrated `2023`) for zero temporal overlap on Tracks 3, 4, and 6.
   - Fixed unclipped `real_spread` PnL cost deduction (`train_nexus_v92_30yr_gpu.py`, `live_forward_commit.py`) and re-executed `live_recent_ticks_v1.py` with the `10 bps` Binance taker fee floor (`Binance_M15_HeuristicSpread_10bpsTaker`).
   - Fixed true ISO-8601 Mon–Sun week clustering (`score_v1.py`), `GPT-4o mini` pricing (`broker_specs.py`), dynamic KV-cache SaaS fleet sizing (`cloud_costing.py`), `D.cloud_costing.comparison_table` + Track 6 blind segregation (`build_standalone_site.py`), `wf_6yr_llm_pack.py` imports, and full v1.1 `SPEC.md`.
   - **Round-3 Cross-Lab Verification Status:** **UNANIMOUS 3/3 PASS** (`0 P0`, `0 P1`, `44/44` SHA-256 verified):
     - **OpenAI `gpt-6-luna` (Flagship):** **PASS**
     - **Google `gemini-4-carbon` (Flagship):** **PASS** (including `tsc --noEmit` exit `0` on `web/src/pages/benchmarks.tsx`)
     - **Google `gemini-4-hydrogen` (Small):** **PASS**
