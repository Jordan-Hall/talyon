import XCTest
@testable import DeskKit

final class ChartHeaderTests: XCTestCase {
    func testTheRowKeepsEverythingOnAnIPhoneAndMovesTheRest() {
        let all: [ChartHeaderIcon] = [.studies, .draw, .order]
        XCTAssertEqual(ChartHeaderPlan(width: 375, menu: true, wanted: all).shown, all)
        let small = ChartHeaderPlan(width: 320, menu: true, wanted: all)
        XCTAssertEqual(small.shown, [.order])
        XCTAssertEqual(small.moved, [.studies, .draw])
        XCTAssertEqual(ChartHeaderPlan(width: 0, menu: true, wanted: all).moved, [])
    }

    func testTheAccountIsNeverAColourAlone() {
        XCTAssertEqual(AccountCaption.short(name: "Demo", any: true, paper: false, connected: true, armed: true), "\u{25CF} Demo")
        XCTAssertEqual(AccountCaption.short(name: "Demo", any: true, paper: false, connected: true, armed: false), "\u{25CB} Demo")
        XCTAssertEqual(AccountCaption.short(name: "Demo", any: true, paper: false, connected: false, armed: true), "\u{25C6} Not connected")
        XCTAssertEqual(AccountCaption.short(name: "", any: false, paper: false, connected: false, armed: false), "\u{25CB} Add one")
    }

    func testCandleClock() {
        XCTAssertEqual(CandleClock.left(open: 1000, seconds: 300, nowMs: 1_060_000), 240)
        XCTAssertEqual(CandleClock.left(open: 1000, seconds: 300, nowMs: 9_000_000), 0)
        XCTAssertNil(CandleClock.left(open: 0, seconds: 300, nowMs: 1))
        XCTAssertEqual(CandleClock.words(249), "4:09")
        XCTAssertEqual(CandleClock.words(3849), "1:04:09")
        XCTAssertEqual(CandleClock.words(183_600), "2d 3h")
    }

    func testFavouritesKeepAnotherAppsTimeframes() {
        let list = ["M15", "S30", "H1"], offered = ["M15", "H1", "H4"]
        XCTAssertEqual(FavouriteFrames.shown(list, offered: offered), ["M15", "H1"])
        XCTAssertEqual(FavouriteFrames.moved(list, "H1", by: -1, offered: offered), ["H1", "S30", "M15"])
        XCTAssertEqual(FavouriteFrames.moved(list, "M15", by: -1, offered: offered), list)
        XCTAssertEqual(FavouriteFrames.toggled(list, "H4"), list + ["H4"])
        XCTAssertEqual(LiveChart().frames, FavouriteFrames.usual)
    }

    func testReplaySteps() {
        XCTAssertEqual(ReviewStep.parts(entry: 10, exit: 20, total: 40), [.before, .entry, .exit, .after])
        XCTAssertEqual(ReviewStep.parts(entry: 0, exit: nil, total: 40), [.entry])
        for step in ReviewStep.allCases { XCTAssertEqual(ReviewStep.at(step.shown(entry: 10, exit: 20, total: 40), entry: 10, exit: 20), step) }
        XCTAssertEqual(ReviewStep.words(12, entry: 10, exit: 20), "1 candle into the trade")
        XCTAssertEqual(ReviewStep.words(21, entry: 10, exit: 20), "Closed")
        XCTAssertEqual(HeldWords.between(100, 100 + 6 * 3600 + 180), "6h 3m")
        XCTAssertEqual(HeldWords.between(0, 100), "")
        XCTAssertEqual(PriceDigits.of(1.08345), 5)
        XCTAssertEqual(PriceDigits.of(2650), 2)
    }
}

final class QuickOrderTests: XCTestCase {
    private let spec = CoreSpec(symbol: "XAUUSD", referencePrice: 2650)

    func testNothingIsAddedUntilItIsTurnedOn() {
        XCTAssertEqual(QuickOrder().plan(buy: true, entry: 2650, lots: 0.1, equity: 1000, spec: spec), .order(.init(lots: 0.1, sl: 0, tp: 0)))
        XCTAssertEqual(QuickOrder().caption(oneClick: false), "lots")
        var q = QuickOrder()
        q.protect = true
        XCTAssertNotNil(q.problem)
    }

    func testTheStopAndTargetAreOnTheRightSide() {
        var q = QuickOrder()
        q.protect = true; q.inPips = false; q.stop = 5; q.target = 10
        XCTAssertEqual(q.plan(buy: true, entry: 2650, lots: 0.1, equity: 0, spec: spec), .order(.init(lots: 0.1, sl: 2645, tp: 2660)))
        XCTAssertEqual(q.plan(buy: false, entry: 2650, lots: 0.1, equity: 0, spec: spec), .order(.init(lots: 0.1, sl: 2655, tp: 2640)))
        XCTAssertEqual(q.caption(oneClick: true), "1-click SL+TP")
        q.inPips = true
        guard case let .order(plan) = q.plan(buy: true, entry: 2650, lots: 0.1, equity: 0, spec: spec) else { return XCTFail("no order") }
        XCTAssertEqual(plan.sl, 2650 - 5 * spec.pipSize, accuracy: 0.001)
    }

    func testSizingByRiskRoundsDownAndNeedsAStop() throws {
        XCTAssertEqual(try RiskSize.lots(budget: 55.9, entry: 100, stop: 99, spec: spec).get(), 0.55, accuracy: 1e-9)
        XCTAssertThrowsError(try RiskSize.lots(budget: 0.5, entry: 100, stop: 99, spec: spec).get())
        XCTAssertThrowsError(try RiskSize.lots(budget: 50, entry: 100, stop: 0, spec: spec).get())
        var q = QuickOrder()
        q.size = .cash; q.cash = 50
        XCTAssertNotNil(q.problem)
    }

    func testAPresetNeverAddsAStop() throws {
        let list = try TradePreset.list(Data(#"{"presets":[{"id":"a","name":"Half","size_mode":{"mode":"fixed_lots","value":0.5},"default_rr":2},{"name":"no id"}]}"#.utf8))
        XCTAssertEqual(list.count, 1)
        let d = OrderDraft(symbol: "XAUUSD", buy: true, kind: "limit", entry: 100, lots: 0.1, sl: 0, tp: 0, account: .mt5(login: 1, server: "S"))
        let plain = try list[0].applied(to: d, equity: 1000, balance: 1000, spec: spec).get()
        XCTAssertEqual([plain.lots, plain.sl, plain.tp], [0.5, 0, 0])
        var stopped = d
        stopped.sl = 98
        XCTAssertEqual(try list[0].applied(to: stopped, equity: 1000, balance: 1000, spec: spec).get().tp, 104)
    }

    func testAFlipThatOnlyClosedIsNeverSaidAsDone() throws {
        let half = try FlipWords.read(Data(#"{"ok":false,"result":{"error":"No money"}}"#.utf8), buy: false)
        XCTAssertFalse(half.done)
        XCTAssertTrue(half.words.contains("was closed") && half.words.contains("No money"))
        XCTAssertEqual(try FlipWords.read(Data(#"{"ok":true,"plan":{}}"#.utf8), buy: false).words, "Reversed to \u{25BC} Sell.")
    }
}
