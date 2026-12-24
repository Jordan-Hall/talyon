/*
 * talyon-core C ABI, as the iOS app links it (src/ios.rs, feature `ios-ffi`).
 *
 * The engine runs in-process only while the app is open. It serves the same
 * HTTP API as the desk on 127.0.0.1:<port>, so the app talks to it with the
 * same client it uses for a remote desk.
 *
 * A failed call returns -1 (or NULL) and leaves its reason in gd_last_error()
 * for the calling thread. Every string returned here is freed with
 * gd_string_free(). gd_start and gd_stop block; call them off the main thread.
 */
#ifndef TALYON_CORE_H
#define TALYON_CORE_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Start the engine from a JSON host config: engine_id, bind ("127.0.0.1:0"),
 * token, data_dir, transport, require_fresh_arm (default true). Returns the
 * loopback port, or -1. A second call returns the running engine's port. */
int gd_start(const char *config_json);

/* Refuse every new broker write at once. Safe on the main thread. */
void gd_pause_entries(void);

/* Disarm and stop the engine. Blocks up to a few seconds. */
void gd_stop(void);

/* {"running", "port", "engine_id", "armed", "suspended"} as JSON. */
char *gd_status(void);

/* The calling thread's last failure, or NULL. */
char *gd_last_error(void);

void gd_string_free(char *text);

/* Chart study (0 EMA, 1 SMA, 2 stddev, 3 RSI, 4 MACD) over `count` values.
 * Writes into `output` (capacity `output_len`); returns the number written, or -1. */
int gd_chart_study(const double *input, size_t count, int kind, int period,
                   double *output, size_t output_len);

/* One trade's review marks: market structure plus the marks that explain it (JSON in -> JSON out).
 * Pure, but not instant: call off the main thread. Free with gd_string_free(). */
char *gd_trade_review(const char *request_json);

/* Pine Script v4/v5/v6 chart evaluation & dual-mode backtester (JSON in -> JSON out).
 * Free returned strings with gd_string_free(). */
char *gd_pine_run(const char *request_json);
char *gd_pine_backtest(const char *request_json);
char *gd_study_catalog(void);
char *gd_study_compute(const char *request_json);

/* On-device Edge AI (System-1 Nexus v6 SIMD decision + Nexus-MoE Router +
 * AI Dynamic Exit + Portfolio Risk Allocator + TradeLM v5 INT8 BPE chat).
 * JSON in -> JSON out; free returned strings with gd_string_free(). */
char *gd_edge_ai(const char *request_json);

#ifdef __cplusplus
}
#endif

#endif /* TALYON_CORE_H */
