import CoreGraphics
import XCTest
@testable import DeskKit

/// What only the Mac app uses: the desktop engine's studies, its brand file, and the pointer.
final class DesktopTests: XCTestCase {
    private let bars = (0..<4).map { CoreBar(time: Int64($0) * 60, open: 1, high: 3, low: 0, close: 2, volume: 5) }
    private let list = #"""
    {"studies":[
     {"key":"keltner","name":"Keltner channel","about":"Bands","group":"Bands","pane":"price","spec":{"kind":"keltner","period":20,"multiplier":1.5},"roles":["middle","upper","lower"],"levels":[],"range":null,"volume":false,"listed":true},
     {"key":"pivots","name":"Daily pivots","about":"","group":"Levels","pane":"price","spec":{"kind":"pivots","mode":"classic","weekly":false},"roles":[],"levels":[],"range":null,"volume":false,"listed":true},
     {"key":"cvd","name":"Candle delta","about":"","group":"Volume","pane":"sub","spec":{"kind":"cvd"},"roles":["main"],"levels":[],"range":null,"volume":true,"listed":false}]}
    """#

    // MARK: studies

    func testTheCatalogueKeepsTheNamesEveryAppSaves() {
        let all = EngineStudies.catalogue(list)
        XCTAssertEqual(all.map(\.key), ["keltner", "pivots", "cvd"])
        XCTAssertEqual(all[0].usual, ["period": 20, "multiplier": 1.5])
        XCTAssertEqual(all[1].usual, ["mode": .text("classic"), "weekly": .on(false)], "words and switches are kept as SettingValue")
        XCTAssertFalse(all[2].listed)
        XCTAssertFalse(all[2].overlay)
        XCTAssertTrue(EngineStudies.catalogue("not json").isEmpty)
    }

    func testARequestCarriesTheTradersOwnNumbers() {
        let study = EngineStudies.catalogue(list)[0]
        func spec(_ s: StudySettings) -> [String: Any] { RawJSON.dict(RawJSON.list(EngineStudies.request(study, s, bars: bars)["specs"]).first) }
        XCTAssertTrue(RawJSON.same(spec(StudySettings()), ["kind": "keltner", "period": 20, "multiplier": 1.5]))
        XCTAssertTrue(RawJSON.same(spec(StudySettings(["keltner": ["multiplier": 2.25]])), ["kind": "keltner", "period": 20, "multiplier": 2.25]))
        XCTAssertTrue(RawJSON.same(spec(StudySettings(["keltner": ["period": -4]])), ["kind": "keltner", "period": 20, "multiplier": 1.5]), "a number it cannot use stays usual")
    }

    private func drawn(_ json: String) throws -> DrawnStudy { try EngineStudies.read(json, EngineStudies.catalogue(list)[0], bars: bars) }

    func testATrendIsTwoLinesAndMarksAreShapes() throws {
        let trend = try drawn(#"{"studies":[{"pane":"price","roles":["trend"],"flags":[true,true,false,false],"lines":[{"name":"T","values":[1,2,3,null]}]}],"failed":[]}"#)
        XCTAssertEqual(trend.lines.map(\.name), ["Under the price", "Over the price"])
        XCTAssertEqual(trend.lines[0].values.prefix(2), [1, 2])
        XCTAssertTrue(trend.lines[0].values[2].isNaN)
        XCTAssertEqual(trend.lines[1].values[2], 3)
        XCTAssertTrue(trend.lines[1].values[3].isNaN)

        let marks = try drawn(#"{"studies":[{"pane":"price","roles":["mark_up","mark_down"],"lines":[{"name":"U","values":[null,2,null,null]},{"name":"D","values":[null,null,3,null]}]}],"failed":[]}"#)
        XCTAssertTrue(marks.lines.isEmpty)
        XCTAssertEqual(marks.marks.map(\.glyph), ["\u{25B2}", "\u{25BC}"])
        XCTAssertEqual(marks.marks.map(\.time), [60, 120])
        XCTAssertEqual(marks.marks.map(\.place), [.below, .above])
    }

    func testAPaneKeepsItsFixedScaleAndLevels() throws {
        let s = try drawn(#"{"studies":[{"pane":"sub","roles":["histogram"],"levels":[20,80],"range":[0,100],"lines":[{"name":"H","values":[40,50,60,55]}]}],"failed":[]}"#)
        XCTAssertFalse(s.overlay)
        XCTAssertEqual(s.lines[0].kind, .bars)
        XCTAssertEqual(s.levels.map(\.price), [20, 80])
        XCTAssertEqual(s.range(0..<4), 0...100)
    }

    func testSessionsAreZonesAndAFailureSaysWhy() throws {
        let s = try drawn(#"{"studies":[{"pane":"price","roles":[],"lines":[],"boxes":[{"name":"London","start_time":60,"end_time":180,"high":3,"low":1,"open":2}]}],"failed":[]}"#)
        XCTAssertEqual(s.zones, [DrawnZone(from: 60, to: 180, top: 3, bottom: 1, text: "London", ink: nil)])
        XCTAssertThrowsError(try drawn(#"{"studies":[],"failed":[{"index":0,"error":"period must be positive"}]}"#)) {
            XCTAssertTrue("\(($0 as? LocalizedError)?.errorDescription ?? "")".contains("period must be positive"))
        }
    }

    // MARK: brand

    func testTheBrandFileSetsNameColoursAndHub() {
        let b = Brand(desktop: ["id": "acme", "name": "Acme", "hub_tenant": "acme-live", "hub_url": "https://hub.example.com", "accent_dark": "#112233", "symbols": ["EURUSD"], "customer_app": true])
        XCTAssertEqual(b.name, "Acme")
        XCTAssertEqual(b.hubTenant, "acme-live")
        XCTAssertEqual(b.defaultHubURL, "https://hub.example.com")
        XCTAssertEqual(b.theme.accentDark, 0x112233)
        XCTAssertEqual(b.theme.accentLight, Brand.fallback.theme.accentLight, "what the file leaves out stays")
        XCTAssertEqual(b.symbols, ["EURUSD"])
        XCTAssertTrue(b.customerApp)
        XCTAssertEqual(Brand(desktop: ["id": "acme"]).hubTenant, "acme")
        XCTAssertEqual(Brand(desktop: [:]), Brand.fallback)
    }

    // MARK: pointer

    private var view: ChartViewport { ChartViewport(plot: CGSize(width: 700, height: 400), barWidth: 7, right: 300) }

    func testScrollingUpZoomsInRoundThePointer() {
        let at = CGPoint(x: 353, y: 200), under = view.index(atX: 353)
        let closer = view.wheeled(WheelMove(dx: 0, dy: 40, precise: true), at: at, scale: 1...2, count: 400)
        XCTAssertGreaterThan(closer.barWidth, view.barWidth)
        XCTAssertEqual(closer.index(atX: 353), under)
        XCTAssertLessThan(view.wheeled(WheelMove(dx: 0, dy: -1, precise: false), at: at, scale: 1...2, count: 400).barWidth, view.barWidth)
    }

    func testSidewaysMovesThroughTime() {
        let at = CGPoint(x: 350, y: 200)
        let older = view.wheeled(WheelMove(dx: 70, dy: 3, precise: true), at: at, scale: 1...2, count: 400)
        XCTAssertEqual(older.right, 290, accuracy: 1e-9)
        XCTAssertEqual(older.barWidth, view.barWidth)
        XCTAssertLessThan(view.wheeled(WheelMove(dx: 0, dy: 1, precise: false, shift: true), at: at, scale: 1...2, count: 400).right, 300)
        XCTAssertEqual(view.wheeled(WheelMove(dx: 0, dy: 40, precise: true, coasting: true), at: at, scale: 1...2, count: 400), view)
    }

    func testOverThePricesItStretchesThem() {
        let v = view.wheeled(WheelMove(dx: 0, dy: 40, precise: true), at: CGPoint(x: 720, y: 100), scale: 10...20, count: 400)
        XCTAssertEqual(v.barWidth, view.barWidth)
        XCTAssertLessThan(v.range!.upperBound - v.range!.lowerBound, 10)
    }

    func testKeysMoveTheChosenBoxOrTheCandles() {
        XCTAssertEqual(ChartKey.read(.left, shift: false, box: true), .step(.left))
        XCTAssertEqual(ChartKey.read(.right, shift: true, box: true), .step(.wider))
        XCTAssertEqual(ChartKey.read(.left, shift: false, box: false), .pan(0.1))
        XCTAssertEqual(ChartKey.read(.escape, shift: false, box: true), .putAway)
    }

    func testAMouseHoldsLessThanAFinger() {
        let frame = ChartFrame(size: CGSize(width: 760, height: 424), panes: [])
        let line = HeldLine(id: "draft:stop", y: 100, tag: CGRect(x: 2, y: 92, width: 90, height: 16), drawing: true)
        let near = CGPoint(x: 300, y: 118)
        XCTAssertEqual(chartTarget(at: near, frame: frame, lines: [line], places: [], selected: nil), .line("draft:stop"))
        XCTAssertEqual(chartTarget(at: near, frame: frame, lines: [line], places: [], selected: nil, reach: 7), .plot)
        XCTAssertEqual(chartTarget(at: CGPoint(x: 300, y: 385), frame: frame, lines: [], places: [], selected: nil), .timeAxis)
        XCTAssertEqual(chartTarget(at: CGPoint(x: 300, y: 385), frame: frame, lines: [], places: [], selected: nil, reach: 7), .plot)
        XCTAssertEqual(pointerShape(.priceAxis), .upDown)
        XCTAssertEqual(pointerShape(.plot), .cross)
    }

    func testOnlyOtherWindowsInTheSameGroupFollow() {
        let m = LinkedMarket(group: .a, market: "XAUUSD", timeframe: "M15", from: "one")
        XCTAssertTrue(m.moves("two", in: .a))
        XCTAssertFalse(m.moves("one", in: .a))
        XCTAssertFalse(m.moves("two", in: .b))
        XCTAssertFalse(LinkedMarket(group: .none, market: "XAUUSD", timeframe: "M15", from: "one").moves("two", in: .none))
    }
}
