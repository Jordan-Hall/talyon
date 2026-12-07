import XCTest
@testable import DeskKit

final class SignalHistoryVisibilityTests: XCTestCase {
    private let owner = SignalSource(kind: "hub", hubId: "https://trusted", tenantId: "brand", memberId: 42)
    private func message(_ source: String) throws -> SourceMessage {
        try JSONDecoder().decode(SourceMessage.self, from: Data("{\"channel_id\":-1,\"source\":\(source)}".utf8))
    }
    func testIdentityAndResolvedEntitlementAreRequired() throws {
        let hub = try message("{\"kind\":\"hub\",\"hub_id\":\"https://trusted\",\"tenant_id\":\"brand\",\"member_id\":42}")
        XCTAssertTrue(SignalHistoryVisibility.visible(hub, hubEnabled: true, current: owner, entitled: [-1]))
        for identity in [nil, SignalSource(kind: "hub", hubId: "other", tenantId: "brand", memberId: 42),
                         SignalSource(kind: "hub", hubId: "https://trusted", tenantId: "other", memberId: 42),
                         SignalSource(kind: "hub", hubId: "https://trusted", tenantId: "brand", memberId: 99)] {
            XCTAssertFalse(SignalHistoryVisibility.visible(hub, hubEnabled: true, current: identity, entitled: [-1]))
        }
        XCTAssertFalse(SignalHistoryVisibility.visible(hub, hubEnabled: true, current: owner, entitled: []))
        XCTAssertFalse(SignalHistoryVisibility.visible(hub, hubEnabled: true, current: owner, entitled: nil))
    }
    func testPrivateAndLegacyVisibilityPolicy() throws {
        let privateMessage = try message("{\"kind\":\"private_telegram\"}")
        XCTAssertTrue(SignalHistoryVisibility.visible(privateMessage, hubEnabled: true, current: nil, entitled: nil))
        let legacy = try message("null")
        XCTAssertFalse(SignalHistoryVisibility.visible(legacy, hubEnabled: true, current: nil, entitled: nil))
        XCTAssertTrue(SignalHistoryVisibility.visible(legacy, hubEnabled: true, current: owner, entitled: nil))
        XCTAssertTrue(SignalHistoryVisibility.visible(legacy, hubEnabled: false, current: nil, entitled: nil))
    }
}
