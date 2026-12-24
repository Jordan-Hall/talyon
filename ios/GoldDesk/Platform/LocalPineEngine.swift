import DeskKit
import Foundation
import TalyonCore

/// Swift wrapper over gd-core's C FFI (`gd_pine_run`, `gd_pine_backtest`, `gd_study_catalog`, `gd_study_compute`).
/// Runs the exact same Rust Pine v4/v5/v6 VM, dual-mode backtester, and 34+ TA studies as Android & Web.
enum LocalPineEngine {
    private static let queue = DispatchQueue(label: "gd-core.pine-engine", qos: .userInitiated)

    struct StudyCatalogItem: Decodable, Identifiable, Sendable {
        let id: String
        let name: String
        let category: String
        let overlay: Bool
        let default_period: Int
    }

    struct PinePlotPoint: Sendable {
        let time: Int64
        let value: Double
    }

    struct PinePlot: Sendable {
        let title: String
        let color: String?
        let style: String
        let overlay: Bool
        let points: [PinePlotPoint]
    }

    struct PineHLine: Sendable {
        let price: Double
        let title: String
        let color: String?
    }

    struct SavedPineChartScript: Codable, Identifiable, Equatable, Sendable {
        let id: String
        var title: String
        var source: String
        var enabled: Bool
        var overlay: Bool
    }

    enum PineChartScriptStore {
        private static let key = "gd.pine_chart_scripts_v1"

        static func load() -> [SavedPineChartScript] {
            guard let data = UserDefaults.standard.data(forKey: key),
                  let items = try? JSONDecoder().decode([SavedPineChartScript].self, from: data) else { return [] }
            return items
        }

        static func save(_ items: [SavedPineChartScript]) {
            if let data = try? JSONEncoder().encode(Array(items.prefix(24))) {
                UserDefaults.standard.set(data, forKey: key)
            }
        }
    }

    struct PineChartVisuals: Sendable {
        let title: String
        let overlay: Bool
        let isStrategy: Bool
        let plots: [PinePlot]
        let hlines: [PineHLine]
        let repaintWarnings: [String]
    }

    static func run(
        source: String,
        symbol: String,
        tf: String,
        bars: [CoreBar],
        inputs: [String: Any] = [:]
    ) async throws -> PineChartVisuals {
        let barsPayload: [[String: Any]] = bars.map {
            ["time": $0.time, "open": $0.open, "high": $0.high, "low": $0.low, "close": $0.close, "volume": $0.volume]
        }
        let reqObj: [String: Any] = [
            "source": source,
            "symbol": symbol,
            "tf": tf,
            "bars": barsPayload,
            "inputs": inputs,
        ]
        let raw = try callFFI(reqObj) { gd_pine_run($0) }
        guard let chart = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any] else {
            throw NSError(domain: "GoldDesk.Pine", code: -1, userInfo: [NSLocalizedDescriptionKey: "Invalid engine response"])
        }
        if let err = chart["error"] as? [String: Any], let msg = err["message"] as? String {
            let line = (err["line"] as? NSNumber)?.intValue
            let text = line != nil ? "Line \(line!): \(msg)" : msg
            throw NSError(domain: "GoldDesk.Pine", code: -2, userInfo: [NSLocalizedDescriptionKey: text])
        }
        let overlayFlag = (chart["overlay"] as? Bool) ?? true
        let plots: [PinePlot] = (chart["plots"] as? [[String: Any]] ?? []).map { p in
            let pts: [PinePlotPoint] = (p["points"] as? [[Any]] ?? []).compactMap { pair in
                guard pair.count == 2,
                      let t = (pair[0] as? NSNumber)?.int64Value,
                      let v = (pair[1] as? NSNumber)?.doubleValue, v.isFinite else { return nil }
                return PinePlotPoint(time: t, value: v)
            }
            return PinePlot(
                title: p["title"] as? String ?? "",
                color: p["color"] as? String,
                style: p["style"] as? String ?? "line",
                overlay: (p["overlay"] as? Bool) ?? overlayFlag,
                points: pts
            )
        }
        let hlines: [PineHLine] = (chart["hlines"] as? [[String: Any]] ?? []).compactMap { h in
            guard let price = (h["price"] as? NSNumber)?.doubleValue else { return nil }
            return PineHLine(price: price, title: h["title"] as? String ?? "", color: h["color"] as? String)
        }
        return PineChartVisuals(
            title: chart["title"] as? String ?? "Pine Script",
            overlay: overlayFlag,
            isStrategy: (chart["is_strategy"] as? Bool) ?? false,
            plots: plots,
            hlines: hlines,
            repaintWarnings: chart["repaint_warnings"] as? [String] ?? []
        )
    }

    struct BacktestSummary: Sendable {
        let title: String
        let netProfit: Double
        let returnPct: Double
        let profitFactor: Double
        let winRatePct: Double
        let maxDrawdownPct: Double
        let sharpe: Double
        let sortino: Double
        let totalTrades: Int
        let dataQuality: String
        let nonRepainting: Bool
        let repaintWarnings: [String]
        let robustnessVerdict: String
        let walkForwardPf: Double
        let equityCurve: [Double]
        let plots: [PinePlot]
    }

    static func studyCatalog() async -> [StudyCatalogItem] {
        await withCheckedContinuation { cont in
            queue.async {
                guard let ptr = gd_study_catalog() else { cont.resume(returning: []); return }
                let str = String(cString: ptr)
                gd_string_free(ptr)
                let decoded = (try? JSONDecoder().decode([StudyCatalogItem].self, from: Data(str.utf8))) ?? []
                cont.resume(returning: decoded)
            }
        }
    }

    static func computeStudy(id: String, period: Int, param2: Double? = nil, bars: [CoreBar]) async throws -> [[Double]] {
        let barsPayload: [[String: Any]] = bars.map {
            ["time": $0.time, "open": $0.open, "high": $0.high, "low": $0.low, "close": $0.close, "volume": $0.volume]
        }
        var reqObj: [String: Any] = ["id": id, "period": period, "bars": barsPayload]
        if let param2 { reqObj["param2"] = param2 }
        let raw = try callFFI(reqObj) { gd_study_compute($0) }
        guard let obj = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any],
              let series = obj["series"] as? [[String: Any]] else { return [] }
        return series.map { s in
            let vals = s["values"] as? [Any] ?? []
            return vals.map { ($0 as? NSNumber)?.doubleValue ?? .nan }
        }
    }

    static func backtest(
        source: String,
        symbol: String,
        tf: String,
        bars: [CoreBar],
        inputs: [String: Any] = [:],
        realTicks: Bool = false,
        initialCapital: Double = 10_000,
        spread: Double = 0.25,
        leverage: Double = 100
    ) async throws -> BacktestSummary {
        let barsPayload: [[String: Any]] = bars.map {
            ["time": $0.time, "open": $0.open, "high": $0.high, "low": $0.low, "close": $0.close, "volume": $0.volume]
        }
        let reqObj: [String: Any] = [
            "source": source,
            "symbol": symbol,
            "tf": tf,
            "bars": barsPayload,
            "inputs": inputs,
            "mode": realTicks ? "real_ticks" : "trading_view",
            "initial_capital": initialCapital,
            "spread": spread,
            "leverage": leverage,
        ]
        let raw = try callFFI(reqObj) { gd_pine_backtest($0) }
        guard let root = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any] else {
            throw NSError(domain: "GoldDesk.Pine", code: -1, userInfo: [NSLocalizedDescriptionKey: "Invalid engine response"])
        }
        let chart = root["chart"] as? [String: Any] ?? [:]
        if let err = chart["error"] as? [String: Any], let msg = err["message"] as? String {
            let line = (err["line"] as? NSNumber)?.intValue
            let text = line != nil ? "Line \(line!): \(msg)" : msg
            throw NSError(domain: "GoldDesk.Pine", code: -2, userInfo: [NSLocalizedDescriptionKey: text])
        }
        let report = root["report"] as? [String: Any] ?? [:]
        let rob = report["robustness"] as? [String: Any] ?? [:]
        let repaints = chart["repaint_warnings"] as? [String] ?? []
        let eqArr = (report["equity_curve"] as? [[String: Any]] ?? []).compactMap { ($0["equity"] as? NSNumber)?.doubleValue }
        let plots: [PinePlot] = (chart["plots"] as? [[String: Any]] ?? []).map { p in
            let pts: [PinePlotPoint] = (p["points"] as? [[Any]] ?? []).compactMap { pair in
                guard pair.count == 2,
                      let t = (pair[0] as? NSNumber)?.int64Value,
                      let v = (pair[1] as? NSNumber)?.doubleValue, v.isFinite else { return nil }
                return PinePlotPoint(time: t, value: v)
            }
            return PinePlot(
                title: p["title"] as? String ?? "",
                color: p["color"] as? String,
                style: p["style"] as? String ?? "line",
                overlay: (p["overlay"] as? Bool) ?? true,
                points: pts
            )
        }
        return BacktestSummary(
            title: chart["title"] as? String ?? "Pine Script",
            netProfit: (report["net_profit"] as? NSNumber)?.doubleValue ?? 0,
            returnPct: (report["return_pct"] as? NSNumber)?.doubleValue ?? 0,
            profitFactor: (report["profit_factor"] as? NSNumber)?.doubleValue ?? 0,
            winRatePct: (report["win_rate_pct"] as? NSNumber)?.doubleValue ?? 0,
            maxDrawdownPct: (report["max_drawdown_pct"] as? NSNumber)?.doubleValue ?? 0,
            sharpe: (report["sharpe_daily"] as? NSNumber)?.doubleValue ?? (report["sharpe"] as? NSNumber)?.doubleValue ?? 0,
            sortino: (report["sortino_daily"] as? NSNumber)?.doubleValue ?? (report["sortino"] as? NSNumber)?.doubleValue ?? 0,
            totalTrades: (report["total_trades"] as? NSNumber)?.intValue ?? 0,
            dataQuality: report["data_quality"] as? String ?? "candles",
            nonRepainting: repaints.isEmpty,
            repaintWarnings: repaints,
            robustnessVerdict: rob["verdict"] as? String ?? "",
            walkForwardPf: (rob["walk_forward_holdout_pf"] as? NSNumber)?.doubleValue ?? 0,
            equityCurve: eqArr,
            plots: plots
        )
    }

    private static func callFFI(_ payload: [String: Any], fn: @escaping (UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: payload)
        guard let reqStr = String(data: data, encoding: .utf8) else {
            throw NSError(domain: "GoldDesk.Pine", code: -1, userInfo: [NSLocalizedDescriptionKey: "Failed to encode JSON"])
        }
        var outStr: String?
        var outErr: String?
        queue.sync {
            reqStr.withCString { cstr in
                if let ptr = fn(cstr) {
                    outStr = String(cString: ptr)
                    gd_string_free(ptr)
                } else if let eptr = gd_last_error() {
                    outErr = String(cString: eptr)
                    gd_string_free(eptr)
                } else {
                    outErr = "Native Pine engine returned null"
                }
            }
        }
        if let outStr { return outStr }
        throw NSError(domain: "GoldDesk.Pine", code: -3, userInfo: [NSLocalizedDescriptionKey: outErr ?? "Unknown error"])
    }
}
