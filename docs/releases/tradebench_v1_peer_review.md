# Talyon-TradeBench v1.0 — Independent Multi-Model Adversarial Peer-Review Audit Log

Before releasing **Talyon-TradeBench v1.0** publicly, the entire benchmark suite, statistical methodology, execution engine, open-weight artifacts, and generated reports underwent **three full rounds of independent adversarial peer review** across two distinct reviewers:

- **Quantitative Finance Peer Reviewer (`Gemini 4 Carbon`):** Execution realism, order-book Bid/Ask fills, overnight swap/margin accounting, constant-button neutrality, DSR/bootstrap rigor, and anti-bias framing.
- **ML & Reproducibility Auditor (`Gemini Helium`):** Zero-leakage verification, standalone open-weight parity (`.safetensors` ↔ `.gguf` v3 ↔ `.onnx`), SHA-256 reproducibility manifests, and blind-evaluation integrity.

---

## Audit Progression (Round 1 → Round 2 → Round 3)

| Round | Quant Reviewer (`Gemini 4 Carbon`) | ML & Repro Auditor (`Gemini Helium`) | Key Blockers Caught & Resolved |
| :--- | :---: | :---: | :--- |
| **Round 1** | **`REJECT`** (6 P0, 7 P1, 3 P2) | **`HOLD`** (5 P0, 6 P1) | Caught standalone abstention collapse (`0–4` trades), Track X `(side, cur_r)` deterministic bucket leak, asymmetric Margin Guard favoring Talyon, Binance retroactive `aggTrades` spread leak, missing multi-symbol concurrent margin overlap, `sharpe_200` t-stat naming, duplicate `X[:, 15] == vol_z`, and `eval_talyon_v1.py` private-key/override paths. |
| **Round 2** | **`REJECT`** (2 new P0 + P1s) | **`HOLD`** (2 new P0 + P1s) | Caught weekend P&L drop bug in `simulate_sequential_portfolio` (inverting Sharpe/Sortino/Bootstrap signs), missing `.gguf`/`.onnx` binaries in repo (`--strict` exit 1), orphan Track 2 generator script, `TAKE_PARTIAL_50_BE` algebraic dominance, Track 2 wrong-side-of-book TP triggering, and Track 3 spec-vs-code scoring weight drift. |
| **Round 3 (`68a9ee3`)** | **`APPROVE`** *(with minor caveats, all resolved pre-publish)* | **`APPROVE`** *(with minor caveats, all resolved pre-publish)* | Verified **`0.0000`** `standalone_vs_wait` PnL conservation error across all 7 Track 1 & Track 2 windows/splits, **`0` sign mismatches** across all 66 strategy records and 35 bootstrap pairs, **`VERIFY_OPEN_WEIGHTS_OK=1` (`--strict`)** across all 6 `.safetensors`/`.gguf` v3/`.onnx` (IR-9/Opset-17) binaries (`GGUF 0.00e+00`, `ONNXRuntime <= 1.19e-6`), **`TRADEBENCH_V1_INTEGRITY_PASS=1`** (`28/28` SHA-256 matches, `0.00e+00` causality), and candid vendor-agnostic framing. |

---

## Verified Final Gate Outputs (`68a9ee3`)

- **Causal Invariance & 16 Unique Features:** `PASS` (`max_diff = 0.00e+00`)
- **Open-Weight Multi-Format Parity (`--strict`):**
  - `nexus_v92_30yr_edge`: `.safetensors` `sym_err = 0.00e+00`, `.gguf` v3 `max_abs_diff = 0.00e+00`, `.onnx` (IR-9/Opset-17) `max_abs_diff = 9.54e-07`, real Track 2 slice `7/63` active
  - `nexus_v92_daily_edge`: `.safetensors` `sym_err = 0.00e+00`, `.gguf` v3 `max_abs_diff = 0.00e+00`, `.onnx` (IR-9/Opset-17) `max_abs_diff = 1.19e-06`, real Track 2 slice `7/63` active
- **Track 3 Neutrality Audit:** `EXIT_NOW = -1.27R`, `HOLD = -19.06R`, `PARTIAL = -10.06R` (all `<= +1.0R`); hindsight conditional oracle $\pi(\text{side}, \text{cur\_r}) = +4.89\text{R} \le +5.0\text{R}$ (below finite-sample random-walk noise floor)
- **SHA-256 Reproducibility Manifest:** `28/28` files verified (`docs/releases/tradebench_v1_checksums.json`)
- **Hash-Chained Live Forward Ledger:** `1/1` verified (`sha_ok=True`, `chain_ok=True`, `weights_match=True`)

Raw Round-1 peer-review transcripts are preserved verbatim in `docs/releases/peer_review_carbon_raw.md` and `docs/releases/peer_review_helium_raw.md` for complete public transparency.
