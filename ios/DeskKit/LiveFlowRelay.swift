import Foundation

/// Live exchange order flow for the strategies that check it. The engine says
/// which markets it wants, the brand's hub has the live Bitcoin feed, and each
/// answer goes back to the engine. The engine treats a report over a minute old
/// as a stopped feed and switches those strategies off with a notice, so a
/// missed turn or two is fine and a phone with no connection is safe.
public final class LiveFlowRelay {
    public static let seconds = 20.0
    /// The hub's name for the one market with live exchange order flow.
    static let market = "BTCUSD"
    static let day: Int64 = 86_400_000
    /// The newest minute already sent, by market.
    private var sent: [String: Int64] = [:]
    public init() {}

    public func tick(hub: HubClient?, engine: DeskClient, now: Int64 = Int64(Date().timeIntervalSince1970 * 1000)) async {
        guard let want = try? RawJSON.object(try await engine.liveFlowWanted()) else { return }
        let wanted = Doc.words(want["wanted"]), ready = Doc.words(want["available"])
        guard !wanted.isEmpty else { sent = [:]; return }
        // Not signed in: no feed. The engine says so itself.
        guard let hub else { return }
        for symbol in wanted {
            let since = ready.contains(symbol) ? sent[symbol] ?? now - Self.day : now - Self.day
            guard let answer = try? RawJSON.object(try await hub.liveOrderFlow(Self.market, since: since)) else { continue }
            let (report, newest) = Self.report(symbol, answer)
            guard let body = try? RawJSON.data(report), (try? await engine.reportLiveFlow(body)) != nil else { continue }
            if Doc.isTrue(report["live"]) { if let newest { sent[symbol] = newest } } else { sent[symbol] = nil }
        }
    }

    /// The hub's answer under the engine's own name for the market, with only
    /// well-formed minutes, and the start of the newest one.
    static func report(_ symbol: String, _ a: JSONDoc) -> (JSONDoc, Int64?) {
        let live = Doc.isTrue(a["live"]), why = Doc.str(a["reason"])
        let minutes: [(Int64, Double, Double)] = !live ? [] : RawJSON.list(a["minutes"]).compactMap { row in
            let r = RawJSON.list(row)
            guard r.count >= 3, let t = RawJSON.number(r[0]), abs(t) < 1e15, let b = RawJSON.number(r[1]), let s = RawJSON.number(r[2]) else { return nil }
            return (Int64(t), b, s)
        }
        let rows: [[Any]] = minutes.map { [$0.0, $0.1, $0.2] as [Any] }
        return (["symbol": symbol, "live": live, "reason": live ? "" : why.isEmpty ? "stale" : why, "minutes": rows] as [String: Any], minutes.last?.0)
    }
}

extension DeskClient {
    func liveFlowWanted() async throws -> Data { try await call(request("/orderflow/live")) }
    func reportLiveFlow(_ body: Data) async throws { _ = try await call(request("/orderflow/live", method: "POST", body: body)) }
}
extension HubClient {
    func liveOrderFlow(_ symbol: String, since: Int64) async throws -> Data {
        try await authed("GET", "/v1/orderflow/live?sym=\(Self.component(symbol))&since=\(since)")
    }
}
