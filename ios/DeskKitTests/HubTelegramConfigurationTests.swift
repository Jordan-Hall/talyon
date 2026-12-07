import XCTest
@testable import DeskKit

final class HubTelegramConfigurationTests: XCTestCase {
    private let groups = #"[{"chat_id":"-9223372036854775807","title":"Gold signals","invite_link":"https://t.me/+gold"}]"#

    func testCapturedRevisionIsSentAndConflictDoesNotRefreshOrRetry() async throws {
        let transport = FakeHubTransport([(409, Data(#"{"error":"configuration changed"}"#.utf8))])
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(1) }
        await auth.accept(hubTokens(1))
        let client = HubClient(baseURL: URL(string: "https://hub.example.com")!, transport: transport, auth: auth)
        do {
            _ = try await client.setTelegramJSON(tokenAction: "preserve", token: "", groups: groups, expectedVersion: "01")
            XCTFail("noncanonical revision must fail before HTTP")
        } catch { XCTAssertEqual((error as? HubError)?.status, 400) }
        XCTAssertTrue(transport.requests.isEmpty)
        do {
            _ = try await client.setTelegramJSON(tokenAction: "preserve", token: "", groups: groups, expectedVersion: "17")
            XCTFail("stale revision must be refused")
        } catch { XCTAssertEqual((error as? HubError)?.status, 409) }
        XCTAssertEqual(transport.requests.count, 1)
        XCTAssertEqual(transport.requests[0].httpMethod, "PUT")
        XCTAssertEqual(transport.requests[0].url?.query, "expected_version=17")
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(transport.requests[0].httpBody)) as? [String: Any])
        XCTAssertNil(body["bot_token"])
        XCTAssertEqual(body["token_action"] as? String, "preserve")
        let rows = try XCTUnwrap(body["groups"] as? [[String: Any]])
        XCTAssertEqual(rows[0]["chat_id"] as? String, "-9223372036854775807")
    }

    func testExactSignedGroupIdentityAndTokenNeverAppearInResponse() throws {
        let source = Data(#"{"version":"3","username":"gold_bot","groups":[{"chat_id":"-9223372036854775807","title":"Gold","invite_link":"https://t.me/+gold"}],"bot_token":"hidden"}"#.utf8)
        let result = try HubTelegramConfiguration.response(source)
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: result) as? [String: Any])
        let rows = try XCTUnwrap(body["groups"] as? [[String: Any]])
        XCTAssertEqual(rows[0]["chat_id"] as? String, "-9223372036854775807")
        XCTAssertEqual(body["version"] as? String, "3")
        XCTAssertNil(body["bot_token"])
        _ = try HubTelegramConfiguration.response(source, after: "2")
        XCTAssertThrowsError(try HubTelegramConfiguration.response(source, after: "3"))
        XCTAssertThrowsError(try HubTelegramConfiguration.response(source, after: "4"))
    }

    func testPreserveChangeAndClearHaveExplicitNonOverlappingSecretSemantics() throws {
        let preserve = try HubTelegramConfiguration.request(tokenAction: "preserve", token: "", groups: groups)
        XCTAssertNil((try JSONSerialization.jsonObject(with: preserve) as? [String: Any])?["bot_token"])
        let change = try HubTelegramConfiguration.request(tokenAction: "change", token: " 123:secret ", groups: groups)
        XCTAssertEqual((try JSONSerialization.jsonObject(with: change) as? [String: Any])?["bot_token"] as? String, "123:secret")
        _ = try HubTelegramConfiguration.request(tokenAction: "clear", token: "", groups: "[]")
        XCTAssertThrowsError(try HubTelegramConfiguration.request(tokenAction: "change", token: "", groups: groups))
        XCTAssertThrowsError(try HubTelegramConfiguration.request(tokenAction: "preserve", token: "secret", groups: groups))
        XCTAssertThrowsError(try HubTelegramConfiguration.request(tokenAction: "clear", token: "", groups: groups))
    }

    func testDuplicateNonCanonicalAndCredentialLinksAreRefused() {
        for value in [#"[{"chat_id":"-01","title":"Gold","invite_link":""}]"#,
                      #"[{"chat_id":"0","title":"Gold","invite_link":""}]"#,
                      #"[{"chat_id":"-42","title":"Gold","invite_link":"https://secret@t.me/+gold"}]"#,
                      #"[{"chat_id":"-42","title":"Gold","invite_link":"http://t.me/+gold"}]"#,
                      #"[{"chat_id":"-42","title":"Gold","invite_link":"https://t.me/+gold#hidden"}]"#,
                      #"[{"chat_id":"-42","title":"Gold","invite_link":""},{"chat_id":"-42","title":"Other","invite_link":""}]"#] {
            XCTAssertThrowsError(try HubTelegramConfiguration.request(tokenAction: "preserve", token: "", groups: value))
        }
    }
}
