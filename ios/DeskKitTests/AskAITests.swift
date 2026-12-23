import XCTest
@testable import DeskKit

final class AskAITests: XCTestCase {
    private func answer(_ json: String) -> String { "Here it is.\n```order\n\(json)\n```\nCheck it." }

    func testAnOrderIsReadAndTakenOutOfTheText() throws {
        let text = answer(#"{"market":"XAUUSD","side":"buy","price":2650.5}"#)
        let r = try XCTUnwrap(AiOrder.read(text, asked: ["buy gold at 2650.5"]))
        XCTAssertEqual(r.words, "\u{25B2} Buy XAUUSD at 2650.5, no stop, no target")
        XCTAssertFalse(AiOrder.shown(text).contains("order"))
        XCTAssertEqual(AiOrder.shown("Just words"), "Just words")
        XCTAssertNil(AiOrder.read("Just words", asked: []))
    }

    func testAStopNobodyAskedForIsLeftOut() throws {
        let text = answer(#"{"market":"XAUUSD","side":"sell","stop":2700,"target":2500,"lots":1}"#)
        let none = try XCTUnwrap(AiOrder.read(text, asked: ["sell gold now"]))
        XCTAssertNil(none.stop); XCTAssertNil(none.target); XCTAssertNil(none.lots)
        XCTAssertEqual(none.leftOut, ["lots 1", "stop 2700", "target 2500"])
        let some = try XCTUnwrap(AiOrder.read(text, asked: ["sell gold", "put a stop above the high"]))
        XCTAssertEqual(some.stop, 2700)
        XCTAssertNil(some.target)
        XCTAssertNil(try XCTUnwrap(AiOrder.read(text, asked: ["sell gold with no stop"])).stop)
        XCTAssertNil(try XCTUnwrap(AiOrder.read(text, asked: ["sell stop on gold"])).stop, "that is a kind of order")
        XCTAssertEqual(try XCTUnwrap(AiOrder.read(text, asked: ["sell gold, 2,700 and 2500"])).stop, 2700)
    }

    func testAnythingUnclearIsNoOrder() {
        for bad in ["not json", #"{"side":"buy"}"#, #"{"market":"XAUUSD","side":"up"}"#, #"{"market":"XAUUSD","side":"buy","price":"about 2650"}"#, #"{"market":"XAUUSD","side":"buy","price":-1}"#] {
            XCTAssertNil(AiOrder.read(answer(bad), asked: ["buy"]), bad)
        }
        XCTAssertNil(AiOrder.read("```order {\"market\":\"XAUUSD\",\"side\":\"buy\"}", asked: []), "still being written")
    }

    private var state: CoreState {
        var s = CoreState()
        s.login = 501_777; s.server = "Private-Server"; s.currency = "GBP"; s.balance = 100
        s.specs = ["XAUUSD.r": CoreSpec(symbol: "XAUUSD.r")]
        s.quotes = ["XAUUSD.r": CoreTick(symbol: "XAUUSD.r", timeMs: 1, bid: 2600, ask: 2601)]
        s.positions = [CorePosition(symbol: "XAUUSD.r", side: "buy", volume: 1, priceOpen: 2590)]
        return s
    }

    func testADraftUsesThisAccountsMarketAndAddsNothing() throws {
        let key = AccountKey.paper(id: "1")
        func draft(_ r: AiOrder.Reading) throws -> OrderDraft { try AiOrder.draft(r, state: state, account: key, lots: { _, _ in 0.03 }).get() }
        let now = try draft(AiOrder.Reading(symbol: "XAUUSD", buy: true))
        XCTAssertEqual(now, OrderDraft(symbol: "XAUUSD.r", buy: true, kind: "market", entry: 2601, lots: 0.03, account: key))
        XCTAssertEqual(try draft(AiOrder.Reading(symbol: "XAUUSD", buy: true, price: 2500)).kind, "limit")
        XCTAssertEqual(try draft(AiOrder.Reading(symbol: "XAUUSD", buy: true, price: 2700, stop: 2690)).kind, "stop")
        XCTAssertThrowsError(try draft(AiOrder.Reading(symbol: "NAS100", buy: true)))
    }

    func testTheAccountIsToldWithoutWhoseItIs() throws {
        let told = String(decoding: try JSONSerialization.data(withJSONObject: AiOrder.account(state, paper: false)), as: UTF8.self)
        XCTAssertTrue(told.contains("open_trades"))
        XCTAssertFalse(told.contains("501777"))
        XCTAssertFalse(told.contains("Private-Server"))
    }

    func testAViewHeldBackIsNotOffered() throws {
        func view(_ action: String, _ ok: Bool) throws -> AiView { try XCTUnwrap(AiView(["symbol": "GER40", "action": action, "discipline": ["allow_execution": ok, "score": 40] as JSONDoc])) }
        XCTAssertTrue(try view("BUY", true).allowed)
        XCTAssertFalse(try view("BUY", false).allowed)
        XCTAssertFalse(try view("WAIT", true).allowed)
        XCTAssertEqual(try view("SELL", true).call, "\u{25BC} Sell")
        XCTAssertNil(AiView([:]))
    }

    func testLimitsStayInRange() {
        var l = AiLimits()
        XCTAssertNil(l.set("min_rr", 2))
        XCTAssertNotNil(l.set("min_rr", 9))
        XCTAssertNotNil(l.set("max_consecutive_losses", 2.5))
        XCTAssertEqual(l["min_rr"], 2)
        XCTAssertEqual(l.body["max_consecutive_losses"] as? Int, 3)
        XCTAssertEqual(l.body.count, 7)
    }
}
