package com.golddesk.mobile.engine

/** JNI boundary for the phone-hosted Rust engine. */
object EngineNative {
    @Volatile private var loaded = false

    @Synchronized
    fun available(): Boolean {
        if (loaded) return true
        return runCatching { System.loadLibrary("talyon_core"); loaded = true; true }.getOrDefault(false)
    }

    /** Run on the serial native lifecycle executor, never Android's UI thread. */
    external fun start(configJson: String): Int

    /** Atomic admission pause only: no database, network or runtime shutdown. */
    external fun pauseEntries()

    /** Potentially blocking native shutdown; run on the lifecycle executor. */
    external fun stop()

    /** JSON status: running, port, engine_id, armed and suspended. */
    external fun status(): String

    // ---- several accounts at once: one engine per account, keyed by the account's storage key ----
    // The functions above run ONE engine and stop every other; these run engines side by side.
    // The two never mix: starting either kind stops the other first (gd-core multi_host).

    /** Starts [key]'s engine beside the others and returns its port. Run on the lifecycle executor. */
    external fun startAccount(key: String, configJson: String): Int

    /** Stops [key]'s engine from trading now; no database or network operation. The others go on. */
    external fun pauseAccount(key: String)

    /** Disarms and stops [key]'s engine only. Potentially blocking; run on the lifecycle executor. */
    external fun stopAccount(key: String)

    /** `{"engines":[{key, running, port, engine_id, armed, suspended}], "suspended"}`. */
    external fun statusAll(): String

    /** The owner's disarm of [key]'s engine; it stays connected. True when it was running. */
    external fun disarmAccount(key: String): Boolean

    /** The owner's disarm of every engine on this phone; they stay connected. Returns how many. */
    external fun disarmAll(): Int

    /** Pure Rust studies; call from a worker with an immutable close-price snapshot. */
    external fun chartStudy(closes: DoubleArray, kind: Int, period: Int): DoubleArray

    /**
     * Market structure (swings, BOS, CHoCH, order blocks) over a candle window,
     * each event stamped with the candle it became known on. JSON in and out,
     * the same Rust the web runs as WASM. Pure; call from a worker.
     */
    external fun marketStructure(inputJson: String): String

    /**
     * One trade's review: the same structure plus the few marks that explain
     * the trade (liquidity, support and resistance, the breaks that matter),
     * each with the candle it became known on. JSON in and out. Pure; call
     * from a worker. Missing from engines before host contract 9.
     */
    external fun reviewStructure(inputJson: String): String

    // ---- order flow (docs/ORDERFLOW.md): the same Rust engine the hub and the web run ----
    // Every call can take a while on a big input; call from a worker, never the UI thread.
    // Wrapped by com.golddesk.mobile.orderflow.OrderFlowEngine, which guards a freed handle.

    /** Studies over bar frames: `{"op":"footprint"|"profile"|"merge",...}` in, JSON out. Pure. */
    external fun orderflowEvaluate(input: String): String

    /** A whole order-flow engine on the phone, for data that must not pass through our servers. Returns a handle, 0 on failure. */
    external fun orderflowSessionNew(configJson: String): Long

    /** The session's `meta` frame. */
    external fun orderflowSessionMeta(handle: Long): String

    /** One feed message in; the frames it produced out, as a JSON array. */
    external fun orderflowSessionPush(handle: Long, msgJson: String): String

    /** Move the session's clock to [nowMs]; the frames that closed, as a JSON array. */
    external fun orderflowSessionAdvance(handle: Long, nowMs: Long): String

    /** Release the session. The handle must not be used again. */
    external fun orderflowSessionFree(handle: Long)

    // ---- Pine Script v4/v5/v6 compiler, VM, dual-mode backtester & 34+ TA study catalog ----

    /** Run a Pine Script indicator/strategy on bars; JSON RunRequest in, JSON RunOutput out. Pure. */
    external fun pineRun(requestJson: String): String

    /** Dual-mode (Standard Bar 1:1 / Real-Tick) strategy backtest; JSON BacktestRequest in, JSON BacktestOutput out. */
    external fun pineBacktest(requestJson: String): String

    /** Grid / Genetic parameter optimizer + CSCV PBO; JSON OptimizeRequest in, JSON OptimizeOutput out. */
    external fun pineOptimize(requestJson: String): String

    /** Built-in 34+ TA study catalog JSON for the chart indicator picker. */
    external fun studyCatalog(): String

    /** Compute any built-in TA study (`{id, period, param2?, bars}` -> StudyResult JSON). */
    external fun studyCompute(requestJson: String): String

    // ---- On-device Edge AI (System-1 Nexus v6 SIMD + Nexus-MoE Router + TradeLM v5 INT8 BPE) ----

    /**
     * Unified on-device Edge AI entrypoint (`status`, `load_market_model`, `load_trade_lm`,
     * `load_router`, `decide_bars`, `route_decide`, `evaluate_exit`, `allocate_risk`, `chat_lm`).
     * JSON in -> JSON out, identical to Browser WASM `evaluate_edge_ai` and iOS `gd_edge_ai`.
     * Call from a worker thread, never Android's UI thread.
     */
    external fun edgeAi(requestJson: String): String
}
