import XCTest
@testable import DeskKit

final class DrawingTests: XCTestCase {
    private let bars = (0..<20).map { i -> CoreBar in
        let n = Double(i)
        return CoreBar(time: 1000 + Int64(i) * 60, open: 100 + n, high: 102 + n, low: 99 + n, close: 101 + n, volume: 10)
    }
    /// Ten points for a candle, ten for 1 in price: 190 is the top, 90 the bottom.
    private var space: DrawingSpace {
        DrawingSpace(view: ChartViewport(plot: CGSize(width: 400, height: 1000), barWidth: 10, right: 40), scale: 90...190, bars: bars, seconds: 60)
    }
    private func at(_ i: Int, _ price: Double) -> DrawingPoint { DrawingPoint(time: 1000 + Int64(i) * 60, price: price) }
    private func x(_ i: Int) -> CGFloat { CGFloat(i) * 10 + 5 }
    private func y(_ price: Double) -> CGFloat { CGFloat(190 - price) * 10 }
    private func press(_ d: ChartMarking, _ i: Int, _ price: Double) -> Bool { d.isHit(CGPoint(x: x(i), y: y(price)), space) }

    func testVwapStartsAtTheChosenCandle() {
        let line = ChartMarking.vwap(bars, from: 1000 + 5 * 60)
        XCTAssertEqual(line.count, 15)
        XCTAssertEqual(line[0].index, 5)
        XCTAssertEqual(line[0].value, (107.0 + 104 + 106) / 3, accuracy: 1e-9)
    }

    func testProfileIsTheSameWhicheverWayItWasDrawn() throws {
        let p = try XCTUnwrap(ChartMarking.profile(bars, 1240, 1000))
        XCTAssertEqual(p.low, 99)
        XCTAssertEqual(p.high, 106)
        XCTAssertEqual(p.volumes.reduce(0, +), 50, accuracy: 1e-6)
        XCTAssertEqual(p, ChartMarking.profile(bars, 1000, 1240))
        XCTAssertNil(ChartMarking.profile(bars, 1, 2))
    }

    func testExtensionGoesOnFromTheThirdPoint() {
        let d = ChartMarking(tool: .fib_ext, points: [at(0, 100), at(2, 110), at(4, 105)])
        XCTAssertEqual(d.extensions.first { $0.ratio == 1 }?.price, 115)
    }

    func testFindsTheDrawingUnderAPressAndNothingBesideIt() {
        let ray = ChartMarking(tool: .hray, points: [at(5, 140)])
        XCTAssertTrue(press(ray, 10, 140))
        XCTAssertFalse(press(ray, 2, 140))
        XCTAssertFalse(press(ray, 10, 142))
        let line = ChartMarking(tool: .trend_line, points: [at(0, 100), at(10, 110)])
        XCTAssertTrue(press(line, 5, 105))
        XCTAssertFalse(press(line, 15, 115))
        let on = ChartMarking(tool: .ray, points: [at(0, 100), at(10, 110)])
        XCTAssertTrue(press(on, 15, 115))
        let zone = ChartMarking(tool: .rect, points: [at(2, 100), at(8, 110)])
        XCTAssertTrue(press(zone, 5, 105))
        XCTAssertEqual(ChartMarking.hit([line, zone], CGPoint(x: x(5), y: y(105)), space)?.id, zone.id)
    }

    func testEveryToolCanBeDrawnAndPressed() {
        for tool in DrawingTool.allCases {
            let points = Array([at(2, 120), at(10, 110), at(8, 140)].prefix(min(tool.points, 3)))
            let d = ChartMarking(tool: tool, points: points)
            let art = d.art(space, digits: 2)
            XCTAssertFalse(art.lines.isEmpty && art.fills.isEmpty && art.words.isEmpty && art.ovals.isEmpty, tool.rawValue)
            XCTAssertFalse(tool.ask(0).isEmpty)
        }
    }

    func testMovesByWholeCandlesAndPrice() {
        let d = ChartMarking(tool: .trend_line, points: [at(0, 100), at(5, 110)]).moved(byBars: 3, dy: -50, space)
        XCTAssertEqual(d.points.map(\.time), [1180, 1480])
        XCTAssertEqual(d.points[0].price, 105, accuracy: 1e-9)
        // Past the last candle the times go on counting.
        XCTAssertEqual(ChartMarking(tool: .hray, points: [at(19, 100)]).moved(byBars: 2, dy: 0, space).points[0].time, 1000 + 21 * 60)
    }

    func testMagnet() {
        let p = CGPoint(x: x(5), y: y(107) + 12)
        XCTAssertEqual(space.point(p).price, 105.8, accuracy: 1e-9)
        XCTAssertEqual(space.point(p, magnet: .weak).price, 106)
        let far = CGPoint(x: x(5), y: y(150))
        XCTAssertEqual(space.point(far, magnet: .weak).price, 150, accuracy: 1e-9)
        XCTAssertEqual(space.point(far, magnet: .strong).price, 107)
    }

    func testWhatAnotherAppKeepsInADrawingStays() throws {
        let raw: [String: Any] = ["id": "a", "tool": "hline", "color": "#ffffff", "points": [["time": 1000, "price": 5.5]], "alert": true, "source": "manual", "width": 2]
        var d = try XCTUnwrap(ChartMarking.parse(raw))
        d.color = "#e5484d"
        XCTAssertEqual(d.json["alert"] as? Bool, true)
        XCTAssertEqual(d.json["source"] as? String, "manual")
        XCTAssertEqual(d.json["color"] as? String, "#e5484d")
        XCTAssertNil(ChartMarking.parse(["id": "a", "tool": "hline", "color": "#fff", "points": [["time": "x"]]] as [String: Any]))
    }

    func testAMarketIsTheSameWhateverTheBrokerAdds() {
        XCTAssertEqual(ChartMarking.market("XAUUSD+"), "XAUUSD")
        XCTAssertEqual(ChartMarking.market("XAUUSDm"), "XAUUSD")
        XCTAssertEqual(ChartMarking.market("US30.cash"), "US30")
        XCTAssertEqual(ChartMarking.market("de"), "DE")
    }

    func testRulerWords() {
        let r = Ruler(from: at(0, 100), to: at(3, 101.5), bars: bars, seconds: 60)
        XCTAssertEqual(r.distance(digits: 2, pip: 0.1), "+1.50, +1.50%, 15.0 pips")
        XCTAssertEqual(r.span, "3 candles, 3m")
        XCTAssertEqual(Ruler.time(90_000), "1d 1h")
    }
}
