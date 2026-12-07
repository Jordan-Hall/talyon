import Foundation
import XCTest
@testable import DeskKit

final class ProfileImportReviewsTests: XCTestCase {
    private func profile() throws -> NativeProfileImport {
        try NativeProfileImport.parse(Data(#"{"server":"Broker Live","broker":"Broker","address":"broker.test:443","client_build":6182,"server_build":6000,"environment":"private-environment"}"#.utf8))
    }
    private func token(_ metadata: Data) throws -> String {
        let value = try XCTUnwrap(JSONSerialization.jsonObject(with: metadata) as? [String: Any])
        return try XCTUnwrap(value["token"] as? String)
    }

    func testMetadataOmitsTemplateAndReviewCanBeConsumedOnlyOnce() throws {
        let reviews = NativeProfileImportReviews()
        let session = NSObject()
        let metadata = try reviews.review(profile(), member: 7, tenant: "tmt", session: session, elapsedMs: 1000)
        let value = try XCTUnwrap(JSONSerialization.jsonObject(with: metadata) as? [String: Any])
        XCTAssertEqual(Set(value.keys), Set(["token", "server", "broker", "tenant", "expires_in_ms"]))
        XCTAssertFalse(String(decoding: metadata, as: UTF8.self).contains("private-environment"))
        XCTAssertFalse(String(decoding: metadata, as: UTF8.self).contains("broker.test"))
        let id = try token(metadata)
        let selected = try reviews.consume(id, member: 7, tenant: "tmt", session: session, elapsedMs: 1001)
        XCTAssertEqual(selected.server, "Broker Live")
        XCTAssertThrowsError(try reviews.consume(id, member: 7, tenant: "tmt", session: session, elapsedMs: 1002))
    }

    func testChangedMemberBrandSessionAndExpiryInvalidateReview() throws {
        let session = NSObject()
        for scenario in 0...4 {
            let reviews = NativeProfileImportReviews()
            let id = try token(reviews.review(profile(), member: 7, tenant: "tmt", session: session, elapsedMs: 1000))
            let now: Int64 = scenario == 3 ? 301000 : scenario == 4 ? 999 : 1001
            XCTAssertThrowsError(try reviews.consume(id, member: scenario == 0 ? 8 : 7,
                tenant: scenario == 1 ? "talyon" : "tmt", session: scenario == 2 ? NSObject() : session, elapsedMs: now))
            XCTAssertThrowsError(try reviews.consume(id, member: 7, tenant: "tmt", session: session, elapsedMs: 1001))
        }
    }

    func testNewSelectionAndCancellationInvalidateOldReview() throws {
        let reviews = NativeProfileImportReviews()
        let session = NSObject()
        let old = try token(reviews.review(profile(), member: 7, tenant: "tmt", session: session, elapsedMs: 1000))
        let current = try token(reviews.review(profile(), member: 7, tenant: "tmt", session: session, elapsedMs: 1001))
        XCTAssertNotEqual(old, current)
        XCTAssertThrowsError(try reviews.consume(old, member: 7, tenant: "tmt", session: session, elapsedMs: 1002))
        reviews.clear()
        XCTAssertThrowsError(try reviews.consume(current, member: 7, tenant: "tmt", session: session, elapsedMs: 1002))
    }
}
