import CoreGraphics
import XCTest
@testable import DeskKit

final class ChartTouchTests: XCTestCase {
    func testFreshCandlesJoinTheOnesScrolledBackTo() {
        func bar(_ t: Int64, _ close: Double) -> CoreBar { CoreBar(time: t, open: 1, high: 9, low: 1, close: close) }
        let old = [bar(0, 2), bar(60, 2), bar(120, 2)]
        XCTAssertEqual(ChartMath.joined(old, [bar(120, 5), bar(180, 3)], seconds: 60)?.map(\.close), [2, 2, 5, 3])
        XCTAssertEqual(ChartMath.joined(old, [], seconds: 60)?.count, 3)
        // Away too long: a hole must not be drawn as if nothing happened in it.
        XCTAssertNil(ChartMath.joined(old, [bar(600, 5)], seconds: 60))
        XCTAssertNil(ChartMath.joined([], [bar(0, 1)], seconds: 60))
    }

    private let size = CGSize(width: 390, height: 424)

    func testTheCandlesKeepAtLeastHalf() {
        let plain = ChartFrame(size: size, panes: [])
        XCTAssertEqual(plain.plot, CGSize(width: 330, height: 400))
        let one = ChartFrame(size: size, panes: ["rsi"])
        XCTAssertEqual(one.plot.height, 312, accuracy: 0.01)
        XCTAssertEqual(one.panes[0].rect.maxY, 400, accuracy: 0.01)
        XCTAssertGreaterThanOrEqual(ChartFrame(size: size, panes: ["a", "b", "c", "d"]).plot.height, 199.9)
    }

    func testAFingerHoldsOneThing() {
        let frame = ChartFrame(size: size, panes: ["rsi"])
        let trade = HeldLine(id: "position-1:stop", y: 100, tag: CGRect(x: 0, y: 90, width: 150, height: 20), drawing: false)
        let draft = HeldLine(id: "draft:entry", y: 110, tag: CGRect(x: 0, y: 100, width: 150, height: 20), drawing: true)
        let box = StudyPlace(id: "volume", rect: CGRect(x: 0, y: 250, width: 330, height: 60), handle: CGRect(x: 0, y: 250, width: 80, height: 44))
        func at(_ x: CGFloat, _ y: CGFloat, _ lines: [HeldLine] = [], _ selected: String? = nil) -> ChartTarget {
            chartTarget(at: CGPoint(x: x, y: y), frame: frame, lines: lines, places: [box], selected: selected)
        }
        XCTAssertEqual(at(200, 50), .plot)
        XCTAssertEqual(at(360, 50), .priceAxis)
        XCTAssertEqual(at(200, 415), .timeAxis)
        XCTAssertEqual(at(200, 330), .pane("rsi"))
        XCTAssertEqual(at(50, 115, [trade]), .line("position-1:stop"))
        XCTAssertEqual(at(300, 125, [trade]), .plot, "away from its name only the line itself holds it")
        XCTAssertEqual(at(300, 125, [trade, draft]), .line("draft:entry"))
        XCTAssertEqual(at(20, 260), .box(BoxGrab(id: "volume", grip: .move)))
        XCTAssertEqual(at(200, 280), .plot, "a box that is not chosen lets the candles under it move")
        XCTAssertEqual(at(165, 280, [], "volume"), .box(BoxGrab(id: "volume", grip: .move)))
    }

    func testThePanelOpensBesideTheFinger() {
        let panel = CGSize(width: 200, height: 180)
        XCTAssertEqual(panelOrigin(tap: CGPoint(x: 50, y: 200), panel: panel, chart: size).x, 74)
        XCTAssertEqual(panelOrigin(tap: CGPoint(x: 350, y: 200), panel: panel, chart: size).x, 126)
        let middle = panelOrigin(tap: CGPoint(x: 195, y: 300), panel: CGSize(width: 300, height: 100), chart: size)
        XCTAssertLessThanOrEqual(middle.y + 100, 300 - 20)
        XCTAssertGreaterThanOrEqual(panelOrigin(tap: CGPoint(x: 50, y: 5), panel: panel, chart: size).y, 8)
    }

    // MARK: moving lines of a trade

    private let open = ManagedTrade(position: CorePosition(ticket: 7, symbol: "XAUUSD", side: "buy", volume: 0.1, priceOpen: 2650, sl: 0, tp: 0))

    func testNoStopOrTargetIsAddedUnlessAskedFor() {
        let change = TradeLineChange(open)
        XCTAssertFalse(change.isChanged)
        XCTAssertEqual(change.operation, .edit(sl: 0, tp: 0, entry: nil))
        XCTAssertEqual(change.moved(.entry, to: 2600, digits: 2), change, "a filled entry cannot move")
        let stop = change.adding(.stop, now: 2660, range: 50, digits: 2)
        XCTAssertEqual(stop.sl, 2655, accuracy: 1e-9)
        XCTAssertEqual(stop.tp, 0)
        XCTAssertNil(stop.problem(bid: 2660, ask: 2660.2))
        XCTAssertEqual(change.adding(.target, now: 2660, range: 50, digits: 2).tp, 2670, accuracy: 1e-9)
        XCTAssertEqual(stop.words(digits: 2), "Stop at \(Format.price(2655, digits: 2))")
    }

    func testAWaitingOrderStaysOnItsSide() {
        let order = ManagedTrade(order: CoreOrder(ticket: 8, symbol: "XAUUSD", kind: "buy_limit", volume: 0.1, price: 2600, sl: 2590))
        let up = TradeLineChange(order).moved(.entry, to: 2700, digits: 2)
        XCTAssertNotNil(up.problem(bid: 2650, ask: 2650.2))
        let down = TradeLineChange(order).moved(.entry, to: 2595, digits: 2)
        XCTAssertNil(down.problem(bid: 2650, ask: 2650.2))
        XCTAssertEqual(down.operation, .edit(sl: 2590, tp: 0, entry: 2595))
        XCTAssertNotNil(TradeLineChange(order).moved(.stop, to: 2601, digits: 2).problem(bid: 2650, ask: 2650.2))
    }
}

final class ChartDrawingTests: XCTestCase {
    private let bars: [CoreBar] = (0..<60).map { i in
        CoreBar(time: Int64(i) * 900, open: 100 + Double(i), high: 102 + Double(i), low: 99 + Double(i), close: 101 + Double(i), volume: 10)
    }

    func testOnlyWhatIsOnAndNotHiddenIsDrawn() {
        var live = LiveChart()
        live.overlays = ["ema20", "sma20"]; live.pane = "macd"
        XCTAssertEqual(OwnStudies.drawn(live, bars).map(\.id), ["ema20", "sma20", "macd"])
        live.hidden = ["ema20", "macd"]
        XCTAssertEqual(OwnStudies.drawn(live, bars).map(\.id), ["sma20"])
        XCTAssertTrue(OwnStudies.drawn(live, []).isEmpty)
    }

    func testOlderCandlesPushAStudyAlong() {
        let study = DrawnStudy(id: "x", title: "X", overlay: false, lines: [DrawnLine("a", [1, 3])]).pushed(2)
        XCTAssertTrue(study.lines[0].values[1].isNaN)
        XCTAssertEqual(study.lines[0].values[3], 3)
        let range = study.range(0..<9)
        XCTAssertLessThan(range.lowerBound, 1); XCTAssertGreaterThan(range.upperBound, 3)
    }

    func testReadsWhatAScriptDrew() {
        let chart: [String: Any] = [
            "title": "Cross", "overlay": true,
            "plots": [["title": "Fast", "color": "#FF8000", "style": "line", "points": [[0, 100.5], [900, NSNull()], [1800, 102]] as [[Any]]] as [String: Any]],
            "shapes": [["time": 900, "price": 0, "shape": "triangleup", "location": "belowbar", "text": "Buy"] as [String: Any]],
            "hlines": [["price": 70, "title": "Top"] as [String: Any]],
            "inputs": [["name": "Length", "kind": "int", "default": 9, "value": 21] as [String: Any], ["name": "On", "kind": "bool", "default": true] as [String: Any]],
        ]
        let study = ScriptDrawing.read(chart, id: "script:a", title: "Mine", bars: Array(bars.prefix(3)))
        XCTAssertEqual(study.title, "Cross")
        XCTAssertEqual(study.lines[0].values[2], 102)
        XCTAssertTrue(study.lines[0].values[1].isNaN)
        XCTAssertEqual(study.lines[0].ink, Ink(rgb: 0xFF8000, alpha: 1))
        XCTAssertEqual(study.marks.first?.place, .below)
        XCTAssertEqual(study.marks.first?.glyph, "\u{25B2}")
        XCTAssertEqual(study.inputs.map(\.text), ["21", ""])
        XCTAssertTrue(study.inputs[1].isSwitch)
        XCTAssertFalse(study.inputs[1].isNumber)
        let failed = ScriptDrawing.read(["error": ["line": 3, "message": "unknown name"] as [String: Any]], id: "script:a", title: "Mine", bars: bars)
        XCTAssertEqual(failed.problem, "Line 3: unknown name")
    }

    func testColours() {
        XCTAssertEqual(Ink.read("rgba(255, 0, 16, 0.5)"), Ink(rgb: 0xFF0010, alpha: 0.5))
        XCTAssertEqual(Ink.read("#11223380")?.rgb, 0x112233)
        XCTAssertNil(Ink.read("red"))
    }

    func testVolumeByPriceKeepsItsTotal() {
        let rows = ChartMath.profile(bars[0..<10], 90...120, rows: 12)
        XCTAssertEqual(rows.reduce(0, +), 100, accuracy: 1e-6)
        XCTAssertEqual(rows[0], 0)
    }

    func testATimeFindsItsCandle() {
        XCTAssertEqual(ChartMath.place(1000, bars, seconds: 900), 1)
        XCTAssertEqual(ChartMath.place(61 * 900, bars, seconds: 900) ?? 0, 61, accuracy: 1e-9)
        XCTAssertNil(ChartMath.place(0, [], seconds: 900))
    }
}
