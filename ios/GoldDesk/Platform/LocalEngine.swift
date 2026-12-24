import DeskKit
import Foundation
#if os(iOS)
import TalyonCore
#endif

/// The gd-core engine inside this app (the Rust static library in
/// TalyonCore.xcframework). iOS keeps no engine running in the background, so it
/// runs only while the app is open: entries pause the instant the app leaves
/// the foreground and the engine stops before iOS suspends the process.
/// Starting and stopping block for a moment, so both run off the main thread.
/// On a Mac the same calls reach the desktop engine (desktop/macos/Sources/Engine.swift),
/// which keeps running until the app quits.
enum LocalEngine {
    struct Status: Decodable {
        var running: Bool
        var port: Int?
        var engine_id: String?
        var armed: Bool?
        var suspended: Bool?
    }

    private static let queue = DispatchQueue(label: "gd-core.lifecycle")

    private static func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { gd_string_free(p) }
        return String(cString: p)
    }

    /// Starts the engine and returns its loopback port.
    static func start(config: Data) async throws -> Int {
        try await withCheckedThrowingContinuation { cont in
            queue.async {
                let text = String(decoding: config, as: UTF8.self)
                let port = text.withCString { gd_start($0) }
                if port > 0 { cont.resume(returning: Int(port)) }
                else { cont.resume(throwing: ConnectionProblem(take(gd_last_error()) ?? "The engine did not start")) }
            }
        }
    }

    /// Refuses new broker writes at once; safe on the main thread.
    static func pauseEntries() { gd_pause_entries() }

    static func stop() async {
        await withCheckedContinuation { cont in
            queue.async { gd_stop(); cont.resume() }
        }
    }

    static func status() -> Status {
        guard let text = take(gd_status()), let s = try? JSONDecoder().decode(Status.self, from: Data(text.utf8)) else { return Status(running: false) }
        return s
    }
}
