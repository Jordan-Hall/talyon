import Foundation

/// What a brand has switched on for its members (`GET /v1/me`). One the
/// server does not send is off.
public struct BrandSwitches: Equatable {
    public var on: Set<String>
    public init(_ on: Set<String> = []) { self.on = on }
    public static func parse(_ data: Data) throws -> BrandSwitches {
        let all = RawJSON.dict(RawJSON.dict(try RawJSON.object(data)["tenant"])["switches"])
        return BrandSwitches(Set(all.compactMap { RawJSON.bool($0.value) == true ? $0.key : nil }))
    }
}

/// Order flow from the brand's server (docs/ORDERFLOW.md, "Hub interface").
extension HubClient {
    public func switches() async throws -> BrandSwitches { try BrandSwitches.parse(try await authed("GET", "/v1/me")) }
    public func flowOffer() async throws -> FlowOffer { try FlowOffer.parse(try await authed("GET", "/v1/orderflow")) }
    public func flowQuestions() async throws -> FlowQuestions { try FlowQuestions.parse(try await authed("GET", "/v1/me/orderflow/certification")) }
    /// Whether the answers allow the brand's gold feed. True is "yes".
    public func answerFlowQuestions(_ answers: [String: Bool]) async throws -> Bool {
        try FlowQuestions.isPrivate(try await authed("PUT", "/v1/me/orderflow/certification", body: try RawJSON.data(["answers": answers])))
    }

    public func flowPast(_ sym: String, from: Int64, to: Int64, venues: [Int], res: Int) async throws -> FlowPast {
        try FlowPast.parse(try await authed("GET", HubClient.flowPastPath(sym, from: from, to: to, venues: venues, res: res)))
    }

    static func flowPastPath(_ sym: String, from: Int64, to: Int64, venues: [Int], res: Int) -> String {
        "/v1/orderflow/history?sym=\(component(sym))&from=\(from)&to=\(to)&venues=\(list(venues))&kinds=heat,trades,bar,mark,tape&res=\(res)"
    }
    static func flowStreamPath(_ sym: String, venues: [Int]) -> String {
        "/v1/stream/sse?orderflow=\(component(sym))&venues=\(list(venues))&kinds=heat,trades,bar,dom,tape,mark,status&back_s=3600"
    }
    private static func list(_ venues: [Int]) -> String { venues.map(String.init).joined(separator: ",") }

    /// Live order flow, an hour back first. It ends or throws when the
    /// connection drops; the page joins again.
    public func flow(_ sym: String, venues: [Int]) async throws -> AsyncThrowingStream<FlowMessage, Error> {
        guard let auth else { throw HubError.signedOut }
        var opening = request("GET", HubClient.flowStreamPath(sym, venues: venues), body: nil, token: try await auth.accessToken(), contentType: "application/json")
        opening.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        // A quiet stream still sends something every quarter of a minute.
        opening.timeoutInterval = 60
        let ask = opening
        return AsyncThrowingStream { continuation in
            let task = Task.detached {
                do {
                    let (bytes, response) = try await URLSession.shared.bytes(for: ask, delegate: HubRedirectPolicy())
                    let status = (response as? HTTPURLResponse)?.statusCode ?? 0
                    guard (200..<300).contains(status) else { throw HubError(status: status, message: "Order flow did not open.") }
                    for try await line in bytes.lines where line.hasPrefix("data:") {
                        if let message = FlowMessage.parse(Data(line.dropFirst("data:".count).utf8)) { continuation.yield(message) }
                    }
                    continuation.finish()
                } catch { continuation.finish(throwing: error) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// A fresh sign-in after the stream was refused for an old one.
    public func renewForFlow() async { _ = try? await flowOffer() }
}
