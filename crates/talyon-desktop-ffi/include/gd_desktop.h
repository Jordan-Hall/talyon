/*
 * Kedge Open-Core Native Desktop C ABI (`gd-desktop-ffi`)
 *
 * Linked natively by:
 *   - Windows: WinUI 3 / .NET 9 NativeAOT (`gd_desktop_ffi.dll` + Direct3D HLSL instanced shader)
 *   - macOS:   SwiftUI + AppKit (`libgd_desktop_ffi.a` + Metal MSL instanced shader)
 *   - Linux:   GTK4 + Libadwaita (direct Rust crate + OpenGL/Vulkan GLSL instanced shader)
 *
 * Zero Electron. Zero WebView. Zero GPU->CPU readback on live native GPU surfaces.
 */
#ifndef GD_DESKTOP_H
#define GD_DESKTOP_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*gd_event_callback_t)(const char *event_json, void *user_data);

/* 32-byte 16-byte-aligned instanced GPU primitive shared verbatim with HLSL / MSL / GLSL. */
typedef struct GdGpuQuad {
    float x0;
    float y0;
    float x1;
    float y1;
    uint32_t color_rgba;
    uint32_t kind;      /* 0 = filled rect, 1 = anti-aliased line segment */
    float thickness;
    float _pad;
} GdGpuQuad;

/* --- Open-core brand & runtime info --- */
char *gd_desktop_info_json(void);
char *gd_desktop_brand_json(void);
int gd_desktop_set_brand_json(const char *brand_json);
char *gd_desktop_last_error(void);
void gd_desktop_string_free(char *text);

/* --- In-process gd-core engine lifecycle --- */
int gd_desktop_start(const char *config_json);
int gd_desktop_start_demo(const char *data_dir);
/* An account the app itself speaks to (paper): ask is called with a request number and JSON. */
typedef void (*gd_ask_callback_t)(int64_t id, const char *request_json);
int gd_desktop_start_hosted(const char *config_json, gd_ask_callback_t ask);
int gd_desktop_hosted_answer(int64_t id, const char *reply_json);
int gd_desktop_hosted_tick(const char *symbol, double bid, double ask, int64_t time_ms);
void gd_desktop_stop(void);
char *gd_desktop_status(void);
int gd_desktop_arm_with_biometric(int biometric_verified, const char *reason);
int gd_desktop_disarm(const char *reason);
int gd_desktop_subscribe_events(gd_event_callback_t callback, void *user_data);

/* --- MT5 accounts (Mac, Linux): one JSON request, one JSON answer. Free the answer with
 * gd_desktop_string_free. It may wait on the network: never call it on the main thread. --- */
char *gd_accounts_call(const char *request_json);

/* --- Pure modular crate direct in-process calls (zero HTTP overhead) --- */
char *gd_desktop_compute_studies(const char *request_json);
/* {"studies":[...]}: every study the engine draws. Free it with gd_desktop_string_free. */
char *gd_desktop_study_catalogue(void);
char *gd_desktop_compute_profile(const char *request_json);
char *gd_desktop_trade_preview(const char *request_json);
char *gd_desktop_propguard_presets(void);
char *gd_desktop_atm_defaults_json(void);
char *gd_desktop_scan_matrix_json(const char *inputs_json);
char *gd_desktop_eval_hotkey(const char *chord_json, int armed);
char *gd_desktop_default_hotkeys(void);

/* --- Multi-monitor workspace crosshair/symbol link hub --- */
int gd_desktop_workspace_link_update(const char *link_json);
char *gd_desktop_workspace_link_get(const char *group_name);

/* --- 240fps+ Instanced GPU Chart & DOM Surface --- */
int64_t gd_chart_create(const char *symbol, const char *timeframe, float width_px, float height_px, float dpi_scale);
void gd_chart_destroy(int64_t chart_id);
int gd_chart_resize(int64_t chart_id, float width_px, float height_px, float dpi_scale);
int gd_chart_set_bars_json(int64_t chart_id, const char *bars_json);
int gd_chart_set_studies_json(int64_t chart_id, const char *specs_json);
int gd_chart_set_trade_lines_json(int64_t chart_id, const char *trade_lines_json);
int gd_chart_set_drawings_json(int64_t chart_id, const char *drawings_json);
int gd_chart_set_dom_json(int64_t chart_id, const char *dom_rows_json, int show_dock);
int gd_chart_apply_pine_json(int64_t chart_id, const char *pine_json);
int gd_chart_set_pine_scripts_json(int64_t chart_id, const char *scripts_json);
char *gd_chart_get_pine_scripts_json(int64_t chart_id);
int gd_chart_toggle_pine(int64_t chart_id, const char *script_id, int enabled);
int gd_chart_remove_pine(int64_t chart_id, const char *script_id);
int gd_chart_clear_pine(int64_t chart_id);
char *gd_chart_pointer_event(int64_t chart_id, const char *event_json);

/* One trade's review marks: market structure plus the marks that explain it (JSON in -> JSON out).
 * Call off the main thread. Free with gd_desktop_string_free(). */
char *gd_trade_review(const char *request_json);

/* --- Custom Pine Script v4/v5/v6 Strategy & Chart Indicator Engine --- */
char *gd_pine_check(const char *source);
char *gd_pine_run(const char *request_json);
char *gd_pine_backtest(const char *request_json);
char *gd_pine_optimize(const char *request_json);
char *gd_pine_generate(const char *prompt);

/* Zero-readback direct GPU fast path: copies 32-byte GpuQuad instances straight into a
 * Direct3D / Metal / OpenGL mapped GPU instance buffer for 1 single DrawInstanced call! */
int gd_chart_copy_quads(int64_t chart_id, GdGpuQuad *out_quads, size_t max_quads);

/* Software RGBA8 fallback for headless CI tests or legacy systems without GPU shaders. */
int gd_chart_render_rgba8(int64_t chart_id, uint8_t *out_buf, size_t out_capacity);

/* --- Multi-Provider AI Subscription Harness (Claude Code, Codex, Grok, Gemini, Copilot, Cursor, Ollama) --- */
char *gd_ai_discover_providers(void);
char *gd_ai_list_tools(void);
char *gd_ai_list_threads(void);
int gd_ai_set_api_key(const char *provider_id, const char *api_key, const char *custom_endpoint);
char *gd_ai_create_thread(const char *req_json);
char *gd_ai_fork_thread(const char *source_thread_id, const char *new_title);
char *gd_ai_send_turn(const char *thread_id, const char *prompt, const char *context_json);
char *gd_ai_poll_events(const char *thread_id, int64_t after_seq);
char *gd_ai_run_tool(const char *thread_id, const char *tool_name, const char *args_json);
char *gd_ai_respond_approval(const char *thread_id, const char *approval_id, int approved);
int gd_ai_cancel_turn(const char *thread_id);

/* --- On-Device Edge AI (Nexus v6/v9, TradeLM, Ask AI, Price Ranges, Adviser) --- */
char *gd_edge_ai(const char *request_json);

/* --- Structured Training Syllabus, Risk Gate & Position Sizing (Desktop Parity) --- */
char *gd_training_catalogue_json(void);
char *gd_training_position_size_json(const char *request_json);
char *gd_training_evaluate_risk_gate_json(const char *answers_json);

/* --- Cross-Platform Native Auto-Updater (Windows Inno / macOS .app / Linux AppImage) --- */
char *gd_desktop_check_update_json(const char *feed_url, const char *current_version, uint64_t current_version_code);
char *gd_desktop_download_update_json(const char *manifest_json, const char *dest_dir);
int gd_desktop_apply_update(const char *file_path, const char *installer_type);

#ifdef __cplusplus
}
#endif

#endif /* GD_DESKTOP_H */
