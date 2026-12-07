import XCTest
@testable import DeskKit

final class BrokerResultTests: XCTestCase {
    func testMissingNullOrMalformedOutcomeCannotBecomeARefusal() throws {
        for body in ["{}", #"{"ok":null}"#, #"{"ok":"false"}"#] {
            XCTAssertThrowsError(try JSONDecoder().decode(BrokerResult.self, from: Data(body.utf8))) { error in
                XCTAssertTrue(error is DecodingError)
            }
        }
    }
    func testExplicitDefinitiveOutcomesDecode() throws {
        XCTAssertTrue(try JSONDecoder().decode(BrokerResult.self, from: Data(#"{"ok":true,"order":9223372036854775806}"#.utf8)).ok)
        let refusal = try JSONDecoder().decode(BrokerResult.self, from: Data(#"{"ok":false,"error":"volume invalid"}"#.utf8))
        XCTAssertFalse(refusal.ok)
        XCTAssertEqual(refusal.error, "volume invalid")
    }
}
