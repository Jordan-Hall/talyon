import XCTest
@testable import DeskKit

final class HubReviewScopeTests: XCTestCase {
    private let session = "cf4a98db-e3b6-4b58-96d6-e4694235750b"
    private let hub = String(repeating: "a", count: 64)
    func testExactReviewedScopeRoundTripsAndDetectsEveryChangedIdentity() throws {
        let scope = try HubReviewScope(tenant: "tmt", memberId: "9223372036854775806", hub: hub, session: session)
        XCTAssertEqual(try HubReviewScope.parse(String(decoding: scope.json(), as: UTF8.self)), scope)
        XCTAssertNotEqual(scope, try HubReviewScope(tenant: "other", memberId: scope.memberId, hub: hub, session: session))
        XCTAssertNotEqual(scope, try HubReviewScope(tenant: "tmt", memberId: "8", hub: hub, session: session))
        XCTAssertNotEqual(scope, try HubReviewScope(tenant: "tmt", memberId: scope.memberId, hub: String(repeating: "b", count: 64), session: session))
        XCTAssertNotEqual(scope, try HubReviewScope(tenant: "tmt", memberId: scope.memberId, hub: hub, session: UUID().uuidString))
    }
    func testMissingMalformedAndOversizedReviewScopesAreRefused() throws {
        XCTAssertThrowsError(try HubReviewScope.parse("{}"))
        XCTAssertThrowsError(try HubReviewScope.parse(String(repeating: "x", count: 2049)))
        for member in ["0", "-1", "01", "9223372036854775808"] {
            XCTAssertThrowsError(try HubReviewScope(tenant: "tmt", memberId: member, hub: hub, session: session))
        }
        XCTAssertThrowsError(try HubReviewScope(tenant: "", memberId: "7", hub: hub, session: session))
        XCTAssertThrowsError(try HubReviewScope(tenant: "tmt", memberId: "7", hub: "https://private@hub.test", session: session))
        XCTAssertThrowsError(try HubReviewScope(tenant: "tmt", memberId: "7", hub: hub, session: "old-session"))
    }
    func testFreshServerIdentityAndCapabilityAreRequiredBeforeAWrite() throws {
        let source = SignalSource(kind: "hub", hubId: "https://hub.test", tenantId: "tmt", memberId: 7)
        let current = try HubReviewScope.verified(tenant: "tmt", serverMemberId: "7", source: source, session: session, brand: "tmt")
        XCTAssertThrowsError(try HubReviewScope.verified(tenant: "tmt", serverMemberId: "8", source: source, session: session, brand: "tmt"))
        XCTAssertThrowsError(try HubReviewScope.verified(tenant: "other", serverMemberId: "7", source: source, session: session, brand: "tmt"))
        XCTAssertNoThrow(try current.require(current, capabilities: ["channels.grant"], capability: "channels.grant"))
        XCTAssertThrowsError(try current.require(current, capabilities: [], capability: "channels.grant"))
        let changedSession = try HubReviewScope.verified(tenant: "tmt", serverMemberId: "7", source: source, session: UUID().uuidString, brand: "tmt")
        XCTAssertThrowsError(try changedSession.require(current, capabilities: ["channels.grant"], capability: "channels.grant"))
    }
}
