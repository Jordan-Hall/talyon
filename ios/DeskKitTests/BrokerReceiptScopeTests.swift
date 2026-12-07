import XCTest
@testable import DeskKit

final class BrokerReceiptScopeTests: XCTestCase {
    func testHubIdentityIsComparedWithoutPersistingAddressCredentials() {
        let source = SignalSource(kind: "hub", hubId: "https://member:private-password@hub.test/path?key=private-token", tenantId: "tmt", memberId: 7)
        let captured = BrokerReceiptScope.capture(brand: "tmt", accountMode: "real", source: source)
        XCTAssertEqual(captured.hub?.count, 64)
        XCTAssertFalse(captured.hub?.contains("private") ?? true)
        XCTAssertEqual(captured, BrokerReceiptScope.capture(brand: "tmt", accountMode: "real", source: source))
        XCTAssertNotEqual(captured, BrokerReceiptScope.capture(brand: "tmt", accountMode: "demo", source: source))
        XCTAssertNotEqual(captured, BrokerReceiptScope.capture(brand: "tmt", accountMode: "real", source: nil))
        let other = SignalSource(kind: "hub", hubId: "https://other.test", tenantId: "tmt", memberId: 7)
        XCTAssertNotEqual(captured, BrokerReceiptScope.capture(brand: "tmt", accountMode: "real", source: other))
    }
}
