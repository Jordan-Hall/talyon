import Foundation
import GDDesktopFFI

/// Swift 6 thin wrapper around Rust `gd-desktop-ffi` (`libgd_desktop_ffi.a`).
/// Keeps 100% of broker execution, risk math, studies, profiles, and GPU charting in Rust.
final class GDDesktopClient: @unchecked Sendable {
    static let shared = GDDesktopClient()

    private func takeString(_ ptr: UnsafeMutablePointer<CChar>?) -> String {
        guard let ptr else { return "" }
        defer { gd_desktop_string_free(ptr) }
        return String(cString: ptr)
    }

    func runtimeInfoJSON() -> String {
        takeString(gd_desktop_info_json())
    }

    func brandJSON() -> String {
        takeString(gd_desktop_brand_json())
    }

    func setBrandJSON(_ json: String) -> Bool {
        json.withCString { gd_desktop_set_brand_json($0) == 1 }
    }

    func lastError() -> String {
        takeString(gd_desktop_last_error())
    }

    func startEngine(configJSON: String) -> Int32 {
        configJSON.withCString { gd_desktop_start($0) }
    }

    func stopEngine() {
        gd_desktop_stop()
    }

    func statusJSON() -> String {
        takeString(gd_desktop_status())
    }

    func armWithBiometric(verified: Bool, reason: String) -> Bool {
        reason.withCString { gd_desktop_arm_with_biometric(verified ? 1 : 0, $0) == 1 }
    }

    func disarm(reason: String) {
        reason.withCString { _ = gd_desktop_disarm($0) }
    }

    func evaluateHotkey(key: String, ctrl: Bool, shift: Bool, alt: Bool, armed: Bool) -> String {
        let json = "{\"key\":\"\(key)\",\"ctrl\":\(ctrl),\"shift\":\(shift),\"alt\":\(alt)}"
        return json.withCString { takeString(gd_desktop_eval_hotkey($0, armed ? 1 : 0)) }
    }

    func updateWorkspaceLink(group: String, symbol: String, timeframe: String, crosshairTime: Int64?) {
        let ts = crosshairTime.map(String.init) ?? "null"
        let json = "{\"group\":\"\(group)\",\"symbol\":\"\(symbol)\",\"timeframe\":\"\(timeframe)\",\"crosshair_time\":\(ts)}"
        json.withCString { _ = gd_desktop_workspace_link_update($0) }
    }

    // ── Multi-Provider AI Subscription Harness (Claude Code, Codex, Grok, Gemini, Copilot, Cursor, Ollama) ──

    func aiDiscoverProvidersJSON() -> String { takeString(gd_ai_discover_providers()) }
    func aiListToolsJSON() -> String { takeString(gd_ai_list_tools()) }
    func aiListThreadsJSON() -> String { takeString(gd_ai_list_threads()) }

    func aiSetApiKey(provider: String, apiKey: String, customEndpoint: String = "") -> Bool {
        provider.withCString { p in
            apiKey.withCString { k in
                customEndpoint.withCString { ep in gd_ai_set_api_key(p, k, ep) == 1 }
            }
        }
    }

    func aiCreateThread(reqJSON: String) -> String {
        reqJSON.withCString { takeString(gd_ai_create_thread($0)) }
    }

    func aiForkThread(sourceThreadId: String, title: String) -> String {
        sourceThreadId.withCString { src in
            title.withCString { t in takeString(gd_ai_fork_thread(src, t)) }
        }
    }

    func aiSendTurn(threadId: String, prompt: String, contextJSON: String) -> String {
        threadId.withCString { tid in
            prompt.withCString { p in
                contextJSON.withCString { ctx in takeString(gd_ai_send_turn(tid, p, ctx)) }
            }
        }
    }

    func aiPollEvents(threadId: String, afterSeq: Int64) -> String {
        threadId.withCString { takeString(gd_ai_poll_events($0, afterSeq)) }
    }

    func aiRespondApproval(threadId: String, approvalId: String, approved: Bool) -> String {
        threadId.withCString { tid in
            approvalId.withCString { aid in
                takeString(gd_ai_respond_approval(tid, aid, approved ? 1 : 0))
            }
        }
    }

    func aiCancelTurn(threadId: String) -> Bool {
        threadId.withCString { gd_ai_cancel_turn($0) == 1 }
    }

    // ── Cross-Platform ATM Presets & Multi-Market Confluence Scanner ──

    func atmDefaultsJSON() -> String { takeString(gd_desktop_atm_defaults_json()) }

    func scanMatrixJSON(inputsJSON: String) -> String {
        inputsJSON.withCString { takeString(gd_desktop_scan_matrix_json($0)) }
    }

    // ── Structured Training Syllabus, Step 0 Safeguarding Gate & Position Sizing ──

    func trainingCatalogueJSON() -> String { takeString(gd_training_catalogue_json()) }

    func trainingPositionSizeJSON(requestJSON: String) -> String {
        requestJSON.withCString { takeString(gd_training_position_size_json($0)) }
    }

    func trainingEvaluateRiskGateJSON(answersJSON: String) -> String {
        answersJSON.withCString { takeString(gd_training_evaluate_risk_gate_json($0)) }
    }

    // ── Cross-Platform Native Auto-Updater ──

    func checkUpdateJSON(feedURL: String, currentVersion: String, currentVersionCode: UInt64) -> String {
        feedURL.withCString { f in
            currentVersion.withCString { v in
                takeString(gd_desktop_check_update_json(f, v, currentVersionCode))
            }
        }
    }

    func downloadUpdateJSON(manifestJSON: String, destDir: String) -> String {
        manifestJSON.withCString { m in
            destDir.withCString { d in
                takeString(gd_desktop_download_update_json(m, d))
            }
        }
    }

    func applyUpdate(filePath: String, installerType: String) -> Bool {
        filePath.withCString { p in
            installerType.withCString { k in
                gd_desktop_apply_update(p, k) == 1
            }
        }
    }
}
