import XCTest
@testable import DeskKit

final class NewsReleaseTests: XCTestCase {
    private func identified(currency: String, actual: String, id: String, time: Int64 = 1780000000) throws -> NewsRelease {
        let data = try JSONSerialization.data(withJSONObject: ["title": "CPI", "currency": currency, "importance": "high",
            "actual": actual, "forecast": "3.0", "release_id": id, "scheduled_ts": time] as [String: Any])
        return try JSONDecoder().decode(NewsRelease.self, from: data)
    }
    func testStableServerIdentitySeparatesCurrenciesAndDoesNotRepeatRevisedActuals() throws {
        let id = "news-" + String(repeating: "a", count: 64)
        let usd = try identified(currency: "USD", actual: "3.2", id: id)
        let euro = try identified(currency: "EUR", actual: "3.2", id: "news-" + String(repeating: "b", count: 64))
        let revised = try identified(currency: "USD", actual: "3.3", id: id)
        func identifier(_ release: NewsRelease, day: Int64) -> String {
            release.identifier(brand: "tmt", login: 42, server: "Broker", mode: "real", day: day)
        }
        XCTAssertEqual(usd.scheduledTs, euro.scheduledTs)
        XCTAssertNotEqual(identifier(usd, day: 100), identifier(euro, day: 100))
        XCTAssertEqual(identifier(usd, day: 100), identifier(revised, day: 101))
        XCTAssertEqual(revised.notification(minimum: "high")?.body, "Actual 3.3 vs forecast 3.0")
    }
    func testMalformedOrPartialMetadataCannotFallBackToLegacyDeduplication() throws {
        let base: [String: Any] = ["title": "CPI", "currency": "USD", "importance": "high", "actual": "3.2"]
        let cases: [[String: Any]] = [
            ["release_id": "news-" + String(repeating: "a", count: 64)],
            ["scheduled_ts": 1780000000],
            ["release_id": NSNull(), "scheduled_ts": 1780000000],
            ["release_id": "news-bad", "scheduled_ts": 1780000000],
            ["release_id": "news-" + String(repeating: "a", count: 64) + "\n", "scheduled_ts": 1780000000],
            ["release_id": "news-" + String(repeating: "a", count: 64), "scheduled_ts": 0]
        ]
        for metadata in cases {
            let value = base.merging(metadata) { _, new in new }
            XCTAssertThrowsError(try JSONDecoder().decode(NewsRelease.self, from: JSONSerialization.data(withJSONObject: value)))
        }
    }
    private func release(importance: String = "high", actual: String = "3.2") throws -> NewsRelease {
        let data = try JSONSerialization.data(withJSONObject: ["title": "CPI", "currency": "USD", "importance": importance,
            "actual": actual, "forecast": "3.0", "previous": "2.9"] as [String: Any])
        return try JSONDecoder().decode(NewsRelease.self, from: data)
    }
    func testOnlyPublishedFiguresMatchingImportanceProduceAlerts() throws {
        let value = try release()
        XCTAssertEqual(value.notification(minimum: "high")?.title, "USD · CPI")
        XCTAssertEqual(value.notification(minimum: "high")?.body, "Actual 3.2 vs forecast 3.0")
        XCTAssertNil(try release(importance: "low").notification(minimum: "high"))
        XCTAssertNotNil(try release(importance: "medium").notification(minimum: "low"))
        XCTAssertNil(try release(actual: "pending").notification(minimum: "low"))
        XCTAssertNil(try release(actual: "nan").notification(minimum: "low"))
    }
    func testDeduplicationIdentityIncludesAccountModeBrandAndReleaseDay() throws {
        let value = try release()
        let first = value.identifier(brand: "tmt", login: 42, server: "Broker", mode: "real", day: 100)
        XCTAssertEqual(first, value.identifier(brand: "tmt", login: 42, server: "Broker", mode: "real", day: 100))
        XCTAssertNotEqual(first, value.identifier(brand: "tmt", login: 43, server: "Broker", mode: "real", day: 100))
        XCTAssertNotEqual(first, value.identifier(brand: "tmt", login: 42, server: "Broker", mode: "demo", day: 100))
        XCTAssertNotEqual(first, value.identifier(brand: "other", login: 42, server: "Broker", mode: "real", day: 100))
        XCTAssertNotEqual(first, value.identifier(brand: "tmt", login: 42, server: "Broker", mode: "real", day: 101))
        XCTAssertFalse(first.contains("Broker"))
    }
}
