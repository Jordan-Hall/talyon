import Foundation
import TalyonCore

/// Uses the same pure Rust studies as the Android chart, without a running engine.
enum LocalChartStudies {
    struct Result: Sendable {
        var overlay: [[Double]] = []
        var pane: [[Double]] = []
    }

    private static let queue = DispatchQueue(label: "gd-core.chart-studies", qos: .userInitiated)

    static func calculate(closes: [Double], overlay: String, period: Int, pane: String, rsiPeriod: Int) async throws -> Result {
        guard closes.count <= 100_000, closes.allSatisfy({ $0.isFinite && abs($0) <= 1e100 }),
              (1...500).contains(period), (1...500).contains(rsiPeriod) else {
            throw NSError(domain: "GoldDesk.ChartStudies", code: -1, userInfo: [NSLocalizedDescriptionKey: "Chart study inputs are outside the supported limits"])
        }
        return try await withCheckedThrowingContinuation { continuation in
            queue.async {
                do {
                    var result = Result()
                    if overlay == "EMA" || overlay == "SMA" {
                        result.overlay = [try study(closes, kind: overlay == "EMA" ? 0 : 1, period: period)]
                    } else if overlay == "Bollinger" {
                        let mean = try study(closes, kind: 1, period: period)
                        let deviation = try study(closes, kind: 2, period: period)
                        result.overlay = [mean, zip(mean, deviation).map { $0.0 + 2 * $0.1 }, zip(mean, deviation).map { $0.0 - 2 * $0.1 }]
                    }
                    if pane == "RSI" {
                        result.pane = [try study(closes, kind: 3, period: rsiPeriod)]
                    } else if pane == "MACD" {
                        let packed = try study(closes, kind: 4, period: 14)
                        result.pane = (0..<3).map { Array(packed[($0 * closes.count)..<(($0 + 1) * closes.count)]) }
                    }
                    continuation.resume(returning: result)
                } catch { continuation.resume(throwing: error) }
            }
        }
    }

    private static func study(_ closes: [Double], kind: Int32, period: Int) throws -> [Double] {
        guard !closes.isEmpty else { return [] }
        var output = [Double](repeating: .nan, count: closes.count * (kind == 4 ? 3 : 1))
        let written = closes.withUnsafeBufferPointer { input in
            output.withUnsafeMutableBufferPointer { destination in
                gd_chart_study(input.baseAddress, input.count, kind, Int32(period), destination.baseAddress, destination.count)
            }
        }
        guard Int(written) == output.count else {
            let pointer = gd_last_error()
            let message = pointer.map { String(cString: $0) } ?? "Native chart study returned an unexpected number of values"
            if let pointer { gd_string_free(pointer) }
            throw NSError(domain: "GoldDesk.ChartStudies", code: Int(written), userInfo: [NSLocalizedDescriptionKey: message])
        }
        return output
    }
}
