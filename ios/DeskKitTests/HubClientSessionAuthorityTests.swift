import XCTest
@testable import DeskKit

private final class SessionSwitchURLProtocol: URLProtocol {
    private static let lock = NSLock()
    private static var handlers: [String: (SessionSwitchURLProtocol) -> Void] = [:]
    static func install(host: String, handler: @escaping (SessionSwitchURLProtocol) -> Void) {
        lock.lock(); defer { lock.unlock() }; handlers[host] = handler
    }
    static func remove(host: String) {
        lock.lock(); defer { lock.unlock() }; handlers.removeValue(forKey: host)
    }
    override class func canInit(with request: URLRequest) -> Bool { request.url?.host?.hasSuffix(".authority.test") == true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        Self.lock.lock()
        let handler = Self.handlers[request.url?.host ?? ""]
        Self.lock.unlock()
        if let handler { handler(self) } else { client?.urlProtocol(self, didFailWithError: URLError(.badURL)) }
    }
    override func stopLoading() {}
    func respond(status: Int, body: String = #"{"error":"earlier session refused"}"#) {
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil, headerFields: ["Content-Type": "application/json"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }
}

private extension URLRequest {
    /// URLSession hands a URLProtocol the body as a stream and leaves httpBody empty.
    var sentBody: Data? {
        guard let stream = httpBodyStream else { return httpBody }
        stream.open(); defer { stream.close() }
        var data = Data(), chunk = [UInt8](repeating: 0, count: 4096)
        while true {
            let n = stream.read(&chunk, maxLength: chunk.count)
            if n <= 0 { return data }
            data.append(chunk, count: n)
        }
    }
}

private final class AuthorityRequests {
    private let lock = NSLock()
    private var values: [URLRequest] = []
    func append(_ request: URLRequest) { lock.lock(); defer { lock.unlock() }; values.append(request) }
    var requests: [URLRequest] { lock.lock(); defer { lock.unlock() }; return values }
}

final class HubClientSessionAuthorityTests: XCTestCase {
    func testMemberRsvpAndRemindersNeverReplay401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Member changes must not refresh"); return hubTokens(2) }; await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test", requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }; defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral; configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration); defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        for going in [true,false] {
            do { _ = try await client.memberRsvpJSON(2, going: going); XCTFail("Expected refusal") } catch { XCTAssertEqual((error as? HubError)?.status,401) }
            XCTAssertEqual(requests.requests.last?.httpMethod,going ? "PUT" : "DELETE")
            XCTAssertEqual(requests.requests.last?.url?.path,"/v1/events/2/rsvp")
            XCTAssertNil(requests.requests.last?.value(forHTTPHeaderField:"X-Tenant"))
        }
        do { _ = try await client.memberLiveAlertsJSON(true); XCTFail("Expected refusal") } catch { XCTAssertEqual((error as? HubError)?.status,401) }
        XCTAssertEqual(requests.requests.last?.sentBody,Data(#"{"on":true}"#.utf8))
        XCTAssertEqual(requests.requests.count,3)
    }
    func testMemberCommunityFiltersUseFixedPublicEndpoints() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }; await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test", requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 200,body:"{}") }; defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral; configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration); defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        _ = try await client.memberCommunityJSON(kind:"events",id:3,past:true)
        XCTAssertEqual(requests.requests.last?.url?.absoluteString,"https://\(host)/v1/events?past=true&limit=100&hub=3")
        XCTAssertEqual(requests.requests.last?.httpMethod,"GET")
        do { _ = try await client.memberCommunityJSON(kind:"admin",id:nil,past:false); XCTFail("Unknown route must refuse") } catch { XCTAssertEqual((error as? HubError)?.status,400) }
        XCTAssertEqual(requests.requests.count,1)
    }
    func testTraderAvatarBytesAreBoundedAndDeclaredMimeMatches() throws {
        let png = Data([137,80,78,71,13,10,26,10])
        XCTAssertEqual(try TraderAvatar(bytes: png, declared: "image/png").mime, "image/png")
        XCTAssertThrowsError(try TraderAvatar(bytes: png, declared: "image/jpeg"))
        XCTAssertThrowsError(try TraderAvatar(bytes: Data(repeating: 0, count: TraderAvatar.maximumBytes + 1)))
        XCTAssertThrowsError(try TraderAvatar(bytes: Data("<svg/>".utf8)))
    }
    func testOwnAndAdminTraderAvatarPutNeverReplay401AndUseRawBytes() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Image PUT must not refresh"); return hubTokens(2) }; await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test", requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }; defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral; configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration); defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        let image = try TraderAvatar(bytes: Data([137,80,78,71,13,10,26,10]))
        let targets: [Int64?] = [nil,2]
        for id in targets {
            do { _ = try await client.uploadTraderAvatarJSON(id, image: image); XCTFail("Expected refusal") }
            catch { XCTAssertEqual((error as? HubError)?.status, 401) }
            XCTAssertEqual(requests.requests.last?.httpMethod, "PUT")
            XCTAssertEqual(requests.requests.last?.url?.path, id == nil ? "/v1/me/trader-profile/avatar" : "/v1/admin/traders/2/avatar")
            XCTAssertEqual(requests.requests.last?.value(forHTTPHeaderField: "Content-Type"), "image/png")
            XCTAssertEqual(requests.requests.last?.sentBody, image.bytes)
        }
        XCTAssertEqual(requests.requests.count,2)
    }

    func testVenueAndEventWritesRejectUnknownFieldsAndNeverReplay401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Meetup writes must not refresh"); return hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test", requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral; configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration); defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { _ = try await client.changeMeetupJSON(kind: "hub", id: nil, payload: Data(#"{"tenant":"other"}"#.utf8)); XCTFail("Caller authority must refuse") }
        catch { XCTAssertEqual((error as? HubError)?.status, 400) }
        do { _ = try await client.deleteMeetupJSON(kind: "../../users", id: 7); XCTFail("Unknown resource must refuse") }
        catch { XCTAssertEqual((error as? HubError)?.status, 400) }
        XCTAssertEqual(requests.requests.count, 0)
        let hub = #"{"name":"London","city":"London","address":"Street","description":"Learning","members_only":true}"#
        let event = #"{"title":"Workshop","description":"Risk","location":"Room","hub_id":null,"starts_ms":1800000000000,"ends_ms":1800003600000,"capacity":null,"members_only":false}"#
        for (kind, payload) in [("hub", hub), ("event", event)] {
            let resource = kind == "hub" ? "hubs" : "events"
            do { _ = try await client.changeMeetupJSON(kind: kind, id: nil, payload: Data(payload.utf8)); XCTFail("Expected unauthorized") }
            catch { XCTAssertEqual((error as? HubError)?.status, 401) }
            XCTAssertEqual(requests.requests.last?.httpMethod, "POST"); XCTAssertEqual(requests.requests.last?.url?.path, "/v1/admin/\(resource)")
            let patch = kind == "hub" ? payload : String(payload.dropLast()) + #", "status":"cancelled"}"#
            do { _ = try await client.changeMeetupJSON(kind: kind, id: 7, payload: Data(patch.utf8)); XCTFail("Expected unauthorized") }
            catch { XCTAssertEqual((error as? HubError)?.status, 401) }
            XCTAssertEqual(requests.requests.last?.httpMethod, "PATCH"); XCTAssertEqual(requests.requests.last?.url?.path, "/v1/admin/\(resource)/7")
            do { _ = try await client.deleteMeetupJSON(kind: kind, id: 7); XCTFail("Expected unauthorized") }
            catch { XCTAssertEqual((error as? HubError)?.status, 401) }
            XCTAssertEqual(requests.requests.last?.httpMethod, "DELETE"); XCTAssertNil(requests.requests.last?.value(forHTTPHeaderField: "X-Tenant"))
        }
        XCTAssertEqual(requests.requests.count, 6)
    }

    func testLiveCallCreateRejectsCallerAuthorityAndNeverReplays401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Profile writes must not refresh"); return hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { _ = try await client.changeLiveCallJSON(nil, payload: Data(#"{"tenant":"other"}"#.utf8)); XCTFail("Caller authority must refuse") }
        catch { XCTAssertEqual((error as? HubError)?.status, 400) }
        XCTAssertEqual(requests.requests.count, 0)
        let payload = Data(#"{"title":"Gold","description":"Risk","educator_id":null,"starts_ms":1800000000000,"duration_min":60,"join_url":"","recording_url":"","members_only":true}"#.utf8)
        do { _ = try await client.changeLiveCallJSON(nil, payload: payload); XCTFail("Expected unauthorized") }
        catch { XCTAssertEqual((error as? HubError)?.status, 401) }
        XCTAssertEqual(requests.requests.count, 1)
        XCTAssertEqual(requests.requests.first?.httpMethod, "POST")
        XCTAssertEqual(requests.requests.first?.url?.path, "/v1/admin/live-calls")
        XCTAssertNil(requests.requests.first?.value(forHTTPHeaderField: "X-Tenant"))
    }
    func testLiveCallDeletionNeverReplays401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Avatar removal must not refresh"); return hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { _ = try await client.deleteLiveCallJSON(7); XCTFail("Expected unauthorized") }
        catch { XCTAssertEqual((error as? HubError)?.status, 401) }
        XCTAssertEqual(requests.requests.count, 1)
        XCTAssertEqual(requests.requests.first?.httpMethod, "DELETE")
        XCTAssertEqual(requests.requests.first?.url?.path, "/v1/admin/live-calls/7")
    }

    func testTraderProfileRejectsCallerAuthorityAndNeverReplays401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Profile writes must not refresh"); return hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { _ = try await client.updateTraderProfileJSON(7, payload: Data(#"{"tenant":"other"}"#.utf8)); XCTFail("Caller authority must refuse") }
        catch { XCTAssertEqual((error as? HubError)?.status, 400) }
        XCTAssertEqual(requests.requests.count, 0)
        let payload = Data(#"{"headline":"Gold","bio":"Biography","specialities":[],"learning_notes":"Risk first","path":[]}"#.utf8)
        do { _ = try await client.updateTraderProfileJSON(7, payload: payload); XCTFail("Expected unauthorized") }
        catch { XCTAssertEqual((error as? HubError)?.status, 401) }
        XCTAssertEqual(requests.requests.count, 1)
        XCTAssertEqual(requests.requests.first?.httpMethod, "PATCH")
        XCTAssertEqual(requests.requests.first?.url?.path, "/v1/admin/traders/7")
        XCTAssertNil(requests.requests.first?.value(forHTTPHeaderField: "X-Tenant"))
    }
    func testTraderAvatarRemovalNeverReplays401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Avatar removal must not refresh"); return hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { _ = try await client.removeTraderAvatarJSON(7); XCTFail("Expected unauthorized") }
        catch { XCTAssertEqual((error as? HubError)?.status, 401) }
        XCTAssertEqual(requests.requests.count, 1)
        XCTAssertEqual(requests.requests.first?.httpMethod, "DELETE")
        XCTAssertEqual(requests.requests.first?.url?.path, "/v1/admin/traders/7/avatar")
    }
    func testChartCopyRejectsZeroAndNeverReplays401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in XCTFail("Copy must not refresh"); return hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 401) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { try await client.setChartCopy(chartId: 7, copying: true, expectedVersion: 0); XCTFail("Zero must refuse") }
        catch { XCTAssertEqual((error as? HubError)?.status, 400) }
        XCTAssertEqual(requests.requests.count, 0)
        do { try await client.setChartCopy(chartId: 7, copying: true, expectedVersion: 3); XCTFail("Expected unauthorized") }
        catch { XCTAssertEqual((error as? HubError)?.status, 401) }
        XCTAssertEqual(requests.requests.count, 1)
        XCTAssertEqual(requests.requests.first?.url?.query, "expected_version=3")
    }
    func testChartCopyCarriesReviewedDetailVersionWithoutFetchingLatest() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in requests.append(operation.request); operation.respond(status: 409) }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do { try await client.setChartCopy(chartId: 7, copying: true, expectedVersion: 3); XCTFail("Expected stale detail refusal") }
        catch { XCTAssertEqual((error as? HubError)?.status, 409) }
        XCTAssertEqual(requests.requests.count, 1)
        XCTAssertEqual(requests.requests.first?.httpMethod, "PUT")
        XCTAssertEqual(requests.requests.first?.url?.query, "expected_version=3")
    }
    func testOldReviewedPutCannotRetryUnderNewLoginAfter401() async throws {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        let host = UUID().uuidString.lowercased() + ".authority.test"
        let requests = AuthorityRequests()
        SessionSwitchURLProtocol.install(host: host) { operation in
            requests.append(operation.request)
            Task {
                await auth.accept(hubTokens(9))
                operation.respond(status: 401)
            }
        }
        defer { SessionSwitchURLProtocol.remove(host: host) }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [SessionSwitchURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let client = HubClient(baseURL: URL(string: "https://\(host)")!, transport: URLSessionHubTransport(session: session), auth: auth)
        do {
            try await client.putSharedDrawing(chartId: 8, drawingId: "level", payload: Data(#"{"id":"level"}"#.utf8), expectedVersion: 3)
            XCTFail("The earlier reviewed request must stop when a new login replaces it")
        } catch { XCTAssertEqual((error as? HubError)?.status, 409) }
        XCTAssertEqual(requests.requests.count, 1, "No second PUT may use the new login's token")
        XCTAssertEqual(requests.requests.first?.httpMethod, "PUT")
        XCTAssertEqual(requests.requests.first?.value(forHTTPHeaderField: "Authorization"), "Bearer a1")
        let token = try await auth.accessToken()
        XCTAssertEqual(token, "a9", "An earlier 401 must not sign out the newer login")
    }
}
