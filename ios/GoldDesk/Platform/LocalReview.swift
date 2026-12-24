import DeskKit
import Foundation
#if os(iOS)
import TalyonCore
#else
import GDDesktopFFI
#endif

/// The engine's review of one closed trade: the market structure around it and
/// the few marks that explain it. It only works on the candles it is given,
/// but it takes a moment, so it never runs on the main thread.
enum LocalReview {
    struct Failure: LocalizedError {
        var words: String
        var errorDescription: String? { words }
    }

    private static let queue = DispatchQueue(label: "gd-core.trade-review", qos: .userInitiated)

    static func structure(_ bars: [CoreBar], buy: Bool, entryIndex: Int, exitIndex: Int?, entry: Double, digits: Int) async throws -> ReviewStructure {
        let answer: String = try await withCheckedThrowingContinuation { (cont: CheckedContinuation<String, Error>) in
            queue.async {
                do {
                    let request = try ReviewStructure.request(bars, buy: buy, entryIndex: entryIndex, exitIndex: exitIndex, entry: entry, digits: digits)
                    let given: UnsafeMutablePointer<CChar>? = request.withCString { gd_trade_review($0) }
                    // The reason is kept for this thread only, so it is read here.
                    guard let text = take(given) else { throw Failure(words: take(gd_last_error()) ?? "the engine gave no answer") }
                    cont.resume(returning: text)
                } catch { cont.resume(throwing: error) }
            }
        }
        return try ReviewStructure.read(answer)
    }

    /// Copies the engine's text and hands its memory back.
    private static func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { gd_string_free(p) }
        return String(cString: p)
    }
}
