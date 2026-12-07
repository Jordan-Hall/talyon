import Foundation
import GDDesktopFFI

/// Manages the in-process Rust `gd-core` engine on macOS and executes real broker/chart requests
/// against loopback `127.0.0.1:<port>` (or a remote `gd-cored` VPS desk).
@MainActor
final class DeskCoreService: ObservableObject {
    @Published var baseURL: String = ""
    @Published var barsJSON: String = "[]"
    @Published var statusLine: String = "Starting local Rust engine..."

    func bootLocalDemo() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("KedgeDesktop/engine", isDirectory: true)
        let port = support.path.withCString { gd_desktop_start_demo($0) }
        if port > 0 {
            baseURL = "http://127.0.0.1:\(port)"
            statusLine = "In-process Rust Core active on port \(port) · Metal 120Hz"
        } else {
            statusLine = "Engine startup failed: \(GDDesktopClient.shared.lastError())"
        }
    }

    func loadBars(symbol: String, timeframe: String) async {
        guard !baseURL.isEmpty,
              let url = URL(string: "\(baseURL)/bars?symbol=\(symbol)&tf=\(timeframe)&count=300")
        else { return }
        if let (data, _) = try? await URLSession.shared.data(from: url),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let bars = obj["bars"],
           let encoded = try? JSONSerialization.data(withJSONObject: bars),
           let str = String(data: encoded, encoding: .utf8)
        {
            barsJSON = str
        }
    }

    func placeMarket(symbol: String, isBuy: Bool, lots: Double, sl: Double, tp: Double) async -> String {
        guard !baseURL.isEmpty, let url = URL(string: "\(baseURL)/mutate") else { return "Engine offline" }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body: [String: Any] = [
            "client_mutation_id": "mac-\(Int(Date().timeIntervalSince1970 * 1000))",
            "command": [
                "type": "market",
                "symbol": symbol,
                "side": isBuy ? "buy" : "sell",
                "volume": lots,
                "sl": sl,
                "tp": tp,
                "comment": "kedge_mac",
            ],
        ]
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        guard let (data, _) = try? await URLSession.shared.data(for: req) else { return "Request failed" }
        return String(data: data, encoding: .utf8) ?? "Sent"
    }

    func runBatch(kind: String) async {
        guard !baseURL.isEmpty, let url = URL(string: "\(baseURL)/orders/batch") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["kind": kind])
        _ = try? await URLSession.shared.data(for: req)
    }
}
