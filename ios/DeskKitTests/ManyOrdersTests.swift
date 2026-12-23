import XCTest
@testable import DeskKit

final class ManyOrdersTests: XCTestCase {
    private let spec = CoreSpec(symbol: "XAUUSD")
    private func draft(sl: Double = 0, tp: Double = 0, lots: Double = 0.1, kind: String = "limit") -> OrderDraft {
        OrderDraft(symbol: "XAUUSD", buy: true, kind: kind, entry: 100, lots: lots, sl: sl, tp: tp, account: .mt5(login: 1, server: "S"))
    }

    func testHalves() {
        XCTAssertEqual(ManyOrders.halves(0.05, spec).map { [$0.0, $0.1].sorted() }?.map { ($0 * 100).rounded() }, [2, 3])
        XCTAssertNil(ManyOrders.halves(0.01, spec))
    }

    func testTheOtherOrderCopiesOnlyWhatIsThere() {
        let plain = ManyOrders.opposite(draft(), at: 95, bid: 101, ask: 101.2, digits: 2)
        XCTAssertFalse(plain.buy)
        XCTAssertEqual(plain.kind, "stop")
        XCTAssertEqual(plain.sl, 0)
        XCTAssertEqual(plain.tp, 0)
        let full = ManyOrders.opposite(draft(sl: 98, tp: 106), at: 95, bid: 101, ask: 101.2, digits: 2)
        XCTAssertEqual(full.sl, 97)
        XCTAssertEqual(full.tp, 89)
    }

    func testZone() throws {
        let d = draft(sl: 95)
        let body = try RawJSON.object(try ManyOrders.zoneBody(d, second: 98, risk: 50))
        XCTAssertEqual(body["side"] as? String, "buy")
        XCTAssertEqual(RawJSON.list(body["entries"]).compactMap(RawJSON.number), [100, 98])
        let legs = try ManyOrders.zone(Data(#"{"legs":[{"entry":100,"volume":0.05,"risk_cash":25},{"entry":98,"volume":0.08,"risk_cash":24}]}"#.utf8), d, bid: 101, ask: 101.2)
        XCTAssertEqual(legs.map(\.lots), [0.05, 0.08])
        XCTAssertEqual(legs.map(\.sl), [95, 95])
        XCTAssertThrowsError(try ManyOrders.zone(Data(#"{"legs":[]}"#.utf8), d, bid: 101, ask: 101.2))
    }

    func testProblems() {
        XCTAssertNotNil(ManyOrders.problem(.zone, draft(), second: 98, spec: spec))
        XCTAssertNil(ManyOrders.problem(.zone, draft(sl: 95), second: 98, spec: spec))
        XCTAssertNotNil(ManyOrders.problem(.zone, draft(sl: 95), second: 94, spec: spec))
        XCTAssertNil(ManyOrders.problem(.pair, draft(), second: 95, spec: spec))
        XCTAssertNotNil(ManyOrders.problem(.pair, draft(kind: "market"), second: 95, spec: spec))
        XCTAssertNil(ManyOrders.problem(.targets, draft(tp: 105), second: 110, spec: spec))
        XCTAssertNotNil(ManyOrders.problem(.targets, draft(), second: 110, spec: spec))
        XCTAssertNotNil(ManyOrders.problem(.pair, draft(), second: nil, spec: spec))
    }

    func testLinkedOrders() throws {
        let list = try LinkedOrders.list(Data(#"{"groups":[{"id":"oco-1","symbol":"XAUUSD","leg_a_ticket":5,"leg_b_ticket":6,"completed":true},{"id":"x"}]}"#.utf8))
        XCTAssertEqual(list, [LinkedOrders(id: "oco-1", symbol: "XAUUSD", first: 5, second: 6, completed: true)])
    }
}
