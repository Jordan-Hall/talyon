import XCTest
@testable import DeskKit

final class PendingEntryPlanTests: XCTestCase {
    private func plan(_ kind: String, entry: Double, limit: Double = 0, stop: Double, expiry: Int64 = 0) throws -> PendingEntryPlan {
        try PendingEntryPlan(symbol: "XAUUSD", orderType: kind, volume: 0.1, entry: entry, stopLimit: limit,
                             stopLoss: stop, takeProfit: 0, expiry: expiry,
                             spec: CoreSpec(symbol: "XAUUSD", point: 0.01, tickSize: 0.01, tickValue: 1),
                             bid: 2000, ask: 2001, now: 100)
    }
    func testAllSixKindsPreserveBrokerCommandAndReceiptOnRestart() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("pending.json")
        let scope = BrokerReceiptScope(brand: "tmt", accountMode: "real", hub: nil, tenant: nil, member: nil)
        for (kind, entry, limit, stop) in [("buy_limit", 1999.0, 0.0, 1998.0), ("sell_limit", 2002, 0, 2003),
                                         ("buy_stop", 2002, 0, 2001), ("sell_stop", 1999, 0, 2000),
                                         ("buy_stop_limit", 2002, 1999, 1998), ("sell_stop_limit", 1999, 2002, 2003)] {
            let reviewed = try plan(kind, entry: entry, limit: limit, stop: stop, expiry: 200)
            let command = try reviewed.command()
            let id = UUID().uuidString
            let request = try DeskClient.mutationBody(command, id: "rn:\(id)", riskCash: reviewed.riskCash)
            let receipt = PendingEntryOrder(id: id, login: 42, server: "Broker", request: request, scope: scope)
            try PendingEntryOrderStore(file: file).remember(receipt)
            let restored = try XCTUnwrap(PendingEntryOrderStore(file: file).pending(login: 42, server: "Broker", scope: scope).first { $0.id == id })
            XCTAssertEqual(restored.request, request)
            XCTAssertEqual(try restored.metadata()["orderType"] as? String, kind)
            XCTAssertEqual(try restored.metadata()["stopLimit"] as? Double, limit)
            XCTAssertEqual(try restored.metadata()["expiry"] as? Double, 200)
            XCTAssertEqual(reviewed.fill, limit == 0 ? entry : limit)
            if kind.hasSuffix("stop_limit") { XCTAssertEqual(reviewed.riskCash, 40, accuracy: 0.000001) }
        }
    }
    func testNoStopIsAllowedAndStatesNoRisk() throws {
        let reviewed = try plan("buy_stop", entry: 2002, stop: 0)
        XCTAssertEqual(reviewed.riskCash, 0)
        XCTAssertEqual(reviewed.stopLoss, 0)
    }
    func testInvalidTriggerLimitAndExpiryCannotProduceReview() {
        XCTAssertThrowsError(try plan("buy_limit", entry: 2002, stop: 1998))
        XCTAssertThrowsError(try plan("sell_stop", entry: 2002, stop: 2003))
        XCTAssertThrowsError(try plan("buy_stop_limit", entry: 2002, limit: 2003, stop: 1998))
        XCTAssertThrowsError(try plan("buy_stop", entry: 2002, limit: 1999, stop: 1998))
        XCTAssertThrowsError(try plan("buy_stop_limit", entry: 2002, limit: 1999, stop: 0))
        XCTAssertThrowsError(try plan("buy_stop", entry: 2002, stop: 1998, expiry: 100))
        XCTAssertThrowsError(try PendingEntryPlan(symbol: "XAUUSD", orderType: "buy_stop_limit", volume: 0.1,
            entry: 2002, stopLimit: 1999, stopLoss: 1998, takeProfit: 2001, expiry: 0,
            spec: CoreSpec(), bid: 2000, ask: 2001, now: 100))
    }
}
