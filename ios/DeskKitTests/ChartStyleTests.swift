import XCTest
@testable import DeskKit

final class ChartStyleTests: XCTestCase {
    private func bar(_ i: Int, _ o: Double, _ h: Double, _ l: Double, _ c: Double, _ v: Double = 10) -> CoreBar {
        CoreBar(time: Int64(i) * 60, open: o, high: h, low: l, close: c, volume: v)
    }

    func testHeikinAshiAverages() {
        let out = ChartStyle.heikinAshi([bar(0, 10, 14, 8, 12), bar(1, 12, 16, 10, 14)])
        XCTAssertEqual(out[0].open, 11, accuracy: 1e-9)
        XCTAssertEqual(out[0].close, 11, accuracy: 1e-9)
        XCTAssertEqual(out[1].open, 11, accuracy: 1e-9)
        XCTAssertEqual(out[1].close, 13, accuracy: 1e-9)
        XCTAssertEqual(out[1].low, 10, accuracy: 1e-9)
    }

    func testRenkoLaysOneBrickForEachStep() {
        let out = ChartStyle.renko([bar(0, 10, 10, 10, 10), bar(1, 10, 13, 10, 13), bar(2, 13, 13, 11, 11)], brick: 1)
        XCTAssertEqual(out.map(\.close), [11, 12, 13, 12, 11])
        XCTAssertEqual(out.map(\.time), [60, 60, 60, 120, 120])
    }

    func testRangeBarsCloseOnceTheyAreLongEnough() {
        let out = ChartStyle.rangeBars([bar(0, 10, 11, 10, 11), bar(1, 11, 12.5, 11, 12), bar(2, 12, 12.4, 12, 12.2)], span: 2)
        XCTAssertEqual(out.count, 2)
        XCTAssertEqual(out[0].high, 12.5)
        XCTAssertEqual(out[0].close, 12)
        XCTAssertEqual(out[1].open, 12)
        XCTAssertEqual(out[1].close, 12.2)
        XCTAssertEqual(out[0].volume, 20)
    }

    func testPriceAndPlaceAgreeOnEveryScale() {
        for mode in ScaleMode.allCases {
            var v = ChartViewport(plot: CGSize(width: 300, height: 400))
            v.mode = mode
            let scale = 50.0...200.0
            for p in [50.0, 80, 125, 200] { XCTAssertEqual(v.price(atY: v.y(p, scale), scale), p, accuracy: 1e-6, "\(mode)") }
            XCTAssertEqual(v.y(200, scale), mode == .inverted ? 400 : 0, accuracy: 1e-9)
        }
    }

    func testALineDraggedDownFollowsTheFingerUpsideDownToo() {
        var v = ChartViewport(plot: CGSize(width: 300, height: 100))
        XCTAssertEqual(v.price(150, movedBy: 10, 100...200), 140, accuracy: 1e-9)
        v.mode = .inverted
        XCTAssertEqual(v.price(150, movedBy: 10, 100...200), 160, accuracy: 1e-9)
        v.mode = .log
        let p = v.price(150, movedBy: 10, 100...200)
        XCTAssertEqual(v.y(p, 100...200), v.y(150, 100...200) + 10, accuracy: 1e-9)
    }

    func testLogScaleMovesAndStretchesWithoutGoingBelowZero() {
        var v = ChartViewport(plot: CGSize(width: 300, height: 100), range: 1...100)
        v.mode = .log
        let moved = v.panned(dx: 0, dy: 50, count: 10).range
        XCTAssertEqual(moved?.lowerBound ?? 0, 10, accuracy: 1e-6)
        XCTAssertEqual(moved?.upperBound ?? 0, 1000, accuracy: 1e-6)
        XCTAssertGreaterThan(v.stretchedPrice(dy: 100, from: 1...100).range?.lowerBound ?? -1, 0)
    }

    func testAxisWords() {
        XCTAssertEqual(ScaleMode.percent.words(110, base: 100, digits: 2), "+10.00%")
        XCTAssertEqual(ScaleMode.indexed100.words(55, base: 50, digits: 2), "110.00")
        XCTAssertEqual(ScaleMode.log.words(55, base: 50, digits: 1), "55.0")
    }

    func testTimeAtPrice() throws {
        let t = try XCTUnwrap(TimeAtPrice.of([bar(0, 1, 3, 1, 2), bar(1, 2, 4, 2, 3), bar(2, 2, 3, 2, 2)], step: 1))
        XCTAssertEqual(t.levels.map(\.count), [1, 3, 3, 1])
        XCTAssertEqual(t.most, 2)
        XCTAssertEqual(t.levels[1].letters, "ABC")
        XCTAssertEqual(t.firstHigh, 4)
        XCTAssertLessThanOrEqual(t.low, t.most)
        XCTAssertGreaterThanOrEqual(t.high, t.most)
        XCTAssertNil(TimeAtPrice.of([]))
    }

    func testLadderMarksTheBidAndAsk() {
        let rows = LadderRow.rows(bid: 100.1, ask: 100.9, step: 1, each: 2)
        XCTAssertEqual(rows.map(\.price), [103, 102, 101, 100, 99])
        XCTAssertEqual(rows.first { $0.bid }?.price, 100)
        XCTAssertEqual(rows.first { $0.ask }?.price, 101)
        XCTAssertTrue(LadderRow.rows(bid: 0, ask: 1, step: 1).isEmpty)
    }

    func testCompareStartsLevelAtTheLeftEdge() {
        let mine = (0..<4).map { bar($0, 100, 100, 100, 100 + Double($0)) }, other = [bar(1, 10, 10, 10, 10), bar(3, 10, 11, 10, 11)]
        let line = CompareLine.of(mine, other, from: 0)
        XCTAssertTrue(line.values[0].isNaN)
        XCTAssertEqual(line.values[1], 101, accuracy: 1e-9)
        XCTAssertEqual(line.values[3], 111.1, accuracy: 1e-9)
        XCTAssertEqual(line.percents[3], 10, accuracy: 1e-9)
    }

    func testTheViewStaysWhenTheBarsAreGroupedAgain() {
        let old = (0..<100).map { bar($0, 1, 1, 1, 1) }, new = (0..<50).map { bar($0 * 2, 1, 1, 1, 1) }
        var v = ChartViewport(plot: CGSize(width: 100, height: 100), right: 104)
        XCTAssertEqual(v.following(from: old, to: new).right, 54)
        v.right = 40
        XCTAssertEqual(v.following(from: old, to: new).right, 20)
        // Older candles in front, as when scrolling back.
        XCTAssertEqual(v.following(from: Array(old[20...]), to: old).right, 60)
    }
}
