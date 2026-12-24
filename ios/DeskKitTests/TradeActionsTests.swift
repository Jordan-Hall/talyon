import XCTest
@testable import DeskKit

/// The trade-action request must be exactly what gd-core's MobileTradeRequest
/// accepts: every struct there refuses unknown fields.
final class TradeActionRequestTests: XCTestCase {
    private func goldPosition() throws -> (CoreState, ManagedTrade) {
        let s = try Fixture.decode(CoreState.self, "state")
        let p = try XCTUnwrap(s.positions.first { $0.symbol == "XAUUSD" })
        return (s, ManagedTrade(position: p))
    }

    private func object(_ r: TradeActionRequest) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: r.json()) as? [String: Any])
    }

    func testTheBodyHasExactlyTheEnginesKeysAtEveryLevel() throws {
        let (state, trade) = try goldPosition()
        let request = TradeActionRequest(account: MobileAccount(state), trade: trade, operation: .close)
        let body = try object(request)
        XCTAssertEqual(Set(body.keys), ["mutation_id", "account", "ticket", "expected", "operation"])
        XCTAssertEqual(Set(try XCTUnwrap(body["account"] as? [String: Any]).keys), ["login", "server", "currency"])
        XCTAssertEqual(Set(try XCTUnwrap(body["expected"] as? [String: Any]).keys),
                       ["symbol", "direction", "volume", "entry", "sl", "tp", "stop_limit", "expiry"])
        XCTAssertEqual(try XCTUnwrap(body["operation"] as? [String: Any]).keys.sorted(), ["action"])
    }

    func testEachOperationSendsOnlyItsOwnFields() throws {
        let (state, trade) = try goldPosition()
        func op(_ o: TradeOperation) throws -> [String: Any] {
            let body = try object(TradeActionRequest(account: MobileAccount(state), trade: trade, operation: o))
            return try XCTUnwrap(body["operation"] as? [String: Any])
        }
        let edit = try op(.edit(sl: 2640, tp: 2670, entry: nil))
        XCTAssertEqual(Set(edit.keys), ["action", "sl", "tp"], "a filled position never sends an entry")
        XCTAssertEqual(edit["action"] as? String, "edit")
        XCTAssertEqual(Set(try op(.edit(sl: 0, tp: 2670, entry: 2655)).keys), ["action", "sl", "tp", "entry"])
        XCTAssertEqual(Set(try op(.breakeven(price: 2650.5)).keys), ["action", "price"])
        XCTAssertEqual(Set(try op(.partial(volume: 0.05)).keys), ["action", "volume"])
        XCTAssertEqual(try op(.cancel)["action"] as? String, "cancel")
        XCTAssertEqual(try op(.partial(volume: 0.05))["action"] as? String, "partial")
    }

    func testTheReviewedValuesAreTheRawStateValues() throws {
        let (state, trade) = try goldPosition()
        let request = TradeActionRequest(account: MobileAccount(state), trade: trade, operation: .close)
        let text = String(decoding: try request.json(), as: UTF8.self)
        XCTAssertTrue(text.contains("\"ticket\":\(trade.ticket)"), "the ticket is an integer: \(text)")
        XCTAssertTrue(text.contains("\"expiry\":0"), text)
        let expected = try XCTUnwrap(try object(request)["expected"] as? [String: Any])
        XCTAssertEqual(expected["entry"] as? Double, 2650.5)
        XCTAssertEqual(expected["direction"] as? String, "buy")
        let account = try XCTUnwrap(try object(request)["account"] as? [String: Any])
        XCTAssertEqual((account["login"] as? NSNumber)?.int64Value, 51_234_567)
        XCTAssertEqual(account["currency"] as? String, "GBP")
    }

    func testTheMutationIdIsMobileAndAUuid() {
        let id = TradeActionRequest.newMutationId()
        XCTAssertTrue(id.hasPrefix("mobile:"))
        XCTAssertNotNil(UUID(uuidString: String(id.dropFirst(7))))
        XCTAssertEqual(id, id.lowercased())
        XCTAssertNotEqual(id, TradeActionRequest.newMutationId())
    }

    func testTradesAreFoundAgainByTicketAndVersion() throws {
        let (state, trade) = try goldPosition()
        XCTAssertEqual(state.findTrade(ticket: trade.ticket, pending: false), trade)
        XCTAssertNil(state.findTrade(ticket: trade.ticket, pending: true))
        var moved = state
        moved.positions[0].sl += 1
        XCTAssertNotEqual(moved.findTrade(ticket: moved.positions[0].ticket, pending: false)?.version,
                          state.findTrade(ticket: state.positions[0].ticket, pending: false)?.version)
    }

    func testRefusalsAreSaidPlainly() {
        let changed = DeskError.parse(status: 422, body: Data(#"{"error":"review_required","detail":"invalid: trade_changed_refresh_and_review"}"#.utf8))
        XCTAssertEqual(TradeWords.problem(changed), "The trade changed at the broker. Review the new values and try again.")
        XCTAssertFalse(TradeWords.outcomeUnknown(changed))
        let unknown = DeskError.parse(status: 409, body: Data(#"{"error":"uncertain","detail":"broker did not answer"}"#.utf8))
        XCTAssertTrue(TradeWords.outcomeUnknown(unknown))
        XCTAssertTrue(TradeWords.outcomeUnknown(DeskError.parse(status: 503, body: Data())))
        XCTAssertEqual(TradeWords.problem(DeskError.parse(status: 404, body: Data())), "This account needs an update before trades can be changed here. Nothing was sent.")
    }

    func testAnUnfinishedCloseEverythingIsSaidInFull() {
        // The reason for one trade must not stand in for the whole list.
        let detail = "Not everything was closed. Still to check: trade #7 (position_already_closed); waiting order #9; trading could not be turned off. Close these in MT5 now, or arm the account and try again."
        let e = DeskError(status: 409, error: "close_incomplete", detail: detail)
        XCTAssertTrue(e.isCloseIncomplete)
        XCTAssertEqual(TradeWords.problem(e), detail)
        XCTAssertEqual(e.errorDescription, detail)
        XCTAssertFalse(TradeWords.problem(DeskError(status: 409, error: "close_incomplete", detail: "")).isEmpty)
    }
}

/// The Android TradeMathTest cases, and breakeven on the tick grid.
final class TradeMathTests: XCTestCase {
    private let limits = TradeLimits(tick: 0.01, minimum: 0.01, step: 0.01, maximum: 100)

    func testAPartialMustLeaveTheMinimum() {
        XCTAssertNil(TradeMath.fraction(0.01, 50, limits))
        XCTAssertThrowsError(try TradeMath.split(0.01, 0.01, limits))
        XCTAssertEqual(try XCTUnwrap(TradeMath.fraction(0.03, 50, limits)).close, 0.01, accuracy: 1e-9)
        var fine = limits
        fine.minimum = 0.001
        fine.step = 0.001
        XCTAssertEqual(try XCTUnwrap(TradeMath.fraction(0.007, 50, fine)).close, 0.003, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(TradeMath.fraction(0.04, 50, limits)).remaining, 0.02, "no binary noise")
        XCTAssertThrowsError(try TradeMath.split(0.035, 0.01, limits))
    }

    func testTypedPricesAreStrict() {
        for v in ["", "broken", "NaN", "1e5", "2,000.25", ".5", "-1"] {
            XCTAssertThrowsError(try TradeMath.price(v, tick: 0.01), v)
        }
        XCTAssertEqual(try TradeMath.price("2350,25", tick: 0.01), 2350.25)
        XCTAssertThrowsError(try TradeMath.price("2000.1", tick: 0.25))
        XCTAssertEqual(TradeMath.format(0.003), "0.003")
    }

    func testBreakevenIsRefusedWhenItWouldNotImproveTheStop() {
        XCTAssertFalse(TradeMath.breakeven(buy: true, entry: 2000, currentStop: 2001, bid: 2005, ask: 2005.2, limits: limits).available)
        XCTAssertFalse(TradeMath.breakeven(buy: false, entry: 2000, currentStop: 1999, bid: 1994.8, ask: 1995, limits: limits).available)
        XCTAssertFalse(TradeMath.breakeven(buy: false, entry: 2000, currentStop: 2010, bid: 1999, ask: 2000.2, limits: limits).available)
    }

    func testBreakevenSitsOnTheEntryTickInBothDirections() {
        let buy = TradeMath.breakeven(buy: true, entry: 2354.10, currentStop: 2348.10, bid: 2360, ask: 2360.3, limits: limits)
        XCTAssertTrue(buy.available)
        XCTAssertEqual(buy.price, 2354.10)
        // 2354.10 / 0.01 is a hair under a whole number; a sell must not round it down a tick.
        let sell = TradeMath.breakeven(buy: false, entry: 2354.10, currentStop: 2360.10, bid: 2349.7, ask: 2350, limits: limits)
        XCTAssertTrue(sell.available)
        XCTAssertEqual(sell.price, 2354.10)
    }

    func testFreshnessRejectsSignedClockOverflow() {
        XCTAssertFalse(TradeMath.fresh(nowMs: Int64.min, quoteTimeMs: Int64.max, maximumAgeMs: 60_000))
        XCTAssertFalse(TradeMath.fresh(nowMs: Int64.min, quoteTimeMs: 1, maximumAgeMs: 60_000))
        XCTAssertFalse(TradeMath.fresh(nowMs: 1, quoteTimeMs: Int64.max, maximumAgeMs: 60_000))
        XCTAssertTrue(TradeMath.fresh(nowMs: Int64.max, quoteTimeMs: Int64.max, maximumAgeMs: 60_000))
    }

    func testFreshness() {
        XCTAssertFalse(TradeMath.fresh(nowMs: 100_000, quoteTimeMs: 10_000, maximumAgeMs: 60_000))
        XCTAssertFalse(TradeMath.fresh(nowMs: 100_000, quoteTimeMs: 110_000, maximumAgeMs: 60_000))
        XCTAssertTrue(TradeMath.fresh(nowMs: 100_000, quoteTimeMs: 90_000, maximumAgeMs: 60_000))
    }
}

/// The Android TradeViewTest cases, and the desk line.
final class TradeLevelsTests: XCTestCase {
    private let gold = CoreSpec(symbol: "XAUUSD", digits: 2, point: 0.01, tickSize: 0.01, tickValue: 0.74)

    func testPipsArePositiveInTheTradesFavour() {
        XCTAssertEqual(try XCTUnwrap(TradeLevels.pips(buy: true, from: 2350, to: 2354, pip: 0.1)), 40, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(TradeLevels.pips(buy: false, from: 2350, to: 2354, pip: 0.1)), -40, accuracy: 1e-9)
        XCTAssertNil(TradeLevels.pips(buy: true, from: 2350, to: 0, pip: 0.1))
    }

    func testCashAtTheStopIsALossForABuyBelowEntry() {
        // 6.00 of gold at 0.74 per 0.01 tick for 0.04 lots.
        XCTAssertEqual(try XCTUnwrap(TradeLevels.cashAt(buy: true, entry: 2354.10, level: 2348.10, volume: 0.04, spec: gold)), -17.76, accuracy: 1e-6)
        XCTAssertEqual(try XCTUnwrap(TradeLevels.cashAt(buy: false, entry: 2354.10, level: 2348.10, volume: 0.04, spec: gold)), 17.76, accuracy: 1e-6)
    }

    func testTheNextTargetIsTheFirstPriceHasNotReached() {
        let targets = [2358.0, 2366.0, 2375.0]
        XCTAssertEqual(TradeLevels.nextTarget(buy: true, current: 2362.4, targets: targets), TradeLevels.Target(n: 2, price: 2366))
        XCTAssertEqual(TradeLevels.nextTarget(buy: true, current: 2356, targets: targets), TradeLevels.Target(n: 1, price: 2358))
        XCTAssertNil(TradeLevels.nextTarget(buy: true, current: 2380, targets: targets))
        XCTAssertEqual(TradeLevels.nextTarget(buy: false, current: 2362.7, targets: [2365, 2360]), TradeLevels.Target(n: 2, price: 2360))
        XCTAssertEqual(TradeLevels.pipText(41), "+41.0 pips")
        XCTAssertEqual(TradeLevels.pipText(nil), "—")
    }

    func testTheDeskLineSaysWhereATradeCameFromAndWhatHappensNext() throws {
        var p = CorePosition(ticket: 7, symbol: "XAUUSD", side: "buy", volume: 0.04, priceOpen: 2354.10, sl: 2348.10, tp: 2375)
        let plan = [TakeProfitStep(target: 1, closePct: 50, stopAfter: "breakeven"),
                    TakeProfitStep(target: 2, closePct: 30, stopAfter: "previous_target")]
        let rules = SignalChannel(id: -1000, name: "TT signals", mode: "auto", takeProfitPlan: plan, exit: ChannelExit(brokerTarget: 3))
        let desk = DeskPlan(channel: "TT signals", targets: [2358, 2366, 2375], riskFree: true, rules: rules)
        let lines = deskLines(ManagedTrade(position: p), plan: desk, current: 2362.4, pip: 0.1, digits: 2)
        XCTAssertEqual(lines, [
            "From TT signals · 50% at TP1, 30% at TP2, rest runs to TP3; stop to breakeven after TP1, stop to TP1 after TP2",
            "Next target TP2 2366.00 (+36.0 pips): close 30%, stop to TP1",
            "The stop is at breakeven. A jump in price or fees can still cost a little.",
        ])
        p.comment = "mobile:5d1c"
        XCTAssertEqual(deskLines(ManagedTrade(position: p), plan: nil, current: 2362.4, pip: 0.1, digits: 2),
                       ["Your trade. Breakeven and trailing follow Trade management."])
        p.comment = "EA_Grid v2"
        XCTAssertEqual(deskLines(ManagedTrade(position: p), plan: nil, current: 0, pip: 0.1, digits: 2).last,
                       "Opened as \u{201C}EA_Grid v2\u{201D}")
    }

    func testBasketsMapTheirTicketsToTheirChannelsPlan() throws {
        let s = try Fixture.decode(SignalsState.self, "signals")
        let plans = deskPlans(s)
        XCTAssertEqual(plans[900_001]?.channel, "Omegas Pulses")
        XCTAssertEqual(plans[900_001]?.targets, [2660])
        XCTAssertEqual(plans[900_001]?.rules?.name, "Omegas Pulses")
        XCTAssertNil(plans[1])
    }
}
