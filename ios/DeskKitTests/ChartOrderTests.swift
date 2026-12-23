import XCTest
@testable import DeskKit

/// The same cases as Android's ChartOrderTest.
final class ChartOrderTests: XCTestCase {
    private let bid = 4000.0, ask = 4000.4
    private let account = AccountKey.mt5(login: 1, server: "Demo")
    private var spec: CoreSpec {
        var s = CoreSpec(symbol: "XAUUSD", digits: 2, point: 0.01, tickSize: 0.01, tickValue: 1)
        s.volumeMin = 0.01; s.volumeStep = 0.01; s.volumeMax = 50
        return s
    }
    private func draft(_ buy: Bool, _ price: Double) -> OrderDraft {
        ChartOrder.new(symbol: "XAUUSD", buy: buy, price: price, bid: bid, ask: ask, lots: 0.1, digits: 2, account: account)
    }
    private func problem(_ d: OrderDraft, _ rule: String? = nil) -> String? {
        ChartOrder.problem(d, bid: bid, ask: ask, spec: spec, stopRule: rule)
    }
    private func with(_ d: OrderDraft, _ change: (inout OrderDraft) -> Void) -> OrderDraft { var x = d; change(&x); return x }

    func testSideAndPriceDecideTheKind() {
        XCTAssertEqual(ChartOrder.words(draft(true, 3990)), "Buy limit")
        XCTAssertEqual(ChartOrder.words(draft(true, 4010)), "Buy stop")
        XCTAssertEqual(ChartOrder.words(draft(false, 4010)), "Sell limit")
        XCTAssertEqual(ChartOrder.words(draft(false, 3990)), "Sell stop")
        XCTAssertEqual(draft(true, 4000.2).kind, "limit")
        XCTAssertEqual(draft(false, 4000.2).kind, "limit")
        XCTAssertEqual(draft(true, ask).kind, "stop")
        XCTAssertEqual(draft(false, bid).kind, "stop")
    }

    func testNoStopOrTargetIsAddedOrAskedFor() {
        let d = draft(true, 3990)
        XCTAssertEqual(d.sl, 0); XCTAssertEqual(d.tp, 0)
        XCTAssertNil(problem(d))
        XCTAssertEqual(problem(d, "Always use a stop."), "Add a stop. Your rule: Always use a stop.")
        XCTAssertNil(problem(with(d) { $0.sl = 3980 }, "Always use a stop."))
    }

    func testLinesStartOnTheirSidesAndMoveWithTheEntry() {
        let stopped = ChartOrder.addLine(draft(false, 4010), .stop, range: 100, digits: 2)
        let d = ChartOrder.addLine(stopped, .target, range: 100, digits: 2)
        XCTAssertEqual(d.sl, 4020, accuracy: 1e-9); XCTAssertEqual(d.tp, 3990, accuracy: 1e-9)
        let m = ChartOrder.move(d, .entry, to: 4005, bid: bid, ask: ask, digits: 2)
        XCTAssertEqual(m.sl, 4015, accuracy: 1e-9); XCTAssertEqual(m.tp, 3985, accuracy: 1e-9)
        XCTAssertEqual(ChartOrder.move(d, .entry, to: 3995, bid: bid, ask: ask, digits: 2).kind, "stop")
        XCTAssertEqual(ChartOrder.move(draft(true, 3990), .entry, to: 3980, bid: bid, ask: ask, digits: 2).sl, 0)
    }

    func testAPassedEntryStopsTheOrder() {
        let d = draft(true, 3990)
        XCTAssertTrue(ChartOrder.problem(d, bid: 3980, ask: 3980.4, spec: spec, stopRule: nil)?.contains("passed your entry") == true)
        XCTAssertEqual(ChartOrder.problem(d, bid: 0, ask: 0, spec: spec, stopRule: nil), "Waiting for a live price.")
    }

    func testWhatIsWrongIsSaidInWords() {
        let d = draft(true, 3990)
        XCTAssertEqual(problem(with(d) { $0.entry = .nan }), "Enter the price.")
        XCTAssertEqual(problem(with(d) { $0.sl = .nan }), "Enter the stop, or remove it.")
        XCTAssertEqual(problem(with(d) { $0.tp = .nan }), "Enter the target, or remove it.")
        XCTAssertEqual(problem(with(d) { $0.sl = 3995 }), "The stop must be below the entry.")
        XCTAssertEqual(problem(with(d) { $0.tp = 3985 }), "The target must be above the entry.")
        for lots in [0, .nan, 0.015, 51] as [Double] {
            XCTAssertTrue(problem(with(d) { $0.lots = lots })?.hasPrefix("Size must be 0.01 to 50 lots") == true, "\(lots)")
        }
    }

    func testSizeMoneyAndRoute() throws {
        XCTAssertEqual(ChartOrder.brokerLots(0, spec), 0.01, accuracy: 1e-12)
        XCTAssertEqual(ChartOrder.brokerLots(0.123, spec), 0.12, accuracy: 1e-12)
        XCTAssertEqual(ChartOrder.brokerLots(900, spec), 50, accuracy: 1e-12)
        let d = with(draft(true, 3990)) { $0.sl = 3980; $0.tp = 4010 }
        XCTAssertEqual(try XCTUnwrap(ChartOrder.money(d, .stop, spec)), -100, accuracy: 1e-6)
        XCTAssertEqual(try XCTUnwrap(ChartOrder.money(d, .target, spec)), 200, accuracy: 1e-6)
        XCTAssertNil(ChartOrder.money(draft(true, 3990), .stop, spec))
        let command = try RawJSON.object(ChartOrder.command(d))
        XCTAssertEqual(command["kind"] as? String, "buy_limit")
        XCTAssertEqual(try OrderCommand.path(body: OrderCommand.body(ChartOrder.command(d), id: "a")), "/mutate")
        XCTAssertEqual(try OrderCommand.path(body: OrderCommand.body(ChartOrder.command(draft(true, 3990)), id: "a")), "/one-click")
        let stopLimit = try OrderCommand.pending(symbol: "XAUUSD", kind: "buy_stop_limit", volume: 0.1, price: 1990, sl: 0, tp: 0, stopLimit: 1989)
        XCTAssertEqual(try OrderCommand.path(body: OrderCommand.body(stopLimit, id: "a")), "/mutate")
    }
}
