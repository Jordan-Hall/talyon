import XCTest
@testable import DeskKit

/// Responses captured from a real local gd-hub (DeskKitTests/Fixtures/hub),
/// the same files the Android app's hub tests read.
enum HubFixture {
    static func data(_ name: String) throws -> Data {
        let bundle = Bundle(for: Fixture.self)
        let url = bundle.url(forResource: name, withExtension: "json", subdirectory: "hub")
            ?? bundle.url(forResource: name, withExtension: "json")
        return try Data(contentsOf: try XCTUnwrap(url, "missing hub fixture \(name)"))
    }

    static func decode<T: Decodable>(_ type: T.Type, _ name: String) throws -> T {
        try JSONDecoder().decode(T.self, from: try data(name))
    }
}

final class MemoryTokenStore: HubTokenStore {
    var saved: HubStoredSession?
    init(_ saved: HubStoredSession? = nil) { self.saved = saved }
    func read() -> HubStoredSession? { saved }
    func write(_ session: HubStoredSession?) { saved = session }
}

final class TestClock {
    var now = Date(timeIntervalSince1970: 1_790_000_000)
}

actor CallCounter {
    private(set) var count = 0
    func next() -> Int {
        count += 1
        return count
    }
}

func hubTokens(_ n: Int, expiresIn: Int64 = 900) -> HubTokens {
    HubTokens(accessToken: "a\(n)", accessExpiresIn: expiresIn, refreshToken: "r\(n)", refreshExpiresIn: 2_592_000,
              user: HubUser(id: 4, email: "cus@tmt.test"))
}

// MARK: - models

final class HubDecodingTests: XCTestCase {
    func testTokensUserAndTenantDecode() throws {
        let t = try HubFixture.decode(HubTokens.self, "tokens")
        XCTAssertEqual(t.accessExpiresIn, 900)
        XCTAssertEqual(t.refreshExpiresIn, 2_592_000)
        XCTAssertEqual(t.user.id, 4)
        XCTAssertEqual(t.user.role, "customer")
        XCTAssertEqual(t.tenant?.id, "tmt")
        XCTAssertEqual(t.tenant?.registration, "open")
    }

    func testTheBrandForTheSignInScreen() throws {
        let b = try HubFixture.decode(HubBrand.self, "tenant")
        XCTAssertEqual(b.name, "Partner Brand")
        XCTAssertEqual(b.accent, "#E8C46A")
        XCTAssertNil(b.logoURL)
        XCTAssertTrue(b.signUpOpen)
    }

    func testAccountsDecode() throws {
        let list = try HubFixture.decode(HubAccountsEnvelope.self, "accounts").accounts
        XCTAssertEqual(list.count, 2)
        XCTAssertEqual(list[0].login, 51_234_567)
        XCTAssertEqual(list[0].mode, "demo")
        XCTAssertEqual(list[1].mode, "real")
    }

    func testACallEventDecodes() throws {
        let s = try HubFixture.decode(HubSignal.self, "signal_call")
        XCTAssertEqual(s.id, 1)
        XCTAssertEqual(s.kind, "call")
        XCTAssertEqual(s.channelId, -1_001_000_000_010)
        XCTAssertEqual(s.channel, "JT Gold VIP")
        XCTAssertNil(s.replyTo)
        XCTAssertEqual(s.call?.side, "buy")
        XCTAssertEqual(s.call?.entries, [4390])
        XCTAssertEqual(s.call?.stop, 4380)
        XCTAssertEqual(s.call?.targets, [4400, 4410])
        XCTAssertTrue(s.actions.isEmpty)
    }

    func testAManagementEventKeepsItsActions() throws {
        let s = try HubFixture.decode(HubSignal.self, "signal_management")
        XCTAssertEqual(s.kind, "management")
        XCTAssertEqual(s.replyTo, 1001)
        XCTAssertNil(s.call)
        XCTAssertEqual(s.actions.first?["type"]?.text, "set_stop")
    }

    func testTheCatchUpPage() throws {
        let page = try HubFixture.decode(HubSignalPage.self, "signals_page")
        XCTAssertEqual(page.events.map(\.id), [1, 2])
        XCTAssertEqual(page.latestId, 2)
    }

    func testCapabilitiesForEachRole() throws {
        XCTAssertEqual(try HubFixture.decode(HubCapabilities.self, "capabilities_customer").capabilities, [])
        let staff = try HubFixture.decode(HubCapabilities.self, "capabilities_staff")
        XCTAssertEqual(staff.role, "staff")
        XCTAssertFalse(staff.owner)
        XCTAssertTrue(staff.capabilities.contains("accounts.view"))
        XCTAssertFalse(staff.capabilities.contains("audit.view"))
        XCTAssertTrue(try HubFixture.decode(HubCapabilities.self, "capabilities_owner").owner)
    }

    func testPushConfigAndTheNativeProfile() throws {
        let push = try HubFixture.decode(HubPushConfig.self, "push_config")
        XCTAssertEqual(push.vapidPublicKey?.count, 87)
        XCTAssertFalse(push.apns)
        let none = try JSONDecoder().decode(HubPushConfig.self, from: Data(#"{"webpush":null,"apns":true}"#.utf8))
        XCTAssertNil(none.vapidPublicKey)
        XCTAssertTrue(none.apns)

        let bundle = try XCTUnwrap(JSONSerialization.jsonObject(with: try HubFixture.data("native_profile")) as? [String: Any])
        XCTAssertEqual(bundle["address"] as? String, "mt5-demo.example.net:443")
        let account = (bundle["profile"] as? [String: Any])?["account"] as? [String: Any]
        XCTAssertEqual((account?["login"] as? NSNumber)?.int64Value, 51_234_567)
        XCTAssertEqual(account?["server"] as? String, "VantageInternational-Demo")
    }

    func testAdminLists() throws {
        XCTAssertEqual(try HubFixture.decode(HubUsersEnvelope.self, "admin_users").users.first?.role, "owner")
        let roles = try HubFixture.decode(HubRolesEnvelope.self, "admin_roles_staff").roles
        XCTAssertEqual(roles.filter(\.editableByYou).map(\.key), ["staff", "customer"])
        let offers = try HubFixture.decode(HubOffersEnvelope.self, "admin_channels").channels
        XCTAssertEqual(offers.map(\.name).sorted(), ["BTC Scalps", "JT Gold VIP"])
        XCTAssertEqual(offers.first?.access, "grant")
        XCTAssertEqual(try HubFixture.decode(HubAccountsEnvelope.self, "admin_accounts").accounts.count, 2)
    }

    func testTheServersRefusalsReadAsSentences() throws {
        let forbidden = HubError.parse(status: 403, body: try HubFixture.data("forbidden"))
        XCTAssertTrue(forbidden.isForbidden)
        XCTAssertEqual(forbidden.message, "missing capability audit.view")
        XCTAssertEqual(HubWords.problem(forbidden, brand: "TMT"), "Not allowed: Missing capability audit.view.")
        let password = HubError.parse(status: 400, body: try HubFixture.data("password_refused"))
        XCTAssertEqual(HubWords.problem(password, brand: "TMT"),
                       "Never send an MT5 password to the hub; only login, server, broker and mode.")
        XCTAssertEqual(HubWords.problem(HubError(status: 0, message: "offline"), brand: "TMT"),
                       "Cannot reach TMT. Check your connection, or the server address in Settings.")
        XCTAssertEqual(HubWords.problem(HubError(status: 401, message: "email or password is wrong"), brand: "TMT"),
                       "Email or password is wrong.")
    }
}

// MARK: - auth

final class HubAuthTests: XCTestCase {
    func testTheAccessTokenIsReusedUntilAMinuteBeforeItExpires() async throws {
        let clock = TestClock()
        let counter = CallCounter()
        let store = MemoryTokenStore()
        let auth = HubAuth(store: store, now: { clock.now }) { _ in hubTokens(await counter.next() + 1) }
        await auth.accept(hubTokens(1))
        XCTAssertEqual(store.saved?.refreshToken, "r1")

        clock.now += 839
        let early = try await auth.accessToken()
        XCTAssertEqual(early, "a1")
        let noRefreshYet = await counter.count
        XCTAssertEqual(noRefreshYet, 0)

        clock.now += 2
        let late = try await auth.accessToken()
        XCTAssertEqual(late, "a2")
        XCTAssertEqual(store.saved?.refreshToken, "r2", "the new refresh token is saved")
    }

    func testConcurrentCallersShareOneRefresh() async throws {
        let counter = CallCounter()
        let store = MemoryTokenStore(HubStoredSession(refreshToken: "r0", userId: 4, email: "cus@tmt.test"))
        var presented: [String] = []
        let auth = HubAuth(store: store) { token in
            presented.append(token)
            let n = await counter.next()
            try await Task.sleep(nanoseconds: 50_000_000)
            return hubTokens(n)
        }
        let tokens = try await withThrowingTaskGroup(of: String.self) { group in
            for _ in 0..<6 { group.addTask { try await auth.accessToken() } }
            var all: [String] = []
            for try await t in group { all.append(t) }
            return all
        }
        XCTAssertEqual(Set(tokens), ["a1"])
        let calls = await counter.count
        XCTAssertEqual(calls, 1, "a refresh token works once; a second use would end the session")
        XCTAssertEqual(presented, ["r0"])
    }

    func testForceRefreshOnlyReplacesTheTokenThatWasRefused() async throws {
        let counter = CallCounter()
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(await counter.next() + 1) }
        await auth.accept(hubTokens(1))
        let unchanged = try await auth.forceRefresh(stale: "a0")
        XCTAssertEqual(unchanged, "a1", "someone already refreshed past a0")
        var calls = await counter.count
        XCTAssertEqual(calls, 0)
        let fresh = try await auth.forceRefresh(stale: "a1")
        XCTAssertEqual(fresh, "a2")
        calls = await counter.count
        XCTAssertEqual(calls, 1)
    }

    func testARefusedRefreshSignsOut() async throws {
        let store = MemoryTokenStore(HubStoredSession(refreshToken: "spent", userId: 4, email: ""))
        let auth = HubAuth(store: store) { _ in throw HubError(status: 401, message: "unauthorized") }
        do {
            _ = try await auth.accessToken()
            XCTFail("expected a refusal")
        } catch let e as HubError {
            XCTAssertEqual(e.status, 401)
        }
        XCTAssertNil(store.saved)
        let has = await auth.hasSession
        XCTAssertFalse(has)
        let reason = await auth.endedReason
        XCTAssertEqual(reason, "Your session ended. Sign in again.")
    }

    func testANetworkFailureKeepsTheSession() async throws {
        let store = MemoryTokenStore(HubStoredSession(refreshToken: "r0", userId: 4, email: ""))
        let auth = HubAuth(store: store) { _ in throw HubError(status: 0, message: "offline") }
        _ = try? await auth.accessToken()
        XCTAssertEqual(store.saved?.refreshToken, "r0")
    }

    func testNoSessionMeansSignedOut() async {
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(1) }
        do {
            _ = try await auth.accessToken()
            XCTFail("expected signed out")
        } catch {
            XCTAssertEqual(error as? HubError, HubError.signedOut)
        }
    }
}

// MARK: - client

final class FakeHubTransport: HubTransport {
    var requests: [URLRequest] = []
    var replies: [(Int, Data)]

    init(_ replies: [(Int, Data)]) { self.replies = replies }

    func send(_ request: URLRequest) async throws -> (Data, Int) {
        requests.append(request)
        let (status, body) = replies.isEmpty ? (500, Data()) : replies.removeFirst()
        return (body, status)
    }
}

final class HubClientTests: XCTestCase {
    private let base = URL(string: "https://hub.example.com")!

    func testChartMutationsSendCapturedVersionAndDoNotRefreshConflict() async throws {
        let transport = FakeHubTransport([(200, Data("{}".utf8)), (200, Data("{}".utf8)), (409, Data(#"{"error":"chart changed"}"#.utf8))])
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(1) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: base, transport: transport, auth: auth)
        try await client.putSharedDrawing(chartId: 8, drawingId: "level_a", payload: Data(#"{"id":"level_a","shape":"horizontal","points":[{"time":1700000000,"price":2000}]}"#.utf8), expectedVersion: 12)
        try await client.deleteSharedDrawing(chartId: 8, drawingId: "level_a", expectedVersion: 13)
        do {
            try await client.updateChartSharing(chartId: 8, visibility: "brand", live: true, expectedVersion: 14)
            XCTFail("The captured version conflict must surface to the owner")
        } catch let error as HubError { XCTAssertEqual(error.status, 409) }
        XCTAssertEqual(transport.requests.map { $0.url?.query }, ["expected_version=12", "expected_version=13", "expected_version=14"])
        XCTAssertEqual(transport.requests.map(\.httpMethod), ["PUT", "DELETE", "PATCH"])
    }

    func testInvalidChartVersionDoesNotDispatch() async throws {
        let transport = FakeHubTransport([])
        let client = HubClient(baseURL: base, transport: transport)
        do {
            try await client.deleteSharedDrawing(chartId: 8, drawingId: "level_a", expectedVersion: 0)
            XCTFail("Invalid review should be refused locally")
        } catch let error as HubError { XCTAssertEqual(error.status, 400) }
        XCTAssertTrue(transport.requests.isEmpty)
    }

    func testProfileImportSendsReviewedGuardAndOnlyTemplateFields() async throws {
        for (reviewed, query) in [("absent", "expect_absent=true"), ("1234", "expected_updated_ms=1234")] {
            let transport = FakeHubTransport([(200, Data(#"{"server":"Broker Live","broker":""}"#.utf8))])
            let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(1) }
            await auth.accept(hubTokens(1))
            let client = HubClient(baseURL: base, transport: transport, auth: auth)
            let profile = try NativeProfileImport.parse(Data(#"{"address":"broker.test:443","profile":{"client_build":6182,"server_build":6000,"environment":"opaque","account":{"server":"Broker Live","login":123,"password":"private"}}}"#.utf8))
            _ = try await client.importBrokerProfile(profile, updatedMs: reviewed)
            let request = try XCTUnwrap(transport.requests.first)
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.absoluteString, "https://hub.example.com/v1/admin/native-profiles?\(query)")
            let body = try XCTUnwrap(request.httpBody)
            XCTAssertFalse(String(decoding: body, as: UTF8.self).contains("private"))
            XCTAssertFalse(String(decoding: body, as: UTF8.self).contains("account"))
        }
    }

    func testInvalidProfileImportGuardDoesNotSendARequest() async throws {
        let transport = FakeHubTransport([])
        let client = HubClient(baseURL: base, transport: transport)
        let profile = try NativeProfileImport.parse(Data(#"{"server":"Live","address":"broker.test:443","client_build":6182,"server_build":6000,"environment":"opaque"}"#.utf8))
        for reviewed in ["", "-1", "01", "1&expect_absent=true", "9223372036854775808"] {
            do {
                _ = try await client.importBrokerProfile(profile, updatedMs: reviewed)
                XCTFail("Accepted invalid profile guard")
            } catch {}
        }
        XCTAssertTrue(transport.requests.isEmpty)
    }

    func testARefusedAccessTokenIsRefreshedOnceAndTheCallRepeated() async throws {
        let transport = FakeHubTransport([(401, Data(#"{"error":"unauthorized"}"#.utf8)), (200, try HubFixture.data("accounts"))])
        let counter = CallCounter()
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(await counter.next() + 1) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: base, transport: transport, auth: auth)
        let accounts = try await client.accounts()
        XCTAssertEqual(accounts.count, 2)
        XCTAssertEqual(transport.requests.map { $0.value(forHTTPHeaderField: "Authorization") }, ["Bearer a1", "Bearer a2"])
        XCTAssertEqual(transport.requests.first?.url?.absoluteString, "https://hub.example.com/v1/accounts")
    }

    func testASecond401EndsTheSession() async throws {
        let refused = Data(#"{"error":"unauthorized"}"#.utf8)
        let transport = FakeHubTransport([(401, refused), (401, refused)])
        let store = MemoryTokenStore()
        let auth = HubAuth(store: store) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: base, transport: transport, auth: auth)
        do {
            _ = try await client.capabilities()
            XCTFail("expected a refusal")
        } catch let e as HubError {
            XCTAssertTrue(e.isUnauthorized)
        }
        XCTAssertNil(store.saved)
    }

    func testAddingAnAccountSendsExactlyLoginServerBrokerAndMode() async throws {
        let reply = Data(#"{"account":{"id":3,"login":51234567,"server":"VantageInternational-Demo"}}"#.utf8)
        let transport = FakeHubTransport([(200, reply)])
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: base, transport: transport, auth: auth)
        let added = try await client.addAccount(NewHubAccount(login: 51_234_567, server: " VantageInternational-Demo ", broker: "Vantage", mode: "demo"))
        XCTAssertEqual(added.id, 3)
        let sent = try XCTUnwrap(transport.requests.first)
        XCTAssertEqual(sent.httpMethod, "POST")
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: try XCTUnwrap(sent.httpBody)) as? [String: Any])
        XCTAssertEqual(Set(body.keys), ["login", "server", "broker", "mode"])
        XCTAssertFalse(body.keys.contains { $0.lowercased().contains("pass") })
        XCTAssertEqual(body["server"] as? String, "VantageInternational-Demo")
    }

    func testABrokerSearchAsksByNameAndReadsServers() async throws {
        let reply = Data(#"{"servers":[],"brokers":[{"company":"Raw Trading Ltd","servers":[{"name":"ICMarketsSC-Demo","company":"Raw Trading Ltd","mode":"demo","addresses":["mt5.example.net:443"]},{"name":"ICMarketsSC-Old","addresses":[]}]}],"suggested":[],"truncated":true}"#.utf8)
        let transport = FakeHubTransport([(200, reply)])
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: base, transport: transport, auth: auth)
        let found = try await client.searchMt5Servers("A&B +1")
        let sent = try XCTUnwrap(transport.requests.first?.url?.absoluteString)
        XCTAssertTrue(sent.hasSuffix("/v1/mt5/servers?q=A%26B%20%2B1"), sent)
        let servers = try XCTUnwrap(found.brokers.first).servers
        XCTAssertEqual(servers.map(\.reachable), [true, false])
        XCTAssertEqual(servers[1].mode, "real")
        XCTAssertTrue(found.truncated)
        XCTAssertTrue(found.lists(" icmarketssc-demo "))
        XCTAssertFalse(found.lists("ICMarketsSC-Live"))
    }

    func testA403CarriesTheServersReason() async throws {
        let transport = FakeHubTransport([(403, try HubFixture.data("forbidden"))])
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: base, transport: transport, auth: auth)
        do {
            _ = try await client.audit()
            XCTFail("expected 403")
        } catch let e as HubError {
            XCTAssertEqual(e.status, 403)
            XCTAssertEqual(e.message, "missing capability audit.view")
        }
    }

    func testASecondFactorComesBackAsAChallenge() async throws {
        let body = Data(#"{"mfa_required":true,"mfa_token":"tok","methods":["totp","recovery"],"expires_in":600}"#.utf8)
        let client = HubClient(baseURL: base, transport: FakeHubTransport([(200, body)]))
        let result = try await client.login(tenant: "talyon", email: "a@x.io", password: "pw", device: "iPhone")
        XCTAssertEqual(result, .needsCode(HubChallenge(token: "tok", methods: ["totp", "recovery"])))
    }

    func testSignInIsPublicAndCarriesTheBrand() async throws {
        let transport = FakeHubTransport([(200, try HubFixture.data("tokens"))])
        let client = HubClient(baseURL: base, transport: transport)
        guard case .done(let tokens) = try await client.login(tenant: "tmt", email: " cus@tmt.test ", password: "pw", device: "iPhone") else {
            return XCTFail("expected tokens")
        }
        XCTAssertEqual(tokens.user.id, 4)
        let sent = try XCTUnwrap(transport.requests.first)
        XCTAssertNil(sent.value(forHTTPHeaderField: "Authorization"))
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: try XCTUnwrap(sent.httpBody)) as? [String: String])
        XCTAssertEqual(body["tenant"], "tmt")
        XCTAssertEqual(body["email"], "cus@tmt.test")
    }

    func testHubAddressesAndTheStreamURL() {
        XCTAssertNil(HubClient.hubURL(""))
        XCTAssertNil(HubClient.hubURL("ftp://hub.example.com"))
        XCTAssertEqual(HubClient.hubURL("hub.example.com/")?.absoluteString, "https://hub.example.com")
        XCTAssertEqual(HubClient.hubURL("http://127.0.0.1:8795")?.absoluteString, "http://127.0.0.1:8795")
        XCTAssertEqual(HubClient.streamURL(base: base, since: 7).absoluteString, "wss://hub.example.com/v1/stream?since=7")
        XCTAssertEqual(HubClient.streamURL(base: URL(string: "http://127.0.0.1:8795")!, since: nil).absoluteString,
                       "ws://127.0.0.1:8795/v1/stream")
    }
}

// MARK: - stream

final class HubStreamTests: XCTestCase {
    func testFramesAreToldApart() throws {
        let hello = String(decoding: try HubFixture.data("stream_hello"), as: UTF8.self)
        XCTAssertEqual(HubFrame.parse(hello), .hello(latestId: 0, heartbeatSecs: 25))
        XCTAssertEqual(HubFrame.parse(#"{"type":"ping","last_id":0}"#), .ping(lastId: 0))
        XCTAssertEqual(HubFrame.parse(#"{"type":"reauth"}"#), .reauth)
        XCTAssertEqual(HubFrame.parse(#"{"type":"later"}"#), .other("later"))
        XCTAssertNil(HubFrame.parse("not json"))
        guard case .signal(let s)? = HubFrame.parse(String(decoding: try HubFixture.data("signal_call"), as: UTF8.self)) else {
            return XCTFail("expected a signal")
        }
        XCTAssertEqual(s.id, 1)
    }

    func testAFirstConnectAsksForNoBacklogAndStartsAtTheLatest() {
        var r = HubResumePoint()
        XCTAssertNil(r.since, "since=0 would replay every stored signal as notifications")
        r.hello(latestId: 41)
        XCTAssertEqual(r.since, 41)
        XCTAssertFalse(r.accept(41))
        XCTAssertTrue(r.accept(42))
        r.hello(latestId: 99)
        XCTAssertEqual(r.since, 42, "a later hello never skips signals this phone has not had")
    }

    func testPingsNeverMoveTheResumePointAndDuplicatesAreDropped() {
        var r = HubResumePoint(lastId: 12)
        r.ping(0)
        XCTAssertEqual(r.since, 12)
        XCTAssertFalse(r.accept(12))
        XCTAssertFalse(r.accept(3))
        XCTAssertTrue(r.accept(13))
        XCTAssertEqual(r.since, 13)
    }

    func testBackoffDoublesToAMinute() {
        XCTAssertEqual((0...7).map(hubBackoff(attempt:)), [1, 2, 4, 8, 16, 32, 60, 60])
    }

    func testTheFeedReplacesAnEditAndKeepsNewestFirst() throws {
        var feed = HubSignalFeed()
        let call = try HubFixture.decode(HubSignal.self, "signal_call")
        let manage = try HubFixture.decode(HubSignal.self, "signal_management")
        XCTAssertTrue(feed.add(call))
        XCTAssertTrue(feed.add(manage))
        XCTAssertFalse(feed.add(call), "the same id twice")
        var edit = call
        edit.id = 3
        edit.edited = true
        XCTAssertTrue(feed.add(edit))
        XCTAssertEqual(feed.items.map(\.id), [3, 2])
    }
}

// MARK: - words and permissions

final class HubWordsTests: XCTestCase {
    private func event(_ json: String) throws -> HubSignal {
        try JSONDecoder().decode(HubSignal.self, from: Data(json.utf8))
    }

    func testACallReadsAsASentence() throws {
        let s = try HubFixture.decode(HubSignal.self, "signal_call")
        let w = HubWords.signal(s)
        XCTAssertEqual(w.head, "Buy Gold at 4390.00")
        XCTAssertEqual(w.detail, "Stop 4380.00 \u{00B7} TP1 4400.00, TP2 4410.00")
        XCTAssertEqual(HubWords.source(s, brand: "Partner Brand"), "JT Gold VIP \u{00B7} from Partner Brand")
        let n = HubWords.notification(s)
        XCTAssertEqual(n.title, "JT Gold VIP")
        XCTAssertEqual(n.body, "Buy Gold at 4390.00\nStop 4380.00 \u{00B7} TP1 4400.00, TP2 4410.00")
    }

    func testCallShapes() throws {
        func head(_ call: String, edited: Bool = false) throws -> (head: String, detail: String) {
            HubWords.signal(try event(#"{"id":9,"kind":"call","channel":"C","edited":\#(edited),"call":\#(call)}"#))
        }
        XCTAssertEqual(try head(#"{"symbol":"XAUUSD","side":"sell","entries":[],"market":true,"targets":[]}"#).head, "Sell Gold at market")
        XCTAssertEqual(try head(#"{"symbol":"XAUUSD","side":"sell","entries":[],"targets":[]}"#).detail, "No stop given")
        XCTAssertEqual(try head(#"{"symbol":"XAUUSD","side":"buy","entries":[4390,4385],"entry_is_range":true}"#).head, "Buy Gold at 4390.00\u{2013}4385.00")
        XCTAssertEqual(try head(#"{"symbol":"XAUUSD","side":"buy","entries":[4390,4385,4380]}"#).head, "Buy Gold at 4390.00, 3 entries")
        XCTAssertEqual(try head(#"{"symbol":"BTCUSD","entries":[65000]}"#).head, "Bitcoin, direction not given")
        XCTAssertEqual(try head(#"{"symbol":"XAUUSD","side":"buy","entries":[4390]}"#, edited: true).head, "Edited: Buy Gold at 4390.00")
        let four = try head(#"{"symbol":"XAUUSD","side":"buy","entries":[1],"stop":0.5,"targets":[2,3,4,5]}"#).detail
        XCTAssertEqual(four, "Stop 0.50 \u{00B7} TP1 2.00, TP2 3.00, TP3 4.00")
        let noCall = HubWords.signal(try event(#"{"id":9,"kind":"call","channel":"","text":"Gold buy now\nmore"}"#))
        XCTAssertEqual(noCall.head, "A channel posted a signal")
        XCTAssertEqual(noCall.detail, "Gold buy now")
    }

    func testManagementAndCancel() throws {
        let fixture = HubWords.signal(try HubFixture.decode(HubSignal.self, "signal_management"))
        XCTAssertEqual(fixture.head, "JT Gold VIP changed a trade")
        XCTAssertEqual(fixture.detail, "Stop to 4385.00")

        let actions = #"[{"type":"stop_pips","pips":30},{"type":"stop_to_target","target":1},{"type":"breakeven"},{"type":"close_at","hour":9,"minute":5},{"type":"trail","pips":12.5},{"type":"set_targets","targets":[4400,4410]},{"type":"partial_close","fraction":0.5},{"type":"close_all"},{"type":"cancel"},{"type":"cancel_at_candle_close","minutes":15},{"type":"entry_missed"},{"type":"target_hit","target":2},{"type":"stop_on_close","level":4380,"minutes":5},{"type":"cancel_pending"},{"type":"new_thing"}]"#
        let all = HubWords.signal(try event(#"{"id":5,"kind":"management","channel":"C","actions":\#(actions)}"#)).detail
        XCTAssertEqual(all.components(separatedBy: " \u{00B7} "), [
            "Stop 30 pips from entry", "Stop to TP1", "Stop to breakeven", "Close at 09:05", "Trail by 12.5 pips",
            "Targets 4400.00, 4410.00", "Close 50%", "Close everything", "Cancel the order",
            "Cancel if not filled by the 15-minute close", "Entry missed; order cancelled", "TP2 reached",
            "Stop if a 5-minute candle closes past 4380.00", "Cancel unfilled orders", "new thing",
        ])
        let bare = HubWords.signal(try event(#"{"id":6,"kind":"management","channel":"C","text":"Close half here\nthanks","actions":[]}"#))
        XCTAssertEqual(bare.detail, "Close half here")
        let cancel = HubWords.signal(try event(#"{"id":7,"kind":"cancel","channel":"C"}"#))
        XCTAssertEqual(cancel.head, "C cancelled a signal")
        XCTAssertEqual(cancel.detail, "Cancel unfilled orders")
    }

    func testAccountsInPlainWords() throws {
        let list = try HubFixture.decode(HubAccountsEnvelope.self, "accounts").accounts
        XCTAssertEqual(HubWords.accountKind(list[0]), "Vantage \u{00B7} demo")
        XCTAssertEqual(HubWords.accountKind(list[1]), "Vantage \u{00B7} real money")
    }

    func testAdminScreensFollowCapabilities() throws {
        let customer = HubPermissions(try HubFixture.decode(HubCapabilities.self, "capabilities_customer").capabilities)
        XCTAssertFalse(customer.hasAdmin)
        let staff = HubPermissions(try HubFixture.decode(HubCapabilities.self, "capabilities_staff").capabilities)
        XCTAssertEqual(staff.sections, [.members, .users, .accounts, .channels, .profiles])
        XCTAssertTrue(staff.grantsChannels)
        XCTAssertFalse(staff.changesRoles)
        let roles = try HubFixture.decode(HubRolesEnvelope.self, "admin_roles_staff").roles
        XCTAssertEqual(staff.assignable(roles), [], "no users.promote, no role changes")
        let owner = HubPermissions(try HubFixture.decode(HubCapabilities.self, "capabilities_owner").capabilities)
        XCTAssertEqual(owner.sections, [.members, .users, .roles, .accounts, .channels, .profiles, .branding, .telegram, .audit])
        XCTAssertEqual(owner.assignable(roles).map(\.key), ["staff", "customer"])
        XCTAssertEqual(HubAdminSection.visible(["audit.view"]), [.audit])
        XCTAssertEqual(HubAdminSection.visible(["tenants.manage"]), [.brands, .partners])
        XCTAssertEqual(Set(HubAdminSection.allCases.map(\.title)).count, HubAdminSection.allCases.count)
        XCTAssertEqual(Set(HubAdminSection.allCases.map(\.group)), Set(HubAdminSection.groups))
    }
}
