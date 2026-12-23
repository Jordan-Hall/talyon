import XCTest
@testable import DeskKit

final class TradeReviewTests: XCTestCase {
    private func deal(_ ticket: Int64, _ entry: String, _ volume: Double, _ price: Double, _ time: Int64, profit: Double = 0, comment: String = "") -> CoreDeal {
        CoreDeal(ticket: ticket, positionId: 1, symbol: "XAUUSD", side: entry == "in" ? "buy" : "sell", entry: entry, volume: volume, price: price, profit: profit, time: time, comment: comment)
    }
    private func bar(_ time: Int64, _ low: Double, _ high: Double, _ close: Double) -> CoreBar { CoreBar(time: time, open: close, high: high, low: low, close: close, volume: 1) }

    func testATradeFromItsDeals() throws {
        let r = try XCTUnwrap(TradeReview.from([deal(3, "out", 0.5, 2020, 300, profit: 10, comment: "[tp 2020]"), deal(1, "in", 1, 2000, 100), deal(2, "out", 0.5, 1990, 200, profit: -5, comment: "[sl 1990.5]")]))
        XCTAssertEqual(r.marks.map(\.kind), [.entry, .partial, .exit])
        XCTAssertEqual(r.exit, 2005)
        XCTAssertEqual(r.stop, 1990.5)
        XCTAssertEqual(r.targets, [2020])
        XCTAssertEqual(r.net, 5)
        XCTAssertNil(TradeReview.from([]))
    }

    func testAStopIsNeverGuessed() throws {
        let r = try XCTUnwrap(TradeReview.from([deal(1, "in", 1, 2000, 100), deal(2, "out", 1, 1990, 200, comment: "closed by hand")]))
        XCTAssertNil(r.stop)
        XCTAssertTrue(r.targets.isEmpty)
        XCTAssertNil(TradeReview.stamped("[slow 12]"))
    }

    func testTheWindowFitsTheTrade() {
        XCTAssertEqual(ReviewWindow.usual(0, 3600), "M1")
        XCTAssertEqual(ReviewWindow.usual(0, 86_400), "M15")
        let w = ReviewWindow("M5", open: 100_000, close: 103_000)
        XCTAssertEqual(w.seconds, 300)
        XCTAssertEqual(w.before, 103_000 / 300 * 300 + 31 * 300)
        XCTAssertEqual(w.replayFrom, 100_000 / 300 * 300 - 40 * 300)
        XCTAssertFalse(w.cut)
        XCTAssertTrue(ReviewWindow("M1", open: 0, close: 60 * 5000).cut)
    }

    func testFindingACandle() {
        let bars = [bar(60, 1, 2, 1.5), bar(120, 1, 2, 1.5), bar(300, 1, 2, 1.5)]
        XCTAssertEqual(ReviewWindow.candle(bars, 130, 60), 1)
        XCTAssertEqual(ReviewWindow.candle(bars, 200, 60), 1, "in a gap, the one before")
        XCTAssertNil(ReviewWindow.candle(bars, 59, 60))
        XCTAssertNil(ReviewWindow.candle(bars, 360, 60))
        XCTAssertEqual(ReviewWindow.tidy([bars[1], bars[0], bars[1], CoreBar(time: 5, open: 0, high: 1, low: 1, close: 1)]).map(\.time), [60, 120])
    }

    func testReplay() {
        let bars = (1...5).map { bar(Int64($0) * 60, 1, 2, 1.5) }
        var r = ReviewReplay(bars, from: 180)
        XCTAssertTrue(r.finished)
        r.toggle()
        XCTAssertEqual(r.shown, 2)
        XCTAssertTrue(r.playing)
        for _ in 0..<9 { r.tick() }
        XCTAssertEqual(r.shown, 5)
        XCTAssertFalse(r.playing)
        r.go(-4)
        XCTAssertEqual(r.shown, 1)
        var none = ReviewReplay([], from: 0)
        none.toggle()
        XCTAssertFalse(none.playing)
    }

    func testTheLessonNeverSaysNotSetForNoMove() throws {
        let bars = [bar(60, 2000, 2001, 2000), bar(120, 2000, 2003, 2003)]
        let trade = try XCTUnwrap(TradeReview.from([deal(1, "in", 1, 2000, 60), deal(2, "out", 1, 2003, 120, profit: 3)]))
        let lesson = try XCTUnwrap(ReviewLesson.work(bars, trade, entry: 0, exit: 1))
        XCTAssertEqual(lesson.kept, 100, accuracy: 1e-9)
        XCTAssertEqual(lesson.against, 0)
        XCTAssertFalse(lesson.words.contains("Not set"))
        XCTAssertNil(ReviewLesson.work(bars, trade, entry: nil, exit: 1))
    }

    /// The same candles as Android's ReplayLearningTest.
    func testTakenOutThenItRanAndAMissedSetUp() throws {
        let base: Int64 = 1_700_000_000
        var bars = (0..<20).map { CoreBar(time: base + Int64($0) * 300, open: 100, high: 101, low: 99, close: 100, volume: 10) }
        bars.append(CoreBar(time: base + 6000, open: 100, high: 100.5, low: 99, close: 99.2, volume: 12))
        bars.append(CoreBar(time: base + 6300, open: 99.2, high: 99.5, low: 97.2, close: 97.5, volume: 20))
        for i in 22..<35 {
            let px = 98 + Double(i - 21) * 1.4
            bars.append(CoreBar(time: base + Int64(i) * 300, open: px - 0.5, high: px + 1, low: px - 0.8, close: px, volume: 15))
        }
        let trade = try XCTUnwrap(TradeReview.from([deal(1, "in", 1, 100, bars[20].time), deal(2, "out", 1, 97.5, bars[21].time, profit: -50)]))
        let events = [StructureEvent(kind: "bos", direction: "bullish", index: 22, knownAt: 24, price: 102, bottom: 100),
                      StructureEvent(kind: "choch", direction: "bearish", index: 19, knownAt: 21, price: 100, bottom: 100),
                      StructureEvent(kind: "swing_high", direction: "bearish", index: 23, knownAt: 25, price: 103, bottom: 103),
                      StructureEvent(kind: "bos", direction: "bullish", index: 30, knownAt: 34, price: 110, bottom: 110)]
        let lesson = try XCTUnwrap(ReviewLesson.work(bars, trade, entry: 20, exit: 21, events: events))
        XCTAssertEqual(lesson.words, "You were taken out at a loss, then price went 17.200 your way. A wider stop, or waiting for the sweep first, could have kept you in.")
        XCTAssertGreaterThan(lesson.carriedOn, 10)
        XCTAssertEqual(lesson.missed.map(\.index), [24], "not one inside the trade, a swing, or one with too little after it")
        XCTAssertEqual(lesson.missed.first?.label, "\u{25B2} Buy Break of structure")
        XCTAssertEqual(lesson.missed.first?.ran ?? 0, 15, accuracy: 1e-6)
    }

    func testDistanceDecimals() {
        XCTAssertEqual([1.08, 150.2, 2650, 85_000].map(ReviewLesson.distanceDecimals), [5, 3, 2, 2])
    }

    func testTheEngineIsAskedForTheTradeOnItsCandles() throws {
        let bars = [bar(60, 1, 2, 1.5), bar(120, 1, 2, 1.5)]
        let asked = try RawJSON.object(Data(try ReviewStructure.request(bars, buy: true, entryIndex: 0, exitIndex: 1, entry: 1.5, digits: 12).utf8))
        XCTAssertEqual(RawJSON.list(asked["bars"]).count, 2)
        let trade = RawJSON.dict(asked["trade"])
        XCTAssertEqual(RawJSON.bool(trade["buy"]), true)
        XCTAssertEqual(RawJSON.number(trade["exit_index"]), 1)
        XCTAssertEqual(RawJSON.number(trade["digits"]), 8)
        let open = try RawJSON.object(Data(try ReviewStructure.request(bars, buy: false, entryIndex: 0, exitIndex: nil, entry: 1.5, digits: 2).utf8))
        XCTAssertNil(RawJSON.dict(open["trade"])["exit_index"])
    }

    func testReadingTheEnginesMarks() throws {
        let text = #"{"ok":true,"events":[{"kind":"order_block","direction":"bearish","index":1,"time":60,"known_at":3,"known_time":180,"price":2,"bottom":1.5}],"focus":[{"kind":"support","direction":"bullish","index":0,"known_at":2,"until":5,"price":1,"setup":true,"label":"Support","caption":"Support at 1"},{"kind":"bos","direction":"bullish","index":1,"known_at":4,"until":null,"price":2,"setup":false,"label":"BOS \u25b2","caption":"BOS"}]}"#
        let s = try ReviewStructure.read(text)
        XCTAssertEqual(s.events.first?.label, "OB \u{25BC}")
        XCTAssertTrue(s.known(3).isEmpty)
        XCTAssertEqual(s.known(4).count, 1)
        XCTAssertTrue(s.marks(2).isEmpty, "never before it is known")
        XCTAssertEqual(s.marks(3).map(\.taken), [false])
        XCTAssertEqual(s.marks(6).map(\.taken), [true, false])
        XCTAssertEqual(s.marks(9).map(\.focus.kind), ["bos"], "a broken one fades, then goes")
        XCTAssertEqual(s.arrived(from: 4, to: 5)?.kind, "bos")
        XCTAssertNil(s.arrived(from: 3, to: 5), "a jump announces nothing")
        XCTAssertThrowsError(try ReviewStructure.read(#"{"ok":false,"error":"invalid_trade"}"#))
    }

    func testAtMostFiveMarks() {
        let level = { (kind: String, at: Int) in ReviewFocus(kind: kind, direction: "bullish", index: at, knownAt: at, until: nil, price: 1, label: kind, caption: kind) }
        let s = ReviewStructure(events: [], focus: [level("support", 0), level("bos", 1), level("liquidity", 2), level("resistance", 3), level("choch", 4), level("sweep", 5)])
        XCTAssertEqual(s.marks(6).map(\.focus.kind), ["support", "liquidity", "resistance", "choch", "sweep"])
    }

    func testLines() {
        let bars = [bar(60, 1, 3, 2), bar(120, 3, 5, 4), bar(86_400, 9, 11, 10)]
        let ema = ReviewLines.ema(bars, 2)
        XCTAssertTrue(ema[0].isNaN)
        XCTAssertEqual(ema[1], 3)
        let vwap = ReviewLines.vwap(bars)
        XCTAssertEqual(vwap[1], 3, accuracy: 1e-9)
        XCTAssertEqual(vwap[2], 10, accuracy: 1e-9, "a new day starts again")
    }
}
