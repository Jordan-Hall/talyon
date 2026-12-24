import Foundation
import GDDesktopFFI
import GDDesktopMore

// The shared code asks for the engine by the names the iPhone's library has.
// On a Mac the same questions go to the desktop engine.

func gd_start(_ config: UnsafePointer<CChar>) -> Int32 { gd_desktop_start(config) }
/// Disarms, then waits for the engine to end.
func gd_stop() { gd_desktop_stop() }
/// The iPhone pauses orders before it is suspended. A Mac is not suspended, and stopping disarms first.
func gd_pause_entries() {}
func gd_status() -> UnsafeMutablePointer<CChar>? { gd_desktop_status() }
/// About the last call on this thread only: ask on the thread that made it.
func gd_last_error() -> UnsafeMutablePointer<CChar>? { gd_desktop_last_error() }
func gd_string_free(_ text: UnsafeMutablePointer<CChar>?) { gd_desktop_string_free(text) }

/// What only the Mac app asks the engine: its brand, updates and your computer's AI.
enum DesktopEngine {
    struct Failure: LocalizedError {
        var words: String
        var errorDescription: String? { words }
    }

    private static func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { gd_desktop_string_free(p) }
        return String(cString: p)
    }

    /// The object an answer holds, or why there is none. Read on the thread of the call.
    private static func object(_ p: UnsafeMutablePointer<CChar>?) throws -> [String: Any] {
        guard let text = take(p) else { throw Failure(words: take(gd_desktop_last_error()) ?? "The engine did not answer.") }
        guard let o = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] else { throw Failure(words: "The engine\u{2019}s answer could not be read.") }
        return o
    }

    private static func text(_ value: [String: Any]) throws -> String {
        String(decoding: try JSONSerialization.data(withJSONObject: value), as: UTF8.self)
    }

    /// These wait for programs and the network, so never on the main thread.
    private static func away<T>(_ work: @escaping () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { cont in
            DispatchQueue.global(qos: .userInitiated).async { cont.resume(with: Result { try work() }) }
        }
    }

    static func brand() -> [String: Any] { (try? object(gd_desktop_brand_json())) ?? [:] }

    // MARK: updates

    static func checkUpdate(feed: String, version: String, code: UInt64) async throws -> [String: Any] {
        try await away { try object(gd_desktop_check_update_json(feed, version, code)) }
    }

    /// Fetches it, checks its fingerprint, and hands it over to be installed once the app has quit.
    static func installUpdate(_ manifest: [String: Any], into folder: String) async throws {
        try await away {
            let got = try object(gd_desktop_download_update_json(try text(manifest), folder))
            guard let path = got["path"] as? String, !path.isEmpty else { throw Failure(words: "The update was not saved.") }
            guard gd_desktop_apply_update(path, got["installer_type"] as? String ?? "macos_zip") == 1 else {
                throw Failure(words: take(gd_desktop_last_error()) ?? "The update could not be installed.")
            }
        }
    }

    // MARK: your computer's AI

    static func aiProviders() async throws -> [[String: Any]] {
        try await away { try object(gd_ai_discover_providers())["providers"] as? [[String: Any]] ?? [] }
    }
    static func aiThread(_ request: [String: Any]) async throws -> String {
        try await away { try id(object(gd_ai_create_thread(try text(request)))) }
    }
    static func aiFork(_ thread: String, title: String) async throws -> String {
        try await away { try id(object(gd_ai_fork_thread(thread, title))) }
    }
    private static func id(_ o: [String: Any]) throws -> String {
        guard let id = o["id"] as? String, !id.isEmpty else { throw Failure(words: "The conversation could not be started.") }
        return id
    }
    static func aiSend(_ thread: String, _ words: String, _ context: [String: Any]) async throws {
        _ = try await away { try object(gd_ai_send_turn(thread, words, try text(context))) }
    }
    static func aiEvents(_ thread: String, after: Int64) async throws -> [[String: Any]] {
        try await away { try object(gd_ai_poll_events(thread, after))["events"] as? [[String: Any]] ?? [] }
    }
    static func aiAnswer(_ thread: String, _ approval: String, _ yes: Bool) async throws {
        _ = try await away { try object(gd_ai_respond_approval(thread, approval, yes ? 1 : 0)) }
    }
    static func aiStop(_ thread: String) async -> Bool {
        (try? await away { gd_ai_cancel_turn(thread) == 1 }) ?? false
    }
}
