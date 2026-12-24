import Foundation

/// A failed engine call: HTTP status plus the engine's `error` code and detail.
public struct DeskError: Error, Equatable, LocalizedError {
    public var status: Int
    public var error: String
    public var detail: String

    public var isLeaseHeld: Bool { error == "lease_held_by" }
    /// "Close everything" left something open; `detail` names it.
    public var isCloseIncomplete: Bool { error == "close_incomplete" }
    public var isNotArmed: Bool { error == "not_armed" }
    public var isUnauthorized: Bool { status == 401 }

    public var errorDescription: String? {
        if isUnauthorized { return "Your computer refused \(DeviceWords.this). Pair it again in Settings." }
        if isCloseIncomplete, !detail.isEmpty { return detail }
        return detail.isEmpty ? error : "\(error): \(detail)"
    }

    /// Reads the engine's error body the way the Android CoreClient does.
    public static func parse(status: Int, body: Data) -> DeskError {
        let obj = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any]
        func text(_ key: String) -> String? {
            switch obj?[key] {
            case let s as String: return s
            case let n as NSNumber: return n.stringValue
            default: return nil
            }
        }
        let error = text("error") ?? "http_\(status)"
        var parts: [String] = []
        if let d = text("detail") { parts.append(d) }
        if let h = text("lease_held_by") { parts.append("held by \(h)") }
        if let r = text("reason") { parts.append(r) }
        if let s = text("stale_ms") { parts.append("state \(s)ms old") }
        if let q = text("quote_age_ms") { parts.append("quote \(q)ms old") }
        var detail = parts.joined(separator: "; ")
        if detail.isEmpty { detail = String(String(decoding: body, as: UTF8.self).prefix(200)) }
        return DeskError(status: status, error: error, detail: detail)
    }
}

/// The one client the app uses for gd-core, whether the engine runs in this
/// app (loopback, random port) or on the owner's desk (tailnet URL). Mirrors
/// the HTTP API in crates/talyon-core/src/api.rs, as the Android
/// CoreClient does.
public final class DeskClient {
    public let baseURL: URL
    private let token: String
    private let session: URLSession
    /// For `/events`: a stream is quiet between keep-alives (about 15 s), so
    /// it gets a longer idle timeout than a request.
    private let streamSession: URLSession

    public init(baseURL: URL, token: String, session: URLSession? = nil) {
        self.baseURL = baseURL
        self.token = token
        if let session {
            self.session = session
            self.streamSession = session
        } else {
            let config = URLSessionConfiguration.ephemeral
            config.timeoutIntervalForRequest = 15
            config.waitsForConnectivity = false
            self.session = URLSession(configuration: config)
            let stream = URLSessionConfiguration.ephemeral
            stream.timeoutIntervalForRequest = 60
            stream.timeoutIntervalForResource = 7 * 24 * 3600
            stream.waitsForConnectivity = false
            self.streamSession = URLSession(configuration: stream)
        }
    }

    /// The engine's live `/events` stream. The first event is a snapshot of
    /// the account; ticks, mutations, lease and signal events follow. It ends
    /// (or throws) when the connection drops; the caller reconnects.
    public func events() -> AsyncThrowingStream<DeskEvent, Error> {
        var r = request("/events")
        r.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        let streamRequest = r
        let session = streamSession
        return AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let (bytes, response) = try await session.bytes(for: streamRequest)
                    let status = (response as? HTTPURLResponse)?.statusCode ?? 0
                    guard (200..<300).contains(status) else {
                        throw DeskError(status: status, error: "http_\(status)", detail: "")
                    }
                    var parser = SSEParser()
                    for try await line in bytes.lines {
                        if let event = parser.feed(line) { continuation.yield(event) }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// "http://100.64.0.1:8791" or "desk.tailnet.ts.net:8791" → a URL, adding
    /// http:// when no scheme was typed. Nil for anything unusable.
    public static func deskURL(_ text: String) -> URL? {
        var t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        while t.hasSuffix("/") { t.removeLast() }
        guard !t.isEmpty else { return nil }
        if !t.contains("://") { t = "http://" + t }
        guard let url = URL(string: t), let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
              let host = url.host, !host.isEmpty else { return nil }
        return url
    }

    public static let decoder = JSONDecoder()

    public static func decode<T: Decodable>(_ type: T.Type, _ data: Data) throws -> T {
        try decoder.decode(T.self, from: data)
    }

    func request(_ path: String, method: String = "GET", body: Data? = nil) -> URLRequest {
        var r = URLRequest(url: URL(string: baseURL.absoluteString + path)!)
        r.httpMethod = method
        if !token.isEmpty { r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let body {
            r.httpBody = body
            r.setValue("application/json; charset=utf-8", forHTTPHeaderField: "Content-Type")
        }
        return r
    }

    func call(_ r: URLRequest) async throws -> Data {
        let (data, response) = try await session.data(for: r)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard (200..<300).contains(status) else { throw DeskError.parse(status: status, body: data) }
        return data
    }

    private func get<T: Decodable>(_ path: String) async throws -> T {
        try Self.decode(T.self, try await call(request(path)))
    }

    private func post<T: Decodable>(_ path: String, json: Data = Data("{}".utf8)) async throws -> T {
        try Self.decode(T.self, try await call(request(path, method: "POST", body: json)))
    }

    private static func component(_ s: String) -> String {
        s.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? s
    }

    public func health() async throws -> Health { try await get("/health") }
    public func state() async throws -> CoreState { try await get("/state") }

    public func priceAlerts() async throws -> Data {
        try await call(request("/alerts"))
    }

    public func createPriceAlert(json: Data) async throws {
        _ = try await call(request("/alerts", method: "POST", body: json))
    }

    public func updatePriceAlert(id: String, json: Data) async throws {
        _ = try await call(request("/alerts/\(Self.component(id))", method: "PUT", body: json))
    }

    /// The member's list from the hub becomes this account's (`{"alerts": [...]}`).
    /// The answer's `local` lists alerts made here the hub does not have yet.
    @discardableResult
    public func syncPriceAlerts(json: Data) async throws -> Data {
        try await call(request("/alerts", method: "PUT", body: json))
    }

    public func deletePriceAlert(id: String) async throws {
        _ = try await call(request("/alerts/\(Self.component(id))", method: "DELETE"))
    }

    public func runChartScriptJSON(_ payload:Data) async throws -> Data {
        guard payload.count<=2*1024*1024,let fields=try JSONSerialization.jsonObject(with:payload) as? [String:Any],Set(fields.keys)==["source","inputs","symbol","tf","bars"],let source=fields["source"] as? String,source.utf8.count<=65536,let bars=fields["bars"] as? [Any],bars.count<=10000,let inputs=fields["inputs"] as? [String:Any],inputs.count<=32 else {throw NSError(domain:"chart_script",code:400,userInfo:[NSLocalizedDescriptionKey:"Invalid isolated script request."])}
        return try await call(request("/scripts/run",method:"POST",body:payload))
    }

    public func bars(symbol: String, timeframe: String, count: Int = 300, before: Int64? = nil) async throws -> [CoreBar] {
        var path = "/bars?symbol=\(Self.component(symbol))&tf=\(timeframe)&count=\(count)"
        if let before { path += "&before=\(before)" }
        return try await get(path)
    }

    public func chartAnalysis(symbol: String, timeframe: String, count: Int = 300) async throws -> Data {
        try await call(request("/markup?symbol=\(Self.component(symbol))&tf=\(Self.component(timeframe))&bars=\(count)"))
    }

    public func watchChart(symbol: String) async throws {
        let body = try JSONSerialization.data(withJSONObject: ["symbols": [symbol]])
        _ = try await call(request("/watch", method: "POST", body: body))
    }

    public func deals(from: Int64, to: Int64) async throws -> [CoreDeal] { try await get("/deals?from=\(from)&to=\(to)") }
    public func signals() async throws -> SignalsState { try await get("/signals") }
    public func signalHistory() async throws -> [SignalRecord] { try await get("/signals/history") }
    public func appLatest() async throws -> AppRelease { try await get("/app/latest") }

    public func arm(_ ack: ArmAck) async throws -> EngineStatus {
        try await post("/arm", json: try JSONEncoder().encode(ack))
    }

    public func disarm() async throws -> EngineStatus { try await post("/disarm") }

    /// Native-reviewed market ticket: the estimate is read-only, while the
    /// confirmed mutation keeps one ID so an uncertain reply can be checked
    /// without creating a second order.
    public func executionPreview(_ command: Data) async throws {
        _ = try await call(request("/execution/preview", method: "POST", body: command))
    }

    public func mutate(_ command: Data, id: String, riskCash: Double) async throws -> BrokerResult {
        try await mutateSaved(Self.mutationBody(command, id: id, riskCash: riskCash))
    }

    public static func mutationBody(_ command: Data, id: String, riskCash: Double) throws -> Data {
        let commandValue = try JSONSerialization.jsonObject(with: command)
        let payload: [String: Any] = [
            "client_mutation_id": id,
            "command": commandValue,
            "risk_cash": riskCash,
        ]
        return try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
    }

    public func mutateSaved(_ body: Data) async throws -> BrokerResult {
        try Self.decode(BrokerResult.self, try await call(request("/mutate", method: "POST", body: body)))
    }

    /// A new order placed by hand, by the route its own bytes ask for: the
    /// first time and every time it is asked about again.
    public func sendOrder(_ body: Data) async throws -> BrokerResult {
        try Self.decode(BrokerResult.self, try await call(request(try OrderCommand.path(body: body), method: "POST", body: body)))
    }

    // MARK: - the trader's own rules

    public func rulebook() async throws -> Rulebook { try Rulebook.parse(try await call(request("/rulebook"))) }
    // Each of these answers with the rules as they are now, so a change that waits is seen at once.
    public func addRule(_ rule: [String: Any]) async throws -> Rulebook {
        try Rulebook.parse(try await call(request("/rulebook/rules", method: "POST", body: try RawJSON.data(rule))))
    }
    public func changeRule(_ id: String, _ rule: [String: Any]) async throws -> Rulebook {
        try Rulebook.parse(try await call(request("/rulebook/rules/\(Self.component(id))", method: "PUT", body: try RawJSON.data(rule))))
    }
    public func removeRule(_ id: String) async throws -> Rulebook {
        try Rulebook.parse(try await call(request("/rulebook/rules/\(Self.component(id))", method: "DELETE")))
    }
    /// Keeps a rule as it is: the change that was waiting does not happen.
    public func keepRule(_ id: String) async throws -> Rulebook {
        try Rulebook.parse(try await call(request("/rulebook/pending/\(Self.component(id))", method: "DELETE")))
    }
    public func readRules(_ text: String) async throws -> RuleReading {
        try RuleReading.parse(try await call(request("/rulebook/read", method: "POST", body: try RawJSON.data(["text": text]))))
    }

    // MARK: - settings, limits and news

    public func settings() async throws -> [String: Any] { try RawJSON.object(try await call(request("/settings"))) }
    public func saveSettings(_ settings: [String: Any]) async throws -> [String: Any] {
        try RawJSON.object(try await call(request("/settings", method: "PUT", body: try RawJSON.data(settings))))
    }
    public func guardian() async throws -> Guardian { try Guardian.parse(try await call(request("/propguard"))) }
    public func guardianPresets() async throws -> [Guardian.Preset] { try Guardian.presets(try await call(request("/propguard/presets"))) }
    public func saveGuardian(_ rules: [String: Any]) async throws {
        _ = try await call(request("/propguard", method: "PUT", body: try RawJSON.data(rules)))
    }
    /// Closes every trade, cancels every waiting order and disarms. Throws
    /// `close_incomplete` (409) when anything is still open.
    public func closeEverything() async throws {
        _ = try await call(request("/orders/batch", method: "POST", body: try RawJSON.data(["kind": "emergency_flatten_and_disarm"])))
    }
    /// The stop to entry on every trade in profit whose stop is short of it.
    public func moveWinnersToBreakeven() async throws -> BatchResult {
        try BatchResult.parse(try await call(request("/orders/batch", method: "POST", body: try RawJSON.data(BatchResult.moveWinners))))
    }

    // MARK: two orders as one plan

    /// Shares one risk between two entries. It places nothing.
    public func splitZone(_ body: Data) async throws -> Data { try await call(request("/trade/split-zone", method: "POST", body: body)) }
    public func linkedOrders() async throws -> [LinkedOrders] { try LinkedOrders.list(try await call(request("/orders/oco"))) }
    public func linkOrders(_ body: Data) async throws { _ = try await call(request("/orders/oco", method: "POST", body: body)) }
    public func unlinkOrders(_ id: String) async throws {
        let name = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) ?? id
        _ = try await call(request("/orders/oco/\(name)", method: "DELETE"))
    }

    public func calendar() async throws -> NewsCalendar { try NewsCalendar.parse(try await call(request("/calendar"))) }

    /// Change an existing trade: the exact bytes of a `TradeActionRequest`.
    /// Sending the same bytes again asks about the same change; it never
    /// makes a second one.
    public func tradeAction(_ body: Data) async throws -> BrokerResult {
        try Self.decode(BrokerResult.self, try await call(request("/execution/trade-action", method: "POST", body: body)))
    }

    /// Place a signal that was waiting, every layer of it, as one trade. The
    /// engine answers with its receipts, which the app does not read: it
    /// refreshes instead.
    public func approveSignal(_ id: String) async throws {
        _ = try await call(request("/signals/\(Self.component(id))/approve", method: "POST", body: Data("{}".utf8)))
    }

    public func rejectSignal(_ id: String) async throws {
        _ = try await call(request("/signals/\(Self.component(id))/reject", method: "POST", body: Data("{}".utf8)))
    }

    /// Off, Ask me or Auto for one channel: the whole settings document is
    /// read and written back with only that channel's mode changed.
    public func setChannelMode(_ channelId: Int64, _ mode: ChannelMode) async throws {
        let current = try await call(request("/settings"))
        let edited = try SettingsJSON.settingChannelMode(current, channelId: channelId, mode: mode)
        _ = try await call(request("/settings", method: "PUT", body: edited))
    }
}
